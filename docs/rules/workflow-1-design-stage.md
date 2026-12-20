---
name: workflow-1-design-stage
description: 設計ステージ: 要件整理、設計文書作成、 Issue 登録
---

目的: superpowers:brainstorming skill を使用して design doc を固め、実装単位の GitHub Issue として登録する。
このステージではコードを一切書かない。

design doc / feature doc の執筆は執筆エージェント `spec-writer` が行う。 成果物の確認と Issue の承認はレビューエージェント `spec-reviewer` が行う。 人間の関与は brainstorming の対話と、合意要件の確認に限る。

## 前提

`spec-writer` の定義は [spec-writer.md](../../.claude/agents/spec-writer.md) に、`spec-reviewer` の定義は [spec-reviewer.md](../../.claude/agents/spec-reviewer.md) を使用する。

design doc / feature doc の記述深度 (設計で決める範囲と実装計画で決める範囲) は [design-depth.md](design-depth.md) に従う。

## 手順

1. superpowers:brainstorming を起動し、ユーザーと対話して設計を固める。 対話はオーケストレーターが行い、 design doc の執筆は手順 2 の確認後に `spec-writer` へ委譲する (`## spec-writer への委譲` を参照) 。 保存先は `docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md`。 brainstorming skill が design doc の保存を促しても、オーケストレーターは書かず `spec-writer` に委譲する
2. 対話で合意した要件を箇条書きにしてユーザーに提示し、確認を得る。 確認済みの合意要件は `spec-writer` への dispatch で渡し、 design doc の `## 合意要件` 節への転記は `spec-writer` が行う。 これがレビューの判定基準となる。 確認が得られない場合は指摘を反映して再提示し、確認が得られるまで本手順を繰り返す
3. `spec-writer` に design doc の内容を「独立して実装・マージ可能な機能の単位」に分割させ、 feature doc として `docs/superpowers/specs/YYYY-MM-DD-<feature-id>-<feature>.md` に保存させる。 design doc への feature doc へのリンクの追加も `spec-writer` が行う。 design doc と feature doc は手順 2 の確認後にひとつの dispatch でまとめて依頼してよい。 分けて依頼する場合は、 feature doc の執筆は同じ `spec-writer` に `SendMessage` で継続する。 feature-id の番号は `### feature-id の採番` に従って振る
4. 要件レビューゲートを実行し、`PASS` を得る
5. feature doc を `gh issue create` で GitHub Issues に登録する。 Issue には feature doc へのリンクを含める
6. 仕様レビューゲートを Issue ごとに実行し、すべての Issue で `PASS` を得る
7. すべての Issue が `PASS` した後に、`gh issue edit <番号> --add-label approved` で全 Issue にラベルを付与する
8. design doc の `## 登録 Issue` 節に登録した Issue 番号の一覧を記録し、ユーザーに報告する
9. 設計ステージを終了する。 brainstorming skill は完了後に writing-plans を促すが従わない。 writing-plans は実装ステージで Issue ごとに行う

作成・修正した design doc / feature doc / 判断記録は、その都度 main へ直接コミットする。 新しい feature doc を含むコミットを main へ push する直前に、`### feature-id の採番` の 3 の確認を行う。

## spec-writer への委譲

design doc / feature doc の執筆と、要件レビューゲート / 仕様レビューゲート の指摘の反映 (PASS 後の Minor を含む) は `subagent_type: spec-writer` に委譲する。 model と effort は [spec-writer.md](../../.claude/agents/spec-writer.md) の frontmatter が持つため、dispatch 時に `model` も `effort` も渡さない。

初回の dispatch の前に、`### 執筆方針の相談` に従って consultant に執筆方針をまとめさせる。 初回の dispatch プロンプトには次を渡す。

- 手順 2 でユーザーの確認を得た合意要件
- 対話で検討して却下した代替案と理由
- 参照すべき既存 doc / コード / 規約のファイルパス
- 書式の参考にする直近の design doc / feature doc のパス
- design doc のファイル名、feature doc の feature-id の開始番号 (`### feature-id の採番` に従ってオーケストレーターが確かめた番号。 複数に分割する場合は `spec-writer` が連番で採番する)、feature 分割の方針
- consultant の執筆方針 (`### 執筆方針の相談`)。 方針が返らなかったときは、そのこと

