//! 対局の持ち時間設定 (初期持ち時間・秒読み・加算)。

/// 片側の持ち時間設定。すべてミリ秒。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct TimeControl {
    /// 初期持ち時間。
    pub main_ms: u64,
    /// 秒読み。
    pub byoyomi_ms: u64,
    /// 1手ごとの加算 (フィッシャー)。
    pub increment_ms: u64,
}

/// 先後の持ち時間設定。`None` の側は不明。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Clock {
    pub sente: Option<TimeControl>,
    pub gote: Option<TimeControl>,
}

impl Clock {
    /// 先後とも同じ設定の時計。
    pub fn symmetric(tc: TimeControl) -> Self {
        Self { sente: Some(tc), gote: Some(tc) }
    }
}
