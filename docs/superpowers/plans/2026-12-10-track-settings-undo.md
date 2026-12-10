# トラックの設定・開始位置補正・Undo/Redo 実装計画 (Issue #7 / f005)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** トラックの設定 (名前・音量・パン・フェード・ミュート・ソロ・表示・開始位置補正) をインスペクターとレーンのドラッグで変え、トラックを削除でき、ドキュメントを変えるすべての操作を Undo/Redo でき、編集を再生中に反映する。

**Architecture:** vox-model の `Track` に設定を持たせる。 vox-core の `Command` を増やし、適用は「変わらなければ `None`」を返す純粋な関数にする (範囲の端への切り詰め、NaN・無いトラック・登録簿に無いソースの拒否を含む)。 vox-core に版のスタック `History` とトランザクションを置き、`Session` が「コマンドの適用・Undo・Redo・トランザクションの update」のたびに `Playback` へドキュメントの変化を渡す。 `Playback` は再生用スナップショットを作り直し、開始位置補正かフェードが変わったトラックと、戻ってきたトラックにだけ新しい入力の版番号を振る。 vox-engine の `TrackPlayback` は設定から求めた係数を持ち、ミキサーは開始位置補正とフェードをリサンプルの前に、音量・パン・ミュート・ソロをリサンプルの後に当てる。 vox-app はインスペクター、トラックの選択、「編集」メニュー、レーンのドラッグを描く。

**Tech Stack:** Rust 1.100.1、eframe/egui/egui_kittest 0.38、proptest (新規。 版は `cargo add` 時点の最新、ADR を書く)

**Spec:** [docs/superpowers/specs/2026-12-09-f005-track-settings-undo.md](../specs/2026-12-09-f005-track-settings-undo.md) (以下 feature doc)。 Issue: https://github.com/yofukezaka/utattemix/issues/7

## Global Constraints