依存に追加済みの外部クレートの API 名・型名・設定項目 (feature フラグなど) の裏取りは `spec-writer` の責務である。 `Cargo.lock` が固定するバージョンのクレートのソースを `Read` して確認し、確認したクレート名・バージョン・クレート内のファイルパスを doc に残させる。 `spec-writer` は `Bash` を持たないため、オーケストレーターが `cargo metadata --format-version 1` の `manifest_path` でソースの場所を調べ、dispatch で渡す。 これは要件レビューゲートの観点 6 の判定対象である。 Rust の標準ライブラリと、まだ依存に追加していないクレートは、この裏取りの対象外とする。

オーケストレーターは完了報告の対応表 (合意要件の各項目と doc の節の対応) と、design doc の `## 合意要件` が手順 2 で確認済みの文面と一致することを確認してからコミットする。

指摘の反映は、同じ `spec-writer` に `SendMessage` で `spec-reviewer` の指摘全文と対象ファイルのパスを渡して継続する。 計画送りの項目の渡し方は `### 判定の扱い` に従う。 セッションの再開などでエージェントが消えている場合は新規に dispatch し、既存 doc のパスと指摘を渡して修正のみを依頼する。

オーケストレーターが design doc / feature doc を直接編集してよいのは、手順 8 の `## 登録 Issue` 節への Issue 番号の追記と、[CLAUDE.md](../../CLAUDE.md) の原則 3 の例外に当たる機械的な修正 (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正) だけとする。 design doc の `## 合意要件` 節は、機械的な修正であっても例外の対象外とし、手順 2 と `## エスカレーション` の再転記の定めに従う。 機械的な修正は、本節と `### 判定の扱い` が `spec-writer` に委譲すると定める指摘の反映であっても、オーケストレーターが直接行ってよい。 直接修正した後のレビューの扱いは、`spec-writer` が同じ修正をした場合と同じとする。 機械的な修正についての本段落の定めは、[workflow-2-implementation-stage.md](workflow-2-implementation-stage.md) の `## 対象 Issue の決定` の未付与経路で、本節に従って feature doc を修正するときにも適用する。

### 執筆方針の相談

手順 2 で合意要件の確認を得た後、`spec-writer` に初回の執筆を依頼する前に、オーケストレーターは consultant に執筆方針をまとめさせ、`spec-writer` への初回の dispatch で渡す。 渡す材料、方針の書式、相談の失敗の扱いの詳細は [consultant-usage.md](consultant-usage.md) の `## 執筆方針の相談` を正本とする。 本節には設計ステージの手順としての要点を書く。

- dispatch プロンプトに、執筆方針の相談であることを明示する
- 渡す材料は、`spec-writer` への初回の dispatch と同じとする。 外部クレートにかかわる設計では、クレートのソースの場所 (`cargo metadata` の `manifest_path`) も渡す
- consultant が返す執筆方針は、doc の構成、feature の分け方、リポジトリで裏取りが必要な点、書き漏らしやすい境界や例外の 4 つからなる。 consultant は合意要件とユーザーが選んだ方式を変えない
- consultant が合意要件の矛盾や抜けに気づいたときは、方針を返さずに指摘だけを返す。 オーケストレーターは手順 2 に戻り、合意要件をユーザーに確かめ直した後に、改めて方針をまとめさせる
- ユーザーが合意要件を変えずに再確認したときは、再依頼の dispatch に、前回の指摘の内容と、ユーザーが変更なしと確認したことを明示する。 再依頼でも指摘だけが返ったら (前回と別の指摘を含む)、方針なしで `spec-writer` に依頼し、そのことと返った指摘の要旨をユーザーに伝える。 ユーザーの返答は待たずに設計ステージを続ける
- 方針をまとめさせるのは設計 1 件につき 1 回とする。 方針が返った相談だけを数え、指摘だけが返った相談は数えない。 要件レビューゲート・仕様レビューゲートの指摘の反映 (計画送り、`PASS` 後の Minor を含む)、feature-id の振り直し、実装ステージの未付与経路での feature doc の修正、合意要件の再転記では呼ばない
- consultant と consultant-fallback の dispatch がどちらも失敗したら (方針も指摘も含まずに返った場合を含む)、方針なしで `spec-writer` に依頼し、そのことをユーザーに伝える。 ほかの相談の失敗では人間に質問するが、この相談の失敗は人間への質問に当たらず、ユーザーの返答を待たずに設計ステージを続ける。 `## エスカレーション` の報告の書式も使わない
- この相談は手順 2 と `spec-writer` への dispatch の間に挟むだけで、ユーザーが方式を選ぶこと、承認の前に doc を作らないことという superpowers:brainstorming の決まりには触れない

