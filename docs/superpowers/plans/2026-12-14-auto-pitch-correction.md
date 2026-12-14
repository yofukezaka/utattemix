# お手本なしのピッチ補正 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** キーと補正率から、音符の中心音高の補正の値 (`center.auto`) を求めて書く 4 つのコマンドを作る。 あわせて、再解析・分割・結合での補正の値の扱いを定める (Issue #116、f061)。 画面の操作は作らない (f062)。

**Architecture:**
- Task 1: vox-model に、純粋な計算の関数と、`Note` の 2 つの判定を置く。
- Task 2: vox-core に、4 つのコマンドと、補正の数を求める関数を置く。
- Task 3: vox-core の再解析 (`merge_analysis`) を改める。
- Task 4: 再生とレンダリングの性質を、テストで確かめる。 あわせて、文書と ADR を書く。

レンダリング・キャッシュキー・目標のピッチカーブは、すでに `Layered::effective` を通して `center.auto` を使っている。 そのため、f047・f048 の処理は変えない。

**Tech Stack:** Rust、proptest

**Spec:**
- feature doc (正本): `docs/superpowers/specs/2026-12-12-f061-auto-pitch-correction.md`
- design doc: `docs/superpowers/specs/2026-12-12-phase2-auto-pitch-correction-design.md`
- Issue #116 (受け入れ条件 PC1〜PC19)

## Global Constraints

- **目標の音の候補:** 値はすべて `f64` のセント (`Cents(f64)`、MIDI ノート番号 × 100)。 候補は、整数 `m` についての `100 × m` のうち、`m.rem_euclid(12)` が許す音名に入るもの。
  - 「キーなし」は、12 の音名すべてを許す。
  - 長調は、主音 `t` からの音程が {0, 2, 4, 5, 7, 9, 11} の音名 (`(t + 音程).rem_euclid(12)`) を許す。
  - 短調 (自然短音階) は、主音 `t` からの音程が {0, 2, 3, 5, 7, 8, 10} の音名を許す。
- **目標の音 `target`:** 候補のうち、`center.base` との差の絶対値が最も小さいもの。 ちょうど中間で 2 つあるときは、高い方とする。
- **補正した中心音高 `auto`:**
  - 補正率 `amount` が 0.0 なら `base`、1.0 なら `target` とする (どちらもビット単位で同じ値)。
  - それ以外は `base + amount × (target − base)` とする。
  - 結果が `-0.0` なら `0.0` とする。
- **目標を求める元:** 目標は `base` から求める。 今の `center.auto` と `center.manual` は使わない。
- **補正の対象 (`is_pitch_correction_target`):** `center.manual` が `None`、`curve_override` が `None`、`muted` が偽の音符。
- **残す音符 (`keeps_pitch_correction_on_clear`):** `curve_override` が `Some` の音符。
- **コマンドが変えるもの:** どのコマンドも、`center.auto` だけを書き、消す。 `center.manual`、`center.base`、`center` 以外の層、`muted`、`curve_override`、`boundaries_edited`、`timing` は変えない。
- **コマンドの共通の規則:**
  - どれもトランザクションでは受けない (`setting_target` は `None`)。
  - 変わった音符を含むフレーズとトラックの `Arc` だけを作り直す。
  - ドキュメントが変わらなければ `None` を返す。 補正の記録の変化も、ドキュメントの変化に含める。
  - `amount` は 0.0 以上 1.0 以下に寄せる。 有限でなければ `None` を返す。
- **歌ってみたボーカルのトラック:** `TrackRole::CoverVocal` のトラック。
- **テストの書き方:** 期待値は literal で書く。 境界は両側を確かめる。 識別子は英語、コメントとテストのメッセージは日本語で書く。

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **フレーズを作り直す処理:** `command.rs` の既存の `replace_notes(doc, id, analysis, edit)` を使う。 これは、変わった音符を含むフレーズだけ `Arc` を作り直し、変化がなければ `None` を返す。 複数のトラックにかけるコマンドは、このトラックごとの処理を、ドキュメントの版に順に重ねる。
2. **計算の関数:** `crates/vox-model/src/pitch_correction.rs` を新設し、`lib.rs` から再エクスポートする。 vox-core からも再エクスポートする。
   - `pub fn correction_target(base: Cents, key: Option<MusicalKey>) -> Cents`
   - `pub fn corrected_center(base: Cents, key: Option<MusicalKey>, amount: f64) -> Cents`: 呼ぶ側が `amount` を 0.0〜1.0 に寄せてから渡す。 0.0 と 1.0 は、式を通さずに `base` と `target` をそのまま返す。
   - `Note` の判定は、`analysis.rs` の `impl Note` に置く: `pub fn is_pitch_correction_target(&self) -> bool` と `pub fn keeps_pitch_correction_on_clear(&self) -> bool`。
