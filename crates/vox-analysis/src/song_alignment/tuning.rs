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

/// 続きでつなぐ 2 つの候補の、窓の番号の差の上限 (15 秒)。 f232 の初期値。
pub(super) const LINK_MAX_WINDOWS: usize = 3;
/// 隣の窓へつなぐときの、カラオケ側の進みの見込みとのずれの上限 (秒)。 f232 の初期値。
pub(super) const LINK_TOLERANCE_SECONDS: f64 = 0.3;
/// またいだ窓 1 つごとに、ずれの上限に足す秒。 f232 の初期値。
pub(super) const LINK_TOLERANCE_PER_SKIPPED_SECONDS: f64 = 0.1;
/// 取り出す続きの数の上限。 f232 の初期値。
pub(super) const CHAIN_MAX: usize = 4;
/// 競合とみなす、窓の範囲の重なりの、選んだ続きの窓の範囲に対する下限の比。 f232 の初期値。
pub(super) const COMPETITOR_OVERLAP_RATIO: f64 = 0.5;
/// 選んだ続きの度合いの和が、競合の和のこの倍に満たなければ、競合が勝つ。 f232 の初期値。
pub(super) const COMPETITOR_SCORE_FACTOR: f64 = 1.1;

/// 続きの範囲を、続きの窓の前後に探すフレームの数 (10 秒)。 f232 の初期値。
pub(super) const SPAN_REACH_FRAMES: usize = 100;
/// フレームの内積から引く値の、内積の平均に対する比。 f232 の初期値。
pub(super) const SPAN_THRESHOLD_RATIO: f64 = 0.5;
/// 範囲の端を、原曲の鳴っている端に合わせる距離の上限 (フレーム。 1 秒)。 f232 の初期値。
pub(super) const SPAN_SNAP_FRAMES: usize = 10;
/// 範囲の長さの差がこのフレーム数以内なら、同じ長さとみなす (1 秒)。 f232 の初期値。
pub(super) const SAME_LENGTH_FRAMES: usize = 10;
/// 範囲の中の鳴っているフレームが、全体のこの比に満たなければ「一部だけ」。 f232 の初期値。
pub(super) const PARTIAL_COVERAGE_RATIO: f64 = 0.9;
