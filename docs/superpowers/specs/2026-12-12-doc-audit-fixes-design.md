# 監査で見つかった文書の誤りを直す (design doc)

- 日付: 2026-12-12
- 対象ファイル: `docs/superpowers/plans/2026-12-12-edge-drift.md`、`docs/superpowers/plans/2026-12-12-tuning-offset.md`、`README.md`、`docs/tech-stack.md`、`docs/tech-spec.md`、`docs/glossary.md`、`CLAUDE.md` (プロジェクトの CLAUDE.md)
- Phase: 該当なし (文書と規約の変更。 アプリのコードと挙動は変えない)

## 背景

コードと文書の監査で、次の誤りが見つかった。

- 実装計画 2 件 (`2026-12-12-edge-drift.md` の Task 2、`2026-12-12-tuning-offset.md` の Task 2) の `**Files:**` の行に、スクラッチのフォルダの絶対パスが書かれている。 このパスは、ドライブ文字から始まるユーザーのホームのフォルダの下にあり、Windows のユーザー名を含む。 公開リポジトリに個人のパスをコミットしないという [CLAUDE.md](../../../CLAUDE.md) の `## ライセンス` の定めに反する
- `README.md` の `> **開発状況**` の行は「開発初期（Phase 1）です。まだ利用できる機能はありません。」のままで、`## ロードマップ` の表は Phase 1 を「開発中」、Phase 2 を「予定」としている。 現状は、Phase 1 は完了し、Phase 2 は round 1 (ピッチ解析、音符への自動分割、ピッチカーブと音符の表示、ガイドの ①-1) まで実装済みで、音符の編集と自動補正 (round 3) は未実装である ([docs/tech-spec.md](../../tech-spec.md) の `## フェーズごとの実装の要点`)
- `docs/tech-stack.md` の主要ライブラリの表の「エラー処理・ログ」の行が anyhow を挙げている。 [docs/tech-spec.md](../../tech-spec.md) の `## エラー処理` と [ADR 0022](../../adr/0022-phase1-changes-from-tech-spec.md) は anyhow を使わないと決めている
- `docs/tech-stack.md` の「シリアライズ」の行が、独自のバイナリ形式の用途を「解析キャッシュ」と呼んでいる。 [ADR 0019](../../adr/0019-analysis-storage-and-cache.md) は、解析結果をキャッシュではなく、プロジェクトのフォルダの `analysis\` に保存する変更不可のファイルと定義している
- `deny.toml` の `allow` には、`docs/tech-stack.md` の「ライセンス」の表にない OFL-1.1、Ubuntu-font-1.0 ([ADR 0001](../../adr/0001-gui-eframe-egui.md))、BSD-1-Clause ([ADR 0010](../../adr/0010-engine-realtime.md)) がある。 依存にある rfd ([ADR 0007](../../adr/0007-app-rfd.md))、windows-sys ([ADR 0016](../../adr/0016-app-windows-sys.md))、tracing-subscriber ([ADR 0024](../../adr/0024-core-tracing.md)) は、主要ライブラリの表にない
- `docs/tech-spec.md` の `## GUI の実装` と `docs/glossary.md` は選択状態を `SelectionState` と呼んでいるが、コード (`crates/`) にこの名前はない。 現在は、選んだトラックを `VoxApp` のフィールド `VoxApp::selected_track` (`crates/vox-app/src/app.rs`) が、時間の範囲を `TimelineState::selection` (`crates/vox-app/src/timeline.rs`) が別々に持つ
- `docs/glossary.md` の `SourceCache` と `TimeRuler` は、コードにない名前である。 実体は、vox-io の `PcmMap` (`crates/vox-io/src/cache.rs`) と、vox-app の `ruler` モジュール (`crates/vox-app/src/ruler.rs`) の関数 `tick_interval`、`tick_label`、`visible_ticks` である
- `CLAUDE.md` の `## リリース段階` は現在の Phase を持つが、Phase を進めたときに README を合わせる定めがない。 README の開発状況が Phase 1 のまま残ったのはこのためである

