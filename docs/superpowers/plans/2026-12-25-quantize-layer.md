# 自動の値の層と時間マップの 2 段、版 9 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** タイミングの自動の値を手の値と別の層として持ち、再生・表示・保存ができるようにする (Issue #266)。 値を書く補正はまだなく、画面の動きは変えない。

**Architecture:** `TimingLayers` に `quantize` を足す。 時間マップは、自動の値だけで決める 1 段目 (P1) と、今の解決の規則の「もとの位置」を P1 に差し替えた 2 段目で求める。 1 段目の「範囲を伝播して決める計算」は、後の補正の計画 (f139) と共有できる純粋な関数に分ける。 P1 は保存せず毎回求め、`PlacementSolver` が持つ。

**Tech Stack:** Rust、proptest (導入済み)、serde_json (導入済み)。 新しい依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f137-quantize-layer.md` (検証項目 N1〜N15)、design doc `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` の `### 時間マップの 2 段`・`### 補正の計画` の手順 3〜5・`### 保存する値`・`### 補正の記録と知らせ`・`### 保存形式の版 9`・`### 文書と ADR`

## Global Constraints

- 有効値の順は `manual` → `quantize` → `base`
- `Note::has_manual_edit`・`Note::is_hand_edited` は自動の値を見ない (白い線は付かない)
- 自動の値がどの音符にもなければ、時間マップ・計画・画面・音は今と同じ
- 解析のフレームの値がないトラックは、自動の値があっても時間の編集なし (恒等の時間マップ)
- `timing.quantize` は {開始, 長さ}。 開始は限界に収めた後の位置、長さは希望の長さ。 開始位置補正を足す前の出力時刻
- 総当たりか性質テストで、範囲が空になる、手で決めていない音符が限界を破る、などの反例が見つかったら、規則を直さずに BLOCKED で報告する (設計ステージに戻す)
- どの入力 (負、巨大、重なる値) でも panic も overflow もしない
- `project.json`・`history.bin` のキーは必須とし、欠けていれば壊れたファイルの誤り
- 識別子は英語、コメントと文書は日本語。 個人のパス・曲名を書かない。 `docs/spec.md` にない画面の変更をしない
- 分割・結合・発音位置の修正の作り込みは f138 の範囲。 本 feature は Task 3 の「触った音符の自動の値を消す」だけを行う
- コミットは `<種別>: <日本語の要約>`

## Review Focus

- 自動の値を持つ曲で、解析のフレームの値がまだ読めていないとき: 音はもとのまま鳴り、読めたら新しい位置になる (Task 4)
- 自動の値の音符を含む列を分割・結合したとき: panic せず、解く材料と作った版が一致する (Task 3)
- 自動の値の列が `src` と同じ位置に収まるとき: 恒等と同じ音になる (Task 3)
- 選んだ音符を解析値に戻すと隣の自動の値の限界が変わるとき: 隣が後の操作で跳ばない (Task 5)
- 版 8 の古い履歴に、記録のあるトラックとないトラックが混ざるとき: 履歴のどの版も開ける (Task 6)

---

### Task 1: `TimingLayers` に自動の値を足す

**Files:**
- Modify: `crates/vox-model/src/analysis.rs` (型、`effective`、`timing_same_bits`、`note_hash_bits`)
- Modify: `TimingLayers { .. }` を組み立てる全クレートの箇所 (`quantize: None` を足す。 `crates/vox-io/src/project_format.rs` の読み込みも `None`。 書き込みは Task 6 まで `Null` のまま)
- Test: `crates/vox-model/src/analysis.rs`

**Interfaces:**
- Produces: `pub struct TimingLayers { pub base: OutputSpan, pub quantize: Option<OutputSpan>, pub manual: Option<OutputSpan> }`、`effective()` は `manual` → `quantize` → `base`

- [ ] **Step 1:** 失敗するテストを書く (N1、N10 の比較の部分)
  - `timing_effective_follows_manual_quantize_base`: 2 つの層の有無の 4 通りで、`effective()` が順に `base`・`quantize`・`manual`・`manual`
  - `quantize_only_is_not_a_manual_edit`: `quantize` だけの音符で `has_manual_edit()`・`is_hand_edited()`・`has_render_edit()` が偽
  - 既存の、項目ごとに `same_bits` とハッシュが変わることを確かめる表に、`timing.quantize` (なし→あり)・`timing.quantize.start`・`timing.quantize.len` の 3 行を足す。 `manual` と `quantize` に同じ値を入れ替えて入れた 2 つも別になる
