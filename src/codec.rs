//! 圧縮前 (raw) の CKF v1 バイナリのエンコード / デコード。
//!
//! レイアウト: `6 バイトヘッダ → [clock] → [hcp 32B] → move_count → moves → [times] → [extra]`。
//! 角括弧のセクションはヘッダ flags のビットが立つときだけ存在する。

mod clock;
mod hcp;
#[cfg(test)]
mod hcp_tests;
#[cfg(test)]
mod tests;
mod varint;

use anyhow::{Result, anyhow, bail, ensure};

use varint::{read_varint, write_varint};

use crate::{HANDICAP_OTHER, RESULT_UNKNOWN, Record};

/// フォーマットバージョン (byte 0)。これ以外の値は拒否する。
pub const VERSION: u8 = 1;
/// 手コードの最大値 (13122 + 7 * 81 - 1)。
pub const MAX_MOVE_CODE: u16 = 13688;
/// 受け付ける最大手数。
pub const MAX_MOVES: usize = 100_000;
/// raw CKF の最大バイト数。
pub const MAX_RAW_SIZE: usize = 8 << 20;
/// 付加メタデータの最大バイト数。
const MAX_EXTRA_BYTES: usize = 1 << 20;
const HEADER_LEN: usize = 6;

/// flags bit0: times セクションあり。
pub const FLAG_TIMES: u8 = 0x01;
/// flags bit1: clock セクションあり。
pub const FLAG_CLOCK: u8 = 0x02;
/// flags bit2: extra セクションあり。
pub const FLAG_EXTRA: u8 = 0x04;
/// flags bit3: 任意初期局面 (`handicap == 255`、`extra.i` 必須)。
pub const FLAG_CUSTOM_INITIAL: u8 = 0x08;
/// flags bit4: 任意初期局面を HCP (32 バイト) で持つ (custom のときのみ。`extra.i` は省く)。
pub const FLAG_HCP: u8 = 0x10;
const FLAGS_RESERVED: u8 = 0xE0;
/// HCP 初期局面の長さ。
const HCP_LEN: usize = 32;

/// 固定長ヘッダ (オフセット 0..6) の内容。`flags` はセクションの有無を示す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Header {
    pub version: u8,
    pub flags: u8,
    pub result: u8,
    pub sente_rank: i8,
    pub gote_rank: i8,
    pub handicap: u8,
}

impl Header {
    /// 初期局面が HCP でワイヤ上に載っているか。
    pub fn has_hcp(&self) -> bool {
        self.flags & FLAG_HCP != 0
    }

    /// extra セクションがワイヤ上にあるか。
    pub fn has_extra(&self) -> bool {
        self.flags & FLAG_EXTRA != 0
    }

    /// raw バイト列の先頭 6 バイトを検証して読む。
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() >= HEADER_LEN, "CKF header is truncated");
        let header = Self {
            version: bytes[0],
            flags: bytes[1],
            result: bytes[2],
            sente_rank: bytes[3] as i8,
            gote_rank: bytes[4] as i8,
            handicap: bytes[5],
        };
        ensure!(header.version == VERSION, "unsupported CKF version {}", header.version);
        validate_flags(header.flags, header.handicap)?;
        validate_fields(header.result, header.sente_rank, header.gote_rank, header.handicap)?;
        Ok(header)
    }
}

fn validate_flags(flags: u8, handicap: u8) -> Result<()> {
    ensure!(flags & FLAGS_RESERVED == 0, "reserved flags bits in {flags:#04x}");
    ensure!(
        (flags & FLAG_CUSTOM_INITIAL != 0) == (handicap == HANDICAP_OTHER),
        "custom initial flag does not match handicap {handicap}"
    );
    ensure!(flags & FLAG_HCP == 0 || flags & FLAG_CUSTOM_INITIAL != 0, "HCP flag requires a custom initial position");
    ensure!(
        handicap != HANDICAP_OTHER || flags & (FLAG_EXTRA | FLAG_HCP) != 0,
        "custom initial position requires extra metadata or HCP"
    );
    Ok(())
}

