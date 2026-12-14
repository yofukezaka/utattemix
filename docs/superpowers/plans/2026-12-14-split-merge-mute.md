# 音符の分割・結合・無音化 (f053) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符を分割・結合し、無音にし、無音を解除できるようにする。 分割しても音が変わらないよう、目標のピッチカーブと無音化の処理を音符の境界の位置によらない形に改める。 無音の音符を薄く描く。

**Architecture:**
- vox-core に 3 つのコマンドを加える。 音符とフレーズを組み直す処理は、新しいモジュール `note_edit.rs` に置く。
- vox-render の `pitch_shift_curve` は、値の同じ隣り合う音符の列を 1 つの塊として扱う。 無音化は、接する無音の音符の列を 1 つの範囲として扱う。
- vox-app にキー (S・J・Delete)、「編集」メニュー、音符のメニュー、無音の音符の表示を加える。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest 0.38

**Spec:**
- feature doc: docs/superpowers/specs/2026-12-12-f053-split-merge-mute.md (正本)
- design doc: docs/superpowers/specs/2026-12-12-phase2-manual-editing-design.md (`## 合意要件`)
- Issue: #109

## Global Constraints

- 既存テストの期待値 (literal) は変えない。 例外は「以前の feature からの意図した変更」の表に挙げたものだけ (下の「意図した変更のテスト」)。
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは、境界の両側の値で確かめる。
- 3 つのコマンドはトランザクションでは受けない (`setting_target` は `None`)。 ドキュメントにないトラック・音符、歌ってみたボーカルでないか解析結果のないトラックでは `None` を返す。
- 編集値のないフレーズの扱いと、それ以外の目標・無音化の結果は変えない。 ヌルテスト N1〜N5 と f047 の R1〜R17 は期待値を変えずに通る。
- 新しい依存は足さない。
- UI の文言は feature doc のとおりにする: 「ここで分割」「結合」「無音にする」「無音を解除」「音符を結合」「音符を無音化」。
- コミットメッセージは `<種別>: <日本語の要約>` で書く。 Closes や Fixes は書かない。

## 計画で決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **コマンドのフィールドの形と、組み直す処理の置き場所**
   - `Command::SplitNote { track: TrackId, note: NoteId, at: SourceFrame }`
   - `Command::MergeNotes { track: TrackId, notes: Vec<NoteId> }`
   - `Command::SetNotesMuted { track: TrackId, notes: Vec<NoteId>, muted: bool }`
   - 組み直す処理は新しいモジュール `crates/vox-core/src/note_edit.rs` に置く。 command.rs は腕から呼ぶだけにする。
   - `notes` に知らない識別子が 1 つでもあれば `None` を返す。 f052 の `ResetNoteCenters` と同じ扱い。
   - `timing.base` の計算 (`src` を開始位置補正で出力時刻にする) は、analysis_result.rs の `notes_from_output` の中にある。 これを `pub(crate) fn base_timing(src: SourceRange, timebase: TrackTimebase) -> OutputSpan` に切り出し、両方から使う。
2. **結合した音符の `confidence` の丸めと、`tags` の並べ方**
   - `confidence` は Σ(confidence × src の長さ) / Σ(src の長さ) を f64 で計算し、丸めない。
   - `tags` は `BTreeSet` の和集合で、順序は `BTreeSet` に任せる。
3. **無音の音符の色と形、ピッチカーブの薄さ**
   - 塗りは灰色 `#8A8A8A` で、不透明度 0.35 (alpha 89)。
   - 輪郭は灰色 `#8A8A8A` の 1 px の実線 (選ばれていないとき)。 選ばれたときは、ほかの音符と同じ `SELECTED_NOTE_STROKE` の 2 px の実線。
   - ピッチカーブの、無音の音符の範囲の区間は、`CURVE_COLOR` を不透明度 0.3 (alpha 77) で描く。
   - 見分け方は次のとおり。
     - 信頼度の低い音符: 橙の薄い塗りと、破線の輪郭。
     - 選んだ音符: 青の輪郭。
     - 無音の音符: 灰の塗りと、灰の実線の輪郭 (選ばれていないとき)。