- [ ] **Step 2:** `cargo test -p vox-model analysis` で失敗を確かめる
- [ ] **Step 3:** 実装する。 全クレートの組み立て箇所を直す
- [ ] **Step 4:** `cargo test -p vox-model` と `cargo clippy --workspace --all-targets -- -D warnings` が成功する
- [ ] **Step 5:** コミット `feat: 音符にタイミングの自動の値の層を足す`

### Task 2: 1 段目の計算

**Files:**
- Create: `crates/vox-model/src/time_map/offsets.rs` (手順 3〜5 の計算。 時間マップの型を知らない)
- Create: `crates/vox-model/src/time_map/quantized.rs` (1 段目)
- Modify: `crates/vox-model/src/time_map/mod.rs`、`crates/vox-model/src/lib.rs`
- Test: 上の 2 ファイルの中

**Interfaces:**
- Consumes: `NoteLimits`・`GapLimits` (`resolve.rs`)、Task 1 の `quantize`
- Produces:
  - `pub struct OffsetRange { pub lo: i128, pub hi: i128 }` (両端を含む)
  - `pub fn decide_offsets(own: &[OffsetRange], steps: &[OffsetRange], targets: &[i128]) -> Option<Vec<i128>>`。 `own[i]` は動く量 x_i の範囲、`steps[i]` は `x_{i+1} - x_i` の範囲 (件数は音符 − 1)。 H_i が空なら `None`。 動かさない音符は `targets[i] = 0` で表す (c_i = z_i になり、z_i に固定するのと同じ)
  - `pub(crate) fn quantized_placements(notes: &[NoteLimits], gaps: &[GapLimits], source_len: u64, quantizes: &[Option<OutputSpan>]) -> Vec<Placement>`

`decide_offsets` の手順 (design doc の手順 3〜5):
1. `own` を `steps` で前向きと後ろ向きに 1 回ずつ伝播して H_i を求める。 空があれば `None`
2. z_i = 0 を H_i に収めた値、c_i = t_i を H_i に収めた値。 範囲を [min(z_i, c_i), max(z_i, c_i)] にする
3. その範囲を後ろから 1 回伝播し直す
4. 前から順に、決めた x_{i-1} と `steps[i-1]` を満たす中で、t_i に最も近い値を選ぶ

1 段目の限界 (x は `src` の開始からの差。 `src` は音源の長さで切ったもの。 min は最短の長さ、G は `limit_len`):

| 条件 | `own` / `steps` |
| --- | --- |
| すべて | [min(0, t_i), max(0, t_i)]。 t_i = 自動の値の開始 − `src` の開始。 なければ 0 |
| 曲の頭 | 0 フレームの間なら [0, 0]。 ほかは x_0 ≥ G − `src` の開始 |
| 曲の終わり | 0 フレームの間なら、終わりを N に固定し、伸ばせる音符は x ≤ N − min − `src` の開始、伸ばせない音符は [0, 0]。 ほかは x ≤ N − G − `src` の長さ − `src` の開始 |
| 長さが変わらない間 (`keeps_len`) を挟む隣 | 伸ばせる音符は、次の開始 − 前の開始 ≥ min + 間の長さ。 伸ばせない音符は x の差が 0 |
| 縮む間を挟む隣 | 次の開始 − 前の開始 ≥ (min か、伸ばせないなら `src` の長さ) + G |

終わりの決め方: 長さが変わらない間を挟むなら「次の開始 − 間の長さ」(曲の終わりなら N)。 ほかは開始 + min(希望の長さ, 間が G になる長さ)。 希望の長さは自動の値の長さ (なければ `src` の長さ)。 最短の長さより短くせず、伸ばせない音符は `src` の長さ。

- [ ] **Step 1:** `offsets.rs` の失敗するテストを書く
  - `offsets_reach_targets_when_nothing_limits`、`the_earlier_note_wins_when_two_approach`、`rigid_step_moves_both_or_neither`、`an_empty_range_returns_none`、`zero_outside_the_range_is_the_nearest_value` (H_i が 0 を含まない)
  - 性質テスト: 乱数の `own`・`steps`・`targets` で、`Some` なら条件をすべて満たし、各 x_i が z_i と c_i の間にある。 `None` は H_i が空のときだけ
  - 総当たり: 音符 1〜4 個、値 −3..=3 で、前から順に「残りに解がある最も t_i に近い値」を全候補から選んだ結果と一致する
