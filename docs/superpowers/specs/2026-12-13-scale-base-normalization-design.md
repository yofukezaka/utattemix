# 揺れとドリフトの倍率の解析値を 1.0 にそろえる (design doc)

- 日付: 2026-12-13
- 対象: 保存形式の読み込み (vox-io) で、音符の揺れの倍率 (`modulation_scale`) とドリフトの倍率 (`drift_scale`) の解析値 (`base`) を 1.0 にそろえる
- 関連文書: [docs/tech-spec.md](../../tech-spec.md)、[f029 の feature doc](2026-12-12-f029-project-format-v2.md) (保存形式の版 2)、[f047 の feature doc](2026-12-12-f047-voice-renderer-psola.md) (`VoiceRenderer` と PSOLA)、[f051 の feature doc](2026-12-12-f051-note-selection-and-data.md) (保存形式の版 4)、[f060 の feature doc](2026-12-12-f060-key-and-auto-layer.md) (保存形式の版 5)
- 判断の記録: [2026-12-13-f047-final-review-minors.md](../../thoughts/2026-12-13-f047-final-review-minors.md) の Minor 3
- 関連 Issue: #100 (f047。 マージ済み)、#107 (f051。 版 4)、#115 (f060。 版 5)、#101 (f048。 依存しない)

## 背景

- #100 (f047) の最終レビューで、vox-render の `pitch_shift_curve` の変化量の式が `ドリフト × (ドリフトの倍率の有効値 − 1)` と `モジュレーション × (揺れの倍率の有効値 − 1)` であり、2 つの倍率の解析値 (`base`) が 1.0 であることを前提にしていると分かった。 式は f047 の目標のピッチカーブの定義 (「中心音高の有効値 + ドリフト × ドリフトの倍率の有効値 + モジュレーション × 揺れの倍率の有効値」) から元の F0 を引いたもので、仕様どおりである
- 一方、vox-model の `Note::has_render_edit` は `有効値 != base` で判定する (f047、phase2-render-foundation-design の合意要件 26)。 `base` が 1.0 でない音符では、`has_render_edit` が偽なのに変化量が 0 にならない
- 解析が作る音符の倍率の `base` は常に 1.0 で、今のアプリでは食い違いは起きない。 ただし、保存形式の読み込み (vox-io の `note_from_json`) は、1.0 以外の有限の `base` をそのまま読める。 手で書き換えたファイルを開くと、食い違いが起き得る
- [docs/tech-spec.md](../../tech-spec.md) の `### 音符（Note）` は、倍率の `base` を 1.0 と書いているが、読み込みで 1.0 にそろえることは書いていない

## 合意要件

1. 音符の揺れの倍率 (`modulation_scale`) とドリフトの倍率 (`drift_scale`) の解析値 (`base`) は、常に 1.0 とする。解析が作る音符は、今のとおり 1.0 を持つ。
2. `project.json` と `history.bin` の各版を読むとき、倍率の `base` が 1.0 以外の有限の値なら、1.0 にして開く。「開けない」にはせず、利用者への通知も出さない (`confidence` の範囲外の値を端に寄せる今の扱いと同じ)。 `manual` (と `auto`) の値は、読んだ値をそのまま残す。 `base` が `null` や有限でない値のときは、今のとおり不正として扱う。
3. 1.0 にそろえたプロジェクトを保存すると、`base` は 1.0 で書かれる。
4. `pitch_shift_curve` の式と、`Note::has_render_edit` の定義は変えない。1.0 にそろえることで、2 つの食い違いが起きなくなる。
5. tech-spec.md の `Note` の記述に、読み込み時に `base` を 1.0 にそろえることを書き加える。f029 と f047 は過去の記録なので書き換えない。
6. 1 つの feature (vox-io の読み込み) として Issue にする。#101 とは依存関係を持たない。

## 設計

各項目の検証項目は feature doc に書く。 本節は方針と、ほかの feature との関係を書く。

### 倍率の解析値の決まり (合意要件 1、4)

- 音符の `modulation_scale` と `drift_scale` の `base` は 1.0 とする。 これを `Note` の決まり (feature 間の契約) とし、`pitch_shift_curve` と `Note::has_render_edit` は、この決まりの下で一致する
- 解析が作る音符 (vox-core の解析の結果の反映) は今のとおり 1.0 を持ち、変えない
- `pitch_shift_curve` の式と `Note::has_render_edit` の定義は変えない

### 読み込みでそろえる (合意要件 2、3)