3. **補正の数:** `crates/vox-core/src/pitch_correction.rs` を新設し、次を置いて `lib.rs` から再エクスポートする。
   - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct PitchCorrectionCounts { pub targets: usize, pub non_targets: usize, pub targets_with_auto: usize, pub clearable: usize }`
   - `pub fn pitch_correction_counts(doc: &Document) -> PitchCorrectionCounts`
   - コマンドの中の、トラックに補正をかける・消す補助も、このモジュールに置いてよい。
4. **コマンドの形:** `notes` は `BTreeSet<NoteId>` (vox-app の `NoteSelection::ids()` と同じ型)。
   - `Command::ApplyPitchCorrection { amount: f64 }`
   - `Command::ClearPitchCorrection`
   - `Command::ApplyPitchCorrectionToNotes { track: TrackId, notes: BTreeSet<NoteId>, amount: f64 }`
   - `Command::ClearPitchCorrectionOfNotes { track: TrackId, notes: BTreeSet<NoteId> }`
   - `Command` が `PartialEq` などを derive していて、`f64` で `Eq` が付けられないときは、今の `SetNoteScale` などの `f64` を持つ腕に合わせる。
5. **再解析:** `merge_analysis` の戻り値を、`pub(crate) struct MergedAnalysis { pub analysis: VocalAnalysis, pub cleared_auto: usize }` にする。
   - 残すフレーズ: その中の `keeps_pitch_correction_on_clear` が偽で `center.auto` を持つ音符の `auto` を `None` にし、その数を数える。 1 つも消さなかったフレーズは、`Arc::clone` で共有する。
   - 捨てるフレーズ: その中の `center.auto` を持つ音符の数を足す。
   - `Command::ApplyAnalysis` の `apply_to` で、`cleared_auto > 0` なら補正の記録を次のようにする。 記録があれば `reanalyzed = true` にし、`None` なら `{key: doc.key(), reanalyzed: true}` にする。 0 なら、記録を変えない。
   - 記録の変更は、同じ新しい版のドキュメント (`with_track_analysis(..).with_auto_pitch(..)`) で行う。 セッションは変えない。
6. **PC13 の丸めの差:** 許す差は 1e-6 セントとする。
7. **確かめる手段:** すべて `cargo test`。 PC17 は Task 4 の grep と、ADR の検査で確かめる。

## Review Focus

1. **負の音高:** `base` が負 (MIDI ノート番号 0 より下) のときも、`rem_euclid` で正しい音名になる (Task 1。 PC1 の負の側の境界)。
2. **トラックがない・解析がない:** 歌ってみたボーカルのトラックがない、解析がない、音符が 0 のときは、`ApplyPitchCorrection` が `None` を返し、パニックしない (Task 2)。
3. **複数のトラックの Undo:** 2 つのトラックにかけた補正が、1 回の Undo で両方とも戻る (Task 2。 PC4・PC6)。
4. **選んだ音符にないもの:** `ApplyPitchCorrectionToNotes` / `ClearPitchCorrectionOfNotes` の `notes` が空、またはドキュメントにない音符を含むときは、`None` を返す (Task 2)。 `notes` が空のときの規則は、「ドキュメントが変わらなければ `None`」に従う。
5. **再解析で値の消えた記録:** 再解析で `center.auto` を消したあと、Undo すると、`auto` と記録が両方とも戻る (Task 3)。

---

### Task 1: vox-model の補正の計算と音符の判定

**Files:**
- Create: `crates/vox-model/src/pitch_correction.rs`
- Modify: `crates/vox-model/src/lib.rs`、`crates/vox-model/src/analysis.rs` (`impl Note` に 2 つの判定を足す。 `Note` の doc の `center` の記述も直す: `center` は `base`・`auto`・`manual` を持ち、分割・結合で `auto` も引き継ぐ)

**Interfaces:**
- Produces: 決めたこと 2 の関数と判定。

- [ ] **Step 1: 失敗するテストを書く** (`pitch_correction.rs` の tests と、`analysis.rs` の tests)
  - PC1 `no_key_target_is_the_nearest_semitone_and_ties_go_up`: 「キーなし」で次を確かめる。
    - `correction_target(Cents(6049.0), None) == Cents(6000.0)`
    - `6050.0` (ちょうど中間) → `6100.0`
    - `f64::next_down(6050.0)` → `6000.0`、`f64::next_up(6050.0)` → `6100.0`
    - 負の側: `-50.0` → `0.0`、`-51.0` → `-100.0`、`-150.0` → `-100.0`、`-1250.0` → `-1200.0`
    - `next_down` / `next_up` が使えない MSRV なら、`f64::from_bits` で隣の値を作る。
  - PC2 `key_target_is_on_the_scale`:
    - `C major` で、`6150.0` (C# ちょうど) → `6200.0` (D)、`6450.0` (E と F の中間) → `6500.0` (F)、`next_down(6450.0)` → `6400.0`
    - `A minor` と `C major` で、`base` を `-2400.0` から `2400.0` まで 7.0 刻みで動かしたすべての点で、目標が同じ。
    - 24 種のキーのそれぞれで、`m` を -24〜24 にしたすべての `100 × m` について、目標がそれ自身になるのは、音名が音階に入るときだけ。 音階の外の音は、目標にならない。 期待する音階の表は、テストの中に literal で書く。
    - 主音 0 と 11 のキー (`C major`・`B minor` など) が、この確認に含まれる。
  - PC3 `amount_0_and_1_are_bit_identical_and_half_is_midway`:
    - `corrected_center(base, key, 0.0).0.to_bits() == base.0.to_bits()`
    - `corrected_center(base, key, 1.0).0.to_bits() == correction_target(base, key).0.to_bits()`
    - 0.5 のときは、`base + 0.5 × (target − base)` と一致する。
    - 結果が `-0.0` になる例 (`base = -0.0`、amount 0.5) が `0.0` (`to_bits() == 0`) になる。
  - PC3 `auto_stays_within_100_cents`: proptest で、`base` を -12000〜12000、キーを 25 通り、amount を 0〜1 として、`|auto − base| <= 100.0` を確かめる。 「キーなし」は `<= 50.0` を確かめる。
  - `pitch_correction_target_excludes_manual_curve_and_muted`: `is_pitch_correction_target` が、手の値のない音符で true。 `center.manual = Some`、`curve_override = Some`、`muted = true` のそれぞれで false。 揺れの倍率の `manual` だけ、`boundaries_edited` だけの音符では true。
  - `keeps_on_clear_only_with_a_curve`: `keeps_pitch_correction_on_clear` が `curve_override = Some` のときだけ true。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-model`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 確かめる** — fmt・clippy・`cargo test --workspace` で FAILED が 0。