- [ ] **Step 2:** `quantized.rs` の失敗するテストを書く (N2、N3)。 `fixture.rs` の補助を使う
  - 限界を満たす値はそのまま置かれ、値の長さを保つ。 間が G ちょうどとその 1 フレーム先、短い間の上限ちょうどとその 1 フレーム先、隣が最短の長さちょうどとその 1 フレーム先
  - つながる隣と短い間を挟む隣は伸び縮みし、短い間の長さは変わらず、長い間は延び縮みする。 自動の値のない音符の開始は動かない
  - 頭と終わりの間が 0 フレームと 1 フレーム。 伸ばせない音符。 最後の音符を縮めない
  - N3 の総当たり: 2〜3 音符で、つながった境・短い間・長い間、伸ばせる・伸ばせない、頭と終わりの間 0 と 1、動く量 −6..=6 (限界を破るものを含む) の組み合わせ。 開始の全候補を調べる別の実装 (参照用のテストコード) と一致し、動く量が 0 と値の間にある。 全体で数秒に収める
- [ ] **Step 3:** `cargo test -p vox-model time_map` で失敗を確かめ、実装する
- [ ] **Step 4:** 同じコマンドと clippy が成功する
- [ ] **Step 5:** コミット `feat: タイミングの自動の値だけで決まる配置を求める`

### Task 3: 時間マップの 2 段と収め直し

**Files:**
- Modify: `crates/vox-model/src/time_map/resolve.rs`、`mod.rs`、`proptests.rs`、`full_propagation.rs`、`crates/vox-model/src/lib.rs`
- Modify: `crates/vox-core/src/note_edit.rs` (分割・結合・発音位置の修正)
- Create: `docs/thoughts/2026-12-25-f137-time-map-measurements.md` (N14 の記録)
- Test: 上のファイルの中

**Interfaces:**
- Consumes: Task 2 の `quantized_placements`
- Produces:
  - `PlacementSolver` が音符ごとの自動の値と P1 を持つ。 `pub fn home(&self) -> &[OutputSpan]` が P1 (自動の値がなければ `src` の位置と長さ)
  - `resolve_time_map(&TimeMapInput) -> TimeMap` は 2 段目の結果 (署名は変えない)
  - `pub fn resolve_quantized_time_map(input: &TimeMapInput) -> TimeMap`: `timing.manual` をないものとした P1 の時間マップ
  - `pub fn settle_quantizes(input: &TimeMapInput) -> Vec<(NoteId, Option<OutputSpan>)>`: 直す音符だけを返す

決まり:
- `src_start`・`src_end`・`src_len` が指す「もとの位置」「もとの長さ」だけを P1 にする。 `min_len`、短い間、G、母音、伸縮比は `src` から求めたまま。 解がないときのもとの配置も P1
- `resolve_time_map` が恒等を返す条件: (a) 今と同じ (フレームの値なし、順でない) (b) 自動の値がどの音符にもなく、すべての `manual` が `src` と同じ (c) 自動の値があり、P1 がすべて `src` と同じで、すべての `manual` が `src` と同じ
- `join_notes` でまとめた音符と、`move_note_start` で触る音符 (つながった前の音符を含む) は、自動の値を「なし」にして P1 を求め直す。 `note_edit` の分割・結合・発音位置の修正も、触る音符の `quantize` を消す。 正しい引き継ぎは f138 で行う (コメントに書く)
- `settle_quantizes`: 自動の値を持つ音符で P1 の開始が値の開始と違えば、開始だけを P1 の開始に直す (長さは希望の長さなので変えない)。 直した値が `src` の開始と長さに等しければ `None`。 値がはじめから `src` と同じ音符も `None` にする。 フレームの値がない、順でないときは空

- [ ] **Step 1:** 失敗するテストを書く
  - N5: 自動の値のない既存の配置すべてで結果が変わらない (既存のテストを変えない)。 両方の値を持つ音符は手の値の位置
  - N6: 自動の値だけの音符の隣を手で動かすと、P1 をもとに伸び縮みする。 伸ばせない隣は P1 の長さのまま、最短まで縮んだ隣は最短の長さのままずれる (最短ちょうどとその 1 フレーム先)。 `manual` を消すと P1
  - N7: `manual` が `src` と同じで P1 と違えば `has_time_edit()` が真で手の値の位置に置かれる。 `manual` が P1 と同じなら P1 と同じ配置
  - N4: `proptests.rs` の `Scene` に自動の値 (`manual_strategy` と同じ作り方) を足す。 既存の性質 (区分が両側の全体を覆う、最短の長さ、決定的) と、`manual` を除いた結果が P1 と一致すること。 `full_propagation.rs` の参照実装も「もとの位置」を P1 にし、一致を確かめる。 `previous_rules.rs` との比較は自動の値のない場面に限る
  - 口の一致: `join_notes`・`move_note_start` の結果が、`note_edit` と同じ決まりで作った版から `new` した口と、`home()` を含めて一致する (既存の同種のテストに自動の値を足す)
  - 収め直し: 直した版にもう一度かけると空。 直した版の P1 が前の P1 と同じ (性質テスト)。 `src` に戻った値は `None`
