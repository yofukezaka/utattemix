# CLAUDE.md

歌ってみた音源のボーカルを編集・MIXする Windows 向けデスクトップアプリ。Rust と egui/eframe で作る。

## ライセンス

MIT ライセンスのオープンソースとして、GitHub の公開リポジトリで公開する（[LICENSE.md](LICENSE.md)）。

- 依存ライブラリと同梱するモデルは、MIT で配布できるライセンスのものに限る。判断基準は [docs/tech-stack.md](docs/tech-stack.md) の「ライセンス」を参照。 依存ライブラリや同梱するモデルのライセンスを判断するときに読む。
- 公開リポジトリなので、秘密情報（APIキー、個人のパス、手元の音源）をコミットしない。

## 関連ドキュメント

必要になったときに読むこと。

CLAUDE.md では `@` インポートを使わず、通常のリンクで参照する。 `@` の直後にパスを書くと、セッション開始時に参照先の全文が読み込まれるため。

- [docs/spec.md](docs/spec.md) ：機能仕様。機能を実装・変更するときに読む。
- [docs/tech-stack.md](docs/tech-stack.md) ：技術スタックとライブラリ選定基準。依存ライブラリを追加・変更するときに読む。
- [docs/tech-spec.md](docs/tech-spec.md) ：内部仕様（クレート構成、データモデル、レンダリング、スレッド設計、テスト戦略など）。設計に関わる実装や、新しいクレート・モジュールを作るときに読む。
- [docs/glossary.md](docs/glossary.md) ：用語とコード上の名前の対応表。新しい型・関数・UI の文言に名前を付けるときに読む。
- [docs/design-system.md](docs/design-system.md) ：GUI のデザインシステム（色、文字、余白、部品、文言の書き方）。画面の見た目や文言を作る・変えるときに読む。
- [docs/test-audio.md](docs/test-audio.md) ：テスト用音源の方針。音声ファイルをリポジトリに追加する前、音源を使うテストを書く前に必ず読む。
- [docs/release.md](docs/release.md) ：公開の手順。版を上げるとき、公開の準備をするとき、配布物の作り方を変えるときに読む。

## 開発コマンドと規約

| 用途 | コマンド |
| --- | --- |
| ビルド | `cargo build --workspace` |
| 起動 | `cargo run -p vox-app` |
| フォーマット | `cargo fmt --all` (検査は `cargo fmt --all -- --check`) |
| lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| テスト | `cargo test --workspace` |
| ライセンス検査 | `cargo deny check licenses` |
| ライセンス表記の一覧を作り直す | `pwsh scripts/update-license-notices.ps1` (検査は `pwsh scripts/update-license-notices.ps1 -Check`) |
| ADR の検査 | `pwsh scripts/check-adr.ps1` |

- CI (`.github/workflows/ci.yml`) はフォーマット・lint・テスト・ライセンス検査・ライセンス表記の一覧の検査の 5 つを、`test-lib`、`lint-and-bin`、`test-integration` の 3 つのジョブに分けて実行する。 main への push では、PR で確かめた中身と同じなら、省くことがある (`.github/workflows/main.yml` と `scripts/decide-main-ci.ps1`。 省く条件は [design doc](docs/superpowers/specs/2026-12-28-ci-time-design.md) の `### 省略の判定`)。 ADR の検査は CI では実行しないため、依存を変えた PR では手元で実行する。
- 依存ライブラリを追加したら、`docs/adr/README.md` のテンプレートで ADR を書く。
- コミットメッセージは `<種別>: <要約>` の形で、要約を日本語で書く。 種別は `feat`、`fix`、`style`、`refactor`、`docs`、`perf`、`test`、`build`、`ci`、`chore` から選ぶ。

## 目的

- 最も重要な価値は、知識のない人でも、手順に沿って進めるだけで歌が上手く聴こえるように直せること。
- 自動補正の結果は、目で見ながら音符単位で手で直せる。 手で直した値は自動補正で変わらない。

## 守るべき原則

すべての機能に適用する。どれかを破る実装は、ほかの条件が良くても採用しない。