## 合意要件

背景: コードと文書の監査で見つかった文書の誤りを直す。コードとアプリの挙動は変えない。

A. 文書の事実修正 (feature 1)
1. 計画書 2 件 (`docs/superpowers/plans/2026-12-12-edge-drift.md`、`docs/superpowers/plans/2026-12-12-tuning-offset.md`) の個人のパスを、「スクラッチのフォルダ」という一般的な表記に置き換える。
2. `README.md` の「開発状況」を Phase 2 の現状に合わせる。ロードマップは Phase 1 を「完了」、Phase 2 を「開発中」にする。「特徴」の節は f001 の方針 (初期リリース基準で書く) のまま変えない。
3. `docs/tech-stack.md` の主要ライブラリ表から `anyhow` を消す。
4. `docs/tech-stack.md` の「解析キャッシュ」を、ADR 0019 の定義に合う呼び方に直す。
5. `docs/tech-stack.md` のライセンス表に、deny.toml で許可済みの OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause を加える。主要ライブラリ表に rfd、windows-sys、tracing-subscriber を加える。
6. `docs/tech-spec.md` と `docs/glossary.md` の `SelectionState` に、「1 つの型にまとめるのは round 3。現在は選んだトラックと時間範囲を別々に持つ」と注記する。名前は round 3 で使うので残す。
7. `docs/glossary.md` の `SourceCache` と `TimeRuler` を、コードの実際の名前 (`PcmMap`、`ruler` モジュールの関数) に合わせる。
8. `crates/vox-app/src/app/menu.rs` の古いコメント (「Phase 2 以降の機能のため常に無効」) は、コードの変更になるため範囲外とする。

B. README を更新する規約 (feature 2)
9. CLAUDE.md の「リリース段階」に、「現在の Phase を進めるときは README の開発状況とロードマップも同じ PR で更新する」という 1 文を加える。

範囲外
- feature doc の番号 f026〜f029 の重複 (振り直すと、コードコメント、ADR、判断記録の参照をすべて直すことになるため、別の Issue として扱う)。
- 仕様の未決事項 (リサンプル時のビット一致、クリップ、解析失敗の文、ステータス表示を隠したときの進捗)。round 2・round 3 の設計か、個別の Issue で扱う。
- git の履歴に残る個人のパスの書き換えはしない (含まれるのは Windows のユーザー名だけで、ファイルの修正だけにとどめる)。

進め方の合意: A と B はどちらも Issue を作り、worktree と PR で直す (計画書、README、tech-spec などは main へ直接コミットできる対象に入らないため)。

## 設計

### 方針

- 変えるのは文書だけとする。 `crates/` のコード、`deny.toml`、`Cargo.toml`、`Cargo.lock`、CI の設定は変えない
- ADR (`docs/adr/`)、過去の design doc / feature doc (`docs/superpowers/specs/`)、判断記録 (`docs/thoughts/`) は、決めた時点の記録であり書き換えない。 ADR 0002 の anyhow、ADR 0023 の `SelectionState`、f003 の feature doc の `SourceCache` と `TimeRuler` などの記述は残す
- 既存の計画書 (`docs/superpowers/plans/`) のうち変えるのは、合意要件 1 の 2 件の個人のパスの行だけとする。 実装ステージで新しく作る実装計画と判断記録は、差分に含まれてよい
- 合意要件 A (f043) と B (f044) は、どちらも Issue を作り、worktree と PR で直す (進め方の合意)。 計画書、README、tech-spec などは、設計ステージで main へ直接コミットできる文書 (design doc / feature doc と判断記録) に入らないため

### 個人のパスを消す (合意要件 1)

