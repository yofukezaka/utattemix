# ボーカル編集の縦位置を 1 行のときの高さで合わせる Implementation Plan (#347 / f175)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 縦位置を合わせるときの高さを、ステータス表示がプロジェクト名の行だけのときの音符の領域の高さに変え、行が増減しても中央からずれたまま止まらないようにする。

**Architecture:** ステータス表示を描くときに、名前の行だけのときより中身が高くなっている量を egui の実測から求め、描いたパネルの高さから引いて「1 行のときのパネルの高さ」を得る。 中央の領域で、それをウィンドウの下端から引いた列の高さを、実際の配置と同じ関数 (上段の規則と `LowerRects`) に通し、得た音符の領域の高さを `VocalEditorState::prepare` に渡す。 `prepare` は、合わせるときだけこの高さを使い、その後に実際の高さの制限をかける。

**Tech Stack:** Rust、egui / eframe 0.38.0、egui_kittest

**Spec:** [f175 (feature doc)](../specs/2026-12-24-f175-pitch-axis-centering.md)、[design doc](../specs/2026-12-24-pitch-axis-centering-design.md)。 矛盾するときは spec を優先する

## Global Constraints

- 合わせるきっかけ (`prepare` の `recenter` の条件、`request_recenter`、`keep_position_for`) は変えない
- `PitchAxis::view_height` の意味 (実際の音符の領域の高さ)、スクロール、拡大・縮小、毎フレームの制限は変えない
- 上段と下段の実際の高さ、4:6 の決め方、上段の元の高さ (`preferred`) は変えない。 1 行のときの計算で、元の高さを決めたり書き換えたりしない
- 「行数 × 定数」「今 1 行なら今の高さ」「今のフレームの行の高さを中央の高さに足し引き」の形にしない。 行の種類を条件にしない
- パネルの余白・区切り線・最小の高さの数値を、コードに書き写さない (egui の実測から得る)
- ステータス表示の行の内容・順・出し方、縦の拡大率、音、保存形式は変えない。 依存は足さない
- 既存のテストは、合わせるときの高さが変わることだけを理由に直すもの (Task 1 の Step 6 の一覧) を除き、期待値を変えない。 ほかに直す必要が出たら、直さずに報告する
- 識別子は英語、コメントと文書は日本語。 個人のパスを書かない

## 決めたこと (feature doc の `## 実装計画で決めること`)

1. **測り方と渡し方**: `status::show` の中で、名前の行のラベルを置いた直後の `ui.min_rect().height()` (パネルの最小の高さの分も入る) と、全部の行を置いた後の `ui.min_rect().height()` の差を `extra_rows_height` として返す。 式は次のとおり
   - 1 行のときのパネルの高さ = 描いたパネルの矩形 (`response.response.rect`) の高さ − `extra_rows_height`
   - 1 行のときの列の下端 = (パネルを置く前の `ui.available_rect_before_wrap().bottom()` − 1 行のときのパネルの高さ) を `round_ui()` (`egui::emath::GuiRounding`。 パネルの矩形と同じ丸め)。 中央の領域の上端より上なら、上端にする
   - 上段の高さ = `UpperPaneHeight::planned(1 行のときの列の高さ)`。 必ず、実際の列の `resolve` の後に呼ぶ (同じフレームで 4:6 が決まったら、その値を使う)
   - 音符の領域の高さ = 1 行のときの下段の矩形に `LowerRects::new` を当てた `notes.height()`
   - `prepare(target, view_height, centering_height, note_count, centers)` に `f64` で渡す
2. **名前の行を測る時点**: そのフレームでステータス表示に描いた文を測る。 開く・新規・復旧・元に戻す操作は、ステータス表示を描く前に反映されるので、描いた文が合わせるフレームの文である。 トラック一覧のクリックで入力中の欄が確定して `(未保存の変更あり)` が付くフレームだけは 1 フレーム前の文になるが、差が出るのは折り返しが変わるときだけで、design doc の `### 既知の性質` の 3 と同じ扱いにする ([判断の記録](../../thoughts/2026-12-24-pitch-axis-centering-name-row.md))
3. **引き算を 1 か所にする形**: `LowerRects::new(lower, graph_height)` に声の大きさの欄の高さを足し、中身を `notes` (音符の領域の縦の範囲) と `graph` (欄) に分けた矩形も返す。 `show_lower_pane` は、実際の下段と 1 行のときの下段の両方にこれを使う
4. **許容誤差**: 画面の位置の比較は 1/16 px (`0.0625`)。 パネルの矩形の丸め (1/32 px) が上端と下端の 2 か所で効くため。 「動かない」の比較は `1e-6`
5. **既存のテストの直し方**: Task 1 の Step 6
6. **テストの置き場所と具体値**: 純粋な計算は `lower_pane.rs` と `vocal_editor.rs` の `mod tests`、画面は新しい `crates/vox-app/src/app_tests/pitch_centering.rs`。 具体値は各 Task

