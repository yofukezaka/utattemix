# f195: 本番コードの重複を共通化する (feature doc)

- 日付: 2026-12-27
- design doc: [2026-12-27-duplicate-code-cleanup-design.md](2026-12-27-duplicate-code-cleanup-design.md)
- 対象: vox-model、vox-io、vox-analysis、vox-core、vox-app、`docs/tech-spec.md`、`docs/glossary.md`
- 依存: #288 ([f158](2026-12-22-f158-release-0-1-0.md)) の後に着手する。 f196 と f197 とは、マージの順を問わない (推奨は f195 が最初)

## 目的

本番コードに散らばった 7 種類の同じ実装を 1 か所ずつにまとめ、片方だけを直して動きが食い違うことを防ぐ。 アプリの動きは変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 挙動、表示、文言、保存形式、音を変えない | `## 実装範囲` の各節の「残すもの」 | 対象 | R1〜R10 |
| 2. テストカバレッジを下げない | `### テスト` | 対象 | R11、R12 |
| 3. 計測は手元で行い、CI に加えない | `### テスト` | 対象 | R13 |
| 4. 本番コードの 7 つを共通化する | `### 基準フォルダ`〜`### バイト列の Reader` | 対象 | R1〜R9、R14 |
| 7. 変えないもの | `## 範囲外` | 対象外 (範囲外) | なし |
| 8. 着手は #288 の後 | ヘッダーの依存 | 対象外 (着手の時期) | なし |

## 実装範囲

共通の方針は、design doc の `### 挙動を変えない共通の方針` と `### 共有部品の置き場所` に従う。 どのクレートの `[dependencies]` も変えない。

### 基準フォルダ

`%LOCALAPPDATA%` の値があり、空でなければその値、そうでなければ一時フォルダとする規則が、4 か所にある。

| 箇所 | 決めるもの |
| --- | --- |
| vox-io `load.rs` の `cache_dir_under` | キャッシュ |
| vox-core `session.rs` の `default_settings_dir` | 設定 |
| vox-core `logging.rs` の `log_dir_under` | ログ |
| vox-app `startup.rs` の `default_dir` | 自動保存 |

vox-core `autosave.rs` の `default_autosave_dir` は、選んだ後の基準フォルダを受け取るだけなので変えない。

- まとめる場所: vox-io。 vox-core が再公開し、vox-app は vox-core から使う
- 共通にするもの: 基準フォルダを選ぶところまで。 `Utattemix` 以下のフォルダ名は、今の箇所に残す
- 残すもの: `cache_dir_under` と `log_dir_under` の名前と引数。 既存のテストが直接呼ぶ。 `log_dir_under` は一時フォルダも引数で受け取るので、共通の関数は、環境変数の値と一時フォルダを外から渡せる形にする

### サンプルレートの範囲

扱えるサンプルレートの下限と上限が、vox-analysis `lib.rs` (`MIN_SAMPLE_RATE`、`MAX_SAMPLE_RATE`)、vox-io の `decode.rs`・`analysis_file.rs`・`pitch_marks_file.rs` (3 つとも `MIN_SAMPLE_RATE`、`MAX_SAMPLE_RATE`) と `project_format.rs` (`SAMPLE_RATE_MIN`、`SAMPLE_RATE_MAX`)、vox-core `analyze_job.rs` (`SAMPLE_RATE_RANGE`) にある。

- まとめる場所: vox-model。 どの使用箇所のクレートも既に依存している
- 共通にするもの: 下限と上限の値。 型の違い (`project_format.rs` は `u64`、`SAMPLE_RATE_RANGE` は範囲の型) は、共通の値から作る
- 残すもの: 範囲の外だったときの動き。 vox-analysis は panic し、vox-io と vox-core はそれぞれ今の失敗を返す。 画面の文言と panic の文も変えない
- 対象外: vox-engine `output.rs` の `MIN_OUTPUT_RATE` と `MAX_OUTPUT_RATE`。 出力デバイスの範囲で、意味が違う

### RenderInputs の組み立て

vox-core `session.rs` の 11 か所が、`analysis`、`pitch_marks`、`time_maps` の同じ 3 つの項目で `RenderInputs` を組み立てている。

- まとめる場所: vox-core `session.rs`
- 共通にするもの: `RenderInputs` の組み立て。 `transaction` や `playback` の可変の借用と同時に使う箇所があるので、`Session` 全体を借りる形にはできない
- あわせて、ドキュメントを取り、`RenderInputs` を組み立て、`playback.refresh` を呼ぶ一続きの処理は、既にある `rebuild_playback` に寄せる。 同じ中身を持つのは `complete_pitch_marks`、`poll`、`source_relinked` の 3 か所である
- 残すもの: 再生の計画を作り直すきっかけ、順、回数

