# f115: 再生の列を出力時刻で持つ 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 再生の列の要素 (`PlaybackSegment`) の範囲を、元音源時刻から「開始位置補正を足す前の出力時刻」(`OutputSpan`) に変え、音源を参照する要素が元の位置からずれた場所を読めるようにする。 vox-core が作る列のずれは常に 0 で、再生する音は変わらない。

**Architecture:** vox-engine の `snapshot.rs` で型を変え、`TrackInput` の読み出し・同じ中身の判定・列の比較・先読み (`prefetch.rs`) を出力時刻で数えるように直す。 音源を参照する中身は、要素の始まりに当たる元音源時刻を持ち、出力時刻 `t` の音源のフレームは `t − 要素の出力の始まり + 要素の元音源の始まり` で求める。 vox-core の `SegmentPlanner` は今の計画の範囲を同じ値の出力時刻にし、まとめる規則を「出力時刻と元音源時刻の両方で連続」にする。

**Tech Stack:** Rust (vox-engine、vox-core。 新しい依存なし)

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-22-f115-output-time-segments.md` (`## 実装範囲`、`## 検証項目` P1〜P7)
- design doc: `docs/superpowers/specs/2026-12-22-phase3-time-foundation-design.md`
- Issue: #241

## Global Constraints

- vox-core が作る列のずれは常に 0。 ワークスペースの既存のテスト (ヌルテストを含む) は、音の期待値を変えずに成功する (直すのは要素の型の組み立て方と読み方だけ)
- 音源を参照する中身は音源の全体を指し、コピーしない
- 列は出力時刻の [0, 音源のフレーム数) を隙間も重なりもなく覆い、出力時刻の順に並ぶ。 元音源時刻は飛んだり重なったりしてよい
- 開始位置補正は今と同じく `TrackInput` の読み出しで足し引きする。 補正の変更は音源の参照を作り直さず、レンダリングのジョブも出さない
- 補正前との比較の列は、音源の全体をずれ 0 で参照する 1 つの要素のまま
- レンダリングのジョブとキャッシュキーは元音源時刻の範囲のまま
- オーディオのコールバックの中でメモリを確保・解放しない (既存の `assert_no_alloc` のテストの形を使う)
- 新しい依存を足さない
- テストの期待値は literal (またはテストの中で作ったサンプルの配列) で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる

## Review Focus

1. 要素の元音源の始まり + 長さが音源の終わりを越える (後ろへのずれで音源の外を読む) とき: 読めないフレームは 0.0 にし、panic しない (Task 1 の `source_beyond_the_end_reads_silence`)
2. 出力時刻 → 元音源時刻の変換で、元音源の始まりが出力の始まりより大きい・小さいどちらでも、符号つきの計算で桁あふれしない (Task 1、前へのずれと後ろへのずれ)
3. 音源のフレーム数が 0 のトラック: 今と同じく sample_rate・channels を返し、何も鳴らさない (Task 1 の `empty_source_keeps_its_format`)
4. 切り替えで、音源の参照どうしの同じ中身の判定がずれを見ること (今は Source どうしは常に真) (Task 2)
5. 先読みが音源の端をまたぐずれのある要素で、音源の範囲の外を読まない (Task 2)

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 型のフィールドの名前 | `PlaybackSegment { span: OutputSpan, content: SegmentContent }` (`OutputSpan` は vox-model の既存の型。 `start: TrackFrame`、`len: FrameCount`。 開始位置補正を足す前の出力時刻なので `start` は 0 以上)。 `SegmentContent::Source { samples: Arc<dyn SegmentSamples>, source_start: SourceFrame }`、`SegmentContent::Rendered(Arc<dyn SegmentSamples>)` (形は今のまま) |
| 範囲の始まり・終わりの書き方と `i64`・`u64` の変換の置き場所 | `snapshot.rs` の `impl PlaybackSegment` に `pub fn output_start(&self) -> u64` (`span.start.0` を `u64` に。 負は 0)、`pub fn output_end(&self) -> u64` (`output_start + span.len.0`、飽和加算) を置き、読み出し・比較・先読みはこの 2 つだけを使う。 音源の参照の読む位置は `fn source_frame(&self, output: u64) -> Option<u64>` (= `output − output_start + source_start`。 `i128` で計算し、負や `u64` の外は `None`。 `Rendered` は `None`) に置く |
| 空の音源の列 | 空の要素を許す。 `TrackPlayback::whole_source` は音源のフレーム数が 0 なら `span.len` 0 の要素を 1 つ作る (今と同じく sample_rate・channels を先頭の要素から得るため)。 `OutputSpan` の「長さは 1 以上」の doc に「再生の列の、空の音源の要素だけは 0」と書き足す。 読み出しと比較は長さ 0 の要素を飛ばす (今も空の範囲を飛ばしている) |
| 同じ中身 | `Source` どうし: `output_start − source_start` (i128) が等しいときだけ真 (同じ出力時刻で同じ元音源時刻を読む)。 `Rendered` どうし: `Arc` のポインタが等しく、かつ `output_start` が等しいときだけ真。 種類が違えば偽 |
| 列の比較 (`segments_differ`) と `same_content_at` | 出力時刻で今と同じ 2 本の指で進める。 境で分け方だけが違い、各出力時刻で同じ中身なら差なし |
| 先読み | `prefetch.rs` で、出力時刻の読む範囲と要素の出力の範囲の重なりを、`source_frame` で元音源時刻の範囲に写して `touch` する。 音源のフレーム数で切る |
| まとめる関数 | vox-core の `coalesce_sources` と `push_merging_sources` は、両方が `Source` で、`last.output_end() == next.output_start()` かつ `last の source_start + last の長さ == next の source_start` のときだけまとめる。 `reuse_or_new` は `span` と同じ中身で比べる |
| 既存のテストの直し方 | 要素を作る所は `span` = 今の `range` と同じ値、`source_start` = 今の `range.start` にする。 期待値は変えない。 vox-engine の `test_support.rs` に、ずれのある列を作る補助 `shifted_source_segments(samples: Arc<dyn SegmentSamples>, parts: &[(u64, u64, u64)]) -> Arc<[PlaybackSegment]>` (各組は (出力の始まり, 長さ, 元音源の始まり)) と、期待値の配列を作る補助 `shifted_frames(interleaved: &[f32], channels: usize, parts: &[(u64, u64, u64)]) -> Vec<f32>` (元の配列から部分をコピーしてつなぐだけ。 範囲の外は 0.0) を置く |
| テストの置き場所 | P2・P3: `crates/vox-engine/src/engine/segment_list_tests.rs`。 P4: `live_switch_tests.rs` と `snapshot.rs` の単体テスト。 P5: `prefetch.rs` のテスト。 P6: vox-core の既存のテスト (開始位置補正の変更でジョブを出さない・列を使い回す) が通ることで確かめ、ずれのある要素の列でも `reuse_or_new` が使い回すことを `segment_planner.rs` のテストに足す。 P7: `resample_tests.rs` と `realtime_tests.rs` |