fn validate_fields(result: u8, sente: i8, gote: i8, handicap: u8) -> Result<()> {
    ensure!(result <= 21 || result == RESULT_UNKNOWN, "invalid result code {result}");
    for (name, rank) in [("sente_rank", sente), ("gote_rank", gote)] {
        ensure!((-30..=9).contains(&rank), "{name} {rank} is out of range -30..=9");
    }
    ensure!(handicap <= 10 || handicap == HANDICAP_OTHER, "invalid handicap {handicap}");
    Ok(())
}

fn has_initial(extra: Option<&serde_json::Value>) -> bool {
    extra.and_then(|e| e.get("i")).is_some()
}

/// custom 初期局面の `extra.i` が HCP に往復可能な SFEN なら、HCP と `i` を除いた extra に分ける。
/// 往復で文字列が変わる / 詰められない局面は `None` (従来どおり extra.i に残す)。
fn split_hcp(extra: Option<&serde_json::Value>) -> Option<([u8; HCP_LEN], Option<serde_json::Value>)> {
    let mut map = extra?.as_object()?.clone();
    let sfen = map.get("i")?.as_str()?;
    let packed = hcp::pack(sfen)?;
    map.remove("i");
    let rest = (!map.is_empty()).then_some(serde_json::Value::Object(map));
    Some((packed, rest))
}

/// `Record` を raw CKF バイト列にする。
pub fn encode_raw(record: &Record) -> Result<Vec<u8>> {
    validate_fields(record.result, record.sente_rank, record.gote_rank, record.handicap)?;
    let n = record.moves.len();
    ensure!(n <= MAX_MOVES, "too many moves: {n}");
    if let Some(&bad) = record.moves.iter().find(|&&m| m > MAX_MOVE_CODE) {
        bail!("invalid move code {bad}");
    }
    if let Some(times) = &record.times {
        ensure!(times.len() == n, "times length {} != move count {n}", times.len());
    }
    let custom = record.handicap == HANDICAP_OTHER;
    ensure!(!custom || has_initial(record.extra.as_ref()), "handicap 255 (OTHER) requires extra.i");
    let (hcp, wire_extra) = match custom.then(|| split_hcp(record.extra.as_ref())).flatten() {
        Some((packed, rest)) => (Some(packed), rest),
        None => (None, record.extra.clone()),
    };
    let extra = match &wire_extra {
        Some(value) => {
            let json = serde_json::to_vec(value)?;
            ensure!(json.len() <= MAX_EXTRA_BYTES, "extra metadata too large");
            // decode できない CKF を書き出さないよう、同じパーサーで読めることを確かめる。
            parse_extra(&json)?;
            Some(json)
        }
        None => None,
    };
    let flags = [
        (record.times.is_some(), FLAG_TIMES),
        (record.clock.is_some(), FLAG_CLOCK),
        (extra.is_some(), FLAG_EXTRA),
        (custom, FLAG_CUSTOM_INITIAL),
        (hcp.is_some(), FLAG_HCP),
    ]
    .into_iter()
    .filter(|&(on, _)| on)
    .fold(0, |acc, (_, bit)| acc | bit);

    let mut out = Vec::with_capacity(HEADER_LEN + 8 + n * 3);
    out.extend_from_slice(&[
        VERSION,
        flags,
        record.result,
        record.sente_rank as u8,
        record.gote_rank as u8,
        record.handicap,
    ]);
    if let Some(c) = &record.clock {
        clock::write_clock(&mut out, c)?;
    }
    if let Some(packed) = &hcp {
        out.extend_from_slice(packed);
    }
    write_varint(&mut out, n as u64);
    for m in &record.moves {
        out.extend_from_slice(&m.to_le_bytes());
    }
    for &t in record.times.iter().flatten() {
        write_varint(&mut out, u64::from(t));
    }
    if let Some(json) = extra {
        write_varint(&mut out, json.len() as u64);
        out.extend_from_slice(&json);
    }
    Ok(out)
}

