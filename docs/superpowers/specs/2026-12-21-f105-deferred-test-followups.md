# f105: 先送りしたテストの指摘を直す (#204〜#208・#214) (feature doc)

- 日付: 2026-12-21
- design doc: [2026-12-21-select-level-and-test-followups-design.md](2026-12-21-select-level-and-test-followups-design.md)
- 対象クレート: vox-model、vox-core、vox-io、vox-app、vox-engine (どれもテストのコードとテストのコメントだけ)
- 依存: なし

## 目的

#204〜#214 (PR #217〜#223) のコードレビューで先送りした Minor のうち、テストのコードとテストのコメントにかかわるものを直す (#225)。 テストが確かめる範囲を広げ、名前やコメントを中身に合わせ、テストの出力のノイズを減らす。 製品のコードは変えず、既存のアサートの期待値 (literal) も変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。 コメントだけの項目は振る舞いを変えないので (a) の対象外とし、確かめられるように検証項目を置く。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 3. #225 に挙げたテストの指摘を直す | `### #204`〜`### #214` | 対象 (テストの変更)。 コメントだけの指摘 (#204 の doc コメント、#208) は対象外 (コメントだけ) | M1〜M16 |
| 3 の括弧書き. #205 の `<tmp>` の項目は範囲外 | `## 範囲外` | 対象外 (範囲外) | なし |
| 4. 3 では製品のコードと既存のアサートの期待値を変えない | `### 変えないもの` | 対象 | M17 |
| 5. ユーザーから見える挙動を変えない (f105 の部分。 ほかの feature に依存しない) | `### 変えないもの`、ヘッダーの「依存」 | 対象 (挙動を変えない部分)。 依存は対象外 (構成) | M17 |

## 実装範囲

行番号は main (64bd0c3) の時点の値である。 過去の feature doc の検証項目は「f094 の T1」のように feature-id を付けて呼ぶ。

### #204

- f094 の T1 (`crates/vox-app/src/app_tests/autosave.rs` 1731〜1766 行の `t1_wait_recovered_and_reopen_waits_for_the_stream_reopen_after_recovering`) の説明は、関数の中の `//` (1733 行) で書かれている。 これを関数の外 (`#[test]` の前) の doc コメント `///` にする。 説明の中身は変えない
- 逆向きの境界のテストを足す。 f094 の T1 は「開き直しの完了が復旧の終わりより後になるとき」を確かめる。 足すテストは「開き直しの完了が復旧の終わりより前になるとき」に、補助の関数 `AutoFixture::wait_recovered_and_reopen` (588〜592 行。 `wait_recovered` の後に `Fixture::wait_reopen` を呼ぶ) が待ち続けずに戻り、戻った時点で開き直しの結果が表示に反映されていることを確かめる。 f094 の `### 待ち方` の「開き直しが起きないとき (復旧に失敗したときなど)」とは別の場合である
- 足すテストには、開き直しが復旧の終わりより先に終わったこと (順序) を明示するアサートを置く。 f094 の T1 の順序のアサート (1744 行) は残す
- 復旧の終わりを遅らせる部品は、テストのコードにすでにある (`AutoFs::stop` で自動保存の書き込みを止める。 `a31_start`、2371〜2397 行)。 `wait_recovered` の条件は自動保存の書き込みの終わりを含む (580〜586 行) ので、書き込みを止めている間に開き直しを終わらせられる

### #205

