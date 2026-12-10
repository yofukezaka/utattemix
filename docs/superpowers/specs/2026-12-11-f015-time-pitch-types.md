# f015: 時間と音高の型を導入し、既存のコードを載せ替える (feature doc)

- 日付: 2026-12-11
- design doc: [2026-12-11-phase2-preparation-design.md](2026-12-11-phase2-preparation-design.md)
- 対象クレート: vox-model、vox-render、vox-engine、vox-io、vox-core、vox-app
- 依存: f012 (型の名前を glossary に加える)。 f013、f014、f016〜f018 とは独立 (同じファイルを変える feature とは、後からマージする方が rebase する)

## 目的

design doc の `### 時間と音高の型` で決めた型を vox-model に作り、Phase 1 のコードの時間の値を載せ替える。 元音源時刻と出力時刻を型で区別し、秒とトラックのフレームの変換を 1 か所に集める。 `ClipRange` を音源上の範囲を表す `SourceRange` に改める。 Phase 2 の `Note` などはこれらの型の上に作る。 ユーザーから見える挙動と保存形式は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 挙動を変えない | `### 載せ替える規則`、`### 変換`、`## 範囲外` | 対象 | T8、T9、T10 |
| 2. 挙動を変えないものだけを先に実装する | `## 範囲外` | 対象外 (範囲外) | なし |
| 5. 時間の 2 層、元音源時刻と出力時刻の別の型、`Cents` (型の実装) | `### 型`、`### 変換` | 対象 | T1〜T4 |
| 14. 要件 5 の型を導入し既存のコードを載せ替える、`ClipRange` の改名 | `### 型`、`### 載せ替える規則` | 対象 | T1、T5〜T7、T11 |

## 実装範囲

### 型

vox-model に次の型を作り、vox-core が vox-app 向けに再公開する (vox-app は vox-core にだけ依存するため)。 意味は design doc の `### 時間と音高の型` の表のとおりとする。

| 型 | 中身 | 区分 |
| --- | --- | --- |
| `SourceFrame` | `u64` | 元音源時刻の位置 |
| `SourceRange` | `start`・`end` の `SourceFrame` (`[start, end)`) | 元音源時刻の範囲 |
| `TrackFrame` | `i64` | 出力時刻の位置 (トラックの音源のレートで数える) |
| `FrameCount` | `u64` | 長さ (トラックの音源のレートで数える) |
| `FrameOffset` | `i64` | 元音源時刻と出力時刻の差 (開始位置補正) |
| `Seconds` | `f64` | トラックをまたぐ出力時刻の位置と長さ |
| `Cents` | `f64` | 音高 (MIDI ノート番号 × 100) |
| `TrackTimebase` | 音源のサンプルレート (`u32`) と `FrameOffset` | トラックの中の時刻の変換 |

- `SourceFrame` と `TrackFrame` の間に、暗黙の変換 (`From`・`Into` の実装) を作らない。 2 つの間の変換は `TrackTimebase` だけが行う
- 型は vox-model に置く。 vox-model の依存は増やさない (serde も加えない。 保存の形は vox-io が整数で読み書きする)
- `Cents` は型だけを作る。 Phase 1 に音高を扱うコードはないため、載せ替える使い手はない

### 変換

- 秒とトラックのフレームの間の変換、元音源時刻と出力時刻の間の変換は `TrackTimebase` に集める
  - 出力時刻 (`TrackFrame`) = 元音源時刻 (`SourceFrame`) + 開始位置補正 (`FrameOffset`)
  - 出力時刻から元音源時刻への変換は、結果が 0 より前なら「音源の外」とする
  - 秒からフレームへの変換は、最も近い整数に丸め、ちょうど半分は 0 から遠い方に丸める
- 今ある変換 (レーンのドラッグの移動量から開始位置補正のサンプル数、インスペクターのミリ秒の入力からサンプル数、トラックの終端の出力時刻から秒、`crates/vox-app/src/interaction.rs` の `offset_delta_samples`、`crates/vox-app/src/number_input.rs` の `millis_to_samples_clamped`、`crates/vox-core/src/session.rs` の `project_seconds`) は、計算の式と丸めの順を変えずに `TrackTimebase` に移すか、`TrackTimebase` を使う形にする。 浮動小数点数の計算の順を変えると丸めの結果が変わりうるため、結果の値を 1 つも変えないこと
- 表示用の文字列の組み立て (`format_millis`、`format_position`、時間ルーラーの目盛り) は、変換ではないため移さない