4. **S のポインターの位置を元音源時刻にする計算の経路**
   1. 画面の x から右の領域の左端を引く。
   2. `TimeAxis::x_to_time` で出力秒にする。
   3. `TrackTimebase::frame_at` で `TrackFrame` にする。
   4. `TrackTimebase::source_frame` で `SourceFrame` にする。
   5. ホップ (`AnalysisFrames::hop()`。 フレームは `session.analysis_frames(&analysis.frames)` で得る) の整数倍のうち、最も近いものに丸める。 ちょうど中間のときは後ろ (大きいほう) へ丸める。 丸めは、純粋な関数 `pub(crate) fn round_to_hop(frame: SourceFrame, hop: u32) -> SourceFrame` として、`crates/vox-app/src/split_point.rs` (新規) に置く。
   - フレームを得られないときは何もしない。
   - 丸めた位置が音符の `src` の内側 (`src.start` < at < `src.end`) になければ何もしない。
5. **つなぎを省く判定と、無音化の範囲をまとめる処理の置き場所**
   - つなぎ: `crates/vox-render/src/target.rs`。 同じフレーズの中で、接して (前の `src.end` = 次の `src.start`) 並び、次の 4 値が f64 の `==` ですべて等しい音符の列を、1 つの塊として扱う。
     - 4 値: `center.base`、`center.effective()`、`modulation_scale.effective()`、`drift_scale.effective()`。
     - つなぎの幅 (自分の長さの半分、隣の長さの半分)、外側のフレームの有声の判定、`lerp` の基準の時刻は、すべて塊の始まりと終わりで計算する。
     - 隣の長さの半分 (今の `span(previous)/2`・`span(next)/2`) も、隣の塊全体の長さで測る。 そうしないと、編集した音符 A の隣の編集していない音符 B を分割したときに、A のつなぎの幅が変わってしまう。
     - 隣とつなぐときの値 (`shift(previous, ..)` など) は、隣の塊のどの音符で計算しても同じ値になる (塊の中では 4 値が等しいため)。
     - 塊の中の音符の境界では、つながない (各フレームはその音符の `shift` の値のまま。 塊の中では値が同じなので、分割の前と同じ値になる)。
     - 「同じ値ならつながない」だけでは足りない。 分割した片方が 100 ms 未満になると、外側のつなぎの幅が変わってビット単位の同一が崩れるためである。
   - 無音化: `crates/vox-render/src/renderer.rs` の `mute`。 `muted` が真で、接して並ぶ音符の列を 1 つの範囲 [列の先頭の `src.start`, 列の最後の `src.end`) とする。 その長さで `mute_coefficient` を呼ぶ。
6. **各検証項目を確かめる手段、期待値、テストの置き場所**
   - すべて `cargo test` で確かめる。 対応は各 Task のテストのとおり。
   - SM4 の「描いたカーブから求める目標」について:
     - vox-render はまだ `curve_override` を読まない (f055 で読む)。
     - そのため本 Issue では、`SplitNote` が `CurveOverride` を feature doc のとおりに分けること (点の位置と補間の値) を、データとして単体テストで確かめる。
     - 補間の値の期待値は、2 点の間の線形補間を手で計算した literal とし、許容差は 1e-9 セント。

## 意図した変更のテスト

feature doc の `### 以前の feature からの意図した変更` の表に当たる、期待値を変えてよいテストは次のとおり。 これ以外の既存テストの期待値は変えない。

