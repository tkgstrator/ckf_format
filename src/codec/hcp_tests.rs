use super::*;
use crate::{Clock, TimeControl};
use serde_json::json;

const SFEN: &str = "4k4/9/9/9/9/9/9/4G4/4K4 b -";

fn custom(extra: serde_json::Value) -> Record {
    Record {
        result: 8,
        handicap: HANDICAP_OTHER,
        moves: vec![0x266E, 0x0CD2],
        times: Some(vec![5, 10]),
        extra: Some(extra),
        ..Record::default()
    }
}

fn clock() -> Clock {
    Clock::symmetric(TimeControl { main_ms: 600_000, ..TimeControl::default() })
}

#[test]
fn packs_sfen_only_extra_without_extra_section() {
    let r = custom(json!({"i": SFEN}));
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(bytes[1], FLAG_TIMES | FLAG_CUSTOM_INITIAL | FLAG_HCP);
    assert_eq!(bytes.len(), HEADER_LEN + 32 + 1 + 4 + 2);
    assert_eq!(bytes[HEADER_LEN..HEADER_LEN + 32], hcp::pack(SFEN).unwrap());
    let header = Header::parse(&bytes).unwrap();
    assert!(header.has_hcp() && !header.has_extra());
    assert_eq!(decode_raw(&bytes).unwrap(), r);
}

#[test]
fn clock_hcp_and_rest_of_extra_roundtrip() {
    let mut r = custom(json!({"i": SFEN, "a": 1}));
    r.clock = Some(clock());
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(bytes[1], 0x1F, "times+clock+extra+custom+hcp");
    // clock の直後に HCP が来て、extra から i は消える。
    let mut pos = HEADER_LEN;
    clock::read_clock(&bytes, &mut pos).unwrap();
    assert_eq!(bytes[pos..pos + 32], hcp::pack(SFEN).unwrap());
    assert!(bytes.ends_with(b"\x07{\"a\":1}"));
    assert!(!String::from_utf8_lossy(&bytes).contains("\"i\""));
    assert_eq!(decode_raw(&bytes).unwrap(), r);
}

#[test]
fn unpackable_positions_fall_back_to_extra_i() {
    for extra in
        [json!({"i": "x"}), json!({"i": "9/9/9/9/9/9/9/9/9 b -"}), json!({"i": {"board": []}}), json!({"i": null})]
    {
        let r = custom(extra);
        let bytes = encode_raw(&r).unwrap();
        assert_eq!(bytes[1], FLAG_TIMES | FLAG_EXTRA | FLAG_CUSTOM_INITIAL);
        assert_eq!(decode_raw(&bytes).unwrap(), r);
    }
}

#[test]
fn reads_legacy_extra_i_sfen_with_non_hcp_flags() {
    // 旧 v1 (HCP なし) の custom + extra.i は有効 SFEN でもそのまま読める。
    let json = format!("{{\"i\":\"{SFEN}\"}}");
    let mut bytes = vec![1, 0x0C, 255, 0, 0, 255, 0];
    bytes.push(json.len() as u8);
    bytes.extend_from_slice(json.as_bytes());
    let r = decode_raw(&bytes).unwrap();
    assert_eq!(r.extra, Some(json!({"i": SFEN})));
}

#[test]
fn non_custom_never_uses_hcp() {
    let r = Record { extra: Some(json!({"i": SFEN})), ..Record::default() };
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(bytes[1], FLAG_EXTRA);
}

fn hcp_bytes(flags: u8, extra: Option<&[u8]>) -> Vec<u8> {
    let mut b = vec![1, flags, 255, 0, 0, 255];
    b.extend_from_slice(&hcp::pack(SFEN).unwrap());
    b.push(0);
    if let Some(e) = extra {
        b.push(e.len() as u8);
        b.extend_from_slice(e);
    }
    b
}

#[test]
fn rejects_malformed_hcp() {
    let good = hcp_bytes(0x18, None);
    assert_eq!(decode_raw(&good).unwrap().extra, Some(json!({"i": SFEN})));
    for cut in 0..good.len() {
        assert!(decode_raw(&good[..cut]).is_err(), "cut {cut}");
    }
    // HCP flag だけで custom でない / handicap 不一致
    let mut bad = good.clone();
    bad[1] = 0x10;
    assert!(decode_raw(&bad).is_err());
    bad = good.clone();
    bad[5] = 0;
    assert!(decode_raw(&bad).is_err());
    // 不正な HCP (全ビット 1)
    bad = good.clone();
    bad[HEADER_LEN..HEADER_LEN + 32].fill(0xFF);
    assert!(decode_raw(&bad).is_err());
    // 重複 i / 非 object の extra / 予約ビット
    assert!(decode_raw(&hcp_bytes(0x1C, Some(br#"{"i":"x"}"#))).is_err());
    assert!(decode_raw(&hcp_bytes(0x1C, Some(b"[1]"))).is_err());
    assert!(decode_raw(&hcp_bytes(0x1C, Some(b"null"))).is_err());
    assert!(decode_raw(&hcp_bytes(0x1C, Some(b"{}"))).is_err());
    assert!(decode_raw(&hcp_bytes(0x1C, Some(br#"{"a":1}"#))).is_ok());
    bad = good.clone();
    bad[1] |= 0x20;
    assert!(decode_raw(&bad).is_err());
    // 末尾ゴミ
    bad = good;
    bad.push(0);
    assert!(decode_raw(&bad).is_err());
}

#[test]
fn jkf_roundtrip_through_hcp_wire() {
    let mut r = custom(json!({"i": SFEN}));
    r.moves.clear();
    r.times = None;
    r.clock = Some(clock());
    let jkf = crate::jkf::to_jkf(&r).unwrap();
    assert_eq!(jkf["initial"]["preset"], "OTHER");
    let from = crate::jkf::from_jkf(&jkf).unwrap();
    assert_eq!(from.extra, Some(json!({"i": SFEN})));
    let bytes = encode_raw(&from).unwrap();
    assert_ne!(bytes[1] & FLAG_HCP, 0);
    let back = decode_raw(&bytes).unwrap();
    assert_eq!(crate::jkf::to_jkf(&back).unwrap(), jkf);
    assert_eq!(back, from);
}
