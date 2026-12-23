//! 多数の CKF を並列に JKF へ変換し、入力順の JSONL として書き出す。
//!
//! 呼び出しスレッドが読み込みと書き出しを担当し、展開と JSON 化だけをスレッドプールに渡す。
//! 処理中のチャンク数に上限があるので、メモリ使用量は入力全体の大きさに依存しない。

mod output;
mod pipeline;
mod shard;

use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};

use output::Output;
use pipeline::{Item, Pipeline, Source};

#[derive(Clone, Copy)]
enum Kind {
    Ckf,
    Parquet,
}

impl Kind {
    fn of(path: &Path) -> Result<Self> {
        match path.extension() {
            Some(ext) if ext.eq_ignore_ascii_case("ckf") => Ok(Self::Ckf),
            Some(ext) if ext.eq_ignore_ascii_case("parquet") => Ok(Self::Parquet),
            _ => bail!("{}: unsupported input (expected .ckf or .parquet)", path.display()),
        }
    }
}

/// `inputs` (圧縮 `.ckf` / `.parquet`) を順に JKF へ変換し、1 局 1 行で書き出す。
///
/// `output` が `None` なら標準出力。ファイルの場合は新規作成のみで、全件成功したときだけ現れる。
/// `threads` が `None` なら利用可能な並列数を使う。
pub fn run(inputs: &[PathBuf], output: Option<&Path>, threads: Option<NonZeroUsize>) -> Result<()> {
    let kinds = inputs.iter().map(|path| Kind::of(path)).collect::<Result<Vec<_>>>()?;
    let threads = match threads {
        Some(n) => n,
        None => std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
    };
    let mut pipeline = Pipeline::new(threads, Output::create(output)?)?;
    let read = read_all(inputs, &kinds, &mut pipeline);
    // 読み込みに失敗しても、それより前の行 (とそのエラー) を先に処理する。
    let output = pipeline.finish()?;
    read?;
    output.commit()
}

fn read_all(inputs: &[PathBuf], kinds: &[Kind], pipeline: &mut Pipeline) -> Result<()> {
    for (path, kind) in inputs.iter().zip(kinds) {
        let shared: Arc<Path> = Arc::from(path.as_path());
        match kind {
            Kind::Ckf => pipeline.push(Item { path: shared, row: 1, source: Source::File })?,
            Kind::Parquet => {
                // push の失敗は以前のファイルの行かもしれないので、このファイルの読み込みエラーと区別する。
                let mut pushed = Ok(());
                let read = no_panic(|| {
                    shard::read(path, |row, value| {
                        pushed = pipeline.push(Item { path: Arc::clone(&shared), row, source: Source::Value(value) });
                        if pushed.is_ok() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
                    })
                });
                pushed?;
                read.with_context(|| path.display().to_string())?;
            }
        }
    }
    Ok(())
}

/// 壊れた入力で依存クレートが panic しても、位置情報を付けられる通常のエラーにする。
fn no_panic<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(anyhow!("decoder panicked on corrupt input")))
}
