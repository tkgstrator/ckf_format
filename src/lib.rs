//! Compact Kifu Format (CKF) codec and JKF converter.
//!
//! ワイヤバージョンは v1 のみ (byte 0 = 1)。バイナリ構成は [`codec`] を参照。
//!
//! ```
//! // 2 手 (7六歩, 3四歩) の raw CKF v1 → JKF。
//! let raw = [1, 0, 255, 0, 0, 0, 2, 0x6E, 0x26, 0xD2, 0x0C];
//! let jkf = ckf::decode_raw_to_jkf(&raw)?;
//! assert_eq!(jkf["moves"][1]["move"]["piece"], "FU");
//!
//! // 通常の .ckf ファイルは Brotli 圧縮されている。
//! let packed = ckf::encode(&ckf::decode_raw(&raw)?)?;
//! assert_eq!(ckf::decode_to_jkf(&packed)?, jkf);
//! # Ok::<(), anyhow::Error>(())
//! ```

pub mod batch;
pub mod cli;
mod clock;
pub mod codec;
pub mod compress;
pub mod jkf;

pub use clock::{Clock, TimeControl};
pub use codec::{Header, MAX_MOVE_CODE, MAX_MOVES, MAX_RAW_SIZE, VERSION, decode_raw, encode_raw};
pub use compress::{MAX_BROTLI_INPUT, decode, decode_raw_to_jkf, decode_to_jkf, encode, encode_from_jkf};

/// `result` の「不明 / 未取得」。
pub const RESULT_UNKNOWN: u8 = 255;
/// `handicap` の「その他」。
pub const HANDICAP_OTHER: u8 = 255;

/// CKF 1局分のレコード。
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// 結果コード (0..=21, 255 = 不明)。
    pub result: u8,
    pub sente_rank: i8,
    pub gote_rank: i8,
    /// 手合割 (0..=10, 255 = その他)。
    pub handicap: u8,
    /// 持ち時間設定。`None` は不明。
    pub clock: Option<Clock>,
    /// 各手の 14bit コード。
    pub moves: Vec<u16>,
    /// 各手の消費秒数。`Some` の場合 `moves` と同数。
    pub times: Option<Vec<u32>>,
    /// 付加メタデータ (コンパクト JSON で保存される)。
    pub extra: Option<serde_json::Value>,
}

impl Default for Record {
    fn default() -> Self {
        Self {
            result: RESULT_UNKNOWN,
            sente_rank: 0,
            gote_rank: 0,
            handicap: 0,
            clock: None,
            moves: Vec::new(),
            times: None,
            extra: None,
        }
    }
}
