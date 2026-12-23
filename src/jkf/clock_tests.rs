use super::clock::{format_time, parse_time};
use super::{from_jkf, to_jkf};
use crate::{Clock, Record, TimeControl, codec};
use serde_json::{Value, json};

fn timed() -> Value {
    serde_json::from_str::<Value>(include_str!("testdata/tsshogi.json")).unwrap()["timed"].clone()
}

fn tc(main: u64, byoyomi: u64, increment: u64) -> TimeControl {
    TimeControl { main_ms: main, byoyomi_ms: byoyomi, increment_ms: increment }
}

/// ヘッダ差し替え → Record → (CKF) → JKF が完全一致する。
fn round_trip(header: Value) -> Record {
    let mut jkf = timed();
    jkf["header"] = header;
    let record = from_jkf(&jkf).unwrap();
    assert_eq!(to_jkf(&record).unwrap(), jkf);
    let wire = codec::decode_raw(&codec::encode_raw(&record).unwrap()).unwrap();
    assert_eq!(to_jkf(&wire).unwrap(), jkf, "after codec: {record:?}");
    record
}

#[test]
fn parses_csa_v3_v2_and_bare_seconds() {
    assert_eq!(parse_time("180"), Some(tc(180_000, 0, 0)));
    assert_eq!(parse_time("600+10+5"), Some(tc(600_000, 10_000, 5_000)));
    assert_eq!(parse_time("0+30"), Some(tc(0, 30_000, 0)));
    assert_eq!(parse_time("600.5+0.25+0.001"), Some(tc(600_500, 250, 1)));
    assert_eq!(parse_time("00:10+30"), Some(tc(600_000, 30_000, 0)));
    assert_eq!(parse_time("01:30+00"), Some(tc(5_400_000, 0, 0)));
    for bad in [
        "",
        "+",
        "1+",
        "+1",
        "1.",
        ".5",
        "1.2345",
        "-1",
        "1+2+3+4",
        "abc",
        "1e3",
        " 1",
        "0:5",
        "00:60+00",
        "00:10+x",
        "99999999999999999999",
        "18446744073709551.616",
    ] {
        assert_eq!(parse_time(bad), None, "{bad:?}");
    }
    assert_eq!(parse_time("18446744073709551"), Some(tc(18_446_744_073_709_551_000, 0, 0)));
}

#[test]
fn formats_canonically() {
    assert_eq!(format_time(&tc(180_000, 0, 0)), "180");
    assert_eq!(format_time(&tc(0, 0, 0)), "0");
    assert_eq!(format_time(&tc(600_000, 10_000, 0)), "600+10+0");
    assert_eq!(format_time(&tc(600_500, 250, 1)), "600.5+0.25+0.001");
}

#[test]
fn canonical_headers_are_not_duplicated() {
    let r = round_trip(json!({"先手持ち時間": "180", "後手持ち時間": "600"}));
    assert_eq!(r.clock, Some(Clock { sente: Some(tc(180_000, 0, 0)), gote: Some(tc(600_000, 0, 0)) }));
    assert_eq!(r.extra.unwrap(), json!({"ns": 1}), "持ち時間は extra.h に重複しない");

    let r = round_trip(json!({"持ち時間": "600+10+0"}));
    assert_eq!(r.clock, Some(Clock::symmetric(tc(600_000, 10_000, 0))));
    assert_eq!(r.extra.unwrap(), json!({"ns": 1, "tc": 1}));
}

#[test]
fn one_side_missing_and_unknown() {
    let r = round_trip(json!({"先手持ち時間": "180"}));
    assert_eq!(r.clock.unwrap().gote, None);
    let r = round_trip(json!({"後手持ち時間": "1.5"}));
    assert_eq!(r.clock.unwrap().sente, None);
    let r = round_trip(json!({}));
    assert_eq!(r.clock, None);
    let r = round_trip(json!({"表題": "x"}));
    assert_eq!(r.clock, None);
}

#[test]
fn noncanonical_and_overriding_headers_round_trip_exactly() {
    for header in [
        json!({"先手持ち時間": "180.0", "後手持ち時間": "0180"}),
        json!({"持ち時間": "180.0"}),
        json!({"持ち時間": "00:10+30", "先手持ち時間": "300"}),
        json!({"持ち時間": "180", "先手持ち時間": "abc"}),
        json!({"持ち時間": "180", "後手持ち時間": "300", "先手持ち時間": "180"}),
        json!({"持ち時間": "abc", "先手持ち時間": "180"}),
        json!({"先手持ち時間": 180, "後手持ち時間": null}),
        json!({"先手持ち時間": "", "後手持ち時間": "180+"}),
        json!({"先手持ち時間": "99999999999999999999"}),
    ] {
        round_trip(header);
    }
    let r = round_trip(json!({"持ち時間": "00:10+30", "先手持ち時間": "300"}));
    assert_eq!(r.clock, Some(Clock { sente: Some(tc(300_000, 0, 0)), gote: Some(tc(600_000, 30_000, 0)) }));
}

#[test]
fn standalone_clock_rebuilds_header() {
    let record = Record { clock: Some(Clock { sente: Some(tc(600_000, 10_000, 0)), gote: None }), ..Record::default() };
    assert_eq!(to_jkf(&record).unwrap()["header"], json!({"先手持ち時間": "600+10+0"}));
    let both = Record { clock: Some(Clock::symmetric(tc(180_000, 0, 0))), ..Record::default() };
    let header = &to_jkf(&both).unwrap()["header"];
    assert_eq!(header, &json!({"先手持ち時間": "180", "後手持ち時間": "180"}));
}

#[test]
fn missing_times_stay_missing() {
    let mut jkf = timed();
    for m in jkf["moves"].as_array_mut().unwrap() {
        m.as_object_mut().unwrap().remove("time");
    }
    let r = from_jkf(&jkf).unwrap();
    assert_eq!(r.times, None);
    assert_eq!(to_jkf(&r).unwrap(), jkf);
    let wire = codec::decode_raw(&codec::encode_raw(&r).unwrap()).unwrap();
    assert_eq!(wire.times, None);
    assert_eq!(to_jkf(&wire).unwrap(), jkf);
}
