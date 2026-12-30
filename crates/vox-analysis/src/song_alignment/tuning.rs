//! 曲の位置合わせの、調整してよい値。 値を変えるときはここだけを直す。

/// 音高クラスの STFT の窓の長さ (12 kHz のサンプル数。 約 0.34 秒)。 f232 の初期値。
pub(super) const CHROMA_WINDOW_SAMPLES: usize = 4096;
/// 音高クラスのフレームの間隔 (12 kHz のサンプル数。 0.1 秒)。 f232 の初期値。
/// `CHROMA_FRAME_SECONDS` と合わせて変える。
pub(super) const CHROMA_HOP_SAMPLES: usize = 1200;
/// 音高クラスのフレームが受け持つ秒。 f232 の初期値。
pub(super) const CHROMA_FRAME_SECONDS: f64 = 0.1;
/// 数える半音の下端 (MIDI ノート番号。 C3)。 f232 の初期値。
pub(super) const CHROMA_LOWEST_NOTE: u8 = 48;
/// 数える半音の上端 (MIDI ノート番号。 B6)。 f232 の初期値。
pub(super) const CHROMA_HIGHEST_NOTE: u8 = 95;
/// 音域の大きさが、最大のフレームのこの比に満たないフレームは無音とする。 f232 の初期値。
pub(super) const CHROMA_LEVEL_GATE_RATIO: f64 = 0.01;
/// 音域の大きさが、そのフレームの全ビンの大きさのこの比に満たないフレームは無音とする。 f232 の初期値。
pub(super) const CHROMA_BAND_FLOOR_RATIO: f64 = 1e-5;

/// 原曲を分ける窓の長さ (音高クラスのフレーム。 20 秒)。 f232 の初期値。
pub(super) const WINDOW_FRAMES: usize = 200;
/// 窓をずらす間隔 (フレーム。 5 秒)。 f232 の初期値。
pub(super) const WINDOW_HOP_FRAMES: usize = 50;
/// 原曲の窓の無音でないフレームがこの数に満たない窓は、候補を持たない。 f232 の初期値。
pub(super) const WINDOW_MIN_ACTIVE_FRAMES: usize = 100;
/// 速さの比の、1.0 から片側の刻みの数。 f232 の初期値。
pub(super) const RATIO_STEPS: i32 = 11;
/// 速さの比の上限。 下限はこの逆数。 f232 の初期値。
pub(super) const RATIO_LIMIT: f64 = 1.25;
/// 音名の回転を決めるときに平均するフレームの数 (0.4 秒)。 f232 の初期値。
pub(super) const COARSE_FRAMES: usize = 4;
/// 窓ごとに残す候補の数の上限。 f232 の初期値。
pub(super) const CANDIDATE_MAX: usize = 24;
/// この度合いに満たない候補は残さない。 f232 の初期値。
pub(super) const CANDIDATE_SCORE_MIN: f64 = 0.2;
/// その窓の最高の度合いのこの比に満たない候補は残さない。 f232 の初期値。
pub(super) const CANDIDATE_RELATIVE_MIN: f64 = 0.7;
