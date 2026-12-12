# f043: 監査で見つかった文書の事実の誤りを直す (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-doc-audit-fixes-design.md](2026-12-12-doc-audit-fixes-design.md)
- type: docs
- 対象ファイル: `docs/superpowers/plans/2026-12-12-edge-drift.md`、`docs/superpowers/plans/2026-12-12-tuning-offset.md`、`README.md`、`docs/tech-stack.md`、`docs/tech-spec.md`、`docs/glossary.md`
- 依存: なし

## 目的

コードと文書の監査で見つかった文書の事実の誤り (計画書に残った個人のパス、Phase 1 のままの README の開発状況、tech-stack・tech-spec・glossary とコードや ADR との食い違い) を直す。 コードとアプリの挙動は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 背景 (コードとアプリの挙動は変えない) | `### 変えないもの` | 対象外 (範囲の定め) | V12 |
| 1. 計画書 2 件の個人のパスを一般的な表記に置き換える | `### 計画書の個人のパス` | 対象 | V1、V2 |
| 2. README の開発状況とロードマップを Phase 2 の現状に合わせ、特徴は変えない | `### README` | 対象 | V3、V4、V5 |
| 3. tech-stack の主要ライブラリ表から anyhow を消す | `### tech-stack` | 対象 | V6 |
| 4. tech-stack の「解析キャッシュ」を ADR 0019 に合う呼び方に直す | `### tech-stack` | 対象 | V7 |
| 5. tech-stack のライセンス表と主要ライブラリ表に追記する | `### tech-stack` | 対象 | V8、V9 |
| 6. tech-spec と glossary の `SelectionState` に注記する | `### SelectionState の注記` | 対象 | V10 |
| 7. glossary の `SourceCache` と `TimeRuler` をコードの名前に合わせる | `### glossary の名前` | 対象 | V11 |
| 8. menu.rs の古いコメントは範囲外 | `## 範囲外` | 対象外 (範囲外) | V12 |
| 範囲外 (f026〜f029 の番号の重複、仕様の未決事項、git の履歴の書き換え) | `## 範囲外` | 対象外 (範囲外) | V12 |

合意要件 9 は f044 に割り当てる。 進め方の合意 (Issue・worktree・PR で直す) は設計ステージと実装ステージの手順であり、本 feature には割り当てない (design doc の `## 合意要件の対応表`)。

## 変更内容

行番号は、本 doc の作成時点の main のものである。 対象は行番号ではなく、行の書き出しの文字列や節で特定する。

### 計画書の個人のパス

2 件の計画書の Task 2 の `**Files:**` の行を、次の文に置き換える。 ほかの行は変えない。

`docs/superpowers/plans/2026-12-12-edge-drift.md` の 116 行の変更後:

```text
**Files:** リポジトリのファイルは変えない。 測るコードはスクラッチのフォルダの `edgedrift-measure/` に置く。
```

`docs/superpowers/plans/2026-12-12-tuning-offset.md` の 120 行の変更後:

```text
**Files:** リポジトリのファイルは変えない。 測るコードはスクラッチのフォルダの `tuning-measure/` に置く。
```

変更前の行との違いは、括弧の中の絶対パスをサブフォルダの名前だけにしたことである (「スクラッチのフォルダ (`<絶対パス>/edgedrift-measure/`) に置く」を「スクラッチのフォルダの `edgedrift-measure/` に置く」にする)。

