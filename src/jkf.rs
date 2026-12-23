//! JKF (tsshogi `exportJKF` 形式) ↔ CKF [`Record`] 変換。
//!
//! 本手順・消費時間・結果・手合割・持ち時間 (clock) は Record の固定フィールドに入れ、
//! それ以外 (ヘッダ・コメント・分岐・初期局面・差分) は `extra` の疎な JSON に入れる。
//!
//! | `extra` キー | 内容 |
//! |---|---|
//! | `h` | clock に入らない JKF ヘッダ (持ち時間キーの null は「出力しない」) |
//! | `i` | 任意初期局面 (3 フィールド SFEN、または `initial.data` の JSON) |
//! | `c` / `f` | moves 配列の添字 → comments / forks |
//! | `s` | 真なら直前と同じ移動先の手に `same` を付ける |
//! | `ns` | 真なら result から終局 `special` を作らない |
//! | `tc` | 真なら先後同一の持ち時間を `持ち時間` 1 項目で出力する |
//! | `d` / `n` | moves 要素の上書き / moves 配列長 |
//! | `x` / `xa` | トップレベル項目の上書き / 削除 |

mod board;
mod clock;
#[cfg(test)]
mod clock_tests;
mod meta;
mod relative;
mod render;
mod sfen;
#[cfg(test)]
mod tests;

use crate::{HANDICAP_OTHER, Record};
use anyhow::{Context, Result, bail, ensure};
use board::{Mv, Position, kind_index, sq};
use serde_json::{Map, Value, json};

pub use board::{DROP_BASE, MAX_CODE, Mv as Move};

/// JKF を CKF の Record に変換する。`to_jkf` で元の JKF と同じ値に戻ることを検証済みで返す。
pub fn from_jkf(jkf: &Value) -> Result<Record> {
    let top = jkf.as_object().context("JKF must be a JSON object")?;
    let entries = top.get("moves").and_then(Value::as_array).context("JKF moves must be an array")?;
    let mut extra = Map::new();
    let mut record = Record::default();

    let mut pos = parse_initial(top.get("initial"), &mut record, &mut extra)?;
    parse_header(top.get("header"), &mut record, &mut extra);

    // 本手順: entries[1..] の連続した move。
    let mut times = Vec::new();
    let mut any_time = false;
    let mut prev_to = None;
    let mut same_votes = 0i64;
    for (i, entry) in entries.iter().enumerate().skip(1) {
        let Some(m) = entry.get("move").filter(|m| m.is_object()) else {
            break;
        };
        let mv = parse_move(&pos, m, prev_to).with_context(|| format!("JKF moves[{i}]"))?;
        if matches!(mv, Mv::Board { .. }) && prev_to == Some(mv.to()) {
            same_votes += if m.get("same") == Some(&Value::Bool(true)) { 1 } else { -1 };
        }
        pos.apply(mv).with_context(|| format!("JKF moves[{i}] is not playable"))?;
        prev_to = Some(mv.to());
        record.moves.push(mv.encode());
        let t = entry.get("time");
        any_time |= t.is_some();
        times.push(t.and_then(|t| t.get("now")).and_then(seconds).unwrap_or(0));
    }
    if same_votes > 0 {
        extra.insert("s".into(), json!(1));
    }
    let n = record.moves.len();
    ensure!(n <= crate::MAX_MOVES, "too many moves: {n}");

    // 終局 special → result。
    let tail = entries.get(n + 1);
    match tail.and_then(|e| e.get("special")).and_then(Value::as_str) {
        Some(special) => record.result = meta::special_to_result(special, pos.color),
        None => {
            extra.insert("ns".into(), json!(1));
        }
    }
    let special_rendered = meta::result_to_special(record.result).is_some() && !extra.contains_key("ns");
    let tail_time = special_rendered && tail.is_some_and(|e| e.get("time").is_some());
    // 時間が 1 つも無ければ times は None のまま。
    if any_time || tail_time {
        record.times = Some(times);
    }

    // コメント・分岐 (本手順の範囲内のみ。範囲外は d に入る)。
    let rendered_len = n + 1 + special_rendered as usize;
    for (key, field) in [("c", "comments"), ("f", "forks")] {
        let found: Map<String, Value> = entries
            .iter()
            .take(rendered_len)
            .enumerate()
            .filter_map(|(i, e)| e.get(field).map(|v| (i.to_string(), v.clone())))
            .collect();
        if !found.is_empty() {
            extra.insert(key.into(), Value::Object(found));
        }
    }

    diff(top, entries, &mut record, extra)?;
    let restored = to_jkf(&record)?;
    ensure!(&restored == jkf, "internal error: JKF round-trip mismatch");
    Ok(record)
}

/// CKF の Record から JKF を復元する。`extra` が無い場合も手順・時間・結果から組み立てる。
pub fn to_jkf(record: &Record) -> Result<Value> {
    let empty = Map::new();
    let extra = match &record.extra {
        None => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => bail!("extra must be a JSON object"),
    };
    render::render(record, extra)
}

