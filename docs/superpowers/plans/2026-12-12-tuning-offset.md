# 音程のずれに合わせた HMM の音高の状態 (f042) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** トラックの有声のフレームの F0 から、音程の半音からのずれを 1 つ推定し、音符分割の HMM の音高の状態をその分ずらす。 これで、音程のずれた歌声のビブラートが、同じ音高の複数の音符に分かれないようにする。

**Architecture:** vox-analysis に推定のモジュール `tuning.rs` を足す。 `segment.rs` の観測の費用に、ずれを足した状態の音高を使う。 `vocal.rs` の `analyze_vocal` は、F0 推定の後でずれを推定し、`segment_notes` に渡す。 ずれは返さず、保存もしない。

**Tech Stack:** Rust (vox-analysis。 依存は足さない)

**Spec:** [docs/superpowers/specs/2026-12-12-f042-tuning-offset.md](../specs/2026-12-12-f042-tuning-offset.md)。 Issue #88。 推定方法の判断: [docs/thoughts/2026-12-12-f042-tuning-offset-estimator.md](../../thoughts/2026-12-12-f042-tuning-offset-estimator.md)

## Global Constraints

- ずれは `analyze_vocal` の 1 回の呼び出しごとに 1 つ求め、HMM の観測の費用で、状態の音高と F0 を比べるところだけに使う。 境界の規則 (しゃくり・上から下がって入る音符・フォールの結合、短い音符) と発音検出は、ずらさない F0 を使う。
- 状態の数 (音符の外 1 と、61 の音高ごとの「始まり」「続き」)、状態の間隔 (100 セント)、遷移と観測の費用の形は変えない。 ずれが 0 なら、音符の分かれ方は f028 と同じである。
- ずれは `VocalAnalysisOutput` (`AnalysisFrames`・`AnalyzedNote`) に入れない。 `analyze_vocal` の引数と戻り値の形は変えない。 中心音高・ドリフト・`AnalysisFrames` の F0 はずらさない。 `METHOD_VERSION` は 1 のままとする。
- ずれはフレームの順に逐次に求め、スレッドの数によらずビット単位で同じ値にする。
- `segment.rs` の単体テストと、vox-analysis 以外のクレートのテストは、期待値 (literal) を変えずに成功する (呼び出しにずれ 0.0 の引数を足すだけの変更は可)。
- テストの期待値と許容値は literal で書く。 本番の関数で期待値を計算しない。 境界は両側の値で確かめる。

## 実装計画で決めること への答え

