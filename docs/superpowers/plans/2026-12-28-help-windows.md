# 使い方、ショートカット一覧、バージョン情報 (f152、#282) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「ヘルプ」メニューの「使い方」「ショートカット一覧」「バージョン情報」を、アプリの中のモーダルでないウィンドウで開けるようにする。

**Architecture:** 3 つのウィンドウは、開閉と枠とスクロールを持つ共通の部品 `HelpFrame` を使い、中身だけを別々のファイルに置く。 使い方の文は見出し・段落・箇条書きの列として、キーの一覧は `ShortcutTable::ROWS` から作る。 リンク、コピー、Windows の版は `OsFeatures` に加え、テストは偽の実装に差し替える。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest、windows-sys 0.61.2

**Spec:** `docs/superpowers/specs/2026-12-22-f152-help-windows.md` (design doc: `docs/superpowers/specs/2026-12-22-phase3-export-help-design.md`)。 文言、表、検証項目 H1〜H10 は feature doc を正とし、本計画には書き写さない。 各タスクの実装者は、割り当てた節を読んでから始める。

## Global Constraints

- 文言は feature doc の字のとおり (空白、全角の括弧とコロンを含む)。 テストの期待値は literal で書き、本番コードの定数や関数を参照しない。 境界のある振る舞いは両側の値で確かめる
- feature doc が決めた文のほかに、いつも画面に出る説明文を足さない。 ホバーの文を足すときは最後に句点を付けない (この Issue では足す予定はない)
- 画面のテストは書体の幅に頼らない。 CI は Yu Gothic、手元は Noto Sans JP。 折り返しの行数や文の幅を literal で期待しない
- 再生、編集、ショートカット、メニューの表記、保存形式を変えない。 開いているかどうかは保存しない
- 見た目は `docs/design-system.md` に従う。 ウィンドウは `theme::show_window` で出す。 新しい色を足さない
- テストで、本物のエクスプローラー、ブラウザー、クリップボードに触れない
- 新しいクレートを加えない。 `.github/workflows/` は変えない
- 「ライセンス表記」のウィンドウの動きは変えない
- 識別子は英語、コメントと文書は日本語。 変えた関数とモジュールのコメントも今の動きに合わせる。 コミットメッセージは `<種別>: <要約>` で要約は日本語
- タスクは順番に行う (同じファイルを変えるため、並列にしない)

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| ウィンドウの大きさ | 「使い方」と「ショートカット一覧」は「ライセンス表記」と同じで、本文の幅 640 px、文を折り返す幅 628 px (浮いて重なるスクロールバーの分を除く)、本文の高さ 480 px まで。 「バージョン情報」は本文の幅 420 px で、高さは中身による。 位置は 3 つとも画面の中央 (design-system.md の「別ウィンドウ」) |
| 使い方の文の持ち方 | コードの中。 `usage_text.rs` の `USAGE: &[UsageBlock]` (`Heading`・`Paragraph`・`Item`)。 解釈する処理が要らず、項目の名前の突き合わせも同じ型で書ける |
| 見出しの見た目 | 16 px の `theme::TEXT`。 本文と表は 14 px。 箇条書きは `・` を幅 16 px の列に置き、文を字下げして折り返す |
| キーの表の行 | `ShortcutTable::ROWS` の 1 行を 1 行に出す (20 行)。 `やり直す` は Ctrl+Y と Ctrl+Shift+Z の 2 行が続く。 H4 の「すべての行が 1 回ずつ」に合わせる |
| windows-sys の機能フラグ | 今の 3 つに、`Win32_System_DataExchange`、`Win32_System_Memory`、`Win32_System_Ole`、`Win32_System_SystemInformation`、`Wdk_System_SystemServices` を加える |
| クリップボードのやり直し | `OpenClipboard` を最大 10 回、間に 10 ms 待つ (画面が止まるのは最大 90 ms)。 開けた後の失敗はやり直さない |
| 改行 | 画面の 2 行は `\n` で持ち、`copy_text` が `\r\n` にして渡す (`CF_UNICODETEXT` の決まり) |
| H3 の確かめ方 | 自動。 使い方の文から `「」` の中をすべて取り出し、literal の一覧と一致すること、一覧の 1 つずつが実際の画面かメニューにあることをテストする |
| H5 の確かめ方 | 行が出ることは自動。 動きは、マウス操作の行ごとに、それを確かめている既存のテストを挙げ、ないものだけテストを足す。 対応の表は Task 3 の報告に書き、PR に載せる。 実機でもユーザーに見てもらう |
| H9 の確かめ方 | 実機。 コピーは、オーケストレーターが利用者のクリップボードと別のウィンドウステーションの中で本番の `copy_text` を動かして先に確かめる (コミットしない)。 リンクと貼り付けはユーザーに見てもらう |
| テストの置き場所 | 純粋な関数は各ファイルの単体テスト。 画面は `app_tests/` の `version_window.rs`・`shortcut_window.rs`・`usage_window.rs`。 本物の OS の口は `os_features.rs` の単体テスト (断る場合と、版の取得だけ) |

