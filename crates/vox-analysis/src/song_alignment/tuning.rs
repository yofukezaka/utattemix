//! 曲の位置合わせの、調整してよい値。 値を変えるときはここだけを直す。

/// どちらかの音がこの秒数に満たなければ「合わない」とする。 f232 の初期値。
pub(super) const MIN_SECONDS: u64 = 30;
/// 選んだ続きが合う範囲がこのフレーム数 (30 秒) に満たなければ「合わない」とする。 f232 の初期値。
pub(super) const MIN_MATCH_FRAMES: usize = 300;
/// 曲の一部だけの続きは、範囲の中の度合いの平均がこれに満たなければ「似ている度合いが低い」として
/// 合わないとする。
///
/// 違う曲でも、和音がときどき重なると、30 秒を超える続きができ、競合にも勝つことがある。 旋律が
/// 伴奏より約 11 dB 小さい合成の曲で下限を外すと、そういう続きの度合いの平均は 0.62 以下だった。
/// 正しい答えの続きは、下から 1% が 0.74 で、最小の 0.645 はこの値に満たない。
///
/// 限界: 実曲では確かめていない。 旋律が大きい曲と、和音の構成が違うカラオケでは度合いが下がるので、
/// 正しい続きもこの値に満たないことがある。
pub(super) const PARTIAL_SCORE_MIN: f64 = 0.65;
/// 曲の全体の続きは、範囲の中の度合いの平均 × 範囲のフレーム数がこれ (15 秒分) に満たなければ、
/// 「似ている度合いが低い」として合わないとする。
///
/// 曲の全体が続くこと自体が強い証拠なので、長い曲では低い度合いも許す (240 秒の曲で 0.0625)。 短い
/// 曲では、偶然の続きが全体に届くことがあるので、高い度合いが要る (30 秒の曲で 0.5)。 36 秒の合成の
/// 違う曲で、全体に届いた偶然の続きは約 10 秒分、正しい続きはほぼすべて 15 秒分以上だった。
///
/// 限界: 実曲では確かめていない。 区間の並びと小節数、テンポ、打楽器が同じで、定番の和音進行を使う
/// 120〜240 秒の合成の違う曲は、380 例中 11 例が曲の全体で合った (度合いの平均 0.43〜0.65。 1 拍に半分の
/// 速さの確認を足す前の値)。 歌が大きい正しい曲と度合いが重なるので、この値を上げても分けられない。
pub(super) const WHOLE_SCORE_FRAMES_MIN: f64 = 150.0;
/// 1 拍の秒の下限と上限。 カラオケから求めた値をこの範囲に収める。 f232 の初期値。
pub(super) const BEAT_SECONDS_MIN: f64 = 0.4;
pub(super) const BEAT_SECONDS_MAX: f64 = 1.0;
/// 拍が分からないときの 1 拍の秒。 f232 の初期値。
pub(super) const BEAT_SECONDS_DEFAULT: f64 = 0.5;

/// 進捗の重み: 段が終わるときの全体の割合。 順は、12 kHz への変換、音高クラス、回転、カラオケの発音の
/// 強さ、窓ごとの候補、原曲の発音の強さで、残りは 1.0 まで。 f232 の初期値。
pub(super) const RESAMPLE_END: f64 = 0.10;
pub(super) const CHROMA_END: f64 = 0.30;
pub(super) const ROTATION_END: f64 = 0.50;
pub(super) const KARAOKE_ENVELOPE_END: f64 = 0.575;
pub(super) const WINDOW_END: f64 = 0.80;
pub(super) const SONG_ENVELOPE_END: f64 = 0.95;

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
/// 音域の大きさが、基準のフレームのこの比に満たないフレームは無音とする。 f232 の初期値。
pub(super) const CHROMA_LEVEL_GATE_RATIO: f64 = 0.01;
/// 無音の判定の基準のフレームは、大きさが 0 でないフレームを小さい順に並べた、この百分率の位置。
/// 合成の曲で直した値 (ADR 0060)。
pub(super) const CHROMA_LEVEL_REFERENCE_PERCENT: usize = 95;
/// 音域の大きさが、そのフレームの全ビンの大きさのこの比に満たないフレームは無音とする。 f232 の初期値。
pub(super) const CHROMA_BAND_FLOOR_RATIO: f64 = 1e-5;

