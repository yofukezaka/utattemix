# お手本なしのピッチ補正の、狙う音の選び方 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 歌全体のずれ、キーにない音、隣の音符を考えて目標の高さを求め、補正のコマンドと緑のチェックの両方に使う (#319)。

**Architecture:** vox-model の新しいモジュール `pitch_target` に、トラックの全音符から目標の高さの列を求める純粋な関数を 1 つ置く。 vox-core の 2 つの補正のコマンドと vox-app のチェックは、この関数だけを使う。 推定はトラックごとに 1 回、画面では描くフレームごとに 1 回で済む。

**Tech Stack:** Rust、proptest (既存の依存だけ)。

**Spec:** `docs/superpowers/specs/2026-12-23-f168-pitch-target.md` (P1〜P16)、`docs/superpowers/specs/2026-12-23-pitch-target-design.md` (規則と数値の正本)

## Global Constraints

- 規則と数値は design doc の `### 歌全体のずれの推定` から `### チェック` までを正とする。 値を変えたくなったら、変えずに報告する
- 長さと間は `src` の整数で比べる。 `フレーム数 × 1000` と `サンプルレート × ミリ秒` を `u128` で比べ、秒の浮動小数点に直さない。 `timing` は見ない
- 使うのは、全音符の `center.base` と `src`、サンプルレート、有効なキーだけ。 `center.auto`、`center.manual`、`muted`、`confidence`、選んだ範囲は見ない
- 保存形式の版、依存ライブラリ、補正の保留の印、高さの固定、補正の記録、履歴の積み方は変えない
- 期待値か入力を変えてよい既存のテストは、f168 の `### 以前の feature からの意図した変更` の表のものだけ。 ほかのテストが落ちたら、期待値を変えずに報告する
- テストの期待値は literal で書く。 実装と同じ式で期待値を作らない
- 音源のファイル名・曲名・個人のパスを、コード・文書・コミットに書かない
- `crates/vox-model/src/time_map/`、`crates/vox-render/src/{time_plan,time_render,time_key}.rs`、`crates/vox-core/tests/time_rendering_quality.rs` には触らない (別の作業の範囲)
- コミットメッセージは `<種別>: <日本語の要約> (#319)`

## 決めたこと (feature doc の `## 実装計画で決めること`)

- `correction_target(base, key)` は、ホバーの音名と単独の音選びのために残す。 `corrected_center` は `(base, target, amount)` に変え、目標の高さを受け取る
- 凍結した写しと、前の結果との比較 (P10・P14) は、`corrected_center(base, correction_target(base, key), amount)` を前の規則として使う
- 隣に従う式は、相手と `base` が等しければ相手の目標の高さをそのまま返し、そうでなければ `base + (相手の目標 − 相手の base)` とする
- 平均の向きは、和の大きさが `重みの合計 × 1e-9` 以下なら決まらないとみなす。 角度は `base.rem_euclid(100.0)` から求める。 結果が −50 + 1e-9 以下なら 50 にそろえる
- 角度の計算を通るずれには丸めの誤差が乗る。 「20」「40」「25」「ちょうど中間」の境は、ずれを引数に取る内部の関数で、厳密な値を渡して確かめる
- 音源の登録簿に音源がないトラックは、補正のコマンドで変えない (そのトラックを飛ばす)。 アプリでは起きない。 選んだ音符のコマンドは `None` を返す
- 画面は、補正の済みのときだけ、描くフレームごとに 1 回、チェックを付ける音符の識別子の集合を求めて描画に渡す

## Review Focus

- 音符が 0 個、1 個のトラック: panic せず、空の列、単独の目標を返す
- サンプルレートが 44100 など、150 ms (6615)・50 ms (2205)・100 ms (4410) がちょうどのもの、22050 や 11025 のようにちょうどにならないもの
- 重なった、または逆順に近い `src` (間が負): 間は 0 とみなし、引き算であふれない
- 極端に大きい `center.base` (1e13): panic せず、有限の値を返す
- 解析のないトラックや、音源のないトラックが混ざった全体の補正: ほかのトラックは今までどおり補正される

---

### Task 1: 目標の高さの計算 (vox-model)

**Files:**
- Create: `crates/vox-model/src/pitch_target.rs`
- Modify: `crates/vox-model/src/pitch_correction.rs`、`crates/vox-model/src/lib.rs`
- Modify (呼び出しの形だけ。 値は変えない): `crates/vox-core/src/pitch_correction.rs`、`crates/vox-core/src/note_targets_tests.rs`

**Interfaces:**
- Produces:
  - `pub fn pitch_target_centers<'a>(notes: impl IntoIterator<Item = &'a Note>, sample_rate: u32, key: Option<MusicalKey>) -> Vec<Cents>`: 曲の順の音符ごとの目標の高さ。 入力と同じ長さ・同じ順
  - `pub fn corrected_center(base: Cents, target: Cents, amount: f64) -> Cents`: 0.0 は `base`、1.0 は `target` をビット単位でそのまま返す。 間は `base + amount × (target − base)` で、`-0.0` は `0.0`
  - `pub fn correction_target(base, key)` は変えない