- `Phrase::same_bits`・`hash_bits` (`crates/vox-model/src/analysis.rs` 198〜215 行) を、1 項目だけを変えた組の表で確かめるテストを足す。 表は `Note` の全項目 (`note_same_bits`、288〜343 行が比べる項目) を覆う。 `src`・`Layered` (`center`・`modulation_scale`・`drift_scale`・`gain_db`)・`timing` は内側の各項目を、`Option` の項目は `None` と `Some` の違いを、それぞれ 1 つの組にする。 音符の数の違いも含める。 各組で、`same_bits` が両方向で偽になり、`hash_bits` の値が違うことを確かめ、項目を変えない組では `same_bits` が真で `hash_bits` の値が同じことを確かめる。 既存のテスト (`same_bits_is_false_when_one_value_differs`、1584〜1656 行) のアサートは残す
- `History::set_sharing` (`crates/vox-core/src/history.rs` 211〜219 行。 偽から真で索引を履歴の版から作り直し、偽で索引を消す) の切り替えを確かめるテストを足す。 既存のテストは偽にする 1 件 (`crates/vox-core/src/history_index_tests.rs` 330〜339 行) だけである。 確かめる切り替えは、偽→真 (偽の間に積んだフレーズが、真にした後に同じ中身のフレーズの相手になる)、真→偽 (その後はまとめない)、真のまま (索引を作り直さない)
- `Session::apply_now` (`crates/vox-core/src/session.rs` 480 行〜) が再生に知らせる版は、積んだ後の `history.current()` (486〜487 行。 同じ中身のフレーズをまとめた後の版) である。 これを守るテストを足す。 テストは、まとめる前の版 (`cmd.apply_to` が返した版) を再生に渡す誤りで失敗する。 再生の計画はレンダリングする要素に、渡された版のフレーズの `Arc` を持つ (`crates/vox-core/src/segment_planner.rs` 105〜112 行の `PlanKind::Render`) ので、レンダリングする `Rig` で、渡された版を見分けられる
- f095 の S8 のうち、`s8_rebuilt_history_does_not_share_with_the_previous_history` (`crates/vox-core/src/phrase_sharing_tests.rs` 507〜518 行。 開くと復旧の 2 件が使う) は `Rig::with_frames` をそのまま使い、まとめるかどうかを指定していない (`Session` の既定の真に頼っている。 `session.rs` 357 行)。 まとめる設定を明示する。 `s8_new_project_does_not_share_with_the_previous_history` (499〜505 行) はすでに `plain_rig(&tmp, true)` で明示している

### #206

- `crates/vox-core/src/history_tests.rs` 690 行の `a_draft_with_a_changed_note_value_is_pushed_on_commit_and_a_discard_returns_to_the_base` は、f096 の後は開始位置補正の値 (`set_offset`) で確かめていて、名前が中身と合わない。 中身に合う名前に変える。 本体は変えない。 この名前は f096 の feature doc (69 行) と計画 (`docs/superpowers/plans/2026-12-21-offset-free-note-timing.md` 41 行) が参照しているが、それらの文面は書き換えない
- f096 の T4 (`crates/vox-core/src/command.rs` 1350〜1369 行の `apply_analysis_makes_the_notes_with_the_offset_zero_timebase_whatever_the_offset`) は、解析結果のない `setup` から始めるので、`auto_pitch()` の比較 (1368 行) は記録がない状態どうしの比較になっている。 補正の記録 (`AutoPitchRecord`) を持つ解析結果から始め、開始位置補正が 0 と 1000 のそれぞれで再解析した後の記録が同じになることを確かめる比較を足す。 既存のアサート (1364〜1368 行) は残す
- f096 の T1 (`command.rs` 1296〜1301 行の `set_offset_to_the_same_value_makes_no_version`) は、0 と 1000 で同じ値を当てたときに版を作らないことだけを確かめる。 負の開始位置補正に同じ値をもう一度当てたときも、版を作らないことを確かめる
- f096 の T9 の境界のテスト (`crates/vox-io/src/project_tests.rs` 8982〜9006 行) は、正の側の限度ちょうどと 1 大きい値だけを確かめる。 負の側の限度ちょうど (切り詰めない) と、それより 1 小さい値 (限度に切り詰めてから引く) も確かめる。 同ファイル 8942〜8980 行のテストは、負の側を限度の外側の 1 つの値でしか確かめていない
- f096 の T6 (`crates/vox-core/src/render_playback_tests.rs` 3933〜4015 行) の補正前の流れを足した部分は、先頭の無音を左のチャンネルだけで確かめる (4004 行)。 右のチャンネルの先頭の無音も確かめる
- T6 の `offset_rig` (3917〜3931 行) は「編集のある文書を表示し、レンダリングを待ち、`SetOffset` を当てる」順だけを作る。 開始位置補正が 0 でない状態で音符を編集してレンダリングする順でも、出力が補正 0 のときと補正の分だけずれるだけで同じになり、編集していない部分と補正率 0% の部分が元の音とビット単位で同じであることを確かめるテストを足す

