//! 符号なし LEB128 (ULEB128) varint。

use anyhow::{Result, anyhow, ensure};

pub(crate) fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// 正規形 (最短) の ULEB128 を `max_bits` ビット以内で読む。
pub(crate) fn read_varint(bytes: &[u8], pos: &mut usize, max_bits: u32) -> Result<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(*pos).ok_or_else(|| anyhow!("truncated varint"))?;
        *pos += 1;
        let low = u64::from(byte & 0x7F);
        ensure!(shift < max_bits && (low << shift) >> shift == low, "varint overflow");
        value |= low << shift;
        ensure!(max_bits >= 64 || value < (1u64 << max_bits), "varint overflow");
        if byte & 0x80 == 0 {
            ensure!(byte != 0 || shift == 0, "non-canonical varint");
            return Ok(value);
        }
        shift += 7;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_examples() {
        for (v, enc) in [(5u64, vec![5u8]), (10, vec![0x0A]), (180, vec![0xB4, 1]), (600, vec![0xD8, 4])] {
            let mut out = Vec::new();
            write_varint(&mut out, v);
            assert_eq!(out, enc);
            assert_eq!(read_varint(&enc, &mut 0, 32).unwrap(), v);
        }
        let mut out = Vec::new();
        write_varint(&mut out, u32::MAX.into());
        assert_eq!(read_varint(&out, &mut 0, 32).unwrap(), u64::from(u32::MAX));
        let mut out = Vec::new();
        write_varint(&mut out, u64::MAX);
        assert_eq!(out.len(), 10);
        assert_eq!(read_varint(&out, &mut 0, 64).unwrap(), u64::MAX);
        assert!(read_varint(&out, &mut 0, 32).is_err());
        // 65 bit 目以降が立つものは不正
        let mut big = vec![0xFF; 9];
        big.push(0x02);
        assert!(read_varint(&big, &mut 0, 64).is_err());
        assert!(read_varint(&[0x80, 0x00], &mut 0, 64).is_err());
        assert!(read_varint(&[0x80], &mut 0, 64).is_err());
    }
}
