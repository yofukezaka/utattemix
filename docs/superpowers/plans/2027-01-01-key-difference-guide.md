# キーの差の値とガイドの ②-1 の行 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 原曲とのキーの差を自動で推定して ②-1 に出し、半音ずつ手で直した値をプロジェクトに保存する (Issue #495、f231)。

**Architecture:** 手の値は `Document` に持ち、2 つのコマンドと保存形式の版 12 で扱う。 自動の値は保存せず、`Session::effective_transpose` が最後に確定した版と使うお手本から求め、入力が変わるまで使い回す。 画面は新しい `guide_key_difference.rs` が 1 行を描き、押されたものを `GuideOutput` で `app` に返す。

**Tech Stack:** Rust、egui/eframe、serde_json。 依存は足さない。

**Spec:** [f231](../specs/2026-12-29-f231-key-difference-guide.md)、[design doc](../specs/2026-12-29-key-difference-design.md)、測定は [f230](../specs/2026-12-29-f230-key-difference-estimation.md) の `### 測定` と `### 合否`

## Global Constraints

- 移調量は「自分の歌 − お手本」の半音の整数で、−24〜＋24。 曲全体で 1 つ
- 自動の値は保存せず、編集履歴にも入れない。 ドラッグの途中では変わらない (`Session::committed_document` から求める)
- 手の値は、解析、トラックの追加と削除では変わらない
- 画面の文言は f231 の `### ②-1 の行` を 1 文字も変えずに使う。 負の符号は `−` (U+2212)、正の符号は全角の `＋` (U+FF0B)
- 常に出る説明文は足さない。 見た目は `docs/design-system.md` に合わせる
- ②-1 の済みの印の条件は変えない
- 手の値を変えても、再生と書き出しの音はビット単位で変わらず、レンダリングもやり直さない
- 推定の計算 (`vox-analysis/src/transpose.rs`) は変えない。 1 回に最適化なしで 55 ms ほどかかるので、描画のたびに呼ばない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。 時間では待たない
- コード内の識別子は英語、コメントとコミットの要約は日本語。 コミットは `<種別>: <要約> (#495)` の形
- 曲名、人の名前、個人のパスを、コード、文書、コミットに書かない
- 実際の曲での推定の値を、実行したり報告したりしない (測定は Task 5 でオーケストレーターが行う)

## Review Focus

1. 手の値があるのにお手本のトラックがない (行は出ない): `effective_transpose` は手の値を返し続け、読み込み直すと同じ値の行が出る (Task 2、Task 3)
2. 入力中の欄があるときに `−` を押す: 欄の確定の後の有効な値から 1 つ変わり、履歴は 2 回分になる (Task 3)
3. 音量の変更など、音符と関係のない操作を続けたとき: 推定をやり直さず、画面が重くならない (Task 2)
4. 登録簿に音源の情報がないトラック: 秒が求められないので推定に使わず、落ちない (Task 2)
5. 長さの合計が同じ、サンプルレートの違う 2 本: 割り算の丸めで順が替わらず、先のトラックが選ばれる (Task 2)

## 「実装計画で決めること」への答え

| 項目 | 決めたこと |
| --- | --- |
| 戻り値の型 | `vox_core::EffectiveTranspose` (`Manual(TransposeSemitones)` か `Estimated { semitones: TransposeSemitones, confident: bool }`)。 `effective_transpose` は `Option<EffectiveTranspose>` |
| 使い回しの方法 | `Session` が `RefCell<TransposeMemo>` を持つ。 鍵は確定した版の `Arc` と使うお手本の `TrackId`。 版が替わっても、推定に渡す 2 つの音符の列が前と同じなら、推定をやり直さない。 手の値があるときは推定しない |
| `Document` の手の値 | `transpose_semitones: Option<TransposeSemitones>`。 `Document::transpose_semitones()` と `with_transpose_semitones(Option<TransposeSemitones>)`。 範囲の外の値は型 `TransposeSemitones` (vox-model) が作らせない |
| 移行関数 | `migrate_project_v11_to_v12`、`migrate_history_v11_to_v12` |
| 行の状態の型 | `KeyDifferenceStep` (`Hidden`、`Manual(i32)`、`Estimated { semitones: i32, confident: bool }`、`Unknown`) |
| 欄の幅と空き | 数字の欄は 40 px、`−` と `＋` は 32×32 px、部品の間と行の間は `MANUAL_ITEM_GAP` (6 px) |
| 数字の書式 | `guide_key_difference.rs` の `semitones_text(i32) -> String` |
| 直すテスト | 下の Task 1 の一覧 |
| 具体値 | 各 Task のテストの手順 |
| T12 | Task 5。 記録は新しいファイル `docs/thoughts/<測った日>-key-difference-measurement.md` |

