//! `ckf batch` の結合テスト (入力はすべて合成データ)。

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use ckf::Record;
use parquet::data_type::{ByteArray, ByteArrayType, Int32Type};
use parquet::file::properties::WriterProperties;
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

/// 飛車を往復させるだけの合法な `len` 手。
fn shuffle_moves(len: usize) -> Vec<u16> {
    let cycle = [(0, (2, 8), (3, 8)), (1, (8, 2), (7, 2)), (0, (3, 8), (2, 8)), (1, (7, 2), (8, 2))];
    let mut moves = vec![json!({})];
    moves.extend(cycle.iter().cycle().take(len).map(|&(color, from, to)| {
        json!({"move": {
            "color": color, "piece": "HI",
            "from": {"x": from.0, "y": from.1}, "to": {"x": to.0, "y": to.1},
        }})
    }));
    let record = ckf::jkf::from_jkf(&json!({"header": {}, "moves": moves})).unwrap();
    assert_eq!(record.moves.len(), len);
    record.moves
}

/// 速い設定の Brotli で圧縮する (debug ビルドで多数の局を作るため)。
fn pack(record: &Record) -> Vec<u8> {
    let mut out = Vec::new();
    let mut writer = brotli::CompressorWriter::new(&mut out, 4096, 1, 16);
    writer.write_all(&ckf::encode_raw(record).unwrap()).unwrap();
    writer.flush().unwrap();
    drop(writer);
    out
}

/// `count` 局を作る。消費時間に通し番号を入れるので全局の出力が異なる。
/// ときどき長い局を混ぜ、並列処理の完了順が入れ替わるようにする。
fn games(count: usize) -> Vec<Vec<u8>> {
    let long = shuffle_moves(1500);
    (0..count)
        .map(|i| {
            let len = if i % 251 == 0 { long.len() } else { 1 + i % 4 };
            pack(&Record {
                moves: long[..len].to_vec(),
                times: Some(vec![u32::try_from(i).unwrap(); len]),
                ..Record::default()
            })
        })
        .collect()
}

fn jsonl(blobs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for blob in blobs {
        serde_json::to_writer(&mut out, &ckf::decode_to_jkf(blob).unwrap()).unwrap();
        out.push(b'\n');
    }
    out
}

fn put(dir: &TempDir, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, data).unwrap();
    path
}

/// 非圧縮 Parquet を書く。`ckf` 列は名前で選ばれることを確かめるため 2 列目に置く。
fn put_parquet(dir: &TempDir, name: &str, groups: &[&[Vec<u8>]]) -> PathBuf {
    let path = dir.path().join(name);
    let schema = parse_message_type("message schema { REQUIRED INT32 id; REQUIRED BINARY ckf; }").unwrap();
    let props = WriterProperties::builder().build();
    let mut writer =
        SerializedFileWriter::new(File::create(&path).unwrap(), Arc::new(schema), Arc::new(props)).unwrap();
    for blobs in groups {
        let mut group = writer.next_row_group().unwrap();

        let ids: Vec<i32> = (0..i32::try_from(blobs.len()).unwrap()).collect();
        let mut column = group.next_column().unwrap().unwrap();
        column.typed::<Int32Type>().write_batch(&ids, None, None).unwrap();
        column.close().unwrap();

        let values: Vec<ByteArray> = blobs.iter().map(|b| ByteArray::from(b.clone())).collect();
        let mut column = group.next_column().unwrap().unwrap();
        column.typed::<ByteArrayType>().write_batch(&values, None, None).unwrap();
        column.close().unwrap();

        group.close().unwrap();
    }
    writer.close().unwrap();
    path
}

fn batch(inputs: &[&Path], extra: &[&str], output: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ckf"));
    command.arg("batch").args(inputs).args(extra);
    if let Some(path) = output {
        command.arg("-o").arg(path);
    }
    command.output().unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// 行単位で比較し、失敗時は最初にずれた行番号を示す。
fn assert_jsonl(actual: &[u8], expected: &[u8], label: &str) {
    let lines = |bytes: &[u8]| bytes.split_inclusive(|&b| b == b'\n').map(<[u8]>::to_vec).collect::<Vec<_>>();
    let (actual, expected) = (lines(actual), lines(expected));
    if let Some(i) = actual.iter().zip(&expected).position(|(a, e)| a != e) {
        panic!("{label}: line {i} differs");
    }
    assert_eq!(actual.len(), expected.len(), "{label}: line count");
}

fn listing(dir: &TempDir) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    paths
}

