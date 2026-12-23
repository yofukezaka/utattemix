# 画面が時間マップを使う Implementation Plan (#244)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間の編集があるトラックで、ボーカル編集の画面の表示と操作を、聞こえる位置に合わせる。

**Architecture:** vox-model の `TimeMap` に、元音源時刻と出力時刻を互いに写す関数を足す。 vox-core に時間マップの置き場 `TimeMapStore` を 1 つ作り、再生の計画と `Session::time_map` が同じ `Arc` を使う。 vox-app は、開始位置補正と時間マップをまとめた `TrackTime` を描画と当たり判定に渡す。

**Tech Stack:** Rust、vox-model、vox-core、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f117-time-map-view.md`。 決めたことの理由は `docs/thoughts/2026-12-24-f117-time-map-view-rulings.md`

## Global Constraints

- 時間の編集がないトラックの描画・当たり判定・分割の位置・描いたカーブは、今と同じ値になる
- `timing.manual` を持たないデータの期待値は変えない。 変えないと通らないテストが見つかったら、直さずに `NEEDS_CONSULT` で止まる (例外は Task 3 に書いた 2 つのテストの場面の作り方だけ)
- `src` と違う `timing.manual` を持つデータの期待値は、位置が解決した後の位置になったことだけが理由なら、理由を報告に書いて求め直してよい
- 時間マップの規則と数値 (`resolve_time_map`、`TimeMapParams`) は変えない。 数値は `TimeMapParams::default()` だけを使う
- 上段の波形 (`timeline.rs`)、値を変える操作、再生の音、コマンド、保存形式は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 時間マップの区分の境は、規則から手で求めた値をコメントに書く
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- 音符が元音源時刻の順でないトラック: 時間マップは恒等になる。 音符と解決した結果の組み合わせがずれず、元の位置に出る (Task 3 の `placed_notes_pair_each_note_with_its_own_result`)
- 開始位置補正と時間の編集が両方あるトラックでの S と「カーブを描く」 (Task 4 の W7 のテストは、補正 24000 でも確かめる)
- 開始位置補正だけをドラッグする間: 時間マップを求め直さない (Task 2 の `w10_...` の中)
- 音源の外 (0 より前、終わりより後) の時刻: 1:1 で写り、panic しない (Task 1)
- 分割・結合・Undo の直後: その描画のうちに新しい音符の数の時間マップになる (Task 2 の `the_map_follows_split_and_undo`)

---

### Task 1: 時刻を写す関数

**Files:** Modify・Test: `crates/vox-model/src/time_map/mod.rs`、`proptests.rs`

**Interfaces (Produces):**
```rust
impl TimeMap {
    /// 元音源時刻 → 出力時刻 (どちらも端数つきのフレーム。 開始位置補正を足す前)。
    pub fn output_at(&self, source: f64) -> f64;
    /// 出力時刻 (開始位置補正を足す前) → 元音源時刻。
    pub fn source_at(&self, output: f64) -> f64;
}
```

規則:
- 時刻を含む区分 (始まりを含み終わりを含まない) を二分探索で引く。 区分の列はどちらの時刻でも隙間がなく、どの区分も両方の長さが 1 以上なので、答えは 1 つに決まる
- 1:1 の区分は、ずれを足す・引くだけにする (ずれが 0 なら、渡した値がビット単位でそのまま返る)。 ほかの区分は `始まり + (x − 始まり) × 相手の長さ ÷ 自分の長さ` (先に掛ける)
- 区分の列の外 (0 より前、N 以降、空の列、NaN) は、渡した値をそのまま返す

- [ ] **Step 1: 落ちるテストを書く** (`fixture.rs` の組み立てを使う。 名前は `w1_` で始める)
  - 1:1 (ずれ 0・正・負)、母音を伸ばす・縮める、間を縮める・延ばす、の各区分を含む場面で、境ちょうど・その 1 フレーム前と後・区分の中の点を、両向きとも literal で確かめる
  - 各音符の `src.start`・`src.end` を写した結果が、`ResolvedNote::span` の始まりと終わりに等しい (誤差なし)
  - 0、N ちょうど、−10.5、N + 10.5、空の列
  - 恒等の時間マップで、0.1 などの端数がビット単位でそのまま返る
  - `proptests.rs`: `random_scene` の場面で、[0, N] の整数の時刻と端数の時刻を写して戻すと差が 1e-6 以下。 `output_at` は単調に増える。 音符の端が解決した後の端に等しい
- [ ] **Step 2:** `cargo test -p vox-model time_map` で、関数がないため落ちることを見る
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** 同じコマンドで通ることを見る
- [ ] **Step 5: コミット** `feat: 元音源時刻と出力時刻を互いに写す関数を加える (#244)`

### Task 2: 時間マップを引く口

**Files:** Create: `crates/vox-core/src/time_map_store.rs`。 Modify: `segment_planner.rs`、`playback.rs`、`session.rs`、`lib.rs`、`timed_playback_tests.rs`。 Test: `time_map_store.rs` か `session` のテストの置き場所

**Interfaces (Produces):**
```rust
/// トラックごとに、最後に求めた時間マップを 1 つ持つ。 再生の計画と画面が共有する。
#[derive(Default)]
pub(crate) struct TimeMapStore { /* RefCell<HashMap<TrackId, TimeMapMemo>> */ }
impl TimeMapStore {
    pub(crate) fn get(&self, track: TrackId, source: SourceHash, analysis: &VocalAnalysis,
        frames: Option<&AnalysisFrames>, source_len: FrameCount, sample_rate: u32) -> Arc<TimeMap>;
    /// `tracks` にないトラックの結果を捨てる。
    pub(crate) fn retain(&self, tracks: &[Track]);
}
impl Session {
    /// 今の版 (`document`。 トランザクションの間は仮の版) のトラック `track` の時間マップ。 トラック、解析結果、音源の登録の
    /// どれかがなければ `None`。 解析のフレームの値がなければ恒等の時間マップ。
    pub fn time_map(&self, track: TrackId) -> Option<Arc<TimeMap>>;
}
```

決めたこと:
- `segment_planner.rs` の `TimeMapMemo` と `time_map_memo` をここへ移す。 覚える入力に、音源のハッシュ・長さ・サンプルレートも足す (今のコメントの「前提」がいらなくなる)。 フレーズの `Arc` がすべて前と同じなら、音符の値を比べずに使い回す。 そうでなければ今と同じく音符の (識別子、`src`、`timing`) を比べる
- `Session` が `TimeMapStore` を持ち、`RenderInputs` に `time_maps: &TimeMapStore` を足す。 `plan_track` はここから引く。 `TrackColumn::time_map` と、テスト用の `planned_time_map` はなくし、テストは `Session::time_map` を使う
- `retain` は `Playback::rebuild` の終わりで新しい版のトラックを渡して呼ぶ
- vox-app が使う `TimeMap`・`ResolvedNote`・`OutputSpan` などを vox-core から再公開する (足りないものだけ)

- [ ] **Step 1: 落ちるテストを書く**
  - `w8_the_session_map_is_identity_without_frames`: フレームの値がなく `timing.manual` があるトラックで `has_time_edit()` が偽、音符の `span` が `src` と同じ
  - `w8_a_transaction_uses_the_draft_map`: トランザクションの更新で仮の版に手の値を入れると、`time_map` の音符の `span` がその値になり、破棄すると戻る。 手の値を変えるコマンドはまだないので、手の値を持つ解析結果を入れる今のコマンドかテスト用の口を使う
  - `w10_the_map_is_shared_until_notes_or_frames_change`: 続けて引く、音高のコマンド、開始位置補正のコマンド、画面と再生の計画のどちらが先でも `Arc::ptr_eq`。 `timing` か解析のフレームの値が変わると別の `Arc`
  - `the_map_follows_split_and_undo`: 分割の直後に `notes().len()` が 1 増え、Undo で戻る
  - トラックの削除で置き場から外れる。 ないトラック・解析結果のないトラックは `None`
- [ ] **Step 2:** 落ちることを見る。 **Step 3:** 実装する
- [ ] **Step 4:** `cargo test -p vox-core` が通る。 f116 のテスト (`timed_playback_tests.rs`・`timed_switch_tests.rs`) の期待値は変えない
- [ ] **Step 5: コミット** `feat: 時間マップを Session から引けるようにし、再生の計画と共有する (#244)`

### Task 3: 表示と当たり判定を、聞こえる位置に合わせる

**Files:** Create: `crates/vox-app/src/track_time.rs`。 Modify: `main.rs` か `lib.rs` (モジュールの宣言)、`vocal_editor_view.rs`、`app.rs`、`correction_result.rs` は触らない。 Test: `track_time.rs`、`vocal_editor_view.rs`、Create `app_tests/time_map_view.rs`

**Interfaces (Produces):**
```rust
/// トラックの時刻と画面の秒の対応: 開始位置補正 (`TrackTimebase`) と時間マップをまとめたもの。
#[derive(Clone)]
pub struct TrackTime { timebase: TrackTimebase, map: Arc<TimeMap> }
impl TrackTime {
    pub fn new(timebase: TrackTimebase, map: Arc<TimeMap>) -> TrackTime;
    /// 元音源時刻の、画面の秒 (開始位置補正を含む)。
    pub fn seconds_at_source(&self, frame: SourceFrame) -> Seconds;
    /// 解決した後の範囲の、画面の秒の始まりと終わり。
    pub fn span_seconds(&self, span: OutputSpan) -> (Seconds, Seconds);
    /// 画面の秒の元音源時刻 (端数つき。 音源の外の値もそのまま)。
    pub fn source_position_at(&self, seconds: Seconds) -> f64;
    /// `analysis` の音符と、解決した結果の組 (音符の順)。
    pub fn placed_notes<'a>(&'a self, analysis: &'a VocalAnalysis)
        -> impl Iterator<Item = (&'a Note, &'a ResolvedNote)>;
}
/// `VoxApp` の、トラックの `TrackTime`。 音源の登録か解析結果がなければ `None`。
fn track_time(&self, track: &Track) -> Option<TrackTime>;
```

決めたこと:
- `AnalysisView` と `OverlayTrack` の `timebase` を `time: TrackTime` に替える。 描画の関数は `&TrackTime` を受け取る
- `note_body_rect(geometry, time: &TrackTime, note, span: OutputSpan)`。 `span` は `ResolvedNote::span`。 `timing` は vox-app の位置の計算で読まない
- `placed_notes` は、`analysis` の音符の列と `TimeMap::notes` を先頭から組にする (`TimeMap::note` は線形の探索なので、音符ごとに呼ばない)。 識別子が合わない組は、音符の `src` の位置に置くのでなく、起こらないこととして `debug_assert` で確かめる
- 呼び出し元の 4 か所 (`show_vocal_editor`、`overlay_tracks`、`show_hover_text`、`note_body_rects`) は、`track_time` で作る。 `show_hover_text` は `AnalysisView` と同じ `TrackTime` を使う
- `seconds_at_source` は (`output_at` の値 + 開始位置補正) ÷ サンプルレート。 時間の編集がないとき、今の `TrackTimebase::seconds_at_source` とビット単位で同じになる
- 見えているフレームの範囲 (`frames_in_x_range`) は、両端の x を秒にし、`source_position_at` で写してホップで割る。 前後 1 つの余分は今のまま。 写しは単調なので、範囲の外のフレームは画面の外にある
- カーブの間引き (`thin_curve`)、グラフの 1 px の列のまとめ、無声区間の帯のまとめは、写した後の x に対して今の規則をそのまま使う。 縮んだ所は 1 px に入るフレームが増え、延びた所は 1 フレームの幅が広がる
- 場面の作り方だけを変えてよいテスト: `app_tests/vocal_editor.rs` の `notes_outside_the_view_are_not_painted_and_the_edges_are_cut_at_the_area` と `app_tests/manual_line.rs` の `m6_the_line_is_clipped_to_the_note_area_at_the_left_and_right_edges`。 どちらも `timing.base` が負で `src` と食い違う、実際には作られない音符を使う。 トラックの開始位置補正を負にし、ほかの音符をその分だけ後ろに置いて、同じ画面の位置にする。 期待値の literal は変えない。 `vocal_editor_view.rs` の単体テストの `note_at` は、`src` を `start..start + len` にしてよい
- f117 の `### 以前の feature からの意図した変更` の 2 つのテストは、渡した `span` の位置になることを確かめる形に直す

- [ ] **Step 1: 落ちるテストを書く** (`app_tests/time_map_view.rs`。 48000 Hz、100 px/秒。 フレームの値は、区別と音量をテストごとに決める)
  - W3: 音符を +4800 (10 px) 動かすと、本体が 10 px 右に出る。 くっついた後ろの音符があるときは、伸び縮みした隣の音符も解決した後の位置に出る。 限界で値のとおりにならない音符は、値の位置でなく解決した位置に出る。 選択のクリック・右クリック・ホバーが、左端と右端の内側で当たり、外で外れる
  - W4: 動かした音符のカーブ・グラフ・無声区間の帯が同じだけ動く。 長さを変えた音符で、出だしは 1:1、母音と間は比例した位置に出る。 区分の境のフレームの x を literal で確かめる
  - W5: 半透明の音符が、自身の手の値と開始位置補正 24000 で出て、クリックで当たる。 表示対象の時間の編集は効かない
  - W6: 拡大して、伸ばした母音の中だけ、縮めた間の中だけが見えるとき、カーブとグラフが左端から右端まで続く
  - W8: フレームの値がないトラックは、手の値があっても元の位置に出る。 トランザクションの間は仮の版の位置に出る
  - `placed_notes_pair_each_note_with_its_own_result` (`track_time.rs`): 音符が時刻の順でない解析結果でも、組の識別子が同じ
  - W2: 今の描画のテストが、期待値を変えずに通る。 加えて `track_time.rs` で、恒等の時間マップの `seconds_at_source` が `TrackTimebase` の結果とビット単位で同じ literal になる (補正 0・正・負)
- [ ] **Step 2:** 落ちることを見る。 **Step 3:** 実装する
- [ ] **Step 4:** `cargo test -p vox-app` が通る
- [ ] **Step 5: コミット** `feat: ボーカル編集の表示を、時間の編集を反映した位置に描く (#244)`

### Task 4: 画面の位置から写す操作と、ホバーの文

**Files:** Modify: `track_time.rs`、`app/note_ops.rs`、`app/input.rs`、`app.rs`、`correction_result.rs`。 Test: `app_tests/time_map_view.rs`、`correction_result.rs`

**Interfaces:**
- Consumes: `TrackTime`、`VoxApp::track_time`
- Produces:
  - `TrackTime::source_frame_at(&self, seconds: Seconds) -> Option<SourceFrame>`: 今と同じく `frame_at` で出力時刻の整数のフレームに丸めて補正を引き、`source_at` で写し、最も近い整数に丸める。 0 より前は `None`。 時間の編集がないとき、今の `source_frame(frame_at(..))` と同じ値になる
  - `CurveDrawNotes::timebase` を `time: TrackTime` に替える
  - `correction_result::hover_text(note, applied, stretch_warning: bool)`: 真なら、今の文の後に改行と「伸び縮みが大きいため、不自然に聞こえることがあります。」を足す。 渡す値は `ResolvedNote::stretch` の `out_of_range` (`None` は偽)

決めたこと: 2 行のホバーの文は、1 つの文字列のまま左揃えで描く (`layout_no_wrap` は改行で行を分ける)。 背景の大きさと端での置き直し (`hover_text_origin`) は、2 行の大きさに今の規則を使う。

- [ ] **Step 1: 落ちるテストを書く**
  - W7: 時間の編集があるトラック (補正 0 と 24000) で、S・「ここで分割」が、伸ばした母音の中と区分の境で、literal の元音源時刻 (ホップの倍数) に当たる。 「カーブを描く」で描いた区間の始まりと終わりが、見えている位置の元音源時刻になる
  - W9: `ratio` が下限 0.5 ちょうど・上限 2.0 ちょうどになる長さでは 2 行目が出ず、出力を 1 フレームだけ外すと出る。 伸ばせない音符 (母音の伸ばし部分がない) には出ない。 隣を動かして縮んだ、手の値のない音符にも出る。 ボタンを押している間は出ない
  - ウィンドウの右下の端で、2 行の文の背景がウィンドウの中に収まる
- [ ] **Step 2:** 落ちることを見る。 **Step 3:** 実装する
- [ ] **Step 4:** `cargo test -p vox-app` が通る。 分割とカーブを描く今のテストの期待値は変えない
- [ ] **Step 5: コミット** `feat: 分割とカーブの操作を見えている位置に合わせ、伸び縮みの大きさを知らせる (#244)`

### Task 5: 文書

**Files:** Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] f117 の `### 文書` に挙げた箇所を、すべて実装に合わせて直す。 `docs/glossary.md` に `TimeMap::output_at`・`source_at`、`TimeMapStore`、`Session::time_map`、`TrackTime` を加える
- [ ] `grep -nE "note_body_rect|planned_time_map|OverlayTrack|TrackTimebase|有効なタイミング|1 行の文" docs/*.md` の各行が、実装と合うことを確かめる
- [ ] **コミット** `docs: 画面が時間マップを使うことを記す (#244)`

## `## 実装計画で決めること` への答え

| 項目 | 答え |
| --- | --- |
| 名前と、時間マップを持つ場所 | `output_at`・`source_at`、`Session::time_map`、`TimeMapStore` (Task 1・2) |
| 描画の関数へ渡す形 | `TrackTime` (Task 3) |
| 見えているフレームの範囲と余分 | 両端を逆に写し、前後 1 フレーム (Task 3) |
| 間引きと列のまとめ方 | 写した後の x に今の規則 (Task 3) |
| 2 行のホバーの文の配置 | 1 つの文字列を左揃え、今の置き直しの規則 (Task 4) |
| 作り直していないことの数え方 | `Arc::ptr_eq` (Task 2 の W10) |
| 具体値とテストの置き場所 | 各 Task の Step 1 |