---

### Task 1: 手の値と保存形式の版 12

**Files:**
- Create: `crates/vox-model/src/transpose.rs`
- Modify: `crates/vox-model/src/lib.rs`、`crates/vox-model/src/document.rs`、`crates/vox-io/src/project.rs`、`crates/vox-io/src/project_format.rs`
- Test: 上の `#[cfg(test)]`、`crates/vox-io/src/project_tests.rs`、版 11 か 12 を書いている既存のテスト (Step 5)

**Interfaces:**
- Produces (vox-model、vox-core からも再公開する):

```rust
/// 移調量 (自分の歌 − お手本) の半音の数。 −24〜24。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransposeSemitones(i32);
impl TransposeSemitones {
    pub const MIN: i32 = -24;
    pub const MAX: i32 = 24;
    pub fn new(semitones: i32) -> Option<Self>; // 範囲の外は None
    pub fn get(self) -> i32;
}
impl Document {
    pub fn transpose_semitones(&self) -> Option<TransposeSemitones>;
    pub fn with_transpose_semitones(&self, semitones: Option<TransposeSemitones>) -> Document;
}
```

- [ ] **Step 1: vox-model の失敗するテストを書く** (型と関数は既定値を返すスタブを先に置く)
  - `transpose_semitones_accepts_only_the_range`: `new(-25)`・`new(25)` は `None`、`new(-24)`・`new(0)`・`new(24)` の `get()` は `-24`・`0`・`24`
  - `a_new_document_has_no_manual_transpose`: `Document::new().transpose_semitones() == None`
  - `with_transpose_semitones_changes_only_that_value`: トラックの `Arc` を共有し、`None` に戻すと元の版と `==`
  - `the_manual_transpose_survives_track_changes`: −3 を持つ版に、`with_track_added`、`with_track_analysis`、`with_track_removed` をしても −3
  - `same_content` が値の違いを見る (既存の `same_content` のテストの並びに 1 件足す)
- [ ] **Step 2: RED を確かめる** `cargo test -p vox-model transpose`
- [ ] **Step 3: 実装する。** `same_content` の分解にも足す
- [ ] **Step 4: vox-io の失敗するテストを書く** (`project_tests.rs`。 f231 の T8)
  - 保存の形: `document.transpose_semitones` と `versions[].transpose_semitones` が、手の値なしなら `null`、あれば整数。 自動の値は書かない
  - 往復: −24、−3、0、24、なしの版を持つ `project.json` と `history.bin` が同じ `Document` に戻る。 編集履歴の版ごとに違う値も戻る
  - 移行: 版 1〜11 の各ファイルが `None` で開ける。 版 11 の未知の鍵 `transpose_semitones: 5` は `null` に置き換わる。 移行でトラックとフレーズの JSON は変わらない
  - 不正: 鍵なし、`"3"`、`1.5`、`-25`、`25`、`true` は、`project.json` なら `OpenError::CannotOpen`、`history.bin` なら `history: None`。 `-24` と `24` は開ける
  - 版 13 の `project.json` は `OpenError::NewerVersion`。 `project.json` が版 12 で `history.bin` のヘッダーが版 13 のとき、今の「ヘッダーだけ新しい」と同じ結果
