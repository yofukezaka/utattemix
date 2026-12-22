//! テンポの判定で調整してよい値。 値を変えるときはここだけを直す (f128 が実際の曲で調整する)。
//!
//! 初期値は design doc (`2026-12-22-phase3-tempo-key-offset-design.md`) の `### 判定と探索の数値` のとおり。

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

/// 判定する BPM の下限と上限。 design doc の初期値 (試作)。
pub(crate) const MIN_BPM: f64 = 60.0;
pub(crate) const MAX_BPM: f64 = 200.0;
/// 判定できる最短の長さ (秒)。 design doc の初期値 (提案)。
pub(crate) const MIN_SECONDS: u64 = 10;
/// 拍の速さを選ぶときに足す (拍の速さの何倍か, 重み)。 2 つ目以降は 8 分音符の位置の当てはめにも使う。
/// design doc の初期値 (4 倍は半分の重み)。 細かくする段階では、大きさの 2 乗にこの重みの 2 乗を掛ける。
pub(crate) const BEAT_HARMONICS: [(usize, f64); 3] = [(1, 1.0), (2, 1.0), (4, 0.5)];
/// 粗い速さを求める FFT の長さは、曲線の長さのこの倍以上の最小の 2 の冪。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const COARSE_FFT_FACTOR: usize = 4;
/// 際立ち (拍の速さの候補の最大 ÷ 中央値) がこれより低ければ判定できないとする。
/// 雑音だけの合成の音 (種 20 通り、10・20・60・300 秒) の最大は 2.77。 実際の曲を 20 秒の窓に切って測ると、
/// この値で速さの正しい窓の 38 個中 34 個が残り、誤った窓は 2 個中 0 個が残る (区切りの判定は 20 秒の
/// 窓ごとに当てはめる)。
pub(crate) const SALIENCE_MIN: f64 = 4.0;
/// 鳴り始めとみなす発音の強さ。 この値以上のフレームが `ONSET_PEAK_RATIO` に満たなければ判定できないとする
/// (一定の音は、窓の中身の位相で曲線がわずかに周期的に揺れ、際立ちの比だけでは弾けない)。
/// 曲線を大きい順に並べて `ONSET_PEAK_RATIO` の位置の値を、合成した音で測った。 サイン波 (10〜5000 Hz、
/// 10・30・60・300 秒、前後に無音のある場合を含む) の最大が 0.64、打楽器のある伴奏の最小が 0.96
/// (60 BPM、雑音と打楽器の抜けあり、60 秒)。 幾何平均 0.78 に近い切りのよい値にする。 雑音と抜けのない伴奏は
/// 9.3 以上 (終わりに無音 60 秒を付けたものは 9.9、4 分の刻みの 62 BPM は 10.8 以上)。
pub(crate) const ONSET_PEAK_MIN: f64 = 0.8;
/// 曲線が 0 でない最初から最後までのフレーム数に対する、鳴り始めとみなすフレームの割合の下限 (0.64%。
/// 10 秒で 16 フレーム)。 区切りの前後の当てはめでは、範囲全体で満たさなくても、中のどこか
/// `SECTION_WINDOW_FRAMES` フレーム (20 秒) の区間に 32 フレーム以上あれば、満たすとみなす。
pub(crate) const ONSET_PEAK_RATIO: f64 = 0.0064;
/// 細かくする格子の点の数。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const REFINE_POINTS: usize = 21;
/// 細かくするのは、幅が (速さや 8 分音符の長さの) この比を下回るまで。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const REFINE_TOLERANCE: f64 = 1e-7;
/// 8 分音符の位置を粗く探す格子の点の数。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const PHASE_GRID_POINTS: usize = 64;

