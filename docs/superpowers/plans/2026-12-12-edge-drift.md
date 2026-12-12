# 音符の端のドリフト (f041) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符を「先頭のしゃくりの区間」「安定した区間」「末尾のフォールの区間」に分け、ドリフトを区間ごとに求め直す。 これで、ビブラートの途中で始まる・終わる音符の端で、ドリフトが揺れを追わないようにする。

**Architecture:** vox-analysis の `expression.rs` の `decompose` だけを変える。 区間は既存の `stable_range` が決める。 しゃくり・フォールの区間は、ドリフト = swing (F0 − 中心音高) とする。 安定した区間は、端の傾きを延ばした直線で前後を埋めてから 3 Hz の低域通過に通す。 境目の近くでは、オフセットを線形に減らしてつなぐ。 公開 API、保存の形式、`METHOD_VERSION` は変えない。

**Tech Stack:** Rust (vox-analysis。 依存は足さない)

**Spec:** [docs/superpowers/specs/2026-12-12-f041-edge-drift.md](../specs/2026-12-12-f041-edge-drift.md)。 Issue #87。 design doc: [2026-12-12-vibrato-drift-and-tuning-design.md](../specs/2026-12-12-vibrato-drift-and-tuning-design.md)

## Global Constraints

- 区間は `stable_range` の範囲と同じとする。 前をしゃくりの区間、後をフォールの区間とし、タグの有無によらない。 安定した部分が空なら、音符全体を安定した区間とする。
- しゃくり・フォールの区間は、ドリフト = F0 − 中心音高、モジュレーション = 0 とする。 つないだ後も変えない。
- 安定した区間は、f028 と同じ 3 Hz の 4 次 Butterworth を前向き・後ろ向きにかける。 前後は奇の折り返しでなく、端の傾きを延ばした直線で埋める。 フレームのレートが遮断周波数の 2 倍以下なら、そのまま返す (f028 のまま)。
- つなぎは安定した区間の側だけで行い、範囲は境目から 180 ms 以内とする。
- 中心音高 + ドリフト + モジュレーション = F0 を保つ。 中心音高、安定した部分の決め方、タグの条件、公開 API、保存の形式は変えない。 `METHOD_VERSION` は 1 のままとする。 スレッドの数によらず、ビット単位で同じ結果にする。
- 意図して期待値を変えるテストは、`expression.rs` の `lowpass_follows_a_slow_sway_with_no_phase_shift_and_a_bounded_edge_error` と、`tests/vocal_expression.rs` の `n7_vibrato_goes_to_modulation_and_slow_sway_to_drift` の 5.5 Hz のドリフトの許容値だけとする。 vox-analysis 以外のクレートのテストは、期待値 (literal) を変えずに成功する。
- テストの期待値と許容値は literal で書く。 本番の関数で期待値を計算しない。 境界は両側の値で確かめる。

## 設計の根拠 (試作の測定)

試作 (コミットしない。 本番と同じ `Biquad`・`stable_range` を写したもの) で、候補を合成信号で比べた。 dev = |中心音高 + ドリフト − 7000| (セント。 中心が 7000 の信号)。