1. **非破壊**：読み込んだ音声ファイルを変更・上書きしない。編集（音符、補正、トラック設定、エフェクト、解析結果の修正）はすべてUndoで取り消せる。
2. **音質を保つ**：編集を繰り返しても音質が劣化しない。編集していない部分と補正率0%の部分は、元の音とビット単位で同一に再生・書き出しされる。処理速度のために音質を犠牲にしない。
3. **手動編集が優先**：ユーザーが手で直した値は、再解析や自動補正で変わらない。上書きはユーザーが明示的に選んだときだけ行う。
4. **聴いた音がそのまま書き出される**：プレビューで聴いた音と書き出した音に、聴いて分かる差がない。
5. **解析結果は確定値ではない**：自動解析の結果（テンポ、拍、発音位置、音符境界、同期、移調量など）はすべてユーザーが修正でき、修正後の値がほかの機能でも使われる。
6. **歌唱表現を残す**：自動補正は音符の中心音高と開始位置を動かし、ビブラート・しゃくり・フォール・立ち上がりなどの表現は保つ。

## リリース段階

現在の Phase：3

| 段階 | ユーザーに提供する機能 |
| --- | --- |
| Phase 1: 基盤 | 読み込み、波形とタイムライン、カラオケとボーカルの同時再生、トラックの開始位置補正、複数トラック、プロジェクト保存・読み込み、Undo/Redo |
| Phase 2: ピッチ編集 | ピッチ解析 (音符分割に使う発音検出を含む)、ピッチカーブと音符の表示、音高変更、分割・結合、ピッチカーブ編集、揺れの量の調整、削除 (無音化)、複数選択、お手本なしのピッチ補正 (キーは手で選ぶ)、ガイドの ①-2・①-3 (ピッチだけ)・①-4 |
| Phase 3: タイミング編集 | BPM・拍の解析、発音位置の表示と修正、開始位置と長さの変更、時間伸縮、拍へのクオンタイズ、WAV書き出し、キーの自動判定、歌い出しの開始位置の自動補正、タイミングの自動補正、ガイドの ①-1 と ④、テンポとキーの解析のやり直し、歌い出しの位置の解析のやり直し、音符のすべての値を解析値に戻す、手で直した値の上書き、ループ範囲、最近使ったプロジェクト、ヘルプ (使い方、ショートカット一覧、ライセンス表記、バージョン情報)、配布 (ZIP) |
| Phase 4: オリジナルとの比較 | ボーカル分離、オニオンスキン、時間軸同期と同期アンカー、原曲とのキーの差 (移調量) の自動推定と手での変更、ガイドの ②-1、お手本の歌声の解析のやり直し |
| Phase 5: オリジナル基準の補正 | ピッチ補正、タイミング補正、ガイドの ②-2、ピッチ補正の基準の切り替え、もっと補正の取り消し |
| Phase 6: MIX | エフェクト、センド、ノーマライズとマキシマイザー、書き出し対象の選択、音量の自動補正 (声の大きさ、バランスと音圧)、ガイドの ③、音符ごとの音量の手での変更、レベルメーター、声の大きさの取り消し、バランスと音圧の取り消し |

- Phase 3 の完了を初期リリースとする。
- Phase 3 の完了 (初期リリース) で、ガイドの ① 基本補正と ④ 書き出しを通して使える。
- 各段階の終わりで、起動して使える状態を保つ。現在の Phase より先の機能には手を付けない。
- 現在の Phase を進めるときは README の開発状況とロードマップも同じ PR で更新する。 対象は、この節の「現在の Phase：」の値を変える PR で、その PR で `README.md` の `> **開発状況**` の行と `## ロードマップ` の表の「状況」の列を、変えた後の Phase に合わせる。

## 作業の進め方

- ユーザーから見える挙動を `docs/spec.md` にない形で追加・変更する場合は、実装する前に確認する。それ以外の細かな判断は合理的に決め、完了時に伝える。
- 仮実装や未完成の機能を完成として扱わない。完了時には、未実装の部分と既知の問題を必ず伝える。

## 開発ワークフロー

本プロジェクトは superpowers Skills をベースとした設計ステージと実装ステージの 2 ステージ開発を厳守する。

### ステージ規約

- 設計ステージ: [docs/rules/workflow-1-design-stage.md](docs/rules/workflow-1-design-stage.md)
- 実装ステージ: [docs/rules/workflow-2-implementation-stage.md](docs/rules/workflow-2-implementation-stage.md)

判定: 新しい機能・変更の相談を受けたら設計ステージ、 GitHub Issue の実装依頼を受けたら実装ステージ。 規約文書 (`docs/rules/`) とエージェント定義・スキル (`.claude/`) の変更もこの判定に従う。 どちらのステージかを判定したら、着手前に該当する規約のファイルを Read する。

