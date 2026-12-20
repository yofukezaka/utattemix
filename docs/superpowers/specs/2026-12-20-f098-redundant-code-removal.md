# f098: 冗長な処理と重複したチェックを消す (feature doc)

- 日付: 2026-12-20
- design doc: [2026-12-20-deferred-review-minors-design.md](2026-12-20-deferred-review-minors-design.md)
- 対象クレート: vox-core (開発用の `dev::shift_vocal`、波形ピーク)、vox-app (波形の描画のコメントだけ)
- 依存: なし

## 目的

#183・#186 のコードレビューで先送りした、冗長な `.max(1)`、`select_zoomed_source` と `select_level` で重複したチェック、`fill_empty_columns` のコメントの食い違いを直す。 どの入力でも結果は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。 コメントだけの項目は振る舞いを変えないので (a) の対象外とし、確かめられるように検証項目を置く。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 8. #183 の `.max(1)` (2 か所) を消す | `### #183: .max(1)` | 対象 | D1、D4 |
| 9. #186 の重複したチェックをなくし、`fill_empty_columns` のコメントを直す | `### #186: 重複したチェック`、`### #186: fill_empty_columns のコメント` | 対象 (重複したチェック)。 コメントは対象外 (コメントだけ) | D2、D3、D5 |
| 10. 8〜9 では挙動を変えない | `### 変えないもの` | 対象 | D1、D2、D4 |
| 15. ユーザーから見える挙動を変えない (f098 の部分。 ほかの feature に依存しない) | `### 変えないもの`、ヘッダーの「依存」 | 対象 (挙動を変えない部分)。 依存は対象外 (構成) | D2、D4 |

## 実装範囲

行番号は main (66c116a) の時点の値である。

### #183: .max(1)

- `crates/vox-core/src/dev/shift_vocal.rs` の 2 か所の `.max(1)` を消す
  - 184 行 (`render` の `let channels = usize::from(prepared.channels).max(1);`)。 179 行の `assert!(prepared.channels > 0, ...)` が通った後なので、`.max(1)` は常に結果を変えない
  - 167 行 (`MemorySource::frames` の `usize::from(self.channels).max(1)`)。 `MemorySource` は private で `render` だけが作り、作る前に上の assert を通る。 この前提は 150〜152 行の SAFETY コメントに書いてある
- チャンネル数が 0 のときに `render` が panic すること (179 行の assert と、529 行の `render_panics_when_the_channel_count_is_zero`) は変えない
- `dev::shift_vocal` は開発用で、アプリからは呼ばない

### #186: 重複したチェック

- `select_zoomed_source` (`crates/vox-core/src/peaks.rs` 193 行) は、198 行で「拡大率が正の有限値か」「`max_level` が `MIN_LEVEL` 以上か」を確かめ、207 行で呼ぶ `select_level` (174 行) も 175 行で同じ確認をする。 この重複をなくし、同じ確認が 1 回の呼び出しで 2 回走らないようにする
- `select_zoomed_source` と `select_level` の戻り値は、すべての入力で今と同じにする。 特に次の入力の戻り値を保つ
  - 拡大率が 0 以下、NaN、無限大のとき: `Samples`
  - `max_level` が 8 未満で、1 px あたりのサンプル数 s が 32 以上 256 未満のとき: `Samples` (確認を `select_zoomed_source` から単に外すと `Level(5)` になる。 `crates/vox-core/src/peaks_tests.rs` 603 行が固定している)
  - s が 32 以上 256 未満で `max_level` が 8 以上のとき: `Level(5)`。 それ以外は `select_level` と同じ
- `select_level` と `select_zoomed_source` は公開の関数 (`crates/vox-core/src/lib.rs` 115 行) で、名前と引数は変えない

### #186: fill_empty_columns のコメント

- `fill_empty_columns` の doc コメント (`crates/vox-app/src/timeline.rs` 736〜742 行) は「前の列の値は今の描き方の (x − 1) 列と x 列の和に収まる」と書くが、ここでの `x` が、埋める列を指すのか前の列を指すのかが書かれていない。 呼び出し側 (`waveform_columns_counted`) の `x` (縦線の時刻の位置) とも意味が食い違う。 どの列を `x` と呼ぶかを明記し、呼び出し側の `x` と取り違えない文面にする。 文面の正しさは、f085 の `### 見た目` の ±1 列の条件に照らす
- 関数の処理は変えない
- f099 は、選ぶ読み方によっては `fill_empty_columns` の処理やコメントに手を入れうる。 本 feature は f099 の変更を前提にせず、今の処理に合わせて直す。 後からマージする側が両方の内容を合わせる

### 変えないもの

- どの入力でも、`render`・`MemorySource::frames`・`select_level`・`select_zoomed_source`・`fill_empty_columns` の結果と panic の条件を変えない (合意要件 10)
- 既存のテスト (`crates/vox-core/src/dev/shift_vocal.rs` のテスト、`crates/vox-core/tests/shift_vocal.rs`、`crates/vox-core/src/peaks_tests.rs`、`crates/vox-app/src/timeline_tests.rs`、`crates/vox-app/src/timeline.rs` のテスト) の期待値 (literal) を変えない
- ユーザーから見える挙動を変えない (合意要件 15)。 波形の描画の結果は、上の関数の結果を変えないことで変わらない

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| D1 | `shift_vocal.rs` の 2 か所の `.max(1)` がなくなり、`render` の出力と `MemorySource::frames` の値が今と同じ。 チャンネル数が 0 のときは今と同じく panic し、既存のテストが期待値を変えずに成功する | チャンネル数が 0 と 1 | 8、10 |
| D2 | `select_zoomed_source` と `select_level` の戻り値が、すべての入力で今と同じ。 既存の `peaks_tests.rs` のテストが期待値を変えずに成功する | 拡大率が 0・負・NaN・無限大。 `max_level` が 7 と 8。 s が 32 の直下・32 ちょうど・256 の直下・256 ちょうど | 9、10、15 |
| D3 | `select_zoomed_source` の 1 回の呼び出しで、「拡大率が正の有限値か」「`max_level` が `MIN_LEVEL` 以上か」の確認が 1 回だけ走る (同じ確認が 2 つの関数に重ねて書かれていない) | なし | 9 |
| D4 | 本 feature の変更の後も、`timeline_tests.rs`・`timeline.rs` のテストと、`crates/vox-core/tests/shift_vocal.rs` が期待値 (literal) を変えずに成功する | なし | 8、10、15 |
| D5 | `fill_empty_columns` の doc コメントが、どの列を `x` と呼ぶかを明記し、f085 の `### 見た目` の ±1 列の条件に照らして正しい | なし | 9 |

## 受け入れ条件

1. `## 検証項目` の D1〜D5 をすべて満たす

## 実装計画で決めること

- 重複をなくす形 (共通の前処理を 1 つの関数に出して 1 px あたりのサンプル数を返すか、`select_zoomed_source` から確認を外して `select_level` の戻り値で分けるかなど)。 D2 の入力の戻り値を保つこと
- D2 の「すべての入力で今と同じ」を確かめる入力の組 (既存のテストで足りるか、変更前の関数を写した比べる相手を置くか)
- `fill_empty_columns` の doc コメントの文面
- D3・D5 を確かめる方法
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- 波形の描画で読む量の変更 (f099)
- `select_level` と `select_zoomed_source` の名前・引数・戻り値の意味の変更
- `dev::shift_vocal` のほかの処理