## Review Focus

- 低いウィンドウ (800×300) と拡大率 1.25・1.5・2.0 でも、使い方の最後の段落までスクロールでき、文が右で切れないこと (Task 4)
- ほかのウィンドウの後ろに隠れているときに同じ項目を選ぶと、前に出ること (Task 2)
- ウィンドウの上でホイールを回しても、後ろのタイムラインとボーカル編集が動かないこと (Task 4)
- `コピー` か `GitHub を開く` を押した直後 (ボタンにフォーカスがある) に Space を押すと、ボタンをもう一度押さずに再生すること (Task 2)
- コピーの結果の文が出たまま閉じて開き直すと、文が消えていること (Task 2)

---

### Task 1: OS の機能の口

**Files:**
- Modify: `crates/vox-app/src/os_features.rs`、`crates/vox-app/Cargo.toml` (機能フラグと、その用途のコメント)、`crates/vox-app/src/app_tests/export.rs` (`FakeOs`)
- Modify: `docs/adr/0016-app-windows-sys.md`、`docs/tech-stack.md` (windows-sys の行)

**Spec の節:** f152 の `### OS の機能の口`、`### バージョン情報`、design doc の `### OS の機能`。 検証項目 H9 の土台、H10 の一部。

**Interfaces:**
- Produces (`os_features.rs`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct WindowsVersion { pub major: u32, pub minor: u32, pub build: u32 }`
  - `OsFeatures` に `fn open_link(&self, url: &str) -> bool`、`fn copy_text(&self, text: &str) -> bool`、`fn windows_version(&self) -> Option<WindowsVersion>`
- `FakeOs` を `app_tests.rs` の共通の部品に移し、`opened` に加えて、開いたリンクの列、コピーした文の列、返す版 (`Option<WindowsVersion>`、既定は 10.0.26100)、リンクとコピーを失敗させる印を持たせる。 Task 2〜4 が使う

- [ ] **Step 1: 失敗するテストを書く** (`os_features.rs` の単体テスト)
  - `the_system_refuses_a_link_that_is_not_https`: `http://example.com`、`file:///C:/Windows`、`C:\\Windows\\notepad.exe`、空の文字列のどれでも `SystemOsFeatures.open_link` が `false`。 OS は呼ばない。 `https://` のリンクを開くテストは書かない (ブラウザーが開くため)
  - `the_system_reports_a_windows_version`: `windows_version()` が `Some` で、`major == 10` かつ `build >= 10240`
  - `clipboard_units_use_crlf_and_end_with_a_zero`: `"a\nあ"` が `[0x61, 0x0D, 0x0A, 0x3042, 0]`、`"a\r\nb"` が `[0x61, 0x0D, 0x0A, 0x62, 0]`
  - `retry_stops_at_the_first_success_and_at_the_limit`: 3 回目で成功すると 3 回呼んで待ちは 2 回。 成功しないと 10 回呼んで待ちは 9 回で `false`
- [ ] **Step 2: スタブを置いて RED を確かめる** `cargo test -p vox-app os_features`
- [ ] **Step 3: 実装する**
  - `open_link`: `https://` で始まらなければ断る。 `ShellExecuteW` の動詞は `open`。 `open_folder` と共通の呼び出しは 1 つの関数にまとめる
  - `copy_text`: `fn clipboard_units(text: &str) -> Vec<u16>` と `fn retry(attempts: u32, wait: impl FnMut(), attempt: impl FnMut() -> bool) -> bool` を使う。 開いたクリップボードは、途中で失敗しても必ず `CloseClipboard` する。 `SetClipboardData` が成功したらメモリーは OS のもので、失敗したら `GlobalFree` する。 `EmptyClipboard` は、メモリーの用意ができてから呼ぶ (用意の失敗で利用者のクリップボードを消さない)
  - `windows_version`: `RtlGetVersion`。 `dwOSVersionInfoSize` を入れて呼び、戻り値が 0 でなければ `None`
  - `unsafe` のブロックごとに `SAFETY:` のコメントを書く
- [ ] **Step 4: GREEN** `cargo test -p vox-app os_features`、`cargo test -p vox-app export`
- [ ] **Step 5: ADR 0016 と tech-stack.md を直す。** 改訂の行 (2026-12-28、#282)、題、使った API (確認したファイルのパスつき)、機能フラグ、`unsafe` の箇所、撤退の方法、決定を今の実装に合わせる
- [ ] **Step 6: コミット** `feat: リンクを開く、文をコピーする、Windows の版を得る口を加える`

### Task 2: 共通の枠と「バージョン情報」

**Files:**
- Create: `crates/vox-app/src/help_frame.rs`、`crates/vox-app/src/version_window.rs`、`crates/vox-app/src/app_tests/version_window.rs`
- Modify: `main.rs`、`app.rs`、`app/menu.rs`、`app/dialogs.rs`、`app_tests.rs`、`app_tests/menu.rs`、`app_tests/disabled_reasons_rest.rs`、`app_tests/rhea_windows.rs` (`WINDOWS` に加える)、`app_tests/fonts_layout.rs` (`check_windows` に加える)

**Spec の節:** `### 共通`、`### バージョン情報`、`### 以前の feature からの意図した変更`。 検証項目 H1 (バージョン情報の分)、H6、H7、H8。

**Interfaces:**
- Consumes: Task 1 の `OsFeatures`、`WindowsVersion`、`FakeOs`
- Produces:
  - `help_frame.rs`: `pub struct HelpFrame` (題と開閉)。 `pub const fn new(title: &'static str) -> Self`、`pub fn open(&mut self, ctx: &egui::Context)` (開いていれば前に出す。 `TempoWindow::open` と同じやり方)、`pub fn is_open(&self) -> bool`、`pub fn show(&mut self, ctx: &egui::Context, body_width: f32, add: impl FnOnce(&mut egui::Ui))` (中央、大きさの変更と折りたたみなし)。 スクロールする 2 つのための `pub fn show_scrolling(&mut self, ctx, add)` (幅 640、折り返し 628、高さ 480 まで)。 ウィンドウの ID は題から作る
  - `version_window.rs`: `pub struct VersionWindow`、`pub fn open(&mut self, ctx, os: &dyn OsFeatures)`、`pub fn show(&mut self, ctx, os: &dyn OsFeatures)`、`const REPOSITORY_URL: &str = "https://github.com/yofukezaka/utattemix"` (コードの中でここだけ)、`fn support_info(version: &str, windows: Option<WindowsVersion>) -> String`

- [ ] **Step 1: 失敗するテストを書く**
  - 単体 `support_info`: 版 `0.1.0` で、`(10, 0, 22000)` → `Utattemix 0.1.0\nWindows 11 (10.0.22000)`、`(10, 0, 21999)` → `Utattemix 0.1.0\nWindows 10 (10.0.21999)`、`None` → `Utattemix 0.1.0\nWindows (版を取得できませんでした)`
  - 画面 H6: 名前、`バージョン 0.1.0` に当たる文 (期待の版は、ルートの `Cargo.toml` をテストで読んで得る)、`MIT ライセンス`、GitHub の場所が出る。 開いただけではリンクもコピーも呼ばない。 `GitHub を開く` で `https://github.com/yofukezaka/utattemix` を 1 回渡す。 失敗させると決めた文が出て、成功する状態で押し直すと消える
  - 画面 H7: 案内の文と 2 行が出る。 `コピー` で、画面に出ている 2 行と同じ文字列を 1 回渡し、`コピーしました` が出る。 失敗させると決めた文に替わる。 名前を付けて保存したプロジェクトを開いていても、コピーした文は 2 行の literal と完全に一致する
  - 結果の文は、描画を進めても残り、閉じて開き直すと消える
  - 画面 H1: メニューから開く。 もう一度選んでも 1 つ。 「ライセンス表記」を後から開いて重ねた後に選び直すと前に出る。 新規・開くの後も残る。 `コピー` を押した直後の Space で再生が始まり、コピーは 1 回のまま
- [ ] **Step 2: RED** `cargo test -p vox-app version`
- [ ] **Step 3: 実装する。** 並びは feature doc の表の順。 結果の文は、押したボタンの右か下に置く。 版は開いたときに 1 度だけ得る。 メニューの `バージョン情報` を有効にし、`m2_help_menu_items`、`DISABLED_ITEMS`、`h8_the_unavailable_help_items_give_no_reason` を合わせる
- [ ] **Step 4: GREEN** `cargo test -p vox-app`
- [ ] **Step 5: コミット** `feat: バージョン情報の画面を加える`

### Task 3: 「ショートカット一覧」

**Files:**
- Create: `crates/vox-app/src/shortcut_window.rs`、`crates/vox-app/src/app_tests/shortcut_window.rs`
- Modify: `shortcut_table.rs`、`main.rs`、`app.rs`、`app/menu.rs`、`app/dialogs.rs`、`app_tests.rs`、`app_tests/menu.rs`、`app_tests/disabled_reasons_rest.rs`、`app_tests/rhea_windows.rs`、`app_tests/fonts_layout.rs`

**Spec の節:** `### ショートカット一覧`。 検証項目 H1 (この画面の分)、H4、H5。

**Interfaces:**
- Consumes: Task 2 の `HelpFrame::{new, open, show_scrolling}`
- Produces: `ShortcutAction::description(self) -> &'static str` (`_` を使わない `match`。 種類を足すとビルドが失敗する)、`Shortcut::key_text(&self) -> String` (一覧の表記)、`ShortcutWindow::{open, show}`

- [ ] **Step 1: 失敗するテストを書く**
  - 単体: `ROWS` の 20 行の (場面, 表記, 説明) が、feature doc の表を literal で写した 20 行と順番も含めて一致する。 同じ操作の行が続いている。 `menu_text` の値は変わらない (`RaisePitch` が `Up`、`ClearNoteSelection` が `Escape`)
  - 画面 H4: 見出し `どの画面でも`、`ボーカル編集で`、`マウスの操作` がこの順に出る。 20 行のキーと説明が、同じ行に左右に並んで 1 回ずつ出る。 `どの画面でも` は 5 行、`ボーカル編集で` は 15 行
  - 画面 H5: マウス操作の 17 行の (場所, 操作, 説明) が literal の表と一致する。 場所は、feature doc の表と同じく、まとまりの最初の行だけに出す
  - 画面 H1: メニューから開き、開いたまま Space と Ctrl+Z が効く
- [ ] **Step 2: RED** `cargo test -p vox-app shortcut`
- [ ] **Step 3: 実装する。** 列の幅は固定で、キーの列 124 px、場所の列 100 px、操作の列 190 px、列の間 12 px、説明は残りの幅で折り返す。 メニューの項目を有効にし、Task 2 と同じ 3 つのテストを合わせる
- [ ] **Step 4: H5 の対応の表を作る。** 17 行のそれぞれについて、その動きを確かめている既存のテストの名前を報告に書く。 ないものはテストを足す
- [ ] **Step 5: GREEN** `cargo test -p vox-app`
- [ ] **Step 6: コミット** `feat: ショートカット一覧の画面を加える`

### Task 4: 「使い方」

**Files:**
- Create: `crates/vox-app/src/usage_text.rs`、`crates/vox-app/src/usage_window.rs`、`crates/vox-app/src/app_tests/usage_window.rs`
- Modify: `main.rs`、`app.rs`、`app/menu.rs`、`app/dialogs.rs`、`menu_items.rs` (使わなくなる `disabled_item` を消す)、`app_tests.rs`、`app_tests/menu.rs`、`app_tests/disabled_reasons_rest.rs` (対象がなくなる `h8_...` を消す)、`app_tests/rhea_windows.rs`、`app_tests/fonts_layout.rs`

**Spec の節:** `### 共通`、`### 使い方の全文`。 検証項目 H1、H2、H3。

**Interfaces:**
- Consumes: Task 2 の `HelpFrame`、Task 2・3 の 2 つのウィンドウ
- Produces: `pub enum UsageBlock { Heading(&'static str), Paragraph(&'static str), Item(&'static str) }`、`pub const USAGE: &[UsageBlock]`、`UsageWindow::{open, show}`

- [ ] **Step 1: 失敗するテストを書く**
  - H2: `USAGE` の見出しの 10 個が、順番も含めて literal の一覧と一致する。 段落と箇条書きの数、最初と最後の文が literal と一致する。 画面では、すべての文が描かれ、省略されず、ウィンドウの中に左右とも収まる。 開いた直後に `はじめに` が見え、末尾まで送ると `補正したら不自然になった：①-3 の強さを弱くして、かけ直してください` が見える。 800×300 の画面と、拡大率 1.25・1.5・2.0 でも同じ
  - H3: `USAGE` の `「」` の中を取り出して重複を除いた一覧が、literal の一覧と一致する。 一覧の 1 つずつが、実際のメニューか画面にある (`音源が見つかりません` は、音源のファイルがないトラックのレーンの文の先頭)。 見出しの `カラオケ音源を読み込む`・`歌ってみたボーカルを読み込む`・`ボーカルを自動補正`・`気になるところを手で直す`・`MIX 音源を書き出す` が、ガイドの同じ番号の手順の題である。 `②`、`③`、`もっと補正`、`オリジナル` を含まない
  - H1: 4 つのウィンドウを同時に開ける。 開いたまま、再生、音符の選択と無音化、元に戻すが効く (`license_window.rs` の `n8_...` と同じ形)。 新規・開くの後も残る。 使い方の上でホイールを回しても、タイムラインの表示位置と拡大率、ボーカル編集の縦の位置が変わらない。 `FakeOs` に、リンクもコピーも届かない
- [ ] **Step 2: RED** `cargo test -p vox-app usage`
- [ ] **Step 3: 実装する。** 画面の名前と文が違う所が見つかったら、画面に合わせて直し、報告に書く。 全文が feature doc の `### 使い方の全文` の引用と 1 字も違わないことは、一時的なテストかスクリプトで突き合わせて確かめ、出力を報告に貼る (コミットしない。 後で文を直すたびに過去の feature doc を書き換えることになるため)。 メニューの項目を有効にする
- [ ] **Step 4: GREEN** `cargo test -p vox-app`
- [ ] **Step 5: コミット** `feat: 使い方の画面を加える`

### Task 5: 文書

**Files:**
- Modify: `docs/spec.md` (59〜63 行の「ヘルプ」と押せない理由の例外)、`docs/tech-spec.md` (「ライセンス表記」のウィンドウの項の近くに 3 つの画面、ショートカットの表の説明と表記、OS の機能の口)、`docs/glossary.md` (使い方、ショートカット一覧、バージョン情報、OS の機能)、`docs/design-system.md` (押せない理由の例外 5 を消して 4 つにする、別ウィンドウの一覧、16 px の見出し)、`README.md` (開発状況の行に、「ヘルプ」メニューの 4 つを 1 文で足す)

**Spec の節:** `### 文書`。 検証項目 H10。

- [ ] **Step 1: 実装を読み、5 つの文書を合わせる。** 値 (幅、高さ、やり直しの回数) はコードから写す。 README の「現在の Phase」に当たる記述とロードマップは変えない
- [ ] **Step 2: 古い記述が残っていないか調べる。** `ヘルプ`、`使えない項目`、`#282`、`open_folder` を `docs/*.md` と `README.md` で探す
- [ ] **Step 3: コミット** `docs: ヘルプの 3 つの画面を文書に加える`

design doc の `### 文言` の「書き出し先が使用中の音源」の文は、オーケストレーターが `spec-writer` に頼んで、決まった文 (`Utattemix で使っている音源です。`) に合わせる。
