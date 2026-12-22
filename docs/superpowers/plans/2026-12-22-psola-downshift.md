# 音高を下げるときの割り方と音量の補正 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**改訂:** 2026-12-23 に、f159 の再設計 (main d1ad86d。 声の区間の終わりの信号の渡し方、P9 (c)、P16、P17) に合わせて、Task 3 を足し、表と Task 2・Task 5 を改めた。

**Goal:** `psola_shift_with_span` と `psola_stretch` の割り方と、下げるときの倍率をそろえる (Issue #289、f159)。 次の 2 つを直す。

- 1 オクターブ下げても音高が下がらない
- 下げたときに音量が下がる

**Architecture:**
- **倍率の部品:** 倍率は `psola.rs` の 1 つの関数 `downshift_gain(ratio)` で求め、`overlap_add` に倍率の引数を足す。 倍率は切り出しの値 (`accumulated`) にだけ掛け、窓の和には入れない。
- **割る数:** `psola_shift_with_span` は、最初の合成のマーク以降を `max(窓の和, 1)` で割る。 最初のマークより前は、今と同じく窓の和で割る。 和が 1e-6 以下の所だけ元のサンプルを使う。
- **倍率に使う比:** `psola_stretch` は今も `max(窓の和, 1)` で割っている。 ここに倍率を足す。 倍率の比は、その切り出しから次までの移調の比で、位置合わせの補正は含めない。
- **変更前との比べ方:** 変更の前の計算の結果は、Task 1 の前に main で測り、テストに literal で埋める。 旧実装をコードに残すことはしない。

**Tech Stack:** Rust、vox-dsp、vox-render、vox-core の品質テスト

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-22-f159-psola-downshift.md`
- design doc: `docs/superpowers/specs/2026-12-22-phase3-followups-design.md`
- 測定の記録: `docs/thoughts/2026-12-22-psola-downshift-normalization.md`

## Global Constraints

- **倍率:**
  - 式は `gain(ratio) = 1 / √ratio × 10^(x / 20)`、`x = 1.0 dB × min(down_cents / 300, 1)`、`down_cents = −1200 × log2(ratio)` とする
  - `ratio ≥ 1` なら 1 とする
  - `ratio` は [0.5, 2.0] に収めた後の値を使う。 無効な比と足りない比は 1 とみなす
- **割る数:** `max(窓の和, 1)` とする。 窓の和に倍率を入れない
  - 例外は `psola_shift_with_span` の最初の合成のマークより前で、今と同じく窓の和で割る (和が 1e-6 以下なら元のサンプル)
  - 最初のマークより前でも倍率は掛ける
  - マークが使えないときは、今と同じく元のサンプルを写す
- **倍率に使う比:** その切り出しから次の切り出しまでの間隔を決める移調の比とする。 次の補正は含めない。 このため、時間だけを変えた音符には倍率が掛からない
  - `psola_shift_with_span` の位相の合わせ直し
  - `psola_stretch` の端数の吸収 (`1 + correction`)
- **ステレオ:** 左右のチャンネルに、同じ割る数と同じ倍率を使う
- **変えないもの:**
  - 関数の名前と引数
  - 保存形式
  - 比の制限 [0.5, 2.0]
  - 手法の名前と版 (`psola-1`・`psola-time-1`・`gap-1`)
- **既存のテストの期待値と許容差を変えない。** 例外は `stretch.rs` の `ratio_one_half_has_no_spike_at_the_seams` だけで、倍率を織り込んだ比べ方に直す。 上限 1.1 倍は緩めない
  - ほかに落ちるテストがあれば、期待値を変えずに止まる (BLOCKED。 実装ステージのエスカレーション)
- **検証項目の基準を満たせないときは、基準を緩めずに止まる** (設計ステージに戻す)
- 音声ファイルをリポジトリに足さない (`docs/test-audio.md`)。 手元の歌声の曲名・ファイル名・パスを書かない
- コミットメッセージは `<種別>: <要約>` (日本語)。 末尾に空行と `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` を付ける

## 実装計画で決めること への回答

| 項目 | 決めたこと |
| --- | --- |
| 倍率の場所 | `psola.rs` に `pub(crate) fn downshift_gain(ratio: f64) -> f64` を置く。 `overlap_add` に `gain: f64` の引数を足し、`accumulated` にだけ掛ける。 2 つの関数は、切り出しごとに比を求めて渡す |
| 具体値 | 次のとおり。 テストの時間は、既存の品質テストの間引き方 (`#[ignore]` の有無、条件の数) に合わせる |
| | ・元の音高: 80・100・150・200・220・230・300・400・720 Hz (P3 の境 220 Hz の前後を含む) |
| | ・移調量: −100・−299・−300・−301・−600・−700・−1100・−1150・−1199・−1200 セント |
| | ・ビブラート: ±50 セント、5.5 Hz |
| | ・マークの揺れ: 周期の ±2% |
| P2 の「明らかに高い」 | 目標の周期の自己相関 − もとの周期の自己相関 ≥ 0.2 |
| P5 (c) の「悪くならない」 | 次の 2 つで確かめる |
| | ・**周期ごとの比 (2026-12-22 に改めた):** 継ぎ目を含む 1〜2 周期の 2 階差の最大を、同じ出力の定常部 (継ぎ目から十分離れた所) の周期ごとの 2 階差の最大の中央値で割る。 この比を、変更の前の値 × 1.05 以下とする。 分子と分母に同じ倍率が掛かるので、倍率で割らない |
| | 　変更の前の値は、299c76d (main e48035f と同じ計算) で同じ条件を測り、literal で埋める |
| | 　理由は、`seam_ratio` (前後 480 サンプルの最大を元の信号と比べる) が、下げる移調では母音の通常の山で決まり、継ぎ目の小さな跳びを検出できないためである (Task 1 のレビュー) |
| | ・**今までの基準:** `seam_ratio` の基準 (SEAM_LIMIT 1.1) は、倍率で割った後でもそのまま当てる |
| P7・P9 (a) の段差 | 段差の前後 20 ms の RMS の差 ≤ 0.5 dB。 かつ、2 階差の最大 ≤ 1.1 × 前後の通常部の 2 階差の最大 (DSP 単体の、前後とも倍率を掛けた声で測る)。 DSP 単体の P9 (a) は、倍率が掛かる範囲が 1 周期しかないので、窓を前後 30 サンプルにする (2026-12-23 に改めた。 docs/thoughts/2026-12-23-f159-dsp-step-measures.md) |
| P9 (c)・P17 の 2 階差の比 (2026-12-23、f159 の再設計 d1ad86d に合わせて改めた) | f159 の `## 検証項目` の定義をそのまま使う。 端の前後 20 ms の出力の 2 階差の最大を、次の 2 つの大きいほうで割る |
| | ・作り直した声の 2 階差の最大。 範囲は端から 100〜200 ms 離れた所で、P17 (b) の短い音符では 20〜60 ms |
| | ・端の前後の元の声の 2 階差の最大。 始まり (P9) では倍率を掛け、終わり (P17) では掛けない |
| | 上限は P9 (c) 1.2、P17 (a) 1.1、P17 (b) 1.5 |
| | 20 ms の窓の RMS の比較は使わない。 前の計画で決めた P9 のレンダラーの RMS の判定と、「届き始める位置」の判定は、この行で置き換える (記録: docs/thoughts/2026-12-22-f159-edge-step-measure.md と f159-run-edges.md) |
| P9 (c) の条件 | 最初のマークは、区間の始まりから 1 周期以内の山に置く。 次のマークとの間隔は、周期の 0.75・0.875・1 倍とする |
| | 元の音高は 220・100・55 Hz、移調量は下げる 5 通りとする。 最初のマークまでの距離が、最初の間隔より短い場合と長い場合を含める |
| P16 (a) の「端のない声」 | 次の 2 つを比べる |
| | ・同じ入力の、区間を後ろへ延ばした (後ろも有声と判定させた) レンダラーの出力に、終わりと同じ 5 ms のつなぎを掛けた音 |
| | ・区間の後ろが声でない入力の出力 |
| | 周期は、サンプル数で割り切れる音高 (例: 48000 Hz で 200 Hz と 100 Hz) を使い、移調量は −1200・−700・+700 セントとする。 差の上限は、元の声の山の 0.001 倍 |
| P17 の条件 | 元の長さは 0.5 秒と 0.15 秒、伸縮比は 0.8・1.2、元の音高は 80・220 Hz、移調量は −100・−700・−1200 セントとする。 端数が残る長さと残らない長さを含める |
| | 仕様が求める「延ばす前に上限を超え、延ばした後に収まる」条件は、延ばす前の値をテストに literal で残して示す。 例は 80 Hz・0.5 秒・1.2 倍・−100 セントで、声の終わりの位置を 8 通りに変えたうちの 1 つ |
| P5 (c)・P6・P10 の変更前との比べ方 | Task 1 の Step 1 で、変更の前の main の出力を測り、テストに literal で埋める。 対象は次の 3 つ。 計算の決定性に頼る |
| | ・P6 と P10 の一定のマーク: 出力の FNV-1a のチェックサム、または RMS |
| | ・P5 (c): 継ぎ目の比 |
| | ・P10 の揺れのあるマーク: 差の dB を求めるため、変更前の出力の RMS と、出力そのもののチェックサムを残す。 差の信号は、変更前の出力をテストの中で再現できないので、次の 2 つのどちらかで求める |
| | 　1) テストの中で、倍率 1・割る数を窓の和にした「変更前の式」の補助を `#[cfg(test)]` に置き、それと比べる (変更前の式は今の式と同じなので、変更前の出力をビット単位で再現できることを main のチェックサムで確かめてから使う) |
| | 　2) 比べない |
| | 1) を採る |
| P15 の作り方 | `vox-core` の試聴のコマンド (`examples/shift_vocal.rs` と同じ形) に `measure_downshift` を足す。 引数は次の 2 つ。 曲全体の RMS の差 (dB) を移調量ごとに表で出す |
| | ・ボーカルのファイル (複数可) |
| | ・移調量の一覧 |
| | 音源がなくても CI と通常のテストが通る形にする (処理の本体は合成音でテストする)。 対象の音符の長さの下限は 100 ms |
| ファイル名 | ADR は `docs/adr/0054-psola-downshift-normalization.md` (0054 が使われていれば次の空き)。 P15 の記録は `docs/thoughts/2026-12-22-f159-downshift-volume-songs.md` |

