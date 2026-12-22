# 音高を下げるときの割り方と音量の補正 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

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
| P7・P9 の段差 | 段差の前後 20 ms の RMS の差 ≤ 0.5 dB。 かつ、2 階差の最大 ≤ 1.1 × 前後の通常部の 2 階差の最大 |
| P9 (`PsolaRenderer` を通した有声の区間の端) と、P7 の片側を大きく移調する境目 (2026-12-22 に改めた) | 2 階差の最大 ≤ 1.1 × 通常部は、そのまま使う。 RMS の判定は、前後の窓どうしではなく、同じ位置の元の声との比で次のように判定する |
| | ・`d(W) = 20·log10(RMS(出力[W]) / RMS(元の声[W]))`。 窓 W は 960 サンプル |
| | ・端の窓は、有声の側で端に接する 20 ms |
| | ・通常部の窓は、2 階差の通常部と同じ範囲で、20 ms の窓を 48 サンプルずつずらした全部 |
| | ・判定は `min(0, 通常部の最小) − 0.1 ≤ d(端) ≤ max(0, 通常部の最大) + 0.1` (dB) |
| | ・段差を検出できることを、変異 (端の 20 ms に +2 dB を掛ける、など) で確かめる |
| | ・理由: 前後 20 ms の RMS の差は、下げた声の局所の音量の揺れ (端のない内側でも −0.48〜+1.67 dB) を測ってしまい、段差を測れない (Task 2 の相談) |
| P9 の届き始める位置 | 製品のマークの置き方で試す。 最初のマーク m0 は区間の始まりから 1 周期の正の山、次のマーク m1 は `m1 − m0` が 0.75T〜T とする。 このとき、最初のマークの切り出しが届き始める位置 `r = 2·m0 − m1` が、区間の中 (つなぎの中と外) に来る条件を含める。 低い音高 (100 Hz) も含める |
| | ・2 階差が 1.1 倍を超えたら、基準を緩めずに止めて、設計ステージに戻す。 f159 の「最初のマークより前は倍率を掛けたまま」を変えることになるためである |
| P8 の跳び | 隙間の前後 1 サンプルの差の最大 ≤ 1.1 × 通常部の 1 サンプルの差の最大 |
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
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装する**
  - 切り出しごとに、その切り出しから次の切り出しまでの間隔を決める比 (`clean_ratios` の値) で `downshift_gain` を求め、`overlap_add` に渡す
  - 割り方は Global Constraints のとおりにする
  - doc コメントの、比 0.5 付近の隙間と、補わない音量の低下の記述を、新しい計算に合わせる
- [ ] **Step 4: GREEN を確かめる**
  - `cargo test --workspace` (既存のテストの期待値と許容差は変えない。 落ちたら止まる)
- [ ] **Step 5: コミット**: `fix: 1 オクターブ下げても音高が下がらない psola_shift の割り方を直し、下げた音量を補う`

### Task 3: `psola_stretch` の倍率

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
- [ ] **Step 2: RED → 実装 → GREEN**
  - `Route` の周期ごとに、移調の比 (`input.ratios` の値。 `1 + correction` は含めない) から倍率を求め、`overlap_add` に渡す
  - `cycle_ratios` の意味は変えない
- [ ] **Step 3: コミット**: `fix: psola_stretch でも下げた声の音量を補う`

### Task 4: レンダラーを通した確かめと文書

**Files:**
- Test:
  - `crates/vox-core/tests/time_rendering_quality.rs` (P5 (c)・P5 の f113 のレンダラーを通した条件)
  - `crates/vox-render/tests/psola_renderer.rs` か `crates/vox-core/tests/psola_quality.rs` (P7・P9 の `PsolaRenderer`・P11)
- Create: `docs/adr/0054-psola-downshift-normalization.md`
- Modify:
  - `docs/tech-spec.md`: 見出しで探す (「時間伸縮と周期の端数」の「窓の和の正規化」、「既知の問題（下へ移調した部分の音量）」、「音質の回帰テスト」)
  - `crates/vox-render/src/time_render.rs`・`renderer.rs` の doc コメント (音量の低下を補わないとする記述があれば)

- [ ] **Step 1: 失敗するテストを書く**
  - P5 (c): `downshift_seams_through_the_time_renderer_are_no_worse_than_before`
    - 端数が残り、声が次の音符へ続くものを含める
    - 倍率で割った継ぎ目の比が、Task 1 の記録 × 1.05 以下であること
  - P7: `no_step_where_the_shift_crosses_zero`
    - 揺れの倍率、描いたカーブ、音符の境目のつなぎの 3 つで確かめる
  - P9: `psola_renderer_has_no_step_where_the_first_mark_starts_to_reach`
    - 有声の区間の終わりでも確かめる
  - P11: `unedited_phrases_and_copied_parts_are_bitwise_identical`
    - 既存のテストで足りるなら、それを指して足さない
- [ ] **Step 2: RED → (直すものがあれば直す) → GREEN**
- [ ] **Step 3: 文書を書く**
  - ADR 0054 の内容は f159 の `### 文書` のとおり。 対象クレートは「なし」
  - tech-spec と doc コメントから、古い割り方と、補わない音量の低下を今の動作とする記述を消す (P14)
- [ ] **Step 4: 検査する**: `pwsh scripts/check-adr.ps1`、4 検査
- [ ] **Step 5: コミット**: `test: 下げた声をレンダラーを通して確かめ、ADR と tech-spec を書く`

### Task 5: 手元の歌声の測定のコマンド (P15)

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
