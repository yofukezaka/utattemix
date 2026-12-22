//! カラオケの解析で共通の、調整してよい値。 値を変えるときはここだけを直す (f128 が実際の曲で調整する)。
//!
//! 初期値は design doc (`2026-12-22-phase3-tempo-key-offset-design.md`) の `### 判定と探索の数値` のとおり。
//! テンポの判定だけの値は `tempo/tuning.rs` にある。

/// 発音の強さの STFT の窓の長さ (12 kHz のサンプル数。 約 43 ms)。 design doc の初期値 (試作)。
pub(crate) const ONSET_WINDOW_SAMPLES: usize = 512;
/// 発音の強さのフレームの間隔 (12 kHz のサンプル数。 4 ms)。 design doc の初期値 (試作)。
/// `OnsetEnvelope::FRAME_SECONDS` と合わせて変える。
pub(crate) const ONSET_HOP_SAMPLES: usize = 48;
/// 振幅の対数圧縮の係数 `ln(1 + LOG_GAIN × 振幅)`。 design doc の初期値 (試作)。
pub(crate) const ONSET_LOG_GAIN: f64 = 30.0;
/// 引く移動平均の片側のフレームの数。 design doc の初期値は 0.5 秒の移動平均で、前後 0.25 秒は
/// 62.5 フレームなので、切り捨てて 62 にする。
pub(crate) const ONSET_AVERAGE_HALF_FRAMES: usize = 62;
/// フレームの時刻に足す秒。 対数圧縮のため、増分の山が実際の立ち上がりより早く出る分を遅らせる。
/// design doc の初期値 (試作。 クリック音で約 8 ms 早く出た)。
pub(crate) const ONSET_TIME_CORRECTION_SECONDS: f64 = 0.008;
/// 音量をそろえる先の二乗平均の平方根。 そろえた後の振幅は対数の中の `LOG_GAIN` が効く大きさになる。
pub(crate) const LEVEL_TARGET_RMS: f64 = 0.1;
/// 音量を測るブロックの長さ (12 kHz のサンプル数。 0.1 秒)。
pub(crate) const LEVEL_BLOCK_SAMPLES: usize = 1200;
/// 最大のブロックの RMS に対するこの比以上のブロックだけを、音量の計算に使う (無音を数えない)。
pub(crate) const LEVEL_GATE_RATIO: f64 = 0.01;

/// 判定できる最短の長さ (秒)。 design doc の初期値 (提案)。
pub(crate) const MIN_SECONDS: u64 = 10;