## 検証項目の具体値

- 音源: 48 kHz のモノラル 1000 フレーム (値は `i as f32 / 1000.0`) と、ステレオ 1000 フレーム (左 `i`、右 `−i` を 1000 で割った値)
- P2 の列 (出力の始まり, 長さ, 元音源の始まり): 前へのずれ `[(0,300,0),(300,400,200),(700,300,700)]`、後ろへのずれ `[(0,300,0),(300,400,400),(700,300,700)]`、飛ぶ `[(0,500,0),(500,500,600)]` (最後の 100 フレームは音源の外で 0.0)、重なる `[(0,500,0),(500,500,250)]`。 要素の境の前後 (299・300・699・700 など) を必ず含めて全フレームをビット単位で比べる
- P3: 上の前へのずれの列に、開始位置補正 −100 と +100、フェードイン 50・フェードアウト 50 を合わせ、出力時刻 `offset + t` の音が「ずらしたサンプル × 出力時刻 `t` (補正前) で求めたフェードの係数」と一致。 フェードの端 (t = 0・49・50、t = 949・950・999) を含める
- P4: 前へのずれの列 → 後ろへのずれの列の切り替えで、出力時刻 [300, 700) の切り替えの区間だけ混ざり、[0, 300) と [700, 1000) は新しい列とビット単位で同じ。 同じ `Rendered` を出力の始まり 300 と 400 に置いた 2 つの列の切り替えで、重なる所が混ざる。 前へのずれの列を `[(0,300,0),(300,200,200),(500,200,400),(700,300,700)]` に分け直した列への切り替えでは `needs_crossfade` が偽
- P5: 前へのずれの列で、出力時刻 [250, 350) を先読みすると、元音源時刻 [250, 300) と [200, 250) を読む。 音源の端: 飛ぶ列の [900, 1000) は元音源時刻 [1000, 1100) で、音源の外なので読まない
- P7: 44.1 kHz のトラックを 48 kHz で鳴らすときと、ステレオのとき、P2 の前へのずれの列の出力が、`shifted_frames` で作ったサンプルを 1 つの音源 (`whole_source`) として鳴らした出力とビット単位で同じ。 コールバックの中でメモリを確保しない

---