- 変更後のリポジトリ (PR の先端の、git が追跡するすべてのファイル) に、ドライブ文字から始まるユーザーのホームのフォルダの下の絶対パスを 1 つも残さない。 区切りが `/` でも `\` でも対象とする。 本 feature の実装ステージで作る実装計画と判断記録もこの対象に入る。 スクラッチのフォルダは、実装計画でも「スクラッチのフォルダ」と書き、絶対パスを書かない
- git の履歴は書き換えない

### README

`README.md` の次の 3 行を置き換える。 ほかの行は変えない。

| 行 | 行の書き出し | 変更 |
| --- | --- | --- |
| 7 | `> **開発状況**：` | 行全体を下の文に置き換える |
| 35 | `\| Phase 1 基盤 \|` | 「状況」の列のセルを `開発中` から `完了` に改める。 ほかのセルは変えない |
| 36 | `\| Phase 2 ピッチ編集 \|` | 「状況」の列のセルを `予定` から `開発中` に改める。 ほかのセルは変えない |

変更後の 7 行目は次のとおりとする。

```text
> **開発状況**：Phase 2（ピッチ編集）の開発中です。Phase 1 の機能（音源の読み込み、波形表示、カラオケとボーカルの同時再生、プロジェクト保存、Undo/Redo）と、Phase 2 のうちボーカルのピッチ解析、音符への自動分割、ピッチカーブと音符の表示が使えます。音符の編集、自動補正、WAV書き出しはまだ使えません。
```

- 使える機能は、Phase 1 の機能 (`## ロードマップ` の Phase 1 の行の「内容」の語) と、Phase 2 round 1 の機能 ([docs/tech-spec.md](../../tech-spec.md) の `## フェーズごとの実装の要点`) である。 ガイドの ①-1 は、README がガイドを説明していないため挙げない
- まだ使えない機能は、Phase 2 round 3 の音符の編集と自動補正 (お手本なしのピッチ補正) と、Phase 3 の WAV 書き出しである。 WAV 書き出しを挙げるのは、`## 想定する使い方` の手順 4 が書き出しを含み、読み手が今の版で書き出せると誤解しないためである
- 3 行目の紹介文、5 行目の冒頭の段落、`## 特徴` の節、`## ロードマップ` の Phase 3〜6 の行と見出しの行は変えない ([f001](2026-12-09-f001-readme-feature-status.md) の方針のまま)

### tech-stack

`docs/tech-stack.md` の次の箇所を変える。

| 箇所 | 変更 |
| --- | --- |
| 主要ライブラリの表の「エラー処理・ログ」の行 | anyhow を消し、tracing-subscriber を加える。 変更後の「第一候補」の列は thiserror、tracing、tracing-subscriber の 3 つとする |
| 主要ライブラリの表の「シリアライズ」の行 | 「解析キャッシュ」を「解析結果のファイル」に改める。 「解析キャッシュ」の語を文書に残さない |
| 主要ライブラリの表 | rfd の行 (用途はファイル選択ダイアログ) と windows-sys の行 (用途は Windows API の呼び出し。 補足にローカル時刻の時差の取得) を加える |
| 「ライセンス」の表の「個別に判断」の行 | 「例」の列に OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause を加える。 「扱い」の列に、この 3 つは ADR で許可したことと、出典 ([ADR 0001](../../adr/0001-gui-eframe-egui.md) が OFL-1.1・Ubuntu-font-1.0、[ADR 0010](../../adr/0010-engine-realtime.md) が BSD-1-Clause) を書く |