- 期待値の literal な値・入力は feature doc の `## テスト` の各 ID の行が正本。 テスト関数名は ID を小文字にした接頭辞で始める (`g5_`、`o5_`、`h3_`、`p10_`、`u11_`)。 期待値を本番コードの関数で計算しない。 境界は両側で確かめる。 「番号付きの信号」、無音の `0.0` と `-0.0` を等しく扱う規則、画面の文を期待値に含む行は vox-app のテストにする規則は feature doc の `## テスト` の前文のとおり
- ワークスペース内の依存は f004 のとおり (vox-engine と vox-render は互いに依存しない。 vox-app は vox-core だけ)。 vox-app が使う型は vox-core から再公開する
- 設定の範囲・既定値・範囲外の扱いは feature doc の `### トラックの設定` の表。 音量とパンは `f64`、フェードは `u64` (0〜トラックのフレーム数)、開始位置補正は `i64` (±3600 秒 × ソースのサンプルレート)。 -0.0 は適用時に 0.0 にする
- 「四捨五入」は 0.5 を 0 から遠い方へ (f004 の `### 時刻の単位`)。 ミリ秒 → サンプル数は ミリ秒 × サンプルレート ÷ 1000 を `f64` で求めて範囲の端に切り詰めてから整数にする (vox-app)。 vox-core に有限でない値を渡さない
- 再生用スナップショットの係数は UI スレッドで求め、オーディオコールバックはメモリの確保・解放・ロックをしない (assert_no_alloc で確かめる。 f004 の Rig の仕組みを使う)
- リサンプラーの作り直しは、開始位置補正かフェードの変更と、f004 の定める場合 (レートの変更・シーク・ループの折り返し・ドキュメントの差し替え) だけ。 入力の版番号はセッションに 1 つのカウンターを 1 増やした値 (f004 の `### リサンプル`)
- UI の文言は feature doc のとおり (`トラックを選んでください`、「名前」「音量」「パン」「フェードイン」「フェードアウト」「ミュート」「ソロ」「表示」「開始位置」、「編集」>「トラックを削除」「元に戻す」(Ctrl+Z)「やり直す」(Ctrl+Y)、「表示」>「インスペクター」)。 文は vox-app が持つ
- 依存を足したら ADR (proptest)。 開始位置補正の持ち方の ADR は `docs/adr/NNNN-track-offset.md` (`- 対象クレート: なし`)。 ADR に個人の絶対パスを書かない (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\...`)
- 音声ファイルをリポジトリに追加しない。 待ちは上限付き (f004 の最終レビューの教訓。 テストの待ちに上限を付け、正しさのために sleep しない)
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## Review Focus

1. トランザクションの最中に読み込みが完了する・Undo を押す・ウィンドウを閉じる (H12、feature doc `### Undo/Redo` の最中の規則) — Task 2 と Task 5
2. 再生中に削除・Undo でトラックが消えて戻る: リサンプラーと予備がそろうまで採用しない f004 の仕組みと、戻ったトラックへの新しい入力の版番号 (P3、P10) — Task 4
3. 負の開始位置補正で、トラックの頭が出力時刻 0 より前に出る・トラック全体が 0 より前に出る (O4、O6、O9) — Task 3 と Task 6
4. 入力欄の確定の経路 (Enter・フォーカスを外す・別の行のクリック・メニュー) と、変わっていない文字列を確定しない規則 (H9、H14、H16) — Task 5
5. 数として読めない・桁の多い・全角の入力 (H11、H15) — Task 5

## 実装計画で決めること

feature doc と Issue に `## 実装計画で決めること` はない。 次は本計画で決めた。

- コマンドの適用は `Command::apply_to(&self, doc: &Document, registry: &SourceRegistry) -> Option<Document>`。 フェードの上限 (トラックのフレーム数) と開始位置補正の上限 (サンプルレート) は登録簿から読む。 登録簿にないソースのトラックに対するフェードと開始位置補正の変更は、上限が分からないため変えない (`None`)。 名前・音量・パン・ミュート・ソロ・表示は登録簿を見ない (Task 1 で訂正。 docs/thoughts/2026-12-10-f005-plan-calls.md の 1)
- 「ドキュメントが等しい」は `Document: PartialEq` (トラックの並び・識別子・設定・`next_track_id`)
- `History` は `Vec<Arc<Document>>` と現在の位置。 トランザクションは `Session` が持ち、仮の版は `History` に入れない
- proptest は vox-core の dev-dependencies だけに加える

---

### Task 1: トラックの設定とコマンド (vox-model、vox-core)

**Files:**
- Modify: `crates/vox-model/src/track.rs`、`crates/vox-model/src/document.rs`、`crates/vox-core/src/command.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Produces:
  - `Track` に `pub volume_db: f64, pub pan: f64, pub fade_in: u64, pub fade_out: u64, pub mute: bool, pub solo: bool, pub visible: bool, pub offset: i64` (既定値は feature doc の表)。 `Track`・`Document` は `PartialEq`
  - `Document::with_track_removed(&self, id: TrackId) -> Option<Document>`、`Document::with_track_replaced(&self, track: Track) -> Option<Document>` (同じ識別子の位置に置く。 無ければ `None`)
  - `Command` に `RemoveTrack { track }`、`SetName { track, name: String }`、`SetVolume { track, db: f64 }`、`SetPan { track, pan: f64 }`、`SetFadeIn { track, samples: i64 }`、`SetFadeOut { track, samples: i64 }`、`SetMute { track, on: bool }`、`SetSolo { track, on: bool }`、`SetVisible { track, visible: bool }`、`SetOffset { track, samples: i64 }` (`track: TrackId`)。 `Command` は `PartialEq` だけ (`Eq` を外す)
  - `Command::apply_to(&self, doc: &Document, registry: &SourceRegistry) -> Option<Document>` — 変わらなければ `None`
  - 範囲の定数: `VOLUME_DB_MIN = -60.0`、`VOLUME_DB_MAX = 6.0`、`PAN_MIN = -1.0`、`PAN_MAX = 1.0`、`OFFSET_LIMIT_SECONDS = 3600`

- [ ] **Step 1: テストを書く** — G2、G4、H17、H13 (a)(b)(c) のコマンドの部分、H11 の vox-core に直接渡す部分 (音量 NaN、パン無限大)、名前の空文字列、-0.0 を 0.0 にする (H15 (o) のコマンドの部分: 0.0 のトラックに -0.0 を設定すると `None`)、同じ値の設定は `None`、`AddTrack` で登録簿にないハッシュは `None`
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace`、clippy)。 既存の `Session::apply` と読み込みの完了は `apply_to` の新しい形に合わせる (`None` なら版を変えない)
- [ ] **Step 5: Commit** — `feat: トラックの設定と設定を変えるコマンドを追加する`

