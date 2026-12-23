//! 固定の CKF バイト列 → JKF の完全一致テスト。すべて合成データ。

use serde_json::{Value, json};

/// result=8 (先手投了), 3 級 / 4 段, 平手, 10 分, 4 手, 消費時間, extra。
/// ▲7六歩 △3四歩 ▲2二角成 △同銀。
const GAME: &[u8] = &[
    0x01, 0x07, 0x08, 0xFD, 0x04, 0x00, // version, flags, result, ranks, handicap
    0x01, 0xD8, 0x04, // clock: main 600 s
    0x04, // move_count
    0x6E, 0x26, // 7776FU
    0xD2, 0x0C, // 3334FU
    0x61, 0x2C, // 8822UM
    0x78, 0x0B, // 3122GI
    0x05, 0x0A, 0x3C, 0xC8, 0x01, // times: 5, 10, 60, 200
    0x2F, // extra: 47 bytes
    b'{', b'"', b'c', b'"', b':', b'{', b'"', b'3', b'"', b':', b'[', b'"', b'n', b'o', b't', b'e', b'"', b']', b'}',
    b',', b'"', b'h', b'"', b':', b'{', b'"', b'e', b'v', b'e', b'n', b't', b'"', b':', b'"', b't', b'e', b's', b't',
    b'"', b'}', b',', b'"', b's', b'"', b':', b'1', b'}',
];

fn game_jkf() -> Value {
    json!({
        "header": {"event": "test", "先手持ち時間": "600", "後手持ち時間": "600"},
        "initial": {"preset": "HIRATE"},
        "moves": [
            {},
            {
                "move": {"color": 0, "piece": "FU", "from": {"x": 7, "y": 7}, "to": {"x": 7, "y": 6}},
                "time": {"now": {"m": 0, "s": 5}, "total": {"h": 0, "m": 0, "s": 5}},
            },
            {
                "move": {"color": 1, "piece": "FU", "from": {"x": 3, "y": 3}, "to": {"x": 3, "y": 4}},
                "time": {"now": {"m": 0, "s": 10}, "total": {"h": 0, "m": 0, "s": 10}},
            },
            {
                "move": {
                    "color": 0, "piece": "KA", "from": {"x": 8, "y": 8}, "to": {"x": 2, "y": 2},
                    "promote": true, "capture": "KA",
                },
                "time": {"now": {"m": 1, "s": 0}, "total": {"h": 0, "m": 1, "s": 5}},
                "comments": ["note"],
            },
            {
                "move": {
                    "color": 1, "piece": "GI", "from": {"x": 3, "y": 1}, "to": {"x": 2, "y": 2},
                    "same": true, "capture": "UM",
                },
                "time": {"now": {"m": 3, "s": 20}, "total": {"h": 0, "m": 3, "s": 30}},
            },
            {
                "special": "TORYO",
                "time": {"now": {"m": 0, "s": 0}, "total": {"h": 0, "m": 1, "s": 5}},
            },
        ],
    })
}

#[test]
fn raw_bytes_decode_to_exact_jkf() {
    assert_eq!(ckf::decode_raw_to_jkf(GAME).unwrap(), game_jkf());
    let record = ckf::decode_raw(GAME).unwrap();
    assert_eq!((record.sente_rank, record.gote_rank), (-3, 4));
    assert_eq!(ckf::encode_raw(&record).unwrap(), GAME);
}

#[test]
fn brotli_bytes_decode_to_exact_jkf() {
    // 上と同じレコードを、無圧縮メタブロックの Brotli (RFC 7932) として手で組み立てる。
    // WBITS=16 (1 bit 0), ISLAST=0, MNIBBLES=4, MLEN-1 (16 bit), ISUNCOMPRESSED=1, 0 埋め。
    let header = (GAME.len() as u32 - 1) << 4 | 1 << 20;
    let mut packed = header.to_le_bytes()[..3].to_vec();
    packed.extend_from_slice(GAME);
    packed.push(0x03); // ISLAST=1, ISLASTEMPTY=1
    assert_eq!(ckf::decode_to_jkf(&packed).unwrap(), game_jkf());
    assert_eq!(ckf::decode_to_jkf(&ckf::encode_from_jkf(&game_jkf()).unwrap()).unwrap(), game_jkf());
}

#[test]
fn hcp_bytes_decode_to_custom_initial_position() {
    // cshogi 1.3.4 で独立に生成した HCP。後手番、先手の持ち駒に角 1 枚。
    let hcp = "59a449210cd767217e8e8d222caf427814c2ab109e4d112cd75f211c9342183e";
    let mut raw = vec![1, 0x18, 255, 0, 0, 255];
    raw.extend((0..32).map(|i| u8::from_str_radix(&hcp[i * 2..i * 2 + 2], 16).unwrap()));
    raw.push(0);
    let jkf = ckf::decode_raw_to_jkf(&raw).unwrap();
    assert_eq!(jkf["initial"]["preset"], "OTHER");
    let data = &jkf["initial"]["data"];
    assert_eq!(data["color"], 1);
    assert_eq!(data["hands"][0]["KA"], 1);
    assert_eq!(data["board"][1][1], json!({"color": 0, "kind": "UM"}));
    assert_eq!(jkf["moves"], json!([{}]));
}

#[test]
fn hostile_input_never_panics() {
    // 1 バイト置換と切り詰めをすべて試す。成功・失敗は問わず、panic しないこと。
    for i in 0..GAME.len() {
        assert!(ckf::decode_raw_to_jkf(&GAME[..i]).is_err(), "cut {i}");
        for value in 0..=255 {
            let mut bytes = GAME.to_vec();
            bytes[i] = value;
            let _ = ckf::decode_raw_to_jkf(&bytes);
        }
    }
    let _ = ckf::decode_to_jkf(GAME);
}

#[test]
fn oversized_input_is_rejected() {
    // 宣言された手数・メタデータ長が巨大でも確保前に拒否する。
    let huge_moves = [1, 0, 255, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F];
    assert!(ckf::decode_raw(&huge_moves).is_err());
    let huge_extra = [1, 4, 255, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F];
    assert!(ckf::decode_raw(&huge_extra).is_err());
    assert!(ckf::decode_raw(&vec![0; ckf::MAX_RAW_SIZE + 1]).is_err());
    assert!(ckf::decode(&vec![0; ckf::MAX_BROTLI_INPUT + 1]).is_err());
    // extra による moves 配列の水増しにも上限がある。
    for extra in [&br#"{"n":9999999999}"#[..], br#"{"d":{"99999999999":1}}"#] {
        let mut raw = vec![1, 4, 255, 0, 0, 0, 0, extra.len() as u8];
        raw.extend_from_slice(extra);
        assert!(ckf::decode_raw_to_jkf(&raw).is_err());
    }
}