- 単純な直線の延長は、ビブラートの位相によらないことと、1 Hz の揺れを追うことが両立しない。 一様重み・当てはめ長 54 フレームは、ビブラートの端が 15.7、1 Hz の誤差が 5.8〜10 だった。 Hann 重み・108 フレームは、ビブラートの端が 8.6、1 Hz の誤差が 30 だった。
- 短い直線と長い直線を、短い当てはめの残差 RMS で混ぜる (下の `edge_line`) と両立する。 ビブラートの端 (4〜8 Hz、64 位相) は 7.7〜17.2 で、f028 は 48.6〜54.1 だった。 1 Hz・振れ幅 100 の誤差は 2.61 (全位相で 5.65) で、f028 は 0.99 / 2.15 だった。
- つなぎをオフセットを減らす形にすると、1 Hz の誤差が 15.3 から 5.65 に下がる (定数に引き寄せる形との比較)。 線形の重みは、余弦の重みよりなめらかさの最悪が小さい (2.99 と 3.72)。
- 既知の限界: ビブラートと 1 Hz の揺れが重なると、端の dev は 22.6〜37.5 になる (f028 は 50)。 これは本 feature の範囲外とし、D8 の測り直しで実音源での影響を記録する。

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| 端の傾きの求め方・当てはめの長さ・埋めるフレームの数 | `edge_line`: 区間の端から内側の短い窓 (一様重み、`EDGE_FIT_SHORT_FRAMES` = 36) と長い窓 (Hann 重み `w(x) = sin²(π (x + 0.5) / L)`、`EDGE_FIT_LONG_FRAMES` = 108) の 2 本の重み付き最小二乗の直線を作る。 短い当てはめの残差 RMS `r` から `λ = clamp((6 − r) / (6 − 3), 0, 1)` を求める (`EDGE_FIT_RESIDUAL_LOW_CENTS` = 3.0、`EDGE_FIT_RESIDUAL_HIGH_CENTS` = 6.0)。 埋める直線は `λ·短 + (1 − λ)·長` で、値と傾きは区間の端 (x = 0) での当てはめ直線のもの (端のフレームの値ではない)。 外側へ `EDGE_PAD_FRAMES` = 60 フレーム埋め、通した後に捨てる。 窓の長さは min(L, n) とする。 フレームの数はどれも 200 フレーム/s での値で、`frames_within` と同じく ms から求める (36 = 180 ms、108 = 540 ms、60 = 300 ms) |
| 短い区間の傾き | 当てはめの長さが 4 未満なら、傾き 0、値は窓の平均とする。 n = 1 なら、傾き 0、値はそのフレームの値とする |
| つなぎの長さと重みの形 | `blend_edges`: 範囲は `BLEND_FRAMES` (180 ms。 200 フレーム/s で 36)。 重みは線形 `w(j) = 1 − j / B` (j は境目に接するフレームを 0 とした番号。 j ≥ B なら 0)。 オフセット形で、`drift[j] = lp[j] + w_lead(j)·(s_lead − lp[0]) + w_tail(j)·(s_tail − lp[n − 1])`。 `s_lead` はしゃくりの区間の最後のフレームの swing、`s_tail` はフォールの区間の最初のフレームの swing。 区間がない側は、その項がない |
| つなぎが重なるとき | 各側の B を `min(B, ceil(n / 2))` に制限する。 そのうえで、`w_lead + w_tail > 1` のフレームは両方を和で割る (n = 1 のときだけ効く) |
| D3 の「跳ばない」の許容値 | 1.0 セント (\|Δドリフト\| ≤ \|ΔF0\| + 1.0)。 試作の最悪は −0.30 |
| 関数の分け方と名前 | `fn drift_by_parts(swing: &[f64], range: Range<usize>, frame_rate: f64, blend_frames: usize) -> Vec<f64>` を置き、`decompose` は `stable_range` の範囲でこれを呼ぶ (短い区間のテストは範囲を直接渡す)。 `zero_phase_lowpass(values, frame_rate)` は残し、埋め方を `edge_line` による直線の延長に変える。 埋める直線は `EdgeLine { value: f64, slope: f64 }` で、`fn edge_line(values: &[f64], from_start: bool) -> EdgeLine` が求める。 `from_start` が偽なら、末尾から内側へ向きを反転して当てはめる。 `fn blend_edges(lowpassed: &mut [f64], lead: Option<f64>, tail: Option<f64>, blend_frames: usize)` を置く。 `decompose` は、区間を分け、安定した区間に `zero_phase_lowpass` と `blend_edges` をかけ、区間の外は swing をそのまま使う |
| 合成信号と許容値 | 下の Task 1 の表のとおり (試作の最悪の約 2 倍) |
| 検証の手段とテストの置き場所 | すべて `cargo test`。 D1〜D3・D5・D6・D10 と関数の単体テストは `expression.rs` のテストに置く (`decompose` は `pub(crate)`)。 D4・D9 は `tests/vocal_expression.rs` (`analyze_vocal` を通す)。 D7 は既存の `vocal.rs` の `METHOD_VERSION` のテストと文書。 D8 は Task 3 の手元の測定 |
| 測り直しの記録とコード | 記録は `docs/thoughts/2026-12-12-f041-real-vocal-edge-drift-remeasure.md` に置く (オーケストレーターが書く)。 測るコードはスクラッチのフォルダの別のクレートに置き、`vox-analysis` と `vox-io` にパスで依存する。 リポジトリには置かず、コミットしない |

---

### Task 1: vox-analysis: 区間ごとのドリフト

**Files:**
- Modify: `crates/vox-analysis/src/expression.rs` (`zero_phase_lowpass` の埋め方、`EdgeLine`、`edge_line`、`blend_edges`、`decompose`、定数、モジュールの doc comment、テスト)
- Modify: `crates/vox-analysis/tests/vocal_expression.rs` (n7 の許容値、D4)
- Modify: `docs/tech-spec.md` (176 行の表現の分解の行、189 行のドリフトの説明)、`docs/glossary.md` (27 行の「ドリフト」)

