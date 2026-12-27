# f196: テストの補助の写しをまとめる (feature doc)

- 日付: 2026-12-27
- design doc: [2026-12-27-duplicate-code-cleanup-design.md](2026-12-27-duplicate-code-cleanup-design.md)
- 対象: vox-core、vox-app、vox-io のテストのコード、vox-core の `test-hooks` のモジュール、vox-testkit、`docs/tech-spec.md`
- 依存: なし。 #288 ([f158](2026-12-22-f158-release-0-1-0.md)) は f196 が閉じてから始める。 #282 ([f152](2026-12-22-f152-help-windows.md)) とは、マージの順を問わない。 f195 と f197 とは、マージの順を問わない (推奨は f195 の次)

## 目的

テストの補助の写しをまとめ、補助を直すときに 1 か所で済むようにする。 本番の動きと、テストが確かめる内容は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 挙動、表示、文言、保存形式、音を変えない | `### 共有の偽物を置くモジュール` | 対象 | T1、T2 |
| 2. テストカバレッジを下げない | `## 実装範囲` の各節の「残すもの」 | 対象 | T3〜T11 |
| 3. 計測は手元で行い、CI に加えない | `## 実装範囲` | 対象 | T12 |
| 5. テストの補助をまとめる | `### TempDir`〜`### 同じクレートの中の写し` | 対象 | T3〜T9、T13 |
| 7. 変えないもの | `## 範囲外` | 対象外 (範囲外) | なし |
| 8. 着手は #288 を待たず、変更を初期リリースに含める | ヘッダーの依存 | 対象外 (着手の時期) | なし |

## 実装範囲

変えるのは、テストのコード、vox-core の `test-hooks` のときだけ作るモジュール、vox-testkit、`Cargo.toml` のコメント、`docs/tech-spec.md` だけとする。 本番コードと、どのクレートの `[dependencies]` も変えない。 カバレッジは、design doc の `### テストカバレッジの比べ方` で比べる。

どの補助も、失敗したときに、呼び出し側の行と、見つからなかった部品や項目の名前が分かるようにする。 失敗の文の言い回しは、そろえてよい。

### TempDir

- まとめる場所: vox-testkit の `TempDir`
- 共通にするもの: 一時フォルダの作成、重ならない名前付け、捨てるときの削除。 次の写しをなくす

| クレート | 箇所 |
| --- | --- |
| vox-app | `app_tests.rs`、`edit_tool.rs`、`note_select_tool.rs`、`fonts.rs`、`tempo_window.rs` |
| vox-core | `test_support.rs` |
| vox-io | `test_support.rs`、`tests/ffmpeg_inputs.rs` |

- 残すもの: キャッシュのフォルダを扱う関数 (`cache_dir`、`pcm_dir`、`pcm_files`、`tmp_files`) と、ファイルを書く関数。 vox-testkit には足さず、各クレートに置く。 クレートによって動きが違う点 (`write` が親のフォルダを作るか、`tmp_files` が並べ替えるか) は、そのままにする
- 一時フォルダは、その中のファイルを開いているもの (セッション、メモリマップなど) より後に捨てる。 今の捨てる順を変えない
- `app.rs` のテストのように、型を作らずに一時フォルダを使う箇所は対象外とする

### 共有の偽物を置くモジュール

- まとめる場所: vox-core の、テストのときと `test-hooks` を有効にしたときだけ作る公開のモジュール。 `test_estimator` と同じ形にする
- 公開するのは、vox-core と vox-app の両方のテストが使う偽物 (次の 3 節) だけとする。 `test_support.rs` は丸ごと公開しない
- このモジュールは、vox-core の `[dev-dependencies]` (vox-testkit など) を使わない。 `test-hooks` だけを有効にしたビルドでは、使えないためである
- 公開する口に crossbeam-channel の型を出さない。 vox-app は crossbeam-channel に依存していない
- vox-core の `tests/` と `benches/` は、このモジュールを使わない。 `test-hooks` なしで作られるためである
- `vox-core/Cargo.toml` と `vox-app/Cargo.toml` の `test-hooks` のコメントは、今は `Session::push_version_for_test` のことだけを書いている。 偽物の共有を足す

