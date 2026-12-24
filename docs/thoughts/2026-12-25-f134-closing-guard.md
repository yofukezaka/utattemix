# 終了の途中の `判定する` を、専用の条件で止めるか (#262)

- 日付: 2026-12-25
- 対象: ガイドの ①-1 の `判定する` (`crates/vox-app/src/app.rs`)

## 選択肢

1. `VoxApp` で `flow.closing` を見て、`can_start` を偽にし、押された結果も捨てる (①-3 の補正のボタンと同じ二重の守り)
2. 専用の条件を置かず、`draw` が終了の途中に画面全体を無効にする `ui.disable()` に任せる

## 選んだもの

2。

## 理由

- 閉じる要求を受け入れるフレームでも、終了の状態は `Waiting` か `Done` になっていて、`ui.disable()` が効く。1 の条件を足して外しても、テストの結果は変わらなかった (どのテストも落とせないコードになる)
- `ui.disable()` を外す変異では、終了の途中の 2 つのテストが落ちる (`j11_the_analyze_button_is_disabled_while_closing`、`j11_a_press_in_the_frame_of_the_close_request_does_not_start`)
- 「補正」メニューの「テンポとキー」は、ほかの項目と同じく `run_menu_outcome` の `closing` の filter を通る