### #207

- `pcm_sample_bits` (`crates/vox-io/src/load_tests.rs` 1877〜1885 行) を、結果を返す版 (`try_pcm_sample_bits`。 ヘッダーより後ろに 4 バイトに満たない半端なバイトが残れば `None`、残らなければ `Some` でビット列) と、失敗させる版に分ける。 失敗させる版は今の呼び出し側 (1939・1969・2003・2016・2027 行) が使い続け、半端が残れば今と同じく失敗する (f097 の C4 を保つ)
- `pcm_sample_bits_fails_on_a_partial_sample` (1893〜1914 行) は `catch_unwind` を使うので、実行のたびに panic のメッセージを stderr に 3 回出す。 境界のテストは結果を返す版の `Option` を確かめ、`catch_unwind` を使わない。 panic フックは差し替えない (design doc の `## 検討した代替案`)
- ジャンクションを作れたかを `mklink` の終了コードだけで判定している 2 か所 (`crates/vox-io/src/instance_lock.rs` 451〜462 行の `make_junction`、`crates/vox-io/src/fs_ops.rs` 534〜541 行の `inspect_reports_a_reparse_point_as_reparse`) で、`link.is_dir()` も見る。 終了コードが成功でも `link.is_dir()` が偽なら、作れなかったとしてテストを失敗させる。 `crates/vox-core/tests/shift_vocal.rs` 640〜648 行の `make_junction` はすでに見ているので変えない。 2 か所とも `cfg(windows)` のテストである

### #208

- d2 のテスト (`crates/vox-core/src/peaks_tests.rs` 722〜724 行) のコメント「s が無限大 (MIN_POSITIVE)」は、`sample_rate` が 1 のときは成り立たない (s が有限になる)。 このコメントが残っているときは、s が無限大になる条件を正しく書く。 f104 が先にマージされてコメントがなくなっていれば、何も変えない (design doc の `### feature の間の関係 (合意要件 5)`)
- d2 のコメントのほかに、`crates/vox-core/src/peaks.rs` と `peaks_tests.rs` に触れない

### #214

- `crates/vox-engine/src/test_support.rs` 519 行の子のモジュール `mod tests` に付けた `#[cfg(test)]` を消す。 親のモジュール `test_support` は `crates/vox-engine/src/lib.rs` 16〜17 行で `#[cfg(test)]` なので、冗長である。 子のモジュールのテスト (3 件) は、消した後も走る

### 変えないもの