### 載せ替える規則

載せ替える箇所は、ファイルの一覧ではなく次の規則で決める。 本 feature の後に Phase 1 のコードで素の整数・浮動小数点数のまま残すのは、規則の例外に挙げたものだけとする。

- トラックの中の時刻と長さ: `Track` の `offset` は `FrameOffset`、`fade_in`・`fade_out` は `FrameCount` とする。 クレートをまたいでトラックの中の時刻と長さを受け渡す箇所 (vox-core から vox-engine への `TrackMix` の開始位置補正とフェード、vox-render のセグメントの範囲とキャッシュキー) も型を使う
- フェードは、Phase 1 のとおり音源のサンプルの番号に対して当てる長さとする (`crates/vox-engine/src/snapshot.rs` の `TrackInput::fade_factor`)。 出力時刻の長さとして扱わない
- 音源上の範囲: `crates/vox-render/src/segment.rs` の `ClipRange` を `SourceRange` (vox-model) に置き換え、`ClipRange` の名前をなくす。 `SegmentKey` の範囲も `SourceRange` とする
- コマンド: `Command::SetOffset` の引数は `FrameOffset` とする。 `Command::SetFadeIn`・`SetFadeOut` の引数は、範囲の端にする前の値 (負の値を含む) を受け取るため、今の符号付き整数 (`i64`) のまま残す (下の例外)。 範囲の外の値を範囲の端にする今の扱い (負のフェードを 0 に、フレーム数を超えるフェードをフレーム数に、開始位置補正を ±3600 秒に当たるサンプル数に) は変えない。 端にした後の値は `FrameCount`・`FrameOffset` として `Track` に入れる
- トラックをまたぐ時刻: vox-core の公開 API と vox-app で、トラックをまたぐ出力時刻を受け渡す値は `Seconds` とする。 再生位置の指定 (`Session::seek`)、範囲選択 (`Session::set_selection`)、プロジェクトの長さ (`Session::project_seconds`)、再生位置 (`Session::playhead_seconds`)、vox-app の表示開始時刻・時間ルーラー・範囲選択 (`TimeSelection`)・タイムラインの操作の結果がこれに当たる
- 例外 (素の値のまま残す):
  - 出力デバイスのレートのフレーム番号。 vox-engine (トランスポート、ミキサー) と vox-core の再生制御の内部だけで使う
  - vox-core の `Session::playhead_frames` と `Session::output_rate`。 再生位置の表示 (`m:ss.mmm`、f004 の U5) を出力のフレーム番号から整数で計算するため (design doc の `### 時間と音高の型`)
  - `Command::SetFadeIn`・`SetFadeOut` の引数。 範囲の端にする前の、検査していない入力の値であるため (音量の `SetVolume` が端にする前の `f64` を受け取るのと同じ扱い)
  - 拡大率 (`pixels_per_second`)、パネルの幅などの画面の値
  - 保存形式の中の値。 vox-io は `project.json` と `history.bin` の `offset`・`fade_in`・`fade_out` を今と同じ整数で読み書きし、型との変換は読み書きの境目で行う

### 文書

