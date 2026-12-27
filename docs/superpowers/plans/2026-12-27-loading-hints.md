# 読み込みの手がかり (f198、#435) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドから音符に分ける操作を始められるようにし、選ぶファイルとドロップしたファイルの扱いを、読み込む前に分かるようにする。

**Architecture:** ①-2 の状態 `CoverVocalStep::NotAnalyzed` に押せるかどうかを持たせ、`GuideOutput` で押下を返して `Session::start_analysis` を呼ぶ。 ファイル選択の題は、役割から決めた文字列を `FileDialog` に渡す。 重ねている間の文は、新しいモジュール `drop_hint.rs` が、最前面の `egui::Area` で描く。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest、rfd 0.18.0

**Spec:** `docs/superpowers/specs/2026-12-27-f198-loading-hints.md` (design doc: `docs/superpowers/specs/2026-12-27-operation-hints-design.md`)

## Global Constraints

- 常に画面に出る説明文は 1 つも足さない
- 文言は次の字のとおり: `音符に分ける`、`歌ってみたボーカルとして読み込みます`、`歌ってみたボーカルのファイルを選ぶ`、`カラオケ音源のファイルを選ぶ`、`音声ファイルを選ぶ`
- 依存ライブラリ、保存形式、ショートカットは変えない。 過去の feature doc は書き換えない
- テストの期待値は literal で書き、本番コードの定数や関数で計算しない。 境界は両側を確かめる
- 識別子は英語、コメントと文書は日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 文の面の色、余白、文字 | 確認のダイアログの枠 (`window_style::dialog_frame`。 `PANEL_BACKGROUND`、余白 24 px、角 24 px、同じ影) を `pub(crate)` にして使う。 後ろは暗くしない。 文字は 14 px (`Body`) の `theme::TEXT`、折り返さない 1 行 |
| 役割を渡す方法 | `FileDialog::pick_audio(&mut self, title: &str)` と `pick_audio_modal(&mut self, parent, title: &str)`。 題は呼ぶ側が `file_dialog::audio_title(role: Option<TrackRole>) -> &'static str` で決める (`None` は再リンク) |
| 定数の置き場所 | 題は `file_dialog.rs` の `audio_title` の中、重ねている間の文は `drop_hint.rs`、ボタンの名前は `guide.rs` |
| 期待値が変わる既存のテスト | `app_tests/guide.rs` の `CoverVocalStep::NotAnalyzed` を直に書く 1395 行、`pick_audio` を実装する `app.rs` の `NoDialog` と `app_tests.rs` の `FakeDialog`、`app_tests/vocal_alignment.rs` の `alignment_band` (未解析では範囲の上端が `音符に分ける` の下になる)、`app_tests/rhea_layout.rs` の `narrowest_scenes`・r15 (場面を足す)。 これ以外の既存のテストの期待値を変える必要が出たら、理由を報告に書く |

## Review Focus

- 解析のキャンセルで未解析に戻ったあと、もう一度押して最後まで解析できること (L1 のテストに含める)
- 2 本目の未解析のボーカルを選んでいるとき、選んでいる方だけが解析されること (L2 のテストに含める)
- 文が出ている間に確認の画面が開いたら、その描画から文が消えること (L11 のテストに含める)
- 最も狭い右ペインで `音符に分ける` が `＋ 追加` と重ならないこと (L3 のテストに含める)
- 重ねたまま外へ出たとき、読み込みが始まらないこと (L8 のテストに含める)

---

### Task 1: 音符に分ける、ファイル選択の題、重ねている間の文

**Files:**
- Create: `crates/vox-app/src/drop_hint.rs`、`crates/vox-app/src/app_tests/loading_hints.rs`
- Modify: `crates/vox-app/src/guide.rs`、`app.rs`、`app/dialogs.rs`、`app/project_flow.rs`、`file_dialog.rs`、`window_style.rs`、`main.rs` (モジュールの宣言)、`app_tests.rs`、上の表の既存のテスト
- Modify: `docs/spec.md`、`docs/glossary.md`

**Interfaces:**
- `CoverVocalStep::NotAnalyzed { can_start: bool }`。 `cover_vocal_step` が `session.can_start_analysis(target)` で決める
- `GuideOutput::notes_analysis_requested: bool`
- `file_dialog::audio_title(role: Option<TrackRole>) -> &'static str`
- `drop_hint::show(ctx: &egui::Context)`。 `hovered_files` が空なら何も描かない
- `VoxApp::accepts_drops(&self) -> bool` = `!self.flow.closing && !self.modal_open()`。 文を出すかどうかを決める。 `run_drop_queue` の、閉じる処理では待ち行列を捨て、モーダルでは止める動きは変えない

