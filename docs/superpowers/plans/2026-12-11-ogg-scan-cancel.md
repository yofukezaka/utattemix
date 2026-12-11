# Ogg の走査の途中で読み込みのキャンセルを確かめる Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ogg のページの走査 (`scan_ogg_pages`) の途中で `DecodeSink::check_cancel` を呼び、走査中でも読み込みのキャンセルがすぐに効くようにする。

**Architecture:** 走査に「確かめる関数」(`&mut dyn FnMut() -> Result<(), SinkError>`) を渡す新しい関数 `scan_ogg_pages_checked` を `ogg_scan.rs` に作り、元ファイルを読むひとまとまりの操作 (探索の 1 回の読み取り、候補・次のページの読み取り、ページの終わりの後の 4 バイト) の直前ごとに呼ぶ。 既存の `scan_ogg_pages(src)` は常に `Ok(())` を返す関数で包んで残し、走査の単体テストの呼び出しを変えない。 `DecodeSink` に既定の実装つきの `check_cancel` を足し、`symphonia_decoder.rs` の `scan_verdict` が `sink.check_cancel` を渡す。 `CacheSink` は `Stage::Decode` を `last_fraction` で通知して実装する。

**Tech Stack:** Rust、symphonia (vox-io の既存の依存。 依存は変えない)

**Spec:** `docs/superpowers/specs/2026-12-11-f025-ogg-scan-cancel.md` (design doc: `docs/superpowers/specs/2026-12-11-ogg-scan-cancel-design.md`)

## Global Constraints

- `DecodeSink` に `fn check_cancel(&mut self) -> Result<(), SinkError>` を足す。 既定の実装は常に `Ok(())`。 キャンセルが要求されていれば `Err(SinkError::Cancelled)`
- `Decoder::decode` のシグネチャ、vox-core、vox-app は変えない
- 走査をする経路 (probe が Ogg と判定した経路と probe が失敗した経路。 最初のページを探す間を含む) でだけ `check_cancel` を呼ぶ。 WAV、probe が FLAC・MP3 と判定した経路では呼ばない
- `Err` が返ったら走査を止め、それ以上元ファイルを読まず、`sink.format` を呼ばずに `DecodeError::Sink(SinkError::Cancelled)` を返す
- 連続する 2 回の確かめの間 (最初の読み取りの前から最初の確かめまで、最後の確かめから走査の終わりまでを含む) に元ファイルから読むバイト数: 探索の読み取りを含む区間は 65,536 以下、それ以外は 65,307 以下。 seek して読み直した分と 4 バイトの読み取りも数える
- `CacheSink::check_cancel` は `Stage::Decode` を直前の割合 (`last_fraction`) で通知し、`Flow::Cancel` なら `cancelled = true` にして `Err(SinkError::Cancelled)`。 走査の間の割合は 0 のまま
- 結果は先に起きた方で決める: キャンセルを返す確かめが先なら `Cancelled`、読み取りのエラーや判定の終わりが先なら f011・f003 のとおり
- キャンセルしなかった場合の結果は f011・f003 から変えない。 既存のテストの入力と期待値を変えない
- リポジトリに音声ファイルを追加しない。 入力はテストの中で組み立てる
- テストの期待値は literal、境界は両側の値で確かめる

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| `check_cancel` を呼ぶ位置と間隔 | 元ファイルを読むひとまとまりの操作の直前ごとに 1 回呼ぶ: (1) `find_first_page` の探索の 1 回の読み取り (`SEARCH_LEN` = 65,536 バイト) の前、(2) 候補の `read_page` の前 (候補ごと)、(3) 本体のループの `starts_with_capture_pattern` (4 バイト) の前、(4) 本体のループの `read_page` の前。 区間の最大は (1) の 65,536 と、(2)・(4) の 1 ページ 65,307 で、上限ちょうど |
| 確かめの手段を渡す形と戻り値 | `pub(crate) fn scan_ogg_pages_checked(src: &mut dyn ReadSeek, check: &mut dyn FnMut() -> Result<(), SinkError>) -> Result<OggVerdict, ScanError>`。 `pub(crate) enum ScanError { Io(io::Error), Sink(SinkError) }`。 既存の `scan_ogg_pages(src) -> io::Result<OggVerdict>` は `scan_ogg_pages_checked(src, &mut \|\| Ok(()))` を包む関数として残す (`Sink` は起きないので `Io` だけを返す)。 走査の単体テストの呼び出しは変えない |
| doc コメントの文面 | `DecodeSink::check_cancel`: 「キャンセルが要求されていれば `Err(SinkError::Cancelled)` を返す。 デコーダーは時間のかかる前処理の途中で呼ぶ。 `format` の前にも呼ばれうる。 既定の実装は常に `Ok(())`」。 `Decoder` の契約に「`sink.check_cancel` は `sink.format` の前にも呼んでよい」「`sink.check_cancel` が `Err` を返したら、それ以上読まずに `DecodeError::Sink` で返す」の 2 行を足す。 `scan_verdict`: 「走査は進捗に数えない。 元ファイルを読む操作の前ごとに `sink.check_cancel` を呼び、キャンセルなら `DecodeError::Sink(SinkError::Cancelled)` を返す」 |
| `CacheSink` の直前の割合 | 既存の `last_fraction` を使う (走査の間は 0) |
| 合成の入力と道具 | 実装者が `test_ogg.rs` に足す: 最大の長さのページ (`segment` 255 個がすべて 255) を組む関数、先頭に `OggS` を含まない余分なバイトを置く関数、ページにならない `OggS` の候補 (例: `OggS` の後に version が 0 でないバイト) を多く置く関数。 probe が Ogg と判定するかは、入力ごとにテストの中で symphonia の probe の結果を確かめてから使う (C3 で、どちらの入力をどちらの経路にするかは、この確かめの結果で決め、テストのコメントと報告に書く)。 道具: 読んだバイト数を数え、確かめのたびにそれまでの累計を記録する読み手 (`CountingReader`)、n 回目で `Err(SinkError::Cancelled)` を返し、その後に読みが起きたかを記録する確かめ、指定のバイト位置以降の読み取りで `io::ErrorKind::Other` を返す読み手 |
| 確かめる手段と置き場所 | すべて `cargo test`。 走査の単体 (C4・C5) は `ogg_scan_tests.rs`。 デコーダーと読み込み (C1〜C3・C6・C7・C10、C9 の WAV・FLAC) は新しい `crates/vox-io/src/ogg_scan_cancel_tests.rs` (`lib.rs` に `#[cfg(test)] mod`)。 C9 の MP3 は `crates/vox-io/tests/ffmpeg_inputs.rs` に `#[ignore]` のテストとして足す (既存の ffmpeg のテストのやり方に従う)。 C7 のシグネチャと vox-core・vox-app を変えていないことは `git diff --stat origin/main...HEAD` で確かめ、報告に貼る。 C8 は既存のテストが変更なしで通ること |
| RED の示し方 | C1〜C5 と C10 のキャンセルの側は、実装前は `check_cancel` が呼ばれないため失敗する (既定の実装のある `check_cancel` と、`scan_ogg_pages_checked` の雛形 (確かめを呼ばない) を先に置いてコンパイルを通し、失敗を示す)。 C7〜C9 と C10 の読み取りのエラーの側は実装前から通りうるので、RED は求めず、報告にそう書く |