- 内部の関数 (モジュールの中だけ): `mean_offset(notes) -> Option<f64>`、`circular_distance(a, b) -> f64`、`choose_direction(notes, offset, key) -> f64`、`own_target(base, offset, key, allow_out_of_key) -> Cents`

- [ ] **Step 1: 失敗するテストを書く** (`pitch_target.rs` の `mod tests`)

  | テスト | 確かめること |
  | --- | --- |
  | `p1_offset_is_the_length_weighted_circular_mean` | 6020 と 6040 を同じ長さで並べた推定は 30 (差 1e-9 以内)。 長さを 3:1 にすると 20 寄りになる。 5950 だけ・6050 だけはどちらも 50。 6045 と 6055 は 50 |
  | `p1_only_notes_of_150_ms_or_more_count` | 48000 Hz の 7200 フレームは数え、7199 は数えない。 22050 Hz は 3308 で数え、3307 で数えない (3307.5 が境) |
  | `p2_offset_needs_40_notes_and_4_agreeing_quarters` | 39 個は 0、40 個は使う。 42 個の 4 等分は 10・11・10・11 個。 重みの和が 0 (6000 と 6050 を同じ長さ) は使わず、panic しない |
  | `p2_quarter_difference_is_circular_and_includes_20` | `circular_distance(50, -49) == 1`、`(49, -49) == 2`、20.0 は使い、`next_up(20.0)` は使わない |
  | `p3_direction_is_chosen_by_total_length_in_key` | 40.0 と −40.0 は比べ、`next_down(40.0)` は比べない。 数が少なく長さが長い側が勝つ。 和が同じなら絶対値の小さいほう、50 ちょうどで和が同じなら 50 のまま。 `キーなし` は `offset` のまま |
  | `p4_a_uniformly_offset_song_moves_to_neighboring_scale_notes` | C major の音階を −30 ずらした 40 個で、目標がすべて元の音階の音 (100 の整数倍)。 ちょうど中間は高いほう |
  | `p5_an_out_of_key_semitone_within_25_cents_is_kept` | C major の 6125 (長さ 150 ms) は 6100、`next_up(6125.0)` は 6200。 6125 で 1 フレーム短いと 6200。 `キーなし` は 6100 のまま。 ずれを 20 引いた高さで測る |
  | `p6_*` (場合ごとに 1 件) | 100 ms ちょうどは従い、1 フレーム長いと従わない。 相手も 1 フレーム長いものだけ。 間は 0・2400 で従い、2401 で従わない (48000 Hz)。 長いほう、同じ長さは前。 続く 100 ms 以下の先は探さない。 最初と最後。 相手がなければ単独で決め、キーにない音の規則は当たらない。 `base` が同じなら `to_bits` が一致 |
  | `p7_state_of_the_neighbor_is_ignored` | 相手の `center.auto`・`center.manual`・`muted`・`confidence` を変えても結果が同じ |
  | `p9_amount_0_and_1_are_bit_identical` | `-0.0` の `base` で 0% は `-0.0`、100% は目標のビット、50% は literal の値 |
  | `p10_matches_the_previous_rule_when_no_new_rule_applies` (proptest) | 39 個以下、すべて 100 ms 超 150 ms 未満なら、`correction_target` とビット単位で同じ。 `timing.manual` を変えても同じ |
  | `p10_moves_stay_within_the_limits` (proptest) | 動く量がキーあり 160、`キーなし` 100 以下 (許容 1e-6)。 結果はすべて有限 |
  | `degenerate_inputs_do_not_panic` | Review Focus の 0 個・1 個・重なり・1e13 |

  `p10_moves_stay_within_the_limits` は `pitch_correction.rs` の `auto_stays_within_100_cents` を置き換える。

- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-model pitch_target`。 期待: 関数がなくコンパイルエラー
- [ ] **Step 3: 実装する** — 上のシグネチャのとおり。 `corrected_center` の引数を変え、vox-core の呼び出しは `corrected_center(base, correction_target(base, key), amount)` に置き換える (この段階で補正の値は変わらない)
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-model`、`cargo test -p vox-core pitch_correction`、`cargo test -p vox-core note_targets`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 5: コミット** — `feat: ピッチ補正の目標の高さをトラック全体から求める計算を加える (#319)`

### Task 2: 補正のコマンド (vox-core)

**Files:**
- Modify: `crates/vox-core/src/pitch_correction.rs`、`crates/vox-core/src/command.rs`、`crates/vox-core/src/lib.rs`
- Test: `crates/vox-core/src/pitch_correction_tests.rs`、`crates/vox-core/src/render_playback_tests.rs`

**Interfaces:**
- Consumes: Task 1 の `pitch_target_centers`、`corrected_center`
- Produces: `apply_to_all(doc, registry, amount)`、`apply_to_notes(doc, registry, track, notes, amount)` (どちらも `pub(crate)`)。 `vox_core` から `pitch_target_centers` を再公開する