- [ ] **Step 5: 版を前提にした既存のテストを直す。** 「現在の版」を表す 11 は 12 に、「新しい版」の例の 12 は 13 に替える。 版 11 のファイルを作るためのテスト (版 9、版 10 を作るものを含む) は、替えると意味が変わるものを個別に見て、鍵を除く処理を足す。 `project_tests.rs` の `for version in [2, …, 11]` は 12 を足し、上の注意の文も直す。 対象:
  - `vox-io/src/project_tests.rs`、`vox-core/src/{autosave,pitch_marks,project,recent_projects_session,recovery,timed_switch}_tests.rs`、`vox-app/src/app_tests/{autosave,project}.rs`
  - 漏れは `cargo test --workspace` の失敗と、`git grep -nE "版 1[12]|schema_version.*1[12]|header_version\(.*1[12]"` で探す
- [ ] **Step 6: RED を確かめてから実装する。** `SettingsJson`・`DocumentJson`・`VersionJson` に必須の鍵 `transpose_semitones: Option<i64>` (`required_option`。 鍵の順は `auto_pitch` の後) を足し、`build_document` で範囲を確かめる。 移行関数は `set_transpose_semitones_null(&mut Value)` を共有する。 `Migrations` の説明の「現在の版 (11)」と版ごとの説明を足す
- [ ] **Step 7: 通ることを確かめる** `cargo test -p vox-model -p vox-io`、`cargo test --workspace`、fmt、clippy
- [ ] **Step 8: コミット** `feat: キーの差の手の値をドキュメントに持ち、版 12 で保存する (#495)`

### Task 2: コマンドと有効な値

**Files:**
- Create: `crates/vox-core/src/effective_transpose.rs`、`crates/vox-core/src/effective_transpose_tests.rs`
- Modify: `crates/vox-core/src/command.rs`、`session.rs`、`lib.rs`、`history_tests.rs` (操作の列の生成に 2 つのコマンドを足す)

**Interfaces:**
- Consumes: Task 1 の `TransposeSemitones`、`Document::{transpose_semitones, with_transpose_semitones}`。 既存の `vox_analysis::{estimate_transpose_semitones, TransposeNote, TransposeEstimate}`、`used_reference_vocal`、`SourceRegistry::get`
- Produces:

```rust
Command::SetTransposeSemitones { semitones: i32 } // 範囲の外と、手の値と同じ値は何も変えない
Command::ResetTransposeSemitones                  // 手の値がなければ何も変えない

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveTranspose {
    Manual(TransposeSemitones),
    Estimated { semitones: TransposeSemitones, confident: bool },
}
impl EffectiveTranspose { pub fn semitones(self) -> TransposeSemitones; }
impl Session { pub fn effective_transpose(&self) -> Option<EffectiveTranspose>; }
```

決まり:
- お手本の音符は `effective_center`、自分の歌の音符は `center.base`。 どちらも `muted` を除き、長さは元音源のフレーム数 ÷ `SourceRegistry::get` のサンプルレート
- 自分の歌は、解析済みで音源の情報がある歌ってみたボーカルのうち、無音でない音符の合計が最も長いもの。 比較は、フレーム数の合計 (整数) とサンプルレートのたすき掛け (`u128`) で正確に行い、同じなら `tracks()` の順で先
- `setting_target` は `None`、`clears_alignment_reports` は `true` (`SetKey` と同じ並び)
- 使い回しの状態は `Session` の `RefCell` に置く。 推定した回数を数える `#[cfg(test)]` の口を持つ

テストの音符の列は、`vox-analysis/src/transpose.rs` のテストの `melody()` と同じ高さと長さの literal (20 個以上) から `VocalAnalysis` を作り、`with_track_analysis` と `push_version_for_test` で積む。 `shifted(c)` は全体を c セント動かしたものを指す。

