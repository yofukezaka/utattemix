# キーと auto の層 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `Layered<T>` に `auto` の層を加え、キーの型・補正の記録・`SetKey`・ツールバーのキーの選択・保存形式の版 5 を加える (Issue #115、f060)。

**Architecture:** vox-model に型を加え (Task 1)、vox-core にコマンドを加え (Task 2)、vox-io の保存形式を版 5 にし (Task 3)、vox-app のツールバーで選べるようにして文書を改める (Task 4)。 補正の計算と `center.auto` を書くコマンドは作らない (f061)。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest、serde_json

**Spec:**
- feature doc (正本): `docs/superpowers/specs/2026-12-12-f060-key-and-auto-layer.md`
- design doc: `docs/superpowers/specs/2026-12-12-phase2-auto-pitch-correction-design.md`
- Issue #115 (受け入れ条件 KA1〜KA12)

## Global Constraints

- 有効値は `manual` → `auto` → `base` の順。 値を持つ `auto` は `Note::center` だけ。 `modulation_scale`・`drift_scale`・`gain_db` の `auto` は常に `None`。
- `Note::has_manual_edit` は `auto` を見ない (f051 の条件のまま)。
- キーの名前は「主音の名前 + 半角の空白 + `major` か `minor`」。 主音の名前は次の表のとおりで、変えない。

| 主音の番号 | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 長調 | C | Db | D | Eb | E | F | F# | G | Ab | A | Bb | B |
| 短調 | C | C# | D | Eb | E | F | F# | G | G# | A | Bb | B |

- 24 種の並びは、長調を主音の番号の順 (`C major`〜`B major`)、続けて短調を主音の番号の順 (`C minor`〜`B minor`) とする。
- 「キーなし」の表示の文字は `キーなし`。 読み上げの名前は `キー`。
- 保存形式の版は 5。 新しいキーは `key` (`null` か `{"tonic": 0..=11 の整数, "mode": "major"|"minor"}`) と `auto_pitch` (`null` か `{"key": <key と同じ形>, "reanalyzed": <真偽値>}`)。 欠けたキーは不正 (`#[serde(default)]` は使わない。 ADR 0012)。 未知のキーは無視する。
- `center.auto` は `null` か、有限で `center.base − 1200` 以上 `center.base + 1200` 以下の数値。
- `auto` がすべて `None` のドキュメントの再生の出力は、ビット単位で変えない (原則 2)。
- キーの自動判定はしない。 読み込みと解析の完了でキーを変えない。
- テストの期待値は literal で書く。 境界は両側を確かめる。 識別子は英語、コメントとテストのメッセージは日本語。

