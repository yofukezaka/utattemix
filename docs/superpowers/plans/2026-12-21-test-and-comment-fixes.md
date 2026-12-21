# 先送りしたテストとコメントの指摘を直す 実装計画 (Issue #207 / f097)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** #152・#182・#184・#187・#188・#190 のレビューで先送りしたテストとコメントの指摘 (C1〜C10) を直す。 製品のコードと既存のテストの期待値は変えない。

**Architecture:** テストのファイルと `#[cfg(test)]` のテストのモジュールだけを変える。 1 タスクで行う (変更はどれも小さく、ファイルが重ならないため、分けてもレビューの単位にならない)。

**Tech Stack:** Rust

**Spec:** [docs/superpowers/specs/2026-12-20-f097-test-and-comment-fixes.md](../specs/2026-12-20-f097-test-and-comment-fixes.md) (design doc: [2026-12-20-deferred-review-minors-design.md](../specs/2026-12-20-deferred-review-minors-design.md))

## Global Constraints

- 変えてよいのは、テストのファイル (`*_tests.rs`、`crates/vox-app/src/app_tests/`、`crates/vox-core/tests/`) と、製品のファイルの中の `#[cfg(test)]` のテストのモジュール (`instance_lock.rs`・`fs_ops.rs` のテスト) だけ。 製品のコードは変えない (一時的な変異で RED を確かめるのはよいが、コミットしない)
- 既存のアサートの期待値 (literal) を変えない。 足すのはアサートと、確かめる種類だけ
- f098・f099 が触るファイル (`crates/vox-core/src/dev/shift_vocal.rs`、`crates/vox-core/src/peaks.rs`、`crates/vox-app/src/timeline.rs`、`timeline_tests.rs`、`peaks_tests.rs`) と `crates/vox-render/src/reference_curve.rs` を触らない
- `r13_a_unc_alias_of_the_repository_is_rejected` などジャンクションの作成でない理由で飛ばすテストと、`r1_dragging_an_offset_builds_no_resampler_until_release` が巡回する種類は変えない

## 実装計画で決めること への答え (調べた事実つき。 行番号は fcc7354 の時点)

- **`.pcm` のフレーム数の欄:** `crates/vox-io/src/cache.rs` 24〜27 行の `pub(crate) const HEADER_LEN: usize = 32;` と `pub(crate) const FRAMES_OFFSET: u64 = 16;` を使う (欄は u64 のリトルエンディアンで、バイト 16..24)。 `load_tests.rs` にテストの補助の関数 `fn pcm_header_frames(pcm: &[u8]) -> u64` を足し、`FRAMES_OFFSET` から 8 バイトを `u64::from_le_bytes` で読む。 比べるテストは Z1 のモノラル (1886 行。 7 フレーム)、Z2 (1956 行。 7 フレーム) と、Z1 のステレオ (1916 行。 書いたサンプルのフレーム数。 今のビット列の期待値 6 値から 3 フレーム) にする。 長さのアサートは残す
- **Z5 の期待値:** モノラルは左右に同じ値を写し (`crates/vox-engine/src/snapshot.rs` 232〜253 行の `frame_at`)、既定の音量 0 dB・パン 0 ではゲインが 1.0 (`snapshot.rs` 58〜73 行) で、音源と出力はどちらも 48000 Hz なので、出力は元の値とビット単位で同じになる (既存の `left[3] == 0.00006103515625` もこれを前提にしている)。 期待値は `samples` の有限でない値を `0.0` にした列の先頭 1024 フレーム (`4 * 256`) とし、左右のチャンネルのそれぞれを全フレーム `to_bits` で比べる。 既存の `left[..3]` と `left[3]` のアサートは残す。 期待値が合わない場合は製品のコードを変えず、NEEDS_CONSULT で報告する
- **`pcm_sample_bits` の半端なバイト:** `as_chunks::<4>()` の余り (`.1`) が空であることを `assert!` し、空でなければ「ヘッダーより後ろの長さが 4 の倍数でない」旨で失敗させる。 境界のテスト `pcm_sample_bits_fails_on_a_partial_sample` を足す: ヘッダー (32 バイト) の後ろが 8 バイトなら今と同じ 2 値のビット列を返し、9・10・11 バイトならそれぞれ `std::panic::catch_unwind` で panic することを確かめる
- **#184 の 4 か所:** `make_junction` の戻り値 (`bool`) は変えず、呼び出し側を `assert!(make_junction(&link, &target), "ジャンクションを作れない: {link:?} -> {target:?}")` にする (l3、l4 のジャンクションの分岐、r13 の 2 つ)。 `fs_ops.rs` の直書きは `assert!(made, ...)` にする。 `eprintln!` で飛ばす分岐は消す。 `make_junction` の doc コメントの「作れない環境では `false`」「テストは飛ばす」を「作れなければ `false` を返す。 呼び出し側は作れないときにテストを失敗させる」の趣旨に直す
- **`cfg(windows)`:** `instance_lock.rs` の `make_junction` と l3、`fs_ops.rs` の `inspect_reports_a_reparse_point_as_reparse` に `#[cfg(windows)]` を付ける (Windows 以外では `cmd` がなく、失敗させると必ず落ちるため。 CI は `windows-latest` だけで、走る範囲は変わらない)。 l4 はファイルの分岐をどの環境でも走らせるので、関数には付けず、ジャンクションの分岐だけを `#[cfg(windows)]` のブロックにする。 `crates/vox-core/tests/shift_vocal.rs` の `make_junction` と r13 はすでに `#[cfg(windows)]`
- **#187 のコメント:** `Command::apply_to` は同じ値の設定で `None` を返し (`crates/vox-core/src/command.rs` 221〜223 行の doc)、`Session::update_transaction` (`session.rs` 568〜590 行) は `Some` のときだけ仮の版を置き換えて再生に知らせる。 `render_playback_tests.rs` 3698 行は「同じ値への更新は、`apply_to` がドキュメントを変えない (`None` を返す) ので、`update_transaction` は仮の版を置き換えず、再生にも知らせない。 計画を作り直さず 0」の趣旨に直す。 破棄 (`session.rs` 675〜691 行の `discard_transaction`) は、仮の版が履歴の現在の版と `ptr_eq` でも `same_content` でもないときだけ知らせるが、この条件を確かめるテストは `playback_tests.rs` にない (`discard_transaction` を呼ぶ 3 つのテスト p6・o6・2711 行付近は条件を確かめていない)。 `history_tests.rs` 702〜703 行は「ここで確かめるのは戻る版だけで、再生に知らせる条件 (仮の版が履歴の現在の版と違うときだけ知らせる) はこのテストでは確かめない」の趣旨に直し、他のテストが確かめると主張しない
- **C7 の巡回:** 直前のテストと同じ `for target in [CompareTarget::None, CompareTarget::Uncorrected, CompareTarget::Original]` の形で、`drag_rig(target)` から作り直す。 アサートの説明に `{target:?}` を入れる
- **C8:** `extended.reader.save(&dir)` にする。 期待値 `vec![saved(&dir)]` などは変えない。 `save(&dir)` で確認を求められて失敗するなら、製品のコードを変えず NEEDS_CONSULT で報告する
- **C1・C6・C9・C10 の確かめ方:** C1 は `git grep -n "つなぎの窓" crates/vox-app` が 0 件で、`git diff --stat main -- crates/vox-render/src/reference_curve.rs` が空。 C6・C9 はレビューで文面を確かめる。 C10 はオーケストレーターが `git diff --name-only main` で変えたファイルを確かめ、`instance_lock.rs`・`fs_ops.rs` の差分が `mod tests` の中だけであることと、既存のアサートの期待値の行が消えていないことを差分で確かめる
- **確かめる手段:** C2〜C5・C7・C8 は `cargo test`。 実装の前から成功するものは、一時的な変異で失敗することを確かめて戻す (下の Step 4)

