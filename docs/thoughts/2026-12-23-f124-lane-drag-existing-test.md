# レーンのドラッグを模した既存のテスト t7 の直し方 (#252, f124)

- 日付: 2026-12-23
- 対象: `crates/vox-app/src/app_tests/vocal_editor.rs` の `t7_the_same_value_and_a_drag_back_to_zero_push_no_version`

## 状況

手の印を加えると、このテストが落ちた。 テストは `Session::update_transaction` を 2 回呼んでレーンのドラッグを模し、0 に戻して確定すると版を積まないことを確かめている。 `update_transaction` は仮の版に重ねて適用するので、0 に戻しても手の印だけが残り、版が 1 つ積まれる。 本番のレーンのドラッグは、この Issue で `update_transaction_from_base` に替えた (f124 の「手の印」)。

## 選択肢

1. テストの呼び出しを `update_transaction_from_base` に替え、期待値は変えない
2. 呼び出しは変えず、期待値を「版が 1 つ増える」に替える

## 選んだもの

1。 このテストの目的は「ドラッグで 0 に戻したら版を積まない」ことを確かめることで、f124 もそれを求める。 模す呼び出しを本番に合わせれば、目的と期待値がそのまま残る。 2 は、本番のドラッグが通らない経路の振る舞いを固定するだけになる。
