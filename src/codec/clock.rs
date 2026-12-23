//! 持ち時間 (clock) セクション。
//!
//! - 対称 (先後とも `Some` で等しい): mask 1 バイト + 値。
//! - 非対称: `0x08` の後に先手・後手それぞれの mask + 値。欠けた側は mask `0x20` のみ。
//!
//! mask の bit0 = main, bit1 = byoyomi, bit2 = increment (0 でない値だけ、この順に
//! ULEB128 で続く)。bit4 が立つと全値がミリ秒、立たなければ秒 (端数がある値を含む場合のみ
//! ミリ秒を使う)。mask `0` は「既知ですべて 0」。その他のビットは予約 (0)。

use anyhow::{Result, anyhow, bail, ensure};

use super::varint::{read_varint, write_varint};
use crate::{Clock, TimeControl};

const BIT_MAIN: u8 = 0x01;
const BIT_BYOYOMI: u8 = 0x02;
const BIT_INCREMENT: u8 = 0x04;
/// 非対称形式の先頭バイト。
pub(crate) const ASYMMETRIC: u8 = 0x08;
const BIT_MILLIS: u8 = 0x10;
/// 非対称形式で「この側は不明」。
const MISSING: u8 = 0x20;
const VALUE_BITS: u8 = BIT_MAIN | BIT_BYOYOMI | BIT_INCREMENT;

fn values(tc: &TimeControl) -> [u64; 3] {
    [tc.main_ms, tc.byoyomi_ms, tc.increment_ms]
}

fn write_control(out: &mut Vec<u8>, tc: &TimeControl) {
    let vals = values(tc);
    let millis = vals.iter().any(|v| v % 1000 != 0);
    let mut mask = if millis { BIT_MILLIS } else { 0 };
    for (i, &v) in vals.iter().enumerate() {
        if v != 0 {
            mask |= 1 << i;
        }
    }
    out.push(mask);
    for v in vals.into_iter().filter(|&v| v != 0) {
        write_varint(out, if millis { v } else { v / 1000 });
    }
}

/// clock を書く。先後とも不明な clock は表現できない (`Record::clock = None` を使う)。
pub(crate) fn write_clock(out: &mut Vec<u8>, clock: &Clock) -> Result<()> {
    match (&clock.sente, &clock.gote) {
        (None, None) => bail!("clock must have at least one side (use clock: None for unknown)"),
        (Some(s), Some(g)) if s == g => write_control(out, s),
        (sente, gote) => {
            out.push(ASYMMETRIC);
            for side in [sente, gote] {
                match side {
                    Some(tc) => write_control(out, tc),
                    None => out.push(MISSING),
                }
            }
        }
    }
    Ok(())
}

fn read_control(bytes: &[u8], pos: &mut usize, allow_missing: bool) -> Result<Option<TimeControl>> {
    let mask = *bytes.get(*pos).ok_or_else(|| anyhow!("truncated clock"))?;
    *pos += 1;
    if allow_missing && mask == MISSING {
        return Ok(None);
    }
    ensure!(mask & !(VALUE_BITS | BIT_MILLIS) == 0, "reserved clock mask bits in {mask:#04x}");
    let millis = mask & BIT_MILLIS != 0;
    let mut vals = [0u64; 3];
    for (i, slot) in vals.iter_mut().enumerate() {
        if mask & (1 << i) == 0 {
            continue;
        }
        let v = read_varint(bytes, pos, 64)?;
        ensure!(v != 0, "zero clock value must be omitted from the mask");
        *slot = if millis { v } else { v.checked_mul(1000).ok_or_else(|| anyhow!("clock value overflow"))? };
    }
    ensure!(!millis || vals.iter().any(|v| v % 1000 != 0), "millisecond clock unit used without fractional seconds");
    let [main_ms, byoyomi_ms, increment_ms] = vals;
    Ok(Some(TimeControl { main_ms, byoyomi_ms, increment_ms }))
}