**Interfaces:**
- Produces: `decompose` の振る舞い (公開 API は変えない)

- [ ] **Step 1: 失敗するテストを書く**

合成信号は `vib(n, A, hz, φ0)[k] = 7000 + A·sin(2π(hz·k/200 + φ0))` (k = 0..n−1、セント、hop 240・48000 Hz で 200 フレーム/s) とする。 `dev[k] = |center + drift[k] − 7000|` とする。 swing = F0 − center、modulation = swing − drift。

| テスト (expression.rs) | 入力 | assert |
| --- | --- | --- |
| `edge_line_of_a_straight_line_is_exact` | `values[k] = 10 + 0.5 k` (n = 200)、両端 | 値と傾きが (10, 0.5) と (109.5, −0.5) (末尾は内側へ反転した向き) に 1e-9 以内で一致する |
| `edge_line_of_short_inputs` | n = 1 (値 3)、n = 3 (1, 2, 6) | n = 1 は (3, 0)。 n = 3 は (3, 0) (窓が 4 未満で平均・傾き 0) |
| `blend_edges_moves_from_the_boundary_value_to_the_lowpass_linearly` | lp = 0 が 100 フレーム、lead = 10、tail なし、B = 36 | drift[0] = 10、drift[18] = 5、drift[35] = 10/36、drift[36] = 0 (1e-12 以内) |
| `blend_edges_limits_each_side_to_half_and_normalizes` | lp = 0、n = 1・2・5、lead = 10、tail = −20、B = 36 | n = 1 (各側 B = 1、和 2 で割る): drift = [−5]。 n = 2 (B = 1): [10, −20]。 n = 5 (B = 3): [10, 20/3, −10/3, −40/3, −20]。 どれも 1e-12 以内 |
| `d1_scoop_and_fall_frames_take_the_swing_and_no_modulation` | しゃくり (`7000 − 150·(1 − k/40)`、k < 40) + 安定 (A = 50 の 5.5 Hz と、A = 0 の 2 通り) + フォール (`−200·(k − 189)/50`、k ≥ 189)、n = 240 | 区間の外のフレームで \|drift − swing\| ≤ 1e-9、\|modulation\| ≤ 1e-9。 A = 50 では、境目から 36 フレームより内側の安定した区間で、modulation の最大と最小の差が 70 以上 (揺れを表す。 揺れの山と谷の差は 100)。 `vib(200, 50, 5.5, 0.25)` (しゃくり・フォールなし) では、`stable_range` が 0..200 |
| `d1_trim_boundaries_are_the_f028_ones` | 先頭が中央値 − 20 ちょうど / − 20.5、末尾が − 50 ちょうど / − 50.5 の 5 フレームと、7000 の 95 フレーム | ちょうどの側は区間に入らない (drift が低域通過の値で、swing と一致しないフレームがある)。 超えた側は、その 5 フレームで drift = swing。 先頭の窓の 250 ms (50 フレーム目まで) と 251 ms 相当 (51 フレーム目) の境界は、既存の `stable_range_start_window_is_250_ms_inclusive` に任せる |
| `d2_vibrato_crossing_phases_do_not_leave_the_swing_in_the_edge_drift` | `vib(n, 50, 5.5, φ0)`、(n, φ0) = (201, 0)・(201, 0.5)・(200, 0)・(200, 0.5)・(128, 0)・(128, 0.5) | 最初の 36 フレームと最後の 36 フレームで dev < 17.0、\|drift\| < 20.0 (spec の「ドリフトの絶対値」。 試作の最悪 9.98)。 同じ範囲の modulation の最大と最小の差が 60 以上 |
| `d2_a_one_hertz_sway_stays_in_the_drift` | `vib(n, 50, 1.0, 0)`、n = 201・401 | すべてのフレームで \|drift − swing\| < 5.5 |
| `d6_peaks_and_untrimmed_troughs_at_the_edges_stay_out_of_the_drift` | 山と山: `vib(183, 50, 5.5, 0.25)`。 山で始まる: `vib(201, 50, 5.5, 0.25)`。 先頭の浅い谷: `vib(201, 15, 5.5, 0.75)`。 末尾の浅い谷: `vib(201, 45, 5.5, 0.25)` | `stable_range` が 0..n (区間に入らない)。 端の 36 フレームの dev が、山は < 6.0、先頭の浅い谷は < 2.5、末尾の浅い谷は < 7.0。 spec の「ドリフトの絶対値」でも確かめる: 実装者が同じ範囲の \|drift\| の最悪を測り、その約 2 倍を小数 1 桁に切り上げた literal を限界にする (測った値を報告とテストのコメントに書く)。 f028 では同じ assert が失敗することも報告に書く |
| `d10_deep_troughs_become_scoop_and_fall_frames` | 先頭: `vib(201, 50, 5.5, 0.75)`。 末尾: `vib(201, 60, 5.5, 0.25)` | 区間に入るフレーム (先頭は 7 フレーム、末尾は 4 フレーム。 試作の値) で \|drift − swing\| ≤ 1e-9 かつ \|modulation\| ≤ 1e-9。 区間の最後のフレームと安定した区間の最初のフレームを assert で示す。 境目から 36 フレームより内側の安定した区間で \|drift\| < 8.0。 先頭の深さの境界の両側として、`vib(201, A, 5.5, 0.75)` で A = 20 と 25 のどちらが区間に入るか (入るフレームの数) を実装者が測り、両方を literal で確かめる (近い 2 つの値が入る側と入らない側に分かれなければ、分かれる 5 刻みの組に改め、報告に書く)。 末尾の深さの境界の両側として、末尾が `vib(201, 50, 5.5, 0.25)` なら区間に入らず、`vib(201, 55, 5.5, 0.25)` なら末尾の 3 フレームが入る (中心音高は中央値で 7000 からずれるため、谷の深さの境界は振れ幅で表す。 試作の値) |
| `d3_the_drift_does_not_jump_at_the_boundaries` | d1 の A = 50 の信号の φ を 48 通り (φ = i/48、`7000 + 50·sin(2π(5.5·k/200 + φ)) + scoop + fall`) | 両方の境目で \|Δdrift\| ≤ \|ΔF0\| + 1.0。 最後のしゃくりフレームから最初のフォールフレームまでの、隣り合う \|Δdrift\| の最大が < 6.0。 区間の外の \|modulation\| ≤ 1e-9 |
| `d5_center_plus_drift_has_no_vibrato_inside_and_equals_f0_outside` | d1 の A = 50 の信号 (φ を 48 通り) | フレーム 76〜152 の dev < 8.5。 区間の外で \|center + drift − F0\| ≤ 1e-9 |
| `short_stable_parts_stay_finite_and_continuous` | しゃくり 20 フレーム (`7000 − 150 + 6.5·i`) + 安定 n フレーム (`7000 + 50·sin(2π(5.5·j/200 + φ))`、φ = i/16) + フォール 30 フレーム (`7000 − 60 − 7·i`)、n = 1・2・5・20・40・72。 swing は中心 7000 からの差とし、範囲 (20..20 + n) を `drift_by_parts` に直接渡す | すべて有限。 \|drift + modulation − swing\| ≤ 1e-9。 n ≥ 2 で両方の境目の \|Δdrift\| ≤ \|ΔF0\| + 1.0、n = 1 で ≤ \|ΔF0\| + 20.0 |
| 既存の `lowpass_follows_a_slow_sway_with_no_phase_shift_and_a_bounded_edge_error` (意図した変更) | 変えない | 内側 (40..=160) の限界を 0.6、端の限界を 5.5 に改める。 コメントの測った値も改める |
| 既存の `lowpass_keeps_a_constant_and_short_inputs` | 変えない | 期待値は変えない |

