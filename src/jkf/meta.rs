//! 特殊手 ↔ 結果コード、手合割 ↔ preset の対応表。

use super::board::BLACK;

/// 手合割コード 0..=10 の JKF preset。255 は "OTHER"。
pub const PRESETS: [&str; 11] = ["HIRATE", "KY", "KY_R", "KA", "HI", "HIKY", "2", "4", "6", "8", "10"];

pub fn preset_name(handicap: u8) -> Option<&'static str> {
    PRESETS.get(handicap as usize).copied()
}

pub fn handicap_from_preset(preset: &str) -> Option<u8> {
    PRESETS.iter().position(|p| *p == preset).map(|i| i as u8)
}

fn win(sente: bool, reason: u8) -> u8 {
    if sente { reason } else { 7 + reason }
}

/// JKF の終局 `special` を結果コードへ。`stm` は終局時の手番。未対応は 255。
pub fn special_to_result(special: &str, stm: u8) -> u8 {
    let stm_sente = stm == BLACK;
    match special {
        "TSUMI" => win(!stm_sente, 0),
        "TORYO" => win(!stm_sente, 1),
        "TIME_UP" => win(!stm_sente, 2),
        "ILLEGAL_MOVE" => win(!stm_sente, 4),
        "-ILLEGAL_ACTION" => 5,
        "+ILLEGAL_ACTION" => 12,
        "KACHI" => win(stm_sente, 6),
        "SENNICHITE" => 14,
        "JISHOGI" => 15,
        "HIKIWAKE" => 16,
        "MAX_MOVES" => 17,
        "CHUDAN" => 18,
        "MATTA" => 19,
        "ERROR" => 21,
        _ => 255,
    }
}

/// 結果コードから復元する終局 `special`。対応する特殊手が無いものは `None`。
pub fn result_to_special(result: u8) -> Option<&'static str> {
    Some(match result {
        0 | 7 => "TSUMI",
        1 | 8 => "TORYO",
        2 | 9 => "TIME_UP",
        4 | 11 => "ILLEGAL_MOVE",
        5 => "-ILLEGAL_ACTION",
        12 => "+ILLEGAL_ACTION",
        6 | 13 => "KACHI",
        14 => "SENNICHITE",
        15 => "JISHOGI",
        16 => "HIKIWAKE",
        17 => "MAX_MOVES",
        18 => "CHUDAN",
        19 => "MATTA",
        21 => "ERROR",
        _ => return None,
    })
}