| 変更 | テスト |
| --- | --- |
| 「編集」メニューの「音符を結合」「音符を無音化」を有効にする | `app_tests/menu.rs` の `DISABLED_ITEMS` (2 項目を除いて 17 件にする)。 `m7_disabled_items_do_nothing` は `DISABLED_ITEMS` を使うだけなので、期待値は変えない。 `m2_edit_menu_items` は、音符を選んでいない場面なので変わらないはずである。 変わる場合は止めて報告する |
| 上の 2 項目にショートカットの表記 (`J`・`Delete`) を出す | `app_tests/menu.rs` の `m8_shortcut_text_only_on_five_items` (7 項目に改め、名前も改める)。 feature doc の表は、このテストを挙げていない。 しかし、表記を出すことは `### 結合の操作`・`### 無音化の操作` が定めているので、意図した変更に含める |
| (変えないテスト) | `app_tests/note_selection.rs` の `ns7_select_all_notes_menu_item` (851 行付近) は、「音符を分割」「音符を結合」「音符を無音化」が無効であることを確かめている。 この場面は音符を選んでいないので、本 Issue の後も無効のままで、期待値は変わらない |
| ShortcutTable に S・J・Delete の行を足す | shortcut_table.rs の単体テストのうち、`ALL`・`ROWS` の件数の literal と、`VocalEditor` の行の並びを固定するテスト (`the_vocal_editor_rows_are_…`) |
| 値の同じ隣り合う音符でつながない。 接する無音の音符の間にフェードを入れない | 既存テストには、該当するものが見当たらない (下調べで確認した)。 render_playback_tests.rs の `PHRASE_NOTES` は、同じ値の隣り合う音符を使う。 ただし期待値は、レンダラーを直接呼んで作っている (literal ではない)。 これらが失敗したときは、期待値を変えずに止めて報告する |

## Review Focus

1. **ドラッグの最中 (トランザクションの最中) に S・J・Delete・メニューの項目を押したとき:** 何もしない。 履歴も増えない。 キーの処理の冒頭で `session.in_transaction()` を見る (f052 の矢印キーと同じ)。 Task 4 で確かめる。
2. **ポップアップ (メニュー) が開いているときの S・J・Delete:** ポップアップに譲り、何もしない。 3 行とも `yields_to_popup: true` にする。 Task 4 で確かめる。
3. **2 つのフレーズにまたがる結合を Undo したとき:** フレーズの並び、識別子、`next_note_id` が結合の前と同じになる。 Task 1 で確かめる。
4. **描いたカーブの区間が `at` をまたぐ音符を分割したとき:** 区間を切って補間の点を加える。 片側の点が 1 つになる区間は捨てる。 区間が全部なくなった側は `curve_override` を `None` にする。 Task 1 で確かめる。
5. **無音の音符に S・結合・矢印キーを使えること:** 無音でも、選ぶ・動かす・分割する・結合することができる。 Task 4 で確かめる。

---

### Task 1: vox-core の 3 つのコマンド

