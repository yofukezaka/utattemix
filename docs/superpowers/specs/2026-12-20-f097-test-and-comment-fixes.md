# f097: 先送りしたテストとコメントの指摘を直す (feature doc)

- 日付: 2026-12-20
- design doc: [2026-12-20-deferred-review-minors-design.md](2026-12-20-deferred-review-minors-design.md)
- 対象クレート: vox-app、vox-core、vox-io (どれもテストのコードとテストのコメントだけ)
- 依存: なし

## 目的

#152・#182・#184・#187・#188・#190 のコードレビューで先送りした、テストとコメントの指摘を直す。 テストが確かめる範囲を広げ、ジャンクションを作れないときに確かめずに成功扱いになるテストを失敗させ、実際の挙動や用語と食い違うコメントを直す。 製品のコードは変えず、既存のテストの期待値 (literal) は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。 コメントだけの項目は振る舞いを変えないので (a) の対象外とし、確かめられるように検証項目を置く。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. #152 のテストのコメントの「つなぎの窓」を「つなぎの区間」に直す | `### #152: つなぎの区間` | 対象外 (コメントだけ) | C1 |
| 2. #182 のテストの確かめる範囲を広げる | `### #182: 確かめる範囲` | 対象 | C2、C3、C4 |
| 3. #184 の `mklink /J` の失敗で成功扱いになる 4 か所を失敗させる | `### #184: ジャンクションを作れないとき` | 対象 | C5 |
| 4. #187 の不正確なテストのコメント 2 か所を直す | `### #187: テストのコメント` | 対象外 (コメントだけ) | C6 |
| 5. #188 の r1 を比較の対象のすべての種類で確かめる | `### #188: 比較の対象` | 対象 | C7 |
| 6. #190 の上書き保存のテストの呼び方と、c4 の冒頭のコメント | `### #190: 上書き保存と c4` | 対象 (呼び方)。 c4 のコメントは対象外 (コメントだけ) | C8、C9 |
| 7. 1〜6 では製品のコードと既存のテストの期待値を変えない | `### 変えないもの` | 対象 | C10 |
| 15. ユーザーから見える挙動を変えない (f097 の部分。 ほかの feature に依存しない) | `### 変えないもの`、ヘッダーの「依存」 | 対象 (挙動を変えない部分)。 依存は対象外 (構成) | C10 |

## 実装範囲

行番号は main (66c116a) の時点の値である。

### #152: つなぎの区間

- `crates/vox-app/src/app_tests/curve_draw.rs` 920 行と 945 行 (cd11 のテストの冒頭のコメント) の「つなぎの窓」を「つなぎの区間」に直す。 66b660e で `drawn.rs` の doc コメントを「つなぎの区間」に直したのに合わせる。 f088 以降は「窓」がフレームの窓 (配列に持つフレームの範囲) を指すため、同じ語が 2 つの意味にならないようにする
- `crates/vox-render/src/reference_curve.rs` 398〜399 行の「窓」は、変更前の実装を凍結した参照用のコードなので直さない

### #182: 確かめる範囲

- `.pcm` のヘッダーのフレーム数: f081 のテストのうち `.pcm` の長さだけを確かめているもの (`crates/vox-io/src/load_tests.rs` 1906 行の Z1 のモノラル、1969 行の Z2) で、ヘッダー (32 バイト) のフレーム数の欄を読み、書いたサンプルのフレーム数と比べる。 長さのアサートは残す
- Z5 (`crates/vox-app/src/app_tests/audio.rs` 674 行の `z5_playing_a_source_with_non_finite_samples_outputs_only_finite_values`): 今は、全サンプルが有限であることと、左チャンネルの先頭 4 フレームの値だけを比べる。 出力の左右のチャンネルの、取り出した全フレームの値を、期待値と比べる。 期待値は元の音 (有限でない値を 0 にしたもの) から導く。 モノラルの音源をステレオの出力に出すときの左右の値の関係 (そのまま写すか、パンの式がかかるか) は、実装計画で今のコードから確かめる
- `pcm_sample_bits` (`crates/vox-io/src/load_tests.rs` 1876 行): ヘッダーより後ろのバイト列を 4 バイトずつに分けたときに、4 バイトに満たない半端なバイトが残っていないことを確かめる。 半端が残っていればテストが失敗する

### #184: ジャンクションを作れないとき