/// raw CKF バイト列を `Record` にする。不正な入力や [`MAX_RAW_SIZE`] 超過はエラー。
pub fn decode_raw(bytes: &[u8]) -> Result<Record> {
    ensure!(bytes.len() <= MAX_RAW_SIZE, "raw CKF exceeds {MAX_RAW_SIZE} bytes");
    let header = Header::parse(bytes)?;
    let mut pos = HEADER_LEN;
    let clock = if header.flags & FLAG_CLOCK != 0 { Some(clock::read_clock(bytes, &mut pos)?) } else { None };
    let hcp_sfen = if header.has_hcp() { Some(read_hcp(bytes, &mut pos)?) } else { None };
    let moves = read_moves(bytes, &mut pos)?;
    let times = if header.flags & FLAG_TIMES != 0 {
        let times =
            (0..moves.len()).map(|_| read_varint(bytes, &mut pos, 32).map(|t| t as u32)).collect::<Result<Vec<_>>>()?;
        Some(times)
    } else {
        None
    };
    let mut extra = if header.has_extra() { Some(read_extra(bytes, &mut pos)?) } else { None };
    ensure!(pos == bytes.len(), "{} trailing bytes", bytes.len() - pos);
    if let Some(sfen) = hcp_sfen {
        ensure!(!matches!(&extra, Some(serde_json::Value::Object(m)) if m.is_empty()), "empty HCP extra section");
        let map = match extra.get_or_insert_with(|| serde_json::json!({})) {
            serde_json::Value::Object(map) => map,
            _ => bail!("extra must be a JSON object when HCP is present"),
        };
        ensure!(!map.contains_key("i"), "extra.i duplicates the HCP position");
        map.insert("i".into(), serde_json::Value::String(sfen));
    }
    ensure!(header.handicap != HANDICAP_OTHER || has_initial(extra.as_ref()), "handicap 255 (OTHER) requires extra.i");
    Ok(Record {
        result: header.result,
        sente_rank: header.sente_rank,
        gote_rank: header.gote_rank,
        handicap: header.handicap,
        clock,
        moves,
        times,
        extra,
    })
}

/// 32 バイトの HCP を読んで SFEN にする。
fn read_hcp(bytes: &[u8], pos: &mut usize) -> Result<String> {
    let end = pos.checked_add(HCP_LEN).filter(|&e| e <= bytes.len()).ok_or_else(|| anyhow!("truncated HCP"))?;
    let packed: [u8; HCP_LEN] = bytes[*pos..end].try_into()?;
    *pos = end;
    hcp::unpack(&packed)
}

/// 手数 varint と手コード列を読む。
fn read_moves(bytes: &[u8], pos: &mut usize) -> Result<Vec<u16>> {
    let count = read_varint(bytes, pos, 32)? as usize;
    ensure!(count <= MAX_MOVES, "too many moves: {count}");
    let end = count
        .checked_mul(2)
        .and_then(|len| pos.checked_add(len))
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| anyhow!("truncated moves"))?;
    let mut moves = Vec::with_capacity(count);
    for &chunk in bytes[*pos..end].as_chunks::<2>().0 {
        let code = u16::from_le_bytes(chunk);
        ensure!(code <= MAX_MOVE_CODE, "invalid move code {code}");
        moves.push(code);
    }
    *pos = end;
    Ok(moves)
}

/// バイト長 varint + JSON の付加メタデータを読む。
fn read_extra(bytes: &[u8], pos: &mut usize) -> Result<serde_json::Value> {
    let len = read_varint(bytes, pos, 32)? as usize;
    ensure!(len > 0 && len <= MAX_EXTRA_BYTES, "invalid metadata length {len}");
    let end = pos.checked_add(len).filter(|&e| e <= bytes.len()).ok_or_else(|| anyhow!("truncated metadata"))?;
    let value = parse_extra(&bytes[*pos..end])?;
    *pos = end;
    Ok(value)
}

/// 付加メタデータの JSON を読む (encode の検証と decode で共用。入れ子の深さ上限も同じ)。
fn parse_extra(json: &[u8]) -> Result<serde_json::Value> {
    serde_json::from_slice(json).map_err(|e| anyhow!("invalid metadata JSON: {e}"))
}