### 設計と実装の原則

1. Issue Driven Development: GitHub Issue に紐づかない実装は行わない。 Issue にないことを実装する際は別 Issue を作る提案をする
2. 実装ステージでの main への直接コミット禁止。 実装は必ず worktree を作り、 PR レビュー合格後マージする。 設計ステージで作成・修正するドキュメント (design doc / feature doc と `docs/thoughts/` への判断記録文書) は main へ直接コミットしてよい
3. オーケストレーターは仕様書とコードを直接書かない。 design doc / feature doc の執筆とレビュー、コードの実装とレビューはサブエージェントに委譲する。 例外として、オーケストレーターが直接行ってよい機械的な修正は、design doc / feature doc の意味・挙動を変えないもの (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正) に限る。 例外を使える経路などの条件は [workflow-1-design-stage.md](docs/rules/workflow-1-design-stage.md) の `## spec-writer への委譲` に従う
4. 実装手順は superpowers:test-driven-development を厳守する。 Issue の内容からテストを書き、その後に実装する
5. コードの実装が「完了した」と宣言する前に superpowers:verification-before-completion を必ず実行する
6. 規約文書 (`docs/rules/`) とエージェント定義・スキル (`.claude/`) の変更も 2 ステージ制の対象とする。 Issue を作成し、worktree と PR で修正する。 main への直接コミットは禁止する。 原則 2 が main への直接コミットを許すのは design doc / feature doc と `docs/thoughts/` の判断記録に限る

## 判断結果の記録

設計時、実装時のどちらでも、 Claude Code 自身が複数の選択候補に迷った末にアクションを決定したとき、選択候補と選択結果、選定理由を `docs/thoughts` の中に記録しておくこと。 判断に迷うことがあった場合は `docs/thoughts` に同様の課題がすでに記載されているかどうか検索して参考にする。

記録は `docs/thoughts/YYYY-MM-DD-<topic>.md` に 1 件 1 ファイルで作成し、日付・対象・選択肢・選んだ理由を書く。 設計ステージで反映しないと判断した Minor の理由もこの形式で記録する。

`docs/thoughts/` は判断の記録であり規約ではない。 記録の内容が現行の規約と矛盾する場合は規約を優先する。

## サブエージェントのモデル指定

- 執筆 (spec-writer) 系サブエージェント: `model: "opus"`, `effort: "medium"`
  - 設計ステージの design doc / feature doc の執筆と要件レビューゲート / 仕様レビューゲートの指摘反映
- 仕様レビュー (spec-reviewer) 系サブエージェント: `model: "opus"`, `effort: "high"`
  - 設計ステージの要件レビューゲート / 仕様レビューゲートの spec-reviewer
- 実装 (implementer) 系サブエージェント: `model: "sonnet"`, `effort: "high"`
  - 修正ループ round 4-5 のエスカレーション実装者: `model: "opus"`, `effort: "xhigh"`
- コードレビュー (code-reviewer) 系サブエージェント: `model: "opus"`, `effort: "high"`
  - superpowers:requesting-code-review の code-reviewer
  - superpowers:subagent-driven-development の task-reviewer / re-review / 最終ブランチレビュー
- 相談役 (consultant) 系サブエージェント: `model: "opus"`, `effort: "xhigh"`
  - 設計ステージの執筆方針の相談、エスカレーションの相談、`implementer` の行き詰まりと `code-reviewer` の判定不能の相談
- 上記以外の調査・探索系サブエージェント: `model: "sonnet"` を既定とする

組み込みの `/code-review` `/security-review` は別の dispatch 経路のため本ルールの対象外。

## サブエージェントの dispatch の失敗

サブエージェントの dispatch (`Agent` / `SendMessage`) の呼び出し自体が失敗したときの扱いは [docs/rules/subagent-dispatch.md](docs/rules/subagent-dispatch.md) に従う。 dispatch が失敗したときに subagent-dispatch.md を読む。

## 相談役 consultant の使用

consultant-usage.md が定める場面 (執筆方針の相談、エスカレーション、`implementer` の行き詰まり、`code-reviewer` の判定不能) で、オーケストレーターは相談役の consultant を dispatch して相談する。 いつ相談するか、dispatch で渡すもの、相談の上限、失敗したときの扱いは [docs/rules/consultant-usage.md](docs/rules/consultant-usage.md) に従う。 consultant を dispatch するかを判断する前に consultant-usage.md を読む。