## Review Focus

1. **P5 (c) の前提が変わった:** f159 の本文は「5 ms のつなぎは、端数が残らず、声が途切れる終わりにだけ入る」としている。 しかし #239 (PR #294) で、作り直した部分の両端につなぎを入れる規則に変わった。 継ぎ目の比べ方は「変更の前より悪くならない」なので、比べる対象は今の main (つなぎあり) の出力とする。 この食い違いは PR に書く
2. **倍率の比を取り違える:** 端数の吸収の補正 (`cycle_ratios` の `1 + correction`) を比に含めると、時間だけを変えた音符に倍率が掛かり、P6 が壊れる。 P6 は、伸縮比 0.5・1・2 と、端数が残る長さで確かめる
3. **隙間の扱いを変える範囲:** 「最初のマーク以降は元のサンプルに切り替えない」で、最後のマークより後ろの、窓の和が 0 の所も重ね合わせた値 (0 に近い) になる。 レンダラーは有声の区間の端でつなぐので、`PsolaRenderer` を通した出力で、有声の区間の終わりに段差がないことを確かめる (P9 に含める)
4. **ステレオの左右の比:** 左右で大きさの違う入力で、左右の比が倍率の前後で保たれること (P9)
5. **既存のテストの期待値:** `psola_quality.rs`・`time_stretch_quality.rs`・`time_rendering_quality.rs`・`psola_renderer.rs` の期待値と許容差を変えずに通ること (P13)。 落ちたら直さずに止まる