- [ ] **Step 1: 失敗するテストを書く**

  | テスト | 確かめること |
  | --- | --- |
  | `p7_following_a_neighbor_ignores_its_state` | 100 ms の音符だけを選んで 50% でかける。 相手が、選ばれていない・手で直した・無音・別の補正率で補正済みのどれでも、値は `base + 0.5 × 相手の量` の literal。 相手の音符は変わらない |
  | `p8_whole_and_selected_corrections_write_the_same_bits` | 全体、1 つだけ選択、すべて選択、2 回目で `to_bits` が一致 |
  | `p8_tracks_use_their_own_key_and_offset` | キーとずれの違う 2 トラックが、それぞれの literal の値になる |
  | `p9_amount_0_keeps_the_original_audio` (`render_playback_tests.rs`) | ずれと隣のある歌で 0% をかけても、出力が元とビット単位で同じで、ジョブが 0 |
  | `p12_changing_the_key_keeps_the_values` | `SetKey` の後も `center.auto` が同じ |
  | `p14_reapplying_replaces_old_values_and_undo_restores_them` | 前の規則の値を持つ文書は、保存して開いても値が同じ。 かけ直すと新しい規則の値、Undo で前の値 |
  | `a_track_without_a_registered_source_is_left_unchanged` | 音源のないトラックは変わらず、ほかのトラックは補正される |

- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-core p7_ p8_ p14_` を 1 件ずつの絞り込みで実行する。 期待: 新しい規則の値と違って失敗
- [ ] **Step 3: 実装する** — トラックごとに目標の高さを 1 回だけ求め、音符の識別子で引いて `write_correction` に渡す。 サンプルレートは `track_sample_rate` で得る
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core`、clippy
- [ ] **Step 5: コミット** — `fix: ピッチ補正で歌全体のずれ・キーにない音・隣の音符を考えて寄せる (#319)`

### Task 3: チェック (vox-app)

**Files:**
- Modify: `crates/vox-app/src/correction_result.rs`、`crates/vox-app/src/vocal_editor_view.rs`、`crates/vox-app/src/app.rs`
- Test: `crates/vox-app/src/correction_result.rs`、`crates/vox-app/src/app_tests/correction_result.rs`

**Interfaces:**
- Consumes: `vox_core::pitch_target_centers`
- Produces:
  - `pub fn shows_check(note: &Note, target: Cents) -> bool`
  - `pub fn checked_notes(analysis: &VocalAnalysis, sample_rate: u32, key: Option<MusicalKey>) -> HashSet<NoteId>`
  - `VocalEditorView::check_key` を `checked: Option<&'a HashSet<NoteId>>` に置き換える (補正の済みでなければ `None`)

- [ ] **Step 1: 失敗するテストを書く**

  | テスト | 確かめること |
  | --- | --- |
  | `shows_check_accepts_within_five_cents_of_the_target` | 差 5.0 はあり、5.1 はなし (上下とも) |
  | `p11_every_unedited_note_is_checked_after_a_full_correction` | 100% の直後、キーにない音に寄せた音符と、半音の上にいない隣に従う音符にも付く。 手で直した音符、補正前、表示対象でないトラックには付かない |
  | `p12_the_checks_follow_the_current_key` | キーを変えると変わり、戻すと戻る |
  | `p13_uncorrected_notes_are_checked_by_their_analyzed_center` | `base` と目標の差 5.0 はあり、5.1 はなし |
  | `p14_old_corrections_lose_the_check_without_a_notice` | 前の規則の値で、今と違う目標の音符だけチェックが外れ、知らせが出ない |

  feature doc の表にある 4 つの画面のテストは、確かめる目的を残し、`center.base` を補正の値に合わせる。 キーにない音の例は、25 セントより離れた値か、長さ 150 ms 未満にする。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app correction_result`
- [ ] **Step 3: 実装する** — `app.rs` で、`applied` が真のときだけ `checked_notes` を 1 回呼ぶ
- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-app`、clippy。 期待値か入力を変えたテストを、feature doc の表の行と対にして報告する
- [ ] **Step 5: コミット** — `fix: 緑のチェックを補正と同じ目標の高さで付ける (#319)`

### 確認 (オーケストレーター。 Task 3 のレビューの後)

- [ ] 手元の歌声で、design doc の `### 原因` の表の 13 行を、実装した計算で確かめる (リポジトリの外の使い捨てのプログラム)
- [ ] 5 か所 (5・6・13・15・18) の元の音と補正後 (80%) の音を作り、ユーザーに聴いてもらう。 1 か所でも不合格なら、設計ステージに戻す
- [ ] 結果を `docs/thoughts/2026-12-23-pitch-target-listening.md` に書く (P16)

### Task 4: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`
- Create: `docs/adr/0055-pitch-correction-target.md` (実装の時点で 0055 が使われていれば、次の番号)

- [ ] **Step 1: 書く** — f168 の `### 文書` に挙げた箇所をすべて直す。 ADR は `- 対象クレート: なし`
- [ ] **Step 2: 確かめる** — `pwsh scripts/check-adr.ps1` の最後の行が `True`。 `correction_target`、`corrected_center`、`shows_check`、`check_key` を 3 つの文書で検索し、古い説明が残っていない
- [ ] **Step 3: コミット** — `docs: ピッチ補正の目標の音の選び方とチェックの説明を直す (#319)`