### 偽のファイル操作

プロジェクトの保存のファイル操作の偽物 `ScriptFs` が、vox-core `project_test_support.rs` と vox-app `app_tests/project.rs` にある。

- 共通にするもの: 両方の機能を合わせたもの。 失敗させる規則、止める規則、途中まで読み書きした後に止めるか失敗させる規則、パスの照合、操作の数え方である
- vox-app の側にだけある、存在の確認 (`Op::Exists`) の記録と、止める規則も入れる。 存在の確認を失敗させる規則は、今と同じく効かない。 vox-core のテストから見た `exists` の結果は変えない

自動保存のファイル操作の偽物が、vox-core `autosave_tests.rs` (`ScriptAutosaveFs`) と vox-app `app_tests/autosave.rs` (`AutoFs`) にある。 vox-core の側が vox-app の側の機能を含むので、vox-core の側に寄せる。

### 偽の時計

`FakeClock` が、vox-core `autosave_tests.rs` と vox-app `app_tests/autosave.rs` にある。 中身は同じなので 1 つにする。

### 処理を止める仕掛け

処理を止める `Gate`、止まったことを待って再開させる `StopHandle`、止まる側の `StopSignal` が、vox-core と vox-app の両方にある。 vox-core では `test_support.rs` (`Gate`、`StopHandle`) と `project_test_support.rs` (`StopSignal`)、vox-app では `app_tests.rs` (`Gate`、`StopHandle`) と `app_tests/project.rs` (`StopSignal`) に置いてある。

- 共通にするもの: この 3 つの型
- 残すもの: 待つ時間の上限と、上限を過ぎたら失敗すること。 最初の 1 回だけ止まる仕掛けは、最初の 1 回だけ止まる
- 対象外: vox-core の `logging_tests.rs` の `Gate` (上限がない) と、`render_playback_tests.rs` の `Gate` (上限を過ぎても失敗せずに進む)。 動きが違うため、まとめない

### 画面操作の補助

vox-app の `app_tests` の中だけで共有する。

チェックボックスを押す補助

- 1 つにするのは、`beat_snap.rs` の `click_beat_checkbox`、`curve_draw.rs` の `click_draw_checkbox`、`guide_manual_step.rs` の `click_snap`、`onset_edit.rs` の `click_check`、`pitch_move.rs` の `click_snap_checkbox` の 5 つである。 違いは部品の名前だけである
- 対象外は、`export.rs` の `click_dither` と、`compare.rs` の補助である。 押した後の描画の進め方が違う

メニューの項目を選ぶ補助

- メニューバーのメニューを開いて項目を押す補助は、`menu.rs` の `choose_menu_item` に寄せる。 `inspector.rs` の `edit_menu`・`track_menu`、`overwrite_manual.rs` の `choose_overwrite`、`auto_correction.rs` の `choose_correction_item` が対象である
- 開き方が違う補助は、開き方を残し、「開いているメニューの項目を押して、落ち着くまで描く」部分だけを 1 つにする。 `karaoke_analysis.rs` の `choose_reanalyze_karaoke`、`vocal_alignment.rs` の `choose_reanalyze_position`、`analysis.rs` の `choose_notes`、`recent.rs` の `choose_recent`、`curve_draw.rs` の `press_clear_menu_item`、`split_merge_mute.rs` の `press_note_menu_item` が対象である
- 対象外は、描画の進め方が違う `open_export`、`open_floating_window`、`choose_menu_item_stepping` と、`compare.rs`・`audio.rs`・`cache_settings.rs` の補助である
- 呼び出しの多い補助は、名前を残して中身だけを寄せてよい

描いた文字を探す補助