---

### Task 1: 倍率の部品と、変更前の値の記録

**Files:**
- Modify: `crates/vox-dsp/src/psola.rs` (`downshift_gain`、`overlap_add` の `gain` の引数。 2 つの呼び出し元は、この Task では `gain = 1.0` を渡し、出力を変えない)、`crates/vox-dsp/src/stretch.rs` (呼び出しの引数だけ)
- Test: `crates/vox-dsp/src/psola.rs` の tests

- [ ] **Step 1: 変更前の値を記録する**
  - 今の main の計算で、後の Task が比べる値を測る。 対象は次の 3 つ
    - P6 の時間だけを変えた音符
    - P10 の上げた声
    - P5 (c) の継ぎ目の比
  - 測った値と測った条件を `.superpowers/sdd/2026-12-22-psola-downshift/baseline.md` に書く (コミットしない作業メモ)
  - 後の Task は、ここから literal を写す
- [ ] **Step 2: 失敗するテストを書く**
  - `downshift_gain_is_one_at_and_above_ratio_one`: 比 1・1.0001・2 で 1.0
  - `downshift_gain_matches_the_formula`: 比 0.5 で `√2 × 10^(1/20)` (≈ 1.5867)。 −300 セントで `2^(300/2400) × 10^(1/20)`、−150 セントで `2^(150/2400) × 10^(0.5/20)`。 期待値は式から literal で書く
  - `downshift_gain_is_continuous_around_one`: 比 1 − 1e-9 で 1 との差 < 1e-6
  - `invalid_ratios_get_no_gain`: NaN・0・負・無限大 → 1.0
