//! Brotli (quality 11) 圧縮と JKF 変換を含む公開 API。

use std::io::{Read, Write};

use anyhow::{Context, Result, ensure};

use crate::{Record, codec, codec::MAX_RAW_SIZE, jkf};

/// Brotli 入力 (圧縮済み) の最大バイト数。
pub const MAX_BROTLI_INPUT: usize = 8 << 20;

/// Brotli (quality 11) で圧縮した CKF を作る。
pub fn encode(record: &Record) -> Result<Vec<u8>> {
    compress(&codec::encode_raw(record)?)
}

/// Brotli を展開 (サイズ上限あり) して `Record` にする。
pub fn decode(bytes: &[u8]) -> Result<Record> {
    codec::decode_raw(&decompress(bytes)?)
}

/// JKF (JSON 値) から Brotli 圧縮 CKF を作る。
pub fn encode_from_jkf(jkf_value: &serde_json::Value) -> Result<Vec<u8>> {
    encode(&jkf::from_jkf(jkf_value).context("failed to convert JKF to CKF record")?)
}

/// Brotli 圧縮 CKF から JKF (JSON 値) を復元する。
pub fn decode_to_jkf(bytes: &[u8]) -> Result<serde_json::Value> {
    jkf::to_jkf(&decode(bytes)?).context("failed to convert CKF record to JKF")
}

/// 圧縮なしの raw CKF から JKF (JSON 値) を復元する。
pub fn decode_raw_to_jkf(bytes: &[u8]) -> Result<serde_json::Value> {
    jkf::to_jkf(&codec::decode_raw(bytes)?).context("failed to convert CKF record to JKF")
}

/// RFC 7932 では無効な WBITS 符号 (7 bit)。Brotli の large window 拡張を示す。
const LARGE_WINDOW_MARKER: u8 = 0x11;

pub(crate) fn compress(raw: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut out, 4096, 11, 22);
        writer.write_all(raw)?;
        writer.flush()?;
    }
    Ok(out)
}

pub(crate) fn decompress(bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(bytes.len() <= MAX_BROTLI_INPUT, "compressed input too large");
    // large window 拡張は最大 1 GiB の窓を確保させられるため、標準の Brotli だけを受け付ける。
    ensure!(bytes.first().is_none_or(|b| b & 0x7F != LARGE_WINDOW_MARKER), "large-window Brotli is not supported");
    let mut out = Vec::new();
    let mut reader = brotli::Decompressor::new(bytes, 4096).take(MAX_RAW_SIZE as u64 + 1);
    reader.read_to_end(&mut out).context("invalid Brotli data")?;
    ensure!(out.len() <= MAX_RAW_SIZE, "decompressed data exceeds {MAX_RAW_SIZE} bytes");
    // Brotli reports buffered trailing bytes on the read after EOF.
    ensure!(reader.read(&mut [0])? == 0 && reader.get_ref().get_ref().is_empty(), "trailing data after Brotli stream");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_bounds() {
        let r = Record { result: 1, moves: vec![9838, 3282], times: Some(vec![5, 10]), ..Record::default() };
        let packed = encode(&r).unwrap();
        assert_eq!(decode(&packed).unwrap(), r);
        assert!(decode(b"not brotli").is_err());
        assert!(decode(&[]).is_err());
        for cut in 0..packed.len() {
            assert!(decode(&packed[..cut]).is_err(), "cut {cut}");
        }
        let err = decode(&[0x11, 30, 0, 0]).unwrap_err().to_string();
        assert!(err.contains("large-window"), "{err}");
        assert!(decode(&[packed.as_slice(), b"junk"].concat()).is_err());
        let bomb = compress(&vec![0u8; MAX_RAW_SIZE + 1]).unwrap();
        assert!(decompress(&bomb).unwrap_err().to_string().contains("exceeds"));
    }
}