| 項目 | 決定 |
| --- | --- |
| ずれの推定の値 | 平滑は中心の移動平均で、前後 200 ms (`SMOOTH_HALF_MS`)。 区間の端では窓を区間の中に切り詰める。 安定は、前後 250 ms (`STABLE_HALF_MS`) の窓の平滑値の最大 − 最小が 20.0 セント以下 (`STABLE_RANGE_CENTS`) とし、窓が区間に収まるフレームだけを数える。 安定したフレームの数の下限は 100 ms (`MIN_STABLE_MS`)、合成ベクトルの長さのしきい値は 0.3 (`MIN_RESULTANT`)。 ms からフレームの数への換算は、`expression.rs` の `frames_within` と同じ切り捨てとする。 200 フレーム/s では、平滑が前後 40 フレーム、安定の窓が前後 50 フレーム、下限 20 フレームになる。 判断記録の試作の値 (前後 150 ms・150 ms・30 セント) では、f028 の N7 のゆっくりした揺れ (1 Hz、振れ幅 100) の山と谷が安定したフレームになって推定が +47 になり、音符が 3 つに分かれた。 64 通りの組を試作で比べ、N7・T1〜T3・列 (a)〜(e)・手元の歌声 3 本をすべて満たし、0.75〜3 Hz・振れ幅 40〜100 の揺れ 140 件で 1 つも分かれない、この組を選んだ (判断記録の追記) |
| -50 と +50 のどちらで表すか | (−50, +50] とする。 `atan2` の値が −50 以下なら 100 を足す |
| ずれを HMM に渡す方法と、状態の音高の範囲の端 | `viterbi_states`・`segment_notes` に `tuning_offset: f64` の引数を足す (`stop` の前)。 状態 p の音高は `3300 + tuning_offset + 100 p` とする。 範囲の端は特別に扱わない (61 の状態を丸ごとずらす。 端の外の F0 は観測の費用の上限で頭打ちになる) |
| 推定の関数の置き場所と名前 | 新しいモジュール `crates/vox-analysis/src/tuning.rs` に置く。 `pub(crate) fn estimate_tuning_offset(f0: &[Option<Cents>], hop: usize, sample_rate: u32) -> f64` が推定する。 中の 2 段を分ける: `fn stable_fraction_sums(...) -> FractionSums` (`FractionSums { cos: f64, sin: f64, count: usize }`) と、`fn offset_from_sums(sums: FractionSums, min_count: usize) -> f64` (`min_count` は呼び出し側が `frames_within(MIN_STABLE_MS)` で渡す。 下限の値は `stable_frames_need_a_window_inside_the_run` の 119/120 で確かめる)。 `frames_within` は `expression.rs` から `stats.rs` に移し、`pub(crate)` にして両方から使う |
| 進捗の重み | ずれの推定はフレームの数に比例する軽い処理なので、新しい段を作らない。 音符分割の段 (`ONSET_END`〜`SEGMENT_END`) の初めに行い、進捗の値は変えない |
| 合成信号と T1 の許容値・「±50 の手前」 | 下の Task 1 の表のとおり。 「+50 の手前」は +49、「-50 の手前」は −49。 「d に近い」の許容値は、円周の距離 `((e − d + 50).rem_euclid(100) − 50).abs()` で 2.0 セント (試作の最悪は 1.1)。 vox-testkit に部品は足さない (`voice` を使う) |
| T3 のレガートのつなぎ方と正解の境界 | 段差でつなぐ (音高を境界の時刻で切り替える)。 正解の境界は、切り替えの時刻とする |
| 確かめる手段とテストの置き場所 | すべて `cargo test`。 T1 と推定の境界は `tuning.rs` の単体テストに置く。 T2 は、ずれを 0 に固定した分割と比べる必要があるので、`vocal.rs` の単体テスト (内部の関数でずれを固定できる) に置く。 T3・T4 は `tests/vocal_segmentation.rs` (公開の `analyze_vocal` を通す)。 T5 は既存の `method_version_is_1` と文書。 T7 は既存のテスト。 T6 は Task 2 の手元の測定 |
| 測り直しの記録とコード | 記録は `docs/thoughts/2026-12-12-f042-real-vocal-split-remeasure.md` に置く (オーケストレーターが書く)。 測るコードはスクラッチのフォルダの別のクレートに置き、`vox-analysis` にパスで依存する。 リポジトリには置かず、コミットしない |

---

### Task 1: vox-analysis: ずれの推定と HMM の状態のずれ

**Files:**
- Create: `crates/vox-analysis/src/tuning.rs`
- Modify: `crates/vox-analysis/src/lib.rs` (`mod tuning;`)、`crates/vox-analysis/src/stats.rs` (`frames_within` を移す)、`crates/vox-analysis/src/expression.rs` (`frames_within` の参照先)、`crates/vox-analysis/src/segment.rs` (`observation_cost`・`fill_first_frame`・`viterbi_states`・`segment_notes` の引数、単体テストの呼び出し)、`crates/vox-analysis/src/vocal.rs` (推定と受け渡し、T2 のテスト)
- Modify: `crates/vox-analysis/tests/vocal_segmentation.rs` (T3・T4)
- Modify: `docs/tech-spec.md` (184 行の HMM の説明)、`docs/glossary.md` (`segment_notes` の行の近くに「音程のずれの推定」の行 `estimate_tuning_offset`)