## 決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **型と置き場所:** `crates/vox-model/src/key.rs` を新設し、`KeyMode`・`MusicalKey` を置く。 `crates/vox-model/src/auto_pitch.rs` を新設し、`AutoPitchRecord` を置く。 どちらも `lib.rs` から再エクスポートする。
   - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum KeyMode { Major, Minor }`
   - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub struct MusicalKey { tonic: u8, mode: KeyMode }` (フィールドは private)
     - `pub fn new(tonic: u8, mode: KeyMode) -> Option<MusicalKey>`: `tonic > 11` なら `None`。
     - `pub fn tonic(self) -> u8`、`pub fn mode(self) -> KeyMode`
     - `pub fn name(self) -> &'static str`: 24 個の文字列の表から返す。
     - `pub const ALL: [MusicalKey; 24]`: 「Global Constraints」の並び (定数で書けなければ `pub fn all() -> [MusicalKey; 24]`)。
   - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct AutoPitchRecord { pub key: Option<MusicalKey>, pub reanalyzed: bool }`
2. **Document の組み立て:** `Document::from_parts` は変えない (呼び出し側が多いため)。 新しいフィールド `key: Option<MusicalKey>` と `auto_pitch: Option<AutoPitchRecord>` を private で加え、次を足す。 `new()` と `from_parts` は、どちらも `None` で作る。
   - `pub fn key(&self) -> Option<MusicalKey>`、`pub fn auto_pitch(&self) -> Option<AutoPitchRecord>`
   - `pub fn with_key(&self, key: Option<MusicalKey>) -> Document`、`pub fn with_auto_pitch(&self, record: Option<AutoPitchRecord>) -> Document`: トラックの `Arc` をすべて共有する。
   - 既存の `with_track_*` は、キーと補正の記録を引き継ぐ。
3. **ツールバーの部品:** 今の `egui::ComboBox::from_id_salt("key_select")` を有効にし、`show_ui` の中で `selectable_label` を 25 個並べる (`audio_settings_window.rs` と同じ流儀)。
   - `ToolbarState` に `key: Option<MusicalKey>` を、`ToolbarCommand` に `SetKey(Option<MusicalKey>)` を足す。
   - アプリの `run_toolbar_command` で、`SetKey` のときは `self.commit_pending_input()` を呼んでから `self.session.apply(Command::SetKey { key })` を呼ぶ。
   - 幅は、25 個の名前を、ボタンのフォントで `layout_no_wrap` して測った最大の幅に、ComboBox の矢印 (`spacing.icon_width`) と `spacing.icon_spacing` と、ボタンの左右の余白 (`spacing.button_padding.x × 2`) を足した値とする。 固定の数値は書かない。
4. **版 5 の移行と検査:**
   - 移行関数は `crates/vox-io/src/project.rs` の `migrate_project_v4_to_v5` と `migrate_history_v4_to_v5` とし、`Migrations::default()` の 2 つの Vec の末尾に足す。
   - project は `document.key = null`、`document.auto_pitch = null`。 history は `versions[]` の各要素に `key = null`、`auto_pitch = null`。
   - DTO (`project_format.rs`): `DocumentJson` と `VersionJson` に `key: Option<KeyJson>`・`auto_pitch: Option<AutoPitchJson>` を `required_option` で足す。
     - `KeyJson { tonic: u8, mode: KeyModeJson }`。 `KeyModeJson` は `#[serde(rename_all = "lowercase")]` の enum。
     - `AutoPitchJson { key: Option<KeyJson> (required_option), reanalyzed: bool }`
     - `LayerJson.auto` を `Option<f64>` (`required_option`) に替える。
   - 検査の順は、serde の型の検査 → `tonic ≤ 11` → `note_from_json` で `center.auto` の範囲と、`center` 以外の `auto` が `None` であること。 どれも、`project.json` では「開けない」、`history.bin` では「編集履歴を読み込めなかった」に至る (今のエラーの経路をそのまま使う)。
   - `center` 以外の層の JSON の形 (`"auto": null`) は今のままなので、history のトラックのハッシュは変わらない。
5. **確かめる手段:** すべて `cargo test`。 テストの置き場所は各タスクに書く。 KA12 は Task 4 の grep と目視で確かめる。

## Review Focus

1. **Undo の範囲:** キーを選んでも、音符・選択・再生位置は変わらない。 Undo では、キーだけが戻る (Task 2・Task 4 のテスト)。
2. **入力中の欄:** インスペクターの欄に入力したままキーを選ぶと、欄の値が先に確定し、そのあとにキーが変わる。 Undo の 2 回で、両方が戻る (Task 4)。
3. **トランザクションの途中:** スライダーをドラッグしている途中 (トランザクション中) にキーを選んでも、パニックしない。 キーの変更は失われない (Task 2: `setting_target` が `None` であることと、`Session::apply` がトランザクション中に保留する今の振る舞いをテストで確かめる)。
4. **古い版のファイル:** 版 1〜4 のプロジェクトと、その自動保存からの復旧で、編集履歴の版の数が変わらない (Task 3)。
5. **一覧の長さ:** 25 項目の一覧が画面の下にはみ出さずに開き、最後の `B minor` を選べる (Task 4。 一覧の高さが足りなければスクロールで届くこと)。

---

### Task 1: vox-model の auto の層・キーの型・補正の記録

**Files:**
- Create: `crates/vox-model/src/key.rs`、`crates/vox-model/src/auto_pitch.rs`
- Modify: `crates/vox-model/src/analysis.rs` (`Layered`、`Note` の不変条件の doc)、`crates/vox-model/src/document.rs`、`crates/vox-model/src/lib.rs`
- Modify: `crates/vox-core/src/analysis_result.rs` (`notes_from_output` の 4 箇所に `auto: None`)、`crates/vox-io/src/project_format.rs` の `Layered { … }` の 3 箇所 (この Task では `auto: None` を足すだけ。 読み書きは Task 3)
- Modify: ワークスペースのテストと fixtures の `Layered { … }` のリテラル (約 80 箇所) に `auto: None` を足す。 期待値は変えない。

**Interfaces:**
- Produces: 決めたこと 1・2 の型と関数。 `Layered<T> { pub base: T, pub auto: Option<T>, pub manual: Option<T> }`、`effective()` は `self.manual.or(self.auto).unwrap_or(self.base)`。