- 次の 4 か所のテストは、`mklink /J` でジャンクションを作れないと、`eprintln!` の後に戻るか、ジャンクションの分岐を飛ばして成功扱いになる。 作れないときにテストが失敗するように直す
  1. `crates/vox-io/src/instance_lock.rs` 463 行の l3 (`l3_a_junction_as_the_instances_folder_is_not_followed_and_nothing_outside_is_removed`)
  2. `crates/vox-io/src/instance_lock.rs` 487 行の l4 (`l4_acquire_fails_when_instances_is_a_junction_or_a_file`) のジャンクションの分岐。 ファイルの分岐は今も必ず走るので変えない
  3. `crates/vox-io/src/fs_ops.rs` 528 行の `inspect_reports_a_reparse_point_as_reparse`
  4. `crates/vox-core/tests/shift_vocal.rs` 651 行の r13 (`r13_an_output_through_a_junction_into_the_repository_is_rejected`)。 r13 には、ワークツリーへのジャンクション (654 行) と、main へのジャンクション (663 行の `main_link`) の 2 つの飛ばし方がある。 どちらも r13 の 1 か所として扱い、両方を失敗するように直す
- CI は `windows-latest` で走り、ジャンクションは管理者権限なしで作れる。 飛ばす理由は弱く、作れなかったことが CI のログを見ないと分からないのが問題である
- 同じファイルのほかの飛ばし方 (`crates/vox-core/tests/shift_vocal.rs` 688 行の、ドライブ文字のパスでないときと管理共有に届かないときに飛ばす `r13_a_unc_alias_of_the_repository_is_rejected`) は、ジャンクションの作成ではないので変えない

### #187: テストのコメント

- `crates/vox-core/src/render_playback_tests.rs` 3698 行のコメント (「`apply_to` が基と同じ版を返し、置き換えない」) を、実際の挙動に合わせる。 `update_transaction` (`crates/vox-core/src/session.rs` 563 行) は、コマンドを基の版ではなく仮の版に当て、`apply_to` が版を返したときだけ仮の版を置き換えて再生に知らせる。 同じ値への更新で `apply_to` が何を返すかを今のコードで確かめ、それに合う文面にする (文面は実装計画で決める)
- `crates/vox-core/src/history_tests.rs` 660〜661 行のコメント (「再生に知らせる条件 … は playback_tests が確かめる」) を、実際のテストの範囲に合わせる。 破棄で「同じなら知らせない」を確かめるテストがない場合は、確かめていることを主張しない文面にする

### #188: 比較の対象

- `crates/vox-core/src/playback_tests.rs` 3277 行の `r1_dragging_an_offset_from_the_base_builds_no_resampler` は、`drag_rig(CompareTarget::None)` だけで確かめている。 `CompareTarget` のすべての種類 (`None`・`Uncorrected`・`Original`) で、今と同じこと (基の版からのドラッグの更新と確定で、リサンプラーを作らない) を確かめる
- `Original` は Phase 4 まで画面で選べないが、`Session::set_compare_target` で選べ、比較の出力は `Off` になる (`playback_tests.rs` 2801 行の a2)。 種類を巡回する形は、直前の `r1_dragging_an_offset_builds_no_resampler_until_release` (3245 行) にならう。 直前のテストが巡回する種類 (`None`・`Uncorrected`) は本 feature では変えない

### #190: 上書き保存と c4

- `crates/vox-core/src/extended_source_tests.rs` 389 行 (p3 の上書きのテスト) の `extended.reader.save_with(&dir, true)` を、`save(&dir)` (`crates/vox-core/src/project_tests.rs` 158 行。 `confirm_overwrite` が `false`) にする。 アプリは、開いているプロジェクトと同じフォルダへの保存を `confirm_overwrite = false` で呼ぶ (`crates/vox-app/src/app/project_flow.rs` 464 行)。 これで、同じフォルダなら確認が要らないという判定 (`crates/vox-core/src/project_session.rs` 157 行) も通ることまで確かめる。 期待値 (`vec![saved(&dir)]` など) は変えない
- `crates/vox-io/src/load_tests.rs` 3010 行の `c4_other_bad_headers_are_still_broken` の冒頭のコメントに、後から足した 7 バイトのケース (古い版の印に 1 バイト足りない `VOXPCM0`、3014 行) を書き足す

### 変えないもの