/// 原曲を分ける窓の長さ (音高クラスのフレーム。 20 秒)。 f232 の初期値。
pub(super) const WINDOW_FRAMES: usize = 200;
/// 窓をずらす間隔 (フレーム。 5 秒)。 f232 の初期値。
pub(super) const WINDOW_HOP_FRAMES: usize = 50;
/// 曲の終わりに足す窓は、直前の窓からこのフレーム数 (1 秒) 以上離れるときだけ足す。 f232 の初期値。
pub(super) const WINDOW_MIN_LAST_HOP_FRAMES: usize = 10;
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
/// その窓の最高の度合いのこの比に満たない候補は残さない。 合成の曲で直した値 (ADR 0060)。
pub(super) const CANDIDATE_RELATIVE_MIN: f64 = 0.8;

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

/// 細かい直しで点の前後に比べる秒。 範囲の端から最初と最後の点までの秒でもある。 f232 の初期値。
pub(super) const REFINE_HALF_WINDOW_SECONDS: f64 = 4.0;
/// 細かい直しの点を置く間隔 (秒)。 f232 の初期値。
pub(super) const REFINE_POINT_STEP_SECONDS: f64 = 5.0;
/// 発音の強さの平方根をならすガウス窓の標準偏差 (フレーム。 3 フレームで 12 ms)。 f232 の初期値。
pub(super) const REFINE_SMOOTHING_FRAMES: f64 = 3.0;
/// 1 回目に合わせるずれの、片側の幅 (秒)。 f232 の初期値。
pub(super) const REFINE_COARSE_LAG_SECONDS: f64 = 0.25;
/// 2 回目に合わせ直すずれの、片側の幅 (秒)。 f232 の初期値。
pub(super) const REFINE_FINE_LAG_SECONDS: f64 = 0.06;
/// 相関の列の平均と、近くの点の線に使う、前後それぞれの点の数。 f232 の初期値。
pub(super) const REFINE_NEIGHBOR_POINTS: usize = 4;
/// 前だけ、後ろだけの点の線を引く、その側の近い点の数。 その側の点がこれに満たなければ、線を
/// 引かない。 合成の曲で直した値 (ADR 0060)。
///
/// 限界: 速さの比がなだらかに変わる曲では、線は正しい点から外れる。 変化が 120 秒で約 6% を超えると、
/// どの線からも `REFINE_LINE_TOLERANCE_SECONDS` を超えて外れ、正しい点も落ちる。 また、隣り合う 2 点が
/// 同じ向きに約 20〜40 ms 外れると、互いを含む線の近くになり、落ちずに残る。
pub(super) const REFINE_SIDE_POINTS: usize = 3;
/// 山の相関がこれに満たない点は使わない。 f232 の初期値。
pub(super) const REFINE_CORRELATION_MIN: f64 = 0.2;
/// 近くの点の線から、この秒を超えて外れる点は使わない。 f232 の初期値。
pub(super) const REFINE_LINE_TOLERANCE_SECONDS: f64 = 0.02;

/// 残る点がこの数に満たなければ、対応を決めない。 f232 の初期値。
pub(super) const TIME_POINT_MIN: usize = 3;
/// すべての点のずれが中央値からこの秒以内なら、テンポが同じとする。 f232 の初期値。
pub(super) const SAME_TEMPO_TOLERANCE_SECONDS: f64 = 0.03;
/// 点の列を間引くときに、直線から許すずれ (秒)。 f232 の初期値。
pub(super) const THINNING_TOLERANCE_SECONDS: f64 = 0.01;