- [ ] **Step 1: 失敗するテストを書く** (vox-model の tests)
  - KA1 `layered_effective_prefers_manual_then_auto_then_base`: `manual`・`auto` の有無の 4 通りで、`base 100.0` / `auto Some(200.0)` / `manual Some(300.0)` から 100.0・200.0・300.0・300.0 を返す。
  - KA2 `auto_alone_is_not_a_manual_edit`: `center.auto = Some(50.0)` だけを持つ音符の `has_manual_edit()` が false。 そこに `center.manual = Some(0.0)`、または `muted = true` を加えると true。
  - `musical_key_new_rejects_tonic_above_11`: `new(0, Major)` と `new(11, Minor)` は `Some`。 `new(12, Major)` は `None`。
  - `musical_key_names_match_the_table`: 24 個すべての `name()` を、表の literal と比べる (例: `new(1, Major)` → `"Db major"`、`new(1, Minor)` → `"C# minor"`、`new(8, Major)` → `"Ab major"`、`new(8, Minor)` → `"G# minor"`)。
  - `musical_key_all_is_majors_then_minors`: `ALL[0]` = C major、`ALL[11]` = B major、`ALL[12]` = C minor、`ALL[23]` = B minor。 24 個がすべて異なる。
  - `document_key_and_auto_pitch_default_to_none`: `Document::new()` と `from_parts` の両方で、`key()` と `auto_pitch()` が `None`。
  - `with_key_shares_tracks_and_keeps_auto_pitch`: `with_key(Some(A minor))` の後で、すべてのトラックが `Arc::ptr_eq` で同じ。 `auto_pitch` が変わらない。 `with_auto_pitch` についても同様に確かめる。 `with_track_added` / `with_track_replaced` の後も、キーと補正の記録が引き継がれる。
  - vox-core `analysis_result.rs` の tests: KA2 の後半。 `notes_from_output` の音符の 4 つの層の `auto` が、すべて `None`。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-model` (コンパイルエラーで落ちる)。
- [ ] **Step 3: 実装する** — 決めたこと 1・2。 `Note` の doc に「`center.auto` は値を持つなら有限。 ほかの層の `auto` は常に `None`」を書く。
- [ ] **Step 4: リテラルを直す** — `cargo build --workspace --all-targets` が通るまで、`auto: None` を足す。 期待値は変えない。
- [ ] **Step 5: 確かめる** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` で FAILED が 0 (KA3: 既存のテストが、期待値を変えずに通る)。
- [ ] **Step 6: コミットする** — `feat: Layered に auto の層とキーの型を加える (f060)`

### Task 2: vox-core の SetKey

**Files:**
- Modify: `crates/vox-core/src/command.rs` (`Command::SetKey`、`setting_target`、`apply_to`) とその tests

**Interfaces:**
- Consumes: Task 1 の `MusicalKey`、`Document::key`、`Document::with_key`
- Produces: `Command::SetKey { key: Option<MusicalKey> }`。 `setting_target` は `None` を返す (トランザクションの `update_transaction` は受けない)。 `apply_to` は、`doc.key() == key` なら `None`、そうでなければ `Some(doc.with_key(key))` を返す。