- [ ] **Step 1: 失敗するテストを書く** (コマンドと関数は何もしないスタブを先に置く)
  - T1 向きと使う高さ: お手本 `melody()`、自分の歌 `shifted(-300)` → `Estimated { -3, true }`、`shifted(200)` → `{ 2, true }`。 お手本の全音符の `center.manual` を +100 にすると −3 が −4 になる。 お手本の音符を 19 個だけ残して `muted` にすると `None`、20 個残すと値が出る。 自分の歌の `center.manual` と `center.auto` を動かしても変わらない。 自分の歌の音符を `muted` にして残りが 19 個なら `None`、20 個なら値が出る
  - T2 選び方: 合計 10.0 秒 (48000 Hz) と 10.5 秒 (44100 Hz) の 2 本で、フレーム数の大小と秒の大小が逆になる組を使い、秒の長いほうの値になる。 合計が同じ (48000 Hz と 44100 Hz でちょうど同じ秒) なら先のトラック。 `mute`、`visible`、`solo`、参照切れを変えても替わらない。 長いほうの音符を無音にして短くすると替わる。 未解析の歌ってみたボーカルは使わない。 登録のない音源のトラックは使わず、落ちない
  - T3 計算し直し: お手本が先と、自分の歌が先の両方の順で、2 本目の解析が入る前は `None`、入った後は値が出る。 解析し直し、トラックの追加と削除、`undo`、`redo` に合わせて変わる。 音源に分離の印が付いて使うお手本が替わると、版が同じでも替わる。 使うお手本が未解析なら、解析済みの別のオリジナルボーカルがあっても `None`。 `begin_transaction` から `commit_transaction` の前までは変わらず、確定の後に変わる (お手本を変えるトランザクションのコマンドはないので、音符を無音にした仮の版など、作れる範囲で確かめ、作れなければ `session.document()` でなく `committed_document()` を読む変異で確かめる)
  - T4 手の値は、解析し直し、オリジナルのトラックの入れ替え、オリジナルのトラックの全削除の後も `Manual`。 `ResetTransposeSemitones` の後は今の音符の推定値、音符がなければ `None`
  - T5 `-25`・`25` は `apply` が `false` で履歴も増えない。 `-24`・`24` は入る
  - T6 1 回のコマンドで `history_len` が 1 増え、`undo` 1 回で前の値に戻る。 推定値と同じ数でも `Manual` になる。 手の値と同じ数、手の値がないときのリセットは `false`。 2 つとも `alignment_reports` を空にする。 トランザクションの途中に届いたら、確定の後に別の 1 回になる (`set_key_during_a_transaction_is_applied_after_commit` と同じ形)
  - T7 自動の値だけが変わる場面 (音源の印) で、未保存の変更にならず、`history_len` も同じ。 手の値を変えると未保存の変更になる
  - T8 保存して開き直す、自動保存から復旧する、開き直した後の `undo` で、手の値が戻る。 新規プロジェクトでは `None`
  - T11 手の値を変える前と後で、`FakeOutput` から取り出した音と、書き出した WAV のバイト列が同じ。 レンダリングのジョブの開始の数が増えない (既存の `render_playback_tests.rs` と `export_audio_tests.rs` の道具を使う)
  - 使い回し: 同じ状態で 2 回呼ぶと推定は 1 回。 音量を変えた後も 1 回のまま。 お手本の音符が変わると 2 回。 手の値がある間は増えない
- [ ] **Step 2: RED を確かめる** `cargo test -p vox-core effective_transpose`
- [ ] **Step 3: 実装する。** `effective_transpose.rs` に型、音符の集め方、`TransposeMemo` を置き、`session.rs` には薄い口だけを足す
- [ ] **Step 4: 通ることを確かめる** `cargo test -p vox-core`、fmt、clippy
- [ ] **Step 5: コミット** `feat: 原曲とのキーの差の有効な値と、手で変えるコマンドを足す (#495)`

### Task 3: ガイドの ②-1 の行

**Files:**
- Create: `crates/vox-app/src/guide_key_difference.rs`、`crates/vox-app/src/app/key_difference.rs`、`crates/vox-app/src/app_tests/key_difference_guide.rs`
- Modify: `crates/vox-app/src/guide_original_step.rs`、`guide.rs` (`GuideOutput`)、`app.rs`、`app_tests.rs`、`main.rs` か、モジュールを並べているファイル

**Interfaces:**
- Consumes: `Session::effective_transpose`、`EffectiveTranspose`、`Command::{SetTransposeSemitones, ResetTransposeSemitones}`、`named_button::show`、`Availability`、`add_small_sentence`、`MANUAL_ITEM_GAP`
- Produces:

```rust
pub enum KeyDifferenceStep { Hidden, Manual(i32), Estimated { semitones: i32, confident: bool }, Unknown }
pub fn key_difference_step(session: &Session, reference: ReferenceStep) -> KeyDifferenceStep;
pub enum KeyDifferencePress { Down, Up, Reset }
pub fn show_key_difference(ui: &mut egui::Ui, step: KeyDifferenceStep, enabled: bool) -> Option<KeyDifferencePress>;
pub fn semitones_text(semitones: i32) -> String;
// GuideOutput に足す: pub key_difference: Option<KeyDifferencePress>
// OriginalStep に足す: pub key_difference: KeyDifferenceStep
```

決まり:
- `Hidden` は、`reference` が `Analyzed` でないか、解析済みの歌ってみたボーカルが 1 本もないとき。 ほかは f231 の状態の表のとおり。 `done` の式は変えない
- 折り返しは `自動に戻す` のボタンの幅で決める。 1 行に入る → 1 行。 入らない → `原曲とのキーの差` の行と残りの行。 残りも入らない → `推定` か `自動に戻す` を 3 行目に置く。 どの状態でも `−` と `＋` の位置が同じになる
- `−`・`＋` の端の理由は `Availability::when(…).and_quiet(enabled)`。 閉じる処理だけのときは理由を出さない。 端の理由は、閉じる処理の最中も出してよい (`and_quiet` の決まりどおり)
- 押されたら、閉じる処理の最中でなければ `commit_pending_input` の後に `effective_transpose` を読み直し、`現在の値 (なければ 0) ± 1` を `SetTransposeSemitones` で入れる。 トランザクションの最中は何もしない (全体の補正のボタンと同じ)

- [ ] **Step 1: 失敗するテストを書く** (`reference_guide.rs` と `vocal_separation.rs` の `Scene` の道具を使い、音符は `push_version_for_test` で 20 個以上にする)
  - `semitones_text`: `-24 → "−24"`、`-3 → "−3"`、`0 → "0"`、`2 → "＋2"`、`24 → "＋24"` (`\u{2212}` と `\u{FF0B}` で書く)
  - T9 状態の表の 4 行: 出る部品の並びを、手の値、自信あり、自信なし、`—` で確かめる。 自信なしは `melody()` と、全体を +245 セント動かした歌 (半音の境の近く) で作る。 自信なしで手の値を決めると文が消え、`自動に戻す` で戻る。 お手本を解析し直している間、お手本が未解析、歌ってみたボーカルなし、歌ってみたボーカルが未解析では、行が出ない。 歌ってみたボーカルを解析し直している間は出る。 `—` でも済みの印は出る
  - T1 お手本より 300 セント低い歌で `−3` が出る
  - T10 操作: 推定 `−3` から `−` で `−4`、`＋` で `−2`。 `—` から `−` で `−1`、`＋` で `＋1`。 −24 では `−` だけが、＋24 では `＋` だけが押せず、−23 と ＋23 では両方押せる。 ホバーは f231 の表の文 (端では 2 行目に理由)。 読み上げの名前は `半音下げる` と `半音上げる`。 閉じる処理の最中は 3 つとも押せず、端でなければ理由を出さない
  - T10 配置: 右ペインの幅 200 (最小)、280 (既定)、480 (最大) と、1 行と 2 行、2 行と 3 行の切り替わりの両側の幅で、値が −24、0、＋24、`—` のとき、`−` と `＋` の矩形が同じで、どの部品も右ペインの中身の右端 (余白 8 px の内側) を越えない。 `−` と `＋` は 32×32 px
  - T6 `−` を 2 回押すと履歴が 2 増え、`undo` 1 回で 1 つ戻る。 入力中の欄 (「詳細」でなくツールバーのテンポなど、ガイドの表示中に残せる欄) があれば、確定が別の 1 回になる。 `自動に戻す` も 1 回分
  - 手の値があるままお手本を消すと行が消え、`undo` で戻すと同じ値の行が出る
