# f029: 音符のデータ型と保存形式の版 2 (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-phase2-analysis-display-design.md](2026-12-12-phase2-analysis-display-design.md)
- 対象クレート: vox-model、vox-io、vox-core
- 依存: f026 (現在の Phase を 2 にし、`VocalAnalysis`・`NoteId`・`OutputSpan` などの名前を glossary に加える)。 f027 とは独立

## 目的

トラックが解析結果 (音符のフレーズの塊と、解析のフレームの値のファイルへの参照) を持てるように、vox-model に音符のデータ型を作る。 `project.json` と `history.bin` の保存形式を版 2 にし、音符列をフレーズの塊で持ち、`history.bin` はフレーズの塊で重複を除く。 版 1 のプロジェクトは移行して開く。 開始位置補正を変えたときに音符の出力時刻をずらす。 再生される音は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 2. 音を変えない、ヌルテストが通る (音符を持つドキュメントの再生) | `### 再生との関係` | 対象 | V12 |
| 11. 版 2、フレーズの塊、`history.bin` の重複除去、タイミングは `base` だけ、版 1 からの移行 | `### データ型`、`### project.json`、`### history.bin`、`### 読むときの検査`、`### 版 1 からの移行` | 対象 | V1〜V11 |

## 実装範囲

### データ型

vox-model に次の型を置く (feature 間の契約。 f028・f030・f031・f032 が使う)。 名前と意味は design doc の `### 解析結果の持ち方` に従う。

| 型 | 中身 |
| --- | --- |
| `Track::analysis` | `Option<VocalAnalysis>`。 Phase 1 のトラックの既存の項目の後に加える。 解析していないトラックと、歌ってみたボーカル以外のトラックは `None` |
| `VocalAnalysis` | `frames: AnalysisHash` (解析のフレームの値のファイル)、`phrases: Vec<Arc<Phrase>>`、`next_note_id: NoteId`。 `phrases` は空でもよい (解析して音符が 0 個だったトラック) |
| `Phrase` | 1 つ以上の `Note` の列 (元音源時刻の順で重ならない) |
| `Note` | `id: NoteId`、`src: SourceRange`、`center: Layered<Cents>`、`modulation_scale: Layered<f64>`、`drift_scale: Layered<f64>`、`gain_db: Layered<f64>`、`confidence: f64`、`tags` (`ExpressionTag` の集まり)、`timing: TimingLayers`、`muted: bool` |
| `NoteId` | トラックの中で一意な整数 (1 以上)。 `VocalAnalysis::next_note_id` より小さい |
| `Layered<T>` | `base: T`、`manual: Option<T>`。 有効値は `manual`、なければ `base` |
| `TimingLayers` | `base: OutputSpan`、`manual: Option<OutputSpan>`。 有効値は `manual`、なければ `base` |
| `OutputSpan` | `start: TrackFrame`、`len: FrameCount` (1 以上) |
| `ExpressionTag` | `Vibrato`、`Scoop`、`Fall` |
| `AnalysisHash` | 32 バイトの値 (解析結果のファイルの内容の blake3)。 64 桁の 16 進 (小文字) で表す |
| `AnalysisFrames` | サンプルレート (`u32`)、ホップ (`u32`。 1 以上)、解析の手法の版 (`u32`)、解析のフレームごとの F0 (`Option<Cents>`。 `Cents` は `f64`)・ドリフト (`Option<Cents>`)・有声確率 (`f32`)・音量 (dBFS。 `f32`)・区別 (`FrameClass`)。 F0 は区別が `Voiced` のフレームだけが持ち、`Voiced` のフレームは必ず F0 を持つ。 F0 とドリフトは値を持つとき有限、有声確率は 0.0 以上 1.0 以下 (NaN でない)、音量は有限の値とする。 型は f030 のファイルの形式の表と同じ |
| `FrameClass` | `Voiced`、`Unvoiced`、`Silence` |