### feature-id の採番

新しい feature doc の feature-id は、`docs/superpowers/specs/` にある feature doc の最大の番号の次から使う。 番号は feature doc のファイル名 `YYYY-MM-DD-<feature-id>-<feature>.md` の `<feature-id>` で数える。 design doc のファイル名は feature-id を持たないため数えない。 最大の番号より小さい欠番は使わない。

番号は次の 3 回で確かめる。

1. オーケストレーターが、`spec-writer` に開始番号を渡す前に、最新の main を取得して最大の番号を確かめる。 `git fetch origin main` を実行した後に、`origin/main` とローカルの `main` のそれぞれの `docs/superpowers/specs/` のファイル名を `git ls-tree --name-only <参照> docs/superpowers/specs/` で得て、自分の作業ツリーの `docs/superpowers/specs/` のファイル名と合わせ、その中の最大の番号の次を開始番号として渡す。 ローカルの `main` を合わせて見るのは、main へ直接コミットした場合に、まだ push していない feature doc を数えるためである。 作業ツリーを合わせて見るのは、まだコミットしていない feature doc を数えるためである。 main 以外のブランチにあってまだマージされていない feature doc は見えないため数えず、その feature doc との重複は 3 で見つける
2. `spec-writer` が、新しい feature doc を書く前に、手元の `docs/superpowers/specs/` で最大の番号を確かめる。 `spec-writer` は `Bash` を持たず `git fetch` を実行できないため、dispatch で渡されたリポジトリの作業ツリーの `docs/superpowers/specs/` のファイル名を `Glob` で得て、最大の番号を求める。 この確認は、渡された開始番号の数え違いと、同じ作業ツリーで後から増えた feature doc を拾うためのものである
3. オーケストレーターが、新しい feature doc を含むコミットを main へ push する直前に、最新の main を取り込んで、番号が重複していないことを確かめる。 `git fetch origin main` を実行し、push するブランチを `git rebase origin/main` で最新の main の上に載せた後に、作業ツリーの `docs/superpowers/specs/` で、新しい feature doc の feature-id を持つ feature doc がほかにないことを確かめる。 重複していたら、下の振り直しの手順で番号を振り直してから push する。 push が non-fast-forward で拒まれたら、3 をやり直す。 main へ push する経路では、新しい feature doc を含むコミットは、手順 5 で Issue を登録する前に 3 を経て main へ push する

2 で、渡された開始番号が最大の番号以下なら、`spec-writer` は最大の番号の次から振り、完了報告で、渡された開始番号・使った番号・確かめた最大の番号を伝える。 渡された開始番号が最大の番号より大きければ、`spec-writer` は渡された番号をそのまま使い、下げない。 作業ツリーが `origin/main` より古いと、2 の最大の番号は 1 の最大の番号より小さくなるためである。 開始番号が渡されないまま新しい feature doc を書く場合は、`spec-writer` は 2 の最大の番号の次から振り、完了報告でそのことを伝える。

3 で重複が見つかったときは、重複した新しい feature doc だけを、取り込んだ後の `docs/superpowers/specs/` の最大の番号の次から振り直す。 main にすでにある feature doc と、同じ設計のほかの新しい feature doc は変えない。 オーケストレーターが `git mv` でファイル名を新しい番号に変え、`spec-writer` に新旧の番号と対象のファイル (振り直した feature doc と、それを指す design doc と feature doc) を渡して、doc の中の feature-id とリンクの書き換えを委譲する。 feature-id の書き換えは [CLAUDE.md](../../CLAUDE.md) の原則 3 の機械的な修正に当たらないため、オーケストレーターは直接書き換えない。 `docs/superpowers/specs/` の外 (その設計で書いた `docs/thoughts/` の判断記録) にある番号は、オーケストレーターが書き換える。 書き換えが feature-id とファイル名のリンクだけに収まることをオーケストレーターが差分で確かめれば、レビュー済みの doc の要件レビューゲートはやり直さない。 Issue の登録後に振り直した場合は、オーケストレーターが、振り直した feature doc を参照するすべての Issue のタイトルと本文の feature-id とリンクを `gh issue edit` で合わせ、それらの Issue の仕様レビューゲートを再実行する。 `approved` を付けた後なら、外してから再実行し、`PASS` で付け直す。