- [ ] **Step 1: 失敗するテストを書く** (KA4。 `command.rs` の tests と、Session を使うテストは vox-core の既存の session のテストのファイル)
  - `set_key_changes_only_the_key`: キーなしから `Some(A minor)` にする。 音符を持つトラックの `Arc` がすべて同じで、`auto_pitch` も同じ。
  - `set_key_to_the_same_key_is_none`: `None → None` と `A minor → A minor` は `None` を返す。
  - `set_key_is_one_undo_step`: `Session::apply(SetKey)` が true を返し、履歴が 1 段増える。 Undo で前のキーに、Redo で後のキーに戻る。 同じキーの `apply` は false を返し、履歴は増えない。
  - `set_key_is_not_a_setting_target`: `setting_target()` が `None`。
  - Review Focus 3 `set_key_during_a_transaction_is_applied_after_commit`: `begin_transaction` の後に `apply(SetKey)` を呼ぶ。 commit の後、キーが変わっていて、Undo でキーだけが戻る。 先に今の `Session::apply` のトランザクション中の振る舞い (保留して commit の後に流す) を読み、その振る舞いを確かめるテストにすること。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-core set_key`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 確かめる** — fmt・clippy・`cargo test --workspace` で FAILED が 0。
- [ ] **Step 5: コミットする** — `feat: キーを変えるコマンドを加える (f060)`

### Task 3: vox-io の保存形式の版 5

**Files:**
- Modify: `crates/vox-io/src/project.rs` (移行関数・`Migrations::default`・doc の版の番号)、`crates/vox-io/src/project_format.rs` (DTO・変換・検査)
- Modify (テスト): `crates/vox-io/src/project_tests.rs`、`crates/vox-core/src/{autosave_tests,project_tests,recovery_tests,pitch_marks_tests}.rs`、`crates/vox-app/src/app_tests/project.rs` の、保存した版の番号 4 と golden の文字列

**Interfaces:**
- Consumes: Task 1 の型と `Document::with_key` / `with_auto_pitch` / `key` / `auto_pitch`、`Layered.auto`

- [ ] **Step 1: 失敗するテストを書く** (vox-io の `project_tests.rs`。 KA8 の自動保存と復旧は vox-core の `recovery_tests.rs`)
  - KA8 `v5_round_trips_key_auto_pitch_and_center_auto`: 次の組を持つドキュメントを保存して開くと、同じ値になる。 編集履歴のすべての版でも同じになる。 保存した `project.json` の `schema_version` と `history.bin` のヘッダーが 5 である。
    - キー: なし、`C major` (主音 0)、`B minor` (主音 11)
    - 補正の記録: なし、`{key: Some(C major), reanalyzed: false}`、`{key: None, reanalyzed: true}`
    - `center.auto`: なし、`Some(base + 1200.0)`
  - KA8 (vox-core) `recovery_restores_key_auto_pitch_and_center_auto`: 自動保存から復旧しても、同じ値になる。
  - KA9 `v1_to_v4_projects_migrate_to_v5`: 版 4・3・2・1 のプロジェクトを開ける。 キーなし、補正の記録なし、すべての `auto` が `None` になる。 編集履歴の版の数が変わらない。 自動保存からの復旧でも、版 4 と版 1 の 2 つで同じことを確かめる。
  - KA10 `v5_rejects_invalid_key_and_auto`: 次のそれぞれで `project.json` が「開けない」(`OpenError::CannotOpen`) になる。
    - `key` が欠けている。 `auto_pitch` が欠けている。
    - `key.tonic` が 12・-1・1.5。 `mode` が `"dorian"`。
    - `auto_pitch` の `key` が欠けている。 `auto_pitch.key.tonic` が 12・-1。 `auto_pitch.key.mode` が `"dorian"`。
    - `reanalyzed` が欠けている。 `reanalyzed` が `"yes"`。
    - `center.auto` が `"x"`。 `center.auto` が `base + 1200.000001` と `base − 1200.000001`。
    - `modulation_scale.auto` が `1.0`。
    - 次は開ける: `tonic` が 0 と 11 (`key` と `auto_pitch.key` の両方)、`center.auto` が `base + 1200` と `base − 1200` ちょうど。
    - `history.bin` の版の中に同じ不正を置くと、「編集履歴を読み込めなかった」(今の f051 のテストと同じ確かめ方) になる。 `key.tonic` 12、`auto_pitch` が欠けている、`center.auto` が範囲の外、の 3 つで確かめる。
  - KA11 `v6_is_newer_version`: `project.json` の版が 6 なら `NewerVersion`。 `project.json` が版 5 で `history.bin` のヘッダーが 6 なら `NewerVersion`。 版 5 は開ける。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-io v5_`
- [ ] **Step 3: 実装する** — 決めたこと 4。
- [ ] **Step 4: 意図した変更のテストを直す** — 保存した版の番号 4 を 5 に、golden の `document` / `versions[]` に `"key": null, "auto_pitch": null` を足す。 `auto` が `null` でないと不正とする今のテストは、版 5 の規則 (`center` 以外の `auto`、または `center.auto` の範囲の外) に改める。 ヘッダーの版 4 を書く 2 件 (`s8_…`、`s28c_j_…`) は、意図に合わせて 6 にする。 直したテストの名前と直し方を、報告に表で書く。 版 1〜3 の入力データは変えない。
- [ ] **Step 5: 確かめる** — fmt・clippy・`cargo test --workspace` で FAILED が 0。
- [ ] **Step 6: コミットする** — `feat: 保存形式を版 5 にしてキーと補正の記録を保存する (f060)`

### Task 4: ツールバーのキーの選択と文書