**Interfaces:**
- Produces: `estimate_tuning_offset(f0, hop, sample_rate) -> f64` (crate 内)。 `segment_notes(f0, loudness_db, onset, hop, sample_rate, tuning_offset, stop)`、`viterbi_states(f0, onset, tuning_offset, stop)`

- [ ] **Step 1: 失敗するテストを書く**

フレームは 200 フレーム/s (hop 240、48000 Hz)。 円周の距離は `circ(e, d) = ((e − d + 50).rem_euclid(100) − 50).abs()`。 ビブラートは `A·sin(2π·5.5·t)` (t は各ビブラートの音の始まりからの秒) とする。 試作の推定の誤差は、混在の列で 0.22〜0.30、1 つの音で 0.17 以下、打ち消し合う 4 音で 0.000 だった。

`tuning.rs` の単体テスト (T1 と推定の境界):

| テスト | 入力 | assert |
| --- | --- | --- |
| `t1_estimates_the_offset_of_a_mixed_sequence` | 先頭 0.1 s 無声、[安定 6900 + d 0.8 s、ビブラート 7100 + d (A = 30) 0.8 s、安定 7200 + d 0.8 s、ビブラート 6700 + d (A = 30) 0.8 s]、音の間は無声 40 ms。 d = 0、+49、−49 | `circ(e, d) <= 2.0`。 e は (−50, +50] に入る |
| `t1_the_seam_at_plus_minus_50_points_to_the_same_states` | 同じ列で d = +50 (A = 40) と、d = +45・−45 (A = 40) | d = +50 は `circ(e, 50) <= 2.0` で、e は (−50, +50] に入る (−50 は返さない)。 ±45 は `circ <= 2.0` |
| `t1_a_wide_vibrato_does_not_flip_the_estimate` | 1 つの音 6900 + d、1.2 s、A = 40・45・49 (振れ幅 80・90・98)。 d = 0 と +49 | `circ(e, d) <= 2.0` (各組) |
| `t1_no_voiced_frames_give_zero` | 空の列と、すべて `None` の 100 フレーム | `== 0.0` |
| `t1_an_undefined_direction_gives_zero` | 安定した 4 音 6900、6925、6950、6975 (各 0.8 s、間は無声 40 ms。 安定したフレームは下限を超え、合成ベクトルが短い) | `stable_fraction_sums` の count が 20 以上で、推定は `== 0.0` |
| `stable_frames_need_a_window_inside_the_run` | 6920 一定の有声の区間 1 つ、長さ 119 と 120 フレーム | 119 は `== 0.0` (安定したフレーム 19)。 120 は `(e − 20.0).abs() <= 1e-9` (20) |
| `stability_threshold_is_20_cents_over_the_window` | `6900 + s·k` の有声の区間 1 つ (k はフレーム番号、200 フレーム)。 s = 0.192 と 0.208 (境界は 20 セント / 100 フレーム = 0.2) | `stable_fraction_sums` の count が s = 0.192 で 100、s = 0.208 で 66 (区間の端では平滑の窓が切り詰められて傾きが小さく見えるので、0.208 でも端の近くは安定のまま。 試作で測った値) |
| `resultant_threshold_is_0_3` | `offset_from_sums` に直接、count = 100 と、cos = r·100·cos(0.4π)、sin = r·100·sin(0.4π) (向き 20 セント)。 r = 0.31 と 0.29 | 0.31 は `(e − 20.0).abs() <= 1e-9`。 0.29 は `== 0.0` |