## Review Focus

- ジャンクションを作れない環境: テストが `eprintln!` で成功扱いにならず、失敗の説明にリンクと行き先が出る (C5)
- Windows 以外でのビルド: `#[cfg(windows)]` を付けた後に、使われない関数や `use` の警告 (`-D warnings`) が出ない
- `Original` の比較で `drag_rig` が作れる: 3 種類目が実際に走り、アサートが空回りしない (C7)
- `pcm_sample_bits` の変更で、既存の呼び出し (Z1・Z2・Z3 など) が今と同じ値を返し続ける (C4)

---

### Task 1: テストとコメントの指摘を直す (vox-io、vox-core、vox-app のテスト)

**Files:**
- Modify: `crates/vox-app/src/app_tests/curve_draw.rs` (920・945 行。 C1)
- Modify: `crates/vox-io/src/load_tests.rs` (`pcm_header_frames` を足す、`pcm_sample_bits`、Z1・Z2、境界のテスト、c4 の冒頭のコメント。 C2・C4・C9)
- Modify: `crates/vox-app/src/app_tests/audio.rs` (Z5。 C3)
- Modify: `crates/vox-io/src/instance_lock.rs` の `mod tests`、`crates/vox-io/src/fs_ops.rs` の `mod tests`、`crates/vox-core/tests/shift_vocal.rs` (C5)
- Modify: `crates/vox-core/src/render_playback_tests.rs` 3698 行、`crates/vox-core/src/history_tests.rs` 702〜703 行 (C6)
- Modify: `crates/vox-core/src/playback_tests.rs` (`r1_dragging_an_offset_from_the_base_builds_no_resampler`。 C7)
- Modify: `crates/vox-core/src/extended_source_tests.rs` 389 行 (C8)

- [ ] **Step 1: 失敗するテストを先に書く** — `pcm_sample_bits_fails_on_a_partial_sample` (C4) を書き、今の `pcm_sample_bits` (余りを捨てる) で 9〜11 バイトの場合が panic せず失敗することを確かめる
- [ ] **Step 2: 実装する** — 上の「答え」のとおり C1〜C9 を直す
- [ ] **Step 3: 成功を確かめる** — `cargo test --workspace` 失敗 0。 `cargo clippy --workspace --all-targets -- -D warnings` 警告なし
- [ ] **Step 4: 変異で失敗を確かめて戻す** (コミットしない。 完了報告に失敗の出力を貼る)
  - C2: `crates/vox-io/src/cache.rs` の書き込み (55 行) でフレーム数に 1 を足すと、Z1・Z2 のフレーム数のアサートが失敗する
  - C3: `crates/vox-engine/src/snapshot.rs` の `frame_at` でモノラルの右を `left * 0.5` にすると、Z5 の右のチャンネルのアサートが失敗する
  - C5: 各テストでジャンクションのリンクの親に存在しないフォルダを渡すと、`assert!` で失敗する (r13 は 2 つとも)
  - C7: `Original` の回が走ることを、ループの中で `target` ごとに一度だけ失敗するアサートを一時的に入れて確かめる
  - C8: `save(&dir)` にしたテストが、`project_session.rs` 157〜165 行の `same_folder` の判定を外す変異 (`replaces_another_project` から `!...same_folder(...)` を除く) で失敗する
- [ ] **Step 5: コミット** — `test: 先送りしたテストとコメントの指摘を直す`
