# f214: ガイドの見出しを大きくし、①-3 と ①-4 の中身を題の左端にそろえる (feature doc)

- 日付: 2026-12-29
- design doc: [2026-12-29-guide-heading-indent-design.md](2026-12-29-guide-heading-indent-design.md)
- 対象: vox-app、`docs/`
- 依存: [f210](2026-12-29-f210-guide-small-sentences.md) (#460)、[f211](2026-12-29-f211-correction-strength-off.md) (#461)

## 目的

ガイドの大項目を見つけやすくし、手順の中身の左端をそろえる。 起動時の幅で 1 行に収まるように、強さの項目と ①-4 の説明を短くする。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | テスト対象 | 検証項目 |
| --- | --- | --- |
| A1. 見出しの大きさ | 対象 | H1 |
| A2. `任意` の大きさと色 | 対象 | H2 |
| A3. 開閉の印 | 対象 | H3、H4 |
| B1. 中身の左端 | 対象 | H5、H7 |
| B2. 起動時の幅、ボタンの余白、折り返し | 対象 | H6、H7 |
| C1. 強さの文言 | 対象 | H6、H8 |
| C2. ①-4 の説明 | 対象 | H6、H9 |

## 実装範囲

見た目と文言は design doc の `## 設計` を正本とする。 f210 と f211 がマージされた後の状態に対して直す。

- 対象のコードは、`crates/vox-app/src/guide.rs` の見出し、①-3、①-4 の描画と、`auto_correction.rs` の `CorrectionStrength`、`TimingStrength` の `label` である。 強さの割合 (`amount`) と、型と項目の名前 (`Weak`、`Normal`、`Strong`) は変えない
- `fonts.rs` の書体の順は変えない
- 右ペインの幅 (`app.rs` の `SIDE_PANE_DEFAULT_WIDTH` など)、ボタンの余白、`scale_slider.rs` のスライダーの下限は変えない

### 以前の feature からの意図した変更

次の前提を持つテストを直す。 場所は `crates/vox-app/src/app_tests/` で、main (3065768d) で調べた。 f210 と f211 がテストを変えるので、実装のときに検索し直す。

| 前提 | テスト |
| --- | --- |
| 印の `▾`、`▸` | `border_press.rs`、`disabled_reasons_rest.rs`、`export.rs`、`fonts_layout.rs`、`guide.rs`、`guide_manual_step.rs`、`layout_and_hints.rs`、`panes.rs`、`remaining_text.rs`、`rhea_layout.rs`、`rhea_unchanged.rs`、`usage_window.rs` |
| 強さの文言 | `auto_correction.rs`、`guide.rs`、`guide_correction_text.rs`、`guide_manual_step.rs`、`hover_hints.rs`、`layout_and_hints.rs`、`overwrite_manual.rs`、`remaining_text.rs`、`rhea_layout.rs`、`timing_correction.rs`、`src/auto_correction.rs` の単体テスト |
| ①-4 の説明の文 | `fonts_layout.rs`、`guide.rs`、`guide_correction_text.rs`、`guide_manual_step.rs`、`remaining_text.rs` |
| ①-4 の中身の左端と幅 | `guide_manual_step.rs` |

`license_window.rs` の `▾`、`▸` は、ガイドの印ではないので変えない。

### 文書

行番号は main (3065768d) の時点のものである。 f210 と f211 が同じ所を直すので、内容で探す。

| 文書 | 直す内容 |
| --- | --- |
| `docs/spec.md` 41、562、563 行 | 強さの項目の文言 |
| `docs/spec.md` 597 行 | ①-4 の説明の文 |
| `docs/design-system.md` 39 行 | 強さの項目の文言 |
| `docs/design-system.md` 96、97 行 | 16 px の一覧にガイドの段階の見出しと開閉の印を、12 px の一覧に `任意` を加える。 見出しの色を `TEXT` とする記述は、閉じている段階を除く |
| `docs/design-system.md` 108〜111 行 (`### 右ペイン`) | 手順の中身は題の左端から始めることと、段階の見出しの印の 2 字 (コードポイントを添える) |
| `docs/tech-spec.md` 890、892、893 行 | ①-3 の左端と、強さの項目の文言、読み上げの名前 |
| `docs/tech-spec.md` 898 行 | ①-4 の左端。 「題の丸の位置には揃えない」と、最小の幅でのスライダーの記述を改める |
| `docs/glossary.md` 279、280 行 | 強さの項目の文言 |
| コードのコメント (`fonts.rs`、`guide.rs`、`auto_correction.rs`) | 印の字、中身の左端、強さの項目の文言 |

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| H1 | 4 つの見出しが別ウィンドウの題と同じ大きさで出る。 色と行の高さは変わらない | 段階が開いているか閉じているか | A1 |
| H2 | `任意` が、`音符数` の文と同じ大きさの `WEAK_TEXT` で出る。 ② を開いても同じ | ② が開いているか閉じているか | A2 |
| H3 | 印が、開いているときは U+23F7、閉じているときは U+23F5 で、見出しと同じ大きさで出る。 段階を開閉しても、見出しの文字の左端は動かない | 段階が開いているか閉じているか | A3 |
| H4 | 日本語の書体の候補のどれを使っても、2 つの印を Segoe UI Symbol が描く | 日本語の書体の 4 つの候補 | A3 |
| H5 | ①-3 と ①-4 のすべての項目の左端が、手順の題の左端と一致する。 折り返した行、結果の文、直し方の文、知らせを含む。 ①-1、①-2、④-1 の中身の左端は変わらない | 項目が 1 行に入る幅 | B1 |
| H6 | 右ペインの起動時の幅とボタンの余白が変わらない。 その幅で、2 つの強さの 4 つの項目、2 つのボタン、①-4 の説明が、それぞれ 1 行に入る (Noto Sans JP と Segoe UI の環境) | 右ペインの起動時の幅 | B2、C1、C2 |
| H7 | 右ペインが最小の幅のとき、①-3 と ①-4 の入らない行が折り返し、文字がどれも切れず、右の余白の内側に収まる。 揺れの値も最大の桁数で収まる。 ボタン、チェックボックス、合わせる単位、揺れのスライダーを操作できる | 項目が 1 行に入る幅、揺れのスライダーが下限の長さになる幅、最小の幅 | B1、B2 |
| H8 | 2 つの強さの項目と読み上げの名前が、design doc の `### 文言` のとおりに出る。 `しない`、強さごとの割合、起動時の選択は変わらない | なし | C1 |
| H9 | ①-4 の説明が design doc の `### 文言` の文で出て、重ねたときの説明は変わらない | なし | C2 |

## 受け入れ条件

1. `## 検証項目` の H1〜H9 をすべて満たす
2. `### 文書` に挙げた箇所が実装に合っている

## 実装計画で決めること

- ①-3 と ①-4 の中身に、①-1、①-2、④-1 と同じ `status_body_ui` と `allocate_status_body` を使うか
- 見出しの大きさを `TextStyle::Heading` で渡すか、`theme.rs` の `HEADING_TEXT_SIZE` を公開して渡すか
- 強さを保存しないことを確かめるテスト (`app_tests/auto_correction.rs` の `PERSISTED_NEEDLES`) の語。 `弱` の 1 字は、保存したファイルの中身と偶然に一致しうるので、単純に置き換えない
- CI の環境の Segoe UI Symbol が印の 2 字を持つかを確かめる手順と、持たなかったときに H3、H4 と、ガイドを描くほかのテストをどう扱うか。 egui_kittest 0.38.0 は、字を持つ書体がないと既定で panic する (`src/builder.rs` の `missing_glyph_policy`)
- 直すテストの全一覧と、各検証項目の具体値

## 範囲外

- ガイドの直し方の文と知らせの大きさと色 (f210)、「しない」の追加と ①-3 の部品の並び (f211)
- design doc の `## 範囲外` に挙げたもの