`tests/vocal_expression.rs`:
- `n7_vibrato_goes_to_modulation_and_slow_sway_to_drift` (意図した変更): 5.5 Hz のドリフトの許容値 6.5 を、\|drift\| < 2.0、\|center + drift − 6900\| < 1.5 に締め、「折り返しの長さ」のコメントを改める。 1 Hz の許容値は変えない。
- `d4_every_frame_keeps_center_plus_drift_plus_modulation_equal_to_f0`: `sequence_a_with_silence()`・`sequence_e()` と、ほかのテストファイル (`vocal_segmentation.rs` の `sequence_a`〜`sequence_e`) の列を同じ形で写すか、共通の補助に移す。 さらに、d1・d3・d5・d6・d10 の音符を `note_estimator` で作った入力の `analyze_vocal` の結果で、すべての音符のすべてのフレームで `center + drift + modulation(...)` と F0 の差が 1e-9 以下であることを確かめる。 中心音高は、`stable_range` の範囲の F0 の中央値と等しいことを、d1 の音符で literal の値 (信号から手で求めた中央値) で確かめる。

- [ ] **Step 2: 実行して失敗を確かめる**

Run: `cargo test -p vox-analysis`
Expected: 新しい関数が未定義でコンパイルできない。 スタブを置くと、D1 (区間の外の drift = swing)、D3、D6、D10 と、関数の単体テストが assert で失敗する。 D2 の交差の位相は f028 でも通る (試作の測定。 f028 は 1.4〜8.0)。 このことを報告に書く。