### Task 1: 要素の型と読み出し

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs`、`crates/vox-engine/src/prefetch.rs` (型の変更に合わせるだけ。 先読みの写しは Task 2)、`crates/vox-engine/src/test_support.rs`、vox-engine の既存のテスト、`crates/vox-core/src/segment_planner.rs` (要素の組み立てを `span`・`source_start` にするだけ。 まとめる規則は Task 3)、vox-core の既存のテスト、`crates/vox-model/src/analysis.rs` (`OutputSpan` の doc)

**Interfaces:**
- Produces: `PlaybackSegment { span, content }`、`SegmentContent::Source { samples, source_start }`、`PlaybackSegment::output_start`・`output_end`・`source_frame`、`test_support::shifted_source_segments`・`shifted_frames`

- [ ] **Step 1: 型を変え、既存のテストを `span` = 今の `range`・`source_start` = 今の `range.start` で直し、`cargo test --workspace` が今と同じ件数で成功することを確かめる (P1)**
- [ ] **Step 2: 失敗するテストを書く** (`segment_list_tests.rs`、上の「検証項目の具体値」)
  - **P2** `shifted_sources_play_the_shifted_samples`: 前へ・後ろへ・飛ぶ・重なるの 4 つの列で、エンジンの出力が `shifted_frames` とビット単位で同じ
  - **P3** `offset_and_fades_apply_to_output_time`: 開始位置補正 −100 と +100、フェード 50/50
  - `source_beyond_the_end_reads_silence`: 飛ぶ列の [900, 1000) が 0.0、panic しない
  - `empty_source_keeps_its_format`: フレーム数 0 の音源の `whole_source` が sample_rate・channels を返し、`frames()` が 0、何も鳴らさない
- [ ] **Step 3: RED を確かめる**: `cargo test -p vox-engine segment_list`
- [ ] **Step 4: `TrackInput` の `frame_at`・`fill`・`element_index`・`covering` を出力時刻で数え、`Source` は `source_frame` で読む位置を求める**
- [ ] **Step 5: GREEN を確かめる**: `cargo test --workspace`
- [ ] **Step 6: コミット**: `refactor: 再生の列の要素の範囲を出力時刻で持つ`

### Task 2: 同じ中身、切り替え、先読み、リサンプルとステレオ

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs` (`same_content`、`segments_differ`)、`crates/vox-engine/src/prefetch.rs`、テスト `live_switch_tests.rs`・`prefetch.rs`・`resample_tests.rs`・`realtime_tests.rs`

**Interfaces:**
- Consumes: Task 1 の型と補助関数

- [ ] **Step 1: 失敗するテストを書く**
  - **P4** `switching_shifts_mixes_only_the_changed_part`、`same_render_at_another_place_mixes`、`resplitting_the_same_shift_does_not_switch` (`needs_crossfade` が偽)。 `snapshot.rs` の単体テストに、`same_content` の境界 (Source どうしでずれが 1 違う → 偽、同じ → 真、Rendered で始まりが 1 違う → 偽)
  - **P5** `prefetch_reads_the_shifted_source_range`、`prefetch_stops_at_the_source_end`
  - **P7** `shifted_segments_resample_like_one_source` (44.1 → 48 kHz)、`shifted_stereo_segments_play_like_one_source`、`shifted_segments_do_not_allocate_in_the_callback`
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-engine`
- [ ] **Step 3: `same_content` を上の表の規則に、先読みを `source_frame` で写す形にする**
- [ ] **Step 4: GREEN を確かめる**: `cargo test --workspace`
- [ ] **Step 5: コミット**: `feat: vox-engine でずれのある音源の参照を切り替え・先読みで正しく扱う`

### Task 3: vox-core のまとめる規則

**Files:**
- Modify: `crates/vox-core/src/segment_planner.rs` (`coalesce_sources`、`push_merging_sources`、`reuse_or_new`、`whole_source`) とそのテスト

**Interfaces:**
- Consumes: Task 1 の `output_start`・`output_end`、`SegmentContent::Source { source_start, .. }`

- [ ] **Step 1: 失敗するテストを書く**: `coalesce_requires_both_times_to_continue` (出力時刻で続くが元音源時刻が飛ぶ 2 要素はまとめない、両方続けばまとめる)、`push_merging_requires_both_times_to_continue` (同じ)、**P6** `reuse_keeps_shifted_columns` (同じ列を作り直したとき `Arc::ptr_eq` で使い回す)。 既存の「開始位置補正の変更でジョブを出さない・列を作り直さない」テストの名前を報告に書く
- [ ] **Step 2: RED を確かめる**: `cargo test -p vox-core segment_planner`
- [ ] **Step 3: まとめる規則を直す**
- [ ] **Step 4: GREEN を確かめる**: `cargo test --workspace`
- [ ] **Step 5: コミット**: `refactor: vox-core で音源の参照は出力時刻と元音源時刻の両方で続くときだけまとめる`

### Task 4: 文書

**Files:**
- Modify: `docs/tech-spec.md` (`## レンダリングとキャッシュ` の列の記述・`coalesce_sources`・`same_content_at`、`### 時間と音高の型` の表とフェードの箇条)、`docs/glossary.md` (要素の範囲を元音源時刻と書いている行)

- [ ] **Step 1: RED**: `grep -n "元音源時刻" docs/tech-spec.md docs/glossary.md` で、要素の範囲・まとめる規則・同じ中身・フェードを元音源時刻で書いている行を列挙する (feature doc の `### 文書` の行番号は目安)
- [ ] **Step 2: 列挙した行を、出力時刻の範囲 (`OutputSpan`)、`source_start`、両方で続くときだけまとめる規則、同じ中身の新しい規則、フェードは開始位置補正を足す前の出力時刻で当てる、に直す**
- [ ] **Step 3: GREEN**: Step 1 の grep の該当行が残っていないことと、`span`・`source_start` が tech-spec と glossary にあることを確かめる
- [ ] **Step 4: コミット**: `docs: 再生の列を出力時刻で持つことを tech-spec と用語集に書く`
