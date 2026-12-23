//! JKF ヘッダの持ち時間 (`持ち時間` / `先手持ち時間` / `後手持ち時間`) ↔ [`Clock`]。
//!
//! 書式は CSA の V3 (`主+秒読み+加算`, 秒, 小数 3 桁まで) と V2 (`HH:MM+SS`)。
//! 秒数だけの文字列 (`"180"`) は V3 の主のみとして読む。

use crate::{Clock, TimeControl};
use serde_json::{Map, Value};

pub(super) const SHARED: &str = "持ち時間";
pub(super) const SENTE: &str = "先手持ち時間";
pub(super) const GOTE: &str = "後手持ち時間";
pub(super) const KEYS: [&str; 3] = [SHARED, SENTE, GOTE];

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// 秒の 10 進表記 (小数は 1〜3 桁) → ミリ秒。
fn parse_ms(s: &str) -> Option<u64> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if !digits(int) || (s.contains('.') && (!digits(frac) || frac.len() > 3)) {
        return None;
    }
    let frac_ms = format!("{frac:0<3}").parse::<u64>().ok()?;
    int.parse::<u64>().ok()?.checked_mul(1000)?.checked_add(frac_ms)
}

/// 持ち時間の文字列を解釈する。解釈できなければ `None`。
pub(super) fn parse_time(text: &str) -> Option<TimeControl> {
    if text.contains(':') {
        // V2: HH:MM[+SS]
        let (head, byoyomi) = text.split_once('+').unwrap_or((text, "0"));
        let (hours, minutes) = head.split_once(':')?;
        if !digits(hours) || !(digits(minutes) && minutes.len() == 2) || !digits(byoyomi) {
            return None;
        }
        let (hours, minutes) = (hours.parse::<u64>().ok()?, minutes.parse::<u64>().ok()?);
        if minutes > 59 {
            return None;
        }
        return Some(TimeControl {
            main_ms: hours.checked_mul(3600)?.checked_add(minutes * 60)?.checked_mul(1000)?,
            byoyomi_ms: byoyomi.parse::<u64>().ok()?.checked_mul(1000)?,
            increment_ms: 0,
        });
    }
    let mut parts = text.split('+');
    let mut next = || parts.next().map(parse_ms);
    let main_ms = next()??;
    let byoyomi_ms = next().unwrap_or(Some(0))?;
    let increment_ms = next().unwrap_or(Some(0))?;
    parts.next().is_none().then_some(TimeControl { main_ms, byoyomi_ms, increment_ms })
}

fn format_ms(ms: u64) -> String {
    match ms % 1000 {
        0 => (ms / 1000).to_string(),
        f => format!("{}.{:03}", ms / 1000, f).trim_end_matches('0').to_string(),
    }
}

/// 正準形の文字列。秒読み・加算が 0 なら主のみ (`180`)、そうでなければ `主+秒読み+加算`。
pub(super) fn format_time(tc: &TimeControl) -> String {
    if tc.byoyomi_ms == 0 && tc.increment_ms == 0 {
        return format_ms(tc.main_ms);
    }
    let parts = [tc.main_ms, tc.byoyomi_ms, tc.increment_ms];
    parts.map(format_ms).join("+")
}

/// header の持ち時間キーから clock と、共通キー (`持ち時間`) 形式かどうかを得る。
/// 側別キーが共通キーを上書きする。側別キーがあるのに解釈できなければ、その側は不明。
pub(super) fn from_header(header: &Map<String, Value>) -> (Option<Clock>, bool) {
    let side = |key: &str| {
        let source = header.get(key).or_else(|| header.get(SHARED));
        source.and_then(Value::as_str).and_then(parse_time)
    };
    let (sente, gote) = (side(SENTE), side(GOTE));
    let clock = (sente.is_some() || gote.is_some()).then_some(Clock { sente, gote });
    let shared = sente.is_some()
        && sente == gote
        && header.contains_key(SHARED)
        && !header.contains_key(SENTE)
        && !header.contains_key(GOTE);
    (clock, shared)
}

/// clock が作る正準形のヘッダ項目。`shared` で先後同一のとき `持ち時間` 1 つにまとめる。
pub(super) fn canonical(clock: Option<&Clock>, shared: bool) -> Map<String, Value> {
    let mut h = Map::new();
    let Some(clock) = clock else {
        return h;
    };
    let text = |tc: &TimeControl| Value::String(format_time(tc));
    match (clock.sente.as_ref(), clock.gote.as_ref()) {
        (Some(s), Some(g)) if shared && s == g => {
            h.insert(SHARED.into(), text(s));
        }
        (s, g) => {
            for (key, tc) in [(SENTE, s), (GOTE, g)] {
                if let Some(tc) = tc {
                    h.insert(key.into(), text(tc));
                }
            }
        }
    }
    h
}