- [ ] **Step 3: 実装する**

`### 実装計画で決めること への答え` の表のとおりに実装する。 区間ごとの組み立ては次のとおり。
1. 範囲 `r = stable_range(...)` を求める (空なら 0..n)。 中心音高は今のまま求める。 swing を求める。
2. `lp = zero_phase_lowpass(&swing[r], frame_rate)` を求める。
3. `blend_edges(&mut lp, lead, tail, frames_within(180, hop, sample_rate))` をかける。 `lead` は `r.start > 0` なら `Some(swing[r.start − 1])`、`tail` は `r.end < n` なら `Some(swing[r.end])` とする。
4. `drift` は、区間の外は swing、`r` の中は `lp` とする。

定数の名前は表のとおりとする。 埋める長さと窓の長さは、ms から `frames_within` で求める。 一様重みの窓は 180 ms、長い窓は 540 ms、埋める長さは 300 ms とする。 `REFLECT_FRAMES` は消す。 モジュールと関数の doc comment を、区間ごとの求め方に改める。

- [ ] **Step 4: 実行して成功を確かめる**

Run: `cargo test -p vox-analysis`、続けて `cargo test --workspace`
Expected: 全件 PASS。 vox-analysis 以外のクレートのテストは、期待値を変えずに通る。 失敗したテストがあれば、本番の挙動を確かめずに期待値を変えない。 BLOCKED として報告する。

- [ ] **Step 5: 文書を改める (D7)**

tech-spec と glossary のドリフトの説明を、区間ごとの求め方に改める。 しゃくり・フォールの区間 (中心音高の計算が外したフレーム) は F0 − 中心音高とする。 安定した区間は、端の傾きを延ばした直線で埋めた 3 Hz の低域通過とし、境目から 180 ms で前の区間の値からつなぐ。 `METHOD_VERSION` が 1 のままであることは、既存の `vocal.rs` のテスト (`assert_eq!(METHOD_VERSION, 1)`) で確かめる。

- [ ] **Step 6: コミット**

`git commit -m "fix: 音符の端のドリフトがビブラートの揺れを追わないように、区間ごとにドリフトを求める"` (文書は同じコミットか、続く `docs:` のコミットにする)

---

### Task 2: 手元の歌声 3 本の測り直し (D8 の数値)

**Files:** リポジトリのファイルは変えない。 測るコードはスクラッチのフォルダ (`D:/Users/syn/AppData/Local/Temp/claude/s/325950255678/scratchpad/edgedrift-measure/`) に置く。

- [ ] **Step 1: 測るコードを作る**

#84 の記録 (`docs/thoughts/2026-12-12-issue84-real-vocal-vibrato-edge-drift.md`) の条件と指標で測る。 音源は main のチェックアウトの `test-audio/local/` にある (コミットしない)。 3 本と記録の番号の対応は dispatch で渡す。 ファイル名は記録にも報告にも書かない。

本 Task は、Task 1 の最終レビューとその修正の後 (`expression.rs` が確定した後) に実行する。 その後で `expression.rs` が変わったら測り直す。 測るクレートは 2 つの vox-analysis にパスで依存する。 新しい版は本 worktree の `crates/vox-analysis`、f028 の基準は main のチェックアウトの `crates/vox-analysis` (`origin/main`。 f041 を含まない) とする。

`analyze_vocal` (`Pyin::new()`) の結果から、次を求める。
- 音符の数。
- 両端のフレームと、端から 5 フレーム内側の \|F0 − 中心音高 − ドリフト\| の中央値。 #84 の値と比べられるように全体の中央値を出し、それとは別に、端がしゃくり・フォールの区間に入っている端と、安定した区間の端とに分けた中央値と、それぞれの数を出す (区間に入っている端は、本 feature では定義により 0 になるため)。
- 周期的な揺れのある音符の数と `Vibrato` のタグの数 (#84 と同じ基準)。
- ビブラートの端で揺れを追った量 (#84 と同じ当てはめと対象の条件)。

#84 の記録にある数値 (f028) と並べて書く。 同じコードを `origin/main` (f028) の vox-analysis に向けて動かし、#84 の値が再現することも確かめる。 再現しない場合は、差と考えられる理由を書く。

- [ ] **Step 2: 数値を報告する**

結果は報告のファイルに表で書く。 `docs/thoughts/` の記録はオーケストレーターが書く。 測った時点で f042 (#88) は未マージである (#88 は本 Issue の後に実装する)。
