# 手の対応のデータ Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 手で決めた歌どうしの対応を、編集、保存、解析し直しで失わずに持ち運べるようにする (Issue #502、f238)。

**Architecture:** 対応の表 `NoteMatches` を `Track` に持ち、`Note` とフレーズの `Arc` には触れない。 決まりと順番の判定は `vox-core` の新しい `note_matches.rs` に集め、`SetNoteMatches`・`ResetNoteMatches`・分割・結合・解析の反映がこれを使う。 保存形式は版 14 にする。

**Tech Stack:** Rust、egui/eframe、serde_json。 依存は足さない。

**Spec:** [f238](../specs/2026-12-29-f238-match-and-anchor-data.md)、[design doc](../specs/2026-12-29-vocal-correspondence-design.md) (`### 契約: 手で決めた対応`、`### 契約: コマンド`、`### 契約: 保存形式の版 14` が決まりの正本)

## Global Constraints

- 決まりは design doc の同じ名前の節を正とする。 実装の前に、自分のタスクの節を読む
- 今の保存形式は版 13。 この変更で版 14 になり、「新しい版」の例は 15 になる
- `Note::has_manual_edit` は広げない。 `Note`、`Phrase`、`vox-analysis` は変えない
- 対応の計算を呼ぶこと (f239)、画面の操作 (f240)、同期アンカー (f249) は作らない。 画面の文言は足さない
- 手の対応の変更で、音符、フレーズの `Arc`、レンダリングの結果は変わらない
- 範囲外の整理をしない。 ほかのセッションが vox-core と vox-app を並行して変えている
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。 時間では待たない。 画面のテストは文字の形や幅によらないようにする
- コード内の識別子は英語、コメントとコミットの要約は日本語。 コミットは `<種別>: <要約> (#502)` の形
- 曲名、人の名前、個人のパスを、コード、文書、コミットに書かない
- docs の行番号は古いことがある。 関数名で探す

## Review Focus

1. 解析のジョブを始めた後に手の対応を決め、その後に結果が入る: 入れる時点の版の表で残すフレーズを決める (Task 3)
2. 歌ってみたボーカルが 2 本あり、片方だけに行がある: もう片方の同じ番号の音符のフレーズは残さない。 お手本は、どちらの行の相手も残す (Task 3)
3. お手本が 2 本あり、使わないほうへの行もある: 2 つのコマンドは、使うお手本への行だけを変え、順番の判定も、そのお手本への行だけを見る (Task 2)
4. 選んだ音符の間に、選んでいない音符の行がある: 両側の選んだ音符との順番をどちらも見る (Task 2)
5. 保存したファイルの行の並びが違う、行の音符や相手がない、行どうしが入れ替わっている: 開けて、その後の操作でも落ちない (Task 1、Task 2)

## 「実装計画で決めること」への答え