main へ push する経路では、push は 1 つずつしか通らず、先に入った変更を取り込んでいない push は non-fast-forward で拒まれるため、3 を経た feature doc が重複したまま main に入ることはない。 design doc / feature doc を main 以外のブランチにコミットして PR でマージする場合は、3 をマージの直前に行う。 ブランチを `git rebase origin/main` で最新の main の上に載せて重複を確かめ、重複していれば振り直して push してからマージする。 確かめてからマージするまでの間に別の PR が同じ番号の feature doc を入れることは 3 では防げないため、マージした後に見つかった重複は振り直さず、`docs/thoughts/` に記録する。

すでに重複している f026〜f029 は振り直さない。 扱いは [2026-12-12-duplicate-feature-ids-f026-f029.md](../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md) に記録したとおりとする。

## レビューゲート

### dispatch の方法

`subagent_type: spec-reviewer` で dispatch する。 model と effort はいずれも [spec-reviewer.md](../../.claude/agents/spec-reviewer.md) の frontmatter が持つため、dispatch 時に `model` も `effort` も渡さない。

プロンプトに渡すのは次の項目だけとする。 オーケストレーター自身の設計判断の根拠や弁明は渡さない。

- レビュー対象。 doc はファイルパスで渡す。 Issue は、`gh issue view <番号> --json title,labels,body` の出力を加工せずにファイルへ保存し、そのファイルの絶対パスを渡す (`spec-reviewer` は `Bash` を持たず `gh` を実行できないが、`Read` でファイルを読める) 。 保存先は、オーケストレーターのセッションの環境情報に示されるスクラッチパッドのディレクトリの直下の `spec-gate-issue-<番号>.json` とする。 保存は `Start-Process -FilePath gh -ArgumentList @('issue', 'view', '<番号>', '--json', 'title,labels,body') -NoNewWindow -Wait -PassThru -RedirectStandardOutput <保存先の絶対パス>` で行い、返ったプロセスの `ExitCode` が `0` でなければ dispatch せず、原因を取り除いて保存し直す。 それでも保存できなければ、`## エスカレーション` の「レビュー以外の理由で判断できない場合」に従う。 出力を変数やパイプで受けず、抜き出し・再整形・手での編集をしない。 再レビューを含め、dispatch のたびにその直前に保存し直して上書きする。 Issue のタイトル・本文・ラベルをプロンプトに貼り付けて渡さない。 本文の一部でも全部でも、feature doc など他の文書への参照で代えない。 同一だという根拠を添えても代えない。 Issue の内容がファイルで渡らないと判定不能となり `CHANGES_REQUESTED` でラウンドを消費する
- 比較対象。 仕様レビューゲートでのみ渡す。 対象 Issue に対応する feature doc のパスを渡す。 観点に要件レビューゲートの観点 2・観点 3 を追加する場合は design doc と全 feature doc のパスも渡す (観点 3 は feature doc 集合全体を検査するため) 。 観点が参照するドキュメントを渡さないと判定不能となり `CHANGES_REQUESTED` でラウンドを消費する
- design doc の `## 合意要件`
- 該当するゲートの観点
- 第 2 ラウンド以降の再レビューでは、前回の指摘全文と、指摘ごとの修正箇所の一覧。 `spec-reviewer` は `Bash` を持たず差分を取れないため、変更した箇所を特定する材料として渡す。 一覧は指摘ごとに `- <指摘の ID>: <ファイルのパスまたは Issue 番号> の <節や箇所>` の 1 行で書く。 `spec-writer` が修正した場合も、オーケストレーターが完了報告から指摘・ファイル・箇所だけを抜き出して、この書式に整える。 オーケストレーターが修正した場合 (Issue 本文の `gh issue edit`、機械的な修正) は、指摘ごとに修正したファイルまたは Issue と箇所を列挙する。 指摘の ID は、前回のレビューの出力の区分と順番で振る (例: Important の 2 件目なら I2)。 一覧には事実だけを書き、修正の理由や設計判断の根拠を含めない

### 要件レビューゲート: design doc / feature doc (手順 4)

design doc と全 feature doc をまとめて 1 回 dispatch する。 観点は次の 7 つ。

