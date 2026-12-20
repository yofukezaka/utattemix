# ProbeSegment の解放で名前を先に記録し、s10 の間欠的な失敗をなくす (design doc)

- 日付: 2026-12-20
- 対象: vox-engine のテストの補助コード `crates/vox-engine/src/test_support.rs` の `ProbeSegment` (`impl Drop for ProbeSegment`)
- Phase: 2 (アプリのコードと Phase の機能に手を付けない。 `CLAUDE.md` の `現在の Phase：2` は変えない)
- 関連文書: [f048 の feature doc](2026-12-12-f048-segmented-playback.md) の 109 行 (S10 の検証項目)、[f049 の feature doc](2026-12-12-f049-live-switch-crossfade.md) の 79 行 (X9 の検証項目)

## 背景

行番号は main (298e17f) の時点の値である。

- #212 の実装の完了検証 (2026-12-20) で、`cargo test --workspace` の 1 回目に vox-engine の `engine::segment_list_tests::s10_a_rendered_element_is_freed_on_the_reclaim_thread` が 1 件失敗した。 失敗したのは `crates/vox-engine/src/engine/segment_list_tests.rs` 290 行の名前のアサートで、名前の置き場が `None` だった (期待値は回収スレッドの名前)。 再実行 (4018 passed / 0 failed) と、s10 だけの 5 回の実行ではすべて通った。 #212 の変更は Markdown だけで、コードは変わっていないので、#212 は原因ではない
- 原因: `crates/vox-engine/src/test_support.rs` の `impl Drop for ProbeSegment` (74〜85 行) は、76〜79 行で `dropped_on` (スレッドの ID) を書いてロックを放した後に、80〜83 行で別の `Mutex` の `dropped_name` (スレッドの名前) を書く。 s10 (`segment_list_tests.rs` 255〜294 行) は、288 行の `wait_until` で ID が `Some` になるのを待った直後に、290〜293 行で名前を確かめる。 回収スレッドが ID を書いてから名前を書くまでの間にテストのスレッドが読むと、名前が `None` になる
- `ProbeSegment` の名前を使うのは、`live_switch_tests.rs` の `probe_rendered` (448〜470 行) を通す x9 の 2 本 (473 行と 496 行の関数) と、s10 である。 x9 は名前そのものを待つため、この競合は起きない。 `probe_segment(` の呼び出しは `live_switch_tests.rs` 453 行 (ID は `_dropped_on` として捨てる) と `segment_list_tests.rs` 257 行の 2 つで、ID と名前の両方を読むのは s10 だけである
- `probe_track` (`test_support.rs` 88〜104 行) は `dropped_name: None` で作り、名前を記録しない。 使うのは `realtime_tests.rs` の rt2 (187 行) と rt7 (207 行) で、どちらも ID だけを読む
- 回収スレッドの名前は `crates/vox-engine/src/reclaim.rs` 78 行で付ける。 `test_support` は `crates/vox-engine/src/lib.rs` 16〜17 行で `#[cfg(test)]` のモジュールなので、`ProbeSegment` を直してもアプリ本体は変わらない

## 合意要件

1. `ProbeSegment` の解放では、スレッドの名前を記録してから、スレッドの ID を記録する。 ID が記録された時点で名前の記録が終わっていることを、コメントで示す
2. s10 のテストの確かめ方 (ID を待ってから名前とスレッドを確かめる) は変えない
3. アプリ本体のコード (回収スレッドなど) は変えない。 テストの補助コードだけを直す
4. 直した後に、`cargo test --workspace` が通ることを確かめる。 並列に実行しても s10 が失敗しないことも、繰り返し実行して確かめる。 何回繰り返すかは実装計画で決める
5. テストの修正なので、Issue の type は `test` とする。 Issue、worktree、PR を通して直す

## 設計

記録の順序の詳細、変えないもの、検証項目は [f102 の feature doc](2026-12-20-f102-probe-segment-drop-order.md) に書く。 本節は方針だけを書く。

- `ProbeSegment` の解放では、名前を記録してから ID を記録する (合意要件 1)。 ID を待つテストに「ID が見えたら、名前の記録は終わっている」を保証する。 保証は片方向で、名前が `Some` でも ID が `Some` とは限らない。 ID と名前の両方を見るテストは ID を待つ
- 順序を変えても、ロックが poisoned のときに解放 (Drop) が panic しない今の扱いは保つ (合意要件 1 の順序の変更に伴う不変。 回収スレッドの上で panic させない)
- s10 の本体とアプリ本体のコードは変えない (合意要件 2・3)。 変更はテストの補助コード `test_support.rs` に収める
- ユーザーから見える挙動、保存データ、`CLAUDE.md` の守るべき原則には影響しない
- Issue の type は `test` とし、Issue・worktree・PR を通して直す (合意要件 5)

## 範囲外

- s10 を、名前を待つ書き方に変えること (`## 検討した代替案` で却下した)
- `live_switch_tests.rs` の `Probe44100` (707〜734 行) の Drop。 名前だけを記録し、x8 (737 行) は名前そのものを待つ
- 回収スレッドの挙動 (`crates/vox-engine/src/reclaim.rs`) と `wait_until` の待ち時間
- `probe_segment`・`probe_track` のシグネチャの変更 (呼び出し側を変えないため)

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| s10 のテスト側だけを直す (s10 が `dropped_name` を待つ。 `live_switch_tests.rs` の x9 などと同じ書き方) | 変更は最小だが、部品の書く順序の落とし穴が残り、ID を待ってから名前を見る将来のテストで同じ失敗が起きうるため |

## feature doc

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f102 | [2026-12-20-f102-probe-segment-drop-order.md](2026-12-20-f102-probe-segment-drop-order.md) | `ProbeSegment` の解放で名前を記録してから ID を記録し、その保証をコメントで示す。 `cargo test --workspace` が通ることと、s10 を並列の繰り返し実行で確かめる | なし |

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. 名前を記録してから ID を記録し、その保証をコメントで示す | f102 | `## 設計` | 対象 (記録の順序)。 コメントは対象外 (コメントだけ) |
| 2. s10 の確かめ方を変えない | f102 | `## 設計` | 対象 |
| 3. アプリ本体のコードを変えず、テストの補助コードだけを直す | f102 | `## 設計`、`## 範囲外` | 対象 |
| 4. `cargo test --workspace` が通り、並列の繰り返し実行で s10 が失敗しないことを確かめる | f102 | `## feature doc` | 対象 |
| 5. Issue の type を `test` とし、Issue、worktree、PR を通して直す | f102 | `## 設計` | 対象外 (構成) |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f102 | #214 |
