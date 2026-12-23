use super::board::{BLACK, Mv, Position, WHITE};
use super::{from_jkf, meta, sfen, to_jkf};
use crate::{Clock, HANDICAP_OTHER, RESULT_UNKNOWN, Record, TimeControl, codec};
use serde_json::{Value, json};

/// tsshogi 2.3.4 の `exportJKF` 形式の合成フィクスチャ (実対局ではない)。
fn fixtures() -> Value {
    serde_json::from_str(include_str!("testdata/tsshogi.json")).unwrap()
}

/// JKF → Record → (CKF バイナリ) → Record → JKF が完全一致する。
fn assert_round_trip(jkf: &Value) -> Record {
    let record = from_jkf(jkf).unwrap();
    assert_eq!(&to_jkf(&record).unwrap(), jkf);
    let wire = codec::decode_raw(&codec::encode_raw(&record).unwrap()).unwrap();
    assert_eq!(&to_jkf(&wire).unwrap(), jkf, "after codec: {record:?}");
    record
}

#[test]
fn spec_test_vectors() {
    let a = Mv::Board { from: 60, to: 59, promote: false };
    assert_eq!(a.encode(), 9838);
    assert_eq!(a.encode().to_le_bytes(), [0x6E, 0x26]);
    assert_eq!(Mv::Board { from: 20, to: 21, promote: false }.encode().to_le_bytes(), [0xD2, 0x0C]);
    assert_eq!(Mv::Drop { kind: 6, to: 80 }.encode(), 13688);
    for code in [0, 1, 9838, 13121, 13122, 13688] {
        assert_eq!(Mv::decode(code).unwrap().encode(), code);
    }
    assert!(Mv::decode(13689).is_err());
}

#[test]
fn tsshogi_fixtures_round_trip_exactly() {
    let all = fixtures();
    for (name, jkf) in all.as_object().unwrap() {
        let record = std::panic::catch_unwind(|| assert_round_trip(jkf));
        assert!(record.is_ok(), "fixture {name} failed");
    }
}

#[test]
fn timed_game_is_fully_compact() {
    let mut asymmetric = fixtures()["timed"].clone();
    asymmetric["header"]["後手持ち時間"] = json!("600");
    assert_eq!(assert_round_trip(&asymmetric).times, Some(vec![5, 10, 15, 70]));
    assert_eq!(super::seconds(&json!({"m": u64::MAX})), None);
    let jkf = fixtures()["timed"].clone();
    let r = assert_round_trip(&jkf);
    let tc = TimeControl { main_ms: 180_000, ..TimeControl::default() };
    assert_eq!(r.clock, Some(Clock::symmetric(tc)));
    assert_eq!(r.result, RESULT_UNKNOWN);
    assert_eq!(r.moves[..2], [9838, 3282]);
    assert_eq!(r.times.as_deref(), Some(&[5, 10, 15, 70][..]));
    let extra = r.extra.unwrap();
    assert!(extra.get("d").is_none() && extra.get("x").is_none(), "{extra}");
    assert_eq!(extra["h"]["表題"], json!("synthetic game"), "表題は原文のまま");
    assert!(extra["h"].get("先手持ち時間").is_none(), "clock と重複しない");
    assert_eq!(extra["ns"], json!(1));
}

#[test]
fn full_game_keeps_comments_forks_and_specials() {
    let jkf = fixtures()["full"].clone();
    let r = assert_round_trip(&jkf);
    assert_eq!(r.result, 8, "先手番で TORYO → 後手勝ち");
    let extra = r.extra.unwrap();
    assert!(extra.get("d").is_none(), "{extra}");
    assert!(extra["f"].get("3").is_some());
    assert_eq!(extra["c"]["0"], json!(["開始"]));
    assert_eq!(extra["h"]["表題"], json!("synthetic full"));
}

#[test]
fn handicaps_and_other_positions() {
    let f = fixtures();
    let ka = assert_round_trip(&f["ka"]);
    assert_eq!((ka.handicap, ka.result), (3, 9), "先手番で TIME_UP → 後手勝ち");
    assert_eq!(assert_round_trip(&f["ten"]).handicap, 10);
    let other = assert_round_trip(&f["other"]);
    assert_eq!(other.handicap, HANDICAP_OTHER);
    assert_eq!(other.result, 0, "TSUMI on gote's turn → sente wins");
    assert_eq!(other.extra.unwrap()["i"], json!("4k4/9/9/9/9/9/9/4G4/4K4 w 2G3Pr"));
    let notime = assert_round_trip(&f["notime"]);
    assert_eq!(notime.times, None, "時間が無ければ None のまま");
}