- 製品のコードを変えない (合意要件 7)。 変えてよいのは、テストのファイル (`*_tests.rs`、`crates/vox-app/src/app_tests/`、`crates/vox-core/tests/`) と、製品のファイルの中の `#[cfg(test)]` のテストのモジュール (`instance_lock.rs`・`fs_ops.rs` のテスト) だけとする
- 既存のテストの期待値 (literal) を変えない (合意要件 7)。 足すのはアサートと、確かめる種類だけで、今あるアサートの期待値は変えない。 #184 で飛ばし方を失敗に変えるのは、期待値の変更ではない
- ユーザーから見える挙動を変えない (合意要件 15)。 製品のコードを変えないことで満たす
- f098・f099 が触る製品のコード (`crates/vox-core/src/dev/shift_vocal.rs`、`crates/vox-core/src/peaks.rs`、`crates/vox-app/src/timeline.rs`) と、そのテスト (`timeline_tests.rs`、`peaks_tests.rs`) を触らない。 本 feature が r13 を直す `crates/vox-core/tests/shift_vocal.rs` は、f098 が既存のテストとして走らせるだけで変更しないので、衝突しない

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| C1 | `curve_draw.rs` のテストのコメントに「つなぎの窓」が残らず、該当の 2 か所が「つなぎの区間」になっている。 `reference_curve.rs` は変わっていない | なし | 1 |
| C2 | `.pcm` の長さだけを確かめていた f081 のテスト (Z1 のモノラル、Z2) が、ヘッダーのフレーム数の欄を読み、書いたサンプルのフレーム数と比べる。 欄の値が違えば失敗する | なし | 2 |
| C3 | Z5 が、出力の左右のチャンネルの取り出した全フレームの値を、元の音から導いた期待値と比べ、成功する。 期待値と違う値が 1 つでもあれば失敗する | 有限でない値を 0 にしたフレーム (先頭の 3 フレーム) と、その直後のフレーム。 取り出した最後のフレーム | 2 |
| C4 | `pcm_sample_bits` が、ヘッダーより後ろに 4 バイトに満たない半端なバイトが残っていればテストを失敗させ、残っていなければ今と同じビット列を返す | ヘッダーより後ろの長さが 4 の倍数のときと、余りが 1〜3 バイトのとき | 2 |
| C5 | `### #184: ジャンクションを作れないとき` の 4 か所 (r13 は 2 つのジャンクションの両方) が、ジャンクションを作れないときに失敗し、作れるときは今と同じことを確かめて成功する | ジャンクションを作れたときと作れなかったとき | 3 |
| C6 | `render_playback_tests.rs` 3698 行と `history_tests.rs` 660〜661 行のコメントが、今のコードの挙動とテストの範囲に合っている | なし | 4 |
| C7 | `r1_dragging_an_offset_from_the_base_builds_no_resampler` が、`CompareTarget` の `None`・`Uncorrected`・`Original` のそれぞれで、ドラッグの更新と確定の後もリサンプラーを作らないことを確かめ、成功する | 比較の対象の種類 (3 つ) | 5 |
| C8 | p3 の上書きのテストが `save(&dir)` (`confirm_overwrite` が `false`) で保存し、期待値 (literal) を変えずに成功する | なし | 6 |
| C9 | c4 の冒頭のコメントに、7 バイトのケース (`VOXPCM0`) が書かれている | なし | 6 |
| C10 | 本 feature の変更が `### 変えないもの` の範囲 (テストのファイルと `#[cfg(test)]` のテストのモジュール) に収まり、製品のコードを変えていない。 既存のテストの期待値 (literal) が変わっていない | なし | 7、15 |

## 受け入れ条件

1. `## 検証項目` の C1〜C10 をすべて満たす

## 実装計画で決めること

- `.pcm` のヘッダーのフレーム数の欄の読み方 (`FRAMES_OFFSET` を使うか、テストの補助の関数にするか) と、比べるテストの範囲 (Z1 のステレオなど、ほかの `.pcm` を読むテストにも足すか)
- Z5 の期待値の導き方 (モノラルの音源をステレオの出力に出すときの左右の値の関係を今のコードで確かめる) と、比べるフレームの数
- `pcm_sample_bits` で半端なバイトを確かめる方法 (`as_chunks` の余りをアサートするか)
- #184 の 4 か所を失敗させる形 (`panic!` か `expect` か、`make_junction` の戻り値の型を変えるか) と、`make_junction` の doc コメント (「テストは飛ばす」) の直し方
- `instance_lock.rs`・`fs_ops.rs` のジャンクションのテストは `cfg(windows)` で限っていない。 失敗させた後に Windows 以外で走らせたときの扱い (`cfg(windows)` を付けるか)。 CI は `windows-latest` の 1 つだけである
- #187 の 2 か所のコメントの文面 (`apply_to` の戻り値と、破棄で再生に知らせる条件を確かめているテストの有無を、今のコードで確かめて決める)
- C7 で種類を巡回する形 (直前のテストと同じ `for` の形にするか)
- C1・C6・C9・C10 を確かめる方法
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- 製品のコードの変更
- `crates/vox-render/src/reference_curve.rs` の doc コメント
- ジャンクションの作成でない理由で飛ばすテスト (`r13_a_unc_alias_of_the_repository_is_rejected` など)
- 直前の `r1_dragging_an_offset_builds_no_resampler_until_release` が巡回する種類の変更
- #187 の `reusable_key` と #188 の `reject_unusable_reuses` の計算量 (design doc の合意要件 13)