fn parse_initial(initial: Option<&Value>, record: &mut Record, extra: &mut Map<String, Value>) -> Result<Position> {
    let Some(initial) = initial else {
        return Position::preset(0); // tsshogi は initial 無しを平手として読む。差分は xa で保存。
    };
    let preset = initial.get("preset").and_then(Value::as_str).context("initial.preset missing")?;
    if preset != "OTHER" {
        record.handicap =
            meta::handicap_from_preset(preset).with_context(|| format!("unsupported initial preset {preset:?}"))?;
        return Position::preset(record.handicap);
    }
    record.handicap = HANDICAP_OTHER;
    let data = initial.get("data").cloned().unwrap_or(Value::Null);
    let pos = Position::from_other(&data)?;
    let compact = data.is_object() && sfen::data_json(&pos) == data;
    extra.insert("i".into(), if compact { json!(sfen::write(&pos)) } else { data });
    Ok(pos)
}

fn parse_header(header: Option<&Value>, record: &mut Record, extra: &mut Map<String, Value>) {
    let Some(Value::Object(header)) = header else {
        return;
    };
    let mut h = header.clone();
    // 持ち時間は clock に移す。正準形と一致する項目は h から除き、食い違う項目だけ原文を残す。
    // 正準形にあって元に無い項目は null (= 出力しない) で打ち消す。
    let (clock, shared) = clock::from_header(header);
    let canonical = clock::canonical(clock.as_ref(), shared);
    for key in clock::KEYS {
        match (header.get(key), canonical.get(key)) {
            (Some(orig), Some(canon)) if orig == canon => {
                h.remove(key);
            }
            (None, Some(_)) => {
                h.insert(key.into(), Value::Null);
            }
            _ => {}
        }
    }
    record.clock = clock;
    if shared {
        extra.insert("tc".into(), json!(1));
    }
    if !h.is_empty() {
        extra.insert("h".into(), Value::Object(h));
    }
}

/// `{h?, m, s}` → 秒。
fn seconds(t: &Value) -> Option<u32> {
    let part = |k: &str| match t.get(k) {
        None => Some(0),
        Some(v) => v.as_u64(),
    };
    let total = part("h")?.checked_mul(3600)?.checked_add(part("m")?.checked_mul(60)?)?.checked_add(part("s")?)?;
    u32::try_from(total).ok()
}

fn square(v: &Value) -> Result<u8> {
    let coord = |k: &str| v.get(k).and_then(Value::as_u64).filter(|c| (1..=9).contains(c));
    match (coord("x"), coord("y")) {
        (Some(x), Some(y)) => Ok(sq(x as u8, y as u8) as u8),
        _ => bail!("invalid square {v}"),
    }
}

/// tsshogi `importJKF` と同じ規則で move を解釈する。
fn parse_move(pos: &Position, m: &Value, prev_to: Option<u8>) -> Result<Mv> {
    let to = match m.get("to") {
        Some(to) => square(to)?,
        None if m.get("same").and_then(Value::as_bool) == Some(true) => {
            prev_to.context("same without previous move")?
        }
        None => bail!("move without destination"),
    };
    let promote = m.get("promote").and_then(Value::as_bool) == Some(true);
    match m.get("from") {
        Some(from) => {
            let from = square(from)?;
            ensure!(pos.board[from as usize].is_some(), "no piece on the source square");
            Ok(Mv::Board { from, to, promote })
        }
        None => {
            ensure!(matches!(m.get("relative").and_then(Value::as_str), None | Some("H")), "unnormalized JKF");
            let piece = m.get("piece").and_then(Value::as_str).context("drop without piece")?;
            let kind = kind_index(piece).filter(|k| *k < 7).with_context(|| format!("cannot drop {piece}"))?;
            ensure!(!promote, "drop cannot promote");
            Ok(Mv::Drop { kind, to })
        }
    }
}

/// 再生成した JKF と元の JKF の差分を `d` / `n` / `x` / `xa` として extra に追加する。
fn diff(top: &Map<String, Value>, entries: &[Value], record: &mut Record, mut extra: Map<String, Value>) -> Result<()> {
    let mut probe = record.clone();
    probe.extra = Some(Value::Object(extra.clone()));
    let candidate = to_jkf(&probe)?;
    let cand_entries = candidate["moves"].as_array().context("rendered moves")?;

    let mut d = Map::new();
    for (i, orig) in entries.iter().enumerate() {
        if cand_entries.get(i) != Some(orig) {
            d.insert(i.to_string(), orig.clone());
            for key in ["c", "f"] {
                if let Some(Value::Object(m)) = extra.get_mut(key) {
                    m.remove(&i.to_string());
                }
            }
        }
    }
    for key in ["c", "f"] {
        if extra.get(key).and_then(Value::as_object).is_some_and(Map::is_empty) {
            extra.remove(key);
        }
    }
    if !d.is_empty() {
        extra.insert("d".into(), Value::Object(d));
    }
    if cand_entries.len() != entries.len() {
        extra.insert("n".into(), json!(entries.len()));
    }

    let cand_top = candidate.as_object().context("rendered JKF")?;
    let x: Map<String, Value> = top
        .iter()
        .filter(|(k, v)| *k != "moves" && cand_top.get(*k) != Some(*v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let xa: Vec<Value> = cand_top.keys().filter(|k| !top.contains_key(*k)).map(|k| json!(k)).collect();
    if !x.is_empty() {
        extra.insert("x".into(), Value::Object(x));
    }
    if !xa.is_empty() {
        extra.insert("xa".into(), Value::Array(xa));
    }
    record.extra = (!extra.is_empty()).then_some(Value::Object(extra));
    Ok(())
}