- [ ] **Step 3: RED → 実装 → GREEN**
- [ ] **Step 4: 既存のテストが変わらないことを確かめる**: `cargo test --workspace` (倍率は 1.0 なので変わらない)
- [ ] **Step 5: コミット**: `refactor: vox-dsp に下げるときの倍率の部品を作る`

### Task 2: `psola_shift_with_span` の割り方と倍率

**Files:**
- Modify: `crates/vox-dsp/src/psola.rs` (割る数、隙間の扱い、倍率、doc コメント)
- Test: `crates/vox-dsp/src/psola.rs` の tests、`crates/vox-core/tests/psola_quality.rs`

- [ ] **Step 1: 失敗するテストを書く**
  - 単体のテスト (psola.rs)
    - P8: `ratio_one_half_lowers_the_pitch_with_even_marks`
      - 周期 240 の合成音、マークは一定の間隔、比 0.5
      - 確かめること
        - 出力が入力と違う
        - 目標の周期 480 の自己相関 − もとの周期 240 の自己相関 ≥ 0.2
    - P8: `a_ramp_from_minus_1100_to_minus_1200_never_returns_to_the_original_pitch_or_jumps`
    - P8: `ratios_below_one_half_match_one_half`
    - P9: `the_voice_before_the_first_mark_keeps_its_head_and_has_no_step`
    - P9: `stereo_channels_keep_their_ratio`
      - `psola_shift` は 1 チャンネルを受ける。 左右に同じマークと比で呼んだとき、出力の比が入力の比と 1e-6 以内で同じ
    - P12: 比がちょうど 1 の部分は、既存のテストのまま 1e-6 以内で元と一致する
  - 品質テスト (psola_quality.rs。 既存の合成の母音と物差しを使う)
    - P1: `downshift_f0_error_median_is_within_5_cents` (一定の音高とビブラート)
    - P2: `very_low_targets_correlate_with_the_target_period`
    - P3: `downshift_envelope_difference_is_within_limits` (220 Hz 以下とビブラートで 1.5 dB、それより上で 5.5 dB)
    - P4: `downshift_volume_difference_is_within_1_5_db` (80〜720 Hz)
    - P10: `upshift_differs_from_before_by_at_most_minus_50_db` (一定と ±2% の揺れ、比 1 のすぐ上と比 2)
    - P9 (c): `a_lowered_run_has_no_step_at_its_start` (`PsolaRenderer` を通す。 2 階差の比 ≤ 1.2。 条件は計画の表の「P9 (c) の条件」)
      - 作業途中のコミット (e49a7ec / rebase 後 f8c4958) の `a_lowered_run_has_no_step_at_its_edges` を、始まりだけを P9 (c) の定義で確かめる形に直す。 RMS の判定と終わりの判定は消す (終わりは Task 3 の P16・P17)
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する**
  - 切り出しごとに、その切り出しから次の切り出しまでの間隔を決める比 (`clean_ratios` の値) で `downshift_gain` を求め、`overlap_add` に渡す
  - 割り方は Global Constraints のとおりにする
  - doc コメントの、比 0.5 付近の隙間と、補わない音量の低下の記述を、新しい計算に合わせる
