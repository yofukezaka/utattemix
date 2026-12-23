# 0001: GUI に eframe / egui を使い、GUI テストに egui_kittest を使う

- 日付: 2026-12-10
- 改訂: 2026-12-12 (「個別に判断」区分のライセンスを例外で許可する形に改めた。 #106)
- 改訂: 2026-12-24 (eframe の `persistence` feature を有効にした。 #340)
- 対象クレート: eframe, egui_kittest
- 状態: 採用
- 例外で許可するライセンス: OFL-1.1 (epaint_default_fonts)
- 例外で許可するライセンス: Ubuntu-font-1.0 (epaint_default_fonts)

## 確認した項目

### Windows 対応状況と Rust との互換性

- eframe 0.38.0 と egui_kittest 0.38.0 は、Windows (x64) で動く。 eframe は winit と wgpu (Windows では DirectX 12 などのバックエンド) でウィンドウを開き、描画する。
- 両クレートの `rust-version` は 1.95 で、`rust-toolchain.toml` の 1.100.1 で動く。 `edition` は 2024 で、ワークスペースと同じである。
- egui は `eframe::egui` の再エクスポートを使い、vox-app の直接の依存にしない。 egui のバージョンは eframe が決める。 egui_kittest も同じ 0.38 系で、egui 本体と版を揃える必要がある。

### メンテナンス状況

- 同じリポジトリ (emilk/egui) のクレートで、版を揃えてリリースされる。 eframe 0.38.0 は 2026-12-01、0.37.0 は 2026-10-15、0.36.2 は 2026-09-08 で、1〜2 か月ごとにリリースされている (crates.io の記録)。
- eframe のダウンロード数は 2800 万を超える。 egui_kittest も約 295 万で、egui 本体のテストに使われている。
- 0.x の間はリリースごとに API が変わる。 egui の更新は Cargo.toml の版指定 (`0.38`) と Cargo.lock で止め、更新するときにコードを直す。

### ライセンス

- eframe、egui_kittest、egui の各クレートは `MIT OR Apache-2.0` で、MIT のままアプリを配布できる。
- `cargo deny check licenses` が、7 つの許可済みライセンス (`MIT`、`Apache-2.0`、`BSD-2-Clause`、`BSD-3-Clause`、`ISC`、`Zlib`、`Unicode-3.0`) にないものとして報告したのは、egui の既定のフォントを持つ `epaint_default_fonts` 0.38.0 の 1 件だけだった。 そのライセンス表記は `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` である。
  - `OFL-1.1` (SIL Open Font License 1.1) は、クレートの `fonts/OFL.txt` が示すもので、同梱するフォントのうち `NotoEmoji-Regular.ttf` (Noto Emoji) に当たる。 フォントを単体で販売しないことなどを条件に、再配布を認める。
  - `Ubuntu-font-1.0` (Ubuntu Font Licence 1.0) は、クレートの `fonts/UFL.txt` が示すもので、`Ubuntu-Light.ttf` に当たる。 ライセンス文書を一緒に配布することなどを条件に、再配布を認める。
  - 同梱するほかのフォント (`Hack-Regular.ttf` は MIT、`emoji-icon-font.ttf` と `egui-icons.ttf` は MIT) は、許可済みの `MIT` に当たる。
  - どちらも `docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分には当たらない。 フォントのファイルを改変せずにバイナリに含めて配布し、インストーラーと配布 ZIP の THIRD-PARTY-NOTICES にライセンス表記を含める。
- `docs/superpowers/specs/2026-12-09-f002-workspace-foundation.md` の `### ライセンス検査` は、GUI ライブラリの既定のフォント (欧文の描画と、システムフォントが見つからないときに使うもの) を外さないと定めている。 そのため feature を無効にして外す道は取らず、上の 2 つの識別子を、`deny.toml` の例外 (`[[licenses.exceptions]]`) で epaint_default_fonts にだけ許可する。
- 許可を `allow` 全体ではなく例外のクレートに限るのは、あとから推移的に入るクレートが、ADR なしにこのライセンスで `cargo deny check licenses` を通らないようにするためである ([「個別に判断」区分のライセンスをクレートごとに許可する](../superpowers/specs/2026-12-12-license-exceptions-design.md))。
- 上の 7 つにない識別子は、この 2 つだけである。 GPL・AGPL を含む依存はなかった。

### 処理速度と音質

- 音質には関係しない。 音声処理は GUI のスレッドでは行わない (`docs/tech-spec.md` の `## スレッド設計`)。
- 描画は wgpu で GPU に任せる。 波形とピッチ編集画面は egui の Painter で描き、表示範囲外は描かない (`docs/tech-spec.md` の `## GUI の実装`)。 10 分程度の音源で操作が重くならないことは、後の feature で確かめる。

### 既存ライブラリとの競合

- 現時点のワークスペースに、競合する GUI ライブラリはない。
- eframe の feature は、使う最小の組にした。 `wgpu` (描画バックエンド) と `default_fonts` (既定のフォント) だけを有効にし、既定で有効な次は無効にしている。 (`persistence` は後で有効にした。 下の `## 改訂 (2026-12-24、#340)`)
  - `glow`: OpenGL の描画バックエンド。 wgpu だけを使う。 追加の依存 (glutin など) を避ける。
  - `accesskit`: スクリーンリーダー対応。 Phase 1 の範囲外である。
  - `system_fonts`: eframe がシステムフォントを自動で探す機能。 vox-app は、読み込む候補と順序を feature doc で決めているため、自前で読み込む。
  - `clipboard`、`links`、`wayland`、`x11`、`web_screen_reader`: Windows の Phase 1 では使わない。
- egui_kittest は dev-dependencies のみで、feature を有効にしない。 `eframe` feature (`eframe/accesskit` も有効にする) は使わず、`Harness::builder().build_ui` で描画関数を直接動かす。
- 必要になった feature は、そのときに ADR を追記して有効にする。

### 未成熟・実験的な場合のリスクと撤退方法

- egui は 0.x で、リリースごとに破壊的な変更がある。 eframe 0.38 の `App` トレイトは、描画を `update` ではなく `ui` (`&mut egui::Ui` を受け取る) で実装する。 以前の版の例は参考にならないことがある。
- リスクへの対処は、版を固定すること、API を使う箇所を vox-app の GUI 層に閉じること、GUI テストで退行を検出することである。
- 撤退方法は、GUI を vox-app の中だけに置き、vox-core の公開 API だけに依存させているため (`docs/tech-spec.md` の `## 全体構成`)、vox-app を別の GUI ライブラリで書き直す形になる。 音声処理と編集ロジックは影響を受けない。

## 決定

- GUI に eframe 0.38 (wgpu、既定のフォント) を使う。 egui は `eframe::egui` の再エクスポート経由で使う。
- GUI テストに egui_kittest 0.38 を、vox-app の dev-dependencies として使う。
- 既定のフォントのライセンス `OFL-1.1` と `Ubuntu-font-1.0` を、`deny.toml` の例外で epaint_default_fonts にだけ許可する。

## 改訂 (2026-12-24、#340)

eframe の `persistence` feature を有効にする。 ウィンドウとペインの配置の記憶 (`docs/tech-spec.md` の `## 永続化`) で、ファイルの読み書きと、ウィンドウを前の位置に戻すことを eframe に任せるためである。

- `persistence` は、`egui-winit/serde`、`egui/persistence`、`ron`、`serde` を有効にする (eframe 0.38.0 の `Cargo.toml`)。
- `Cargo.lock` に新しく増えるクレートは、推移的な依存の `ron` 0.12.3、`typeid` 1.0.3 (`ron` が使う)、`enumn` 0.1.14 の 3 つで、いずれも `MIT OR Apache-2.0` である (各クレートの `Cargo.toml` の `license`)。 `enumn` はビルドのときだけ使う proc-macro で、egui の serde 対応が `accesskit/serde` を経由して引き込む (eframe の `accesskit` feature は無効のままである)。 `deny.toml` は変えない。 `THIRD-PARTY-NOTICES.txt` には `ron` と `typeid` が増える。
- egui 系の版は 0.38.0 のまま上げない。
- 比べた案: ウィンドウの位置と大きさを自前で保存する。 却下した。 モニターや表示倍率の処理も自作になり、不具合が出やすい。
- 撤退するときは、feature を外し、`window_layout.ron` の読み書きとウィンドウの復元を自前で書く。