### Task 2: 編集履歴とトランザクション (vox-core) と proptest の ADR

**Files:**
- Create: `crates/vox-core/src/history.rs`、`crates/vox-core/src/history_tests.rs`、`docs/adr/NNNN-core-proptest.md`
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/Cargo.toml` (dev-dependencies に proptest)、`Cargo.lock`

**Interfaces:**
- Consumes: Task 1 の `Command::apply_to`
- Produces (`Session` の公開 API):
  - `apply(&mut self, cmd: Command) -> bool` (変えたら `true`。 トランザクションの最中の `AddTrack` は保留して `false`)
  - `undo(&mut self) -> bool`、`redo(&mut self) -> bool` (トランザクションの最中は何もしない)、`can_undo()`、`can_redo()`、`history_len() -> usize` (feature doc の「履歴の件数」)
  - `begin_transaction(&mut self, track: TrackId) -> bool`、`update_transaction(&mut self, cmd: Command)` (対象トラックへのコマンドだけ。 仮の版を作る)、`commit_transaction(&mut self) -> bool` (始めたときと同じなら積まない。 その後、保留した追加を完了順に適用する)、`in_transaction() -> bool`
  - `document()` は表示と再生に使う版 (最中は仮の版)。 `committed_document() -> &Arc<Document>` は最後に commit した版 (f006・f007 が使う)
  - `discard_transaction(&mut self)` (保留した追加も捨てる。 f006 の差し替えが使う)
- [ ] **Step 1: テストを書く** — H1 (11 種類)、H2、H3 (proptest。 生成の範囲は feature doc の H3 の行)、H7、H13 (d)〜(g)、H12 の vox-core の部分 (最中の Undo・Redo は何もしない、最中に完了した読み込みは commit の後に完了順に適用し、履歴は commit → 追加の順)、`committed_document` が仮の版を含まないこと、commit の値が始めたときと同じなら積まないこと
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN**。 proptest の ADR (`docs/adr/README.md` のテンプレート)。 `cargo deny check licenses` と `pwsh scripts/check-adr.ps1` (`True`)
- [ ] **Step 5: Commit** — `feat: 編集履歴とトランザクションを追加する`

### Task 3: ミキサーへの設定の反映 (vox-engine)

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs`、`crates/vox-engine/src/mixer.rs`、`crates/vox-engine/src/resample.rs` (リサンプラーへの入力の読み出し)、`crates/vox-engine/src/engine.rs`

**Interfaces:**
- Produces:
  - `pub struct TrackMix { pub left_gain: f32, pub right_gain: f32, pub fade_in: u64, pub fade_out: u64, pub offset: i64 }` と `TrackMix::new(volume_db: f64, pan: f64, audible: bool, fade_in: u64, fade_out: u64, offset: i64) -> TrackMix`。 係数は `f64` で求めて `f32` にする: 音量 10^(volume_db ÷ 20) (0.0 dB は 1.0)、パンの左 min(1.0, 1.0 − pan)・右 min(1.0, 1.0 + pan)、`audible` が偽なら両方 0.0。 `TrackMix::UNITY` (既定の設定。 f004 と同じ出力)
  - `TrackPlayback` に `pub mix: TrackMix`
  - `PlaybackSnapshot::audible_flags` は作らない。 ミュート・ソロから `audible` を決めるのは vox-core (Task 4) の `audible(tracks)` で、規則は feature doc の `### ミキサーへの反映`
  - `TrackPlayback::end_frame` は (フレーム数 + offset) を 0 で下に切ってから出力のレートに換算する。 `project_end` も同じ