- [ ] **Step 2:** `cargo test -p vox-model time_map` で失敗を確かめ、実装する
- [ ] **Step 3:** N14: `resolve.rs` の `measure_solver` (ignored) に、3000 個すべてが自動の値を持つ場合 (手の値 0 個と 3000 個) と、比べるための自動の値なし、音符 1500 個を足し、release で測って記録する。 自動の値だけのときに、個数に比例することを確かめる
- [ ] **Step 4:** `cargo test -p vox-model`、`cargo test -p vox-core note_edit`、clippy が成功する
- [ ] **Step 5:** コミット `feat: 時間マップを自動の値と手の値の 2 段で求める`

### Task 4: 再生・表示・操作の計画を P1 に合わせる

**Files:**
- Modify: `crates/vox-core/src/track_plan.rs` (`has_timing_edit`)、`crates/vox-core/src/timing_plan.rs`、必要なら `onset_plan.rs`・`split_merge_plan.rs`
- Test: `crates/vox-core/src/timing_plan_tests.rs`、`track_plan.rs`、`timed_playback_tests.rs` (または近い再生のテスト)、`crates/vox-app/src/app_tests/time_map_view.rs`

**Interfaces:**
- Consumes: `PlacementSolver::home()`

- [ ] **Step 1:** 失敗するテストを書く
  - `has_timing_edit`: 自動の値を持つ音符があれば真。 フレームの値がないときの要素は、手の値のときと同じ `Fallback`
  - N6 の計画: 自動の値の音符の隣を動かす計画の範囲と結果が P1 をもとにする。 総当たりの既存の参照 (1 フレームずつ解く比較) があれば、自動の値のある場面を足して一致を確かめる
  - 曲の終わりの手前で止まる長さ (`is_at_floor_before_end`) が P1 の長さをもとにする。 P1 の長さが `src` より短い場合と長い場合
  - N10: 自動の値を変えると、再生の音と、ボーカル編集の音符・波形の表示が新しい位置になる。 手で直した白い線は付かない
- [ ] **Step 2:** 失敗を確かめ、実装する。 `timing_plan.rs` で `note.src` を「もとの長さ」として読む箇所を `home()` に替える。 最短の長さと伸ばせるかの判定は変えない
- [ ] **Step 3:** `cargo test -p vox-core`、`cargo test -p vox-app time_map_view`、clippy が成功する
- [ ] **Step 4:** コミット `feat: 自動の値を再生・表示・ドラッグの計画に反映する`

### Task 5: 「音符を解析値に戻す」と解析し直し

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`note_edit.rs`、`session.rs`、解析し直しの合流 (`merge_analysis` のあるファイル)、`crates/vox-app/src/app/note_ops.rs`
- Test: `command.rs`、`note_targets_tests.rs`、`crates/vox-app/src/app_tests/` の該当するもの

**Interfaces:**
- Consumes: `settle_quantizes`
- Produces:
  - `Command::ResetNotesToAnalysis { track: TrackId, notes: Vec<NoteId>, quantizes: Vec<(NoteId, Option<OutputSpan>)> }`。 `quantizes` は選んでいない音符に書く自動の値
  - `Session::plan_reset_to_analysis(&self, track: TrackId, notes: &[NoteId]) -> Option<Command>`: 選んだ音符の自動の値を消した版で `settle_quantizes` を呼んでコマンドを作る。 トラックのどの音符にも自動の値がないか、フレームの値がなければ `quantizes` は空

決まり: `reset_to_analysis` は `timing.quantize` も消す。 自動の値だけを持つ音符も「変わる音符」。 `quantizes` は `SetNoteTimings` と同じく、ない音符・長さ 0 が 1 つでもあれば何も変えない。 選んだ音符への `quantizes` は無視する。 `ResetNoteTimings` は変えない。 解析し直しでは残すフレーズの自動の値を、カーブのある音符も含めてすべて消し、1 つ以上消えたら `reanalyzed` を真にする (音高の値を消したときと同じ経路)。 `timing.manual` は残す。

- [ ] **Step 1:** 失敗するテストを書く
  - N8: 選んだ音符の隣が限界で止まる配置で、選んだ音符の自動の値が消え、隣の自動の値が置かれる位置と一致する (適用後の版で `settle_quantizes` が空)。 自動の値だけの音符でも変わり、メニューが有効になる。 1 回の「元に戻す」で戻る
  - N9: 手で直した値のために残ったフレーズで自動の値が消え、`timing.manual` は残る。 カーブのある音符では `center.auto` が残り自動の値だけが消える。 消した値が 0 個なら印が付かず、1 個なら付く
  - N7 の操作: `ResetNoteTimings` で自動の値が残り、P1 の位置に戻る
