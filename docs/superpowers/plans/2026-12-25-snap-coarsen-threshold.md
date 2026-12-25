# 粗い単位に切り替わる境を 8 px に下げる Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符の左右のドラッグが粗い単位に切り替わる境を、線の間隔 12 px から 8 px に下げる (Issue #400)。

**Architecture:** `crates/vox-app/src/beat_snap.rs` の `MIN_LINE_SPACING_PX` の値だけを変える。 計算の手順は変えない。 単体テストの境を新しい値に直し、画面の操作のテストを 1 つ足し、文書の値を合わせる。

**Tech Stack:** Rust (vox-app)。 依存は増やさない。

**Spec:** `docs/superpowers/specs/2026-12-25-f184-snap-coarsen-threshold.md` (検証項目 C1〜C6)。 design doc は `docs/superpowers/specs/2026-12-25-snap-coarsen-threshold-design.md`。

## Global Constraints

- 境は線の間隔 8 px。 ちょうど 8 px なら切り替わらない。 6 つの単位と、粗くしていく途中のすべての段に共通
- `SNAP_DISTANCE_PX` (8 px) と `FULL_DISTANCE_SPACING_PX` (24 px) は変えず、境の定数とまとめない。 比較の許容 1e-6 px も変えない
- 吸い付く距離: 使う単位の線の間隔が 24 px 以上なら 8 px、それより狭ければ間隔の 3 分の 1
- 粗くする順、`合わせる単位` の部品と初期値、描く線、自動補正は変えない
- 直す既存のテストは、feature doc の `### 以前の feature からの意図した変更` に挙げた `beat_snap.rs` の単体テストに限る。 ほかの既存のテストの期待値は変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない
- 識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <日本語の要約>`

## 計画で決めたこと

`## 実装計画で決めること` への答え。

- **C1・C3 の具体値**: 今の単体テストと同じ 120 BPM・4/4。 線の間隔が 8 px になる拡大率は、`32分` 128、`16分3連` 96、`16分` 64、`8分3連` 48、`8分` 32、`4分` 16 px/秒。 境の外側は 0.1 px/秒 小さい値とする
- **C2 の具体値と置き場所**: `app_tests/snap_unit.rs` に置く。 114 BPM で、ドラッグの途中に Ctrl+ホイールで縮める (同じファイルの `u5_…` と同じ操作。 押した点からの差だけで位置が決まり、表示の始まりの位置に左右されない)
- **U3 のテスト**: まとめずに、改名して残す。 f179 の検証項目 U3 との対応をたどれるようにするためである
- **区切りのテスト**: 期待値ではなく拡大率を変える。 期待値だけを直すと、`16分` の場面で区切りごとに単位が分かれることを確かめられなくなる。 64 px/秒 (両方 16 分) と 63.9 px/秒 (前だけ 8 分) を使う

## Review Focus

- `8分3連` から `4分` に切り替わった直後の 3 連の線の位置: 4 分の線に合う (C1 のテストで確かめる)
- `32分` を選んで縮めたとき: `16分` を選んだときと同じ線に合う (C2 のテストで確かめる)

ほかに、テストのない入力で問題になりそうなものは見つからなかった。

---

### Task 1: 境を 8 px に下げる

