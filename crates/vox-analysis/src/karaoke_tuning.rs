//! カラオケの解析の、調整してよい値。 値を変えるときはここだけを直す。
//! 解析で共通の値と、キーの判定、歌い出しの合う位置の計算の値を置く。 テンポの判定だけの値は
//! `tempo/tuning.rs` にある。
//!
//! design doc (`2026-12-22-phase3-tempo-key-offset-design.md`) の `### 判定と探索の数値` にある値は、その表の
//! 確定した値のとおり。 f128 が手元の曲を製品の処理で測り、問題がなかったので、値を変えずに確定した
//! (`docs/thoughts/2026-12-23-analysis-measurement.md`)。 値を変えた比較は f128 ではしていない。
//! 「確定した値」の後のかっこは、値を決めたときの根拠。

/// 発音の強さの STFT の窓の長さ (12 kHz のサンプル数。 約 43 ms)。 design doc の確定した値 (試作)。
pub(crate) const ONSET_WINDOW_SAMPLES: usize = 512;
/// 発音の強さのフレームの間隔 (12 kHz のサンプル数。 4 ms)。 design doc の確定した値 (試作)。
/// `OnsetEnvelope::FRAME_SECONDS` と合わせて変える。
pub(crate) const ONSET_HOP_SAMPLES: usize = 48;
/// 振幅の対数圧縮の係数 `ln(1 + LOG_GAIN × 振幅)`。 design doc の確定した値 (試作)。
pub(crate) const ONSET_LOG_GAIN: f64 = 30.0;
/// 引く移動平均の片側のフレームの数。 design doc の値は 0.5 秒の移動平均で、前後 0.25 秒は
/// 62.5 フレームなので、切り捨てて 62 にする。
pub(crate) const ONSET_AVERAGE_HALF_FRAMES: usize = 62;
/// フレームの時刻に足す秒。 対数圧縮のため、増分の山が実際の立ち上がりより早く出る分を遅らせる。
/// design doc の確定した値 (試作。 クリック音で約 8 ms 早く出た)。
pub(crate) const ONSET_TIME_CORRECTION_SECONDS: f64 = 0.008;
/// 音量をそろえる先の二乗平均の平方根。 そろえた後の振幅は対数の中の `LOG_GAIN` が効く大きさになる。
pub(crate) const LEVEL_TARGET_RMS: f64 = 0.1;
/// 音量を測るブロックの長さ (12 kHz のサンプル数。 0.1 秒)。
pub(crate) const LEVEL_BLOCK_SAMPLES: usize = 1200;
/// 最大のブロックの RMS に対するこの比以上のブロックだけを、音量の計算に使う (無音を数えない)。
pub(crate) const LEVEL_GATE_RATIO: f64 = 0.01;

/// 判定できる最短の長さ (秒)。 design doc の確定した値 (提案)。
pub(crate) const MIN_SECONDS: u64 = 10;

// キーの判定。 合成の音と、キーの分かる曲の測定で選んだ (`docs/thoughts/2026-12-23-key-analysis-choices.md`)。
// design doc が定める値は、その値をそのまま使う。