/// 正規形の clock だけを受け付けて読む。
pub(crate) fn read_clock(bytes: &[u8], pos: &mut usize) -> Result<Clock> {
    if bytes.get(*pos) != Some(&ASYMMETRIC) {
        let tc = read_control(bytes, pos, false)?;
        return Ok(Clock { sente: tc, gote: tc });
    }
    *pos += 1;
    let sente = read_control(bytes, pos, true)?;
    let gote = read_control(bytes, pos, true)?;
    ensure!(sente.is_some() || gote.is_some(), "asymmetric clock with both sides missing");
    ensure!(sente != gote, "asymmetric clock with equal sides must use the symmetric form");
    Ok(Clock { sente, gote })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tc(main_ms: u64, byoyomi_ms: u64, increment_ms: u64) -> TimeControl {
        TimeControl { main_ms, byoyomi_ms, increment_ms }
    }

    fn enc(clock: Clock) -> Vec<u8> {
        let mut out = Vec::new();
        write_clock(&mut out, &clock).unwrap();
        let mut pos = 0;
        assert_eq!(read_clock(&out, &mut pos).unwrap(), clock);
        assert_eq!(pos, out.len());
        out
    }

    fn dec(bytes: &[u8]) -> Result<Clock> {
        let mut pos = 0;
        let clock = read_clock(bytes, &mut pos)?;
        ensure!(pos == bytes.len(), "trailing");
        Ok(clock)
    }

    #[test]
    fn vectors() {
        // 10 分切れ負け
        assert_eq!(enc(Clock::symmetric(tc(600_000, 0, 0))), [0x01, 0xD8, 0x04]);
        // 3 分 + 秒読みなし
        assert_eq!(enc(Clock::symmetric(tc(180_000, 0, 0))), [0x01, 0xB4, 0x01]);
        // 10 秒将棋 (持ち時間 0, 秒読み 10)
        assert_eq!(enc(Clock::symmetric(tc(0, 10_000, 0))), [0x02, 0x0A]);
        // 全部 0 (既知)
        assert_eq!(enc(Clock::symmetric(TimeControl::default())), [0x00]);
        // 加算あり
        assert_eq!(enc(Clock::symmetric(tc(300_000, 0, 5_000))), [0x05, 0xAC, 0x02, 0x05]);
        // ミリ秒単位 (すべての値に適用)
        assert_eq!(enc(Clock::symmetric(tc(1_000, 500, 0))), [0x13, 0xE8, 0x07, 0xF4, 0x03]);
        // 非対称
        assert_eq!(
            enc(Clock { sente: Some(tc(600_000, 0, 0)), gote: Some(tc(300_000, 0, 0)) }),
            [0x08, 0x01, 0xD8, 0x04, 0x01, 0xAC, 0x02]
        );
        assert_eq!(enc(Clock { sente: None, gote: Some(tc(0, 30_000, 0)) }), [0x08, 0x20, 0x02, 0x1E]);
        assert_eq!(enc(Clock { sente: Some(TimeControl::default()), gote: None }), [0x08, 0x00, 0x20]);
        // 巨大値
        enc(Clock::symmetric(tc(u64::MAX, 1, 0)));
        enc(Clock::symmetric(tc(u64::MAX / 1000 * 1000, 0, 0)));
    }

    #[test]
    fn rejects_non_canonical_and_reserved() {
        assert!(write_clock(&mut Vec::new(), &Clock::default()).is_err());
        for bad in [
            &[][..],
            &[0x01],             // 値が欠落
            &[0x01, 0x00],       // 0 は mask から省く
            &[0x11, 0xE8, 0x07], // 端数なしのミリ秒
            &[0x20],             // 対称形式で missing
            &[0x40],
            &[0x80],
            &[0x08],
            &[0x08, 0x20, 0x20],                                                 // 両側不明
            &[0x08, 0x01, 0x01, 0x01, 0x01],                                     // 等しい両側は対称形式
            &[0x08, 0x08, 0x00],                                                 // 側 mask の bit3 は予約
            &[0x08, 0x21, 0x01, 0x20],                                           // missing と値の併用
            &[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01], // 秒→ms 溢れ
        ] {
            assert!(dec(bad).is_err(), "{bad:02x?}");
        }
    }
}