- 開始位置補正とフェードはトラックのサンプルレートのサンプル番号 i (= 出力時刻のトラックのサンプル − offset) に当て、リサンプラーにはその値を入れる。 i < 0 と i ≥ フレーム数は 0.0。 フェードの係数は feature doc の式 (i ÷ N、(L − 1 − i) ÷ M、両方に当たれば積)。 モノラルは左右に同じ値を出してから左右の係数を掛け、ステレオは左右を混ぜない
- [ ] **Step 1: テストを書く** — G1、G3、G5 (フェードの部分)、G7 (エンジンに渡す `audible` と係数で。 (f) の非表示は係数を変えない)、O4、O7、O6 のプロジェクトの長さの部分 (`project_end` で +48000 は 96000、-96000 は 0)、既定の `TrackMix::UNITY` で f004 のテストがすべて通ること。 係数を変えたスナップショットの差し替えでコールバックが確保しないこと (Rig の確保の検査)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace`、clippy)
- [ ] **Step 5: Commit** — `feat: ミキサーに音量・パン・フェード・ミュート・ソロ・開始位置補正を反映する`

### Task 4: 再生中の編集の反映 (vox-core) と開始位置補正の ADR

**Files:**
- Modify: `crates/vox-core/src/playback.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/playback_tests.rs`
- Create: `docs/adr/NNNN-track-offset.md` (`- 対象クレート: なし`。 feature doc の `### ADR` の内容)

**Interfaces:**
- Consumes: Task 2 の `Session` の版の変化、Task 3 の `TrackMix`
- Produces:
  - `Playback::track_added` を `Playback::document_changed(&mut self, old: &Document, new: &Document, registry: &SourceRegistry)` に置き換える。 新しい版のトラックの並びでスナップショットを作り直し、`audible` をミュート・ソロから決め、トラックごとに `TrackMix::new(..)` を入れる。 入力の版番号: (1) `old` に無いトラック (追加と、Undo/Redo で戻るトラック) と (2) `offset`・`fade_in`・`fade_out` のどれかが変わったトラックはカウンターを 1 増やした値、それ以外は前の値のまま。 歌ってみたボーカルのレートの見直し (f004) も同じ経路で行う
  - `Session` は `apply`・`undo`・`redo`・`update_transaction`・`commit_transaction`・`discard_transaction`・読み込みの完了の後で、版が変わったときだけ `document_changed` を呼ぶ
  - `Session::project_seconds(&self) -> f64` — 各トラックの (フレーム数 + offset) ÷ サンプルレートの最大値、0 未満は 0 (vox-app のプロジェクトの長さはこれを使う)
- [ ] **Step 1: テストを書く** — P1、P3 (assert_no_alloc)、P4、P5、P6 (トランザクションの update)、P7、P8、P9、P10、G7 (a)〜(f) を vox-core のコマンドで、O6 の `project_seconds` (2.0 と 0.0)、入力の版番号の規則 (名前・音量・パン・ミュート・ソロ・表示の変更と、ほかのトラックの削除では変わらない。 offset・フェードの変更と Undo で戻るトラックでは新しい値)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を複数回)。 ADR を書き、K2 (`1`) を確かめる
- [ ] **Step 5: Commit** — `feat: 編集とUndo/Redoを再生中に反映する`

### Task 5: インスペクター・トラックの選択・「編集」メニュー (vox-app) と用語集

**Files:**
- Create: `crates/vox-app/src/inspector.rs`、`crates/vox-app/src/number_input.rs`、`crates/vox-app/src/app_tests/inspector.rs`
- Modify: `crates/vox-app/src/app.rs`、`crates/vox-app/src/track_list.rs`、`crates/vox-app/src/panels.rs` (右のパネル)、`crates/vox-app/src/messages.rs`、`docs/glossary.md` (feature doc の `### 用語` の 8 行)

