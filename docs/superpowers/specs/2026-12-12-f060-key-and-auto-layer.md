# f060: `auto` の層、キーの型と選択、補正の記録、保存形式の版 5 (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-phase2-auto-pitch-correction-design.md](2026-12-12-phase2-auto-pitch-correction-design.md)
- 対象クレート: vox-model、vox-io、vox-core、vox-app
- 依存: #107 (f051。 保存形式の版 4、`Note::has_manual_edit` の拡張)。 round 3 の 1 つ目のほかの feature (f052〜f056) と round 2 の再生の feature には依存しない。 f061・f062・f063 は本 feature に依存する

## 目的

`Layered<T>` に自動補正値 (`auto`) の層を加え、有効値を `manual` → `auto` → `base` の順にする。 キーの型を作って `Document` に持たせ、ツールバーのキーの表示から選べるようにする。 ガイドの ①-3 の知らせに使う補正の記録の型を `Document` に加える。 これらを保存するため、保存形式を版 5 にする。 補正を計算・適用する処理は加えない (f061)。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. ツールバーでキーを選ぶ、選択肢は「キーなし」と 24 種、既定は「キーなし」 | `### キーの型`、`### SetKey`、`### ツールバーのキーの選択` | 対象 | KA4〜KA6 |
| 2. キーの自動判定は行わない | `### ツールバーのキーの選択` | 対象 | KA7 |
| 3. (土台) 補正をかけたときのキーを記録する型と保存 (知らせは f062、`auto` を変えないことは f061) | `### 補正の記録`、`### 保存形式の版 5` | 対象 | KA8、KA10、KA11 |
| 16. (土台) 有効値を `manual` → `auto` → `base` の順にする (操作での確かめは f061) | `### auto の層` | 対象 | KA1 |
| 25. 補正だけの音符は `Note::has_manual_edit` が偽 (印の表示は f063) | `### auto の層` | 対象 | KA2 |
| 30. キーはプロジェクトに保存し Undo できる、黒鍵の名前 | `### キーの型`、`### SetKey`、`### 保存形式の版 5` | 対象 | KA4、KA5、KA8、KA9、KA10、KA11 |

## 実装範囲

### auto の層

- vox-model の `Layered<T>` に `auto: Option<T>` を加える (feature 間の契約)。 `Layered::effective` は、`manual` があれば `manual`、なければ `auto` があれば `auto`、どちらもなければ `base` を返す
- 本設計で値を持つのは `Note::center` の `auto` だけとする。 `modulation_scale`・`drift_scale`・`gain_db` の `auto` は常に `None` とし、作る処理を置かない
- `Note::has_manual_edit` は `auto` を見ない (f051 の条件のまま)。 `center.auto` だけを持つ音符は偽である (合意要件 25)
- 解析の結果から作る音符 (`notes_from_output`) は、すべての層の `auto` を `None` にする
- `Note` の不変条件に、`center.auto` が値を持つときは有限であることを加える
- `center.auto` を書くコマンドは本 feature にない (f061)。 本 feature のマージの時点で、アプリが作るドキュメントの `auto` はすべて `None` で、再生音は変わらない

### キーの型

- vox-model に `MusicalKey` (主音 `tonic` と調 `mode` の組) と `KeyMode` (`Major`・`Minor`) を置く (feature 間の契約)。 主音は音名の番号 0〜11 で、C を 0 とし半音ごとに 1 増やす。 0〜11 の外の主音は作らない
- キーの名前は「主音の名前 + 半角の空白 + `major` か `minor`」とする。 主音の名前は次のとおり (合意要件 1)

| 主音の番号 | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 長調 | C | Db | D | Eb | E | F | F# | G | Ab | A | Bb | B |
| 短調 | C | C# | D | Eb | E | F | F# | G | G# | A | Bb | B |

- 24 種の並びは、長調を主音の番号の順 (`C major`〜`B major`)、続けて短調を主音の番号の順 (`C minor`〜`B minor`) とする
- `Document` に `key: Option<MusicalKey>` を加える (`None` が「キーなし」)。 新規のドキュメントは `None` とする。 `Document::key` で読み、新しい版を作る関数で変える

### 補正の記録

- vox-model に `AutoPitchRecord` を置く (feature 間の契約)。 `key: Option<MusicalKey>` (補正をかけたときのキー) と `reanalyzed: bool` (再解析で補正の値が消えたか) を持つ
- `Document` に `auto_pitch: Option<AutoPitchRecord>` を加える。 新規のドキュメントは `None` とする。 値を作り・改めるのは f061 のコマンドで、本 feature は型と保存だけを受け持つ

### SetKey

- vox-core の `Command` に `SetKey { key: Option<MusicalKey> }` を加える (feature 間の契約。 f062 が使う)。 `Document::key` をその値にした版を作る。 今のキーと同じなら `None` (履歴を積まない)
- トランザクションでは受けない。 1 回の選択が Undo の 1 回になる
- 音符と補正の記録は変えない (トラックの `Arc` をすべて共有する)

### ツールバーのキーの選択