### ハッシュ型の 16 進変換

vox-model の `SourceHash` (`source.rs`)、`PitchMarksHash` (`pitch_marks.rs`)、`AnalysisHash` (`analysis.rs`) が、`Display` と `from_hex` の同じ実装を持つ。

- まとめる場所: vox-model
- 共通にするもの: 32 バイトと 16 進の文字列の変換。 書くときは小文字、読むときは 64 桁の小文字だけを受け、ほかは `None` とする
- 残すもの: 3 つの別々の型と、各型の `Display` と `from_hex` の口。 型を取り違えたらコンパイルできない今の性質を保つ

### 読み込みと再リンク

vox-core の `LoadJob::run` (`load_job.rs`) と `RelinkJob::run` (`relink.rs`) が、同じ手順を持つ。

- まとめる場所: vox-core
- 共通にするもの: `LoadRequest` の組み立て、進捗の受け手、キャッシュの更新時刻を書けなかったときの警告、波形ピークの段階の知らせとキャンセルの判定、`WaveformPeaks` の作成
- 残すもの: 次の違い

| 場合 | 読み込み | 再リンク |
| --- | --- | --- |
| 呼ぶ関数 | `load_source` | ハッシュを渡す `load_source_expecting` |
| 読めない | `Failed` | `Unreadable` |
| ハッシュが違う | 期待するハッシュを渡さないので起きない。 起きたときの扱いとして `Cancelled` を残す | `HashMismatch` |

### 書き込みワーカー

vox-core の `SettingsWriter` (`settings_store.rs`) と `RecentProjectsWriter` (`recent_projects.rs`) が、同じ作りのワーカーを持つ。 `Pending` や `write_file_atomically` は既に共有している。

- まとめる場所: vox-core
- 共通にするもの: スレッドの開始、依頼の受け渡し、待ちの数え方、結果の送り返し、終了の処理
- 残すもの: 次の違い

| 項目 | 設定 | 最近使った項目 |
| --- | --- | --- |
| スレッド名と、panic のログの名前 | 今の名前 | 今の名前 |
| 結果の型 | 依頼の種類を持つ | 今の型 |
| 書き込み中に panic したとき | フォルダの書き込みの失敗として返す | 書けなかった変更を残し、次の書き込みで書く |
| 待つ関数 | 本番からも呼べる。 上限を超えたかを返す | テストだけが使う。 上限を超えたら panic する |

- どちらでも保つ動きは次のとおりである
  - 依頼した順に書く
  - ワーカーが処理した依頼は、結果を送ってから、待ちの数を減らす
  - 捨てるときは、残りの依頼を書き終えてから終わる
  - panic の後も、次の依頼を処理する
  - スレッドを始められないときと、依頼を送れないときは、失敗の結果を返す
  - ログの出し先を、作った側のスレッドから引き継ぐ

### バイト列の Reader

vox-io の `analysis_file.rs` と `pitch_marks_file.rs` が、バイト列を前から読む同じ `Reader` を持つ。

- まとめる場所: vox-io
- 共通にするもの: 指定した長さの取り出しと、リトルエンディアンの `u32`・`u64` の読み取り。 残りが足りなければ `None` とする
- 残すもの: 列の読み取り (`read_cents_column`、`read_f32_column`) と `read_hash` は、各ファイルに置く。 ファイルの形式と、壊れたファイルの扱いは変えない

### テスト

- 共通の部品には、それを置いたクレートにテストを置き、すべての分岐を通す
- 既存のテストは残す。 3 つのハッシュ型のように、型ごとに同じことを確かめるテストも、型ごとの口を確かめているので残す
- カバレッジは、design doc の `### テストカバレッジの比べ方` で比べる

### 文書

`docs/tech-spec.md` と `docs/glossary.md` に、この feature で名前か置き場所が変わるものの記述があれば直す。 なければ変えない。

### 探し方

着手時に、`crates` の本番コードで次を検索し、`## 実装範囲` の箇所と比べる。

