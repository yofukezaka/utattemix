# select_level の打ち切りと、先送りしたテストの指摘への対応 (design doc)

- 日付: 2026-12-21
- 対象: #224 (`select_level`・`select_zoomed_source` が 1 px あたりのサンプル数が無限大のときに panic する、または長く返らない) と #225 (#204〜#214 のコードレビューで先送りした、テストにかかわる指摘)
- Phase: 2 (どの feature も、今あるコードの不具合とテストの手直しで、Phase 3 以降の機能に手を付けない。 `CLAUDE.md` の `現在の Phase：2` は変えない)
- 関連文書: [f094 の feature doc](2026-12-20-f094-recovery-reopen-wait.md) (復旧の後の開き直しの待ち)、[f095 の feature doc](2026-12-20-f095-history-phrase-sharing.md) (同じ中身のフレーズをまとめる)、[f096 の feature doc](2026-12-20-f096-offset-free-note-timing.md) (開始位置補正で音符を複製しない)、[f097 の feature doc](2026-12-20-f097-test-and-comment-fixes.md) (`pcm_sample_bits` とジャンクションのテスト)、[f098 の feature doc](2026-12-20-f098-redundant-code-removal.md) (`select_zoomed_source` の重複したチェックと d2 のテスト)、[f102 の feature doc](2026-12-20-f102-probe-segment-drop-order.md) (`test_support.rs`)
- 行番号の基準: main (64bd0c3)

## 背景

- #224 は、#208 (f098) の作業中に見つかった、変更の前からの不具合である。 `select_level` と `select_zoomed_source` は、1 px あたりのサンプル数 s が無限大のとき、段を数えるループが `max_level` に達するまで止まらない。 `max_level` が `i32::MAX` を超えると整数があふれて panic し (debug ビルド)、それより小さくても大きな `max_level` では返るまで長くかかる。 アプリが渡す `max_level` は小さいので、アプリの操作では起きない
- #225 は、#204〜#214 (PR #217〜#223) のコードレビューで先送りした小さな指摘のうち、テストのコードとテストのコメントにかかわるものである
- 初回の相談で、合意要件 2 (戻り値を変えない) と段 1023 の打ち切りが、s が無限大で `max_level` が 1024 以上の入力で両立しないこと (今は `Level(max_level)` を返し、`i32::MAX` を超えると panic する) が分かった。 ユーザーは合意要件 1・2 を下の文面に直すこと (案 A) を確認した。 合意要件 3〜5 は変えていない

## 合意要件

1. `select_level` と `select_zoomed_source` は、1 px あたりのサンプル数が無限大のとき、`max_level` の値によらず panic せず、1 秒以内に `Level(min(max_level, 1023))` を返す
2. 1 px あたりのサンプル数が有限の入力と、無限大で `max_level` が 1023 以下の入力では、戻り値を変えない。 名前・引数・戻り値の意味も変えない。 #208 で比べる相手のテストから外した 2 組は、期待値を直接書いて比べる
3. #225 に挙げたテストの指摘を直す (#205 の `<tmp>` の項目は範囲外)
4. 3 では製品のコードと既存のアサートの期待値を変えない
5. どちらもユーザーから見える挙動を変えない。 #224 と #225 は独立してマージできる

## 設計

各 feature の対象の箇所と検証項目は feature doc に書く。 本節は、feature をまたぐ方針と、feature の間の関係を書く。

### 共通の方針 (合意要件 5)

- 画面の表示、操作の結果、音、保存データ (`project.json`・`history.bin`・自動保存・`.pcm`) を変えない
- f104 は vox-core の `select_level`・`select_zoomed_source` (内部の `level_for`) の製品のコードを変えるが、アプリが渡す入力では戻り値が変わらない (f104 の feature doc の `### 今のコードの事実 (根拠)`)。 f105 はテストのコードとテストのコメントだけを変え、製品のコードを変えない (合意要件 4)
- どの feature も、既存のテストのアサートの期待値 (literal) を変えない。 例外は各 feature doc の `### 変えないもの` に書く (f104 の d2 の除外にかかわる 2 つのアサート、f105 の `catch_unwind` のアサートの置き換え・テスト名の変更・属性の削除)。 どれも期待値の変更に当たらない

