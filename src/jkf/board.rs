//! 盤面の再生と 14bit 指し手コード。

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

pub const BLACK: u8 = 0;
pub const WHITE: u8 = 1;

/// JKF の駒種。インデックスがそのまま内部の駒種コード (0..=6 は打てる駒 = piece_code)。
pub const KINDS: [&str; 14] = ["FU", "KY", "KE", "GI", "KI", "KA", "HI", "OU", "TO", "NY", "NK", "NG", "UM", "RY"];
pub const KE: u8 = 2;
pub const OU: u8 = 7;
pub const UM: u8 = 12;
pub const RY: u8 = 13;

/// 打つ手のコードの開始値 (81 × 81 × 2)。
pub const DROP_BASE: u16 = 13122;
/// 最大コード (13122 + 7 × 81 - 1)。
pub const MAX_CODE: u16 = 13688;

pub fn kind_index(name: &str) -> Option<u8> {
    KINDS.iter().position(|k| *k == name).map(|i| i as u8)
}

pub fn promoted(kind: u8) -> Option<u8> {
    match kind {
        0..=3 => Some(kind + 8),
        5 | 6 => Some(kind + 7),
        _ => None,
    }
}

pub fn unpromoted(kind: u8) -> u8 {
    match kind {
        8..=11 => kind - 8,
        12 | 13 => kind - 7,
        k => k,
    }
}

/// `square_index = (file - 1) * 9 + (rank - 1)`。
pub fn sq(file: u8, rank: u8) -> usize {
    (file as usize - 1) * 9 + (rank as usize - 1)
}

/// (file, rank) を返す。
pub fn file_rank(index: usize) -> (u8, u8) {
    ((index / 9 + 1) as u8, (index % 9 + 1) as u8)
}

/// tsshogi `isPromotableRank`。
pub fn in_zone(color: u8, rank: u8) -> bool {
    if color == BLACK { rank <= 3 } else { rank >= 7 }
}

/// デコード済みの指し手。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mv {
    Board { from: u8, to: u8, promote: bool },
    Drop { kind: u8, to: u8 },
}

impl Mv {
    pub fn encode(self) -> u16 {
        match self {
            Mv::Board { from, to, promote } => (from as u16 * 81 + to as u16) * 2 + promote as u16,
            Mv::Drop { kind, to } => DROP_BASE + kind as u16 * 81 + to as u16,
        }
    }

    pub fn decode(code: u16) -> Result<Self> {
        if code < DROP_BASE {
            let pair = code / 2;
            Ok(Mv::Board { from: (pair / 81) as u8, to: (pair % 81) as u8, promote: code & 1 == 1 })
        } else if code <= MAX_CODE {
            let rest = code - DROP_BASE;
            Ok(Mv::Drop { kind: (rest / 81) as u8, to: (rest % 81) as u8 })
        } else {
            bail!("move code {code} out of range (max {MAX_CODE})")
        }
    }