## Review Focus

- キャンセルの要求の後に、走査がもう 1 回も読まないこと (C5 の「n 回目の後は読まない」)
- 確かめの前に読み取りのエラーが起きたときに `Cancelled` でなく `DecodeFailed` になること (C10)
- 走査中のキャンセルで `pcm\` に `.pcm.tmp` が残らないこと (`sink.format` を呼ばないので一時ファイルは作られないはずだが、テストで確かめる)
- probe が Ogg と判定した後の 2 回目の probe (`open_format` のやり直し) では確かめを呼ばないこと (走査の範囲外)
- 最大の長さのページの直後の 4 バイトの読み取りが、別の区間に入ること (C4)

---

### Task 1: 走査に確かめを入れる

**Files:**
- Modify: `crates/vox-io/src/ogg_scan.rs` (`scan_ogg_pages_checked`、`ScanError`、`scan_ogg_pages` を包む関数に)
- Modify: `crates/vox-io/src/test_ogg.rs` (最大の長さのページ、余分なバイト、多くの候補の組み立て)
- Test: `crates/vox-io/src/ogg_scan_tests.rs`

**Interfaces:**
- Produces: `scan_ogg_pages_checked`、`ScanError` (上の表)。 `test_ogg.rs` の新しい組み立て関数と、`CountingReader` などの道具 (Task 2 も使う。 置き場所は `test_ogg.rs` か `test_support.rs`)

- [ ] **Step 1: テストを書く** (`ogg_scan_tests.rs`)
  - C4: 次の 4 つの入力で、連続する 2 回の確かめの間に読んだバイト数 (最初の読み取りの前から最初の確かめまで、最後の確かめから終わりまでを含む) が、探索の読み取りを含む区間は 65,536 以下、それ以外は 65,307 以下。 入力: 最大の長さのページを 3 つ並べた Ogg (最後は EOS)、EOS の後に別の serial の BOS が続くチェーンで最大の長さのページを含むもの、先頭に `OggS` を含まないバイトを 70,000 置いた Ogg、ページにならない `OggS` の候補を多く置いた Ogg。 最大の長さのページの入力では、上限ちょうどの区間 (65,307) が実際にあることも確かめる
  - C5: n = 1、2、3 で n 回目にキャンセルする確かめで走査すると、`Err(ScanError::Sink(SinkError::Cancelled))` で終わり、n − 1 回目までは止まらず (確かめの呼ばれた回数がちょうど n)、n 回目の後に読んだバイト数が 0
  - C8 の一部: 既存の `ogg_scan_tests.rs` のテストは変えずに通る
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する** — 上の表の 4 つの位置で `check()?` を呼ぶ
- [ ] **Step 4: `cargo test -p vox-io` がすべて成功することを確かめる**
- [ ] **Step 5: コミット** — `feat: Ogg のページの走査の途中でキャンセルを確かめられるようにする`

### Task 2: デコーダーと読み込みにつなぐ

**Files:**
- Modify: `crates/vox-io/src/decode.rs` (`DecodeSink::check_cancel`、`Decoder` の doc コメント)
- Modify: `crates/vox-io/src/symphonia_decoder.rs` (`scan_verdict` に `sink` を渡す)
- Modify: `crates/vox-io/src/load.rs` (`CacheSink::check_cancel`)
- Modify: `crates/vox-io/src/lib.rs` (テストの mod)
- Test: `crates/vox-io/src/ogg_scan_cancel_tests.rs` (新規)、`crates/vox-io/tests/ffmpeg_inputs.rs` (C9 の MP3)

**Interfaces:**
- Consumes: Task 1 の `scan_ogg_pages_checked`、`ScanError`、入力の組み立てと道具
- Produces: `DecodeSink::check_cancel`

- [ ] **Step 1: テストを書く** (`ogg_scan_cancel_tests.rs`)
  - C1: probe が Ogg と判定する合成の Ogg (ページ 3 つ以上) を、走査の 2 回目の確かめでキャンセルして `load` すると `LoadOutcome::Cancelled`、`sink.format` が呼ばれず、`pcm\` に `.pcm` と `.pcm.tmp` で終わるファイルが残らない。 `DefaultDecoder` 単体では `DecodeError::Sink(SinkError::Cancelled)`
  - C1 の境界の反対側: 同じ入力で、走査の確かめの回数より後 (走査が終わった後) にキャンセルする受け手では、走査の確かめではキャンセルにならない (走査の後は f003 の `samples` の通知で扱われる)
  - C2: probe が失敗する合成の入力 (65,536 バイトより長く、走査で 2 回以上確かめるもの) で C1 と同じ
  - C3: 先頭に `OggS` を含まないバイトを 70,000 置いた入力と、ページにならない `OggS` の候補を多く置いた入力のそれぞれで、最初のページが見つかる前の確かめでキャンセルすると C1 と同じ。 2 つの入力のうち一方は probe が Ogg と判定する経路、もう一方は probe が失敗する経路にする (どちらがどちらかはテストの中で probe の結果を確かめて示す。 同じ経路になる場合は、入力を調整して両方の経路をそろえる)
  - C6: Ogg の読み込みで、走査の間の `Stage::Decode` の通知の割合がすべて 0.0、読み込み全体を通してデコードの段階の割合が減らない。 `check_cancel` の通知の割合が、それまでに通知したデコードの段階の割合と等しい
  - C7: `check_cancel` を実装しない受け手 (既定の実装) で Ogg をデコードすると、キャンセルせずに今と同じ結果 (形式とサンプル数を literal で)
  - C9: 合成の WAV と、probe が FLAC と判定する合成の FLAC (f011 の W5 の入力を含む) を読むと、`check_cancel` が 0 回で、結果が今と同じ
  - C10: 走査の途中で読み取りがエラーを返す読み手と、キャンセルを返す確かめを組み合わせる。 エラーの読み取りがキャンセルの確かめより前の区間なら `DecodeError::Io` (`load` は `DecodeFailed`)、キャンセルの確かめがエラーの読み取りより前なら `DecodeError::Sink(SinkError::Cancelled)` (`load` は `LoadOutcome::Cancelled`)。 どちらも `pcm\` に `.pcm` と `.pcm.tmp` が残らない
  - C9 の MP3 (`tests/ffmpeg_inputs.rs`、`#[ignore]`): ffmpeg で合成の WAV から作った MP3 を読むと `check_cancel` が 0 回で、結果が今と同じ
- [ ] **Step 2: 失敗を確かめる**
- [ ] **Step 3: 実装する** — 上の表のとおり
- [ ] **Step 4: `cargo test --workspace` がすべて成功し、`cargo test -p vox-io --test ffmpeg_inputs -- --ignored` の C9 の MP3 のテストが手元で成功することを確かめる (ffmpeg がなければ、その旨を報告する)**
- [ ] **Step 5: コミット** — `feat: 読み込みのキャンセルを Ogg の走査の途中でも確かめる`