- [ ] **Step 4: GREEN を確かめる**
  - `cargo test --workspace` (既存のテストの期待値と許容差は変えない。 落ちたら止まる)
- [ ] **Step 5: コミット**: `fix: 1 オクターブ下げても音高が下がらない psola_shift の割り方を直し、下げた音量を補う`

### Task 3: レンダラーが渡す信号を、声の区間の終わりの外まで延ばす

**Files:**
- Modify:
  - `crates/vox-render/src/renderer.rs` (`PsolaRenderer` の、PSOLA に渡す信号の範囲)
  - `crates/vox-render/src/time_render.rs` (時間を変えるレンダラーの、同じ部分)
  - `crates/vox-render/tests/psola_renderer.rs` (`the_run_edge_ramp_follows_the_sample_rate` の基準を作る信号の長さ)
- Test: `crates/vox-render/tests/psola_renderer.rs`、`crates/vox-core/tests/psola_quality.rs`、`crates/vox-core/tests/time_rendering_quality.rs`

**Interfaces:**
- 2 つのレンダラーで、信号を延ばす長さを求める同じ部品を使う (例: `fn run_tail_extension(marks_in_run: &[usize]) -> usize`。 最後の 2 つのマークの差。 マークが 2 つ未満なら 0)
- vox-dsp の関数の名前と引数は変えない。 マークは足さない
- 出力に書く範囲、区間の端の 5 ms のつなぎの位置と長さは変えない

- [ ] **Step 1: 延ばす前の値を記録する**
  - 今のレンダラーで、P17 の条件の終わりの 2 階差の比を測り、`.superpowers/sdd/2026-12-22-psola-downshift/baseline-run-edges.md` に書く
  - 仕様が求める「延ばす前に上限を超える条件」は、ここから選ぶ
- [ ] **Step 2: 失敗するテストを書く**
  - P16 (a): `the_run_end_matches_the_endless_voice` (`PsolaRenderer`。 計画の表の「P16 (a) の「端のない声」」)
  - P16 (b): `a_source_that_ends_at_the_run_end_renders_finite_values` (`PsolaRenderer`)
  - P17 (a): `stretched_run_end_second_difference_is_within_1_1` (元の長さ 0.5 秒)
  - P17 (b): `short_stretched_run_end_second_difference_is_within_1_5` (元の長さ 0.15 秒)
  - P17 (a)・(b) には、延ばす前の値 (Step 1 の literal) が上限を超えていた条件を、少なくとも 1 つずつ含める
  - P17 (c): `a_source_that_ends_at_the_run_end_renders_finite_values_when_stretched`
  - P13: `the_run_edge_ramp_follows_the_sample_rate` の、基準を作る信号を、レンダラーが渡すものと同じ長さにそろえる。 許容差 1e-6 は変えない
- [ ] **Step 3: RED → 実装 → GREEN**
  - 延ばす分は、音源の終わりより先を 0 とする
  - 左右のチャンネルで同じ長さにする
  - `cargo test --workspace` を通す。 `the_run_edge_ramp_follows_the_sample_rate` のほかに落ちる既存のテストがあれば、期待値を変えずに止まる