- そろえる処理は、`project.json` と `history.bin` が共通で通る音符の読み込み (vox-io の `note_from_json`。 `phrase_from_json` から呼ぶ) に置く。 この経路は移行 (`Migrations`) の後に通るので、どの版のファイルを読んでも当たる。 自動保存のセッションのフォルダからの復旧も同じ読み込みを通る
- 対象は `modulation_scale` と `drift_scale` の `base` だけとする。 同じ形の層を持つ `center` と `gain_db` の `base` はそろえない
- `base` が 1.0 以外の有限の値なら 1.0 にする。 `-0.0` と `0.0` も 1.0 にする。 「開けない」「編集履歴を読み込めなかった」にはせず、利用者への知らせも出さない。 `confidence` を 0.0 以上 1.0 以下に寄せる今の扱い (f029 の `### 読むときの検査`) と同じ扱いである
- `manual` は読んだ値のまま残す。 2 つの倍率の `auto` は、今の版 (版 3) でも f060 の版 5 でも `null` だけを読む決まりで、そろえる処理は触れない
- `base` が `null`・数でない・有限でない値のときは、今のとおり `project.json` の不正 (「開けない」)、`history.bin` の不正 (「編集履歴を読み込めなかった」) とする
- `history.bin` は、現在の版 (`versions[current]`) だけでなく、すべての版の音符をそろえる。 Undo・Redo で 1.0 以外の `base` が戻らないようにするためである
- `history.bin` の `versions[current]` と `project.json` の `document` が同じかの判定は、そろえた後の値で行う (`confidence` を寄せた後の値で比べる今の扱いと同じ)
- 開いただけでは、`project.json` と `history.bin` を書き換えない (原則 1)。 そろえても、ドキュメントの版は増えず (Undo の段が増えない)、「未保存の変更あり」にならない。 次の保存 (名前を付けて保存を含む) か自動保存で、`base` が 1.0 で書かれる (合意要件 3)。 `history.bin` のフレーズとトラックのハッシュは、そのときそろえた後の内容から求める (今の保存の決まりのとおり)
- そろえて変わるのは、手で書き換えたファイルの音符だけである。 アプリが保存したファイルの `base` は常に 1.0 なので、読んだ結果は変わらない。 `base` が 1.0 以外で `manual` のない音符は、倍率の有効値が `base` の値から 1.0 に変わる。 これは合意要件 2 で受け入れた結果である

### 文書 (合意要件 5)

- [docs/tech-spec.md](../../tech-spec.md) の `### 音符（Note）` に、倍率の `base` は常に 1.0 で、読み込みで 1.0 以外の有限の値を 1.0 にそろえることを書き加える
- f029 と f047 の feature doc は過去の記録として書き換えない。 `## 永続化`、glossary、ADR は変えない (ADR 0027 などの決定を覆さないため)

### ほかの feature との関係 (合意要件 6)

- 本 feature (f067) は、どの Issue にも依存しない。 #101 (f048) とも依存関係を持たない
- 承認済みで未実装の f051 (#107。 保存形式を版 4 にする) と f060 (#115。 保存形式を版 5 にし、`Layered` に `auto` を加える) は、同じ音符の読み込みのコードを変える。 依存は付けず、後からマージする側が、そろえる処理を消さずに合わせる。 そろえる処理は版ごとに分けず、版 4・版 5 のファイルを読むときにも当たる
- f060 は `Layered` に `auto` を加えるが、2 つの倍率の `auto` は常に `None` (`null`) なので、合意要件 2 の「`auto` はそのまま残す」と衝突しない

## 範囲外

- `pitch_shift_curve` の式と `Note::has_render_edit` の定義の変更 (合意要件 4)
- `center` と `gain_db` の `base` の扱い
- 1.0 以外の `base` を持つファイルを開いたときの、利用者への知らせ
- f029 と f047 の feature doc の書き換え

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| `pitch_shift_curve` の式を `有効値 − 解析値` に改める | f047 の目標のピッチカーブの定義 (「中心音高の有効値 + ドリフト × ドリフトの倍率の有効値 + モジュレーション × 揺れの倍率の有効値」) を変えることになる |
| `base` が 1.0 でないファイルを「開けない」にする | アプリが作らない値のために、手で書き換えたファイルを開けなくするのは過剰で、`confidence` を範囲の端に寄せる既存の扱いとも揃わない |
| `has_render_edit` を `有効値 != 1.0` で判定する | f047 と合意要件 26 (phase2-render-foundation-design) の判定の定義を変える |

## feature doc

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f067 | [2026-12-13-f067-scale-base-normalization.md](2026-12-13-f067-scale-base-normalization.md) | 読み込みで揺れとドリフトの倍率の `base` を 1.0 にそろえる、tech-spec の `Note` の記述 | なし |

## 合意要件の対応表

「テスト対象」は、[workflow-1-design-stage.md](../../rules/workflow-1-design-stage.md) の要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. 倍率の `base` は常に 1.0、解析は今のとおり 1.0 | f067 | `### 倍率の解析値の決まり` | 対象 (f067 の B1) |
| 2. 読むとき 1.0 以外の有限の `base` を 1.0 に、`manual` はそのまま、`null`・非有限は不正のまま | f067 | `### 読み込みでそろえる` | 対象 (f067 の B2〜B6) |
| 3. 保存すると 1.0 で書かれる | f067 | `### 読み込みでそろえる` | 対象 (f067 の B7) |
| 4. `pitch_shift_curve` と `has_render_edit` を変えず、食い違いが起きなくなる | f067 | `### 倍率の解析値の決まり` | 対象 (f067 の B8、B10) |
| 5. tech-spec の `Note` に書き加え、f029・f047 は書き換えない | f067 | `### 文書` | 対象 (f067 の B9) |
| 6. 1 つの feature、#101 と依存なし | f067 | `## feature doc`、`### ほかの feature との関係` | 対象外 (構成) |

## 登録 Issue

| feature-id | Issue |
| --- | --- |
