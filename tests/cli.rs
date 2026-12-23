use std::io::Write;
use std::process::{Command, Stdio};

use ckf::{Clock, Record, TimeControl};
use tempfile::tempdir;

fn sample() -> Record {
    Record {
        result: 1,
        sente_rank: 3,
        gote_rank: -2,
        moves: vec![9838, 3282],
        times: Some(vec![5, 10]),
        ..Record::default()
    }
}

fn with_clock() -> Record {
    Record {
        clock: Some(Clock { sente: Some(TimeControl { main_ms: 180_000, ..TimeControl::default() }), gote: None }),
        ..sample()
    }
}

/// `sample()` の raw CKF v1 (flags = times)。
const V1_RAW: [u8; 13] = [1, 0x01, 1, 3, 0xFE, 0, 2, 0x6E, 0x26, 0xD2, 0x0C, 0x05, 0x0A];

fn run(args: &[&str], stdin: &[u8]) -> (bool, Vec<u8>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ckf"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // 入力を読まずに終了するコマンドでは EPIPE になり得る。
    let _ = child.stdin.take().unwrap().write_all(stdin);
    let out = child.wait_with_output().unwrap();
    (out.status.success(), out.stdout, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn inspect_reports_header_for_brotli_and_raw() {
    let record = with_clock();
    let (ok, out, err) = run(&["inspect"], &ckf::encode(&record).unwrap());
    assert!(ok, "{err}");
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["header"]["version"], 1);
    assert_eq!(json["header"]["flags"], 0x03, "times + clock");
    assert_eq!(json["header"]["sente_rank"], 3);
    assert_eq!(json["header"]["gote_rank"], -2);
    assert_eq!(json["header"]["result"], 1);
    assert!(json.get("legacy").is_none());
    assert_eq!(
        json["clock"],
        serde_json::json!({
            "sente": {"main_ms": 180000, "byoyomi_ms": 0, "increment_ms": 0},
            "gote": null,
        })
    );
    assert_eq!(json["moves"], 2);
    assert_eq!(json["has_times"], true);

    let (ok, out, err) = run(&["inspect", "--raw"], &ckf::encode_raw(&sample()).unwrap());
    assert!(ok, "{err}");
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["moves"], 2);
    assert_eq!(json["clock"], serde_json::Value::Null);
}

#[test]
fn inspect_reports_v1_vector_header() {
    assert_eq!(ckf::encode_raw(&sample()).unwrap(), V1_RAW);
    let mut brotli_v1 = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(&mut brotli_v1, 4096, 11, 22);
        w.write_all(&V1_RAW).unwrap();
    }
    for (args, input) in [(&["inspect", "--raw"][..], &V1_RAW[..]), (&["inspect"][..], &brotli_v1[..])] {
        let (ok, out, err) = run(args, input);
        assert!(ok, "{err}");
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            json["header"],
            serde_json::json!({
                "version": 1, "flags": 1, "result": 1,
                "sente_rank": 3, "gote_rank": -2, "handicap": 0,
            })
        );
        assert_eq!(json["clock"], serde_json::Value::Null);
        assert_eq!(json["moves"], 2);
        assert_eq!(json["has_times"], true);
        assert_eq!(json["has_extra"], false);
        assert_eq!(json["has_hcp"], false);
        assert_eq!(json["raw_bytes"], 13);
    }
}

#[test]
fn decode_v1_vector_then_encode_reproduces_bytes() {
    let (ok, jkf, err) = run(&["decode", "--raw"], &V1_RAW);
    assert!(ok, "{err}");
    let value: serde_json::Value = serde_json::from_slice(&jkf).unwrap();
    assert!(value["header"].get("表題").is_none());
    // 段位と結果コードは JKF に載らないので上書き指定で戻す。
    let args = ["encode", "--raw", "--result", "1", "--sente-rank", "3", "--gote-rank", "-2"];
    let (ok, out, err) = run(&args, &jkf);
    assert!(ok, "{err}");
    assert_eq!(out, V1_RAW);
    assert_eq!(ckf::decode_raw(&out).unwrap(), sample());
}