- [ ] **Step 5: コミットする** — `feat: お手本なしのピッチ補正の計算を加える (f061)`

### Task 2: vox-core の 4 つのコマンドと補正の数

**Files:**
- Create: `crates/vox-core/src/pitch_correction.rs` (+ tests)
- Modify: `crates/vox-core/src/command.rs` (+ tests)、`crates/vox-core/src/lib.rs`
- Modify (テスト): `crates/vox-core/src/history_tests.rs` の `command_strategy` に、4 つのコマンドの腕を足す。

**Interfaces:**
- Consumes: Task 1 の `correction_target`・`corrected_center`・`is_pitch_correction_target`・`keeps_pitch_correction_on_clear`
- Produces: 決めたこと 3・4 の型と関数。

- [ ] **Step 1: 失敗するテストを書く** (`command.rs` の tests と `pitch_correction.rs` の tests)
  - PC3 (コマンド): 補正率 -0.01 は 0.0 と、1.01 は 1.0 と同じ結果になる。 `f64::NAN`・`f64::INFINITY` では、4 つのコマンドのうち `amount` を持つ 2 つが `None` を返す。 補正率 0.0 で書いた `center.auto` は `Some(base)` で、`None` ではない。
  - PC4 `apply_pitch_correction_writes_targets_only`: 解析を持つ歌ってみたボーカルのトラックを 2 つと、解析のないトラックを 1 つ用意する。
    - `center.manual`・`curve_override`・`muted` のどれかを持つ音符 (`auto` を持つものを含む) は、まったく変わらない。
    - 揺れの倍率だけ、`boundaries_edited` だけを持つ音符には、`auto` が書かれる。
    - 解析のないトラックの `Arc` は変わらない。
    - 記録が `{key: 今のキー, reanalyzed: false}` になる。
    - Session で、履歴が 1 段増え、1 回の Undo で 2 つのトラックの `auto` と記録が戻る。
    - 同じ補正率でもう一度適用すると `None` を返す。
    - トラックが 1 つの場合も確かめる。
  - Review Focus 2 `apply_pitch_correction_without_targets_is_none`: 歌ってみたボーカルのトラックがないとき、解析がないとき、音符が 0 のときは `None` を返す。
  - PC5 `reapplying_replaces_instead_of_stacking`: 0.5 で適用し、次に 1.0 で適用すると、`auto` が `target` になる。
  - PC6 `clear_pitch_correction_keeps_only_curved_notes`: `auto` を持つ 6 種の音符を用意する。 手の値なし、手で音高を直した、無音、描いたカーブ、手で音高を直し描いたカーブも持つ、無音で描いたカーブも持つ、の 6 種である。
    - 描いたカーブを持たない 3 種の `auto` は `None` になり、描いたカーブを持つ 3 種の `auto` は残る。
    - `auto` 以外の値は変わらない。
    - 記録は `None` になる。
    - トラックが 1 つと 2 つの場合で、履歴が 1 段増え、1 回の Undo で戻る。
    - 消せる値がなく記録もなければ `None` を返す。
  - PC7 `notes_variant_changes_only_the_selection`:
    - 全体を 0.8 で補正した後に、`ApplyPitchCorrectionToNotes` で選んだ 2 つを 0.3 にすると、その 2 つだけが変わる。 選択に対象でない音符を含めても、その音符は変わらない。
    - 続けて `ApplyPitchCorrection` (0.8) を適用すると、2 つも 0.8 の値に戻る。
    - 記録が `None` のときの `ApplyPitchCorrectionToNotes` は、記録を `{今のキー, false}` にする。 記録があれば、変えない。
    - `ClearPitchCorrectionOfNotes` で PC6 の 6 種を選ぶと、描いたカーブを持たない 3 種の `auto` だけが消える。 選んでいない音符と記録は、変わらない。
  - Review Focus 4 `notes_variants_reject_unknown_or_wrong_tracks`: 次のときは `None` を返す。
    - ドキュメントにないトラック、またはドキュメントにない音符を含む。
    - 歌ってみたボーカルでないトラック、または解析のないトラック。
    - `notes` が空 (ドキュメントが変わらないため)。
  - PC8 `set_key_keeps_auto_and_record`: 補正の後に `SetKey` でキーを変えても、すべての `auto` と記録が変わらない。
  - PC9 `manual_edit_and_reset_follow_auto`:
    - 補正した音符を `SetNoteCenters` で動かすと、有効値がその値になり、`auto` は残る。 `ResetNoteCenters` の後の有効値は `auto` になる。
    - 動かした後のかけ直しでは、その音符の `auto` は変わらない。
    - 動かした後に `ClearPitchCorrection` を経てから `ResetNoteCenters` を適用すると、有効値は `center.base` になる。 描いたカーブも持つ音符では、有効値は `auto` になる。
    - 再解析を経る場合は、Task 3 で確かめる。
  - PC10 `split_and_merge_carry_auto`:
    - `auto` を持つ音符を `SplitNote` で分けると、2 つとも同じ `auto` を持つ。
    - `MergeNotes` でまとめると、先頭の音符の `auto` を持つ。 先頭の音符が `auto` を持たないときは `None` になる。
    - その後の `ApplyPitchCorrection` で、それぞれの `center.base` から求めた値になる。
  - PC19 `counts_include_amount_0_values`: 補正率 0.0 で全体を補正した後の `pitch_correction_counts` で、書いた音符が `targets_with_auto` と `clearable` に数えられる。 ほかの 4 つのフィールドも、手で作ったドキュメントで literal と比べる。
  - `pitch_correction_commands_are_not_setting_targets`: 4 つの `setting_target()` が `None` を返す。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-core pitch_correction`
- [ ] **Step 3: 実装する** — 決めたこと 1・3・4。 `SplitNote`・`MergeNotes` は、`center` を丸ごと複製しているので、コードを変えずに PC10 が通る見込み。 通らなければ直す。
- [ ] **Step 4: 確かめる** — fmt・clippy・`cargo test --workspace` で FAILED が 0。
- [ ] **Step 5: コミットする** — `feat: お手本なしのピッチ補正のコマンドを加える (f061)`

### Task 3: 再解析で補正の値を消す

**Files:**
- Modify: `crates/vox-core/src/analysis_result.rs` (`merge_analysis` と tests)、`crates/vox-core/src/command.rs` (`ApplyAnalysis` の腕と tests)
- 意図した変更 (期待値を変えずに、`auto` を持つ場合を足す): `j11_merge_keeps_a_phrase_with_a_manual_edit_by_arc`、`ns14_reanalysis_keeps_phrases_with_a_curve_or_a_boundary_mark`

**Interfaces:**
- Consumes: Task 1 の `keeps_pitch_correction_on_clear`、Task 2 のコマンド (テストで使う)
- Produces: 決めたこと 5 の `MergedAnalysis`。

- [ ] **Step 1: 失敗するテストを書く**
  - PC11 `reanalysis_clears_auto_except_curved_notes`: PC6 の 6 種の音符を持つトラックで、`ApplyAnalysis` (同じ `source`) を適用する。
    - 分け直したフレーズの音符と、残すフレーズの描いたカーブを持たない音符 (手で音高を直した・無音の音符を含む) の `auto` が、なくなる。
    - 描いたカーブを持つ 3 種の `auto` は残る。
    - `center.manual`・`muted`・`curve_override` と倍率の `manual` は、変わらない。
    - 記録の `reanalyzed` が真になる。 記録が `None` だったときは、`{key: doc.key(), reanalyzed: true}` になる。
  - PC11 `reanalysis_without_auto_keeps_record_and_arcs`: `auto` を持たないトラックの再解析では、記録が変わらない。 `auto` を消さなかった残すフレーズは、同じ `Arc` のまま残る (境界: 消した数 0 と 1)。
  - PC9 の後半 `reset_after_reanalysis_returns_to_base`: 補正 → `SetNoteCenters` → 再解析 → `ResetNoteCenters` で、有効値が `center.base` になる。 描いたカーブも持つ音符では、有効値が `auto` になる。
  - PC12 `newly_loaded_track_has_no_auto_until_reapplied`: 補正の後に、歌ってみたボーカルのトラックを足して `ApplyAnalysis` で解析を入れると、その音符は `auto` を持たない。 次の `ApplyPitchCorrection` で補正される。
  - Review Focus 5 `undo_after_reanalysis_restores_auto_and_record`: Session で、再解析で `auto` を消した後に Undo すると、`auto` と記録が両方とも戻る。
  - 意図した変更の 2 つのテストに、`auto` を持つ場合の確認を足す。 `auto` を持たない入力の期待値 (同じ `Arc` で残る) は変えない。
- [ ] **Step 2: 落ちることを確かめる**
- [ ] **Step 3: 実装する** — 決めたこと 5。
- [ ] **Step 4: 確かめる** — fmt・clippy・`cargo test --workspace` で FAILED が 0。
- [ ] **Step 5: コミットする** — `feat: 再解析で補正の値を消して記録する (f061)`

### Task 4: 再生とレンダリングの確認と文書

**Files:**
- Test: `crates/vox-core/src/render_playback_tests.rs` (PC14・PC15・PC18)、`crates/vox-core/tests/psola_quality.rs` または `crates/vox-render` の target のテスト (PC13)
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`。 Create: `docs/adr/0039-<題>.md`。 `docs/adr/README.md` に一覧があれば足す。
- 本番のコードは変えない見込み。 テストが落ちたら原因を報告し、直してよいかはオーケストレーターに聞く (SendMessage は使えないので、報告に書いて DONE_WITH_CONCERNS にする)。

