# f058: 「キャッシュ設定」のウィンドウ 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** メニューの「設定」に `キャッシュ設定…` を足す。 選ぶとウィンドウ「キャッシュ設定」が開き、キャッシュの使用量 (`計算中…`、`<小数 1 桁> GB`、`測れませんでした`) を表示し、上限 (GB) を入力欄で変えられる。

**Architecture:** vox-app に新しいモジュール `cache_settings_window.rs` を置く。 `audio_settings_window.rs` に倣い、`CacheSettingsWindow` が開いているかと入力中の文字列を持ち、値はセッションから読む。 表示の文字列の組み立てと入力の解釈は、egui を持たない純粋な関数にし、単体テストで境界を確かめる。 使用量の測定・掃除・上限の保存は f057 (#104) の Session の API (`measure_cache_usage`、`cache_usage`、`cache_limit_gb`、`set_cache_limit_gb`) を使う。

**Tech Stack:** Rust (edition 2024)、egui/eframe、egui_kittest

**Spec:** [docs/superpowers/specs/2026-12-12-f058-cache-settings-window.md](../specs/2026-12-12-f058-cache-settings-window.md) (Issue #105)。 design doc: [2026-12-12-pcm-cache-limit-design.md](../specs/2026-12-12-pcm-cache-limit-design.md)

## Global Constraints

- 文言は feature doc のとおりにする: メニュー項目 `キャッシュ設定…`、題 `キャッシュ設定`、行の名前 `使用量`・`上限`、単位 `GB`、`計算中…`、`測れませんでした`
- 使用量の表示は整数の計算で求める: 0.1 GB の単位の値 = `(bytes × 20 + BYTES_PER_GB) ÷ (2 × BYTES_PER_GB)` (u128 で計算。 余りが半分以上なら切り上げ、ちょうど半分は大きい方)。 表示は `<整数部>.<小数 1 桁> GB`、桁区切りなし
- 上限は確定したときにだけ `Session::set_cache_limit_gb` に渡す。 入力の途中で上限を変えない
- 「オーディオ設定」のウィンドウを変えない
- `session.rs` など vox-core を変えない (f057 の API だけで作る)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる。 `sleep` しない
- `## 以前の feature からの意図した変更` の表に挙げたテスト以外の既存テストの期待値 (literal) を変えない (U7)。 表にないテストが失敗したら、そのテストを書き換えずに作業を止めて報告する
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| ウィンドウの型とモジュール、位置と幅 | `crates/vox-app/src/cache_settings_window.rs` に `pub struct CacheSettingsWindow { open: bool, edit: Option<String> }` (`#[derive(Default)]`)。 `open(&mut self, session: &mut Session)` (閉じていれば開いて `measure_cache_usage`、開いていれば何もしない)、`show(&mut self, ctx, session)`。 位置は「オーディオ設定」と同じく `pivot(CENTER_CENTER)`・`default_pos(ctx.content_rect().center())`、`collapsible(false)`・`resizable(false)`。 中身は 2 列の `egui::Grid` (`使用量` / 値、`上限` / 入力欄と `GB`)。 入力欄の幅は 80 px。 アプリは `App` に `cache_settings: CacheSettingsWindow` を持ち、`dialogs.rs` で「オーディオ設定」の次に `show` する |
| 入力欄の部品と、確定・Esc・フォーカスの外れの検出 | `egui::TextEdit::singleline` (固定の `Id`)。 フォーカスを得ている間は `edit: Some(text)` に入力を持ち、欄には `edit` を出す。 フォーカスがないときは `session.cache_limit_gb()` を出す。 `response.lost_focus()` のフレームで、`ui.input(|i| i.key_pressed(Key::Escape))` が真なら入力を捨てる (`edit = None`)。 それ以外 (Enter、ほかをクリック) は確定する。 × で閉じたフレーム (`Window::open` の値が偽になった) で `edit` が `Some` なら確定する。 確定は `commit(&mut self, session)`: `parse_limit_input(&text)` が `Some(gb)` なら `session.set_cache_limit_gb(gb)`。 どちらの場合も `edit = None` にして、欄はセッションの上限を出す |
| 使用量の丸めを整数で行う方法 | `pub fn format_cache_usage(usage: CacheUsage) -> String` と `pub fn format_gigabytes(bytes: u64) -> String`。 `tenths = (bytes as u128 * 20 + BYTES_PER_GB as u128) / (2 * BYTES_PER_GB as u128)`、`format!("{}.{} GB", tenths / 10, tenths % 10)` |
| 入力の解釈 | `pub fn parse_limit_input(text: &str) -> Option<u32>`。 `text.trim()` (Unicode の空白。 全角の空白を含む) の後、先頭の `-` を 1 つまで除き、残りが空でない半角数字 (`is_ascii_digit`) だけなら整数とする。 符号があり 0 でない、または値が 0 なら `Some(1)`。 先頭の 0 を除いた桁が 5 桁以上か、値が 1000 より大きければ `Some(1000)`。 それ以外はその値。 整数でなければ `None`。 `-0` は 0 として `Some(1)` |
| テストが使用量の測定の結果を与える方法 | `SessionConfig::cache_cleanup_fs` に偽の `FileOps` を入れる (vox-app のテストの fixture で作る)。 偽の操作は、(1) 実際のファイルシステムに任せつつ、(2) キャッシュのフォルダ自身の `list_dir` の呼び出しを数え (フォルダがあるとき、掃除と測定の 1 回ごとに 1 回呼ばれるので、依頼の数の代わりにする。 `inspect` を数えるには戻り値の型 `EntryInfo` のために vox-io を vox-app の dev-dependency に足す必要があるため、実装で `list_dir` に変えた)、(3) ゲートで止めておける (`計算中…` を確かめるため)。 測った値は、キャッシュのフォルダに置いた小さなファイルの大きさの合計 (literal) |
| 各検証項目を確かめる手段・置き場所 | U1〜U7 は `cargo test`。 純粋な関数 (U3 と入力の解釈) は `cache_settings_window.rs` の `mod tests`。 画面 (U1、U2、U4〜U6) は `crates/vox-app/src/app_tests/cache_settings.rs` (新規。 `app_tests.rs` に `mod cache_settings;`)。 U8 は Task 2 の手順の `git diff` と `grep` |

### 名前 (glossary に加える)

| 用語 | コード上の名前 |
| --- | --- |
| キャッシュ設定 | `CacheSettingsWindow` |

## 以前の feature からの意図した変更

| テスト | 変える形 |
| --- | --- |
| `crates/vox-app/src/app_tests/menu.rs` の `m2_settings_menu_items` | 項目の一覧の期待値を `["オーディオ設定…", "キャッシュ設定…"]` にする。 区切り線 (なし) と無効の項目 (なし) の期待値は変えない |

## Review Focus

1. 確定の 3 つの経路 (Enter、フォーカスの外れ、× で閉じる) と Esc が、入力の途中で上限を変えないこと (U4〜U6)
2. 使用量の丸めが整数の計算で、境界 (ちょうど半分と 1 少ない値、1024³ と 10⁹) が正しいこと (U3)
3. 2 回目の `キャッシュ設定…` で測り直さないこと (U1)
4. 「オーディオ設定」のウィンドウと既存のテストを変えないこと (U7)

---

### Task 1: vox-app — メニュー、ウィンドウ、表示と入力

**Files:**
- Create: `crates/vox-app/src/cache_settings_window.rs`
- Modify: `crates/vox-app/src/main.rs` (`mod cache_settings_window;`)
- Modify: `crates/vox-app/src/app.rs` (`cache_settings` のフィールド)、`crates/vox-app/src/app/menu.rs` (`settings_menu` が 2 項目を返す。 `MenuOutcome` に `open_cache_settings`)、`crates/vox-app/src/app/dialogs.rs` (`show`)
- Create: `crates/vox-app/src/app_tests/cache_settings.rs`、Modify: `crates/vox-app/src/app_tests.rs` (`mod`)
- Modify: `crates/vox-app/src/app_tests/menu.rs` (意図した変更の表)

**作るもの:** `## 実装計画で決めること への回答` のとおり。

**テスト (`cache_settings_window.rs` の `mod tests`):**
- [ ] `u3_usage_is_shown_with_one_decimal_in_gigabytes`: 0 → `0.0 GB`、268_435_456 (0.25 GB ちょうど) → `0.3 GB`、268_435_455 → `0.2 GB`、1_073_741_824 → `1.0 GB`、1_000_000_000 → `0.9 GB`、10_737_418_240 → `10.0 GB`、1_181_116_006_400 (1100 GB) → `1100.0 GB` (桁区切りなし)
- [ ] `u3_measuring_and_unavailable_texts`: `Measuring` → `計算中…`、`Unavailable` → `測れませんでした`
- [ ] `parse_accepts_integers_and_clamps_them`: `"1"` → 1、`"1000"` → 1000、`"0"` → 1、`"1001"` → 1000、`"-5"` → 1、`"-0"` → 1、`" 37 "` → 37、`"0037"` → 37、`"99999999999999999999"` → 1000、`"4294967296"` → 1000
- [ ] `parse_rejects_non_integers`: `""`、`"   "`、`"1.5"`、`"abc"`、`"12a"`、`"１２"` (全角)、`"+5"`、`"--5"`、`"1 2"` → `None`

**テスト (`app_tests/cache_settings.rs`。 fixture は `SessionConfig::cache_cleanup_fs` に上の偽の操作を入れ、キャッシュのフォルダに 3 バイトと 5 バイトのファイルを置く):**
- [ ] `u1_the_settings_menu_has_two_enabled_items_without_a_separator`
- [ ] `u1_choosing_the_item_opens_one_window_with_the_two_rows_and_measures_once`: 選ぶと題 `キャッシュ設定` のウィンドウと `使用量`・`上限`・`GB` のラベルがある。 もう一度選んでもウィンドウは 1 つで、キャッシュのフォルダの `list_dir` の数が増えない
- [ ] `u1_closing_and_choosing_again_measures_again`: × で閉じてから選ぶと、また開いて `list_dir` の数が 1 増える
- [ ] `u1_the_audio_settings_window_has_no_limit_row`
- [ ] `u2_measuring_shows_calculating_until_the_result_arrives`: ゲートで止めている間は `計算中…`、放して結果を受け取ると `0.0 GB` (置いたファイルの合計の表示)。 開いている間に上限を変える (欄に入力して Enter) と、ゲートで止めている間は `計算中…`、放すと掃除の後の値
- [ ] `u4_the_field_shows_the_limit_and_typing_changes_nothing_until_committed`: 欄に `10`。 `25` を入力して確定の前は `cache_limit_gb() == 10` で `list_dir` の数が増えない
- [ ] `u5_enter_commits_and_clamps`: `1` → 1、`1000` → 1000、`0` → 1、`1001` → 1000、`-3` → 1、`99999999999` → 1000。 それぞれ確定の後の欄が上限の値で、上限が変わったときに `list_dir` の数が増え、`settings.json` の `cache_limit_gb` がその値
- [ ] `u5_losing_focus_commits`: 入力した後に別の場所をクリックすると確定する
- [ ] `u5_closing_the_window_commits`: 入力した後に × で閉じると確定する
- [ ] `u6_non_integers_revert_the_field`: `""`、`"1.5"`、`"abc"`、`"12a"`、`"１２"` を Enter で確定すると、欄が今の上限に戻り、上限と `settings.json` が変わらない
- [ ] `u6_escape_discards_the_input`: `25` を入力して Esc → 欄が今の上限、上限が変わらない

**意図した変更:** `m2_settings_menu_items` を表のとおりに書き換える。

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないことを確かめる → `cargo clippy --workspace --all-targets -- -D warnings` → コミット `feat: キャッシュ設定のウィンドウを加える (#105)`

---

### Task 2: 文書 (spec.md、用語集)

**Files:**
- Modify: `docs/spec.md` (`## 設定画面` にキャッシュ設定を足す。 オーディオ設定の記述は変えない)
- Modify: `docs/glossary.md` (`## 画面` に `| キャッシュ設定 | \`CacheSettingsWindow\` | … |` の行。 `オーディオ設定` の行の近く)

**書くこと:** feature doc の `### 文書` のとおり。

- [ ] `git diff main -- docs/superpowers/specs/2026-12-11-f023-menu-bar.md` が空、`git diff main -- docs/spec.md` の変更が `## 設定画面` の中の追加だけ (オーディオ設定の行が変わっていない) ことを確かめる (U8)
- [ ] コミット `docs: キャッシュ設定を spec と用語集に書く (#105)`

---

### 最後の確認 (オーケストレーター)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`
