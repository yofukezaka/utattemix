//! 原曲とカラオケの時間の対応を求める。 段ごとに 1 ファイルの純粋な計算に分ける。

#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod chains;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod chroma;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod parallel;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod refine;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod span;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod time_points;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod tuning;
#[cfg_attr(not(test), expect(dead_code, reason = "Task 6 の align_songs が使う"))]
mod windows;

/// 境界の値を比べるときの、浮動小数の丸めの誤差の許し。
const ROUNDING: f64 = 1e-9;

/// 速さの比 (カラオケの時間 ÷ 原曲の時間) が、扱う範囲に収まるか。 両端を含む。
fn ratio_in_range(ratio: f64) -> bool {
    let limit = tuning::RATIO_LIMIT;
    (limit.recip() - ROUNDING..=limit + ROUNDING).contains(&ratio)
}
