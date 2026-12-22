# アイコンの画像

Utattemix のアイコン。 実行ファイルとウィンドウに使う。

| ファイル | 内容 |
| --- | --- |
| `icon.svg` | 元の絵。 一から描いた自作で、アプリと同じ MIT ライセンス ([LICENSE.md](../../../LICENSE.md)) で公開する |
| `icon.ico` | 実行ファイルに埋め込む。 16・20・24・32・40・48・64・256 の 8 つの大きさを 1 つずつ含む (`build.rs`) |
| `icon.png` | ウィンドウのアイコン。 256×256 (`main.rs`) |
| `make_icons.py` | `icon.svg` から `icon.ico` と `icon.png` を作り直す道具 |

## 作り直すとき

作り直すのは、`icon.svg` の絵を変えたときだけである。 普段のビルドと CI では作らない。 作り直した `icon.ico` と `icon.png` はコミットする。

### 使う道具

| 道具 | 版 | 入れ方 |
| --- | --- | --- |
| resvg (SVG を PNG に描く CLI。 MIT または Apache-2.0) | 0.51.0 | `cargo install resvg --version 0.51.0` |
| Python 3 (標準ライブラリだけを使う) | 3.12 で確かめた | 公式の配布から入れる |

どちらもだれでも手に入れられる。 `resvg` を PATH に通しておく。 リポジトリの依存には入れない。

### 手順

1. `icon.svg` を変える
2. リポジトリのルートで `python crates/vox-app/assets/make_icons.py` を実行する
3. `icon.ico` と `icon.png` の差分を確かめ、`cargo test -p vox-app icon_` が通ることを確かめる
4. `icon.svg`・`icon.ico`・`icon.png` をコミットする

`make_icons.py` は次のことをする。

1. `resvg -w N -h N icon.svg icon-N.png` で、8 つの大きさを 1 つずつ描く
2. 8 つの PNG を、PNG のまま `icon.ico` にまとめる (256 は、見出しの幅と高さで 0 と書く)
3. 256 の絵を、そのまま `icon.png` に写す

### 条件

- 大きさは 16・20・24・32・40・48・64・256 の 8 つ。 どれも正方形で、背景は透明
- 各大きさは、SVG から直接描く。 大きい画像を縮めたり、小さい画像を広げたりしない
- `icon.png` は 256×256 で、背景は透明

これらは `cargo test -p vox-app icon_` が確かめる。