### #224 の方式 (合意要件 1・2)

- 段を数えるループを段 1023 で打ち切る。 2^1023 は、f64 で有限に表せる最大の 2 の累乗である。 s が有限なら 2^1024 (f64 では無限大) ≤ s は偽なので、今のループも段 1023 を超えない。 このため、打ち切りで戻り値が変わるのは、s が無限大で `max_level` が 1024 以上の入力だけである
- 「s が無限大」は、拡大率 (`pixels_per_second`) が正の有限値で、`sample_rate` ÷ 拡大率が正の無限大になるときを指す。 拡大率が 0・負・NaN・無限大のときは、今と同じく `Samples` を返す (合意要件 2)
- 合意要件 1 の `Level(min(max_level, 1023))` は、`max_level` が 8 以上のときの値と読む。 `max_level` が 8 未満 (段がない) のときは、今の実装は `Samples` を返し (`crates/vox-core/src/peaks.rs` 173 行の doc コメント、205〜210 行の `samples_per_pixel`)、合意要件 2 が「無限大で `max_level` が 1023 以下の入力では戻り値を変えない」と範囲を示しているので、`Samples` のまま変えない。 `max_level` が 8〜1023 では、合意要件 1 と 2 は同じ値 (`Level(max_level)`) になる
- 戻り値が変わる入力の範囲は、f104 の feature doc の `### 打ち切り` の表に 1 か所でまとめる

### feature の間の関係 (合意要件 5)