/// 小節の頭の「発音の強さ」で、8 分音符の時刻の前後に見るフレームの数。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const DOWNBEAT_ONSET_HALF_FRAMES: i64 = 3;
/// 和音の変化を測る STFT の長さ (12 kHz のサンプル数。 約 341 ms)。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const CHORD_WINDOW_SAMPLES: usize = 4096;
/// 音名の強さに数える周波数の範囲 (Hz)。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const CHORD_MIN_HZ: f64 = 55.0;
pub(crate) const CHORD_MAX_HZ: f64 = 2000.0;
/// 和音の変化を比べる、前後の 8 分音符の数。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const CHORD_CONTEXT_EIGHTHS: usize = 4;
/// 曲の中で山の大きさの和が最も大きい 8 分音符に対して、この比以下の 8 分音符は無音とする
/// (変換の残りかすを、長さ 1 にそろえて和音とみなさないため)。
pub(crate) const CHORD_SILENCE_RATIO: f64 = 1e-3;
/// 2 つの手がかりを、位置ごとの平均との相対の差にするときに、分母の平均に足す値。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const DOWNBEAT_MEAN_FLOOR: f64 = 0.02;
/// 発音の強さに対する、和音の変化の重み。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const DOWNBEAT_CHANGE_WEIGHT: f64 = 1.0;

// 自動の区切り。 design doc の「自動の区切り」の規則を、計画の具体値にしたもの。 手元の 4 曲とその抜粋・つなぎで
// 測ったが、途中でテンポが変わる実際の曲では測っていない。

/// 局所の速さを求める窓の長さ (フレーム。 20 秒)。
pub(crate) const SECTION_WINDOW_FRAMES: usize = 5000;
/// 窓の間隔 (フレーム。 2.5 秒)。
pub(crate) const SECTION_STEP_FRAMES: usize = 625;
/// テンポの変化とみなさない速さの比 (2 倍・半分・1.5 倍・3 分の 2 倍) と、その比とみなす幅。
pub(crate) const HARMONIC_RATIOS: [f64; 4] = [2.0, 0.5, 1.5, 2.0 / 3.0];
pub(crate) const HARMONIC_TOLERANCE: f64 = 0.01;
/// 拍の位置のずれを積み上げた値の幅がこの秒以下なら区切らない。 実際の曲で測った動き 40 ms の 2.5 倍。
pub(crate) const DRIFT_MIN_SECONDS: f64 = 0.1;
/// 境目の候補を動かす間隔 (秒)。
pub(crate) const BOUNDARY_STEP_SECONDS: f64 = 1.0;
/// 境目の候補の、差の絶対値の和の差がこれ以下なら同じとする (足し算の丸めの差で、同じ和が分かれない
/// ようにする)。
pub(crate) const BOUNDARY_TIE_TOLERANCE: f64 = 1e-9;
/// 境目の前後のそれぞれに要る判定できた窓の数。
/// 計画の初期値で、実際の曲では調整していない。
pub(crate) const BOUNDARY_MIN_WINDOWS: usize = 3;
/// 区切りの始まりを、同じ和の境目の範囲の、先頭のこの秒前から末尾のこの秒後までの小節の頭から選ぶ。
/// 15 秒は計画の初期値で、実際の曲では調整していない。
pub(crate) const BOUNDARY_SEARCH_SECONDS: f64 = 15.0;
/// 区間の長さの下限 (秒) と、推定の誤差として許す秒。
pub(crate) const SECTION_MIN_SECONDS: f64 = 30.0;
pub(crate) const SECTION_LENGTH_TOLERANCE: f64 = 0.1;
/// 前後の BPM の差の下限 (比) と、推定の誤差として許す比。
pub(crate) const SECTION_MIN_BPM_DIFFERENCE: f64 = 0.01;
pub(crate) const BPM_DIFFERENCE_TOLERANCE: f64 = 0.0005;
/// 区切った後のそろい方 (長さで重み付けした平均) が、区切る前のこの倍以上なら区切る。
/// 比は「1 ÷ 長い側の割合」ほどが上限なので、大きくすると長い曲の短い区間が区切れない。 合成の伴奏で
/// 測った値は、一定のテンポ (揺れ・雑音・抜け、途中の無音) が 1.012 以下、270 秒のうち 30 秒が変わる曲が
/// 1.125、90 秒から 180 秒の曲で変わるものが 1.5 以上。
pub(crate) const SPLIT_GAIN_MIN: f64 = 1.05;