## Review Focus

- ステータス表示の行が増えたフレーム・減ったフレームそのもので合わせる (配置は前の高さのまま): 縦位置は落ち着いた後と同じになる (Task 1 の P3)
- ウィンドウがとても小さく、1 行のときの列が負になる: 異常終了せず、高さ 0 として扱う (Task 2 の P8)
- 長いプロジェクト名が折り返す幅で開く: 名前の行だけになれば中央 (Task 2 の P4)
- 下限の拡大率で、音域全体が下段より低い: 上端に合い、行が消えても動かない (Task 2 の P11)
- 「ミキサー」のタブの間にきっかけが起き、戻す前にウィンドウの大きさが変わる: 戻した時点の大きさで合う (Task 2 の P10)

---

### Task 1: 1 行のときの高さで合わせる

**Files:**
- Modify: `crates/vox-app/src/lower_pane.rs`、`crates/vox-app/src/status.rs`、`crates/vox-app/src/vocal_editor.rs`、`crates/vox-app/src/app.rs`
- Modify (テスト): `crates/vox-app/src/app_tests.rs` (`mod pitch_centering;` を足す)、`crates/vox-app/src/app_tests/vocal_editor.rs`、`crates/vox-app/src/app_tests/autosave.rs`
- Create (テスト): `crates/vox-app/src/app_tests/pitch_centering.rs`

**Interfaces (Produces):**
- `UpperPaneHeight::planned(&self, column_height: f32) -> f32`: 列の高さが `column_height` のときに画面に出る上段の高さ。 元の高さが未決なら 4:6 で決まるはずの値。 何も書き換えない。 `resolve` と 4:6 の式を共有する
- `LowerRects::new(lower: Rect, graph_height: f32) -> LowerRects`: 今のフィールドに `notes: Rect` と `graph: Rect` (どちらも幅は `content` と同じ。 `graph` の高さは `graph_height` と中身の高さの小さい方。 残りが `notes`) を足す
- `status::StatusOutput { cancelled: Vec<JobId>, extra_rows_height: f32 }`: `status::show` の返り値
- `PitchAxis::center_on(&mut self, cents: Cents, centering_height: f64)`: `cents` を `centering_height` の中央に置き、`centering_height` で制限し、続けて `view_height` で制限する。 負と有限でない値は 0 (`set_view_height` と同じ扱い)
- `VocalEditorState::prepare(&mut self, target: Option<TrackId>, view_height: f64, centering_height: f64, note_count: usize, centers: impl FnOnce() -> Vec<Cents>)`

- [ ] **Step 1: 純粋な計算の失敗するテストを書く**

`lower_pane.rs`:
- `planned_uses_the_undecided_default_without_deciding`: 未決のとき `planned(1000.0) == 400.0`、`planned(240.0) == 120.0`、`planned(239.0) == 119.5`、`planned(0.0) == 0.0`。 どの呼び出しの後も `preferred() == None`
- `planned_follows_the_given_height`: 元の高さ 300 で `planned(421.0) == 300.0`、`planned(420.0) == 300.0`、`planned(419.0) == 299.0`、`planned(240.0) == 120.0`、`planned(239.0) == 119.5`。 `preferred() == Some(300.0)` のまま
- `lower_rects_split_the_content_into_notes_and_graph`: 上端 100、高さ 352.5 の下段で、欄 57 → `notes` の高さ 267.5・`graph` の高さ 57、欄 0 → 324.5・0。 中身 57 → 0・57、58 → 1・57、56 → 0・56。 下段の高さ 0 と 20 → 0・0。 `notes.bottom() == graph.top()`