**Files:**
- Create: `crates/vox-core/src/note_edit.rs`
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/analysis_result.rs` (`base_timing` を切り出す)、`crates/vox-core/src/lib.rs` (モジュールの宣言。 `CurveOverride`・`CurveSpan` を vox-app から使うなら再エクスポートする)
- Test: `crates/vox-core/src/command.rs` の `mod tests` (接頭辞 `sm`)、`crates/vox-core/src/note_edit.rs` の `mod tests`

**Interfaces:**
- Consumes: `cover_vocal_analysis`、`has_note`、`Phrase::new`、`VocalAnalysis`、`CurveOverride::new`、`CurveSpan::new`
- Produces:
  - `Command::SplitNote { track, note, at }`、`Command::MergeNotes { track, notes }`、`Command::SetNotesMuted { track, notes, muted }`。 3 つとも `setting_target` は `None`。
  - `pub(crate) fn base_timing(src: SourceRange, timebase: TrackTimebase) -> OutputSpan`
  - `note_edit.rs` の関数:
    - `pub(crate) fn split_note(analysis: &VocalAnalysis, note: NoteId, at: SourceFrame, timebase: TrackTimebase) -> Option<VocalAnalysis>`
    - `pub(crate) fn merge_notes(analysis: &VocalAnalysis, notes: &[NoteId], timebase: TrackTimebase) -> Option<VocalAnalysis>`
    - `pub(crate) fn set_notes_muted(analysis: &VocalAnalysis, notes: &[NoteId], muted: bool) -> Option<VocalAnalysis>`
  - 変わらないフレーズは `Arc` を共有したまま返す。

- [ ] **Step 1: 失敗するテストを書く** (command.rs の `pm_setup` と同じ形の場面を使う。 音符 1 (0..4800)・2 (4800..9600) がフレーズ 1、3 (14400..19200) がフレーズ 2、`next_note_id` = 4)
  - `sm1_split_note_makes_two_notes_with_the_original_values`
    - 音符 1 に `center.manual = Some(6100)`、`modulation_scale.manual = Some(0.5)`、`muted = true`、`tags = {Vibrato}` を持たせる。 `at = 2400` で分ける。
    - 前は `NoteId(1)`・src 0..2400・timing.base.start 0・len 2400。
    - 後ろは `NoteId(4)`・src 2400..4800・timing.base.start 2400・len 2400。
    - 2 つとも同じ値を持ち、`boundaries_edited == true`。 `next_note_id == NoteId(5)`。 同じフレーズに 1, 4, 2 の順で並ぶ。
  - `sm1_split_at_the_edges_is_none`: `at` が 0 と 4800 では `None`。 1 と 4799 では `Some`。
  - `sm1_split_a_note_with_timing_manual_is_none`
  - `sm1_split_moves_curve_points_to_each_side`
    - 曲線の区間 [(1000, +10.0), (3000, +30.0)] を持つ音符を `at = 2000` で分ける。
    - 前は [(1000, 10.0), (1999, 19.99)]、後ろは [(2000, 20.0), (3000, 30.0)] になる。 許容差 1e-9。
  - `sm1_split_drops_a_side_left_with_one_point`
    - 区間 [(1000, 0.0), (2000, 10.0)] を `at = 1001` で分ける。
    - 前は、加える位置 at − 1 = 1000 に元の点がすでにあるので、点を加えない。 [(1000, 0.0)] の 1 点だけになるので、区間を捨てる。 (規則: 加える位置にすでに点があれば加えない) その結果、前の音符の `curve_override` は `None`。
    - 後ろは [(1001, 0.01), (2000, 10.0)]。
  - `sm5_merge_three_adjacent_notes_takes_the_first_values`
    - 音符 1 (0..4800、confidence 0.9、tags {Vibrato}、center.manual 6100)、2 (4800..9600、confidence 0.3、tags {Scoop})、5 (9600..12000、confidence 0.6) を同じフレーズに置いて結合する。
    - 結果は `NoteId(1)`・src 0..12000・center.manual 6100・confidence (0.9×4800 + 0.3×4800 + 0.6×2400) / 12000 = 0.6 (許容差 1e-12)・tags {Vibrato, Scoop}・`boundaries_edited == true`。
  - `sm5_merge_across_two_phrases_makes_one_phrase`: フレーズ 1 の最後と、フレーズ 2 の最初が接している場面を作る。 結合すると、2 つのフレーズが 1 つになる。
  - `sm6_merge_with_a_one_frame_gap_is_none`
    - 4800..9600 と 9601..12000 は `None`。
    - 4800..9600 と 9600..12000 はまとまる。 これで境界の両側を確かめる。
  - `sm6_merge_skipping_an_unselected_note_is_none`: 音符 1 と 3 だけを渡し、間の 2 を渡さないと `None`。
  - `sm5_merge_handles_several_runs_at_once`: [1, 2] と [4, 5] が、間をあけて並んでいる。 1 回の適用で両方がまとまり、Session の履歴は 1 段だけ増える。
  - `sm6_timing_manual_breaks_a_run`
    - 1・2・3 が接していて、2 だけが `timing.manual` を持つときは `None`。
    - `timing.manual` を外すと、3 つがまとまる。
  - `sm1_split_and_merge_use_the_track_offset`
    - `SetOffset` で開始位置を +1000 にしたトラックで確かめる。
    - 分割した後ろの音符の `timing.base.start` は、`at` + 1000 の literal。
    - 結合した音符の `timing.base.start` は、先頭の `src.start` + 1000 の literal。
  - `sm7_set_notes_muted_mutes_the_given_notes`、`sm7_set_notes_muted_with_no_change_is_none`
  - `sm11_undo_and_redo_restore_ids_and_next_note_id`: 分割・結合・無音化・解除のそれぞれについて確かめる。 Undo で、操作の前の `VocalAnalysis` (識別子と `next_note_id` を含む) と等しくなる。 Redo で、操作の後と等しくなる。
  - `sm_three_commands_are_not_accepted_by_a_transaction`
  - `sm_unknown_track_note_or_karaoke_is_none`
  - `h13_a_every_setting_command_for_an_unknown_track_is_none` の一覧に 3 つを足す。 これは期待値の変更ではなく、一覧への追加である。
- [ ] **Step 2: 実行して失敗を確かめる** — `cargo test -p vox-core sm` で、コンパイルエラーかアサーションの失敗になること
- [ ] **Step 3: 実装する** — 上の Interfaces のとおりに書く。 分割・結合では `Phrase::new` が `None` を返しうるので、`?` で伝える。 `TrackTimebase` は、`ApplyAnalysis` の腕と同じ手順 (`registry.get(&track.source)?.sample_rate` と `track.offset`) で作る。
- [ ] **Step 4: 実行して通ることを確かめる** — `cargo test -p vox-core`
- [ ] **Step 5: コミットする**

### Task 2: vox-render のつなぎと無音化の改め

**Files:**
- Modify: `crates/vox-render/src/target.rs`、`crates/vox-render/src/renderer.rs`
- Test: `crates/vox-render/src/target.rs` の `mod tests`、`crates/vox-render/tests/psola_renderer.rs`

**Interfaces:**
- Consumes: なし (vox-model の `Note`・`Phrase` だけを使う)
- Produces: `pitch_shift_curve`・`target_pitch_curve`・`PsolaRenderer` のシグネチャは変えない。

- [ ] **Step 1: 失敗するテストを書く**
  - target.rs:
    - `equal_adjacent_notes_are_one_block`
      - 1 つの音符 (+200、長さ 60 ms) の `pitch_shift_curve` と、それを 30 ms ずつ 2 つに分けたフレーズの結果が、全フレームで `to_bits` まで等しい。
      - 前後のフレームは有声にする。 片方が 100 ms 未満になる場面なので、外側のつなぎの幅も確かめられる。
    - `different_adjacent_notes_still_blend`: 片方の値を 1 セントだけ変えると、境界でつなぐ。 そのため、上の結果と異なるフレームがある。 これで「同じ値」の境界の両側を確かめる。
  - psola_renderer.rs (SM4、SM10):
    - `sm4_splitting_a_note_keeps_the_render_bit_identical`
      - 次の 4 通りの音符を分け、分ける前と後でフレーズのレンダリングの結果が `bits` で等しいことを確かめる。
        - `center.manual` を持つ音符
        - 揺れの倍率とドリフトの倍率を持つ音符
        - `muted` の音符
        - 編集値のない音符 (分けた後は `boundaries_edited` だけを持つ)
      - 編集値のない場合は、音源そのもの (`source_slice`) とも等しい。
    - `sm4_splitting_an_unedited_neighbour_keeps_the_edited_note_bit_identical`
      - 同じフレーズに A (+200) と B (編集値なし、100 ms 未満) を接して並べる。
      - B を分ける前と後で、フレーズのレンダリングの結果が `bits` で等しい。
      - このテストで、隣の塊の長さの規則を確かめる。 フレーズに編集値がないと、そもそもレンダリングされないので、上のテストだけではこの規則を確かめられない。
    - `sm10_adjacent_muted_notes_are_one_range`
      - 接する 2 つの無音の音符の範囲で、間の境の前後 2 サンプルが 0 である。
      - 外側の両端だけが、5 ms のフェードの値 (literal) になる。
    - `sm10_the_frame_before_a_muted_note_is_kept`: 無音の音符の直前の無声のフレームは、元のサンプルのままである。
- [ ] **Step 2: 実行して失敗を確かめる** — `cargo test -p vox-render`
- [ ] **Step 3: 実装する** — 「計画で決めたこと」の 5 のとおりに書く。
- [ ] **Step 4: 実行して通ることを確かめる**
  - `cargo test -p vox-render`
  - `cargo test -p vox-core`。 R1〜R17 と N1〜N5 が期待値を変えずに通ること。 render_playback_tests.rs が失敗したら、止めて報告する。
- [ ] **Step 5: コミットする**

### Task 3: 再解析の後も残ることと、再生の出力の確認 (SM12)

**Files:**
- Test: `crates/vox-core/src/analysis_result.rs` の `mod tests`、`crates/vox-core/src/null_tests.rs` (または `analysis_job_tests.rs`。 前例に合わせる)

**Interfaces:**
- Consumes: Task 1 のコマンド、Task 2 のレンダリング

- [ ] **Step 1: テストを書く**
  - `sm12_split_and_merged_notes_survive_reanalysis`: 分割した音符を持つフレーズと、結合した音符を持つフレーズを作る (ほかの編集値はない)。 `merge_analysis` (または `ApplyAnalysis`) の後も、2 つのフレーズは `Arc::ptr_eq` で残る。
  - `sm12_playback_of_a_split_note_is_bit_identical_to_the_source`
    - 自動解析で読み込んだボーカルの音符を `SplitNote` で分け、再解析する。
    - その後の再生の出力が、元の音源と `assert_bit_identical` で等しい。
    - 前例は `j15_playback_after_analysis_is_bit_identical`。
- [ ] **Step 2: 実行する** — Task 1 と Task 2 の実装が済んでいるので、通る見込みである。 通ったら、テストが本当に確かめていることを変異で示す。
  - 確かめ方: `merge_analysis` の残す条件から `boundaries_edited` を外す変異を入れると、1 つ目のテストが落ちる。
  - 確かめたら変異は戻す。
- [ ] **Step 3: コミットする**

### Task 4: vox-app のキー、「編集」メニュー、操作の後の選択

**Files:**
- Create: `crates/vox-app/src/split_point.rs` (`round_to_hop`。 `main.rs` に `mod split_point;` を足す)
- Modify: `crates/vox-app/src/shortcut_table.rs`、`crates/vox-app/src/app/input.rs`、`crates/vox-app/src/app/menu.rs`、`crates/vox-app/src/app.rs`、`crates/vox-app/src/selection.rs`、`crates/vox-app/src/note_select_tool.rs` (`SelectedNote` に `muted` を足す)
- Test: `crates/vox-app/src/app_tests/split_merge_mute.rs` (新規。 `app_tests.rs` に `mod split_merge_mute;` を足す)、`crates/vox-app/src/app_tests/menu.rs` (意図した変更の 2 件)、`shortcut_table.rs` の単体テスト

**Interfaces:**
- Consumes: Task 1 のコマンド。 有効かどうかの判定は、`Command::apply_to(&document, registry).is_some()` で、実際に適用できるかを試して決める。 判定の規則をアプリ側に二重に書かない。
- Produces:
  - `ShortcutAction::SplitNoteAtPointer`
    - キーは S。 `VocalEditor`、`in_menu: false`、`repeat: false`、`yields_to_popup: true`。 選択は要らない。
  - `ShortcutAction::MergeSelectedNotes`
    - キーは J。 `VocalEditor`、`in_menu: true`、`repeat: false`、`yields_to_popup: true`。 選択が要る。
  - `ShortcutAction::MuteSelectedNotes`
    - キーは Delete。 `VocalEditor`、`in_menu: true`、`repeat: false`、`yields_to_popup: true`。 選択が要る。
  - `VoxApp` のメソッド:
    - `fn split_note_at(&mut self, pos: Pos2) -> bool`
    - `fn merge_selected_notes(&mut self) -> bool`
    - `fn set_selected_notes_muted(&mut self, muted: bool) -> bool`
    - 3 つとも、適用して履歴を積んだら真を返す。 Task 5 のメニューもこれを使う。
  - `fn split_target_at(&self, pos: Pos2) -> Option<(TrackId, NoteId, SourceFrame)>`: ポインターの下の音符と、丸めた `at` を返す。 `at` が音符の内側にあり、その音符を分割できるときだけ `Some`。 Task 5 も使う。
  - `NoteSelection::select_notes(&mut self, target: TrackId, ids: impl IntoIterator<Item = NoteId>, anchor: NoteId)`
  - 「編集」メニューの「音符を結合」と「音符を無音化」は、有効・無効を判定し、ショートカットの表記を出す。 「音符を分割」は無効のままにする。

- [ ] **Step 1: 失敗するテストを書く**
  - 場面: 同じフレーズに接する音符を並べるため、`install_analysis` に音符の列をフレーズごとに渡す補助を足す。 例: `install_phrases(Vec<Vec<Note>>, frames)`。
  - SM2:
    - `split_point.rs` の単体テスト `round_to_hop_rounds_to_the_nearest_hop_and_ties_go_later`
      - hop 240 で確かめる。 期待値は次のとおり。
        - 2400 + 119 → 2400
        - 2400 + 120 → 2640
        - 2400 + 121 → 2640
        - 2400 → 2400
    - `sm2_s_splits_the_note_under_the_pointer_at_a_frame_boundary`
      - アプリの水準では、px の位置でサンプル単位の中間を狙えない。 そこで、分かれた位置がホップの整数倍であることと、ポインターの位置に最も近い境であることを確かめる。
      - 分けた後は、2 つが選ばれ、起点が前の音符になり、履歴が 1 段増える。
    - `sm2_s_outside_a_note_body_or_at_an_edge_does_nothing`
    - `sm2_a_repeated_s_press_does_nothing`
  - SM6:
    - `sm6_j_merges_two_adjacent_selected_notes`: まとめた音符が選ばれていて、履歴が 1 段増える。
    - `sm6_j_with_a_one_frame_gap_does_nothing`: 「音符を結合」が無効である。
    - `sm6_merge_keeps_the_merged_note_as_anchor`: 起点の音符が消えたら、まとめた音符を起点にする。
  - SM7: `sm7_delete_mutes_the_selected_notes` と `sm7_delete_when_all_are_muted_does_nothing` (「音符を無音化」が無効)
  - SM11: `sm11_app_undo_redo_after_each_operation`
  - Review Focus 1: `sm_keys_do_nothing_during_a_drag`
  - Review Focus 2: `sm_keys_yield_to_an_open_popup`
  - Review Focus 5: `sm_a_muted_note_can_be_split_merged_and_moved`
  - menu.rs の意図した変更 2 件
- [ ] **Step 2: 実行して失敗を確かめる** — `cargo test -p vox-app sm`
- [ ] **Step 3: 実装する** — `handle_shortcuts` の `match` に 3 つの腕を足す。 S は `ctx.input(|i| i.pointer.latest_pos())` でポインターの位置を取る。 3 つとも `session.in_transaction()` なら何もしない。 適用した後は、`clear_stale_selection` より前に選択を設定する。
- [ ] **Step 4: 実行して通ることを確かめる** — `cargo test -p vox-app`
- [ ] **Step 5: コミットする**

### Task 5: 音符のメニューの項目

**Files:**
- Modify: `crates/vox-app/src/note_menu.rs`、`crates/vox-app/src/app.rs` (`show_note_menu`)
- Test: `crates/vox-app/src/app_tests/split_merge_mute.rs`

**Interfaces:**
- Consumes: Task 4 の `split_target_at`、`split_note_at`、`merge_selected_notes`、`set_selected_notes_muted`
- Produces:
  - `NoteMenuAction` に `SplitHere`・`Merge`・`Mute`・`Unmute` を足す。
  - `NoteMenuState` に `can_split`・`can_merge`・`can_mute`・`can_unmute` を足す。
  - 項目の並びは note_menu.rs の冒頭の doc のとおり。
    1. 「ここで分割」「結合」
    2. 区切り
    3. 「音高を元に戻す」
    4. 区切り
    5. 「無音にする」「無音を解除」
  - メニューの項目には、ショートカットの表記を出さない (f052 と同じ)。
  - 「ここで分割」は、メニューを開いた位置 (`NoteMenuOpen::pos`) で `split_target_at` を使う。

- [ ] **Step 1: 失敗するテストを書く**
  - SM3:
    - `sm3_split_here_splits_at_the_menu_position`: S と同じ結果になり、2 つが選ばれる。
    - `sm3_split_here_is_disabled_where_it_rounds_to_an_edge`
  - SM6: `sm6_merge_item_is_enabled_only_for_a_mergeable_selection`
  - SM7: `sm7_mute_item_is_enabled_only_when_a_selected_note_is_not_muted` (無音でない音符が 0 個と 1 個)
  - SM8:
    - `sm8_unmute_item_clears_mute_and_pushes_one_step`
    - `sm8_unmute_item_is_disabled_when_none_is_muted` (無音の音符が 0 個と 1 個)
- [ ] **Step 2: 実行して失敗を確かめる**
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 実行して通ることを確かめる** — `cargo test -p vox-app`
- [ ] **Step 5: コミットする**

### Task 6: 無音の音符の表示 (SM9)

**Files:**
- Modify: `crates/vox-app/src/vocal_editor_view.rs`
- Test: `crates/vox-app/src/app_tests/vocal_editor.rs` (既存の E5・PM10 と同じ kittest の手法)

**Interfaces:**
- Consumes: `Note::muted`
- Produces: 色の定数を足す。
  - `MUTED_NOTE_COLOR = #8A8A8A`
  - `MUTED_NOTE_FILL_ALPHA = 89`
  - `MUTED_CURVE_ALPHA = 77`

