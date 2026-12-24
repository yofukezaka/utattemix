# 開始位置と長さを変える操作の計画とコマンド Implementation Plan (#246)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符の開始位置と長さを変える操作の、書く値・動かせる範囲・止まった理由を求める計画と、値を書く・消す 3 つのコマンドを作る。 画面からはまだ使わない。

**Architecture:** vox-model の位置の解決 (`resolve.rs`) を、音符の値だけを差し替えて何度も解ける形にし、値が δ に比例して動くときに「同じ式のまま進める幅」も返せるようにする。 vox-core の `timing_plan.rs` は、その幅ごとに条件を調べて、0 を含む途切れない範囲を過不足なく求める。 コマンドは、計画が決めた値を書くだけにする。

**Tech Stack:** Rust、vox-model、vox-core (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f119-timing-edit-plan.md` と、正本の `docs/superpowers/specs/2026-12-22-phase3-timing-edit-design.md` (`### 操作の共通の決まり: 書く値`、`### 操作の共通の決まり: 動かせる範囲`、`### 理由の文の一覧`)。 決めたことの理由は `docs/thoughts/2026-12-24-f119-timing-plan-rulings.md`

## Global Constraints

- 時間マップの規則と数値は変えない。 `resolve_time_map` の結果は、どの入力でも今と同じ。 数値は `TimeMapParams::default()` だけを使う
- 限界と位置を、時間マップと別の式で計算しない。 位置はいつも同じ解決の関数から得る
- `timing.manual` に入れるのは希望の値だけ。 時間マップが動かしただけの隣の音符には書かない
- δ は音源のレートのフレーム数。 収めた δ が 0 なら、コマンドを返さない
- 同じ入力から同じ結果を返す。 途中の版に依存しない。 どの値の `manual` でも panic も overflow もしない
- 保存形式の版、再生の音、画面は変えない。 理由の文 (日本語) は vox-core に置かない
- テストの期待値は literal か、独立に書いた素朴な計算 (`resolve_time_map` を δ ごとに呼ぶ) で作る
- 仕様の表に当てはまらない配置が見つかったら、直さずに `NEEDS_CONSULT` で止まる
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- 許す範囲の途中に、条件を満たさない δ がある: 範囲はその手前で終わる。 二分探索のように飛び越えない (Task 3 の `p4_...`)
- 数百の音符を選んだドラッグの始まりと、3000 音符すべてに手の値がある曲: 止まって感じない (Task 1 と Task 5 の計測)
- 押し当てて縮んだ音符を、2 回目の操作で戻す: 書いた長さに戻る (Task 3 の `p6_...`)
- 音源の長さや i64 の端に近い望みの δ、壊れた巨大な `manual`: 範囲に収まり、panic しない (Task 3)
- 選んだ音符の一覧に同じ識別子が重なる、順が元音源時刻の順でない: 結果は同じ (Task 3)

---

### Task 1: 位置の解決を、値を差し替えて何度も解ける形にする

**Files:** Modify・Test: `crates/vox-model/src/time_map/resolve.rs`、`mod.rs`、`proptests.rs`、`crates/vox-model/src/lib.rs` (再公開)

**Interfaces (Produces):**
```rust
/// δ に比例して動く値。 δ が t のとき `at + slope * t`。
pub struct Linear { pub at: i64, pub slope: i64 }
pub struct LinearSpan { pub start: Linear, pub len: Linear }
/// 音符の配置の材料。
pub struct NoteLimits { pub id: NoteId, pub src: SourceRange, pub min_len: u64, pub stretchable: bool }
/// 間の配置の材料。 `limit_len` は縮む限界 (G)。 `is_short` は短い間。
pub struct GapLimits { pub len: u64, pub limit_len: u64, pub is_short: bool }

/// 音符の値 (`timing.manual`) だけを差し替えて、開始位置と長さを何度も解く。 配置の材料は 1 回だけ求める。
pub struct PlacementSolver { /* … */ }
impl PlacementSolver {
    /// 解析のフレームの値がないとき、音符が元音源時刻の順でないか重なるときは `None`。
    pub fn new(input: &TimeMapInput) -> Option<PlacementSolver>;
    /// 元音源時刻の順の音符。
    pub fn notes(&self) -> &[NoteLimits];
    /// `gaps()[i]` は `notes()[i]` の前の間、最後は終わりの間 (件数は音符 + 1)。
    pub fn gaps(&self) -> &[GapLimits];
    /// `manuals` は `notes()` と同じ順と件数。
    pub fn solve(&self, manuals: &[Option<OutputSpan>]) -> Vec<OutputSpan>;
    /// 値が δ に比例して動くときの、δ = 0 の解と、その解が同じ式のまま正しい最大の δ (0 以上)。
    pub fn solve_linear(&self, manuals: &[Option<LinearSpan>]) -> (Vec<LinearSpan>, u64);
}
```

- `solve_linear` は、解く途中のすべての比較 (max・min・大小・範囲が空かどうか) について、結果が変わらない δ の幅を求め、その最小を返す。 `solve`・`resolve_placements`・`solve_linear` は同じ 1 つの解き方のコードを通す (数の型だけを差し替える)
- 今は、手で決めた音符 1 つごとに鎖の全体を伝播し直している (O(手で決めた音符 × 音符))。 決めた変数から両側へ、値が変わらなくなるまで伝播する形にする。 `forward_lo` は後ろ向きだけに広げる。 仮に置いて試す `end_with_hope` は、鎖の全体を複製せず、変えた所を戻す
- 結果は 1 フレームも変えない。 古い解き方をテストの中に残し (`#[cfg(test)]`)、乱数の場面で突き合わせる

- [ ] **Step 1: 落ちるテストを書く**
  - `solve_matches_resolve_time_map`: `random_scene` の場面で、`solve` の結果が `resolve_time_map` の `ResolvedNote::span` と一致する
  - `solve_matches_the_full_propagation`: 乱数の場面 (音符 1〜12、手の値の割合 0・半分・全部、負・巨大・重なる値) で、残した古い解き方と一致する
  - `solve_linear_holds_until_its_bound`: 乱数の場面と、−1・0・1 の傾きの値で、返った幅の中の δ (0、1、幅の半分、幅ちょうど) で `at + slope * δ` が、値を入れ直した `solve` と一致する。 幅が 10^6 を超えれば 10^6 まで
  - `solver_is_none_without_frames_or_order`
  - `measure_solver_with_3000_manual_notes` (`#[ignore]`、release): 3000 音符すべてに手の値がある場面の `solve` の時間を出す
- [ ] **Step 2:** `cargo test -p vox-model time_map` が、型がないため落ちることを見る
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** 同じコマンドで通ることを見る。 今の `time_map` のテストの期待値は変えない。 計測の前後の時間を報告に書く
- [ ] **Step 5: コミット** `perf: 音符の位置の解決を、値を差し替えて速く解き直せるようにする (#246)`

### Task 2: 値を書く・消す 3 つのコマンド

**Files:** Modify・Test: `crates/vox-core/src/command.rs`、必要なら `note_edit.rs`、保存は `project_tests.rs`、比較の音は `timed_playback_tests.rs` か `compare_tests.rs`

**Interfaces (Produces):** `Command::SetNoteTimings { track: TrackId, timings: Vec<(NoteId, OutputSpan)> }`、`Command::ResetNoteTimings { track: TrackId, notes: Vec<NoteId> }`、`Command::ResetNotesToAnalysis { track: TrackId, notes: Vec<NoteId> }`

- 意味と、ドキュメントを変えない条件は f119 の `### コマンド` のとおり。 トランザクションが受けるのは `SetNoteTimings` だけ (`setting_target`)
- `timings` に同じ音符が 2 回あれば、`SetNoteCenters` と同じく後ろの値を使う
- `Command` を網羅する今のテスト (トランザクションが受けるかの一覧、版が共有する `Arc`、識別子を見る回数) に 3 つを足す

- [ ] **Step 1: 落ちるテストを書く** (名前は `p10_`・`p11_`・`p14_`・`p15_` で始める)
  - `SetNoteTimings`: 値が書かれ、ほかの値と、挙げていないフレーズの `Arc` は変わらない。 トランザクションで途中の値を当て直すと、最後の値だけが履歴 1 回分になる。 知らない音符、長さ 0、同じ値、カラオケ、解析結果なしでは変わらない
  - `ResetNoteTimings` (P10): 値を持たない音符が混ざる選択で、選んだ音符の値だけが消える。 残った手で決めた音符が前・後ろのどちらの場合も、`manual` を保ったまま時間マップでずれて置かれ (`start_differs`)、ぶつかる相手を動かして空けると値の位置に戻る。 Undo で戻る
  - `ResetNotesToAnalysis` (P11): 値を 1 つだけ持つ音符 (種類ごと) と、すべて持つ音符。 `src`・`boundaries_edited`・音量・`Document::auto_pitch` は変わらない。 補正の保留の印が外れる
  - 解析のフレームの値がなくても、2 つの戻すコマンドが使える
  - P14: 書いた値が、保存して開いた後も同じ。 スキーマの版が今と同じ literal
  - P15: 音符を動かしても、補正前との比較の音が、動かす前とビット単位で同じ
- [ ] **Step 2:** `cargo test -p vox-core p1` が、コマンドがないため落ちることを見る
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** `cargo test -p vox-core` が通ることを見る
- [ ] **Step 5: コミット** `feat: 音符の開始位置と長さを書く・戻すコマンドを加える (#246)`

### Task 3: 書く値と動かせる範囲

**Files:** Create: `crates/vox-core/src/timing_plan.rs`、`timing_plan_tests.rs`。 Modify: `session.rs`、`lib.rs`

**Interfaces:**
- Consumes: Task 1 の `PlacementSolver`・`LinearSpan`、Task 2 の `Command::SetNoteTimings`、`Session::time_map`
- Produces:
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingEdit { /** 本体のドラッグと ← / → */ Move, /** 右端のドラッグ */ RightEdge }
/// 押した時点の版から 1 回作り、ドラッグが終わるまで使う。
pub struct TimingPlan { /* … */ }
impl TimingPlan {
    /// 動かせる δ の範囲 (両端を含み、0 を含む)。
    pub fn range(&self) -> std::ops::RangeInclusive<i64>;
    /// 望む δ を範囲に収め、書くコマンドを返す。
    pub fn step(&self, desired: i64) -> TimingStep;
}
pub struct TimingStep { pub delta: i64, pub command: Option<Command> }   // Task 4 が stop を足す
impl Session {
    /// 今の版から計画を作る。 解析のフレームの値がない、選んだ音符がない、知らない音符を含む、歌ってみたボーカルでない、
    /// 音符が元音源時刻の順でないときは `None`。
    pub fn plan_timing(&self, track: TrackId, notes: &[NoteId], edit: TimingEdit) -> Option<TimingPlan>;
}
```

範囲の求め方:
- M0 は `Session::time_map` の結果。 基準の版は δ = 0 の値を書いた版で、`solve` で解く。 端が 1 つでも M0 と違えば、範囲は `0..=0`
- 同じなら、正と負の向きに分けて、t = 0 から進める。 t での値と傾きを `solve_linear` に渡し、返った幅の中で、設計の条件 (`### 動かせる範囲` の箇条書き) がどこまで成り立つかを、同じ 1 次式で求める。 破れる最初の t の 1 つ手前が端。 幅の終わりまで成り立てば、その次の t から続ける
- 時間マップの全体 (`resolve_time_map`) は、範囲を探す間は呼ばない

- [ ] **Step 1: 落ちるテストを書く** (名前は `p1_`〜`p8_` で始める)
  - 総当たりの土台: 短い音符 (伸ばせない)・長い音符・間 0・1 フレーム・短い間の上限ちょうど・上限の 1 フレーム先・長い間・手で決めた音符 (値の位置に置ける / 置けない) を組み合わせた、3〜5 音符の小さい曲。 サンプルレートを下げてフレーム数を小さくし、δ を 1 フレームずつ全部試せる大きさにする。 組み合わせの数と実行時間を報告に書く (debug で 60 秒以内。 超えるなら場面を間引かず、曲を小さくする)
  - 素朴な計算: δ ごとに、値を書いた音符で `resolve_time_map` を呼び、設計の条件をそのまま調べる。 `timing_plan.rs` の関数は使わない。 P4 はこれと範囲が一致することを、総当たりの全場面・両方の操作で確かめる
  - 途切れた先でまた条件を満たす配置が総当たりに 1 つ以上あることも確かめる (なければ、その旨を報告に書く)
  - P1・P2・P3・P5・P6・P7・P8 を、f119 の表の「境界の位置」を含めて確かめる。 代表の配置は literal の期待値でも 1 つずつ持つ
  - 望む δ が `i64::MIN`・`i64::MAX`、`manual` が負・巨大: panic せず、範囲に収まる
  - 選んだ音符の一覧の順と重なりを変えても、結果が同じ
- [ ] **Step 2:** `cargo test -p vox-core timing_plan` が落ちることを見る
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** 同じコマンドで通ることを見る
- [ ] **Step 5: コミット** `feat: 音符を動かす操作の書く値と動かせる範囲を求める (#246)`

### Task 4: 止まった理由

**Files:** Modify: `crates/vox-core/src/timing_plan.rs`、`timing_plan_tests.rs`、`lib.rs`

**Interfaces (Produces):**
```rust
pub struct TimingStep { pub delta: i64, pub command: Option<Command>, pub stop: Option<TimingStop> }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteSide { Before, After }
/// design doc の `### 理由の文の一覧` の行。 並びは優先の順。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingStop {
    NextNotStretchable, PreviousNotStretchable, NextFixedByHand, NextAtMinimum, PreviousAtMinimum,   // 1〜5
    GapToNextMove, GapToNextRightEdge, GapToPrevious, HeadGap, TailGap,                              // 6〜10
    SelectedNotStretchable, SelectedAtMinimum,                                                       // 11・12
    DisplacedNoteMove(NoteSide), DisplacedNoteRightEdge(NoteSide),                                   // 13・14
}
```

- 決め方は design doc の表と、その下の箇条書き、「13・14 の原因の音符」のとおり。 望む δ が範囲の中なら `None`
- 発音位置の線の理由の表は使わない (f123 の範囲)

- [ ] **Step 1: 落ちるテストを書く** (名前は `p9_` で始める)
  - 14 の行ごとに、その原因で止まる配置を literal で 1 つ以上。 1〜5 は、つながる場合と短い間を挟む場合。 6〜8 は、間が短い間の上限の 1 フレーム先
  - f119 の P9 の「境界の位置」に挙げた配置をすべて。 13・14 の前後の別 (前、後ろ、同じ近さ、選んだ音符の間)
  - 複数の原因が当たる配置で、優先の小さいものが返る。 右端を縮めるとき、後ろの音符が最短でも 4 にならない
  - 総当たりの全場面で、範囲の外の望みにはいつも原因が返り、中の望みには返らない
- [ ] **Step 2:** `cargo test -p vox-core timing_plan` が落ちることを見る
- [ ] **Step 3: 実装する**。 総当たりで表のどの行にも当たらない配置が出たら、`NEEDS_CONSULT` で止まる
- [ ] **Step 4:** 同じコマンドで通ることを見る
- [ ] **Step 5: コミット** `feat: 音符を動かす操作が止まった理由を求める (#246)`

### Task 5: 音の確認、速さ、文書

**Files:** Create: `crates/vox-core/src/timing_plan_playback_tests.rs` (か `timed_playback_tests.rs` に足す)。 Modify: `docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: P12・P13 のテストを書く** (`p12_`・`p13_`)。 `timed_playback_tests` の `Rig` で、`plan_timing` → `step` → `Session::apply` → 再生の列から音を取り出す。 動かした後の音の、内側の音符の範囲を、元のサンプルをずらしたものとビット単位で比べる
  - ずれの量は f119 の表のとおり。 r は、前の音符がつながって伸び縮みする場面だけで、半周期の範囲の整数を総当たりして求め、声が途切れるまで 1 つの r で一致し、途切れた後は 0 で一致することを確かめる
  - 比べる範囲から除くのは、f119 が挙げる 3 つだけ。 除いた範囲をコメントに書く
  - 前と後ろへ動かす場合、10 ms の場合、フレーズを丸ごと動かす場合 (フレーズのレンダリングのジョブが出ないことも確かめる)
  - P13: 内側の間 0・1 フレーム・短い間の上限ちょうど・その 1 フレーム先で、時間マップと音の両方
  - このテストは最初から通る見込みなので、変異 (書く値を 1 フレームずらす) を当てて、落ちることを見てから戻す
- [ ] **Step 2: 速さを測る** (`#[ignore]`、release)。 3000 音符 (手の値なし・すべて手の値) × 選んだ音符 (1・300・3000) × 2 つの操作で、`plan_timing` と `step` の時間。 `plan_timing` が 100 ms を超える場面があれば、理由を調べて直すか、報告に書く
- [ ] **Step 3: 文書を直す** (P16)。 f119 の `### 文書` の箇所と、tech-spec の `### 時間マップ` の計算量と既知の問題の記述 (Task 1 で変わる)。 使う人から見える挙動はまだ変わらないので、spec.md は変えない
- [ ] **Step 4:** `cargo test -p vox-model -p vox-core`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` が通ることを見る
- [ ] **Step 5: コミット** `test: まとめて動かした音符の音が変わらないことを確かめる (#246)` と `docs: 操作の計画と 3 つのコマンドを加える (#246)`