- [ ] **Step 2: RED を確かめる** `cargo test -p vox-app key_difference`
- [ ] **Step 3: 実装する。** `show_original_step` の `status_body_ui` の、お手本の行の下で `show_key_difference` を呼ぶ
- [ ] **Step 4: 通ることを確かめる** `cargo test -p vox-app`、fmt、clippy
- [ ] **Step 5: 画面を画像にして確かめる。** `UTATTEMIX` の既存の画像化の道具があれば使い、幅 200、280、480 の ②-1 を撮る。 画像はコミットしない
- [ ] **Step 6: コミット** `feat: ガイドの ②-1 に原曲とのキーの差を出し、半音ずつ直せるようにする (#495)`

### Task 4: 文書と ADR

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/design-system.md`
- Create: `docs/adr/0069-key-difference-storage.md` (番号は、書く直前とマージの直前に、origin/main と未マージのブランチに重ならないか確かめる)

- [ ] **Step 1:** design doc の `### 文書の更新` の f231 の欄の項目を 1 つずつ直す。 `spec.md` の ②-1 の段階の表は「キーの差の判定はまだない」を外す。 tech-spec の「新しい版」の例 (`project.json` の版が 12) は 13 に替え、版 12 の項目を版 11 の後に足す。 f230 の ADR 0066 の未測定の記述は、まだ変えない (Task 5)
- [ ] **Step 2:** ADR に、自動の値を保存しない理由、手法が変わると自動の値も変わりうること、版を上げた理由、範囲の外の値を端に寄せない理由を書く。 形は ADR 0067 に合わせる
- [ ] **Step 3:** リンク切れがないことと、`pwsh scripts/check-adr.ps1` が `True` を返すことを確かめる
- [ ] **Step 4: コミット** `docs: キーの差の値と版 12 を文書に反映する (#495)`

### Task 5: 実際の曲での測定 (検証。 オーケストレーターが行う)

録音と正しい値が届くまで始めない。 届く前に、どの組も測らない。

- [ ] **Step 1:** ユーザーが決めた正しい値を、測る前に記録のファイルに書いてコミットする。 組は 5 つ以上で、同じ高さ、キー違い、オクターブ違いをそれぞれ 1 つ以上含むことを確かめる
- [ ] **Step 2:** 組ごとに `cargo run --release -p vox-core --example measure_transpose -- <お手本> <自分の歌>` を実行する
- [ ] **Step 3:** f230 の `### 合否` に当てる。 「自信がある」がすべて正しく、全体の半分以上あり、答えの 8 割以上が正しいこと
- [ ] **Step 4:** 満たさなければ、`transpose.rs` の数値か形を直し、f230 の検証項目のテストを通したうえで、すべての組を測り直す。 それでも届かなければ、マージせずにユーザーに相談する
- [ ] **Step 5:** `docs/thoughts/` の記録、ADR 0066、`docs/test-audio.md`、tech-spec の未測定の記述を、測った結果に改める。 曲は番号で呼ぶ

### Task 6: `−` と `＋` を共通の部品の描き方に戻す (Task 5 より先に行ってよい)

#539 (f253) で `named_button` が直ったので、②-1 だけの描き直しをやめる。 要件は f231 の `#### 見た目` と T10、f253 の `### 共通の部品の決まり`。

**Files:**
- Modify: `crates/vox-app/src/guide_key_difference.rs` (`step_button`)、`docs/design-system.md`、`docs/tech-spec.md`、`docs/thoughts/2027-01-01-key-difference-guide-decisions.md`
- Modify: `crates/vox-analysis/src/transpose.rs` (`MAX_SEMITONES` の重複)
- Test: `crates/vox-app/src/app_tests/key_difference_guide.rs`

- [ ] **Step 1:** 範囲の端 (−24 の `−`、＋24 の `＋`) と終了の待ちが重なる組、`−` か `＋` を押したまま終了の待ちに入る組で、背景と記号の色が通常の色を 1 回だけ薄くしたものであるテストを足す
- [ ] **Step 2:** `step_button` の `faded` とその分岐を消し、`named_button::show` から受け取った painter と色だけで描く
- [ ] **Step 3:** `t10_a_disabled_button_is_drawn_as_the_enabled_one_at_half_opacity` と `t10_the_buttons_are_faded_only_once_while_closing` が、期待値を変えずに通ることを確かめる
- [ ] **Step 4:** `docs/design-system.md` の、押せないときに `step_button` が描くという記述を消す。 32 px、記号、名前の記述は残す
- [ ] **Step 5:** キーの差の範囲 24 の重複をなくし、tech-spec の「使うお手本の音源がないとき」を「`SourceRegistry` にないとき」に直す。 推定の結果は変えない