- 製品のコードを変えない (合意要件 4)。 変えてよいのは、テストのファイル (`*_tests.rs`、`crates/vox-app/src/app_tests.rs`、`crates/vox-app/src/app_tests/`、`crates/vox-core/tests/`)、製品のファイルの中の `#[cfg(test)]` のテストのモジュール (`crates/vox-model/src/analysis.rs`・`crates/vox-core/src/command.rs`・`crates/vox-io/src/instance_lock.rs`・`crates/vox-io/src/fs_ops.rs`)、`crates/vox-engine/src/test_support.rs` (ファイル全体が `cfg(test)`) だけとする。 `FakeOutput` (`crates/vox-engine/src/fake_output.rs`) は製品の側として変えない。 テストのための `#[cfg(test)]` の関数を製品のコードの本体に足さない
- 既存のアサートの期待値 (literal) を変えない (合意要件 4)。 足すのはアサート、テスト、確かめる種類である。 次の 3 つは期待値の変更に当たらない: #207 の `catch_unwind` のアサートを `Option` の確認に替えること、#206 のテスト名の変更、#214 の属性の削除
- ユーザーから見える挙動を変えない (合意要件 5)。 製品のコードを変えないことで満たす
- d2 のコメントのほかに、f104 が変える `crates/vox-core/src/peaks.rs` と `peaks_tests.rs` に触れない

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| M1 | f094 の T1 の説明が `#[test]` の前の doc コメント `///` になり、関数の中に説明の `//` が残っていない。 説明の中身は変わっていない | なし | 3 |
| M2 | 開き直しの完了が復旧の終わりより前になるときに、`wait_recovered_and_reopen` が待ち続けずに戻り、戻った時点で開き直しの結果が表示に反映されている。 開き直しが復旧の終わりより先に終わったことをアサートで明示し、成功する。 f094 の T1 の順序のアサートは残っている | 開き直しの完了が復旧の終わりより前になるとき (f094 の T1 は後になるとき) | 3 |
| M3 | `Note` の全項目 (内側の各項目と、`Option` の `None` と `Some` の違いを含む) と音符の数について、1 項目だけを変えた組ごとに `same_bits` が両方向で偽になり `hash_bits` の値が違い、変えない組では `same_bits` が真で `hash_bits` の値が同じ。 既存のテストのアサートは残っている | 1 項目だけが違う組と、全項目が同じ組 | 3 |
| M4 | `History::set_sharing` が、偽→真で偽の間に積んだフレーズを真にした後の相手にし、真→偽でその後まとめず、真のままでは索引を作り直さない | 偽→真、真→偽、真のまま | 3 |
| M5 | `Session::apply_now` が、同じ中身のフレーズをまとめた後の版を再生に知らせる。 まとめる前の版を渡す誤りではテストが失敗する | 積んだ版でフレーズがまとめられたとき (まとめる前と後で `Arc` が違うとき) | 3 |
| M6 | `s8_rebuilt_history_does_not_share_with_the_previous_history` がまとめる設定を明示し、S8 の 3 件が期待値を変えずに成功する | なし | 3 |
| M7 | `history_tests.rs` 690 行のテストの名前が、開始位置補正の値で確かめる中身に合い、本体は変わっていない。 `drag_shifts_notes_by_the_net_change_once` の名前は変わっていない | なし | 3 |
| M8 | f096 の T4 が、補正の記録を持つ解析結果から始めて、開始位置補正が 0 と 1000 で再解析した後の記録が同じことを確かめ、既存のアサートを残して成功する | 開始位置補正が 0 と 1000 (記録を持つ状態) | 3 |
| M9 | f096 の T1 が、負の開始位置補正に同じ値をもう一度当てたときも版を作らないことを確かめ、成功する | 負の開始位置補正 (0 と正は既存のアサート) | 3 |
| M10 | f096 の T9 の境界のテストが、負の側の限度ちょうどの `offset` を切り詰めずに引き、それより 1 小さい `offset` を限度に切り詰めてから引くことを確かめ、成功する | 負の側の限度ちょうどと、それより 1 小さい値 | 3 |
| M11 | f096 の T6 の補正前の流れを足した部分が、先頭の無音を左右のチャンネルの両方で確かめ、成功する | 開始位置補正の分の先頭の区間。 右のチャンネル | 3 |
| M12 | 開始位置補正が 0 でない状態で音符を編集してレンダリングしても、出力が補正 0 のときと補正の分だけずれるだけで同じで、編集していない部分と補正率 0% の部分が元の音とビット単位で同じ | 補正を当ててから編集する順 (既存の T6 は編集してから補正を当てる順)。 編集した部分としていない部分の境 | 3 |
| M13 | `try_pcm_sample_bits` が、半端なバイトが残れば `None`、残らなければ今と同じビット列の `Some` を返す。 境界のテストが `catch_unwind` を使わず、実行で panic のメッセージを stderr に出さない。 失敗させる版は今の呼び出し側が使い、半端が残れば今と同じく失敗する | ヘッダーより後ろの長さが 4 の倍数のときと、余りが 1〜3 バイトのとき | 3 |
| M14 | `instance_lock.rs` の `make_junction` と `fs_ops.rs` の `inspect_reports_a_reparse_point_as_reparse` が、`mklink` の終了コードと `link.is_dir()` の両方でジャンクションを作れたかを判定し、作れなければテストを失敗させ、作れたときは今と同じことを確かめて成功する | `mklink` が失敗したとき。 `mklink` が成功して `link.is_dir()` が偽のときと真のとき | 3 |
| M15 | d2 のコメントが残っているときは、s が無限大になる条件 (`sample_rate` が 1 のときは有限) を正しく書いている。 f104 が先にマージされてコメントがなくなっていれば、`peaks_tests.rs` を変えていない | f104 の前か後か | 3 |
| M16 | `test_support.rs` の子のモジュールから `#[cfg(test)]` がなくなり、子のモジュールのテスト 3 件が走って成功し、`cargo clippy --workspace --all-targets -- -D warnings` が通る | なし | 3 |
| M17 | 本 feature の変更が `### 変えないもの` の範囲に収まり、製品のコード (`FakeOutput` を含む) を変えず、製品のコードの本体にテストのための関数を足していない。 既存のアサートの期待値 (literal) が、`### 変えないもの` の 3 つの例外を除いて変わっていない | なし | 4、5 |