/// 失敗し、出力ファイルも一時ファイルも残らないことを確かめる。
fn assert_rejected(dir: &TempDir, inputs: &[&Path], label: &str) {
    let output = dir.path().join("out.jsonl");
    let before = listing(dir);
    for threads in ["1", "4"] {
        let out = batch(inputs, &["-j", threads], Some(&output));
        assert!(!out.status.success(), "{label} (-j {threads}) succeeded");
        assert!(stderr(&out).starts_with("ckf:"), "{label}: {}", stderr(&out));
        assert!(!output.exists(), "{label} (-j {threads}) left an output file");
        assert_eq!(listing(dir), before, "{label} (-j {threads}) left files behind");
    }
}

#[test]
fn parallel_output_matches_serial_in_input_order() {
    let dir = tempdir().unwrap();
    let all = games(2600);
    let first = put(&dir, "first.ckf", &all[0]);
    // 大小の row group をまたいで順序が保たれること。
    let parquet = put_parquet(&dir, "middle.parquet", &[&all[1..2], &all[2..1400], &all[1400..1403], &all[1403..2598]]);
    let second = put(&dir, "second.ckf", &all[2598]);
    let last = put(&dir, "last.ckf", &all[2599]);
    let inputs = [first.as_path(), &parquet, &second, &last];
    let expected = jsonl(&all);

    let flags: [&[&str]; 5] = [&["-j", "1"], &["-j", "2"], &["--threads", "8"], &["-j", "64"], &[]];
    for (n, extra) in flags.into_iter().enumerate() {
        let out = batch(&inputs, extra, None);
        assert!(out.status.success(), "{extra:?}: {}", stderr(&out));
        assert_jsonl(&out.stdout, &expected, &format!("stdout {extra:?}"));

        let path = dir.path().join(format!("out{n}.jsonl"));
        let out = batch(&inputs, extra, Some(&path));
        assert!(out.status.success(), "{extra:?}: {}", stderr(&out));
        assert!(out.stdout.is_empty(), "-o must not write to stdout");
        assert_jsonl(&std::fs::read(&path).unwrap(), &expected, &format!("file {extra:?}"));
    }
}

#[test]
fn many_compressed_ckf_files_keep_argument_order() {
    let dir = tempdir().unwrap();
    let mut all = games(300);
    // 通常の quality 11 の出力も混ぜる。
    for blob in all.iter_mut().step_by(50) {
        *blob = ckf::encode(&ckf::decode(blob).unwrap()).unwrap();
    }
    // 引数順がファイル名順と一致しないようにする。
    let paths: Vec<PathBuf> =
        all.iter().enumerate().map(|(i, blob)| put(&dir, &format!("{:03}.ckf", 299 - i), blob)).collect();
    let inputs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let output = dir.path().join("out.jsonl");
    let out = batch(&inputs, &["--threads", "4"], Some(&output));
    assert!(out.status.success(), "{}", stderr(&out));
    let written = std::fs::read(&output).unwrap();
    assert_jsonl(&written, &jsonl(&all), "ckf files");

    for line in written.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        assert!(serde_json::from_slice::<Value>(line).unwrap()["moves"].is_array());
    }
}

#[test]
fn malformed_ckf_input_leaves_no_output() {
    let dir = tempdir().unwrap();
    let all = games(40);
    let good = put_parquet(&dir, "good.parquet", &[&all[..20], &all[20..]]);
    let valid = &all[1];
    let cases: [(&str, Vec<u8>); 4] = [
        ("garbage", b"definitely not brotli".to_vec()),
        ("empty", Vec::new()),
        ("truncated", valid[..valid.len() / 2].to_vec()),
        ("trailing", [valid.as_slice(), b"junk"].concat()),
    ];
    for (label, data) in &cases {
        assert!(ckf::decode(data).is_err(), "{label}: fixture must be invalid");
        let bad = put(&dir, &format!("{label}.ckf"), data);
        // 先に正常な局があっても出力は残さない。
        assert_rejected(&dir, &[&good, &bad], label);
    }
    let missing = dir.path().join("missing.ckf");
    assert_rejected(&dir, &[&good, &missing], "missing input");
}

