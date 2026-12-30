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
