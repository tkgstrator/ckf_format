# JKF 対応仕様

[JSON Kifu Format (JKF)](https://github.com/na2hiro/json-kifu-format) と CKF の
`Record` の対応を定義します。対象の JKF は、[tsshogi](https://github.com/sunfish-shogi/tsshogi)
2.3.4 の `exportJKF` が出力する形です。バイナリ形式は [CKF 仕様](spec.md) を参照してください。

JKF → CKF の変換は、**復元した JKF が元の JSON 値と一致する**ことを確認してから結果を返します。
一致しない場合はエラーです。空白やキー順は比較の対象ではありません。

## 固定フィールド

| Record | JKF | 備考 |
|---|---|---|
| `moves` | `moves[1..]` の連続する `move` | `move` を持たない要素で本手順が終わる |
| `times` | 各手の `time.now` | 秒に換算。`time` が 1 つも無ければ `None` |
| `result` | 本手順直後の `special` | 下表。無ければ 255 |
| `handicap` | `initial.preset` | [CKF 仕様 §3](spec.md#3-ヘッダ) の対応表 |
| `clock` | `header` の持ち時間 3 キー | 解釈できなければ `None` |
| `sente_rank` / `gote_rank` | なし | 段級位は JKF に無い。CLI の引数などで与える |
| `extra` | 上記以外 | 下記スキーマ |

`initial` が無い JKF は平手として読みます。未知の preset はエラーです。

## 手の解釈と復元

- `from` がある手は盤上の手。`promote: true` なら成り。`to` が無く `same: true` なら直前の移動先
- `from` が無い手は駒打ち。`relative` は無しか `"H"` のみ受け付ける
- `time.now` は `{h?, m, s}` を秒に換算する
- 復元時の `piece`・`capture`・`promote: false`（成れるのに成らない）・`relative` は、
  開始局面から手順を再生して tsshogi と同じ規則で求める
- `time.total` は同じ側の消費時間の累計
- `times` が `None` なら `time` を出力しない

## 持ち時間

`header` の `持ち時間`（両者共通）、`先手持ち時間`、`後手持ち時間` を読みます。
書式は [CSA の棋譜ファイル形式](https://www.computer-shogi.org/protocol/record_v3.html) に従います。

| 書式 | 例 | 解釈 |
|---|---|---|
| `主+秒読み+加算`（CSA V3） | `600+10+5`、`0+30`、`600.5+0.25+0.001` | 秒。小数は 3 桁まで。秒読み・加算は省略可 |
| `HH:MM[+SS]`（CSA V2） | `00:10+30`、`01:30` | 分は 2 桁で 59 まで。加算は 0 |
| 秒数のみ | `180` | 主時間のみ |

- 負数・指数・空白・4 桁以上の小数・余分な `+`・u64 ミリ秒を超える値は解釈できない
- 側別キーは共通キーより優先する。側別キーが解釈できなくても共通キーには戻らず、その側は不明
- 表題などの他の項目から持ち時間を推測しない

復元時の正準形は、秒読みと加算がともに 0 なら主時間のみ（`180`）、それ以外は 3 要素
（`600+10+0`）で、小数末尾の 0 は省きます。先後が同一で `extra.tc` があれば `持ち時間` 1 つ、
それ以外は既知の側の `先手持ち時間` / `後手持ち時間` を出力します。

元の値が正準形と違う場合（`00:10+30` など）は原文を `extra.h` に残します。
正準形では出力されるが元に無かったキーは、`extra.h` に `null` を置いて出力を抑えます。

## special と result

手番は終局時点のものです。

| `special` | 先手番のとき | 後手番のとき |
|---|---|---|
| `TSUMI` | 7 | 0 |
| `TORYO` | 8 | 1 |
| `TIME_UP` | 9 | 2 |
| `ILLEGAL_MOVE` | 11 | 4 |
| `KACHI` | 6 | 13 |

| `special` | result |
|---|---|
| `-ILLEGAL_ACTION` / `+ILLEGAL_ACTION` | 5 / 12 |
| `SENNICHITE` / `JISHOGI` / `HIKIWAKE` / `MAX_MOVES` | 14 / 15 / 16 / 17 |
| `CHUDAN` / `MATTA` / `ERROR` | 18 / 19 / 21 |
| `FUZUMI`、未知の文字列 | 255 |

復元時は、この表にある result に対して `special` 要素を末尾に 1 つ付けます。
3、10、20、255 には対応する `special` が無いため付けません。

## extra スキーマ

すべて省略可能なキーを持つ JSON オブジェクトです。何も無ければ `extra` 自体を省略します。
`{添字: 値}` の添字は、JKF の `moves` 配列の位置を表す文字列です（0 は開始局面の要素）。

| キー | 型 | 意味 |
|---|---|---|
| `h` | object | clock で再現できない `header` 項目。持ち時間キーの `null` は「出力しない」 |
| `tc` | 1 | 先後同一の持ち時間を `持ち時間` 1 キーで出力する |
| `i` | string / any | `preset: "OTHER"` の局面。標準の形なら 3 フィールド SFEN、それ以外は `initial.data` そのもの（`null` は `data` なし） |
| `c` | {添字: string[]} | `comments` |
| `f` | {添字: array} | `forks`（分岐）。JKF のまま保存 |
| `s` | 1 | 直前と同じマスへの手に `same: true` を付ける |
| `ns` | 1 | result から終局要素を作らない（元の JKF に `special` が無い） |
| `d` | {添字: any} | 再生成した内容と異なる要素の原文 |
| `n` | number | `moves` 配列の長さ（再生成と異なる場合） |
| `x` | object | `moves` 以外の、再生成と異なるトップレベル項目の原文 |
| `xa` | string[] | 元の JKF に無かったトップレベルキー |

`i` は、HCP に詰められる場合はワイヤ上では [HCP](hcp.md) になります（[CKF 仕様 §6](spec.md#6-任意初期局面と-extra)）。

### 復元の順序

1. `handicap` と `i` から `initial` と開始局面を作る
2. 手順を再生して各要素を作り、`ns` が無ければ result の終局要素を付ける
3. `c` と `f` を該当する要素に入れる（範囲外の添字は無視）
4. `n` で配列長を合わせ、`d` で要素を上書きする
5. `header`（clock の正準形に `h` を重ねる）、`initial`、`moves` を組み立て、
   `xa` のキーを除き、`x` で上書きする

## 例

[CKF 仕様 §8](spec.md#2-手の対局) の 16 バイトを復元すると、次の JKF になります
（読みやすく整形しています）。

```json
{
  "header": { "先手持ち時間": "180", "後手持ち時間": "180" },
  "initial": { "preset": "HIRATE" },
  "moves": [
    {},
    {
      "move": { "color": 0, "piece": "FU", "from": { "x": 7, "y": 7 }, "to": { "x": 7, "y": 6 } },
      "time": { "now": { "m": 0, "s": 5 }, "total": { "h": 0, "m": 0, "s": 5 } }
    },
    {
      "move": { "color": 1, "piece": "FU", "from": { "x": 3, "y": 3 }, "to": { "x": 3, "y": 4 } },
      "time": { "now": { "m": 0, "s": 10 }, "total": { "h": 0, "m": 0, "s": 10 } }
    },
    {
      "special": "TORYO",
      "time": { "now": { "m": 0, "s": 0 }, "total": { "h": 0, "m": 0, "s": 5 } }
    }
  ]
}
```

段級位（三段・2 級）は JKF の項目ではないため、出力に現れません。