- 範囲の中にある、描いた文字を 1 つ探す補助を 1 つにする。 `rhea_sizes.rs`・`toolbar.rs`・`rhea_menus.rs` の `text_in` と、`rhea_windows.rs` の `title_text` が対象である
- 一致するものがちょうど 1 つであることの確認を残す

### 同じクレートの中の写し

| クレート | まとめるもの | 残すもの |
| --- | --- | --- |
| vox-io | `project_tests.rs` の `save_to_new_dir` と `save_v9_to_new_dir` | それぞれが書く保存形式の版 |
| vox-io | `fs_ops.rs` と `instance_lock.rs` のテストの `make_junction` | 作れない環境での扱い |
| vox-core | `command.rs` のテストの `pm_analysis` と `sc_analysis` の、同じ音符の並び | 手で直した値の違い |
| vox-core | `command.rs` のテストの `manual_of` と `note_of` の、音符を探す部分 | 返す値の違い |
| vox-core | `analysis_job_tests.rs`、`karaoke_analysis_tests.rs`、`vocal_alignment_job_tests.rs` の `load` | なし (中身は同じ) |
| vox-core | `test_estimator.rs` の `GatedKaraokeAnalyzer` と `GatedVocalAligner` の、止まって待つ部分 | 待つ上限、キャンセルを見る間隔、どちらで止まったかが分かる失敗の文 |

- `make_junction` をまとめると、それを確かめる同じテスト `make_junction_needs_both_the_command_and_a_reachable_folder` が 2 つになる。 合意要件 2 の例外に当たるので、1 つに減らす。 今の箇所で、例外に当たるのはこの 1 組だけである
- `vocal_alignment_flow_tests.rs`、`playback_tests.rs`、`null_tests.rs` の `load` は、形が違うので対象外とする

### 文書

`docs/tech-spec.md` の `## テスト戦略` に、`test-hooks` の役目 (vox-core の型を使うテストの偽物を、vox-app のテストと共有する。 本番のビルドには入らない) と、vox-testkit との使い分けを足す。

### 探し方

着手時に、`crates` で次を検索し、`## 実装範囲` の箇所と比べる。

| 対象 | 検索する語 |
| --- | --- |
| `TempDir` | `struct TempDir`、`remove_dir_all` |
| 偽物 | `impl FileOps for`、`impl AutosaveFs for`、`struct FakeClock`、`struct Gate`、`struct StopHandle` |
| 画面操作 | `Role::CheckBox`、`self.menu_item(`、`Shape::Text(` |
| クレートの中の写し | `fn make_junction`、`fn load(`、`fn note_of` |

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| T1 | 変更が、テストのコード、`test-hooks` のときだけ作るコード、vox-testkit、`Cargo.toml` のコメント、`docs/tech-spec.md` に収まる。 実装計画 (`docs/superpowers/plans/`) と判断の記録 (`docs/thoughts/`) は除く | なし | 1 |
| T2 | `test-hooks` を有効にしない本番のビルドに、共有の偽物が入らない | `test-hooks` が有効と無効 | 1 |
| T3 | vox-core が、`test-hooks` だけを有効にしたビルド (テストではない) と、vox-core だけのテストの両方で、コンパイルできる。 ワークスペース全体のテストだけで確かめない | `test-hooks` が有効と無効 | 2、5 |
| T4 | 共通の `TempDir` は、作るたびに別のフォルダになり、捨てると消える。 写しを置き換えたテストの後に、一時フォルダが残らない | 捨てる前と後。 同じ名前で 2 つ作る場合 | 2、5 |
| T5 | 合わせた `ScriptFs` で、vox-core と vox-app の今の規則がどちらも今と同じに効く。 存在の確認は、記録と止める規則が効き、失敗させる規則は効かない | 途中まで読み書きする規則の、指定した量の前と後 | 2、5 |
| T6 | 自動保存の偽物と `FakeClock` を使う vox-core と vox-app のテストが、今と同じ失敗と時刻の下で走る | なし | 2、5 |
| T7 | 共通の `Gate` と止める仕掛けは、再開するまで止まり、上限を過ぎたら失敗する。 最初の 1 回だけ止まる仕掛けは、2 回目には止まらない | 再開の前と後。 上限の前と後。 1 回目と 2 回目 | 2、5 |
| T8 | 画面操作の補助は、部品がないときに失敗し、呼び出し側の行と部品の名前が分かる。 描いた文字を探す補助は、2 つ以上あるときも失敗する | 一致が 0 個、1 個、2 個 | 2、5 |
| T9 | `### 同じクレートの中の写し` の表の「残すもの」が残っている | なし | 2、5 |
| T10 | 既存のテストが、期待値と確かめる内容を変えずにすべて成功する。 `ffmpeg_inputs.rs` のように普段は実行しないテストも、触ったものは実行できる環境で成功する | なし | 2 |
| T11 | テストの一覧と、本番コードのテストされていない行の数が、design doc の `### テストカバレッジの比べ方` を満たす。 減ったテストは `make_junction` の 1 組だけである | 分岐元の main と同じ数と、1 行多い数 | 2 |
| T12 | `.github/workflows/` のファイルと、各クレートの `[dependencies]` が変わらない | なし | 3 |
| T13 | `## 実装範囲` で対象とした写しが残っていない | なし | 5 |
| T14 | `docs/tech-spec.md` と `Cargo.toml` のコメントが、`test-hooks` の今の役目に合っている | なし | なし (`### 文書`、`### 共有の偽物を置くモジュール`) |