`vocal.rs` の単体テスト (T2): 内部の関数 `analyze_with_tuning(pcm, sample_rate, estimator, progress, tuning: Tuning) -> Option<VocalAnalysisOutput>` (`enum Tuning { Estimate, Fixed(f64) }`、非公開) を置き、`analyze_vocal` は `Tuning::Estimate` で呼ぶ。 入力は、決まった F0 を返す推定器 (テストのモジュールに置く) と、同じ F0 の曲線から `vox_testkit::voice` で作った PCM (48000 Hz、1.4 s、音は 0.1〜1.3 s、`gate` と同じ 5 ms の上げ下げ) とする。 F0 の曲線は `6900 + d + A·sin(2π·5.5·(t − 0.1))`。

| テスト | (d, A) | assert |
| --- | --- | --- |
| `t2_an_offset_vibrato_is_one_note_with_the_estimate` | (+50, 40)、(+49, 40)、(+50, 45)、(+50, 49) | `Tuning::Fixed(0.0)` で音符が 2 つ以上 (試作は 13)。 `Tuning::Estimate` で 1 つ |
| `t2_a_wide_vibrato_without_offset_stays_one_note` | (0, 40)、(0, 45)、(0, 49) | `Tuning::Estimate` で 1 つ |
| `t2_a_narrow_vibrato_does_not_reproduce_the_split` | (+50, 30) (振れ幅 60。 80 未満の側) | `Tuning::Fixed(0.0)` でも 1 つ (分割を再現する振れ幅の下限 80 の外側) |

(+50, 49) と (0, 49) は振れ幅 98 (100 未満の側)。 試作 (同じ入力・同じ分割の写し) の結果は、`Tuning::Fixed(0.0)` で (+50, 40/45/49)・(+49, 40) が 13 音、(+50, 30)・(0, *) が 1 音、`Tuning::Estimate` ですべて 1 音だった。 テストは「2 つ以上」「1 つ」で確かめる。

`tests/vocal_segmentation.rs` (T3・T4):

| テスト | 入力 | assert |
| --- | --- | --- |
| `t3_an_offset_legato_sequence_meets_the_targets` | 決まった F0 の推定器と `voice` の PCM。 0.1〜0.9 s: 6950 + 40·sin(2π·5.5·(t − 0.1))、0.9〜1.3 s: 7150、1.3〜1.9 s: 6650 + 40·sin(2π·5.5·(t − 1.3))、1.9〜2.4 s: 6850、全体 2.6 s。 音高は境界の時刻で段差で切り替え、振幅は 0.1〜2.4 s で一定 (両端だけ 5 ms の上げ下げ) | `matches_truth(output, [(0.1, 0.9, 6950), (0.9, 1.3, 7150), (1.3, 1.9, 6650), (1.9, 2.4, 6850)], 48000)` が `Ok` |
| `t4_the_offset_is_not_applied_to_centers_or_frames` | 同じ入力 | 各音符の中心音高が上の正解の音高に 10.0 セント以内 (`matches_truth` に含まれるが、別に assert で示す)。 `output.frames` の F0 が、推定器の返した F0 とすべてのフレームで等しい (`Option<Cents>` の比較で一致) |

ずれ 0 の列 (a)〜(e) と N1〜N15 は、既存のテストがそのまま確かめる (T7)。

- [ ] **Step 2: 実行して失敗を確かめる**

Run: `cargo test -p vox-analysis`
Expected: 新しい関数が未定義でコンパイルできない。 スタブ (推定が常に 0.0、`Tuning` を無視) を置くと、T1 (d ≠ 0)・T2 (Estimate で 1 つにならない)・T3 と、推定の境界のテストが assert で失敗する。 `t1_no_voiced_frames_give_zero`・`t1_an_undefined_direction_gives_zero`・`t2_a_wide_vibrato_without_offset_stays_one_note`・T4 はスタブでも通る (報告に書く)。

- [ ] **Step 3: 実装する**

