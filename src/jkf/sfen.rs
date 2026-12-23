//! `initial.data` (preset OTHER) のコンパクト表現 (SFEN の盤・手番・持ち駒の 3 フィールド)。

use super::board::{BLACK, KINDS, Piece, Position, WHITE, sq};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};

/// 駒種インデックス → SFEN 文字 (成駒は `+` + 元の駒)。
const LETTERS: [char; 8] = ['P', 'L', 'N', 'S', 'G', 'B', 'R', 'K'];

fn piece_sfen(p: Piece) -> String {
    let base = super::board::unpromoted(p.kind);
    let mut c = LETTERS[base as usize];
    if p.color == WHITE {
        c = c.to_ascii_lowercase();
    }
    if base != p.kind { format!("+{c}") } else { c.to_string() }
}

fn letter_kind(c: char) -> Option<(u8, u8)> {
    let kind = LETTERS.iter().position(|l| *l == c.to_ascii_uppercase())? as u8;
    Some((if c.is_ascii_uppercase() { BLACK } else { WHITE }, kind))
}

/// 局面を `"<board> <b|w> <hands>"` に書き出す。
pub fn write(pos: &Position) -> String {
    let mut out = String::new();
    for rank in 1..=9u8 {
        if rank > 1 {
            out.push('/');
        }
        let mut empty = 0;
        for file in (1..=9u8).rev() {
            match pos.board[sq(file, rank)] {
                None => empty += 1,
                Some(p) => {
                    if empty > 0 {
                        out.push_str(&empty.to_string());
                        empty = 0;
                    }
                    out.push_str(&piece_sfen(p));
                }
            }
        }
        if empty > 0 {
            out.push_str(&empty.to_string());
        }
    }
    out.push_str(if pos.color == BLACK { " b " } else { " w " });
    let mut hands = String::new();
    for color in [BLACK, WHITE] {
        for kind in (0..7u8).rev() {
            let n = pos.hands[color as usize][kind as usize];
            if n == 0 {
                continue;
            }
            if n > 1 {
                hands.push_str(&n.to_string());
            }
            hands.push_str(&piece_sfen(Piece { color, kind }));
        }
    }
    out.push_str(if hands.is_empty() { "-" } else { &hands });
    out
}

/// [`write`] の逆。
pub fn parse(text: &str) -> Result<Position> {
    let mut fields = text.split(' ');
    let (Some(board), Some(color), Some(hands), None) = (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        bail!("compact position needs exactly 3 fields");
    };
    let mut pos = Position::empty();
    let rows: Vec<&str> = board.split('/').collect();
    ensure!(rows.len() == 9, "compact position needs 9 ranks");
    for (r, row) in rows.iter().enumerate() {
        let rank = r as u8 + 1;
        let mut file = 10i32;
        let mut promote = false;
        for c in row.chars() {
            if c == '+' {
                ensure!(!promote, "rank {rank} has a repeated '+'");
                promote = true;
            } else if let Some(d) = c.to_digit(10) {
                ensure!(!promote, "rank {rank} has '+' without a piece");
                file -= d as i32;
            } else {
                let (color, mut kind) = letter_kind(c).with_context(|| format!("bad piece {c:?}"))?;
                if promote {
                    kind = super::board::promoted(kind).context("bad promoted piece")?;
                    promote = false;
                }
                file -= 1;
                ensure!(file >= 1, "rank {rank} overflows");
                pos.board[sq(file as u8, rank)] = Some(Piece { color, kind });
            }
        }
        ensure!(!promote, "rank {rank} ends with a dangling '+'");
        ensure!(file == 1, "rank {rank} has wrong width");
    }
    pos.color = match color {
        "b" => BLACK,
        "w" => WHITE,
        _ => bail!("bad side to move {color:?}"),
    };
    ensure!(!hands.is_empty(), "missing hands");
    if hands != "-" {
        let mut count = None;
        for c in hands.chars() {
            if let Some(d) = c.to_digit(10) {
                count = Some(
                    count.unwrap_or(0u32).checked_mul(10).and_then(|n| n.checked_add(d)).context("hand overflow")?,
                );
            } else {
                let (color, kind) = letter_kind(c).filter(|(_, k)| *k < 7).context("bad hand piece")?;
                pos.hands[color as usize][kind as usize] = count.take().unwrap_or(1).max(1);
            }
        }
        ensure!(count.is_none(), "hands end with a count but no piece");
    }
    Ok(pos)
}

/// tsshogi `exportJKF` と同じ形の `initial.data`。
pub fn data_json(pos: &Position) -> Value {
    let board: Vec<Value> = (1..=9u8)
        .map(|file| {
            let col: Vec<Value> = (1..=9u8)
                .map(|rank| match pos.board[sq(file, rank)] {
                    Some(p) => json!({ "color": p.color, "kind": KINDS[p.kind as usize] }),
                    None => json!({}),
                })
                .collect();
            Value::Array(col)
        })
        .collect();
    let hands: Vec<Value> = pos
        .hands
        .iter()
        .map(|h| {
            let m: Map<String, Value> = KINDS.iter().take(7).zip(h).map(|(k, n)| (k.to_string(), json!(n))).collect();
            Value::Object(m)
        })
        .collect();
    json!({ "color": pos.color, "board": board, "hands": hands })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANKS: &str = "4k4/9/9/9/9/9/9/9/4K4";

    #[test]
    fn rejects_incomplete_tokens_in_ranks() {
        assert!(parse(&format!("{RANKS} b -")).is_ok());
        for board in [
            "4k4/9+/9/9/9/9/9/9/4K4",  // 段末の `+`
            "4k4/9/9/9/9/9/9/9/4K4+",  // 盤末の `+`
            "4k4/8+/P8/9/9/9/9/9/4K4", // `+` が次の段へ持ち越されない
            "4k4/+9/9/9/9/9/9/9/4K4",  // `+` の後が数字
            "4k4/++P8/9/9/9/9/9/9/4K4",
        ] {
            assert!(parse(&format!("{board} b -")).is_err(), "{board}");
        }
    }

    #[test]
    fn rejects_incomplete_tokens_in_hands() {
        assert!(parse(&format!("{RANKS} b 18P2g")).is_ok());
        for hands in ["2P3", "9", "P2", "+", "P+", ""] {
            assert!(parse(&format!("{RANKS} b {hands}")).is_err(), "{hands:?}");
        }
    }
}
