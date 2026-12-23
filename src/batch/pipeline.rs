//! 入力順を保つ、処理中チャンク数に上限のある並列変換。

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};

use anyhow::{Context, Error, Result, anyhow};
use parquet::data_type::ByteArray;
use rayon::{ThreadPool, ThreadPoolBuilder};

use super::no_panic;
use super::output::Output;
use crate::compress::{MAX_BROTLI_INPUT, decode_to_jkf};

/// 1 チャンクの最大局数。
const CHUNK_ITEMS: usize = 32;
/// 1 チャンクの圧縮済みデータがこのバイト数に達したら、局数によらず区切る。
const CHUNK_BYTES: usize = 1 << 20;
/// 1 スレッドあたりの処理中チャンク数。
const CHUNKS_PER_THREAD: usize = 3;

pub(super) enum Source {
    /// `path` 自体が 1 局分の CKF。読み込みもワーカーで行う。
    File,
    /// Parquet の列の値。
    Value(ByteArray),
}

/// 1 局分の圧縮 CKF と、エラー表示用の位置 (`row` は 1 始まり)。
pub(super) struct Item {
    pub(super) path: Arc<Path>,
    pub(super) row: u64,
    pub(super) source: Source,
}

/// 変換済みチャンク。`error` があれば、`lines` はその直前の行まで。
struct Converted {
    lines: Vec<u8>,
    error: Option<Error>,
}

pub(super) struct Pipeline {
    pool: ThreadPool,
    max_pending: usize,
    chunk: Vec<Item>,
    chunk_bytes: usize,
    pending: VecDeque<Receiver<Converted>>,
    output: Output,
}

impl Pipeline {
    pub(super) fn new(threads: NonZeroUsize, output: Output) -> Result<Self> {
        let pool = ThreadPoolBuilder::new()
            .num_threads(threads.get())
            .thread_name(|i| format!("ckf-batch-{i}"))
            // 既定の abort では一時ファイルが残る。結果が届かないことで panic を検出する。
            .panic_handler(|_| {})
            .build()
            .context("cannot start worker threads")?;
        Ok(Self {
            max_pending: pool.current_num_threads().saturating_mul(CHUNKS_PER_THREAD),
            pool,
            chunk: Vec::with_capacity(CHUNK_ITEMS),
            chunk_bytes: 0,
            pending: VecDeque::new(),
            output,
        })
    }

    pub(super) fn push(&mut self, item: Item) -> Result<()> {
        if let Source::Value(value) = &item.source {
            self.chunk_bytes += value.len();
        }
        self.chunk.push(item);
        if self.chunk.len() >= CHUNK_ITEMS || self.chunk_bytes >= CHUNK_BYTES {
            self.submit()?;
        }
        Ok(())
    }

    /// 残りをすべて書き出し、未確定の出力を返す。`push` が失敗した後は何も書かない。
    pub(super) fn finish(mut self) -> Result<Output> {
        if !self.chunk.is_empty() {
            self.submit()?;
        }
        while !self.pending.is_empty() {
            self.write_next()?;
        }
        Ok(self.output)
    }

    fn submit(&mut self) -> Result<()> {
        while self.pending.len() >= self.max_pending {
            self.write_next()?;
        }
        let chunk = std::mem::replace(&mut self.chunk, Vec::with_capacity(CHUNK_ITEMS));
        self.chunk_bytes = 0;
        let (sender, receiver) = sync_channel(1);
        self.pool.spawn_fifo(move || {
            // 先行チャンクの失敗で受信側が消えていれば、結果は不要。
            let _ = sender.send(convert(&chunk));
        });
        self.pending.push_back(receiver);
        Ok(())
    }

    fn write_next(&mut self) -> Result<()> {
        let Some(receiver) = self.pending.pop_front() else {
            return Ok(());
        };
        let result = receiver.recv().map_err(|_| anyhow!("worker thread panicked")).and_then(|converted| {
            self.output.write(&converted.lines)?;
            converted.error.map_or(Ok(()), Err)
        });
        if result.is_err() {
            // 失敗した行より後ろは書き出さない。
            self.pending.clear();
            self.chunk.clear();
        }
        result
    }
}

fn convert(chunk: &[Item]) -> Converted {
    let mut lines = Vec::new();
    for item in chunk {
        let start = lines.len();
        if let Err(err) = no_panic(|| convert_item(item, &mut lines)) {
            lines.truncate(start);
            let error = err.context(format!("{}: row {}", item.path.display(), item.row));
            return Converted { lines, error: Some(error) };
        }
    }
    Converted { lines, error: None }
}

fn convert_item(item: &Item, lines: &mut Vec<u8>) -> Result<()> {
    let jkf = match &item.source {
        Source::File => decode_to_jkf(&read_file(&item.path)?)?,
        Source::Value(value) => decode_to_jkf(value.data())?,
    };
    serde_json::to_writer(&mut *lines, &jkf)?;
    lines.push(b'\n');
    Ok(())
}

/// 上限を 1 バイト超えるところまで読む。超過は `decode_to_jkf` がエラーにする。
fn read_file(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = File::open(path).context("cannot open file")?;
    file.take(MAX_BROTLI_INPUT as u64 + 1).read_to_end(&mut bytes).context("cannot read file")?;
    Ok(bytes)
}
