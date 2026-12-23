//! SFEN (3 フィールド) と HuffmanCodedPos (HCP, 32 バイト) の相互変換。
//!
//! HCP は cshogi 互換の 256 ビット局面表現 (rsshogi `position-serialization`)。
//! 手数は含まないため、SFEN は `盤面 手番 持ち駒` の 3 フィールドのみを扱う。

use anyhow::{Result, anyhow, ensure};
use rsshogi::board::{HuffmanCodedPos, Position};

/// 3 フィールド SFEN を HCP にパックする。
///
/// 表現不能な局面 (玉の欠落・駒数超過など) や、デコード結果が入力文字列と
/// 完全一致しない (正準形でない) 場合は `None` を返す。panic しない。
pub(super) fn pack(sfen: &str) -> Option<[u8; 32]> {
    if sfen.split(' ').count() != 3 || sfen.split_whitespace().count() != 3 {
        return None;
    }
    let packed = guard(|| {
        let position = Position::from_sfen(sfen).ok()?;
        position.try_to_huffman_coded_pos().ok()
    })?;
    // 往復して入力と完全一致するときだけ採用する (情報欠落の防止)。
    match unpack(&packed.data) {
        Ok(decoded) if decoded == sfen => Some(packed.data),
        _ => None,
    }
}

/// HCP を正準 3 フィールド SFEN に展開する。不正な HCP はエラー。
pub(super) fn unpack(bytes: &[u8; 32]) -> Result<String> {
    let packed = HuffmanCodedPos { data: *bytes };
    let sfen = guard(|| {
        let mut position = Position::empty();
        Some(position.set_huffman_coded_pos(&packed, 1).and_then(|()| {
            // 符号順序が非正準な HCP を拒否するため再エンコードして照合する。
            let again = position.try_to_huffman_coded_pos()?;
            Ok((again == packed, position.to_sfen(Some(-1))))
        }))
    })
    .ok_or_else(|| anyhow!("HCP decoder panicked"))?
    .map_err(|e| anyhow!("invalid HCP: {e}"))?;
    let (canonical, sfen) = sfen;
    ensure!(canonical, "non-canonical HCP encoding");
    ensure!(sfen.split(' ').count() == 3, "HCP decoded to unexpected SFEN: {sfen}");
    Ok(sfen)
}

/// 依存ライブラリ内部の予期しない panic を `None` に変換する保険。
fn guard<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    // cshogi 1.3.4 で独立に生成したベクタ。
    const VECTORS: [(&str, &str); 2] = [
        (
            "lnsgkgsnl/1r5+B1/pppppp1pp/6p2/9/2P6/PP1PPPPPP/7R1/LNSGKGSNL w B",
            "59a449210cd767217e8e8d222caf427814c2ab109e4d112cd75f211c9342183e",
        ),
        (
            "lnsgkg1nl/1r5s1/pppppp1pp/6p2/5B3/2P6/PP1PPPPPP/7R1/LNSGKGSNL w b",
            "59a449210cd756889f0345585ee5437814c2ab109e4d112cd75f211c934218be",
        ),
    ];

    #[test]
    fn matches_cshogi_vectors() {
        for (sfen, expected) in VECTORS {
            let packed = pack(sfen).expect("representable");
            assert_eq!(hex(&packed), expected, "{sfen}");
            assert_eq!(unpack(&packed).unwrap(), sfen);
        }
    }

    #[test]
    fn hirate_round_trips() {
        let sfen = "lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b -";
        assert_eq!(unpack(&pack(sfen).unwrap()).unwrap(), sfen);
    }

    #[test]
    fn rejects_non_three_field_or_non_canonical() {
        let base = "lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b -";
        assert!(pack(&format!("{base} 1")).is_none());
        assert!(pack("lnsgkgsnl/1r5b1/ppppppppp/9/9/9/PPPPPPPPP/1B5R1/LNSGKGSNL b").is_none());
        assert!(pack(&base.replace(" b ", "  b ")).is_none());
        assert!(pack(&format!(" {base}")).is_none());
        // 非正準な持ち駒順 (正準は R B G S N L P 順)。
        assert!(pack("4k4/9/9/9/9/9/9/9/4K4 b PR").is_none());
        assert!(pack("4k4/9/9/9/9/9/9/9/4K4 b RP").is_some());
        assert!(pack("").is_none());
        assert!(pack("garbage x y").is_none());
    }

    #[test]
    fn rejects_missing_kings() {
        assert!(pack("9/9/9/9/9/9/9/9/4K4 b -").is_none());
        assert!(pack("4k4/9/9/9/9/9/9/9/9 b -").is_none());
        assert!(pack("9/9/9/9/9/9/9/9/9 b -").is_none());
        assert!(pack("4k4/9/9/9/9/9/9/9/3KK4 b -").is_none());
    }

    #[test]
    fn rejects_over_inventory() {
        // 歩 19 枚 (盤上 9 + 持ち駒 10)。
        assert!(pack("4k4/9/9/9/9/9/PPPPPPPPP/9/4K4 b 10P").is_none());
        // 銀 5 枚 (盤上 4 + 後手持ち駒 1)。
        assert!(pack("lnsgkgsnl/1r5s1/pppppp1pp/6p2/5B3/2P6/PP1PPPPPP/7R1/LNSGKGSNL w b").is_none());
        // 飛車 3 枚。
        assert!(pack("4k4/9/9/9/9/9/9/9/4K4 b 3R").is_none());
        assert!(pack("4k4/9/9/9/9/9/9/9/4K4 b 2Rr").is_none());
        // 上限ちょうどは可。
        assert!(pack("4k4/9/9/9/9/9/9/9/4K4 b 2R2B4G4S4N4L18P").is_some());
    }

    #[test]
    fn rejects_malformed_hcp() {
        // 全ゼロ: 両玉が同じ升。
        assert!(unpack(&[0u8; 32]).is_err());
        // 玉位置が 81 以上。
        assert!(unpack(&[0xFF; 32]).is_err());
        // 正しい HCP を 1 ビットずつ反転しても panic せず、成功時は再パックで一致する (全単射)。
        let (sfen, _) = VECTORS[0];
        let good = pack(sfen).unwrap();
        for bit in 0..256 {
            let mut bytes = good;
            bytes[bit / 8] ^= 1 << (bit % 8);
            if let Ok(decoded) = unpack(&bytes) {
                assert_eq!(pack(&decoded), Some(bytes), "bit {bit}");
            }
        }
    }
}