- 2 件の計画書の `**Files:**` の行から、ユーザーのホームのフォルダの下の絶対パスを消す。 置き換えた後の文は、スクラッチのフォルダの中のサブフォルダの名前 (`edgedrift-measure/`、`tuning-measure/`) だけを残す形にする。 文面は f043 で確定させる
- 変更後のリポジトリ (PR の先端の、git が追跡するすべてのファイル) に、ドライブ文字から始まるユーザーのホームのフォルダの下の絶対パスを 1 つも残さない。 f043 の実装ステージで作る実装計画と判断記録も、この対象に入る
- git の履歴は書き換えない (範囲外)

### README の開発状況とロードマップ (合意要件 2)

- `> **開発状況**` の行を、Phase 2 の開発中であること、使える機能 (Phase 1 の機能と Phase 2 round 1 の機能。 README はガイドを説明していないため、ガイドの ①-1 は挙げない)、まだ使えない機能 (音符の編集と自動補正、Phase 3 の WAV 書き出し) が一意に読める文に置き換える。 文面は f043 で literal に確定させる
- `## ロードマップ` の表は、Phase 1 の行の「状況」を「完了」に、Phase 2 の行の「状況」を「開発中」にする。 表のほかのセルは変えない
- 3 行目の紹介文、5 行目の冒頭の段落、`## 特徴` の節は変えない ([f001](2026-12-09-f001-readme-feature-status.md) の方針のまま)

### tech-stack の事実修正 (合意要件 3、4、5)