**Interfaces:**
- Consumes: Task 2 のコマンド、`vox_render::target_pitch_curve`、`RAMP_MS` (50 ms)

- [ ] **Step 1: テストを書く**
  - PC13 `correction_keeps_vibrato_and_drift_shape`:
    - ビブラートとドリフトを持つ音符と、変化量の違う隣の音符を用意する。 F0 は `analysis_frames_with_f0` などで作る。
    - 補正した後、`target_pitch_curve` と元の F0 の差を求める。 その音符の中で、隣の音符との境から 50 ms より離れたすべての解析のフレームで、この差が `auto − base` に 1e-6 セント以内で等しい。
    - 境から 50 ms ちょうどのフレームが、確かめる範囲に含まれるかどうかを、f047 の `RAMP_MS` の定義に合わせて決め、テストのコメントに書く。
  - PC14 `amount_0_and_clear_are_bit_identical`:
    - 補正率 0.0 で全体を補正した版の再生の出力が、元の音とビット単位で同じで、レンダリングのジョブが出ない。
    - 補正した後に `ClearPitchCorrection` を適用した版も同じになる。
    - `auto != base` の音符を含むフレーズは `has_render_edit` が真で、レンダリングされる。
    - `auto` の違う 2 つの版は、別のキャッシュキーになる。 同じ版では、同じキャッシュの結果になる。
  - PC15 `apply_while_playing_switches_per_phrase`:
    - `PhraseGatedRenderer` の `gated_rig` を使い、再生中に、3 つのフレーズを変える `ApplyPitchCorrection` を適用する。
    - 2 つ目のフレーズのジョブだけを完了させると、そのフレーズだけが補正後の出力になり、ほかの 2 つは補正前の出力のまま鳴る。
    - 残りを完了させると、すべて補正後の出力になる。
    - PM16 のテストの書き方に合わせる。
  - PC18 `clear_keeps_manual_curve_and_muted_output`: 補正率 1.0 で補正した後に、手で音高を直した音符、無音にした音符、描いたカーブを持つ音符を、それぞれ含むフレーズを用意する。
    - `ClearPitchCorrection` の前と後で、手で音高を直した音符と描いたカーブを持つ音符のフレーズは、出力がビット単位で同じで、キャッシュキーが変わらない。
    - 無音にした音符は、音符の範囲の内側の両端の 5 ms を除くサンプルが、前と後のどちらも 0 である。
