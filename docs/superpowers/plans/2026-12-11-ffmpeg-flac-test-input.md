# X1 の入力を 16 サンプルにする 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `x1_flac_from_ffmpeg` の入力 WAV を 16 サンプルにし、ffmpeg 9.1 で FLAC に変換できるようにする。

**Architecture:** テスト 1 件の入力と期待値だけを変える。 アプリのコードは変えない。

**Tech Stack:** Rust、cargo test、外部コマンドの ffmpeg (9.1 で実測)

**Spec:** [f024](../specs/2026-12-11-f024-ffmpeg-flac-test-input.md)、[design doc](../specs/2026-12-11-ffmpeg-flac-test-input-design.md)、Issue #49

## Global Constraints

- 変えるのは `crates/vox-io/tests/ffmpeg_inputs.rs` の `x1_flac_from_ffmpeg` の中だけ (`docs/` 配下を除く)。 ファイル先頭の doc コメント、ほかのテスト、`src/` は変えない
- 期待値は 16 個の値をソースに literal で並べる。 本番コードの関数で計算しない
- リポジトリに音声ファイルを加えない

## Review Focus

- 16 bit の両端 (-32768、32767) が -1.0 と 0.999969482421875 にビット一致すること (T1 の境界)。 assert は `assert_eq!` で配列全体を比べ、近似比較にしない
- 末尾の 0 が 12 個ちょうどであること (入力 16 サンプル、期待値 16 個)

## `## 実装計画で決めること` への答え

| 項目 | 決めたこと |
| --- | --- |
| 入力の配列の書き方 | 16 個をそのまま並べて書く (`[0, 16384, -32768, 32767, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]`)。 期待値と同じ形にして読み比べやすくする |
| T1〜T6 を確かめる手段 | T1・T2: `cargo test -p vox-io --test ffmpeg_inputs -- --ignored x1_flac_from_ffmpeg` で `test result: ok. 1 passed`。 T3: `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` で `test result: ok. 6 passed; 0 failed`。 T4: CI の 4 つの検査 (手順 4) がすべて exit 0、`cargo test --workspace` の `test result:` に `FAILED` がない。 T5: `git diff --name-only origin/main...HEAD -- . ":(exclude)docs"` の出力が `crates/vox-io/tests/ffmpeg_inputs.rs` の 1 行だけで、`git diff origin/main...HEAD -- crates/vox-io/tests/ffmpeg_inputs.rs` の変更行が `x1_flac_from_ffmpeg` の本体 (と直前のコメント) の中だけ。 T6: `git diff --name-only origin/main...HEAD -- docs/superpowers/specs/2026-12-09-f003-audio-load-timeline.md` が空で、f024 に `### f003 の X1 の置き換え` がある (`Select-String` で 1 件) |
| 根拠をコメントに残すか | 残す。 関数の直前に `/// 入力は 16 サンプル。 ffmpeg 9.1 の FLAC のエンコーダーは 16 (FLAC の最小のブロックサイズ) より短い入力を変換できない (4 と 15 は失敗した)。` を置く |
| RED の示し方 | テストを先に変える前に、今の X1 を `--ignored` で実行し、`ffmpeg が失敗した` と `invalid block size: 4` を含む失敗を記録する。 期待値だけを 16 個にして入力を 4 個のままにした状態でも、同じく変換で落ちることを確かめる (デコードに入らない) |

---

### Task 1: X1 の入力と期待値を 16 サンプルにする

**Files:**
- Modify: `crates/vox-io/tests/ffmpeg_inputs.rs:182-196` (`x1_flac_from_ffmpeg`)

**Interfaces:**
- Consumes: 既存の `TempDir`、`wav_pcm16` (vox-testkit)、`ffmpeg_convert`、`decode_ok`
- Produces: なし

- [ ] **Step 1: RED を記録する** — `cargo test -p vox-io --test ffmpeg_inputs -- --ignored x1_flac_from_ffmpeg` を実行し、`ffmpeg が失敗した` と `invalid block size: 4` を含む FAILED を確かめる
- [ ] **Step 2: 期待値を 16 個にする** — `assert_eq!(decoded.samples, [0.0, 0.5, -1.0, 0.999969482421875, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);`。 サンプルレート 44100 とチャンネル数 1 の assert は残す
- [ ] **Step 3: RED のまま (変換で落ちる) を確かめる** — Step 1 と同じコマンドで、同じく `invalid block size: 4` で FAILED
- [ ] **Step 4: 入力を 16 個にし、根拠のコメントを付ける** — `wav_pcm16(1, 44100, &[0, 16384, -32768, 32767, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])`。 コメントの文面は上の表のとおり
- [ ] **Step 5: GREEN** — Step 1 のコマンドで `test result: ok. 1 passed`。 続けて `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` で `6 passed; 0 failed`
- [ ] **Step 6: 検査** — `cargo fmt --all -- --check` と `cargo clippy -p vox-io --all-targets -- -D warnings` が exit 0
- [ ] **Step 7: コミット** — `git add crates/vox-io/tests/ffmpeg_inputs.rs`、メッセージ `test: ffmpeg で FLAC を作るテスト (X1) の入力を 16 サンプルにする (#49)`