- ツールバーのキーの表示 (今は無効の選択の部品で値は `—`) を有効にし、押すと一覧を開く (合意要件 1)。 一覧は、上から「キーなし」、`### キーの型` の 24 種の並びとする。 選ぶと `SetKey` を適用する (入力中の欄があれば先に確定する)
- 表示は、最後に commit した版のドキュメントのキーの名前とし、「キーなし」のときは `キーなし` と出す。 読み上げの名前は今のとおり `キー` とする。 幅は、最も長い名前が切れずに収まる幅にする
- 起動時と新規プロジェクトは「キーなし」とする。 開く・復旧ではプロジェクトのキーを出す。 Undo/Redo で表示も戻る
- キーの自動判定は行わない (合意要件 2)。 トラックの読み込み (カラオケ音源を含む) と解析の完了では、キーを変えない
- 「キーなし」と 24 種の選択は、どの役割のトラックの有無にもよらず、いつでもできる

### 保存形式の版 5

- `project.json` と `history.bin` のスキーマバージョンを 5 にする。 版 5 で保存したプロジェクトは、版 4 までしか読めないアプリでは開けない (`OpenError::NewerVersion`。 これを許す)。 版 4 までのプロジェクトは、新しいアプリで版 5 に移行して開ける
- `project.json` のドキュメントと、`history.bin` の各版のドキュメントに、次の 2 つのキーを加える
  - `key`: `null` か `{"tonic": <0 以上 11 以下の整数>, "mode": "major" か "minor"}`
  - `auto_pitch`: `null` か `{"key": <key と同じ形>, "reanalyzed": <真偽値>}`
- 音符の `center` の `auto` は、`null` か数値とする。 数値は有限で、`center.base` − 1200 以上 `center.base` + 1200 以下とする。 `modulation_scale`・`drift_scale`・`gain_db` の `auto` と、`timing` の `quantize`・`original` は、今のとおり `null` だけを書き、`null` だけを読む
- 版 5 の読み込みで、次は `project.json` の不正 (「開けない」)、`history.bin` の不正 (「編集履歴を読み込めなかった」) とする: `key`・`auto_pitch` のキーが欠けている、`tonic` が 0〜11 の整数でない、`mode` が `major`・`minor` でない、`auto_pitch` の `key`・`reanalyzed` が欠けているか型が違う、`center.auto` が `null` でも数値でもないか範囲の外、`center` 以外の `auto` が `null` でない。 未知のキーは今のとおり無視する
- 移行: 版 4 の `project.json` と `history.bin` の各版のドキュメントに `"key": null` と `"auto_pitch": null` を加える。 音符は変えない (版 4 の `auto` は常に `null`)。 版 1〜3 は版 4 を経て版 5 にする。 移行した `history.bin` のフレーズとトラックの鍵 (ハッシュ) は、f051 の移行と同じく、読むときの名前にだけ使い、次の保存で版 5 のハッシュで書き直す
- 自動保存と復旧も、同じ形式と移行を使う

### 文書

- [docs/spec.md](../../spec.md) の `## 画面` のツールバーの段落に、キーの選択肢 (「キーなし」と `C major`〜`B minor` の 24 種)、既定は「キーなし」、プロジェクトに保存し Undo で戻ることを書く
- [docs/tech-spec.md](../../tech-spec.md) を改める: `## データモデル` の `Document` の構成にキーと補正の記録を加える。 `### 音符（Note）` の `Layered` の `auto` と有効値の順 (「`auto` の型は round 3 で加える」の記述を、加えた形に改める)、`center` だけが `auto` を使うこと、`has_manual_edit` が `auto` を見ないこと。 `## 永続化` に版 5 と移行を書く
- 新しい ADR を書く: `auto` の層を `center` だけで使い始めること、キーと補正の記録を `Document` に持つこと、保存形式を版 5 にすること (理由は design doc の `## 検討した代替案`。 [ADR 0021](../../adr/0021-onset-detection-and-timing-layers.md)・[ADR 0027](../../adr/0027-phase2-round1-analysis-model-and-worker-pool.md) の「`auto` は常に `null`」からの変更)。 `- 対象クレート: なし`、番号は PR を作る時点の次の番号とする
- [docs/glossary.md](../../glossary.md) の「解析値・自動補正値・手動値」の行を改め、キー (`MusicalKey`)、主音 (`tonic`)、調 (`KeyMode`)、キーなし、補正の記録 (`AutoPitchRecord`)、`SetKey` の行を加える

### 以前の feature からの意図した変更

| 変更 | 期待値を変えるテスト |
| --- | --- |
| 保存形式の版を 5 にする | 保存した版の番号を確かめるテスト (f029・f046・f051) と、ドキュメントの JSON の全文を比べるテスト。 版の番号と `key`・`auto_pitch` のキーを改める。 `center.auto` が `null` でないと不正とするテストは、版 5 の不正の規則に改める |
| ツールバーのキーの表示を有効にする | ツールバーの部品の有効・無効と表示を確かめるテスト (`app_tests/toolbar.rs`)。 キーの表示だけを改める |
| `Layered` に `auto` を加える | `Layered` を組み立てるテストと fixtures。 `auto: None` を加えるだけで、期待値は変えない |