- `Note` の浮動小数点の値 (`center`・`modulation_scale`・`drift_scale`・`gain_db` の `base` と `manual`、`confidence`) は、すべて有限の値とする。 `confidence` は 0.0 以上 1.0 以下とする。 作る側 (f028 の `### 値の範囲`、f032 の結果の反映) がこれを守る
- 有限の値に限るのは、保存形式が有限でない値を保存できないためである。 serde_json 1.0.157 は、NaN と ±∞ の `f32`・`f64` を `null` として書き出す (`src\ser.rs` の 155-180 行の `serialize_f32`・`serialize_f64` が、`FpCategory::Nan`・`FpCategory::Infinite` のとき `write_null` を呼ぶ)。 `project.json` と `history.bin` は、バイト列をいったん `serde_json::Value` に読み (`crates\vox-io\src\project.rs` の 368 行・434 行)、その `&Value` を `Deserializer` として型へ変換する (`crates\vox-io\src\project_format.rs` の冒頭のコメントと 167 行の `from_object`)。 この経路で `null` を数として読むと型の誤りになる (serde_json 1.0.157 の `src\value\de.rs` の 845 行の `deserialize_value_ref_number!(deserialize_f64)` は、705-716 行の展開で `Value::Number` 以外を `invalid_type` にする)。 `Option` の値は、847-855 行の `deserialize_option` が `Value::Null` を値なし (`visit_none`) にする。 バイト列を型へ直接読む経路 (`src\de.rs` の 1628 行の `deserialize_f64` が使う 319-343 行の `deserialize_number` と、269-277 行の `peek_invalid_type`) でも、`null` を数として読むと型の誤りになり、結果は同じである。 そのため、有限でない値を持つドキュメントを保存すると、`base` と `confidence` は読むときの検査 (`### 読むときの検査`) で不正になり、`manual` は手動値なしに変わってしまう

- 次の 3 つの操作を置く (feature 間の契約。 f032 が解析の結果の反映と「解析し直す」で使い、f031 のテストが表示対象の解析結果を入れるのに使う)

| 名前 | 意味 |
| --- | --- |
| `Document::with_track_analysis` | トラック (`TrackId`) の解析結果を、渡した `Option<VocalAnalysis>` に置き換えた新しいドキュメントを返す。 ほかのトラックの `Arc` は共有する。 渡した `VocalAnalysis` の `Arc<Phrase>` はそのまま共有する。 そのトラックがなければ値を返さない |
| `group_phrases` | 元音源時刻の順に並んだ音符の列を、design doc のフレーズの規則 (前の音符の終わりから次の音符の始まりまでが 100 ms 以上離れていれば次のフレーズ) でフレーズの塊 (`Vec<Arc<Phrase>>`) に分ける。 100 ms は、音源のサンプルレートで数えたフレーム数で、間のフレーム数 × 10 がサンプルレート以上の場合とする |
| `Note::has_manual_edit` | 手で直した値を持つ音符かどうか (`Layered` のどれかの `manual` か `TimingLayers` の `manual` が値を持つか、`muted` が真) |
- `AnalysisFrames` を保存・読み込みするのは f030 である。 本 feature は型だけを作る

### 開始位置補正と音符

- 開始位置補正を変えるコマンド (`Command::SetOffset`) は、そのトラックが解析結果を持てば、すべての音符の `timing.base.start` と、値があれば `timing.manual` の開始位置を、補正の変化と同じ量だけずらした版を作る。 トランザクションの中の更新 (開始位置補正のドラッグ) でも同じとする
- 音符のどの値も、開始位置補正のほかのトラックの設定 (名前、音量、パン、フェード、ミュート、ソロ、表示) を変えるコマンドでは変えない

### project.json

`schema_version` を 2 にする。 トラックの項目の最後に `analysis` を加える。 キーと値は次のとおり。 キーの順は表の順とする。

| キー | 値 |
| --- | --- |
| `analysis` | `null` (解析結果なし)、または `frames` (`AnalysisHash` の 16 進)・`next_note_id` (整数)・`phrases` (フレーズの配列) を持つオブジェクト |
| `phrases[]` | `notes` (音符の配列) を持つオブジェクト |
| 音符 | `id` (整数)、`src_start`・`src_end` (整数。 元音源時刻)、`center`・`modulation_scale`・`drift_scale`・`gain_db` (層のオブジェクト)、`confidence` (数)、`tags` (文字列の配列。 `Vibrato`・`Scoop`・`Fall`)、`timing` (タイミングの層のオブジェクト)、`curve_override` (常に `null`)、`muted` (真偽値) |
| 層のオブジェクト | `base` (数)、`auto` (常に `null`)、`manual` (`null` または数) |
| タイミングの層のオブジェクト | `base` (`start`・`len` の整数を持つオブジェクト)、`quantize` (常に `null`)、`original` (常に `null`)、`manual` (`null` または `base` と同じ形のオブジェクト) |

- round 1 は、`auto`・`quantize`・`original`・`curve_override` を常に `null` で書く (design doc の `### 保存形式の版 2`)
- `view` とほかのキーは版 1 のまま変えない

### history.bin

