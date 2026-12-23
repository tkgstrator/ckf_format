//! `ckf` コマンドラインインターフェース。

use std::fs::File;
use std::io::{self, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::{batch, codec, compress, jkf};

/// 入力として受け付ける JKF の最大バイト数。
const MAX_JKF_INPUT: usize = 64 << 20;

#[derive(Parser, Debug)]
#[command(name = "ckf", version, about = "Compact Kifu Format (CKF v1) <-> JKF converter")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// JKF (JSON) を CKF に変換する
    Encode(EncodeArgs),
    /// CKF を JKF (JSON) に変換する
    Decode(IoArgs),
    /// 多数の CKF を並列に JKF へ変換し、1 局 1 行の JSONL で出力する
    Batch(BatchArgs),
    /// CKF のヘッダと概要を JSON で表示する
    Inspect(InspectArgs),
}

#[derive(Args, Debug)]
pub struct IoArgs {
    /// 入力ファイル (省略または `-` で標準入力)
    pub input: Option<PathBuf>,
    /// 出力ファイル (省略または `-` で標準出力)
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Brotli 圧縮なしの raw CKF を扱う
    #[arg(long)]
    pub raw: bool,
}

#[derive(Args, Debug)]
pub struct EncodeArgs {
    #[command(flatten)]
    pub io: IoArgs,
    /// 先手の段位を上書き (1..9 段位, -1..-30 級位, 0 不明)
    #[arg(long, allow_hyphen_values = true)]
    pub sente_rank: Option<i8>,
    /// 後手の段位を上書き
    #[arg(long, allow_hyphen_values = true)]
    pub gote_rank: Option<i8>,
    /// CKF ヘッダの結果コードだけを上書き (0..21, 255 不明)。指し手や付加情報は変更しない
    #[arg(long)]
    pub result: Option<u8>,
}

#[derive(Args, Debug)]
pub struct BatchArgs {
    /// 圧縮済み `.ckf`、または `ckf` 列 (binary, UNCOMPRESSED) を持つ `.parquet`。指定順に出力する
    #[arg(required = true)]
    pub input: Vec<PathBuf>,
    /// 変換スレッド数 (省略時は利用可能な並列数)
    #[arg(short = 'j', long, value_name = "N")]
    pub threads: Option<NonZeroUsize>,
    /// 新規作成する出力ファイル (省略または `-` で標準出力)。既存ファイルは上書きせず、失敗時は残さない
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct InspectArgs {
    /// 入力ファイル (省略または `-` で標準入力)
    pub input: Option<PathBuf>,
    /// Brotli 圧縮なしの raw CKF を扱う
    #[arg(long)]
    pub raw: bool,
}

pub fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Encode(args) => encode(args),
        Command::Decode(args) => decode(args),
        Command::Batch(args) => {
            let output = args.output.as_deref().filter(|_| !is_stdio(&args.output));
            batch::run(&args.input, output, args.threads)
        }
        Command::Inspect(args) => inspect(args),
    }
}

fn is_stdio(path: &Option<PathBuf>) -> bool {
    path.as_deref().is_none_or(|p| p == Path::new("-"))
}

/// 上限 `max` バイトまで読む。
fn read_input(path: &Option<PathBuf>, max: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let reader: Box<dyn Read> = if is_stdio(path) {
        Box::new(io::stdin())
    } else {
        let p = path.as_ref().unwrap();
        Box::new(File::open(p).with_context(|| format!("cannot open {}", p.display()))?)
    };
    reader.take(max as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > max {
        bail!("input exceeds {max} bytes");
    }
    Ok(buf)
}

fn write_output(path: &Option<PathBuf>, data: &[u8]) -> Result<()> {
    if is_stdio(path) {
        let mut out = io::stdout().lock();
        out.write_all(data)?;
        out.flush()?;
    } else {
        let p = path.as_ref().unwrap();
        std::fs::write(p, data).with_context(|| format!("cannot write {}", p.display()))?;
    }
    Ok(())
}

fn encode(args: EncodeArgs) -> Result<()> {
    let value: serde_json::Value =
        serde_json::from_slice(&read_input(&args.io.input, MAX_JKF_INPUT)?).context("input is not valid JSON")?;
    let mut record = jkf::from_jkf(&value).context("failed to convert JKF")?;
    if let Some(rank) = args.sente_rank {
        record.sente_rank = rank;
    }
    if let Some(rank) = args.gote_rank {
        record.gote_rank = rank;
    }
    if let Some(result) = args.result {
        record.result = result;
    }
    let bytes = if args.io.raw { codec::encode_raw(&record)? } else { compress::encode(&record)? };
    write_output(&args.io.output, &bytes)
}

/// CKF を読み、必要なら Brotli を展開して raw バイト列にする。
fn load_raw(input: &Option<PathBuf>, raw: bool) -> Result<Vec<u8>> {
    if raw {
        read_input(input, codec::MAX_RAW_SIZE)
    } else {
        compress::decompress(&read_input(input, compress::MAX_BROTLI_INPUT)?)
    }
}

fn decode(args: IoArgs) -> Result<()> {
    let jkf = compress::decode_raw_to_jkf(&load_raw(&args.input, args.raw)?)?;
    let mut json = serde_json::to_vec(&jkf)?;
    json.push(b'\n');
    write_output(&args.output, &json)
}

fn inspect(args: InspectArgs) -> Result<()> {
    let raw = load_raw(&args.input, args.raw)?;
    let header = codec::Header::parse(&raw)?;
    let record = codec::decode_raw(&raw)?;
    let report = serde_json::json!({
        "header": header,
        "clock": record.clock,
        "moves": record.moves.len(),
        "has_times": record.times.is_some(),
        "has_hcp": header.has_hcp(),
        "has_extra": header.has_extra(),
        "raw_bytes": raw.len(),
    });
    let mut json = serde_json::to_vec_pretty(&report)?;
    json.push(b'\n');
    write_output(&None, &json)
}
