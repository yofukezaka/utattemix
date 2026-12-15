# f079 ドロップした音声ファイルを読み込む Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ウィンドウにドロップした音声ファイルを、並びの順に、歌ってみたボーカルのトラックとして読み込む。

**Architecture:** `VoxApp` が毎フレーム `RawInput::dropped_files` を読み、パスを待ち行列 (`DropQueue`) に積む。 読み込みのジョブは終わった順に反映される (`Session::poll`) ので、並びの順を保つため、待ち行列の先頭から 1 つずつ `Session::start_load(TrackRole::CoverVocal, path)` を始め、そのジョブが終わった (トラックの追加か失敗の出来事が届いた) ら次を始める。 読み込みが無効のとき (閉じる処理の最中) とモーダルのダイアログの間のドロップは捨てる。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f079-drop-to-load.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`## 合意要件` 10)、Issue #171。

## Global Constraints

- 役割は歌ってみたボーカル。 ウィンドウのどこにドロップしても同じ (位置で分けない)
- 複数のファイルは `RawInput::dropped_files` の並びの順にトラックが加わる。 結果 (トラック、履歴、エラー) は、メニューの「歌ってみたボーカルを読み込む…」で同じファイルを同じ順に 1 つずつ読み込んだときと同じ
- ファイルの種類で選り分けない。 読み込めないものはメニューと同じエラーを出し、残りは読み込む
- 閉じる処理の最中 (`flow.closing`) とモーダルのダイアログの間 (`modal_open()`) のドロップは捨てる (読み込まず、エラーも出さない)
- ドロップではファイルの選択のダイアログを出さない
- 既存のテストの期待値 (literal) を変えない。 依存ライブラリを足さない

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| ドロップの受け付け (`with_drag_and_drop`) | ユーザーの報告でポインターが [+] になるので、ウィンドウは受け付けている。 `main.rs` は変えない。 M1 で実機を確かめ、受け付けなければ別の修正とする |
| ドロップを読む位置と渡し方 | `update` (`draw`) の初め、メニュー・パネルを描く前に `ctx.input(|i| i.raw.dropped_files.clone())` を読む。 `path` が `Some` のものだけを待ち行列に積む (`path` のない `DroppedFile` は Web 向けで、Windows では来ない。 捨てる)。 読み込みはメニューと同じ `Session::start_load(TrackRole::CoverVocal, path)` |
| 前の読み込みの終わりを待つか | 待つ。 `Session::poll` は終わった順に反映するため、同時に始めると順が入れ替わりうる。 `DropQueue` が、始めたジョブの `JobId` を持ち、`poll` の出来事でそのジョブの完了 (トラックの追加・失敗・キャンセル) を見たら次を始める。 待ち行列の途中で閉じる処理が始まったら、残りを捨てる |
| 名前 | `DropQueue` (vox-app の新しいモジュール `drop_queue.rs`)。 glossary に「ドロップの待ち行列」の行を加える |
| M1 の手順 | 実機で、エクスプローラーから WAV を 1 つ、続けて 2 つをウィンドウにドロップし、トラックが並びの順に加わることを見る。 PR 本文に手で確かめる項目として書き、ユーザーに確かめてもらう |
| 検証の手段 | P1〜P4 は app_tests (egui_kittest。 `RawInput::dropped_files` にファイルを積む)。 テストの音源は既存のテスト用の音源の作り方 (docs/test-audio.md) に従い、テストの中で作る。 D1 は grep、R1 は `cargo test --workspace` |

## Review Focus

1. 2 つ以上のファイルの読み込みの長さが違う (後のファイルが先に終わりうる) ときも、並びの順にトラックが加わる
2. 待ち行列の途中のファイルが読み込めない: エラーが 1 つ出て、次のファイルの読み込みが始まる (待ち行列が止まらない)
3. 待ち行列の読み込みの最中に、さらにドロップされる: 後ろに積まれ、順が保たれる
4. 待ち行列の読み込みの最中に、メニューから読み込む: メニューの読み込みは今と同じにすぐ始まる (待ち行列はメニューの読み込みを待たない)。 トラックの順はジョブの終わった順でよい (メニューの今の挙動と同じ)
5. `path` のない `DroppedFile`・空の並び: 何もしない

---

### Task 1: ドロップの読み込みと文書

**Files:**
- Create: `crates/vox-app/src/drop_queue.rs`
- Modify: `crates/vox-app/src/app.rs` (ドロップを読み、`DropQueue` を進める)、`crates/vox-app/src/main.rs` か `lib` 相当 (モジュールの宣言)
- Modify: `docs/spec.md` (`## トラックと再生` か `## 画面`)、`docs/tech-spec.md` (`## GUI の実装`)、`docs/glossary.md`
- Test: `crates/vox-app/src/app_tests/drop_load.rs` (新しく)、`DropQueue` の単体テスト

**Interfaces:**
- Produces: `DropQueue` (`push(paths)`, 次を始めるか判定する口, 完了の出来事を受ける口, `clear()`)。 中身は実装者が決める

- [ ] **Step 1: テストを書く**
  - p1: WAV を 1 つドロップ → 歌ってみたボーカルのトラックが 1 つ加わり、トラック・履歴が、メニューで同じファイルを読み込んだときと同じ (ラベル・役割・ソース・Undo の数)。 ファイルの選択のダイアログを開かない (テストの偽のダイアログが呼ばれない)。 ポインターの位置をトラックペイン・ボーカル編集・右ペインに置いた 3 通りで同じ
  - p2: 2 つのファイル (長さの違う WAV。 後ろのファイルを短くする) をドロップ → 並びの順に 2 つのトラック。 3 つのうち真ん中が読み込めないファイル → エラーが 1 つ、1 番目と 3 番目のトラックがこの順に加わる
  - p2: 読み込みの最中にさらにドロップ → 後ろに加わる
  - p3: 対応していない拡張子 (例: `.txt`) と壊れた WAV → メニューから選んだときと同じエラーの文言で、トラックが加わらない。 FLAC (テストで作れる形式の範囲で。 作れない形式は、読み込みの処理に同じく渡ることを確かめる) も加わる
  - p4: 閉じる処理の最中と、確認のダイアログ (保存していない変更の確認) を出している間のドロップ → トラックもエラーも増えない。 ダイアログを閉じた後に何も読み込まれない (捨てる)
  - `path` のない `DroppedFile` と空の並び → 何もしない
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (Architecture のとおり)
- [ ] **Step 4: 文書**: spec.md にドロップの読み込み (ウィンドウ全体、役割は歌ってみたボーカル、複数は並びの順、閉じる処理の最中とモーダルの間は無視)。 tech-spec.md の `## GUI の実装` に、`RawInput::dropped_files` を読む位置と `DropQueue` で 1 つずつ `start_load` に渡すこと (終わった順に反映されるため)。 glossary に `DropQueue` の行
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
- [ ] **Step 6:** コミット `feat: ドロップした音声ファイルを歌ってみたボーカルとして読み込む`