### Task 7: 自信がないときの文に、迷う 2 つの値と割合を入れる

要件は f231 の `#### 自信がないときの文`、T9、T13。 推定の答え、自信、点数の計算と、測定の道具の出力は変えない。

**Files:**
- Modify: `crates/vox-analysis/src/transpose.rs`、`crates/vox-analysis/src/lib.rs`、`crates/vox-core/src/effective_transpose.rs`、`crates/vox-core/src/lib.rs`、`crates/vox-core/src/dev/measure_transpose.rs` (型を合わせるだけ)、`crates/vox-app/src/guide_key_difference.rs`
- Test: `transpose.rs` の単体テスト、`effective_transpose_tests.rs`、`app_tests/key_difference_guide.rs`

**Interfaces:**
- vox-analysis: `pub struct TransposeRival { pub semitones: i32, pub percent: i32 }` (迷う相手の値と、その割合。 1〜50)。 `TransposeEstimate::Estimated { semitones: i32, confident: bool, rival: Option<TransposeRival> }`。 1 位の割合は 100 − `percent`
- vox-core: `pub struct EffectiveRival { pub semitones: TransposeSemitones, pub percent: i32 }`。 `EffectiveTranspose::Estimated { semitones, confident, rival: Option<EffectiveRival> }`
- vox-app: `KeyDifferenceStep::Estimated { semitones: i32, confident: bool, rival: Option<(i32, i32)> }` (値と割合)

- [ ] **Step 1:** T13 のテストを書く。 `rival` を決める部分は、候補の列と中央値の差を受ける小さな関数に分け、作った候補で境界を literal で確かめる: 点数の差 0.10 の両側、離れ方 400 セントの両側、端数 0・±1・±50、1 位 −24 で端数が負、＋24 で端数が正、2 位が 5 度違い、2 位が端数と反対の側の隣、2 位が 1 位の隣の音名でもオクターブが違う、両方の条件が外れる。 音符の列からは、＋45 と −45 セントずらした旋律、自信がある旋律、音符が少ない列を確かめる
- [ ] **Step 2:** 落ちることを確かめ、実装する。 `is_confident` の 2 つの条件を別々に読めるようにし、答え、自信、点数を変えない
- [ ] **Step 3:** vox-core と vox-app に渡す。 割合付きの文は `キーの差をはっきり推定できませんでした（<1 位>: <割合>%、<2 位>: <割合>%）。合わないときは − と ＋ で直してください` で、値は `semitones_text` で書く
- [ ] **Step 4:** T9 のテスト: 割合付きと割合なしの文の全文 (literal)、1 位の値が数字の欄と同じこと、幅 200 で折り返して全文が出てはみ出さないこと、`−` か `＋` を押すと消えて `自動に戻す` で戻ること
- [ ] **Step 5:** 範囲の下限を `TransposeSemitones::MIN` から取る (推定の結果は変えない)

### Task 8: 測定の記録と文書を、改めた条件に合わせる

- [ ] **Step 1:** `docs/thoughts/2027-01-02-key-difference-measurement.md` に、組ごとのずれ、対象かどうか、改めた条件での合否、数えない組と理由を足し、幅を寄せる推奨が採られなかったと分かるようにする (オーケストレーター)
- [ ] **Step 2:** ADR 0066 の未測定の記述を改める。 測った結果、推定を直していないこと、採らなかった案、限界、割合の求め方と点数の比にしなかった理由、割合の高いほうが正しいとは限らないこと、組 6b のオクターブの経緯を書く。 「まだ呼ばない」「f231 で作る」も今の形にする
- [ ] **Step 3:** tech-spec、test-audio、spec、glossary を、design doc の `### 文書の更新` の f231 の欄のとおりに直す
- [ ] **Step 4:** 最後のコミットの測定の道具で組 1〜5 と 6b を測り直し、出力が記録と同じことを確かめる (オーケストレーター)