**Interfaces:**
- Consumes: Task 2 の `Session` の公開 API
- Produces:
  - `number_input::parse_number(text: &str) -> Option<f64>` (feature doc の 2 つの正規表現。 前後の半角の空白とタブを除く。 依存を足さず手で書く)、`round_half_away(x: f64) -> f64`、`format_pan(pan: f64) -> String`、`format_volume(db: f64) -> String`、`format_millis(samples: i64, rate: u32) -> String` (小数点以下 3 桁)、`millis_to_samples_clamped(ms: f64, rate: u32, min: i64, max: i64) -> i64` (`f64` のまま切り詰めてから整数に)
  - `VoxApp` の UI 状態に `selected_track: Option<TrackId>`、`inspector: PanelToggle` (既定は表示)、幅 `ResizableWidth` (既定 280、200〜480)。 テストから読む: `selected_track()`、`track_row_highlighted(id) -> bool`、`volume_slider_range() -> (f32, f32)`、`pan_slider_range() -> (f32, f32)` (値が動く範囲の左端と右端の x)
  - 入力欄はフォーカスを得たときの表示の文字列と、その時に選んでいたトラックを覚え、Enter・フォーカスを外す・別の行のクリック・メニューの操作で確定する。 文字列が変わっていなければコマンドにしない。 読めなければ表示を戻す。 欄にフォーカスがあるときの Ctrl+Z・Ctrl+Y は egui の入力欄に任せ、ドキュメントの Undo/Redo をしない
  - 選んでいるトラックが版から消えたら (削除・Undo/Redo) 選択を外す。 ウィンドウを閉じる操作を受けたら、未確定の入力を確定し、トランザクションを commit してから閉じる
  - スライダーは自前で描く (横向き、x に線形、クリックは 1 コマンド、ドラッグは Task 2 のトランザクション、キー操作で値を変えない)
- [ ] **Step 1: テストを書く** — U1、U2、U3、U4、U5、U6、U8、U9、U10、U11、G6、O1、O2、O3、H4、H5、H6、H8、H9、H10、H11、H12 (画面の部分)、H14、H15、H16、f003 の U10 の再実行。 純粋な関数 (`parse_number` など) は単体テストも書く (境界の両側)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を複数回、clippy)
- [ ] **Step 5: Commit** — `feat: インスペクターとトラックの選択と編集メニューを追加する`

### Task 6: レーンのドラッグ・表示・非表示・表示範囲の制限 (vox-app)

**Files:**
- Modify: `crates/vox-app/src/timeline.rs`、`crates/vox-app/src/interaction.rs`、`crates/vox-app/src/app.rs` (`project_len_sec` を `Session::project_seconds` に)、`crates/vox-app/src/app_tests/inspector.rs` か新しいテストファイル

**Interfaces:**
- Consumes: Task 2 のトランザクション、Task 4 の `project_seconds`
- Produces:
  - レーンを押して水平に 4 px 以上動いたらドラッグ (f003 の規則) とし、`begin_transaction` → 動くたびに `update_transaction(SetOffset { samples: 始めたときの offset + round_half_away(Δx ÷ 拡大率 × サンプルレート) })` → 離したら `commit_transaction`。 Δx は切り詰めない。 再生位置を変えない。 レーンのない領域のドラッグは何もしない
  - 波形はサンプル k を出力時刻 (k + offset) ÷ サンプルレート に描く。 非表示のトラックは波形だけ描かない (段は残す)。 トラック一覧の名前を薄く
  - 版が変わってプロジェクトの長さやトラック数が変わったら、f003 の表示開始時刻の制限と縦スクロール量の制限をかける。 長さ 0 で「全体を表示」は何もしない
- [ ] **Step 1: テストを書く** — O5 (a)〜(g)、O6 の x (100.0)、O8、O9、U7、U12、P2
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を複数回、clippy)。 アプリを起動して終了しないことを確かめる
- [ ] **Step 5: Commit** — `feat: レーンのドラッグで開始位置補正を変え、表示・非表示と表示範囲の制限を加える`