**Files:**
- Modify: `crates/vox-app/src/toolbar.rs`、`crates/vox-app/src/app.rs` (`toolbar_state`、`run_toolbar_command`)、`crates/vox-app/src/app/menu.rs` (`ToolbarCommand` の match が網羅的なら追従)
- Modify (テスト): `crates/vox-app/src/app_tests/toolbar.rs` (`b1_…`・`b5_…` のキーの部分)。 新しいテストは `crates/vox-app/src/app_tests/key_select.rs` (`app_tests` の mod に足す)
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`。 Create: `docs/adr/0038-auto-layer-key-and-schema-v5.md`

**Interfaces:**
- Consumes: Task 1 の `MusicalKey::ALL` / `name`、Task 2 の `Command::SetKey`

- [ ] **Step 1: 失敗するテストを書く** (`app_tests/key_select.rs`)
  - KA5 `k1_key_select_is_enabled_and_shows_no_key`: 起動時と、新規プロジェクトの後に、読み上げの名前 `キー` の ComboBox が有効で、値が `キーなし`。
  - KA5 `k2_list_has_25_items_in_order`: 押すと一覧が開く。 項目の文字が、上から `キーなし`、`C major`、`Db major`、…、`B major`、`C minor`、`C# minor`、…、`B minor` の 25 個で、literal の配列と一致する (1 番目・13 番目 `B major`・14 番目 `C minor`・25 番目)。 黒鍵の名前 (長調 `Db`・`Eb`・`F#`・`Ab`・`Bb`、短調 `C#`・`Eb`・`F#`・`G#`・`Bb`) も、この配列の比較で確かめる。
  - KA6 `k3_choosing_a_minor_sets_the_key_and_undo_restores`: `A minor` を選ぶと、表示が `A minor` になり、`session.document().key()` が主音 9・短調になる。 Undo で `キーなし` に戻り、Redo で `A minor` に戻る。 `キーなし` を選ぶと `None` になる。
  - KA6 `k4_opening_a_project_shows_its_key`: キーを `Bb minor` にして保存し、新規の後に開くと、表示が `Bb minor`。
  - KA6 `k5_longest_name_is_not_truncated`: 名前の中で最も幅の広いもの (25 個をフォントで測って選ぶ) を選んだとき、ComboBox の幅が、その名前の文字の幅 + 矢印の幅以上である。 `キーなし` でも同じ。
  - KA7 `k6_loading_and_analysis_keep_the_key`: キーなしのまま、カラオケ音源と歌ってみたボーカルを読み込み、解析を完了させても、キーなしのまま。 `C major` を選んでから同じことをしても、`C major` のまま。 解析を完了させる方法は、今の app_tests の解析のテスト (f051 など) の補助を使う。
  - Review Focus 2 `k7_pending_input_is_committed_before_the_key`: インスペクターの欄に入力したまま (確定前) キーを選ぶと、欄の値とキーの両方が反映される。 Undo の 1 回目でキーが戻り、2 回目で欄の値が戻る。
  - Review Focus 5 `k8_last_item_is_reachable`: 一覧を開いて、`B minor` を選べる (ウィンドウの既定の大きさで)。
- [ ] **Step 2: 落ちることを確かめる** — `cargo test -p vox-app key_select`
- [ ] **Step 3: 実装する** — 決めたこと 3。 表示の文字は、`ToolbarState.key` から作る (`None` → `キーなし`、`Some(k)` → `k.name()`)。 `toolbar_state()` は、`self.session.document().key()` を読む。
- [ ] **Step 4: 意図した変更のテストを直す** — `toolbar.rs` の `b1_…`・`b5_…` は、キーの部分だけを、有効で値が `キーなし` の ComboBox に改める。 ほかの部分 (`—` の数・並び) は、キーの分の数を除いて変えない。
- [ ] **Step 5: 文書を直す** — feature doc の `### 文書` のとおりに直す。 ADR 0038 は、`docs/adr/README.md` のテンプレートで書く。 書くこと: `- 対象クレート: なし`。 決定 (auto の層を `center` だけで使い始めること、キーと補正の記録を `Document` に持つこと、保存形式を版 5 にすること)。 理由 (design doc の `## 検討した代替案`)。 ADR 0021・0027 の「`auto` は常に `null`」からの変更。 ADR の README に一覧があれば、そこにも足す。
- [ ] **Step 6: 確かめる**
  - fmt・clippy・`cargo test --workspace` で FAILED が 0。
  - `pwsh scripts/check-adr.ps1` が True。
  - `grep -n "round 3 で加える" docs/tech-spec.md` の出力が空。
- [ ] **Step 7: コミットする** — コードは `feat: ツールバーでキーを選べるようにする (f060)`、文書は `docs: …` で分けてよい。
