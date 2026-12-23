use super::*;
use crate::{Clock, TimeControl};
use serde_json::json;

fn sample() -> Record {
    Record {
        result: 8,
        sente_rank: -3,
        gote_rank: 4,
        moves: vec![0x266E, 0x0CD2],
        times: Some(vec![5, 10]),
        ..Record::default()
    }
}

fn ten_minutes() -> Clock {
    Clock::symmetric(TimeControl { main_ms: 600_000, ..TimeControl::default() })
}

#[test]
fn spec_vectors() {
    let r = Record { result: 1, sente_rank: 1, gote_rank: -1, ..sample() };
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(bytes, [1, 0x01, 1, 1, 0xFF, 0, 2, 0x6E, 0x26, 0xD2, 0x0C, 0x05, 0x0A]);
    assert_eq!(decode_raw(&bytes).unwrap(), r);

    // clock は handicap の直後、手数の前。times なしなら何も補わない。
    let r = Record { clock: Some(ten_minutes()), times: None, ..r };
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(bytes, [1, 0x02, 1, 1, 0xFF, 0, 0x01, 0xD8, 0x04, 2, 0x6E, 0x26, 0xD2, 0x0C]);
    assert_eq!(decode_raw(&bytes).unwrap(), r);

    // extra のみ (times なし) は 0 秒を補わない。
    let r = Record { clock: None, extra: Some(json!({"a": 1})), ..r };
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(&bytes[..2], [1, 0x04]);
    assert_eq!(&bytes[7..11], [0x6E, 0x26, 0xD2, 0x0C]);
    assert_eq!(&bytes[11..], b"\x07{\"a\":1}");
    assert_eq!(decode_raw(&bytes).unwrap(), r);

    let empty = encode_raw(&Record::default()).unwrap();
    assert_eq!(empty, [1, 0, 255, 0, 0, 0, 0]);
}

#[test]
fn roundtrip_variants() {
    let custom =
        Record { handicap: HANDICAP_OTHER, extra: Some(json!({"i": "4k4/9/9/9/9/9/9/4G4/4K4 b -"})), ..sample() };
    let asym = Record {
        clock: Some(Clock {
            sente: Some(TimeControl { main_ms: 1_500, byoyomi_ms: 0, increment_ms: 2_000 }),
            gote: None,
        }),
        ..sample()
    };
    let mut everything = custom.clone();
    everything.clock = Some(ten_minutes());
    let no_moves_times = Record { moves: vec![], times: Some(vec![]), ..Record::default() };
    for r in [sample(), custom, asym, everything, no_moves_times] {
        let bytes = encode_raw(&r).unwrap();
        assert_eq!(bytes[0], VERSION);
        assert_eq!(decode_raw(&bytes).unwrap(), r, "{bytes:02x?}");
    }
    let flags = |r: &Record| encode_raw(r).unwrap()[1];
    let mut r = sample();
    r.handicap = HANDICAP_OTHER;
    r.clock = Some(ten_minutes());
    r.extra = Some(json!({"i": "x"}));
    assert_eq!(flags(&r), 0x0F);
}