- [ ] **Step 1: 失敗するテストを書く**
  - `sm9_a_muted_note_is_drawn_gray`: 無音の音符の塗りの色が `#8A8A8A` の alpha 89 で、輪郭が灰の実線である。 無音でない音符・信頼度の低い音符・選んだ音符と、色が異なる。
  - `sm9_a_selected_muted_note_has_the_selected_stroke`
  - `sm9_the_curve_over_a_muted_note_is_faint`: カーブの path のうち、無音の音符の範囲の区間の色の alpha が 77 で、それ以外が `CURVE_COLOR` である。
- [ ] **Step 2: 実行して失敗を確かめる**
- [ ] **Step 3: 実装する** — `paint_notes` の塗りと輪郭の分岐に `muted` を足す。 `paint_curve` は、無音の音符の範囲で折れ線を切り、色を変える。
- [ ] **Step 4: 実行して通ることを確かめる** — `cargo test -p vox-app`。 E5 と PM10 の期待値は変えない。
- [ ] **Step 5: コミットする**

### Task 7: 文書 (SM14)

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: 書く** — feature doc の `### 文書` のとおりに書く。
  - tech-spec の「音符の境界」には、次の 2 点を書く。
    - 値の同じ隣り合う音符の列は、1 つの塊として、つなぎの幅を求める。
    - 接する無音の音符の列は、1 つの範囲として扱う。
  - glossary に、`SplitNote`・`MergeNotes`・`SetNotesMuted` の行を加える。 ほかにも、Task 4・Task 5 の UI の語 (「ここで分割」など) で、glossary にないものがあれば加える。
- [ ] **Step 2: 確かめる** — `cargo test --workspace` (文書だけの変更でも、壊れていないことを確かめる)
- [ ] **Step 3: コミットする**
