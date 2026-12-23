# CKF — Compact Kifu Format

将棋の棋譜を 1 局ずつ小さなバイナリに保存する形式 **CKF v1** の仕様と、
その Rust 実装（ライブラリと `ckf` コマンド）です。
[JSON Kifu Format (JKF)](https://github.com/na2hiro/json-kifu-format) と相互に変換できます。

## 特徴

- 指し手は 1 手 2 バイト固定。消費時間・持ち時間は可変長整数
- 任意初期局面は可逆に変換できる場合に 32 バイトの HCP で保持し、それ以外は SFEN または JSON で保存
- JKF のヘッダ・コメント・分岐は差分だけを付加し、元の JSON 値を復元できる
- 全体を Brotli で圧縮して保存する
- 正規形を検証し、不正な入力はエラーにする
- 複数の `.ckf`・`.parquet` を並列に変換し、JKF の JSONL を出力できる（`ckf batch`）

## クイックスタート

Rust 1.95 以上が必要です。

```sh
cargo install --git https://github.com/tkgstrator/ckf_format

# 2 手の合成データ (圧縮していない raw CKF)
echo 01030803fe0001b401026e26d20c050a | xxd -r -p > sample.raw.ckf

ckf inspect --raw sample.raw.ckf   # ヘッダと概要
ckf decode --raw sample.raw.ckf    # JKF を出力
```

通常の `.ckf` ファイルは Brotli 圧縮されているので、`--raw` を付けずに読みます。

複数の棋譜は `ckf batch` でまとめて JSONL（1 行 1 局の JKF）に変換できます。入力は Brotli 圧縮の `.ckf` と、`UNCOMPRESSED` で null 不可の binary 型 `ckf` 列を持つ `.parquet` です。

```sh
ckf batch game1.ckf game2.ckf games.parquet -o games.jsonl
```

オプションや順序・エラー時の挙動は [使い方](docs/usage.md#一括変換batch) を参照してください。大量に変換するときは release ビルドを推奨します（`cargo install` は既定で release ビルドです）。

ライブラリからは `ckf::decode_to_jkf` で JKF を取得できます。

```rust
let jkf: serde_json::Value = ckf::decode_to_jkf(&bytes)?;
```

## ドキュメント

| 文書 | 内容 |
|---|---|
| [CKF v1 フォーマット仕様](docs/spec.md) | ワイヤ形式、圧縮、結果コード、テストベクタ、適合条件 |
| [HCP 仕様](docs/hcp.md) | 任意初期局面の 32 バイト表現 |
| [JKF 対応仕様](docs/jkf.md) | JKF との対応と `extra` スキーマ |
| [使い方](docs/usage.md) | CLI（一括変換を含む）、ライブラリ、Parquet の `ckf` 列の取り出し |

## 開発

```sh
cargo test
```

## ライセンス

[MIT License](LICENSE)