- 「解析結果のファイル」は、[docs/glossary.md](../../glossary.md) の `## プロジェクト` の用語 (`analysis`) と [ADR 0019](../../adr/0019-analysis-storage-and-cache.md) の定義 (プロジェクトの `analysis\` に保存する変更不可のファイル) に合わせた呼び方である
- 3 つのライセンスを「個別に判断」の区分に入れる理由は design doc の `### tech-stack の事実修正` のとおりである。 「使ってよい」の行と「使わない」の行は変えない
- 主要ライブラリの表に加えるのは rfd、windows-sys、tracing-subscriber の 3 つだけとする。 ほかに表にないクレートがあっても本 feature では加えない
- 変更後の「ライセンス」の表は、`deny.toml` の `allow` のすべての識別子を、どれかの行の「例」に含む

### SelectionState の注記

- `docs/tech-spec.md` の `## GUI の実装` の「選択状態（`SelectionState`：」で始まる箇条 (220 行) に注記を加える
- `docs/glossary.md` の `## 時間とテンポ` の表の「選択状態」の行 (80 行) の意味の欄に注記を加える
- 注記は、次の 2 点を含む
  - 1 つの型 (`SelectionState`) にまとめるのは Phase 2 の round 3 である
  - 現在は、選んだトラック (`VoxApp` のフィールド `VoxApp::selected_track`。 `crates/vox-app/src/app.rs`) と時間の範囲 (`TimelineState::selection`) を別々に持つ
- `SelectionState` の名前と、既存の意味の記述 (選んだトラック、時間の範囲、選んだ音符。 ドキュメントの外の 1 つの値で Undo/Redo の対象にしない。 補正の部分適用とは別のもの) は残す
- `docs/tech-spec.md` の表示の対象 (`vocal_editor_target`) の箇条 (216 行) の「`SelectionState` のトラック」は変えない

### glossary の名前

`docs/glossary.md` の次の 2 行を改める。 用語の欄 (「時間ルーラー」「ソースキャッシュ」) は変えない。

| 行 | 用語 | コード上の名前の欄 | 意味の欄に書くこと |
| --- | --- | --- | --- |
| 82 | 時間ルーラー | `TimeRuler` を消し、`tick_interval`、`tick_label`、`visible_ticks` を書く | タイムラインの上端の、分・秒の目盛り (今の意味)。 型はなく、目盛りの間隔・ラベル・表示する目盛りの一覧を vox-app の `ruler.rs` の関数で求め、`timeline.rs` が描くこと |
| 179 | ソースキャッシュ | `SourceCache` を消し、`PcmMap` を書く | デコード済み PCM を置くキャッシュファイル (`.pcm`) の集まり (今の意味)。 アプリ全体のキャッシュのフォルダの `pcm\` に置くこと。 `PcmMap` は 1 つの `.pcm` をメモリマップした値 (vox-io の `cache.rs`) であること |

- 用語の欄を残すのは、`## 再生・書き出し` の「先読み」の行が「ソースキャッシュ」の語を使うためである
- 書き換えた後の `docs/glossary.md` に `SourceCache` と `TimeRuler` の語を残さない

### 変えないもの

- 変更してよいのは、`### 計画書の個人のパス`・`### README`・`### tech-stack`・`### SelectionState の注記`・`### glossary の名前` が挙げる 6 ファイルの、各節が定める箇所だけとする
- このほかに差分に含まれてよいのは、本 feature の実装ステージで新しく作る実装計画 (`docs/superpowers/plans/` の下の新しいファイル) と判断記録 (`docs/thoughts/` の下の新しいファイル) だけである ([workflow-2-implementation-stage.md](../../rules/workflow-2-implementation-stage.md) の手順 2 と `## コミットとプッシュの実施主体`)。 `docs/superpowers/plans/` の既存のファイルは、上の 2 件の計画書のほかは変えない
- `crates/`、`deny.toml`、`Cargo.toml`、`Cargo.lock`、CI の設定、`CLAUDE.md`、ADR (`docs/adr/`)、design doc / feature doc (`docs/superpowers/specs/`)、既存の判断記録は変えない。 ADR 0002・0023 と f003 などの過去の feature doc に残る anyhow、`SelectionState`、`SourceCache`、`TimeRuler` の記述は、決めた時点の記録として残す

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| V1 | PR の先端の、git が追跡するすべてのファイルに、ドライブ文字から始まるユーザーのホームのフォルダの下の絶対パス (区切りは `/` と `\` の両方) がない | 出現が 0 件か 1 件以上か | 1 |
| V2 | 2 件の計画書の Task 2 の `**Files:**` の行が `### 計画書の個人のパス` の変更後の行と 1 文字も違わず、2 件のほかの行が変更前と同じである | なし | 1 |
| V3 | `README.md` の `> **開発状況**：` で始まる行が、`### README` の変更後の 7 行目と 1 文字も違わない | なし | 2 |
| V4 | `README.md` の `## ロードマップ` の表で、Phase 1 の行の「状況」が `完了`、Phase 2 の行の「状況」が `開発中` で、2 行のほかのセルと Phase 3〜6 の行が変更前と同じである | なし | 2 |
| V5 | `README.md` の行のうち、`> **開発状況**：` の行と `## ロードマップ` の Phase 1・Phase 2 の行のほかが変更前と同じで、行数が変わらない (3 行目、5 行目、`## 特徴` の節を含む) | なし | 2 |
| V6 | `docs/tech-stack.md` に anyhow がなく、「エラー処理・ログ」の行の「第一候補」の列が thiserror、tracing、tracing-subscriber の 3 つである | 出現が 0 件か 1 件以上か | 3、5 |
| V7 | `docs/tech-stack.md` に「解析キャッシュ」がなく、「シリアライズ」の行が独自のバイナリ形式の用途を「解析結果のファイル」と書いている | 出現が 0 件か 1 件以上か | 4 |
| V8 | `deny.toml` の `allow` のすべての識別子が、`docs/tech-stack.md` の「ライセンス」の表のどれかの行の「例」にある。 OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause は「個別に判断」の行にあり、同じ行に ADR で許可したことと出典の ADR (0001、0010) が書かれている。 「使ってよい」と「使わない」の行は変更前と同じである | `allow` の識別子が表に含まれるか含まれないか | 5 |
| V9 | `docs/tech-stack.md` の主要ライブラリの表に rfd と windows-sys の行があり、それぞれの用途が `### tech-stack` の表のとおりである。 表に加わったクレートが rfd、windows-sys、tracing-subscriber の 3 つだけである | なし | 5 |
| V10 | `docs/tech-spec.md` の「選択状態（`SelectionState`：」で始まる箇条と、`docs/glossary.md` の「選択状態」の行に、`### SelectionState の注記` の 2 点を含む注記があり、`SelectionState` の名前と既存の意味の記述が残っている。 `docs/tech-spec.md` の `vocal_editor_target` の箇条が変更前と同じである | なし | 6 |
| V11 | `docs/glossary.md` に `SourceCache` と `TimeRuler` がない。 「ソースキャッシュ」の行のコード上の名前が `PcmMap`、「時間ルーラー」の行のコード上の名前が `tick_interval`、`tick_label`、`visible_ticks` で、意味の欄が `### glossary の名前` の表のとおりである。 これらの名前が `crates/` のコードに実在する (`PcmMap` は `crates/vox-io/src/cache.rs`、3 つの関数は `crates/vox-app/src/ruler.rs`) | `SourceCache`・`TimeRuler` の出現が 0 件か 1 件以上か | 7 |
| V12 | 変更の差分に含まれるファイルが、`### 変えないもの` が認めるファイルだけである (`crates/` を含まない)。 6 ファイルの中の差分が、`## 変更内容` の各節が定める箇所だけに収まる | 差分のファイルが認めた範囲の内か外か | 背景、8、範囲外 |

## 受け入れ条件

1. `## 検証項目` の V1〜V12 をすべて満たす

## 実装計画で決めること

- `docs/tech-stack.md` の主要ライブラリの表に加える rfd と windows-sys の行の位置と、「補足・リスク」の列の文面
- 「ライセンス」の表の「個別に判断」の行の「扱い」の列に書く文面 (ADR で許可したことと出典の ADR の書き方)
- `SelectionState` の注記の文面と、既存の文への組み込み方 (既存の文に足すか、別の文にするか)
- glossary の「時間ルーラー」と「ソースキャッシュ」の行の意味の欄の文面
- V1〜V12 を確かめる手段 (検証コマンドか手作業の確認か)、そのコマンドと期待値。 V1 の検索パターンに個人のユーザー名を literal で書かない方法 (ユーザー名を含めず、ドライブ文字とホームのフォルダの形で探すなど)

## 範囲外

- `crates/vox-app/src/app/menu.rs` の古いコメント (「Phase 2 以降の機能のため常に無効」)。 コードの変更になるため
- feature doc の番号 f026〜f029 の重複の振り直し (別の Issue で扱う)
- 仕様の未決事項 (リサンプル時のビット一致、クリップ、解析失敗の文、ステータス表示を隠したときの進捗)。 round 2・round 3 の設計か、個別の Issue で扱う
- git の履歴に残る個人のパスの書き換え
- `CLAUDE.md` の変更 (f044 で扱う)
- ADR、過去の design doc / feature doc、既存の判断記録の書き換え