- ヘッダー (先頭の `VOXHIST1` とスキーマバージョン) の版を 2 にする
- JSON に `phrases` (フレーズのハッシュからフレーズの JSON へのオブジェクト) を加える。 フレーズの JSON は `project.json` の `phrases[]` の要素と同じ形とし、ハッシュはその JSON (整形なし) の UTF-8 のバイト列の blake3 の 16 進とする
- `tracks` の各トラックの JSON は、`analysis` の `phrases` をフレーズのハッシュの配列にした形とする。 トラックのハッシュは、この形のトラックの JSON (整形なし) から求める (版 1 と同じ求め方)
- 同じ内容のフレーズとトラックは 1 回だけ書く。 読むときは、同じハッシュのフレーズを参照する版どうしで `Arc<Phrase>` を共有する

### 読むときの検査

版 1 の検査 (f006・f014) に加えて、次を不正とする。 `project.json` の不正は「開けない」、`history.bin` の不正は「編集履歴を読み込めなかった」とする。

- `analysis` が歌ってみたボーカル以外のトラックで `null` でない
- `frames` が 64 桁の 16 進でない。 `phrases` が配列でない (空の配列は正しい)。 フレーズの `notes` が空
- 音符の `src_start` が `src_end` 以上、`src_end` がソースのフレーム数より大きい。 トラックの中で音符が元音源時刻の順に並んでいない、または範囲が重なる
- 音符の `id` が 1 未満、トラックの中で重なる、`next_note_id` 以上
- `auto`・`quantize`・`original`・`curve_override` が `null` でない
- タイミングの層の `len` が 1 未満。 層の `base` と `confidence` が数でない (`null` を含む)。 層の `manual` が `null` でも数でもない
- `history.bin` のトラックが `phrases` にないハッシュを参照する

範囲の外の値は、版 1 と同じく範囲の端にする: `confidence` は 0.0 以上 1.0 以下。 未知のキーと、`tags` の未知の文字列は無視する。

### 版 1 からの移行

- `project.json` の版 1 → 版 2 の移行関数は、`document.tracks` の各トラックに `analysis: null` を加える
- `history.bin` の JSON の版 1 → 版 2 の移行関数は、`tracks` の各トラックに `analysis: null` を加え、空の `phrases` を加える
- 移行関数は f014 の移行の仕組み (`Migrations`) に加え、既定の設定のセッションの現在の版は 2 になる。 版 1 のプロジェクトを開いて保存すると、版 2 で書く
- 自動保存のファイルも同じ版と形で書き、復旧は同じ移行で読む

### 再生との関係

- 再生用スナップショットとレンダラーの入力は、トラックの解析結果を使わない。 解析結果を持つトラックは、同じ設定で解析結果を持たないトラックと同じ音で再生される (合意要件 2)

### 以前の feature からの意図した変更

| 変更 | 期待値を変えるテスト |
| --- | --- |
| 保存する版を 2 にする | f006 の S2 と f014 の P1 (保存した `project.json` の `schema_version` と `history.bin` のヘッダーの版が 1)、`Migrations::default()` の現在の版が 1 であることを確かめるテスト、f007 の自動保存のファイルの版を確かめるテスト。 版を 2 に改める |
| トラックに `analysis` を加え、`history.bin` に `phrases` を加える | f014 の P3・P4 (版 1 の出力のバイト列) と、保存したファイルの JSON の形を literal で確かめるテスト。 版 2 の形に改める。 版 1 のファイルを開くテストは、期待値を変えずに成功する |

- 上の区分に当たるテストの名前の一覧は実装計画で挙げる。 区分に当たらないテストの期待値は変えない

### 文書