着手時の洗い直しで合意要件 2 の例外に当たる組が増えたら、T11 の組に加え、PR に書く。

## 受け入れ条件

1. `## 検証項目` の T1〜T14 をすべて満たす

## 実装計画で決めること

- 共有のモジュールの名前と分け方、公開する関数の名前と引数
- `Gate` と `StopHandle` の口の形。 vox-core は crossbeam-channel、vox-app は標準ライブラリのチャンネルを使っている。 `StopHandle` の項目を直接組み立てている vox-app の `stopping_hook` の直し方を含む。 vox-core にも `StopHandle` を作る箇所があり、共通の型の口は、これらも作れる形にする
  - `test_support.rs` の `stopping_hook` と `block_create_new` は、項目を直接組み立てる。 `block_create_new` は、到着の知らせのチャンネルの容量が 16 で、`StopSignal` の 1 と違う
  - `cache_cleaner_tests.rs` の `block` は、容量に上限のないチャンネルで `StopHandle` を作って返す
- 各クレートの `TempDir` を、共通版を包む型にするか、関数だけを残すか
- `ffmpeg_inputs.rs` の、作る前に同じ名前のフォルダを消す動きの扱い。 この動きは、前の実行の残りを避けるためのものである
- `project_test_support.rs` のうち、公開しない部分の置き場所
- 画面操作の補助の名前と、置くファイル
- `cargo llvm-cov` のコマンドと、テストのコードを数から除く方法 (f195 が先なら、同じものを使う)
- 各検証項目の具体値と確かめ方

## 範囲外

- 本番コードの共通化 (f195) と、`Note` の組み立ての整理 (f197)
- design doc の `## 範囲外` の項目。 特に、値だけが違うテストの表形式化
- vox-io のテストの偽物 (`autosave_files.rs` の `ScriptFs`、`TestFs`、`FaultyFs`、`FakeFs`、`StubFs` など)。 vox-io は vox-core に依存できず、`test-hooks` の偽物を使えない
- クレートをまたぐ小さな写し (`L14_BYTES`、`l1_wav`、`HalfwayDecoder` など)
- vox-core の `tests/shift_vocal.rs` の `make_junction` と、`files_in_use.rs` の `junction`。 別のクレートか統合テストにあり、形も違う
