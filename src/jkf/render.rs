//! Record (+ extra) → tsshogi `exportJKF` 互換の JKF。

use super::board::{KINDS, Mv, Position, file_rank, in_zone, promoted};
use super::{clock, meta, relative, sfen};
use crate::{HANDICAP_OTHER, Record};
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};

/// `n` (moves 配列長の上書き) の上限。
const MAX_ENTRIES: u64 = 1 << 20;

pub(super) fn flag(extra: &Map<String, Value>, key: &str) -> bool {
    extra.get(key).is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)))
}

fn xy(index: u8) -> Value {
    let (x, y) = file_rank(index as usize);
    json!({ "x": x, "y": y })
}

/// tsshogi の `time` (`now` は分秒, `total` は時分秒)。
fn time_json(now: u64, total: u64) -> Value {
    json!({
        "now": { "m": now / 60, "s": now % 60 },
        "total": { "h": total / 3600, "m": total / 60 % 60, "s": total % 60 },
    })
}

/// 適用前の局面 `pos` における指し手 `mv` の JKF `move` オブジェクト。
/// tsshogi は `same` を Square の参照比較で判定するため盤面からは決まらない。
/// `same` が真なら付ける (呼び出し側が extra `s` と直前の移動先から決める)。
pub(super) fn move_json(pos: &Position, mv: Mv, same: bool) -> Result<Value> {
    let color = pos.color;
    let mut m = Map::new();
    m.insert("color".into(), json!(color));
    match mv {
        Mv::Board { from, to, promote } => {
            let piece =
                pos.board[from as usize].with_context(|| format!("no piece at {:?}", file_rank(from as usize)))?;
            m.insert("piece".into(), json!(KINDS[piece.kind as usize]));
            m.insert("to".into(), xy(to));
            m.insert("from".into(), xy(from));
            if same {
                m.insert("same".into(), json!(true));
            }
            let (_, from_rank) = file_rank(from as usize);
            let (_, to_rank) = file_rank(to as usize);
            if promote {
                m.insert("promote".into(), json!(true));
            } else if promoted(piece.kind).is_some() && (in_zone(color, from_rank) || in_zone(color, to_rank)) {
                m.insert("promote".into(), json!(false));
            }
            if let Some(captured) = pos.board[to as usize] {
                m.insert("capture".into(), json!(KINDS[captured.kind as usize]));
            }
        }
        Mv::Drop { kind, to } => {
            ensure!(kind < 7, "invalid drop piece code {kind}");
            m.insert("piece".into(), json!(KINDS[kind as usize]));
            m.insert("to".into(), xy(to));
        }
    }
    let rel = relative::relative(pos, mv);
    if !rel.is_empty() {
        m.insert("relative".into(), json!(rel));
    }
    Ok(Value::Object(m))
}

/// 初期局面と JKF `initial`。
pub(super) fn initial(handicap: u8, extra: &Map<String, Value>) -> Result<(Position, Value)> {
    if handicap == HANDICAP_OTHER {
        let data = extra.get("i").context("handicap OTHER requires extra.i (initial.data)")?;
        if let Some(text) = data.as_str() {
            let pos = sfen::parse(text)?;
            let data = sfen::data_json(&pos);
            return Ok((pos, json!({ "preset": "OTHER", "data": data })));
        }
        let pos = Position::from_other(data)?;
        let mut init = Map::new();
        init.insert("preset".into(), json!("OTHER"));
        if !data.is_null() {
            init.insert("data".into(), data.clone());
        }
        return Ok((pos, Value::Object(init)));
    }
    let name = meta::preset_name(handicap).with_context(|| format!("unknown handicap {handicap}"))?;
    Ok((Position::preset(handicap)?, json!({ "preset": name })))
}

/// 持ち時間キーの null は「出力しない」。他のキーの null はそのまま出力する。
/// 正準形の持ち時間 (clock 由来) に `extra.h` の原文を重ねる。
fn header(record: &Record, extra: &Map<String, Value>) -> Value {
    let mut h = clock::canonical(record.clock.as_ref(), flag(extra, "tc"));
    let source = extra.get("h").and_then(Value::as_object);
    for (key, value) in source.into_iter().flatten() {
        if value.is_null() && clock::KEYS.contains(&key.as_str()) {
            h.remove(key);
        } else {
            h.insert(key.clone(), value.clone());
        }
    }
    Value::Object(h)
}