**ふるまい:**
- `音符に分ける` は、文と `＋ 追加` の行の下に 6 px (`MANUAL_ITEM_GAP`) 空け、`status_body_ui` と `allocate_status_body` を使って題の左端に置く。 ①-1 の `判定する` と同じ `add_enabled(.., egui::Button::new(..))`。 歌い出しの行はその下になる
- 押せるのは `can_start && load_enabled`。 押されたら `app.rs` が、閉じる処理の最中でなければ `vocal_editor_target(self.selection.track, committed_document())` のトラックに `Session::start_analysis` を呼ぶ (メニューの `ReanalyzeNotes` と同じ)
- 文は `draw` の最後 (`show_dialogs` の後) に、`accepts_drops()` のときだけ描く。 `Order::Tooltip`、`Align2::CENTER_CENTER` の anchor、`interactable(false)`。 `hovered_files` の数や中身は見ない
- `show_dialogs` は `audio_title(Some(role))`、`run_relink` は `audio_title(None)` を渡す

- [ ] **Step 1: スタブを置き、テストを書く** (`app_tests/loading_hints.rs`)。 `FakeDialog` に、`pick_audio` に渡された題を呼ばれた順に残す `audio_titles()` を足す。 テスト名は `l<番号>_...` とし、次を確かめる
  - L1: ボーカルなしで出ない → 読み込んだ直後 (自動の解析なし) で出て `＋ 追加` もある → 解析中は出ず `＋ 追加` はある → `キャンセル` で再び出る → もう一度押して完了すると出ない。 `Fixture::with_gate` を使う
  - L2: 未解析のボーカルが 2 本のとき、下の行を選んで `音符に分ける` を押すと、そのトラックだけが音符を持つ。 同じ音源をメニューの `音符を解析し直す` で解析した結果と、音符の列が等しい
  - L3: 右ペインの幅が既定と最小の 200 px の両方で、ボタンの左端が題の左端と同じ、上端が `＋ 追加` の下端より 6 px 下 (許容は既存の `assert_close`)、右端がガイドの内側。 塗りが橙 `#FF9F45` でない。 `rhea_layout.rs` の最も狭い幅の場面にも、未解析 (`can_start: true`) の場面を足す
  - L4: 保存して音源を消して開き直すと、出ているが無効で、押してもジョブが始まらない。 再リンクすると有効になる
  - L5: 終了の待ちの間は、押してもジョブが始まらず無効である
  - L6・L7: ガイドの ①-1、①-2 の `読み込む…`、`＋ 追加`、「トラック」メニューの 2 項目、オリジナル音源とオリジナルボーカルの項目 (選べるとき。 選べなければ `audio_title` の単体テストで確かめる)、`再リンク` の題が、Global Constraints の字のとおり
  - L8・L9: `RawInput::hovered_files` が 0 個 → 1 個 → 2 個 → 0 個で、文の数が 0 → 1 → 1 → 0。 中心がウィンドウの中心 (許容 1 px)。 `.txt` のパスとフォルダでも 1 つ。 外へ出たとき (ドロップなしで空) はジョブが始まらない
  - L10: 文が出る前と後で、文のほかの部品 (役割、名前、矩形) が同じ。 重ねた後に離したファイルが歌ってみたボーカルになる。 文の真下のボタンや行が押せる (入力を受けない)
  - L11: 確認の画面、復旧の提案、終了の待ちの間は 0。 確認の画面を `キャンセル` で閉じると 1。 「エラー」、書き出しの設定、「テンポと拍子」のウィンドウの間は 1
- [ ] **Step 2: RED を確かめる** `cargo test -p vox-app loading_hints`。 アサーションで落ちること
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN を確かめる** 同じコマンドと、`cargo test -p vox-app` がすべて通ること
- [ ] **Step 5: 文書を直す**
  - `docs/spec.md` のドロップの項: 重ねている間は画面の中央に `歌ってみたボーカルとして読み込みます` を出すこと、数・形式・フォルダかどうかを見ないこと、離しても読み込まれないとき (閉じる処理の最中とモーダルの間) は出さないこと
  - `docs/spec.md` の音声ファイルの読み込みの項: ファイル選択の題 (feature doc の表)
  - `docs/spec.md` の ① の手順 2 の項: 未解析のときの `音符に分ける`、「解析」>「音符を解析し直す」と同じ操作であること、音源が見つからないか読み込めないときと閉じる処理の最中は押せないこと
  - `docs/glossary.md`: `音符に分ける` (`CoverVocalStep::NotAnalyzed`、`notes_analysis_requested`) と、重ねている間の文 (`drop_hint::show`)。 今ある ①-1・①-3 と `GuideOutput` の説明も合わせる
- [ ] **Step 6: 検査** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 7: コミット** 種別は `feat`。 要約の例: `ガイドから音符に分けられるようにし、読み込むファイルの扱いを先に示す (#435)`