#[test]
fn inspect_rejects_garbage() {
    let (ok, _, err) = run(&["inspect"], b"definitely not brotli");
    assert!(!ok);
    assert!(err.starts_with("ckf:"));
    let (ok, _, _) = run(&["inspect", "--raw"], &[1, 0, 0]);
    assert!(!ok);
    for version in [0u8, 2, 3] {
        let mut bad = V1_RAW;
        bad[0] = version;
        for cmd in ["inspect", "decode"] {
            let (ok, _, err) = run(&[cmd, "--raw"], &bad);
            assert!(!ok, "{cmd} accepted version {version}");
            assert!(err.contains("version"), "{err}");
        }
    }
}

#[test]
fn decode_then_encode_with_overrides_via_files_and_stdio() {
    let dir = tempdir().unwrap();
    let ckf_path = dir.path().join("in.ckf");
    let json_path = dir.path().join("out.json");
    let re_path = dir.path().join("re.ckf");
    std::fs::write(&ckf_path, ckf::encode(&sample()).unwrap()).unwrap();

    let (ok, _, err) = run(&["decode", ckf_path.to_str().unwrap(), "-o", json_path.to_str().unwrap()], b"");
    assert!(ok, "{err}");
    let jkf_bytes = std::fs::read(&json_path).unwrap();
    serde_json::from_slice::<serde_json::Value>(&jkf_bytes).unwrap();

    // ファイル入力 → ファイル出力、上書き指定
    let args = [
        "encode",
        json_path.to_str().unwrap(),
        "-o",
        re_path.to_str().unwrap(),
        "--sente-rank",
        "-5",
        "--gote-rank",
        "7",
        "--result",
        "9",
    ];
    let (ok, _, err) = run(&args, b"");
    assert!(ok, "{err}");
    let record = ckf::decode(&std::fs::read(&re_path).unwrap()).unwrap();
    assert_eq!((record.sente_rank, record.gote_rank, record.result), (-5, 7, 9));
    assert_eq!(record.moves, vec![9838, 3282]);
    assert_eq!(record.times, Some(vec![5, 10]));

    // stdin → stdout、--raw
    let (ok, out, err) = run(&["encode", "--raw"], &jkf_bytes);
    assert!(ok, "{err}");
    assert_eq!(ckf::decode_raw(&out).unwrap().moves, vec![9838, 3282]);
    let (ok, out, err) = run(&["decode", "--raw"], &out);
    assert!(ok, "{err}");
    serde_json::from_slice::<serde_json::Value>(&out).unwrap();
}

#[test]
fn encode_rejects_invalid_json_and_override() {
    let (ok, _, err) = run(&["encode"], b"{not json");
    assert!(!ok);
    assert!(err.contains("JSON"));
    let (ok, _, _) = run(&["decode", "/nonexistent/file.ckf"], b"");
    assert!(!ok);
}

#[test]
fn encode_rejects_out_of_range_override() {
    let jkf = {
        let (ok, out, err) = run(&["decode", "--raw"], &ckf::encode_raw(&sample()).unwrap());
        assert!(ok, "{err}");
        out
    };
    let (ok, _, err) = run(&["encode", "--result", "99"], &jkf);
    assert!(!ok);
    assert!(err.contains("result"));
    let (ok, _, _) = run(&["encode", "--sente-rank", "100"], &jkf);
    assert!(!ok);
}

#[test]
fn inspect_and_jkf_roundtrip_report_hcp_from_header() {
    let record = Record {
        handicap: 255,
        moves: vec![],
        times: None,
        extra: Some(serde_json::json!({"i": "4k4/9/9/9/9/9/9/4G4/4K4 b -"})),
        ..sample()
    };
    let raw = ckf::encode_raw(&record).unwrap();
    assert_eq!(raw[1], 0x08 | 0x10);
    let (ok, out, err) = run(&["inspect", "--raw"], &raw);
    assert!(ok, "{err}");
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["has_hcp"], true);
    assert_eq!(json["has_extra"], false);
    assert_eq!(json["header"]["flags"], 0x18);
    assert_eq!(json["raw_bytes"], raw.len());

    let (ok, jkf, err) = run(&["decode", "--raw"], &raw);
    assert!(ok, "{err}");
    let args = ["encode", "--raw", "--result", "1", "--sente-rank", "3", "--gote-rank", "-2"];
    let (ok, again, err) = run(&args, &jkf);
    assert!(ok, "{err}");
    assert_eq!(again, raw);
}