- 表のテストの名前の一覧は実装計画で挙げる

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| KA1 | `Layered::effective` が、`manual` があれば `manual`、なく `auto` があれば `auto`、どちらもなければ `base` を返す | `manual`・`auto` の有無の 4 通り | 16 |
| KA2 | `center.auto` だけを持つ音符の `Note::has_manual_edit` が偽で、ほかの値 (f051 の条件) を加えると真になる。 `notes_from_output` の音符のすべての `auto` が `None` である | `auto` の有無 | 25 |
| KA3 | `auto` がすべて `None` のドキュメントの再生の出力が、本 feature の前とビット単位で同じである (ヌルテスト N1〜N5 を含む既存のテストが期待値を変えずに成功する。 `### 以前の feature からの意図した変更` に挙げたものを除く) | なし | 原則 2 |
| KA4 | `SetKey` が `Document::key` を変え、音符と補正の記録とトラックの `Arc` を変えない。 同じキーでは `None` を返す。 Undo で前のキーに、Redo で後のキーに戻り、1 回の適用で履歴が 1 段増える | 同じキー・違うキー | 1、30 |
| KA5 | ツールバーのキーの表示が有効で、起動時と新規プロジェクトの後に `キーなし` と出る。 押すと一覧が開き、上から「キーなし」、`C major`、…、`B major`、`C minor`、…、`B minor` の 25 項目が `### キーの型` の名前で並ぶ。 黒鍵の主音の名前が、長調で `Db`・`Eb`・`F#`・`Ab`・`Bb`、短調で `C#`・`Eb`・`F#`・`G#`・`Bb` である | 一覧の最初・13 番目 (`B major`)・14 番目 (`C minor`)・最後。 黒鍵の主音 (番号 1・3・6・8・10) の長調と短調 | 1、30 |
| KA6 | 一覧から `A minor` を選ぶと表示が `A minor` になり、ドキュメントのキーが主音 9・短調になり、Undo で `キーなし` に戻る。 キーを選んだプロジェクトを開くと、そのキーが出る。 最も長い名前を選んでも表示が切れない | 「キーなし」と 24 種の切り替え | 1 |
| KA7 | カラオケ音源・歌ってみたボーカルを読み込み、解析が完了しても、キーが変わらない (キーなしのまま、選んだキーのまま) | 読み込みと解析の完了の前と後 | 2 |
| KA8 | キー (なし、`C major`、`B minor`)、補正の記録 (なし、`reanalyzed` が偽・真)、`center.auto` (なし、値あり) を持つドキュメントを保存して開くと同じ値になり、編集履歴の各版でも同じになる。 自動保存から復旧しても同じ値になる。 保存したファイルの版が 5 である | 各値の有無。 主音 0 と 11 | 1、3、30 |
| KA9 | 版 4・3・2・1 のプロジェクトを開くと版 5 に移行して開け、キーが「キーなし」、補正の記録がなし、すべての `auto` が `None` になる。 編集履歴の版の数も変わらない | 版 1〜4 | 30 (原則 1) |
| KA10 | 版 5 の `project.json` で、`key` か `auto_pitch` が欠けている、`tonic` が 12・-1・整数でない、`mode` が未知の文字、`auto_pitch` の `key` が欠けている、`auto_pitch` の `key` の `tonic` か `mode` が同じ条件で不正、`auto_pitch` の `reanalyzed` が欠けているか真偽値でない、`center.auto` が文字か `center.base` ± 1200 の外、`modulation_scale` の `auto` が `null` でないと「開けない」になる。 `tonic` が 0 と 11、`center.auto` が `center.base` ± 1200 ちょうどなら開ける。 `history.bin` の同じ不正は「編集履歴を読み込めなかった」になる | `tonic` の 0・11・12・-1 (`key` と `auto_pitch` の `key` の両方)。 `center.base` ± 1200 とその外 | 1、3、30 |
| KA11 | `project.json` の版が 6 のプロジェクトと、`project.json` は版 5 で `history.bin` のヘッダーの版が 6 のプロジェクトは、新しい版 (`OpenError::NewerVersion`) として開けない | 版 5 と 6 | 1、3、30 |
| KA12 | spec.md・tech-spec・glossary が `### 文書` のとおりに改められ、新しい ADR が決定と理由を持つ | なし | 1、2 |

## 受け入れ条件

1. `## 検証項目` の KA1〜KA12 をすべて満たす

## 実装計画で決めること

- `MusicalKey`・`KeyMode`・`AutoPitchRecord` の型の形と置き場所 (vox-model の中のモジュール)、名前の文字列を作る関数の形
- `Document` にキーと補正の記録を持たせる組み立ての関数の形 (`from_parts` の引数の増やし方など)
- ツールバーのキーの選択の部品 (egui のどの部品で一覧を開くか) と、幅の決め方
- 版 5 の移行関数の置き場所と、不正の検査の順
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- 補正の計算とコマンド、再解析・分割・結合での `auto` の扱い (f061)
- ガイドの ①-3 のキーの表示と知らせ (f062)
- キーの自動判定 (Phase 3)
- `center` 以外の層の `auto` (後の Phase)