/// キーの判定の STFT の窓の長さ (12 kHz のサンプル数。 約 0.68 秒)。 design doc の確定した値 (試作)。
pub(crate) const KEY_WINDOW_SAMPLES: usize = 8192;
/// キーの判定のフレームの間隔 (12 kHz のサンプル数。 約 0.17 秒)。 design doc の確定した値 (試作)。
pub(crate) const KEY_HOP_SAMPLES: usize = 2048;
/// 数える半音の下端 (MIDI ノート番号。 E2)。 下端を 1 半音上げると、測った曲の一部が外れた。
pub(crate) const KEY_LOWEST_NOTE: u8 = 40;
/// 数える半音の上端 (MIDI ノート番号。 Eb6)。 下端と合わせて 4 オクターブちょうどで、どの音名も
/// 同じ数の半音を持つ。
pub(crate) const KEY_HIGHEST_NOTE: u8 = 87;
/// フレームの大きさ (数える音域のビンの二乗和の平方根) が、最も大きいフレームのこの比に満たないフレームは、
/// 無音の時間として除く。
pub(crate) const KEY_LEVEL_GATE_RATIO: f64 = 0.01;
/// フレームの大きさが、そのフレームの全ビンの二乗和の平方根のこの比に満たないフレームも除く (直流だけの
/// 音の、12 kHz への変換の丸めの雑音の山を数えない)。
/// 測った比は、変換の丸めの雑音だけで 3.8e-8 以下、一定の値だけの音 (直流の窓の漏れを含む) の窓が信号に
/// 収まるフレームで 1.6e-7、合成の伴奏で 0.999 以上、直流 1.0 を足した伴奏で 0.016 以上。 一定の値の音の、
/// 信号の端にかかるフレームは、この比では除けないことがある (4.5e-4 の例がある。 窓が信号をはみ出すフレームは、
/// 比によらず数えない)。
pub(crate) const KEY_BAND_FLOOR_RATIO: f64 = 1e-5;
/// 平均した 12 の音名の値の、標準偏差 ÷ 平均がこれに満たなければ、判定できないとする。
/// 測った雑音の最大 (0.165) と、測った曲の 10 秒の抜粋の最小 (0.181) の間の値。
pub(crate) const KEY_CONTRAST_MIN: f64 = 0.17;
/// 長調の型 (主音から半音ごと)。 design doc の確定した値 (試作)。
pub(crate) const KEY_MAJOR_PROFILE: [f64; 12] =
    [3.0, 0.0, 1.0, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 1.0, 0.0, 1.0];
/// 短調の型 (主音から半音ごと)。 design doc の確定した値 (試作)。
pub(crate) const KEY_MINOR_PROFILE: [f64; 12] =
    [3.0, 0.0, 1.0, 2.0, 0.0, 1.0, 0.0, 2.0, 1.0, 0.0, 1.0, 0.0];

// 歌い出しの合う位置の計算 (f127)。 design doc の `### 判定と探索の数値` の確定した値で、f128 が位置の
// 合った手元の 2 曲を製品の処理で測り、初期値を変えずに確定した。 ずらす間隔と合い具合の基準は、f128 の前に、
// 位置の合った手元の 2 曲の測定で選んだ (`docs/thoughts/2026-12-23-vocal-alignment-search.md`、
// `docs/thoughts/2026-12-22-vocal-alignment-threshold.md`)。

/// 曲線の平方根をならすガウス窓の標準偏差 (フレーム。 3 フレームで 12 ms)。 design doc の確定した値 (試作)。
pub(crate) const ALIGN_SMOOTHING_FRAMES: f64 = 3.0;
/// ずらす間隔 (秒)。 実装計画で決めた値。 曲線のフレームの間隔と同じで、これより細かくしても曲線の情報は
/// 増えない。 1・2 ms では、直線で補った継ぎ目の小さな凹凸が別の山として出ることがある。 2 曲の測定で、
/// 正しい組の最良の位置は 1 ms の間隔と 0.3 ms 以内で合った。
pub(crate) const ALIGN_STEP_SECONDS: f64 = 0.004;
/// 合う位置とする合い具合の下限 (ちょうどなら合う)。 design doc の確定した値。 40 秒の抜粋で 4.5 以上に
/// なったのは、試作の処理では正しい組の 85% と違う組の 0.2%、製品の処理 (f128) では 91.4% と 0%。
pub(crate) const ALIGN_FIT_MIN: f64 = 4.5;
/// 探索に要る音符の始まりの数の下限。 design doc の確定した値。 測定で選んだ値ではない (試作も f128 も、
/// これより少ない場合を測っていない)。
pub(crate) const ALIGN_MIN_NOTES: usize = 20;
/// 返すほかの候補の数の上限。 design doc の確定した値。 測定で選んだ値ではない (design doc の提案の値)。
pub(crate) const ALIGN_MAX_OTHERS: usize = 2;
/// ほかの候補が、最良の位置からも互いからも離れる間隔の下限 (秒)。 design doc の確定した値 (試作)。
pub(crate) const ALIGN_MIN_SEPARATION_SECONDS: f64 = 0.060;