| 対象 | 検索する語 |
| --- | --- |
| 基準フォルダ | `LOCALAPPDATA`、`temp_dir()` |
| サンプルレートの範囲 | 上限と下限の数値 (桁区切りの `_` のある形とない形)、`SAMPLE_RATE` |
| `RenderInputs` | `RenderInputs {`、`playback.refresh` |
| 16 進変換 | `from_hex`、`hex_digit`、`{:02x}` |
| 読み込みと再リンク | `LoadRequest {`、`WaveformPeaks::build` |
| 書き込みワーカー | `finish_one`、`thread::Builder` |
| `Reader` | `struct Reader`、`from_le_bytes` |

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| R1 | キャッシュ、設定、ログ、自動保存のフォルダが、今と同じ場所に決まる | `%LOCALAPPDATA%` の値がない、空、1 文字以上 | 1、4 |
| R2 | サンプルレートの範囲の判定が、使う箇所ごとに今と同じである。 範囲の外での動き (panic、失敗の種類) も同じである | 下限の 1 つ下と下限、上限と上限の 1 つ上 | 1、4 |
| R3 | 編集、解析の完了、ピッチマークの完了、再リンクの後の再生の計画が、今と同じになる。 作り直す回数も増減しない | なし | 1、4 |
| R4 | 3 つのハッシュ型で、文字列への変換と読み戻しが今と同じである。 受けない文字列は `None` になる | 63 桁、64 桁、65 桁。 小文字と大文字。 16 進の文字とその隣の文字 | 1、4 |
| R5 | 読み込みと再リンクの結果の種類が、成功、読めない、キャンセルのそれぞれで今と同じである。 ハッシュが違う場合は、再リンクだけで確かめる | 再リンクで、ハッシュが一致する場合と違う場合 | 1、4 |
| R6 | 読み込みと再リンクの、進捗の知らせの順、キャンセルできる位置、更新時刻を書けなかったときの警告が、今と同じである | 波形ピークの段階の前と後でのキャンセル | 1、4 |
| R7 | 2 つの書き込みワーカーで、`### 書き込みワーカー` の「どちらでも保つ動き」が今と同じである | 依頼が 0 件、1 件、2 件以上で捨てる。 panic の前と後の依頼 | 1、4 |
| R8 | 2 つの書き込みワーカーの違い (`### 書き込みワーカー` の表) が残っている | 待つ関数の上限の前と後 | 1、4 |
| R9 | `Reader` の読み取りが今と同じである。 解析結果とピッチマークのファイルの、読み書きの結果も変わらない | 残りがちょうど足りる場合と、1 バイト足りない場合 | 1、4 |
| R10 | 既存のテストが、期待値を変えずにすべて成功する。 保存形式、音、画面の文言のテストを含む | なし | 1 |
| R11 | テストの一覧が、design doc の `### テストカバレッジの比べ方` を満たす | なし | 2 |
| R12 | 本番コードのテストされていない行の数が、どのクレートでも増えない | 分岐元の main と同じ数と、1 行多い数 | 2 |
| R13 | `.github/workflows/` のファイルと、各クレートの `[dependencies]` が変わらない | なし | 3 |
| R14 | `## 実装範囲` の 7 種類の写しが、対象の箇所に残っていない | なし | 4 |
| R15 | `docs/tech-spec.md` と `docs/glossary.md` の記述が、変えた後の名前と置き場所に合っている | なし | なし (`### 文書`) |

## 受け入れ条件

1. `## 検証項目` の R1〜R15 をすべて満たす

## 実装計画で決めること

- 共通の関数と型の名前、引数、置くファイル
- 2 つの書き込みワーカーの違いの渡し方 (型の引数、トレイト、クロージャーなど)
- 書き込みワーカーの、スレッドを始められない経路と、依頼を送れない経路を、テストで通すための差し込み方。 この 2 つの経路を確かめる既存のテストは見つかっていない
- 読み込みと再リンクの違いの渡し方
- `cargo llvm-cov` のコマンドと、テストのコードを数から除く方法。 確保の検出 (`assert_no_alloc`) を使うテストを、計測のもとで動かせるか
- 7 種類を直す順と、コミットの分け方
- 各検証項目の具体値と確かめ方。 既存のテストで足りるものと、足すものの区別

## 範囲外

- テストの補助の整理 (f196) と、`Note` の組み立ての整理 (f197)
- design doc の `## 範囲外` の項目。 特に `migrate_*`、`setting_target`、`clears_alignment_reports`、`merge_scoops`、`merge_descents`、`merge_falls` と、優先「低」の項目
- 出力デバイスのサンプルレートの範囲 (`MIN_OUTPUT_RATE`、`MAX_OUTPUT_RATE`)
- 自動保存とプロジェクトの保存のワーカー