`vocal_editor.rs`:
- `prepare_centers_in_the_centering_height`: 表示 380、合わせる高さ 400、C4 → `scroll_px() == 721.5`、`view_height() == 380.0`。 次に表示 400 で呼んでも 721.5
- `prepare_limits_with_the_centering_height_first`: 音符 2050 セント、表示 380、合わせる高さ 400 → `scroll_px() == 1272.0` (範囲 1672 − 400)。 表示を 400 にしても 1272.0。 対照の逆向き (表示 420、合わせる高さ 400) → 1252.0
- `prepare_ignores_the_centering_height_without_a_trigger`: 1 回合わせた後、合わせる高さだけを 400 → 300 に変えて呼んでも `scroll_px()` が変わらない
- `center_on_treats_an_invalid_height_as_zero`: 合わせる高さ −1・NaN・∞ は 0 と同じ (C4、表示 0 → 921.5)
- 拡大率 8 px (範囲 704): 合わせる高さ 703 / 704 / 705、音符 2050 → 1.0 / 0.0 / 0.0

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p vox-app lower_pane` と `cargo test -p vox-app vocal_editor::`
Expected: コンパイルエラー (`planned` がない、引数の数が違う)

- [ ] **Step 3: 上の Interfaces を実装し、`app.rs` をつなぐ**

`draw` で 1 行のときの列の下端を求めて `show_central` に渡し、`show_central` が 1 行のときの下段の矩形を、`show_lower_pane` が音符の領域の高さを求めて `show_vocal_editor` に渡す。 `show_lower_pane` の `graph_height`・`split_y` の計算は `LowerRects` の `notes`・`graph` に置き換える (実際の配置の値は変えない)

- [ ] **Step 4: 画面の失敗するテストを書く** (`pitch_centering.rs`)

共通の補助: `centered_y(fixture, cents)` = 縦軸の `cents_to_y`、`assert_centered(fixture, cents)` = 今の音符の領域の高さ ÷ 2 と 1/16 px 以内。 場面は `vocal_fixture` 系 (下段 352.5 px、上段の元の高さは決定済み)
- `p3_the_position_does_not_depend_on_the_status_rows_at_the_time`: 音符の中央値 6050 で、次のそれぞれのフレームで `request_recenter` し、落ち着いた後の `scroll_px` がすべて 1/16 px 以内で一致し、中央に来る。 (a) 名前の行だけ (b) 知らせの行がある (c) ジョブの行 (「キャンセル」つき) がある (d) 知らせの行が増えたその描画 (e) 減ったその描画 (f) 知らせが折り返す幅。 (d)(e) は `harness.step()` 1 回で合わせ、その描画の `lower` の高さが前の描画と同じ (配置がまだ前のまま) ことも確かめる。 知らせは保存されていた出力デバイスが見つからない文 (`app_tests/audio.rs` の `missing_device_fixture` の組み方)、ジョブは止めた解析か読み込みを使う
- `p5_a_notice_shifts_the_center_by_half_of_the_lost_height`: 知らせがある間に合わせると、中央値の y と音符の領域の中央の差が (1 行のときの高さ − 今の高さ) ÷ 2 (0 より大きいことも確かめる)。 知らせが消えると `scroll_px` は `1e-6` 以内で動かず、中央に来る
- `p7_the_loudness_graph_is_excluded_when_shown_and_counted_when_hidden`: 欄の表示・非表示のそれぞれで、知らせがある間に合わせ、消えた後に中央に来る

- [ ] **Step 5: 実装の前の版で失敗し、実装の後に通ることを確かめる**

Run: `cargo test -p vox-app pitch_centering`
Expected: `centering_height` の代わりに `view_height` を渡すと (b)(c)(d)(e)(f) と P5・P7 が失敗し、元に戻すと PASS (報告に両方の結果を書く)

- [ ] **Step 6: 既存のテストを直す** (直してよいのは次だけ)

- `vocal_editor.rs` の単体テスト: `prepare` の補助は、合わせる高さに表示の高さと同じ値を渡す。 `center_on` も同じ。 期待値は変えない
- `e11_opening_a_project_with_the_same_track_id_recenters_and_keeps_the_zoom`、`a8_recovering_keeps_the_pitch_zoom_and_the_curve_visibility_and_recenters_the_pitch_axis`: `set_preferred_upper_height(5000.0)` とそのコメントを外す。 比べる許容誤差が足りなければ 1/16 px にする
- `e11_a_new_project_keeps_the_zoom_and_the_curve_visibility`: コメントを「1 行のときの高さで合わせる」に直す。 期待値は同じ
- `removing_the_target_track_leaves_the_background_only_and_undo_brings_it_back`: 元に戻した後の期待値を `912.0 - height_before / 2.0` にし、2 つの完全一致を許容誤差 1/16 px の比較にする。 コメントも直す
- `vocal_fixture_without_analysis`: 置き直しは残し、理由のコメントを「共通の場面の下段の高さで合わせ直す」に直す

- [ ] **Step 7: 全体を確かめてコミットする**

Run: `cargo test --workspace`、`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`
Expected: 失敗 0、警告 0
Commit: `fix: ボーカル編集の縦位置を、ステータス表示が 1 行のときの高さで合わせる (#347)`

### Task 2: 残りの場面の検証と文書

**Files:**
- Modify (テスト): `crates/vox-app/src/app_tests/pitch_centering.rs`。 ほかの場面の補助が要るときは、各ファイルの補助を `pub(super)` にする
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces (Consumes):** Task 1 の口と、`pitch_centering.rs` の補助

実装は Task 1 で済んでいる。 テストが失敗したら、期待値を変えずに原因を直す。 直しが Task 1 の口に及ぶときは報告する。

- [ ] **Step 1: P1・P2 のテスト**

下段を固定しない配置で、次のそれぞれについて、落ち着いた後に中央に来る。 音符 0 個 (C4) と 1 個 (7200 セント) の両方で行う: 開く、最近使ったプロジェクトから開く、復旧、音声の読み込み (0 個だけ)、解析の完了 (推定器を通すジョブ)、トラック一覧の選択、削除と元に戻す。 新規と、唯一のトラックを削除した直後は、知らせが残るので、操作の前の (名前の行だけのときの) 音符の領域の高さ ÷ 2 に C4 がある

- [ ] **Step 2: P4 のテスト**

プロジェクト名の行が折り返す幅の前後: 名前が 1 行に収まるウィンドウの幅と、折り返す幅のそれぞれで、名前の長いプロジェクトを、名前の短いプロジェクトから開く。 落ち着くと中央に来る。 折り返す方では、ステータス表示の高さが収まる方より高いことも確かめる

- [ ] **Step 3: P6・P9 のテスト**

- P6: 合わせた描画から落ち着くまでの各描画と、その後に知らせ・ジョブの行を増減させた各描画で、`scroll_px` が `1e-6` 以内で変わらない。 縦に 2 段スクロールした後も同じ。 音域の下端の近く (音符 2050 セント。 合わせると下端の制限にかかる) では、行が増えても動かない。 実際の高さで音域の外が見える (合わせた後に下段を高くする) ときだけ、端に寄る
- P9: ウィンドウの高さ ±40 px、境界のドラッグ ±30 px、欄の出し入れ、半透明の音符のクリックで、制限にかからない位置では `scroll_px` が変わらない。 下端の制限にかかる位置では、`範囲の高さ − 音符の領域の高さ` に寄る

- [ ] **Step 4: P8 のテスト**

知らせの行がある間に合わせ、消えた後に中央に来る。 (a) 1 行のときの下段が 120 px と 121 px (元の高さを与える) (b) 1 行のときの列が 239 px と 240 px、実際の列が 239 px と 240 px のそれぞれで、元の高さが決まっている場合と未決の場合。 未決の場合は、最初から小さいウィンドウで起動する (`Fixture` の起動の大きさを変えられる口がなければ足す)。 合わせた描画の前後で `preferred_upper_height()` が変わらない (実際の列が 240 px 以上で初めて決まる場合を除く) (c) 音符の領域の高さが 0 になる大きさ、列の高さが 0 になる大きさで、合わせても異常終了せず、`scroll_px` が有限

- [ ] **Step 5: P10・P11 のテスト**

- P10: 「ミキサー」のタブの間に開き、ウィンドウの高さを変えてから戻すと、戻した時点の大きさで中央に来る。 戻す前は `scroll_px` が変わらない。 「ミキサー」の間に表示対象を 2 → 1 と戻しただけなら、戻しても `scroll_px` が変わらない
- P11: 新規・開く・復旧で `px_per_semitone` が変わらない。 拡大率 8 px で、1 行のときの音符の領域が 703 px と 705 px のそれぞれで、知らせがある間に合わせ、消えたときに `scroll_px` が動かない。 705 px では `cents_to_y(10850) == 0`

- [ ] **Step 6: 文書を直す**

- `docs/spec.md` の `## ボーカル編集`: feature doc の `### 文書` の内容を 1 項目で足す
- `docs/tech-spec.md` の `PitchAxis` の項目: 置き直しは、ステータス表示がプロジェクト名の行だけのときの音符の領域の高さの中央に行い、制限も先にその高さで、続けて実際の高さでかける。 高さの求め方 (`status::StatusOutput::extra_rows_height`、`UpperPaneHeight::planned`、`LowerRects`) を書く
- `docs/glossary.md` の「縦の表示位置の置き直し」の行: 高さを直す。 足した公開の名前 (`UpperPaneHeight::planned` など) に合う行があれば、そこに足す

- [ ] **Step 7: 全体を確かめてコミットする**

Run: `cargo test --workspace`、`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`
Expected: 失敗 0、警告 0
Commit: `test: 縦位置の合わせ方を各場面で確かめ、文書を直す (#347)`
