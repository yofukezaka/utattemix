# メニューと一覧の見た目の当て方 (#417)

- 日付: 2026-12-26
- 対象: `crates/vox-app/src/menu_style.rs`、`crates/vox-app/src/menu_items.rs`

## 開いているメニューバーの見出しの色

- 選択肢:
  1. `widgets.inactive` だけを `widgets.open` に替える (egui の `SubMenuButton` と同じ)
  2. `widgets.inactive` と `widgets.hovered` を `widgets.open` に替える
- 選んだもの: 2
- 理由: design doc は、開いている間の見出しを `#3A4050` としている。 1 では、開いた直後のポインターが見出しの上にある間、ホバーの色になる

## 開いているサブメニューの項目の色

- 選択肢:
  1. egui の `SubMenuButton` のまま (開いている間も、ポインターを重ねているとホバーの色)
  2. `menu_style::submenu_button` を置き、開いている間は `widgets.inactive` と `widgets.hovered` を `widgets.open` にする
- 選んだもの: 2
- 理由: design doc は、開いている部品を `#3A4050` としている。 egui は通常の見た目だけを開いている見た目に替えるので、1 ではポインターが項目の上にある間 (サブメニューを開く操作そのもの) はホバーの色になる。 見出しと同じ当て方を 1 つの関数にまとめる

## ドロップダウンの右の印の領域

- 選択肢:
  1. 全体の `icon_width` を今ここで 16 にする
  2. ボタンの中の領域は `icon_width` のままにし、その中央に 16x16 の領域の三角を描く
- 選んだもの: 2
- 理由: 共通の寸法を切り替えるのは Task 7。 三角は 11.2x7.2 で、今の 14 px の領域にも収まる。 Task 7 で `icon_width` が 16 になると、領域も 16x16 になる

## 選んでいる一覧の項目のフォーカスの色

- 選択肢:
  1. 一覧の項目を自前の部品にする
  2. egui の選択のボタンのまま、フォーカスがある項目だけ `selection.bg_fill` を押下の色に替える
- 選んだもの: 2
- 理由: egui は選択の色を状態の色より優先する。 2 は、動作、キーボード操作、読み上げを変えない

## メニューのチェックとラジオの項目

- 選択肢:
  1. egui の `Checkbox` / `RadioButton` を置き、印を上から描く
  2. 16x16 の空の領域を持つ `Button` を置いて印を描き、`widget_info` で役割とオン・オフを与える
- 選んだもの: 2
- 理由: 1 は、ほかの項目と同じ背景、高さ、余白にならない。 2 は、描画の関数 (`paint_check_mark`、`paint_radio_mark`) を部品と共有できる