- 2 つの feature は互いに依存せず、どの順でもマージできる。 どちらも、ほかの feature の変更を前提にしない
- 重なるのは `crates/vox-core/src/peaks_tests.rs` 722〜724 行の d2 のテスト (`d2_selection_matches_the_previous_implementation_for_every_input`) のコメントだけである。 f104 は d2 の除外 (725〜732 行) とそのコメントを取り除く。 f105 は、このコメントの「s が無限大 (MIN_POSITIVE)」が `sample_rate` が 1 のときに成り立たない (s が有限になる) 指摘 (#208) を、コメントが残っているときだけ直す。 処理の上での依存はなく、起きうるのはテキストの衝突だけで、後からマージする側が取り込んで解く
  - f104 が先: f105 はコメントがなくなっているので何も変えない
  - f105 が先: f104 は、直したコメントを除外とともに取り除く
- f105 は、d2 のコメントを除き、`crates/vox-core/src/peaks.rs` と `peaks_tests.rs` のほかの箇所に触れない。 f104 は、f105 が変えるほかのファイルに触れない

### 記録だけの項目 (合意要件 3 の括弧書き)

#205 の `<tmp>` の項目は、feature doc に割り当てず、Issue にしない。 オーケストレーターが、この設計ステージの中で `docs/thoughts/` を書く。

| 合意要件 | 記録先 | 書く内容 |
| --- | --- | --- |
| 3 の括弧書き | `docs/thoughts/2026-12-21-phrase-sharing-tmp-replacement-out-of-scope.md` (新しく作る) | #205 の指摘「`project.json` の中身を `<tmp>` に置き換えて比べている箇所がある」(`crates/vox-core/src/phrase_sharing_tests.rs` 153〜163 行の `saved_files`) を #225 の範囲外にした判断。 選択肢 (直す、範囲外にする) と、選んだ理由 (何が問題だったかを今のコードから特定できない) |

## 範囲外

- #224: 波形の描画で読む量、段の作り方、アプリの呼び出し (`crates/vox-app/src/timeline.rs`) の変更
- #224: d2 のテストの凍結した比べる相手 (`reference_select_level`・`reference_select_zoomed_source`) の変更
- #205 の `<tmp>` の項目 (合意要件 3 の括弧書き。 `### 記録だけの項目`)
- #225 の補足が範囲外とした、製品のコードと文書にかかわる先送り: #205 の `Weak` の掃除、`Session::new` で `set_sharing` を呼ばないこと、#206 の `base_timing` の引数、#209 の `zoomed_columns_one_pixel` の doc コメント、#206 の ADR 0040 のリンク先
- #206 の `drag_shifts_notes_by_the_net_change_once` の改名 (f096 の feature doc の T8 が名前で参照している)
- 過去の feature doc (f094〜f098、f102) と、作った時点の計画 (`docs/superpowers/plans/`) の文面の書き換え

## 検討した代替案

| 案 | 却下した理由 |
| --- | --- |
| #224: s が無限大なら「どの段よりも大きい」とみなし、`Level(max_level)` を返す | `max_level` が `u32::MAX` だと、存在しない段を返す |
| #224: 段の番号の足し算を `checked_add` にして、あふれたところで止める | ループが約 20 億回回り、1 秒以内に返らない |
| #224: panic する入力 (`max_level` が `i32::MAX` を超える入力) だけを打ち切り、1024〜`i32::MAX` では今と同じ `Level(max_level)` を返す (合意要件の再確認で選ばれなかった案) | ユーザーが案 A (合意要件 1・2 の今の文面) を選んだ。 この案では、戻り値が `max_level` に対して単調でなくなる (`max_level` が `i32::MAX` なら `Level(i32::MAX)`、1 大きいと `Level(1023)`) |
| #207: `pcm_sample_bits_fails_on_a_partial_sample` の panic のメッセージを、panic フックを差し替えて出さない | panic フックはプロセス全体で 1 つなので、並列に走るほかのテストの panic の出力まで変わり、危ない |

## feature doc

| feature-id | feature doc | 内容 | 依存 |
| --- | --- | --- | --- |
| f104 | [2026-12-21-f104-select-level-cap.md](2026-12-21-f104-select-level-cap.md) | `select_level`・`select_zoomed_source` の段を数えるループを段 1023 で打ち切り、s が無限大のときに panic せず 1 秒以内に返す。 d2 のテストの除外をやめ、外していた組を literal の期待値と比べる (#224) | なし |
| f105 | [2026-12-21-f105-deferred-test-followups.md](2026-12-21-f105-deferred-test-followups.md) | #204〜#208・#214 のコードレビューで先送りした、テストのコードとテストのコメントの指摘を直す (#225) | なし |

## 合意要件の対応表

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 テストやコメントだけを変える項目でも、確かめられる変更には feature doc で検証項目を置く (コメントだけの項目は、振る舞いを変えないので観点 7 の (a) の対象外とする)。

| 合意要件 | 割り当て先 | 本 doc の節 | テスト対象 |
| --- | --- | --- | --- |
| 1. s が無限大のとき、panic せず 1 秒以内に `Level(min(max_level, 1023))` を返す | f104 | `### #224 の方式 (合意要件 1・2)`、`## feature doc` | 対象 |
| 2. s が有限の入力と、無限大で `max_level` が 1023 以下の入力では戻り値を変えない。 名前・引数・意味を変えない。 外した 2 組を literal で比べる | f104 | `### #224 の方式 (合意要件 1・2)`、`## feature doc` | 対象 |
| 3. #225 に挙げたテストの指摘を直す | f105 | `## feature doc` | 対象 (テストの変更)。 コメントだけの指摘は対象外 (コメントだけ) |
| 3 の括弧書き. #205 の `<tmp>` の項目は範囲外 | なし (オーケストレーターが記録する) | `### 記録だけの項目 (合意要件 3 の括弧書き)`、`## 範囲外` | 対象外 (範囲外・記録だけ) |
| 4. 3 では製品のコードと既存のアサートの期待値を変えない | f105 | `### 共通の方針 (合意要件 5)` | 対象 |
| 5. ユーザーから見える挙動を変えない。 #224 と #225 は独立してマージできる | f104・f105 (各 feature の部分) | `### 共通の方針 (合意要件 5)`、`### feature の間の関係 (合意要件 5)`、`## feature doc` | 対象 (挙動を変えない部分)。 独立してマージできることは対象外 (構成) |

## 登録 Issue

| feature | Issue |
| --- | --- |
| f104 | |
| f105 | |