- [ ] **Step 2:** 失敗を確かめ、実装する。 メニューの有効の判定と実行は同じ `plan_reset_to_analysis` を通す
- [ ] **Step 3:** `cargo test -p vox-core`、`cargo test -p vox-app`、clippy が成功する
- [ ] **Step 4:** コミット `feat: 解析値に戻す操作と解析し直しで自動の値を消す`

### Task 6: 補正の記録と保存形式の版 9

**Files:**
- Modify: `crates/vox-model/src/auto_pitch.rs` と、`AutoPitchRecord` を使う全箇所
- Modify: `crates/vox-io/src/project_format.rs`、`project.rs`
- Test: `crates/vox-io/src/project_tests.rs`、版を直書きした vox-core・vox-app のテスト

**Interfaces:**
- Produces:
  - `pub struct TrackCorrection { pub key: Option<MusicalKey>, pub timing: Option<TimingRecord> }`、`AutoPitchRecord { pub tracks: BTreeMap<TrackId, TrackCorrection>, pub reanalyzed: bool }` (`keys` を置き換える)
  - `pub struct TimingRecord` (フィールドは非公開): `pub fn new(sections: TempoSections, resolution: BeatResolution) -> TimingRecord` は `Auto` を `Sixteenth` にし、`on_detected_beats` を偽にそろえる。 `sections()`・`resolution()` で読む。 時刻はボーカルの元音源時刻の秒
- JSON: 音符の `timing.quantize` は `null` か `{"start", "len"}`。 `auto_pitch.keys[]` の各項目に `"timing"`: `null` か `{"sections": [...], "resolution": "quarter" | "eighth" | "eighth_triplet" | "sixteenth" | "sixteenth_triplet"}`。 区切りは今のテンポの区切りの JSON と読み書きの関数を使う。 `keys` のキーの名前は変えない

決まり: 本 feature で `timing` に値を書く処理はない。 全体の補正は `None` を入れ、選んだ音符だけの補正と解析し直しは、今の記録があれば変えず、項目を足すときは `None` にする。 誤りにする値: 長さ 0、BPM が有限の正の数でない、区切りがない、始まりが増える順でない、知らない細かさ (`auto` を含む)、`original` が `null` でない。 重なりと限界の外は誤りにしない。 版 8 → 9 の移行は、`auto_pitch.keys[]` に `"timing": null` を足す (`project.json` の `document` と `history.bin` の `versions[]`)。 `timing.quantize` は `null` のまま。 移行はトラックとフレーズの鍵を変えない。

- [ ] **Step 1:** 失敗するテストを書く
  - N11: 版 8 の `project.json` と `history.bin` (補正の記録あり・なし) を開くと、自動の値と記録が「なし」になり、履歴の前後の移動ができ、移行の前後で時間マップが同じ。 保存し直すと版 9
  - N12: 自動の値と記録 (区切り 1 個と 2 個、細かさ 5 種) が、保存と読み込み、自動保存と復旧、履歴で変わらない
  - N13: 上の誤りにする値と、必須キーの欠落がそれぞれ壊れたファイルの誤り。 長さ 1 は読める。 重なる値と限界の外の値は読め、`resolve_time_map` で限界の中に置かれる
  - `quantize` が `null` でないと誤りになる既存のテストは、形の違う値 (数値、`len` のない値) に替える
- [ ] **Step 2:** 失敗を確かめ、実装する。 版の直書きは 9 に、「新しい版」は 10 以上に直す
- [ ] **Step 3:** `cargo test --workspace` と clippy が成功する
- [ ] **Step 4:** コミット `feat: 保存形式を版 9 にして、自動の値とタイミングの記録を保存する`

### Task 7: 文書

**Files:**
- Create: `docs/adr/0046-<内容を表す名前>.md`
- Modify: `docs/adr/README.md`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1:** f137 の `### 文書` の箇所をすべて書く (N15)。 ADR 0046 の中身は design doc の `### 文書と ADR` に従う。 ADR 0039 の本文は書き換えない。 数値は Task 3 の記録を参照する
- [ ] **Step 2:** `pwsh scripts/check-adr.ps1` が成功する。 コード上の名前が実装と一致することを grep で確かめる
- [ ] **Step 3:** コミット `docs: 自動の値の層と版 9 を文書に加える`