- [ ] **Step 2: 走らせる** — 本番のコードを変えずに通ることが期待される。 TDD の RED の代わりに、それぞれのテストが確かめる性質を、変異 (例: `effective` で `auto` を無視する、`ClearPitchCorrection` が描いたカーブの `auto` も消す) で落ちることで確かめる。 変異は元に戻す。
- [ ] **Step 3: 文書を書く** — feature doc の `### 文書` のとおりに書く。
  - ADR 0039 は `- 対象クレート: なし` とする。 書くことは、再解析の規則を変えること (残すフレーズの描いたカーブを持たない音符の `center.auto` を消す) と、その理由 (合意要件 19・27) である。
  - tech-spec の `### 音符（Note）` の再解析の規則から、ADR 0039 を参照する。
  - glossary に、補正の対象、補正の値を残す音符、目標の音、4 つのコマンド、`PitchCorrectionCounts` の行を足す。
- [ ] **Step 4: 確かめる**
  - fmt・clippy・`cargo test --workspace` で FAILED が 0。
  - `pwsh scripts/check-adr.ps1` が True。
  - ヌルテスト N1〜N5、f047 の R1〜R17、f052 の PM12・PM16 が、期待値を変えずに通る (PC16)。
- [ ] **Step 5: コミットする** — テストは `test: お手本なしのピッチ補正の再生を確かめる (f061)`、文書は `docs: …` とする。