/// Record と extra から JKF を組み立てる。`d` / `n` / `x` / `xa` の上書きも適用する。
pub(super) fn render(record: &Record, extra: &Map<String, Value>) -> Result<Value> {
    let (mut pos, initial) = initial(record.handicap, extra)?;
    let times = record.times.as_deref();
    if let Some(t) = times {
        ensure!(t.len() == record.moves.len(), "times length {} != moves {}", t.len(), record.moves.len());
    }
    // times が None なら時間を出さない。
    let emit_time = times.is_some();
    let mut entries = Vec::with_capacity(record.moves.len() + 2);
    entries.push(Value::Object(Map::new()));
    let mut totals: Vec<u64> = Vec::with_capacity(record.moves.len());
    let emit_same = flag(extra, "s");
    let mut prev_to = None;
    for (i, &code) in record.moves.iter().enumerate() {
        let mv = Mv::decode(code)?;
        let now = times.map_or(0, |t| t[i] as u64);
        let total = now + if i >= 2 { totals[i - 2] } else { 0 };
        totals.push(total);
        let mut entry = Map::new();
        if emit_time {
            entry.insert("time".into(), time_json(now, total));
        }
        let mv_json =
            move_json(&pos, mv, emit_same && prev_to == Some(mv.to())).with_context(|| format!("move {}", i + 1))?;
        entry.insert("move".into(), mv_json);
        pos.apply(mv).with_context(|| format!("invalid move {}", i + 1))?;
        prev_to = Some(mv.to());
        entries.push(Value::Object(entry));
    }
    let special = meta::result_to_special(record.result).filter(|_| !flag(extra, "ns"));
    if let Some(special) = special {
        let n = totals.len();
        let total = if n >= 2 { totals[n - 2] } else { 0 };
        let mut entry = Map::new();
        if emit_time {
            entry.insert("time".into(), time_json(0, total));
        }
        entry.insert("special".into(), json!(special));
        entries.push(Value::Object(entry));
    }
    for (key, field) in [("c", "comments"), ("f", "forks")] {
        if let Some(map) = extra.get(key).and_then(Value::as_object) {
            for (idx, value) in map {
                let i: usize = idx.parse().with_context(|| format!("bad extra.{key} index"))?;
                // result を差し替えて終局手が消えた場合などは範囲外になるので無視する。
                if let Some(Value::Object(entry)) = entries.get_mut(i) {
                    entry.insert(field.into(), value.clone());
                }
            }
        }
    }
    apply_overrides(&mut entries, extra)?;
    let mut top = Map::new();
    top.insert("header".into(), header(record, extra));
    top.insert("initial".into(), initial);
    top.insert("moves".into(), Value::Array(entries));
    if let Some(absent) = extra.get("xa").and_then(Value::as_array) {
        for key in absent.iter().filter_map(Value::as_str) {
            top.remove(key);
        }
    }
    if let Some(x) = extra.get("x").and_then(Value::as_object) {
        for (key, value) in x {
            top.insert(key.clone(), value.clone());
        }
    }
    Ok(Value::Object(top))
}

fn apply_overrides(entries: &mut Vec<Value>, extra: &Map<String, Value>) -> Result<()> {
    if let Some(n) = extra.get("n") {
        let n = n.as_u64().filter(|n| *n <= MAX_ENTRIES).context("bad extra.n")?;
        entries.resize(n as usize, Value::Null);
    }
    if let Some(d) = extra.get("d").and_then(Value::as_object) {
        for (idx, value) in d {
            let i: usize = idx.parse().context("bad extra.d index")?;
            ensure!(i as u64 <= MAX_ENTRIES, "extra.d index {i} too large");
            if i >= entries.len() {
                entries.resize(i + 1, Value::Null);
            }
            entries[i] = value.clone();
        }
    }
    Ok(())
}