- 主要ライブラリの表の「エラー処理・ログ」の行から anyhow を消す
- 「シリアライズ」の行の「解析キャッシュ」を「解析結果のファイル」に改める。 [docs/glossary.md](../../glossary.md) の `## プロジェクト` の「解析結果のファイル」(`analysis`) と、ADR 0019 の定義 (プロジェクトの `analysis\` に保存する変更不可のファイル) に合わせる
- 「ライセンス」の表の「個別に判断」の区分に、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause を加え、ADR で許可したことと出典の ADR を示す。 区分をこう決めた理由は次のとおり
  - 3 つとも、ADR の「許可に加えるライセンス」を経て `deny.toml` の `allow` に加えた。 同じ経路で許可した MPL-2.0 ([ADR 0003](../../adr/0003-decoder-symphonia.md)) は「個別に判断」の区分にある
  - 「使ってよい」の区分の例は、ADR なしで許可した 7 つと一致している。 ここに加えると、今後の依存の追加で ADR による整理が要るかの読み方が変わる
- 主要ライブラリの表に、rfd (ADR 0007)、windows-sys (ADR 0016)、tracing-subscriber (ADR 0024) を加える。 加えるのはこの 3 つだけとし、ほかに表にないクレートがあっても本件では加えない

### SelectionState の注記 (合意要件 6)

- `docs/tech-spec.md` の `## GUI の実装` の選択状態の定義の文 (「選択状態（`SelectionState`：…）は、」で始まる文) と、`docs/glossary.md` の「選択状態」の行に、1 つの型 (`SelectionState`) にまとめるのは round 3 で、現在は選んだトラックと時間の範囲を別々に持つことを注記する。 `SelectionState` の名前と、既存の意味の記述は残す
- `docs/tech-spec.md` の `## GUI の実装` の表示の対象 (`vocal_editor_target`) の文の「`SelectionState` のトラック」は変えない。 同じ節の定義の文に注記を置くため

### glossary の名前をコードに合わせる (合意要件 7)

- 「ソースキャッシュ」の行のコード上の名前を `PcmMap` に改め、意味の欄を `PcmMap` の実体に合わせる。 用語の名前 (「ソースキャッシュ」) は、`## 再生・書き出し` の「先読み」の行が使うため残す
- 「時間ルーラー」の行のコード上の名前を `ruler` モジュールの関数に改め、意味の欄に、型がなく関数で目盛りを求めることを書く。 用語の名前は残す

### README を更新する規約 (合意要件 9)

- `CLAUDE.md` の `## リリース段階` に、「現在の Phase を進めるときは README の開発状況とロードマップも同じ PR で更新する」という 1 文を加える。 「現在の Phase を進める」は、同じ節の「現在の Phase：」の値を変えることを指す
- `CLAUDE.md` のほかの節は変えない。 `CLAUDE.md` の変更は、CLAUDE.md の `### 設計と実装の原則` の原則 2 (原則 6 の末尾の文) と進め方の合意により、Issue・worktree・PR で行う

### 範囲外 (合意要件 8 と範囲外)

- `crates/vox-app/src/app/menu.rs` の古いコメントは、コードの変更になるため直さない
- feature doc の番号 f026〜f029 の重複、仕様の未決事項、git の履歴の書き換えは扱わない
- Phase の途中の round の完了 (例: round 3 で音符の編集が使えるようになる) では f044 の規約は働かないため、round 3 の設計で README の開発状況を見直す

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| `SelectionState` を文書から消し、コードの現状 (選んだトラックと時間の範囲を別々に持つ) に書き換える | round 3 で音符の選択を足すときに、この名前の型を作る計画である。 名前を残し、注記で現状との差を示す |
| f026〜f029 の番号の振り直しを同じ feature に含める | 振り直すと、コードのコメント、ADR、判断記録の参照をすべて直すことになり、修正の範囲が広い。 事実の修正とは目的も違うため、別の Issue とする |
| git の履歴を書き換えて個人のパスを消す | 公開済みの履歴を書き換える害が、ユーザー名が残る害より大きい |

## feature doc

| feature-id | feature doc | 内容 |
| --- | --- | --- |
| f043 | [2026-12-12-f043-doc-fact-fixes.md](2026-12-12-f043-doc-fact-fixes.md) | 計画書 2 件、README、tech-stack、tech-spec、glossary の事実の誤りを直す |
| f044 | [2026-12-12-f044-readme-update-rule.md](2026-12-12-f044-readme-update-rule.md) | `CLAUDE.md` の `## リリース段階` に、Phase を進めるときに README を同じ PR で更新する 1 文を加える |

f043 と f044 は変えるファイルが重ならず、互いに依存しない。 どちらを先にマージしてもよい。 f044 は規約の変更、f043 は文書の事実の修正で、目的が違うため分ける。

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 背景 (コードとアプリの挙動は変えない) | f043、f044 | `### 方針` | 対象外 (範囲の定め。 f043 の V12、f044 の V3 で確かめる) |
| 1. 計画書 2 件の個人のパスを一般的な表記に置き換える | f043 | `### 個人のパスを消す` | 対象 |
| 2. README の開発状況とロードマップを Phase 2 の現状に合わせ、特徴は変えない | f043 | `### README の開発状況とロードマップ` | 対象 |
| 3. tech-stack の主要ライブラリ表から anyhow を消す | f043 | `### tech-stack の事実修正` | 対象 |
| 4. tech-stack の「解析キャッシュ」を ADR 0019 に合う呼び方に直す | f043 | `### tech-stack の事実修正` | 対象 |
| 5. tech-stack のライセンス表と主要ライブラリ表に追記する | f043 | `### tech-stack の事実修正` | 対象 |
| 6. tech-spec と glossary の `SelectionState` に注記する | f043 | `### SelectionState の注記` | 対象 |
| 7. glossary の `SourceCache` と `TimeRuler` をコードの名前に合わせる | f043 | `### glossary の名前をコードに合わせる` | 対象 |
| 8. menu.rs の古いコメントは範囲外 | f043 | `### 範囲外` | 対象外 (範囲外) |
| 9. CLAUDE.md の「リリース段階」に README を更新する 1 文を加える | f044 | `### README を更新する規約` | 対象 |
| 範囲外 (f026〜f029 の番号の重複、仕様の未決事項、git の履歴の書き換え) | f043、f044 | `### 範囲外` | 対象外 (範囲外) |
| 進め方の合意 (A と B は Issue・worktree・PR で直す) | 割り当てなし | `### 方針` | 対象外 (設計ステージと実装ステージの手順であり、feature には割り当てない) |

## 登録 Issue

| feature-id | Issue |
| --- | --- |
| f043 | #94 |
| f044 | #95 |