- [docs/tech-spec.md](../../tech-spec.md) の `### 音符（Note）`・`## 永続化` と実装が食い違えば、本 feature の PR で合わせる

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | 解析結果を持つ歌ってみたボーカルのトラック、音符が 0 個の解析結果 (`phrases` が空) を持つトラック、解析結果を持たないトラックを含むドキュメントを保存すると、`project.json` の `schema_version` と `history.bin` のヘッダーの版が 2 で、`analysis` と音符のキーが `### project.json` の表のとおりである (音符が 0 個のトラックは `phrases` が空の配列)。 `auto`・`quantize`・`original`・`curve_override` が `null` である | 解析結果の有無。 音符の 0 個と 1 個以上 | 11 |
| V2 | V1 のプロジェクトを開くと、ドキュメント (音符のすべての値と、フレーズの区切り、音符が 0 個の解析結果を含む) と編集履歴が保存したものと等しい | 音符の 0 個と 1 個以上 | 11 |
| V3 | 1 つのフレーズの音符だけが違う 2 つの版を含む編集履歴を保存すると、`history.bin` の `phrases` に、変わらないフレーズが 1 回だけ、変わったフレーズが 2 通り書かれる。 開くと、2 つの版の変わらないフレーズが同じ `Arc` を共有する | 変わったフレーズと変わらないフレーズ | 11 |
| V4 | フレーズのハッシュとトラックのハッシュが、`### history.bin` の求め方の値と一致する | なし | 11 |
| V5 | ドキュメントで 1 つのトラックの解析結果を置き換えると、ほかのトラックの `Arc` と、置き換えた解析結果の渡されたフレーズの `Arc` が共有される | なし | 11 |
| V6 | 音符の列を `group_phrases` で分けると、音符の間が 100 ms ちょうどのところでフレーズが分かれ、100 ms より 1 フレーム短いところでは分かれない (サンプルレート 44100 Hz と 48000 Hz) | 100 ms と、それより 1 フレーム短い間 | 11 |
| V7 | `### 読むときの検査` の各不正を 1 つずつ含む `project.json` は「開けない」になり、同じ不正を `versions[current]` 以外の版にだけ含む `history.bin` は「編集履歴を読み込めなかった」になる。 `confidence` が 1.0 を超える値は 1.0 に、0.0 未満は 0.0 になる。 未知のキーと `tags` の未知の文字列は無視して開ける | `confidence` の 0.0 と 1.0。 `src_end` がソースのフレーム数に等しい場合 (正しい) と 1 大きい場合 (不正)。 `phrases` が空の配列 (正しい) と、`notes` が空のフレーズ (不正)。 層の `base` と `confidence` が `null` (不正。 `manual` の `null` は手動値なしで正しい) | 11 |
| V8 | 版 1 の `project.json` と `history.bin` (Phase 1 で保存したもの) を開くと、すべてのトラックが解析結果なしで開け、Undo で版 1 の編集履歴をたどれる。 保存すると版 2 で書かれる | 版 1 と版 2 | 11 |
| V9 | 版 1 の自動保存のセッションのフォルダから復旧すると、V8 と同じく開ける | なし | 11 |
| V10 | 解析結果を持つトラックの開始位置補正をコマンドで変えると、すべての音符の `timing.base.start` が補正の変化と同じ量だけずれ、`timing.manual` を持つ音符では、その開始位置も同じ量だけずれ、`src` は変わらない。 Undo で元に戻る。 開始位置補正のドラッグ (トランザクション) でも同じで、確定は 1 つの履歴である。 音量を変えるコマンドでは音符が変わらない | 補正の正と負の変化。 `timing.manual` の有無 | 11 |
| V11 | 手で直した値の判定が、`manual` を 1 つだけ持つ音符 (各層について) と `muted` が真の音符で真になり、どれも持たない音符で偽になる | `manual` の有無 | 11 |
| V12 | 解析結果を持つトラックのドキュメントと、同じトラックから解析結果を除いたドキュメントで、再生用スナップショットとエンジンの出力がビット単位で同じである。 f018 のヌルテストが期待値を変えずに成功する | 解析結果の有無 | 2 |
| V13 | `### 以前の feature からの意図した変更` に挙げたものを除き、Phase 1・Phase 2 準備・GUI の骨格の既存のテストが、期待値 (literal) を変えずに成功する | なし | 11 |

## 受け入れ条件

1. `## 検証項目` の V1〜V13 をすべて満たす

## 実装計画で決めること

- vox-model の型の形 (フィールドの公開範囲、構築子、`tags` の集まりの表し方、`AnalysisFrames` を列ごとに持つか、フレームごとに持つか)
- `Document::with_track_analysis`・`group_phrases`・`Note::has_manual_edit` の引数と戻り値の形
- `project_format.rs` の型定義の分け方 (`project.json` のトラックと `history.bin` のトラックの型)
- 移行関数の置き場所
- `### 以前の feature からの意図した変更` の区分に当たるテストの名前の一覧
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- `analysis\` のファイルの形式と書き読み、`frames` が参照するファイルの存在と中身の確認 (f030)
- 解析の実行と、解析の結果をドキュメントに入れる処理 (f032)
- 自動補正値 (`auto`)・クオンタイズ・オリジナル基準の層の型と、`curve_override` の値 (round 3 以降)
- 音符の編集のコマンド、編集でフレーズの境界が変わる場合の扱い (round 3)
- 音符を使う再生とレンダリング (round 2)