1. design doc が合意要件を漏れなく反映しているか
2. feature doc が design doc の範囲を超えていないか
3. design doc に書かれた機能で、どの feature doc にも含まれていないものがないか
4. feature doc への分割が「独立して実装・マージ可能」な粒度になっているか
5. TBD / 未定 / 二通りに解釈できる記述が残っていないか。 対象は (A)〜(D) が変わる記述に限る。 feature doc の `## 実装計画で決めること` の項目は、(A)〜(D) のどれも変わらない項目に限り対象外とする。 (A)〜(D) のどれかが変わる項目は、節に書いてあっても指摘する
6. 依存に追加済みの外部クレートの仕様に関する記述が実測に基づき、確認したクレート名・バージョン・ファイルパスが示されているか。 Rust の標準ライブラリと、まだ依存に追加していないクレートは対象外
7. feature doc のテストが次の (a)(b) を満たしているか。 (a) feature doc に割り当てた合意要件の項目のうち、アプリ・規約・CI の振る舞いを変える各項目に、対応するテストがある (b) 各検証項目に、確かめること・境界の位置・対応する合意要件が示されている。 構成・対象ファイルの列挙・範囲外・記録だけの合意要件の項目は (a) の対象外とする。 feature doc に割り当てた項目は、design doc と feature doc の合意要件の対応表で決まる。 (a) の「テスト」は、feature doc の検証項目を指す。 検証項目を `cargo test` で確かめるか受け入れ条件の検証コマンドで確かめるか、そのコマンドと期待値 (件数や `True` などの合格の条件を含む) は実装計画で決め、feature doc には書かない。 規約文書・エージェント定義・CI の設定の変更でも同じとする。 (b) の境界の定義と、境界を持たない検証項目の書き方は [design-depth.md](design-depth.md) を参照する。 (a) を満たさない指摘は [spec-reviewer.md](../../.claude/agents/spec-reviewer.md) の `## 合格基準` の条件 5 に当たる。 (b) の不備は同節の条件 1〜3 に当たるかで分類し、当たらなければ Minor とする (計画送りにはしない)

### 仕様レビューゲート: GitHub Issue (手順 6)

Issue ごとに 1 回 dispatch する。 観点は次の 4 つ。

1. Issue 本文が feature doc の内容と一致し、feature doc にない機能を含んでいないか
2. feature doc へのリンクが含まれているか
3. ラベルが Issue の内容に対して適切か
4. 受け入れ条件が検証可能な形で書かれているか

仕様レビューゲートの不一致原因が feature doc 側にある場合は、要件レビューゲートに差し戻さず feature doc と Issue 本文の双方を修正し、仕様レビューゲートで再レビューする。 その際は観点に要件レビューゲートの観点 2 と観点 3 を追加する。

いずれかの Issue がエスカレーションに至った場合は、`PASS` 済みの Issue を含めどの Issue にもラベルを付与せず、設計ステージを中断する。
feature doc を修正した場合は、その feature doc を参照する他の Issue の仕様レビューゲートも再実行する。

### 判定の扱い

合格基準の正本は [spec-reviewer.md](../../.claude/agents/spec-reviewer.md) である。 判定の分類と `PASS` / `CHANGES_REQUESTED` の決まり方はそちらを参照する。

- `CHANGES_REQUESTED`: 指摘を反映して再レビューする。 理由に判定不能が含まれる場合は、成果物ではなく dispatch プロンプトの不足であるため、不足していた情報を補い、他の指摘への対応と併せて再レビューする。 補う対象は `### dispatch の方法` に列挙した項目に限る。 渡し済みの項目について判定不能が出た場合は、渡した内容を明示して再 dispatch する。 この再レビューもラウンドを消費する。 第 2 ラウンド以降の再レビューの範囲は [spec-reviewer.md](../../.claude/agents/spec-reviewer.md) の `## 合格基準` の定めに従う
- `PASS`: 次の手順に進む前に Minor をすべて反映する。 反映しないと判断した Minor は理由を `docs/thoughts/` に記録する。 Minor の反映のみを行った場合、再レビューは不要
- 計画送り: 計画送りの項目は、オーケストレーターが `spec-writer` に渡し、`spec-writer` が feature doc の `## 実装計画で決めること` に追記する。 オーケストレーターは feature doc を直接編集しない ([CLAUDE.md](../../CLAUDE.md) の原則 3)。 `PASS` の後は Minor の反映と同じ dispatch で行い、再レビューは要しない。 `CHANGES_REQUESTED` の後はほかの指摘の反映と同じ dispatch で行う。 Issue 登録後に追記した場合は、オーケストレーターが Issue 本文の同じ節を合わせる