`### 実装計画で決めること への答え` の表のとおりに実装する。 推定の手順は次のとおり。
1. 連続した `Some` の区間 (長さ n) ごとに、平滑値 `y[i]` を `v[max(0, i − h)..=min(n − 1, i + h)]` の平均とする (h = `frames_within(SMOOTH_HALF_MS)`)。
2. `w = frames_within(STABLE_HALF_MS)` として、`w <= i <= n − 1 − w` で、`y[i − w..=i + w]` の最大 − 最小が `STABLE_RANGE_CENTS` 以下のフレームを安定したフレームとする。 その `θ = 2π·y[i].rem_euclid(100) / 100` の cos と sin を足し、数を数える。
3. 数が `frames_within(MIN_STABLE_MS)` 未満なら 0.0。 `hypot(cos, sin) / count < MIN_RESULTANT` なら 0.0。 それ以外は `atan2(sin, cos)·100 / 2π` とし、−50 以下なら 100 を足す。

`analyze_vocal` は、F0 の列を作った後、`segment_notes` の前でずれを推定して渡す。 `vocal.rs`・`segment.rs` の doc comment を改める。

- [ ] **Step 4: 実行して成功を確かめる**

Run: `cargo test -p vox-analysis`、続けて `cargo test --workspace`
Expected: 全件 PASS。 `segment.rs` の既存の単体テストと vox-analysis 以外のクレートのテストは、期待値を変えずに通る。 失敗したテストがあれば、期待値を変えずに BLOCKED として報告する。

- [ ] **Step 5: 文書を改める (T5)**

`docs/tech-spec.md` の `## 解析アルゴリズム` の HMM の説明 (「音高（100 セントおき 61 通り）」の箇所) に、次の 2 点を書き足す。
- トラックごとに推定した音程のずれだけ、音高の状態をずらすこと。 推定は、安定したフレームの平滑値の円周平均とする。
- ずれは分割の内部だけで使い、返さないこと。

`docs/glossary.md` に `estimate_tuning_offset` の行を足す。 `METHOD_VERSION` が 1 のままであることは、既存の `method_version_is_1` で確かめる。

- [ ] **Step 6: コミット**

`git commit -m "fix: 音程のずれに合わせて HMM の音高の状態をずらし、ビブラートで音符が分かれないようにする"` (文書は同じコミットか、続く `docs:` のコミットにする)

---

### Task 2: 手元の歌声 3 本の測り直し (T6 の数値)

**Files:** リポジトリのファイルは変えない。 測るコードはスクラッチのフォルダ (`D:/Users/syn/AppData/Local/Temp/claude/s/325950255678/scratchpad/tuning-measure/`) に置く。

- [ ] **Step 1: 測る**

本 Task は、Task 1 のレビューと修正の後に実行する。 その後でコードが変わったら測り直す。
- 音源: main のチェックアウトの `test-audio/local/` (コミットしない)。 3 本と記録の番号の対応は dispatch で渡す。 ファイル名は記録にも報告にも書かない。
- 比べる 2 つの vox-analysis にパスで依存する。 新しい版は本 worktree の `crates/vox-analysis`、基準は main のチェックアウトの `crates/vox-analysis` (f041 はマージ済み、f042 は含まない)。
- 次を測る。
  - 推定したずれ (内部の関数なので、測るコードに同じ手順を写して求める。 本番と同じ値になることを、合成の列で確かめる)
  - [#83 の調査の記録](../../thoughts/2026-12-12-issue83-real-vocal-split.md) の「別の問題 1」の 3 つの数: 発音位置の候補も音量の谷もない境界の数、そのうちビブラートの中にある境界の数、そのうち中心音高の差が 50 セント未満の数
  - 音符の数と、`Vibrato` のタグの数
- 基準で測った値が #83 の記録の値を再現するか確かめる。 f041 の分だけ値が違う可能性があるので、違う場合は差を書く。

- [ ] **Step 2: 数値を報告する**

結果は報告のファイルに表で書く。 `docs/thoughts/` の記録はオーケストレーターが書く。 記録には、測った時点で f041 (#87) がマージ済みであることを書く。