- [ ] **Step 4: コミット**: `fix: 声の区間の終わりで PSOLA の切り出しが切れないよう、渡す信号を延ばす`

### Task 4: `psola_stretch` の倍率

**Files:**
- Modify: `crates/vox-dsp/src/stretch.rs` (倍率、doc コメント、`ratio_one_half_has_no_spike_at_the_seams` の比べ方)
- Test: `crates/vox-dsp/src/stretch.rs` の tests、`crates/vox-core/tests/time_stretch_quality.rs`

- [ ] **Step 1: 失敗するテストを書く**
  - P6: `time_only_stretch_is_unchanged`
    - 伸縮比 0.5・1・2 と、端数が残る長さで確かめる
    - 出力のチェックサムが Task 1 の記録と同じであること
  - P5 (a)・(b) (time_stretch_quality.rs): 時間と音高を両方変えた音符で確かめる
    - 縮める・同じ長さ・伸ばすの 3 つ
    - 周期が合う条件: P1・P3・P4 の基準
    - 端数が残る条件
      - P3・P4 の基準
      - どの周期も、端数の吸収によるずれが 10 セント未満であること
    - 包絡の基準の段は、元の音高で決める
  - P13: `ratio_one_half_has_no_spike_at_the_seams`
    - 継ぎ目の両側を、倍率 `downshift_gain(0.5)` で割ってから比べる
    - 上限 1.1 倍のまま
  - P13 (f159 の差し戻しで加えた。 main f30c1fe): `time_rendering_quality.rs` の `the_edges_of_a_stretch_have_no_seam` と `a_stretch_continues_into_the_attached_note_without_a_seam`
    - 下げる移調の条件では、基準 (`seam_reference`) に、その移調量の倍率を掛けて比べる。 倍率はテストの側で式から求める (`psola_quality.rs` の `lowering_gain` と同じ)
    - 上限 1.1 倍、継ぎ目の前後 480 サンプル、条件は変えない
- [ ] **Step 2: RED → 実装 → GREEN**
  - `Route` の周期ごとに、移調の比 (`input.ratios` の値。 `1 + correction` は含めない) から倍率を求め、`overlap_add` に渡す
  - `cycle_ratios` の意味は変えない
- [ ] **Step 3: コミット**: `fix: psola_stretch でも下げた声の音量を補う`

### Task 5: レンダラーを通した確かめと文書

**Files:**
- Test:
  - `crates/vox-core/tests/time_rendering_quality.rs` (P5 (c)・P5 の f113 のレンダラーを通した条件)
  - `crates/vox-render/tests/psola_renderer.rs` か `crates/vox-core/tests/psola_quality.rs` (P7・P9 の `PsolaRenderer`・P11)
- Create: `docs/adr/0054-psola-downshift-normalization.md`
- Modify:
  - `docs/tech-spec.md`: 見出しで探す (「時間伸縮と周期の端数」の「窓の和の正規化」、「既知の問題（下へ移調した部分の音量）」、「音質の回帰テスト」)
  - `docs/tech-spec.md` の `## レンダリングとキャッシュ`: 「時間を変える入口」の「既知の制限」にある、下へ移調した部分の音量の低下を補わないという文を直す。 「フレーズのレンダリング」に、声の区間の終わりの信号の渡し方を加える
  - `crates/vox-render/src/time_render.rs`・`renderer.rs` の doc コメント (声の区間の終わりの信号の渡し方を書く。 `RunContext.signals` が延ばした分を含むことも書く。 音量の低下を補わないとする記述があれば直す)