doc の修正は `spec-writer` が行い (`## spec-writer への委譲`) 、Issue の修正はオーケストレーターが行う。

## エスカレーション

初回レビューを第 1 ラウンドと数え、同一の dispatch 単位 (要件レビューゲート全体でひとつ、Issue ごとにひとつ) に対するレビューは合計 3 回までとする。

相談役 consultant の扱い (dispatch で渡すもの、consultant の dispatch が失敗したときの consultant-fallback、相談の数え方) は [consultant-usage.md](consultant-usage.md) を正本とする。 consultant と consultant-fallback は、ほかのサブエージェントと同じく model と effort を定義ファイルの frontmatter が持つため、dispatch 時に `model` も `effort` も渡さない。

2 回目で `PASS` に至らない場合は consultant に 1 回相談する。 推奨案を反映したうえで 3 回目のレビューを 1 回だけ行う。 それでも `PASS` に至らなければ人間に質問する。
consultant と consultant-fallback の dispatch がどちらも失敗した場合は、3 回目のレビューをせず、2 回目の終了時点で人間に質問する。

レビューの指摘が合意要件そのもの (矛盾・曖昧さ) に及ぶ場合は、ラウンドを消費せず手順 2 に戻り、修正した合意要件をユーザーに提示して確認を得たうえでゲートを再実行する。 確認を得た合意要件の design doc の `## 合意要件` 節への再転記は、`## spec-writer への委譲` に従い `spec-writer` に依頼する。

要件が矛盾している、破壊的操作が必要になったなど、レビュー以外の理由で判断できない場合も、判断点ごとに consultant に 1 回相談し、解決しなければ人間に質問する。

サブエージェントの dispatch (`Agent` / `SendMessage`) の呼び出し自体が失敗した場合の扱いは [subagent-dispatch.md](subagent-dispatch.md) を正本とする。 同 doc の定める再試行も失敗したときは、本節のエスカレーション (判断点ごとに consultant に 1 回相談し、解決しなければ人間に質問する) に入る。 consultant と consultant-fallback の dispatch の失敗は、同 doc の再試行の対象外であり、[consultant-usage.md](consultant-usage.md) の `## dispatch の失敗` に従う。

エスカレーション時は「状況 / 試したこと / 選択肢と推奨案」と「consultant への相談の有無と結果」を添えること。 相談したときは、推奨案の要旨と、それでも解決しなかった理由を書く。 相談しなかったときは、理由 (consultant と consultant-fallback の dispatch がどちらも失敗した) を書く。 consultant-usage.md の `## 人間への質問` に従って人間に質問する場合も、同じ書式で報告する。

## GitHub Issue 記載事項

- `create-github-issue` スキルを使用して本文を書く
- ラベルは Issue の内容から `enhancement` / `bug` / `documentation` 等適切なものを選択する
- 本文に、対応する feature doc の受け入れ条件を検証可能な形で転記する
- feature doc の `## 実装計画で決めること` を、本文の同名の節に転記する。 項目がなければ「なし」と書く
- 他の Issue の完了を前提とする場合は、本文に `## 依存` 節を設けて依存先の Issue 番号を記載する

## Issue 承認

`approved` ラベルは「設計ステージのレビューを通過した」ことを示す。
判定は `spec-reviewer` が行い、ラベル付与はオーケストレーターが `gh issue edit <番号> --add-label approved` で行う。

実装ステージ以降の実装作業は `approved` ラベルの付与された Issue に絞り込んで処理を行う。

設計ステージの完了時点では実装ステージに自動では進まない。 ユーザーからの実装依頼を待つ。 `/goal` による自律実行中に設計ステージを実施した場合も、作成した Issue はそのループの対象に含めず次回の実装依頼を待つ。

## 禁止事項

- 要件レビューゲートを通過していない feature doc から Issue を作成すること
- 仕様レビューゲートの `PASS` なしに `approved` ラベルを付与すること
- 手順 2 のユーザー確認を経ていない合意要件をレビューの判定基準にすること
- design doc に書かれていない機能を feature doc に書くこと
- feature doc に書かれていない機能を Issue に含めること