**Files:**
- Modify: `crates/vox-app/src/beat_snap.rs` (定数、先頭の文書コメントに f184 を足す、単体テスト)
- Test: `crates/vox-app/src/app_tests/snap_unit.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: 単体テストを新しい境に直す**

`u2_each_unit_keeps_its_lines_down_to_12_px_and_then_gets_one_step_coarser` を `u2_each_unit_keeps_its_lines_down_to_8_px_and_then_gets_one_step_coarser` に改名し、表に「わずかに小さい拡大率で、その単位だけの線の位置から合う線」の列を足す。 `limit` では `own` に合い、`limit - 0.1` では `own` の位置から 4 列目に、`coarser` の位置から `coarser` に合う。

```rust
// (単位, 線の間隔が 8 px になる拡大率, その単位だけの線, 1 段粗くなるとその位置で合う線, 1 段粗い単位の線)
(ThirtySecond, 128.0, 1.0625, None, Some(1.125)),
(SixteenthTriplet, 96.0, SIXTEENTH_TRIPLET, None, Some(EIGHTH_TRIPLET)),
(Sixteenth, 64.0, 1.125, None, Some(1.25)),
// 4 分の線の間隔は 24 px をわずかに切り、距離 (3 分の 1) が 3 連の線の位置に届く
(EighthTriplet, 48.0, EIGHTH_TRIPLET, Some(1.0), Some(1.5)),
(Eighth, 32.0, 1.25, None, Some(1.5)),
(Quarter, 16.0, 1.5, None, None),
```

`u2_32nd_and_16th_triplets_get_coarser_step_by_step_down_to_quarters` の値:

```rust
// 32分 → 16分 (64 px/秒以上) → 8分 (32 以上) → 4分 (16 以上) → なし
(64.0, 1.125, Some(1.125)), (64.0, 1.0625, None), (63.9, 1.125, None), (63.9, 1.25, Some(1.25)),
(32.0, 1.25, Some(1.25)), (31.9, 1.25, None), (31.9, 1.5, Some(1.5)),
(16.0, 1.5, Some(1.5)), (15.9, 1.5, None),
// 16分3連 → 8分3連 (48 px/秒以上) → 4分 (16 以上。 8分は通らない) → なし
(48.0, EIGHTH_TRIPLET, Some(EIGHTH_TRIPLET)), (47.9, EIGHTH_TRIPLET, Some(1.0)), (47.9, 1.25, None),
(47.9, 1.5, Some(1.5)), (16.0, 1.5, Some(1.5)), (15.9, 1.5, None),
```

`u2_sections_choose_their_unit_separately` の `16分` の場面 (`32分` の場面は変えない):

```rust
// 64 px/秒の 16分: 前 (8 px) も後ろ (16 px) も 16 分
assert_near(&grid, Sixteenth, 64.0, 1.125, Some(1.125));
assert_near(&grid, Sixteenth, 64.0, 4.25, Some(4.25));
// 63.9 px/秒の 16分: 前だけ 8 分になる
assert_near(&grid, Sixteenth, 63.9, 1.125, None);
assert_near(&grid, Sixteenth, 63.9, 1.25, Some(1.25));
assert_near(&grid, Sixteenth, 63.9, 4.25, Some(4.25));
```

`u3_16th_lines_attract_down_to_half_the_zoom_of_24_px` を `u3_16th_lines_attract_down_to_a_third_of_the_zoom_of_24_px` に改名し、64.0 で `Some(1.125)`、63.9 で `None` にする。

`u4_the_distance_is_a_third_of_the_spacing_under_24_px` の表に `(64.0, 8.0 / 3.0)` を足し、コメントの間隔に 8 px を足す。

- [ ] **Step 2: 画面の操作のテストを足す**

`app_tests/snap_unit.rs` に `c2_two_zoom_steps_out_keep_16th_lines_and_the_third_uses_8th_lines` を足す。 先頭の文書コメントに f184 の C2 を足す。 `16分` と `32分` の両方で、次を確かめる。

- 場面: `lone` に `Command::SetTempoBpm { at: Seconds(0.0), bpm: 114.0, keep_beats: false }`。 単位は `choose_unit` で選ぶ
- `press_x(115.0)`、`move_to_x(121.0)` の後、`lines(1.0, CTRL)` を 2 回。 前提として拡大率が 70.710_678 px/秒 (`assert_close`)
- `move_to_x(126.0)`: 16 分だけの線 (1184.21 ms) まで約 2 px (距離は約 3.1 px)。 `timing_of` は `Some((56_842, 14_400))`、吸い付いた線は 1 本
- もう 1 回 `lines(1.0, CTRL)`。 前提として拡大率が 59.460_356 px/秒
- `move_to_x(126.0)`: 16 分だけの線のすぐそば (約 0.05 px) だが合わない。 `timing_of` は `Some((56_880, 14_400))`、吸い付いた線はない
- `move_to_x(132.0)`: 8 分の線 (1315.79 ms) まで約 1.8 px。 `timing_of` は `Some((63_158, 14_400))`、吸い付いた線は 1 本

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p vox-app snap`
Expected: Step 1 の U2 の 3 つと U3・U4 と、Step 2 のテストがアサーションで失敗し、ほかは通る

- [ ] **Step 4: `MIN_LINE_SPACING_PX` を `8.0` にする**

`SNAP_DISTANCE_PX` と値は同じだが別の量であることを、定数のコメントに 1 文で書く。

- [ ] **Step 5: 文書を直す**

- `docs/spec.md` 321 行: 「12 px 未満」「12 px 以上」を 8 px に。 322 行: 「12 px 以上 24 px 未満」を「8 px 以上 24 px 未満」に
- `docs/tech-spec.md` 762 行: `MIN_LINE_SPACING_PX`（12 px）を（8 px）に
- `docs/glossary.md` 140 行の「12 px 未満」、150 行の「12 px 以上 24 px 未満」と「12 px 未満」を 8 px に

- [ ] **Step 6: 検査を通す**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて exit 0、`FAILED` なし

- [ ] **Step 7: コミットする**

`feat: 粗い単位に切り替わる境を 8 px に下げる (#400)` の 1 コミットにする。