| 項目 | 決めたこと |
| --- | --- |
| 表の型と置き場所 | `vox-model` の新しい `note_matches.rs` の `NoteMatches` (中身は `Arc<Vec<NoteMatch>>`。 (音符, お手本) の順で、同じ組は高々 1 つ、相手は増える順)。 `Track::note_matches` に持つ。 `Arc` にするのは、ドラッグの更新のたびに `Track` を複製するため |
| コマンドの引数 | `SetNoteMatches { track, notes, target: NoteMatchTarget }`、`ResetNoteMatches { track, notes }`。 `NoteMatchTarget` は `Partners(Vec<NoteId>)` か `Unmatched`。 お手本は渡さず、適用のときに `used_reference_vocal` で決める |
| 選べるかの判定 | 公開の関数 `plan_note_matches(document, registry, track, notes, target) -> Result<Document, NoteMatchRefusal>` (`Invalid`、`Unchanged`、`Crossed` の順に見る)。 コマンドの適用は同じ関数を `.ok()` で使う (`place_originals` と同じ形) |
| `merge_analysis` に残す音符を渡す方法 | 引数 `matched: &HashSet<NoteId>` を足す。 `has_manual_edit` の音符か、`matched` の音符を含むフレーズを残す。 集合は `note_matches.rs` の `matched_notes(document, track)` が、自分の表の音符と、ほかのトラックの表でこのトラックを指す行の相手から作る |
| 結合した組の伝え方 | `note_edit::merge_notes` の戻り値を `MergedNotes { analysis, groups: Vec<Vec<NoteId>> }` にする (`groups` は、まとめた範囲ごとの識別子。 先頭が残る音符) |
| 未解析として開くときに行を捨てる所 | `vox-io` の `read_project_analysis`。 トラックを解析結果なしにする所で `Document::without_matches_of(id)` を呼ぶ。 復旧も同じ関数を通る |
| 移行関数 | `migrate_project_v13_to_v14`、`migrate_history_v13_to_v14` |
| 保存する値の範囲 | `note`・`reference`・`partners` は、ほかの識別子と同じく 1 未満を不正とする。 行の並びは問わず、読んだら (音符, お手本) の順にそろえる |
| 直すテストと具体値 | 下の各 Task |

順番の判定の細部は次のとおりとする。

- 自分の音符の前後とお手本の音符の前後は、解析結果のフレーズの並び (元音源での順) の位置で比べる。 識別子では比べない
- 行の最初と最後は、お手本にある相手だけで求める (使わない音符も含める)。 お手本にある相手がない行、「対応させない」の行、別のお手本への行、自分の音符がない行は数えない
- 新しい行と、選んでいない音符の行だけを比べる。 選んでいない行どうしの入れ替わりは見ない
- 相手に渡せるのは、使うお手本にある音符か、選んだ音符のどれかの今の行 (使うお手本への行) にある音符だけとする。 使わない音符も、無音の自分の音符も拒まない (画面の側 f240 が絞る)

---

### Task 1: 表の型と保存形式の版 14

**Files:**
- Create: `crates/vox-model/src/note_matches.rs`
- Modify: `crates/vox-model/src/{lib,track,document}.rs`、`crates/vox-io/src/{project,project_format}.rs`、`crates/vox-core/src/{lib,history_growth}.rs`、`Track` を直接組み立てている所 (`git grep -n "follows_original:"`)
- Test: 上の `#[cfg(test)]`、`crates/vox-io/src/project_tests.rs`

**Interfaces — Produces** (vox-core からも再公開する):

```rust
// note_matches.rs
/// 手で決めた対応の 1 行。 `partners` が空なら「対応させない」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteMatch { pub note: NoteId, pub reference: TrackId, pub partners: Vec<NoteId> }
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoteMatches { /* rows: Arc<Vec<NoteMatch>> */ }
impl NoteMatches {
    /// 並べ替えて持つ。 同じ (音符, お手本) が 2 回あるか、相手が増える順でなければ `None`。
    pub fn new(rows: Vec<NoteMatch>) -> Option<NoteMatches>;
    pub fn rows(&self) -> &[NoteMatch];
    pub fn is_empty(&self) -> bool;
    /// 相手の列。 行がなければ `None`、「対応させない」なら空。
    pub fn partners(&self, note: NoteId, reference: TrackId) -> Option<&[NoteId]>;
    /// 行を置いた表。 相手は並べ替えて重なりを除く。 今の行は置き換える。
    pub fn with(&self, note: NoteId, reference: TrackId, partners: Vec<NoteId>) -> NoteMatches;
    pub fn without(&self, note: NoteId, reference: TrackId) -> NoteMatches;
}
// track.rs: Track に pub note_matches: NoteMatches (key の次)。 with_track_added は空
// document.rs
impl Document {
    /// トラック `id` の音符を指す行を、自分の側 (`id` の表) と相手の側 (ほかの表の `reference == id` の行) から除いた版。
    /// 変わらないトラックの `Arc` は共有する。
    pub fn without_matches_of(&self, id: TrackId) -> Document;
}
```