## 受け入れ条件

1. `## 検証項目` の M1〜M17 をすべて満たす

## 実装計画で決めること

- M2 のテストの作り方 (自動保存の書き込みを止める部品と `FakeOutput` の組み合わせ、使う残ったセッション)、「待ち続けずに戻る」の確かめ方、順序を明示するアサートの形
- M3 の表の組の作り方 (`Note` の項目ごとの変え方、`Option` の `Some` どうしの値の違いも組にするか)
- M4 の「真のままでは索引を作り直さない」の確かめ方 (`History::set_hash_for_test` で数えるハッシュの関数を使うかなど、既存のテストの部品の中で選ぶ)
- M5 で、再生に渡った版を見分ける方法 (計画が持つフレーズの `Arc` の参照の数、使い回したレンダリングのキーなど) と、使う `Rig` と操作
- M7 のテストの新しい名前
- M8 で補正の記録を持つ解析結果の作り方 (`Document::with_auto_pitch` と、補正の値 `center.auto` を持つ音符を使い、再解析で記録が変わる状態にするか)
- M12 のテストの作り方 (`offset_rig` を分けるか、新しい組み立てを足すか) と、比べる出力の範囲
- 結果を返す版と失敗させる版の関係 (失敗させる版が結果を返す版を呼ぶか) と、それぞれの名前 (`try_pcm_sample_bits` のほう)。 あわせて、M13 の失敗させる版の失敗の確かめ方を決める。 失敗させる版の失敗をテストで確かめると panic が起きるため、例えば、失敗させる版を結果を返す版の上に作って失敗を構成で保証し、境界の確認は結果を返す版で行う
- M14 で `link.is_dir()` を見る形 (`instance_lock.rs` の `make_junction` に足すか、`fs_ops.rs` に同じ形の補助の関数を置くか)
- M14 の境界の状況の作り方。 「`mklink` が失敗したとき」と「`mklink` が成功して `link.is_dir()` が偽のとき」は通常の実行では作れないため、判定を (終了コード, `is_dir`) の組から決める関数に分けて組ごとに確かめるか、コードを読んで確かめるかを決める
- M15 のコメントの文面
- M1・M6・M7・M15・M16・M17 を確かめる方法
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- 製品のコードの変更。 #225 の補足が挙げる、#205 の `Weak` の掃除、`Session::new` で `set_sharing` を呼ばないこと、#206 の `base_timing` の引数、#209 の `zoomed_columns_one_pixel` の doc コメント
- 文書の先送り。 #206 の ADR 0040 のリンク先
- #205 の「`project.json` の中身を `<tmp>` に置き換えて比べている箇所」(`crates/vox-core/src/phrase_sharing_tests.rs` 153〜163 行)。 理由は design doc の `### 記録だけの項目 (合意要件 3 の括弧書き)` の判断記録に書く
- #206 の `drag_shifts_notes_by_the_net_change_once` の改名 (#225 の補足が範囲外と明記している。 f096 の feature doc の T8 が名前で参照しているため)
- `crates/vox-core/tests/shift_vocal.rs` の `make_junction` (すでに `link.is_dir()` を見ている)
- 過去の feature doc (f094〜f097、f102) と、作った時点の計画 (`docs/superpowers/plans/`) の文面の書き換え
- `select_level` と `select_zoomed_source` の打ち切りと、d2 の除外の撤去 (f104)
