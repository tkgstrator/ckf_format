# CLI・ライブラリ・Parquet の使い方

## インストール

Rust 1.95 以上が必要です。

```sh
cargo install --git https://github.com/tkgstrator/ckf_format

# clone 済みの場合は、リポジトリのルートで
cargo install --path .
```

## CLI

| コマンド | 内容 |
|---|---|
| `ckf decode [INPUT] [-o OUTPUT] [--raw]` | CKF → JKF |
| `ckf inspect [INPUT] [--raw]` | ヘッダ・clock・手数などを JSON で表示 |
| `ckf encode [INPUT] [-o OUTPUT] [--raw]` | JKF → CKF |
| `ckf batch INPUT... [-j N] [-o PATH]` | 複数の `.ckf`・`.parquet` → JKF の JSONL（[一括変換](#一括変換batch)） |

`decode`・`inspect`・`encode` の共通事項は次のとおりです。

- `INPUT` の省略または `-` は標準入力、`-o` の省略または `-` は標準出力
- 既定では Brotli 圧縮された CKF を扱う。圧縮していない raw CKF には `--raw` を付ける
- エラーは標準エラー出力に `ckf: ...` と表示し、終了コードは 0 以外になる

### 合成データで試す

[テストベクタ](spec.md#2-手の対局) の 16 バイトから raw ファイルを作ります。

```sh
echo 01030803fe0001b401026e26d20c050a | xxd -r -p > sample.raw.ckf

ckf inspect --raw sample.raw.ckf
ckf decode --raw sample.raw.ckf -o sample.json
```

`inspect` の出力:

```json
{
  "clock": {
    "gote": {
      "byoyomi_ms": 0,
      "increment_ms": 0,
      "main_ms": 180000
    },
    "sente": {
      "byoyomi_ms": 0,
      "increment_ms": 0,
      "main_ms": 180000
    }
  },
  "has_extra": false,
  "has_hcp": false,
  "has_times": true,
  "header": {
    "flags": 3,
    "gote_rank": -2,
    "handicap": 0,
    "result": 8,
    "sente_rank": 3,
    "version": 1
  },
  "moves": 2,
  "raw_bytes": 16
}
```

`sample.json` の内容は [JKF 対応仕様の例](jkf.md#例) と同じです。

### エンコード

段級位は JKF に無いので引数で与えます。`--result` で結果コードを上書きすることもできます。

`--result` が書き換えるのはヘッダの結果コードだけです。元の JKF から `extra` に保持した終局の情報は書き換えないため、復元した JKF の終局要素（`special`）と `result` が矛盾することがあります。

```sh
ckf encode sample.json --sente-rank 3 --gote-rank -2 -o sample.ckf   # Brotli
ckf encode sample.json --sente-rank 3 --gote-rank -2 --raw -o again.raw.ckf
cmp sample.raw.ckf again.raw.ckf                                     # 一致する
```

### 一括変換（`batch`）

複数の棋譜をまとめて並列に変換し、**1 行 1 局のコンパクトな JKF**（JSONL）を出力します。

```sh
ckf batch INPUT... [-j N | --threads N] [-o PATH | --output PATH]
```

| 入力 | 条件 |
|---|---|
| `.ckf` | Brotli 圧縮された CKF（1 ファイル 1 局） |
| `.parquet` | **`UNCOMPRESSED`** で、null 不可の binary 型 `ckf` 列を持つもの（[Parquet の `ckf` 列](#parquet-の-ckf-列)） |

- 出力の順序はスレッド数によらず、指定した `INPUT` の順、Parquet 内は行の順になる
- `-j` / `--threads` はスレッド数（1 以上）。省略時は利用可能な並列数を使う
- `-o` / `--output` を省略するか `-` を指定すると標準出力に書く
- `-o` / `--output` にファイルを指定する場合は新規ファイルに限る。既存のファイルは上書きせずエラーになり、失敗時も出力ファイルを残さない
- 失敗すると終了コードは 0 以外になる。標準出力には途中までの結果が出力されている場合があるため、終了コードで成否を確認する

次の例は、[合成データで試す](#合成データで試す)・[エンコード](#エンコード)の手順で作る `sample.ckf` と、[下の手順](#合成データを書き出して取り出す)で作る `games.parquet` を使います。

```sh
ckf batch sample.ckf games.parquet -o games.jsonl
ckf batch games.parquet --threads 4 > stdout.jsonl
```

大量の棋譜を変換するときは release ビルドを推奨します。`cargo install` は既定で release ビルドになります。clone したリポジトリから直接実行する場合は `--release` を付けてください。

```sh
cargo run --release -- batch games.parquet -o release.jsonl
```

## ライブラリ

```toml
[dependencies]
ckf = { git = "https://github.com/tkgstrator/ckf_format" }
anyhow = "1"
```

```rust
fn main() -> anyhow::Result<()> {
    // テストベクタの raw CKF
    let raw = [
        0x01, 0x03, 0x08, 0x03, 0xFE, 0x00, 0x01, 0xB4, 0x01, 0x02, 0x6E, 0x26, 0xD2, 0x0C, 0x05,
        0x0A,
    ];

    let record = ckf::decode_raw(&raw)?;
    assert_eq!(record.result, 8);
    assert_eq!(record.moves, [9838, 3282]);
    assert_eq!(record.times, Some(vec![5, 10]));

    let packed = ckf::encode(&record)?; // Brotli 圧縮した CKF
    let jkf = ckf::decode_to_jkf(&packed)?; // serde_json::Value
    assert_eq!(jkf["moves"][3]["special"], "TORYO");
    Ok(())
}
```

| 関数 | 入力 → 出力 |
|---|---|
| `ckf::decode_to_jkf` | 圧縮 CKF → JKF |
| `ckf::decode_raw_to_jkf` | raw CKF → JKF |
| `ckf::decode` / `ckf::decode_raw` | 圧縮 / raw CKF → `Record` |
| `ckf::encode` / `ckf::encode_raw` | `Record` → 圧縮 / raw CKF |
| `ckf::encode_from_jkf` | JKF → 圧縮 CKF |
| `ckf::jkf::from_jkf` / `ckf::jkf::to_jkf` | JKF ↔ `Record` |

`Record` のフィールドは `result`、`sente_rank`、`gote_rank`、`handicap`、
`clock: Option<Clock>`、`moves: Vec<u16>`、`times: Option<Vec<u32>>`、
`extra: Option<serde_json::Value>` です。

## Parquet の `ckf` 列

複数の対局は、1 行 1 局の Parquet にまとめて配布できます。

| 列 | 型 | null | 内容 |
|---|---|---|---|
| `ckf` | binary | 不可 | 1 局分の **Brotli 圧縮済み** CKF（`ckf::encode` の出力） |

- 値は圧縮済みなので、この列の Parquet 圧縮は不要（`UNCOMPRESSED`）
- [`ckf batch`](#一括変換batch) の入力にする場合は、`UNCOMPRESSED` が必須
- 読み手は列名で `ckf` を選び、他の列は無視する

### 合成データを書き出して取り出す

[uv](https://docs.astral.sh/uv/) を使う例です。先に上の手順で `sample.ckf` を作ります。

```sh
uv run --with pyarrow python - <<'PY'
from pathlib import Path
import pyarrow as pa
import pyarrow.parquet as pq

schema = pa.schema([pa.field("ckf", pa.binary(), nullable=False)])
table = pa.table({"ckf": [Path("sample.ckf").read_bytes()]}, schema=schema)
pq.write_table(table, "games.parquet", compression="NONE")
PY
```

`ckf` 列を 1 行ずつ `.ckf` ファイルに取り出します。

```sh
uv run --with pyarrow python - <<'PY'
from pathlib import Path
import pyarrow.parquet as pq

out = Path("games")
out.mkdir(exist_ok=True)
index = 0
for batch in pq.ParquetFile("games.parquet").iter_batches(columns=["ckf"]):
    for value in batch.column(0):
        (out / f"{index:08d}.ckf").write_bytes(value.as_py())
        index += 1
PY

ckf inspect games/00000000.ckf
ckf decode games/00000000.ckf
```

列の値は圧縮済みなので、`--raw` は付けません。

### 公開するときの匿名化

対局データを公開する場合は、許可した項目だけから `Record` を作り直すことを推奨します。

- 残すのは `result`、段級位、`clock`、`moves`、`times` だけにする
- 平手の対局に限り（`handicap = 0`）、`extra` は付けない（flags の bit 2〜4 が 0 になる）
- 氏名、日時、識別子、コメントは、列にもファイル名にもファイルメタデータにも含めない
- `extra` を除くと、元の JKF は完全には復元できない
- 手順などを他の棋譜と照合すると対局者を推定できる場合があり、匿名性は保証されない