- [ ] **Step 1: スタブを置き、vox-model のテストを書く**
  - `rows_are_kept_in_note_and_reference_order`: 行 (3, T2)、(1, T4)、(1, T2) → (1, T2)、(1, T4)、(3, T2)
  - `a_repeated_pair_or_partners_out_of_order_are_refused`: 同じ (1, T2) が 2 回 → `None`。 相手 `[]`・`[5]`・`[2, 9]` は `Some`、`[5, 5]`・`[9, 2]` は `None`
  - `partners_are_sorted_and_deduplicated_when_set`: `with(1, T2, [9, 2, 9])` の相手は `[2, 9]`。 `[2, 9]` を入れた表と等しい。 もう一度 `[]` を入れると「対応させない」(`Some(&[])`)、`without` で `None`
  - `without_matches_of_drops_rows_on_both_sides`: 歌ってみた T1 (行 (1, T3)、(2, T4))、歌ってみた T2 (行 (1, T3))、お手本 T3・T4。 T3 で呼ぶと T1 に (2, T4) だけ、T2 は空。 T1 で呼ぶと T1 が空で T2 は残る。 T4 で呼ぶと T2 の `Arc` が同じ
  - 新しいトラックはどの役割でも空。 `with_track_analysis` では表が変わらず、お手本を `with_track_removed` で消しても行が残る
  - 今ある `same_content` の表に、`note_matches` だけの違いを足す
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-model`
- [ ] **Step 3: vox-model を実装し、GREEN を確かめる** — `same_track_content` は分解のパターンに項目を足す
- [ ] **Step 4: vox-io のテストを書く** (`project_tests.rs`。 版 13 のテスト (`follows_original`、`song_maps`) の隣に置き、その補助を使う)
  - 書く形: トラックの `"note_matches"` は `"key"` の直後。 `[{"note": 1, "reference": 3, "partners": [2, 9]}, {"note": 2, "reference": 3, "partners": []}]` を literal の JSON で確かめる。 ほかの役割は `[]`
  - 往復: 相手が 0 個、1 個、2 個の行が、`project.json` と、版ごとに違う表を持つ `history.bin` で、同じに戻る。 `history.bin` の `phrases` の鍵と中身は、表を変えても同じ
  - 不正: 鍵がない (トラックと、行の中の 3 つの鍵のそれぞれ)、型が違う (`note_matches: null`、`{}`、行が配列、`note: "1"`・`1.5`・`0`・`-1`、`reference: 0`、`partners: null`、`partners: [0]`)、同じ `note` と `reference` が 2 回、`partners` が `[5, 5]` と `[9, 2]`、歌ってみたボーカル以外の 4 つの役割の空でない表。 `project.json` は `OpenError::CannotOpen`、`history.bin` は `history: None`
  - 不正にしない: 音符、相手、お手本のトラックがその版にない、`partners: [2, 9]` のように続き番号でない、行どうしの順番が入れ替わっている、行の並びが逆 (読んだ表は並べ替わる)
  - 移行: 版 1〜13 のそれぞれのファイルが開け、どのトラックの表も空。 版 13 の JSON に未知の `note_matches` があっても空になる。 版 14 は開け、版 15 は `OpenError::NewerVersion` (`history.bin` だけが 15 のときも同じ)
  - T5: 解析の結果のファイルのないトラックを開く。 歌ってみた T1 と T2、お手本 T3 と T4 があり、T1 の行は (1, T3)・(2, T4)、T2 の行は (1, T3)。 T3 のファイルだけがないと、T1 に (2, T4) だけ、T2 は空。 T1 のファイルだけがないと、T1 は空、T2 は残る。 全部あれば変わらない
- [ ] **Step 5: RED を確かめる** — `cargo test -p vox-io`
- [ ] **Step 6: vox-io を実装する** — `note_matches` は必須の鍵 (`#[serde(default)]` を使わない)。 重複と順は `NoteMatches::new` に任せる。 `Migrations::default()` の 2 列の末尾に足し、doc comment の「現在の版 (13)」と版ごとの説明も直す。 `read_project_analysis` は、解析結果なしにしたトラックごとに `without_matches_of` を呼び、doc comment に書く
- [ ] **Step 7: `history_growth.rs` の見積もりに、行と相手の列の分を足す** (同じ `Arc` は 1 回だけ数える)
- [ ] **Step 8: 直す既存のテスト** — 版 13 の期待を 14 に、「新しい版」の例の 14 を 15 に替える: `project_tests.rs` (`schema_version` の literal、`"14"` の例、必須の鍵の一覧)、`vox-app/src/app_tests/project.rs` (`s8_the_schema_version_decides_…` の `"13"`・`"14"`、`"schema_version": 13` の literal、`json_field(…, "schema_version")` の `"13"`、`set_value(…, "14")`)、`vox-app/src/app_tests/autosave.rs` の `"14"` 2 か所、`vox-core/src/autosave_tests.rs` の `p1_the_autosave_files_carry_schema_version_13` (名前も) と 14 の例、`vox-core/src/pitch_marks_tests.rs` の `json!(13)`。 版 13 を名指しして移行を確かめるテストは版 13 のままにする
- [ ] **Step 9: 検査** — `cargo test -p vox-model`、`-p vox-io`、`-p vox-core`、`-p vox-app`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check`
- [ ] **Step 10: Commit** — `feat: 手で決めた対応の表をトラックに持ち、版 14 で保存する (#502)`

### Task 2: 2 つのコマンドと、選べるかの判定

**Files:**
- Create: `crates/vox-core/src/note_matches.rs`、`crates/vox-core/src/note_matches_tests.rs`
- Modify: `crates/vox-core/src/{command,lib}.rs`

**Interfaces — Consumes:** Task 1 の `NoteMatches`。 今ある `used_reference_vocal`、`cover_vocal_analysis`、`selected_note_set`、`change` (`command.rs`。 要れば `pub(crate)` にする)

**Interfaces — Produces:**

```rust
// note_matches.rs (lib.rs から公開する)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteMatchTarget { /* 1 つ以上 */ Partners(Vec<NoteId>), Unmatched }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteMatchRefusal { Invalid, Unchanged, Crossed }
pub fn plan_note_matches(document: &Document, registry: &SourceRegistry, track: TrackId, notes: &[NoteId], target: &NoteMatchTarget) -> Result<Document, NoteMatchRefusal>;
pub(crate) fn reset_note_matches(document: &Document, registry: &SourceRegistry, track: TrackId, notes: &[NoteId]) -> Option<Document>;
// command.rs
Command::SetNoteMatches { track: TrackId, notes: Vec<NoteId>, target: NoteMatchTarget }
Command::ResetNoteMatches { track: TrackId, notes: Vec<NoteId> }
```

- `Invalid`: 歌ってみたボーカルでないか解析結果のないトラック、使うお手本がない、ない音符、`Partners` が空、渡せない相手
- `setting_target` は `None`、`clears_alignment_reports` は偽。 どちらも doc comment を直す

- [ ] **Step 1: スタブを置き、テストを書く** — 自分の歌 T1 の音符 1〜5 とお手本 T2 の音符を、元音源での順が識別子の順と違う並びにする。 お手本は、元音源での順に P1 = 識別子 7、P2 = 3、P3 = 9、P4 = 1 とする
  - T1 `set`: 音符 1 個と 3 個に、相手 1 つ、続き番号でない相手 2 つ (P1 と P3 → 保存する列は `[7, 9]`)、`Unmatched`。 履歴が 1 増え、`undo` 1 回で全部戻り、`redo` で戻る。 `ResetNoteMatches` も同じ
  - T1 同じ値: `[9, 7]`、`[7, 9, 7]`、`[7, 9]` は同じ行になり、2 回目からは履歴が増えない。 `Unmatched` を 2 回も同じ
  - T1 何も変えない: カラオケ、オリジナルの 3 つの役割、ないトラック、未解析の歌ってみたボーカル、ない音符を 1 つ含む (2 つのコマンドとも)、空の `Partners`、お手本がない、お手本にない相手、行のない音符だけの `Reset`
  - T1 もうない相手: 音符 1 の行が `[3, 50]` (50 はお手本にない)。 `[3, 50, 9]` は入る。 行を持たない音符 2 に `[3, 50]` は `Invalid`。 音符 1 と 2 を選んで `[3, 50, 9]` は両方に入る
  - T2 順番 (音符 2 の行を 1 つ置き、音符 1 と 3 に入れる): 行 {P2} に対して、音符 1 は P1・P2 が入り P3 は `Crossed`、音符 3 は P2・P3 が入り P1 は `Crossed`。 行 {P2, P3} に対して、音符 1 の {P1, P4} (最後だけ越える) は `Crossed`、{P1, P3} は入る。 音符 1 の {P3} (最初だけ越える) は `Crossed`。 音符 3 の {P1, P3} と {P2} は `Crossed`、{P2, P3} は入る
  - T2 使わない相手: 自分 1 → {P1, P3} で P3 が `muted` のとき、自分 2 → {P2} は `Crossed`。 P1 が `muted` でも、P1 と P3 の両方が `muted` でも同じ。 自分 2 → {P3, P4} は入る
  - T2 数えない行: 音符 2 の行が `Unmatched`、別のお手本 T3 への {P3 と同じ番号}、もうない相手だけ `[50]` のとき、音符 1 → {P4} と音符 3 → {P1} が入る。 `[3, 50]` は P2 だけで判定する。 無音の自分の音符の行は数える
  - T2 選んだ音符の間に選んでいない音符の行: 音符 1 と 3 を選び、音符 2 が {P2}。 {P2} は入り、{P1}、{P3}、{P1, P3} は `Crossed`
  - T2 `Unchanged` は `Crossed` より先: 直接組み立てた、入れ替わった行 (音符 1 → {P3}、音符 2 → {P2}) で、音符 1 に {P3} を入れると `Unchanged`。 音符 3 に {P4} は入る
  - お手本が 2 本: 使うお手本への行だけが変わり、もう片方への行は残る。 `RemoveTrack` で使うお手本を消すと、もう片方への行を書く。 2 つの行が両方残る
  - 音符の `Arc<Phrase>` がどちらのトラックも前と同じ。 `setting_target` と `clears_alignment_reports`。 `update_transaction` に渡しても変わらない
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-core note_matches`
- [ ] **Step 3: 実装し、GREEN を確かめる**
- [ ] **Step 4: 検査** — `cargo test -p vox-core`、clippy、fmt (コマンドの種類を並べる `match` がほかにあれば足す)
- [ ] **Step 5: Commit** — `feat: 手で対応を決めるコマンドと、選べるかの判定を足す (#502)`

### Task 3: 分割、結合、解析し直しと、ほかの操作

**Files:**
- Modify: `crates/vox-core/src/{note_matches,note_edit,split_merge_plan,command,analysis_result}.rs`、`crates/vox-core/src/dev/shift_vocal.rs`
- Test: `note_matches_tests.rs`、`analysis_result.rs` の `tests`、`separated_reference_tests.rs`

**Interfaces — Consumes:** Task 1 の `NoteMatches`、Task 2 の `note_matches.rs`

**Interfaces — Produces:**

```rust
// note_matches.rs
pub(crate) fn matched_notes(document: &Document, track: TrackId) -> HashSet<NoteId>;
pub(crate) fn split_matches(matches: &NoteMatches, note: NoteId, back: NoteId) -> NoteMatches;
pub(crate) fn merge_matches(matches: &NoteMatches, groups: &[Vec<NoteId>]) -> NoteMatches;
// note_edit.rs
pub(crate) struct MergedNotes { pub analysis: VocalAnalysis, pub groups: Vec<Vec<NoteId>> }
// analysis_result.rs: merge_analysis(current, new_notes, frames, sample_rate, matched: &HashSet<NoteId>)
```

- [ ] **Step 1: スタブを置き、テストを書く**
  - T3 分割: 音符 1 に、T2 への `[3, 7]` と T3 への「対応させない」がある。 分けると、元の識別子と新しい識別子の両方が、同じ 2 行を持つ。 `undo` 1 回で音符と行が戻る。 行のない音符では、表は空のまま
  - T3 結合 (2 個と 3 個。 T2 への行): {3} と {7} → `[3, 7]`、{3, 7} と {7, 9} → `[3, 7, 9]`、{3} と 対応させない → `[3]`、{3} と なし → `[3]`、対応させない と 対応させない → 対応させない、対応させない と なし → なし、なし と なし → なし。 3 個では {3}・なし・{9} → `[3, 9]`、対応させない 3 つ → 対応させない、対応させない・なし・対応させない → なし
  - T3 結合: お手本ごとに別に決まる (T2 へは {3} と {7}、T3 へは 対応させない と なし)。 離れた 2 つの列を 1 回で結合しても、列ごとに決まる。 消えた識別子の行は残らず、選んでいない音符の行は変わらない。 `undo` 1 回で戻る
  - T4 自分の歌 (48000 Hz。 今のフレーズは [1: 0..4800, 2: 4800..9600] と [3: 14400..19200]、手で直した値はない)。 音符 2 に行を置き、新しい音符 (0..9600)、(9599..12000)、(9600..12000)、(14400..19200) を反映する。 音符 1 と 2 のフレーズが同じ `Arc` で残り、重なる (0..9600) と (9599..12000) は入らず、(9600..12000) は入る。 音符 3 は新しい識別子になる。 始まりの側も同じく、行が音符 3 だけにあるとき、(12000..14400) は入り、(12000..14401) は入らない。 行が「対応させない」でも、別のお手本への行でも残る
  - T4 お手本: 歌ってみた T1 と T2 の行の相手がお手本の別々のフレーズにある。 お手本の `ApplyAnalysis` で、両方のフレーズが残り、ほかは新しくなる。 T1 の表にある番号と同じ番号の、T2 の音符は残さない
  - T4 途中で決めた行: 解析のジョブを始めた後に `SetNoteMatches` を当て、ジョブを終わらせる。 行の音符が残る (今ある解析のジョブのテストと同じ待ち方を使う)
  - T4 分離し直し (`separated_reference_tests.rs` の今ある形): お手本の相手の音符と行が残り、続く解析の結果で、ほかの区間だけが新しくなる
  - T4 残したフレーズの自動の値 (`center.auto`、`timing.quantize`) は、手で直した音符を含むフレーズと同じく消え、行だけを持つ音符の `has_manual_edit` は偽のままである
  - T5: お手本を `RemoveTrack`、別に用意したボーカルを加えて使うお手本が替わる、`ResetNotesToAnalysis`、`OverwriteManualEdits`、`OverwriteManualEditsOfNotes`、`SetNotesMuted`、`SetNoteCenters`、`SetNoteTimings` のそれぞれで、行が変わらない。 自分のトラックを `RemoveTrack` すると表ごと消え、`undo` で戻る
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装し、GREEN を確かめる** — `merge_analysis` の今あるテストは、空の集合を渡す形に直す。 期待は変えない。 `ApplyAnalysis`・`SplitNote`・`MergeNotes` の doc comment を直す
- [ ] **Step 4: 検査** — `cargo test -p vox-core`、clippy、fmt
- [ ] **Step 5: Commit** — `feat: 分割、結合、解析し直しで、手で決めた対応を保つ (#502)`

### Task 4: 音、保存と復旧、白い線の確かめ

実装は変えない見込みである。 テストがはじめから通るものは、変異 (対象の 1 か所を一時的に壊す) で落ちることを確かめる。 落ちて分かった不具合は、この Task で直す。

**Files:**
- Test: `crates/vox-core/src/{playback_tests,export_mix_tests,project_tests,recovery_tests}.rs` (今ある、近い確かめのある所に置く)、`crates/vox-app/src/app_tests/manual_line.rs`

- [ ] **Step 1: テストを書く**
  - T13: 編集のある音符 (音高と長さを変えた音符) を持つ歌ってみたボーカルで、`SetNoteMatches` (相手ありと「対応させない」) と `ResetNoteMatches` の前後の、再生の出力のサンプルと、書き出したファイルのバイト列が同じ。 レンダリングのジョブが増えない。 トラックの開始位置が同じ。 `Session` の歌い出しの結果の行が残る
  - T11: 手の対応が、保存して開き直しても、自動保存から復旧しても同じ。 開き直した後の `undo` で前の版の行に戻る。 手の対応だけを変えると未保存になり、`undo` で保存した版に戻すと未保存でなくなる
  - T4 画面: 行だけを持つ音符に、白い線が描かれず、ホバーに `手で直した音符` が出ない (手で直した音符では両方出ることも、同じテストで確かめる)
- [ ] **Step 2: 通ることと、変異で落ちることを確かめる**
- [ ] **Step 3: 検査** — `cargo test -p vox-core`、`cargo test -p vox-app`、clippy、fmt
- [ ] **Step 4: Commit** — `test: 手で決めた対応が音を変えず、保存と復旧で戻ることを確かめる (#502)`

### Task 5: 文書と ADR

**Files:**
- Create: `docs/adr/0071-manual-note-matches.md` (番号は、始める時と PR の直前に、`origin/main` と未マージの PR と重ならないことを確かめる)
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/README.md` (一覧があれば)

- [ ] **Step 1: 書く** — 実装を読んで、実際の名前と動きに合わせる
  - `docs/spec.md`: 解析し直しで残すフレーズ (`解析し直しても、手で直した値を持つ音符を含むフレーズは…` の箇条とお手本の同じ決まり) に、手で対応を決めた音符とその相手を含むフレーズを足す。 保存の内容に、手で決めた対応を足す。 対応を手で決める画面はまだないので、使い方は書かない
  - `docs/tech-spec.md`: ドキュメントの構成とトラックの値、2 つのコマンドと順番の判定、分割と結合、`merge_analysis` の残す条件、開くときに行を捨てること、問題を区間に分けるのは手の対応であること (「同期アンカー」が問題を区間に分けると書いた所。 同期アンカーの節のほかは f249 が直す)、保存形式の版 14 (版 13 の節と同じ形)。 「新しい版」の例の 14 を 15 に替える
  - `docs/glossary.md`: 手の対応 (`NoteMatches`・`NoteMatch`・`NoteMatchTarget`・`NoteMatchRefusal`・`plan_note_matches`・2 つのコマンド)。 「手で直した値を持つか」と「解析結果を入れるコマンド」の、残すフレーズの説明も直す
  - ADR: 手の対応を `Note` の外 (`Track`) に持つこと、お手本の側に持たないこと、番号で指して自動で消さないこと、版 14。 `docs/adr/README.md` のテンプレートの項目をすべて埋める
- [ ] **Step 2: 検査** — `pwsh scripts/check-adr.ps1`、リンク先があること、実装との食い違いがないこと
- [ ] **Step 3: Commit** — `docs: 手で決めた対応と保存形式の版 14 を文書に書く (#502)`