#[test]
fn rejects_malformed() {
    let mut r = sample();
    r.clock = Some(ten_minutes());
    r.extra = Some(json!({"a": 1}));
    let good = encode_raw(&r).unwrap();
    // どこで切っても (flags が存在を宣言しているので) エラー
    for cut in 0..good.len() {
        assert!(decode_raw(&good[..cut]).is_err(), "cut {cut}");
    }
    let mut bad = good.clone();
    bad.push(0);
    assert!(decode_raw(&bad).is_err());
    for flags in [0x10, 0x20, 0x40, 0x80] {
        let mut bad = good.clone();
        bad[1] |= flags;
        assert!(decode_raw(&bad).is_err(), "flags {flags:#x}");
    }
    // 予約 flags のある空レコード
    assert!(decode_raw(&[1, 0x20, 255, 0, 0, 0, 0]).is_err());
    // HCP flag は custom 専用
    assert!(decode_raw(&[1, 0x10, 255, 0, 0, 0, 0]).is_err());
    // custom initial と handicap の不一致
    assert!(decode_raw(&[1, 0x08, 255, 0, 0, 0, 0]).is_err());
    assert!(decode_raw(&[1, 0x00, 255, 0, 0, 255, 0]).is_err());
    // handicap 255 で extra なし / extra.i なし
    assert!(decode_raw(&[1, 0x08, 255, 0, 0, 255, 0]).is_err());
    let mut no_i = vec![1, 0x0C, 255, 0, 0, 255, 0, 2];
    no_i.extend_from_slice(b"{}");
    assert!(decode_raw(&no_i).is_err());
    // clock flag ありで clock の両側不明
    assert!(decode_raw(&[1, 0x02, 255, 0, 0, 0, 0x08, 0x20, 0x20, 0]).is_err());
    // times flag あり、手数 1 で times 欠落
    assert!(decode_raw(&[1, 0x01, 255, 0, 0, 0, 1, 0, 0]).is_err());
    // v1 以外のバージョン (旧プロトタイプの 2 を含む) は拒否
    for version in [0, 2, 3, 255] {
        let mut bad = good.clone();
        bad[0] = version;
        let err = decode_raw(&bad).unwrap_err().to_string();
        assert!(err.contains("version"), "{version}: {err}");
        assert!(Header::parse(&bad).is_err());
    }
}

#[test]
fn encode_validates() {
    let mut r = sample();
    r.times = Some(vec![1]);
    assert!(encode_raw(&r).is_err());
    let mut r = sample();
    r.moves[0] = 13689;
    assert!(encode_raw(&r).is_err());
    let mut r = sample();
    r.handicap = HANDICAP_OTHER;
    assert!(encode_raw(&r).is_err());
    r.extra = Some(json!({"h": {}}));
    assert!(encode_raw(&r).is_err());
    let mut r = sample();
    r.clock = Some(Clock::default());
    assert!(encode_raw(&r).is_err());
    let mut r = sample();
    r.result = 22;
    assert!(encode_raw(&r).is_err());
}

#[test]
fn header_parse_reports_wire_fields() {
    let mut r = sample();
    r.clock = Some(ten_minutes());
    let bytes = encode_raw(&r).unwrap();
    assert_eq!(
        Header::parse(&bytes).unwrap(),
        Header {
            version: VERSION,
            flags: FLAG_TIMES | FLAG_CLOCK,
            result: 8,
            sente_rank: -3,
            gote_rank: 4,
            handicap: 0,
        }
    );
    assert!(Header::parse(&bytes[..HEADER_LEN - 1]).is_err());
    // 範囲外のヘッダ値
    for (i, v) in [(2, 22), (3, 10), (4, 0xE1), (5, 11)] {
        let mut bad = bytes.clone();
        bad[i] = v;
        assert!(Header::parse(&bad).is_err(), "byte {i} = {v}");
        assert!(decode_raw(&bad).is_err(), "byte {i} = {v}");
    }
}

#[test]
fn encode_rejects_extra_the_decoder_cannot_read() {
    let nested = |depth| (0..depth).fold(json!(0), |inner, _| json!([inner]));
    // serde_json の再帰上限 (128) の手前は往復でき、超える値は書き出さない。
    let ok = Record { extra: Some(nested(127)), ..sample() };
    assert_eq!(decode_raw(&encode_raw(&ok).unwrap()).unwrap(), ok);
    for depth in [128, 200] {
        let err = encode_raw(&Record { extra: Some(nested(depth)), ..sample() }).unwrap_err().to_string();
        assert!(err.contains("metadata JSON"), "{depth}: {err}");
    }
    // HCP に i を分けても、残りの extra は同じように検証する。
    let sfen = "4k4/9/9/9/9/9/9/4G4/4K4 b -";
    let deep = Record { handicap: HANDICAP_OTHER, extra: Some(json!({"i": sfen, "x": nested(127)})), ..sample() };
    assert!(encode_raw(&deep).is_err());
}