#[test]
fn bare_record_restores_terminal_special() {
    // 2 手後は先手番。TORYO は手番側の投了なので後手勝ち (8)。
    let record = Record { result: 8, moves: vec![9838, 3282], times: Some(vec![5, 10]), ..Record::default() };
    let jkf = to_jkf(&record).unwrap();
    assert_eq!(jkf["initial"], json!({"preset": "HIRATE"}));
    assert_eq!(jkf["header"], json!({}), "表題は作らない");
    let moves = jkf["moves"].as_array().unwrap();
    assert_eq!(moves.len(), 4);
    assert_eq!(moves[3]["special"], "TORYO");
    // 終局手は手番側 (先手) の累計を引き継ぐ (tsshogi と同じ)。
    assert_eq!(moves[3]["time"]["total"], json!({"h": 0, "m": 0, "s": 5}));
    assert_eq!(moves[1]["move"]["to"], json!({"x": 7, "y": 6}));
    // そのまま読み戻すと同じ Record (extra は付かない)。
    assert_eq!(from_jkf(&jkf).unwrap(), record);
    // 特殊手の無い結果 (DISCONNECT) は終局要素を出さない。
    let disconnect = to_jkf(&Record { result: 3, ..record.clone() }).unwrap();
    assert_eq!(disconnect["moves"].as_array().unwrap().len(), 3);
    // 手順も時間も無い最小レコード。
    let empty = to_jkf(&Record::default()).unwrap();
    assert_eq!(empty["moves"], json!([{}]));
}

#[test]
fn cli_result_override_keeps_original_moves() {
    // 終局 special を持たない JKF。CLI が result を後から与えても JKF は変わらない。
    let jkf = fixtures()["timed"].clone();
    let mut r = from_jkf(&jkf).unwrap();
    r.result = 1;
    r.sente_rank = 3;
    assert_eq!(to_jkf(&r).unwrap(), jkf);
}

#[test]
fn result_mapping_is_consistent() {
    for result in 0..=21u8 {
        let Some(special) = meta::result_to_special(result) else {
            continue;
        };
        // 勝者が負けた側の手番で終局する前提 (KACHI は勝者の手番)。
        let loser_to_move = if result <= 6 { WHITE } else { BLACK };
        let stm = if special == "KACHI" { loser_to_move ^ 1 } else { loser_to_move };
        assert_eq!(meta::special_to_result(special, stm), result, "{special}");
    }
    assert_eq!(meta::special_to_result("FUZUMI", BLACK), 255);
    assert_eq!(meta::result_to_special(3), None, "DISCONNECT has no JKF special");
}

#[test]
fn unknown_title_and_foreign_header_are_preserved() {
    let mut jkf = fixtures()["timed"].clone();
    jkf["header"]["表題"] = json!("某棋戦");
    let r = assert_round_trip(&jkf);
    assert_eq!(r.extra.unwrap()["h"]["表題"], json!("某棋戦"));
    let mut jkf = fixtures()["timed"].clone();
    jkf["header"].as_object_mut().unwrap().remove("表題");
    assert_round_trip(&jkf);
}

#[test]
fn irregular_jkf_falls_back_to_diffs() {
    let mut jkf = fixtures()["timed"].clone();
    jkf["moves"][2]["move"]["relative"] = json!("U"); // tsshogi が付けない relative
    jkf["moves"].as_array_mut().unwrap().push(json!({"special": "TORYO", "comments": ["後"]}));
    jkf["extra_key"] = json!(1);
    let r = assert_round_trip(&jkf);
    let extra = r.extra.unwrap();
    assert!(extra["d"].get("2").is_some());
    assert_eq!(r.result, 8);
    assert_eq!(extra["x"]["extra_key"], json!(1));

    let mut no_initial = fixtures()["timed"].clone();
    no_initial.as_object_mut().unwrap().remove("initial");
    assert_eq!(assert_round_trip(&no_initial).extra.unwrap()["xa"], json!(["initial"]));
}

#[test]
fn same_without_to_is_accepted() {
    let mut jkf = fixtures()["timed"].clone();
    let mv = jkf["moves"][4]["move"].as_object_mut().unwrap();
    mv.remove("to");
    mv.insert("same".into(), json!(true));
    let r = assert_round_trip(&jkf);
    assert_eq!(Mv::decode(r.moves[3]).unwrap().to(), 10);
}

#[test]
fn rejects_unplayable_moves() {
    let mut jkf = fixtures()["timed"].clone();
    jkf["moves"][1]["move"]["from"] = json!({"x": 5, "y": 5});
    assert!(from_jkf(&jkf).is_err());
    let bad = Record { moves: vec![40 * 81 * 2], ..Record::default() };
    assert!(to_jkf(&bad).is_err());
}

#[test]
fn board_replay_tracks_captures_promotions_and_drops() {
    let mut p = Position::preset(0).unwrap();
    for (from, to, promote) in [(60u8, 59u8, false), (20, 21, false), (70, 10, true), (18, 10, false)] {
        p.apply(Mv::Board { from, to, promote }).unwrap();
    }
    assert_eq!(p.hands[BLACK as usize][5], 1);
    assert_eq!(p.hands[WHITE as usize][5], 1);
    p.apply(Mv::Drop { kind: 5, to: 40 }).unwrap();
    assert_eq!(p.hands[BLACK as usize][5], 0);
    assert_eq!(p.color, WHITE);
    let text = sfen::write(&p);
    assert_eq!(sfen::write(&sfen::parse(&text).unwrap()), text);
    assert_eq!(
        sfen::write(&Position::preset(0).unwrap()),
        "lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b -"
    );
    assert_eq!(
        sfen::write(&Position::preset(5).unwrap()),
        "lnsgkgsn1/7b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL w -"
    );
}
