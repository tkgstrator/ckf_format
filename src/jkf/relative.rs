//! JKF `move.relative` の計算 (tsshogi `getDirectionModifier` 相当)。

use super::board::{BLACK, KE, Mv, Piece, Position, RY, UM, file_rank};

/// 駒種 `kind` が手番側視点の単位方向 (vx, vy) へ動けるか。
/// `Some(true)` = 走り駒, `Some(false)` = 1 マスのみ, `None` = 動けない。
/// vx < 0 が左 (9 筋側), vy < 0 が前。
fn reach(kind: u8, vx: i32, vy: i32) -> Option<bool> {
    let ortho = vx == 0 || vy == 0;
    match kind {
        0 => (vx == 0 && vy == -1).then_some(false),
        1 => (vx == 0 && vy == -1).then_some(true),
        3 => (vy == -1 || (vx != 0 && vy == 1)).then_some(false),
        4 | 8..=11 => (vy <= 0 || vx == 0).then_some(false),
        5 => (!ortho).then_some(true),
        6 => ortho.then_some(true),
        7 => Some(false),
        UM => Some(!ortho),
        RY => Some(ortho),
        _ => None,
    }
}

/// `color` 視点の from→to ベクトル (tsshogi の x = 9 - file, y = rank - 1 の差)。
fn rel_vec(color: u8, from: usize, to: usize) -> (i32, i32) {
    let (ff, fr) = file_rank(from);
    let (tf, tr) = file_rank(to);
    let (dx, dy) = (ff as i32 - tf as i32, tr as i32 - fr as i32);
    if color == BLACK { (dx, dy) } else { (-dx, -dy) }
}

/// 方向を (垂直, 水平) に分解する。垂直: -1 上 / 0 なし / 1 引, 水平: -1 左 / 0 なし / 1 右。
fn split(v: (i32, i32)) -> (i32, i32) {
    let (dx, dy) = v;
    let knight = dx.abs() == 1 && dy.abs() == 2;
    if knight || dx == 0 || dy == 0 || dx.abs() == dy.abs() { (dy.signum(), dx.signum()) } else { (0, 0) }
}

/// tsshogi `Position.isMovable`。
fn movable(pos: &Position, from: usize, to: usize) -> bool {
    let Some(piece) = pos.board[from] else {
        return false;
    };
    let (dx, dy) = rel_vec(piece.color, from, to);
    if dx.abs() == 1 && dy == -2 {
        return piece.kind == KE;
    }
    if (dx == 0 && dy == 0) || (dx != 0 && dy != 0 && dx.abs() != dy.abs()) {
        return false;
    }
    let dist = dx.abs().max(dy.abs());
    match reach(piece.kind, dx.signum(), dy.signum()) {
        None => false,
        Some(false) => dist == 1,
        Some(true) => {
            let (ff, fr) = file_rank(from);
            let (tf, tr) = file_rank(to);
            let (sf, sr) = ((tf as i32 - ff as i32).signum(), (tr as i32 - fr as i32).signum());
            (1..dist).all(|k| {
                let file = (ff as i32 + sf * k) as u8;
                let rank = (fr as i32 + sr * k) as u8;
                pos.board[super::board::sq(file, rank)].is_none()
            })
        }
    }
}

/// 指し手適用前の局面 `pos` における `mv` の JKF `relative` 文字列 (空なら付けない)。
pub fn relative(pos: &Position, mv: Mv) -> String {
    let color = pos.color;
    let (kind, from, to) = match mv {
        Mv::Board { from, to, .. } => match pos.board[from as usize] {
            Some(p) => (p.kind, Some(from as usize), to as usize),
            None => return String::new(),
        },
        Mv::Drop { kind, to } => (kind, None, to as usize),
    };
    let target = Some(Piece { color, kind });
    let others: Vec<usize> =
        (0..81).filter(|&s| Some(s) != from && pos.board[s] == target && movable(pos, s, to)).collect();
    let Some(from) = from else {
        return if others.is_empty() { String::new() } else { "H".into() };
    };
    let (my_v, my_h) = split(rel_vec(color, from, to));
    let dirs: Vec<(i32, i32)> = others.iter().map(|&s| split(rel_vec(color, s, to))).collect();
    let v_dirs: Vec<i32> = dirs.iter().filter(|d| d.1 == my_h).map(|d| d.0).collect();
    let h_dirs: Vec<i32> = dirs.iter().filter(|d| d.0 == my_v).map(|d| d.1).collect();
    let mut ret = String::new();
    let mut no_vertical = false;
    if let Some(&first) = h_dirs.first() {
        if kind == UM || kind == RY {
            // 竜・馬は 2 枚しかないので「直」は使わない。
            if my_h == -1 || (my_h == 0 && first == 1) {
                ret.push('R');
            } else if my_h == 1 || (my_h == 0 && first == -1) {
                ret.push('L');
            }
        } else {
            match my_h {
                -1 => ret.push('R'),
                0 => {
                    ret.push('C');
                    no_vertical = true;
                }
                _ => ret.push('L'),
            }
        }
    }
    if !no_vertical && (!v_dirs.is_empty() || (h_dirs.is_empty() && !others.is_empty())) {
        ret.push(match my_v {
            1 => 'D',
            0 => 'M',
            _ => 'U',
        });
    }
    ret
}