    pub fn to(self) -> u8 {
        match self {
            Mv::Board { to, .. } | Mv::Drop { to, .. } => to,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub color: u8,
    pub kind: u8,
}

/// 局面 (盤・持ち駒・手番)。
#[derive(Debug, Clone)]
pub struct Position {
    pub board: [Option<Piece>; 81],
    pub hands: [[u32; 7]; 2],
    pub color: u8,
}

/// 平手の 1 段目 / 9 段目 (file 1..9 の順)。
const BACK_RANK: [u8; 9] = [1, 2, 3, 4, OU, 4, 3, 2, 1];

/// 駒落ちで後手 (上手) から取り除くマス (file, rank)。handicap 1..=10。
const HANDICAP_REMOVALS: [&[(u8, u8)]; 10] = [
    &[(1, 1)],
    &[(9, 1)],
    &[(2, 2)],
    &[(8, 2)],
    &[(8, 2), (1, 1)],
    &[(8, 2), (2, 2)],
    &[(8, 2), (2, 2), (9, 1), (1, 1)],
    &[(8, 2), (2, 2), (9, 1), (1, 1), (8, 1), (2, 1)],
    &[(8, 2), (2, 2), (9, 1), (1, 1), (8, 1), (2, 1), (7, 1), (3, 1)],
    &[(8, 2), (2, 2), (9, 1), (1, 1), (8, 1), (2, 1), (7, 1), (3, 1), (6, 1), (4, 1)],
];

impl Position {
    pub fn empty() -> Self {
        Self { board: [None; 81], hands: [[0; 7]; 2], color: BLACK }
    }

    fn put(&mut self, file: u8, rank: u8, color: u8, kind: u8) {
        self.board[sq(file, rank)] = Some(Piece { color, kind });
    }

    /// 平手 (0) または駒落ち (1..=10) の初期局面。
    pub fn preset(handicap: u8) -> Result<Self> {
        ensure!(handicap <= 10, "unknown handicap {handicap}");
        let mut p = Self::empty();
        for file in 1..=9u8 {
            let back = BACK_RANK[file as usize - 1];
            p.put(file, 1, WHITE, back);
            p.put(file, 3, WHITE, 0);
            p.put(file, 7, BLACK, 0);
            p.put(file, 9, BLACK, back);
        }
        p.put(8, 2, WHITE, 6);
        p.put(2, 2, WHITE, 5);
        p.put(8, 8, BLACK, 5);
        p.put(2, 8, BLACK, 6);
        if handicap > 0 {
            for &(file, rank) in HANDICAP_REMOVALS[handicap as usize - 1] {
                p.board[sq(file, rank)] = None;
            }
            p.color = WHITE;
        }
        Ok(p)
    }

    /// JKF `initial.data` (preset OTHER) から局面を作る。`null` は空の盤・先手番。
    pub fn from_other(data: &Value) -> Result<Self> {
        let mut p = Self::empty();
        if data.is_null() {
            return Ok(p);
        }
        if data.get("color").and_then(Value::as_u64) == Some(1) {
            p.color = WHITE;
        }
        if let Some(board) = data.get("board").and_then(Value::as_array) {
            for file in 1..=9u8 {
                for rank in 1..=9u8 {
                    let cell = board.get(file as usize - 1).and_then(|c| c.get(rank as usize - 1));
                    let Some(name) = cell.and_then(|c| c.get("kind")).and_then(Value::as_str) else {
                        continue;
                    };
                    let kind =
                        kind_index(name).with_context(|| format!("unknown piece kind {name:?} in initial.data"))?;
                    let color = match cell.and_then(|c| c.get("color")).and_then(Value::as_u64) {
                        Some(1) => WHITE,
                        _ => BLACK,
                    };
                    p.put(file, rank, color, kind);
                }
            }
        }
        if let Some(hands) = data.get("hands").and_then(Value::as_array) {
            for (color, hand) in hands.iter().take(2).enumerate() {
                for (kind, name) in KINDS.iter().take(7).enumerate() {
                    let n = hand.get(*name).and_then(Value::as_u64).unwrap_or(0);
                    p.hands[color][kind] = u32::try_from(n).context("hand count too large")?;
                }
            }
        }
        Ok(p)
    }

    /// 指し手を適用する (tsshogi `doMove(…, { ignoreValidation: true })` 相当)。
    pub fn apply(&mut self, mv: Mv) -> Result<()> {
        match mv {
            Mv::Board { from, to, promote } => {
                ensure!(from < 81 && to < 81, "square out of range");
                let piece =
                    self.board[from as usize].with_context(|| format!("no piece at {:?}", file_rank(from as usize)))?;
                let kind = if promote {
                    promoted(piece.kind).with_context(|| format!("{} cannot promote", KINDS[piece.kind as usize]))?
                } else {
                    piece.kind
                };
                if let Some(captured) = self.board[to as usize] {
                    let base = unpromoted(captured.kind);
                    if base != OU {
                        self.hands[self.color as usize][base as usize] =
                            self.hands[self.color as usize][base as usize].saturating_add(1);
                    }
                }
                self.board[from as usize] = None;
                self.board[to as usize] = Some(Piece { color: piece.color, kind });
            }
            Mv::Drop { kind, to } => {
                ensure!(kind < 7 && to < 81, "invalid drop");
                ensure!(self.board[to as usize].is_none(), "drop onto occupied square");
                let hand = &mut self.hands[self.color as usize][kind as usize];
                *hand = hand.saturating_sub(1);
                self.board[to as usize] = Some(Piece { color: self.color, kind });
            }
        }
        self.color ^= 1;
        Ok(())
    }
}