#[test]
fn malformed_parquet_input_leaves_no_output() {
    let dir = tempdir().unwrap();
    let all = games(40);
    let good = put_parquet(&dir, "good.parquet", &[&all]);
    let bytes = std::fs::read(&good).unwrap();

    let garbage = put(&dir, "garbage.parquet", b"not a parquet file at all");
    assert_rejected(&dir, &[&good, &garbage], "garbage parquet");
    for cut in [0, 4, bytes.len() / 2, bytes.len() - 1] {
        let truncated = put(&dir, "truncated.parquet", &bytes[..cut]);
        assert_rejected(&dir, &[&good, &truncated], &format!("parquet cut at {cut}"));
    }

    // 2 つ目の row group の途中に壊れた値がある。
    let mut tail = all[20..].to_vec();
    let half = tail[10].len() / 2;
    tail[10].truncate(half);
    assert!(ckf::decode(&tail[10]).is_err(), "fixture must be invalid");
    let bad_value = put_parquet(&dir, "bad-value.parquet", &[&all[..20], &tail]);
    assert_rejected(&dir, &[&bad_value], "truncated value in parquet");
}

#[test]
fn parquet_without_binary_ckf_column_is_rejected() {
    let dir = tempdir().unwrap();
    for (label, column) in [("other name", "BINARY data"), ("wrong type", "INT32 ckf")] {
        let path = dir.path().join("schema.parquet");
        let schema = parse_message_type(&format!("message schema {{ REQUIRED {column}; }}")).unwrap();
        let props = Arc::new(WriterProperties::builder().build());
        let mut writer = SerializedFileWriter::new(File::create(&path).unwrap(), Arc::new(schema), props).unwrap();
        let mut group = writer.next_row_group().unwrap();
        let mut col = group.next_column().unwrap().unwrap();
        if column.starts_with("INT32") {
            col.typed::<Int32Type>().write_batch(&[1], None, None).unwrap();
        } else {
            col.typed::<ByteArrayType>().write_batch(&[ByteArray::from(games(1).remove(0))], None, None).unwrap();
        }
        col.close().unwrap();
        group.close().unwrap();
        writer.close().unwrap();
        assert_rejected(&dir, &[&path], label);
    }
}

#[test]
fn existing_output_is_preserved() {
    let dir = tempdir().unwrap();
    let all = games(2);
    let good = put(&dir, "good.ckf", &all[0]);
    let bad = put(&dir, "bad.ckf", b"definitely not brotli");
    let output = put(&dir, "out.jsonl", b"keep me\n");
    let before = listing(&dir);

    for inputs in [vec![good.as_path()], vec![good.as_path(), bad.as_path()]] {
        for threads in ["1", "4"] {
            let out = batch(&inputs, &["-j", threads], Some(&output));
            assert!(!out.status.success(), "overwrote an existing file");
            assert!(stderr(&out).starts_with("ckf:"), "{}", stderr(&out));
            assert_eq!(std::fs::read(&output).unwrap(), b"keep me\n");
            assert_eq!(listing(&dir), before);
        }
    }
    // 出力に入力自身を指定しても壊さない。
    let out = batch(&[&good], &[], Some(&good));
    assert!(!out.status.success());
    assert_eq!(std::fs::read(&good).unwrap(), all[0]);
}

#[test]
fn zero_threads_is_rejected() {
    let dir = tempdir().unwrap();
    let good = put(&dir, "good.ckf", &games(1)[0]);
    let output = dir.path().join("out.jsonl");
    for flag in ["-j", "--threads"] {
        for target in [None, Some(output.as_path())] {
            let out = batch(&[&good], &[flag, "0"], target);
            assert!(!out.status.success(), "{flag} 0 was accepted");
            assert!(out.stdout.is_empty());
            assert!(stderr(&out).contains("threads"), "{}", stderr(&out));
            assert!(!output.exists());
        }
    }
}