- [ ] **Step 1: 失敗するテストを書く**
  - P9 (a) (Task 2 のレビューの Minor): `the_voice_before_the_first_mark_keeps_its_head_and_has_no_step` に、2 階差の最大 ≤ 1.1 × 倍率を掛けた元の声の 2 階差の最大、の判定を足す
  - Task 3 のレビューの Minor
    - `time_rendering_quality.rs` の `run_end_ratio`: 有声の区間の終わりと音符の終わりが、比べる窓 (前後 20 ms) の中で一致することを assert する
    - `run_end_cases`: 端数が残らない長さを、少なくとも 1 つ明示して足す
    - `psola_quality.rs` の P16 (a) のループ: メッセージの位相の数 (`/8`) を、実際の位相の数に合わせる
  - Task 4 のレビューの Minor
    - `time_stretch_quality.rs` の 873 行付近の doc コメント: 吸収しきれない条件を、0.5 倍は 200 Hz の −700・−1200 と 240 Hz の −1200、0.75 倍は 200 Hz の −1200 と正す
    - ビブラートの P5 (b) (`a_vibrato_downshift_with_stretch_meets_the_limits`) と吸収なしの確かめ (`a_vibrato_downshift_without_absorption_meets_the_f0_limit`) に −100 セントを足す (f159 の「0 セントより下から全体に配る」)
  - P5 (c): `downshift_seams_through_the_time_renderer_are_no_worse_than_before`
    - 端数が残り、声が次の音符へ続くものを含める
    - 倍率で割った継ぎ目の比が、Task 1 の記録 × 1.05 以下であること
  - P7: `no_step_where_the_shift_crosses_zero`
    - 揺れの倍率、描いたカーブ、音符の境目のつなぎの 3 つで確かめる
  - P11: `unedited_phrases_and_copied_parts_are_bitwise_identical`
    - 既存のテストで足りるなら、それを指して足さない
- [ ] **Step 2: RED → (直すものがあれば直す) → GREEN**
- [ ] **Step 3: 文書を書く**
  - ADR 0054 の内容は f159 の `### 文書` のとおり。 声の区間の終わりの信号の渡し方と、マークを足す案などを採らなかった理由も書く。 対象クレートは「なし」
  - tech-spec と doc コメントから、古い割り方と、補わない音量の低下を今の動作とする記述を消す。 ADR、tech-spec、レンダラー 2 つの doc コメントに、声の区間の終わりの信号の渡し方を書く (P14)
  - 既知の性質 (始まりの「倍率 × 元の声」、最大約 4 dB) を tech-spec に書く
- [ ] **Step 4: 検査する**: `pwsh scripts/check-adr.ps1`、4 検査
- [ ] **Step 5: コミット**: `test: 下げた声をレンダラーを通して確かめ、ADR と tech-spec を書く`

### Task 6: 手元の歌声の測定のコマンド (P15)

**Files:**
- Create:
  - `crates/vox-core/src/dev/measure_downshift.rs` (`pub mod` を `dev/mod.rs` に)
  - `crates/vox-core/examples/measure_downshift.rs`
- Test: 同じファイルの tests (合成音で確かめる)

- [ ] **Step 1: 失敗するテストを書く**
  - 合成音のボーカルで、`measure` が移調量ごとの曲全体の RMS の差 (dB) を返すこと
    - 移調した音符の範囲をすべてまとめて 1 つの RMS にする
    - 元の声の同じ範囲と比べる
    - 100 ms 未満の音符は除く
    - 元の音へつなぐ端の部分は除く
  - 出力の表の書式を確かめる
- [ ] **Step 2: RED → 実装 → GREEN**
  - 解析と計画は `shift_vocal::prepare` と同じ経路を使う
  - 結果をファイルに書かない (標準出力だけ)
- [ ] **Step 3: コミット**: `feat: 手元の歌声で下げた声の音量の差を測るコマンドを作る`

## 手元の歌声で確かめること (PR の前にユーザーに依頼する)

- P15: 手元の歌声 3 本で `cargo run --release -p vox-core --example measure_downshift -- <ファイル> -100 -300 -600 -1200` を動かす。 すべての移調量で 1.5 dB 以内であることを確かめる
- 数値だけを `docs/thoughts/2026-12-22-f159-downshift-volume-songs.md` に書き、PR に含める