- 型の名前は f012 が glossary に加える。 本 feature で、f012 が加えていない新しい名前を使う場合は、その PR で glossary に加える
- [docs/tech-spec.md](../../tech-spec.md) の `### 時間と音高の型` (f012 が作る) と実装が食い違えば、本 feature の PR で合わせる

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| T1 | `### 型` の 8 つの型が vox-model にあり、それぞれの中身の型が表のとおりで、vox-core から使える (vox-app のテストから名前で参照できる) | なし | 5、14 |
| T2 | `SourceFrame` と `TrackFrame` の間に `From`・`Into` の実装がなく、2 つの間の変換を持つのは `TrackTimebase` だけである | なし | 5 |
| T3 | `TrackTimebase` の秒からフレームへの変換が、ちょうど半分 (正と負) を 0 から遠い方に、半分より小さい端数を近い方に丸める (例: 1 Hz の時間軸で 2.5 秒・2.4999… 秒・-2.5 秒) | 端数がちょうど半分と、その前後 | 5 |
| T4 | 開始位置補正が正・0・負の `TrackTimebase` で、元音源時刻から出力時刻、出力時刻から元音源時刻への変換が往復し、出力時刻が補正の手前 (元音源時刻が 0 より前) になる値は「音源の外」になる | 元音源時刻 0 に当たる出力時刻と、その 1 つ前 | 5 |
| T5 | `crates/` の中に `ClipRange` の名前が残っておらず、vox-render のセグメントの範囲とキャッシュキーが `SourceRange` である。 vox-render の f004 の RD1〜RD3 と f010 の T1〜T5 のテストが期待値を変えずに成功する | なし | 14 |
| T6 | `Track` の `offset` が `FrameOffset`、`fade_in`・`fade_out` が `FrameCount` であり、`Command::SetOffset` の引数が `FrameOffset` である。 f005 の範囲の端にするテスト (負のフェード、フレーム数を超えるフェード、±3600 秒を超える開始位置補正) が期待値を変えずに成功する | 範囲の端の内側と外側 (f005 の検証項目のとおり) | 1、14 |
| T7 | vox-core の公開 API のうち、`### 載せ替える規則` のトラックをまたぐ時刻に当たるものが `Seconds` を受け渡し、素の `f64` の秒を受け渡すものが残っていない (例外は `playhead_frames` と `output_rate`) | なし | 14 |
| T8 | 本 feature の前と後で、同じドキュメントを保存した `project.json` と `history.bin` のバイト列が一致する (負の開始位置補正とフェードを持つトラックを含む)。 f006 の保存と読み込みの proptest (S3) が成功する | なし | 1 |
| T9 | レーンのドラッグの移動量、インスペクターのミリ秒の入力、プロジェクトの長さの今ある変換のテスト (f003・f005 の検証項目) が期待値を変えずに成功する。 再生位置の表示 (f004 の U5) のテストが期待値を変えずに成功する | 各テストの境界 (丸めの半分など) のとおり | 1 |
| T10 | f003〜f007・f010・f011 の既存のテストが、期待値 (literal) を変えずに成功する | なし | 1 |
| T11 | `### 載せ替える規則` の例外に当たらない箇所で、トラックの中の時刻・長さを素の `u64`・`i64` で、トラックをまたぐ時刻を素の `f64` で、クレートの境目を越えて受け渡していない | なし | 14 |

## 受け入れ条件

1. `## 検証項目` の T1〜T11 をすべて満たす

## 実装計画で決めること

- 各型に持たせる演算と関数 (足し算、比較、`TrackTimebase` のメソッドの名前と形)
- `Seconds` と `Cents` の比較 (NaN を含む `f64` の比較の扱い)
- `offset_delta_samples` と `millis_to_samples_clamped` の計算の式を保ったまま `TrackTimebase` に移す方法
- 範囲選択 (`set_selection`) の引数の形 (`Seconds` の組か、範囲の型か)
- T11 を確かめる方法 (公開 API の一覧を読むか、検証コマンドで探すか)
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- 保存形式の変更 (`offset`・`fade_in`・`fade_out` は今と同じ整数で読み書きする)
- 出力デバイスのレートのフレーム番号の型 (エンジンと再生制御の内部の値)
- 再生位置の表示の計算を秒に移すこと (`playhead_frames` と `output_rate` は例外として残す)
- `Note`、`TimingLayers`、時間マップ、テンポマップ、同期マップなど、Phase 2 以降の型 (合意要件 2、4)
- クオンタイズ (Phase 3)。 丸めの規則 (`### 変換`) だけを決める
- 合意要件 2 の 4 項目 (再生経路のセグメント化、フレーズ単位の履歴と版 2、解析結果の保存、ピッチ編集エリアと音高軸)
- 合意要件 19 の 5 項目
