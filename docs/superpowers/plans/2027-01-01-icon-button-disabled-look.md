# 押せないアイコンのボタンの見た目 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** 押せないアイコンのボタンを、色を変えずに 1 回だけ薄く (不透明度 0.5) 描く。

**Architecture:** 共通の部品 `named_button` の `place` が、無効 (ボタン自体か親の `Ui`) のときに通常の状態の色を選び、薄さは egui の `Ui::disable` に 1 回だけ掛けさせる。 `再生` と `一時停止` は `toolbar.rs` が自分で橙を選ぶので、そこで無効のときの橙を固定する。

**Tech Stack:** Rust、egui / eframe 0.38.0、egui_kittest

**Spec:** [feature doc f253](../specs/2027-01-01-f253-icon-button-disabled-look.md)、[design doc](../specs/2027-01-01-icon-button-disabled-look-design.md)、Issue #539

## Global Constraints

- `named_button::show` と `show_toggle` の引数と戻り値を変えない
- 押せる条件、吹き出し、押せない理由、読み上げ、キー操作、ボタンの位置と大きさ、押せるときの色を変えない。 前からあるテストの期待値を変えない
- 変える本番コードは `crates/vox-app/src/named_button.rs` と `crates/vox-app/src/toolbar.rs` だけとする。 `app.rs`、`docs/design-system.md`、依存ライブラリは変えない
- テストの期待値は literal で書き、本番コードの関数や `theme` の定数で計算しない
- テストは色だけを見て、文字の形や幅によらない (CI の書体は手元と違う)
- `Scene` と `Fixture` に `button_fill`・`symbol_color` という名前のメソッドを足さない (#495 のブランチが `Scene` に足しており、衝突する)

## 「実装計画で決めること」への答え

- **テストの置き場所**: 部品の状態の組は `named_button.rs` の `#[cfg(test)] mod tests`。 画面のテスト (T1〜T5) は新しい `crates/vox-app/src/app_tests/icon_button_disabled.rs` (`app_tests.rs` に `mod icon_button_disabled;` をアルファベット順で足す)
- **色の具体値** (薄い色は egui の `gamma_multiply(0.5)` の結果で、`from_rgba_premultiplied` の値):

| 何の色 | 押せる | 薄い |
| --- | --- | --- |
| 通常の背景 | `#2A2F3A` | `(21, 24, 29, 128)` |
| 通常の記号 | `#E6E8EE` | `(115, 116, 119, 128)` |
| オンの背景 | `#5A3B1F` | `(45, 30, 16, 128)` |
| オンの記号、`再生`・`一時停止` の橙の丸 | `#FF9F45` | `(128, 80, 35, 128)` |
| `再生`・`一時停止` の記号 | `#14161B` | `(10, 11, 14, 128)` |
| ホバーの背景 | `#323744` | 出ない |
| 押下とフォーカスの背景 | `#3A4050` | 出ない |

  値が実際の描画と違ったら、egui 0.38.0 の丸めを確かめてから直し、報告に書く。 色そのものを変えて合わせない
- **記号の色の読み取り**: 背景と重なる四角 (`near`) を除き、ボタンの領域の中にある、透明でない図形の色を集めて重複を除く。 `Shape::Path` は塗りと線の色 (`ColorMode::Solid`)、`Shape::LineSegment` は線の色、`Shape::Rect` は塗り、`Shape::Text` は文字の mesh の最初の頂点の色 (`galley.rows[0].row.visuals.mesh.vertices[0].color`。 不透明度を掛けた後の色)。 背景は `test_shapes::corners_at` の塗りを描いた順に読む (`再生` と `一時停止` は灰色と橙の 2 枚)
- **橙の固定**: `paint_button_icon` で、押下の判定を `response.enabled() && response.is_pointer_button_down_on()` にする (`hovered()` は無効なら egui が必ず偽にする)
- **終了の待ちの場面**: `app_tests/vocal_separation.rs` の `Setup`・`Scene`・`stop_the_shutdown` を使う。 `一時停止` は、`toolbar::show` を無効の `Ui` に直接描く小さな画面で確かめてよい
- **#495 の補助との重複**: 本 Issue の補助は、新しいテストのファイルの中の私有の関数にする。 #495 の補助は移さない

## Review Focus

どれも Task 1 のテストに含める。

1. フォーカスのあるボタンが押せなくなる: フォーカスの背景 (`#3A4050`) が残らず、通常の色で薄くなる
2. 押したまま押せなくなり、その後で離す: クリックが起きない
3. 押せない状態から押せる状態に戻る: 薄さが残らず、元の色に戻る
4. 親もボタン自体も無効で、`ループ再生` がオン: オンの色で 1 回だけ薄い
5. 終了の待ちの間の吹き出し: 直す前と同じ出方のまま

---

### Task 1: 押せないときの色と薄さを直す

**Files:**
- Modify: `crates/vox-app/src/named_button.rs` (`place`、`show` の doc コメント、`mod tests`)
- Modify: `crates/vox-app/src/toolbar.rs` (`paint_button_icon`、`icon_button` の doc コメント)
- Modify: `crates/vox-app/src/app_tests.rs` (`mod` の 1 行)
- Create: `crates/vox-app/src/app_tests/icon_button_disabled.rs`

**Interfaces:**
- Produces (#495 が使う): `named_button::show` / `show_toggle` のシグネチャは今のまま。 ボタン自体か親が無効なら、`paint` に渡る色は通常の状態の色 (オンならオンの色)、painter は 1 回だけ薄くしたもの

- [ ] **Step 1: `named_button.rs` の単体テストを書く**

ボタン 1 つの画面 (`theme::apply` を掛ける)。 状態は、ボタン自体の可否、親の可否 (`ui.disable()`)、切り替え (なし・オフ・オン)。 `paint` は受け取った色で四角を 1 つ描き、その色を読む。

| テスト名 | 確かめること |
| --- | --- |
| `disabled_colors_are_the_normal_ones_faded_once` | 無効の 3 組 (自体だけ、親だけ、両方) × 切り替えの 3 通りで、背景と記号が上の表の「薄い」色。 直前に、両方とも有効なら「押せる」色 |
| `the_pointer_and_the_focus_do_not_change_a_disabled_button` | 無効の 3 組 × 切り替えの 3 通りで、重ねる、押し続ける、有効の間にフォーカスを得てから無効になる、のどれでも色が同じ |
| `a_press_held_while_it_becomes_disabled_keeps_the_normal_colors` | 有効の間に押し (背景 `#3A4050`、オンは `#5A3B1F`)、押したまま自体だけ・親だけ・両方を無効にすると薄い通常の色になる。 離してもクリックが起きない。 有効に戻すと元の色に戻る |
| `enabled_colors_follow_the_state` | 有効のときの通常・ホバー・押下・フォーカスの背景が `#2A2F3A`・`#323744`・`#3A4050`・`#3A4050`、オンはどれも `#5A3B1F` (直す前から通る。 変異で確かめる) |

- [ ] **Step 2: 画面のテストを `icon_button_disabled.rs` に書く**

| テスト名 | 確かめること |
| --- | --- |
| `t1_undo_and_redo_keep_their_colors_without_history` | 履歴 0 件で両方とも薄い通常の色。 1 件読み込むと `元に戻す` が押せる色、`やり直す` は薄いまま。 元に戻すと逆になる |
| `t1_a_drag_does_not_change_the_colors_of_undo_and_redo` | 履歴のない側は薄い通常の色、ある側は押せる色で、`begin_transaction` の前、途中、終えた後のどれでも変わらない (押せる条件は履歴の有無だけで決まる。 [判断の記録](../../thoughts/2027-01-01-undo-availability-during-drag.md)) |
| `t2_all_nine_buttons_are_faded_once_while_closing` | 待ちに入る前は押せる色 (履歴のない側は薄い)、入った後は 9 つとも薄い通常の色。 `元に戻す` だけが押せる履歴と、`やり直す` だけが押せる履歴の 2 場面 |
| `t3_the_loop_button_keeps_its_on_colors_while_closing` | ループ再生のオンとオフの 2 場面で、待ちに入る前と後 |
| `t4_a_button_held_while_closing_starts_has_the_normal_colors` | 9 つのボタン (と、オンの `ループ再生`) を 1 つずつ、押したまま待ちに入れ、薄い通常の色になる。 `元に戻す`・`やり直す` は押せる履歴で押す。 押している間の色 (待ちに入る前) も見る |
| `t4_the_pause_button_keeps_the_normal_orange_while_disabled` | `再生` と `一時停止` を押したまま `Ui` を無効にすると、橙が `(128, 80, 35, 128)`、記号が `(10, 11, 14, 128)` |
| `t4_the_pointer_over_a_button_does_not_change_it_while_closing` | 待ちの間に 9 つのボタンに重ねる・押すを行っても、色が同じ |
| `t5_hints_and_names_while_closing_are_unchanged` | 待ちの間の 9 つのボタンの吹き出しの行と、読み上げの名前・無効かどうか。 期待値は、本番コードを直す前に動かして得た値を literal で書く (変異で確かめる) |

- [ ] **Step 3: RED を確かめる**

Run: `cargo test -p vox-app named_button` と `cargo test -p vox-app icon_button_disabled`
Expected: `disabled_colors_...`、`the_pointer_and_...`、`a_press_held_...`、`t1_...` の 2 つ、`t2_...`、`t4_a_button_held_...`、`t4_the_pause_...` が、色のアサーションで落ちる。 `enabled_colors_...`、`t3_...`、`t5_...` は直す前から通ってよい。 `t4_the_pointer_over_...` はどちらでもよい。 前から通るテストは Step 5 で変異を入れて確かめる

- [ ] **Step 4: 直す**

`place`:
- `child.disable()` は、ボタン自体が無効で、かつ子がまだ有効 (`child.is_enabled()`) のときだけ呼ぶ
- 色は、子が有効なら今と同じ `interact_selectable`、無効なら `visuals().widgets.inactive` を使い、オンなら `weak_bg_fill` と `fg_stroke` を `visuals().selection` の `bg_fill` と `stroke` に替える
- `Sense`、`widget_info`、吹き出しの分岐は、今のまま `availability` で決める
- `show` の doc コメントの「無効の見た目」を、通常の色のまま 1 回だけ薄く描くこと、親が無効のときも同じであること、`paint` は自分で薄くせず、応答を見て色を選ぶなら無効の間は通常の色を選ぶこと、に直す

`paint_button_icon`: 上の「橙の固定」のとおり。 `icon_button` の doc コメントに、押せない間は通常の橙であることを足す

- [ ] **Step 5: GREEN と変異を確かめる**

Run: `cargo test -p vox-app` → すべて通る。 前から通っていたテストは、それぞれ 1 か所の変異 (例: オンの色を通常の色にする、吹き出しの分岐を子の可否で決める、ホバーの色を通常の色にする) で落ちることを確かめて戻す

- [ ] **Step 6: 検査してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
コミット: `fix: 押せないアイコンのボタンを、色を変えずに 1 回だけ薄くする (#539)`

### Task 2: 完了検証 (オーケストレーター。 ファイルは変えない)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses`
- [ ] `docs/design-system.md` の `### 部品の状態`・`### フォーカスの示し方`・`### アイコンと記号のボタン` が、変えないまま実装に合うことを読んで確かめる
