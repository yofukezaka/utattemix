# 短い隣の音符を一緒にずらす Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符を動かすか長さを変えるとき、伸び縮みできない短い隣で止まらず、短い音符を同じ長さのまま一緒にずらして続けられるようにする (Issue #361、f177)。

**Architecture:** 時間マップの解き方 (`PlacementSolver`) で、手で決めていない音符の端が動ける向きと量を、続く列ごとの前後 2 回の走査で求め、今の鎖の範囲 (`Chain::base`) に入れる。 解くのは今と同じ 1 回である。 操作の計画 (`timing_plan.rs`) は、範囲の条件に「選んだ音符を含まない続く列」を足し、止まった原因を、隣から鎖をたどった先で決める。 画面は理由の文だけを替える。

**Tech Stack:** Rust、vox-model、vox-core、vox-app (egui)、proptest

**Spec:** [f177](../specs/2026-12-24-f177-carry-short-neighbors.md)、[design doc](../specs/2026-12-24-carry-short-neighbors-design.md)。 規則の正本は、時間マップが [1 回目の設計](../specs/2026-12-22-phase3-time-foundation-design.md) の `### 時間マップ`、範囲と理由の文が [2 回目の設計](../specs/2026-12-22-phase3-timing-edit-design.md) の `### 操作の共通の決まり: 動かせる範囲` と `### 理由の文の一覧`

## Global Constraints

- 公開の型・関数の形 (`resolve_time_map`、`PlacementSolver` の `solve`・`solve_linear`・`join_notes`、`TimingPlan`、`TimingStop` の種類と `priority()` の数) は変えない
- 数値 (最短の長さ = 出だし 50 ms + 50 ms、短い間の上限、G) と、保存形式、区分の種類、レンダラー、手法の版、キャッシュキーの計算は変えない
- ずれただけの音符に `timing.manual` を書かない
- `solve` と `solve_linear` は同じ解き方のコードを通す。 比較と足し引きはすべて `Arith` を通す (直接比べると、`solve_linear` の幅が正しくなくなる)
- どの入力でも panic も overflow もしない。 手間は、1 回の解きが音符の数に比例する
- 期待値を変えてよい既存のテストは、f177 の `### 以前の feature からの意図した変更` の表に当たるものだけ。 変えるときは、新しい期待値を**規則から手で計算**し、出力を写さない。 当てはまらずに落ちるテストがあれば、直さずに報告する
- テストの期待値は literal で書く。 総当たりの照合は、本番のコードを使わずに doc の文から別に書く
- コード内の名前は英語、コメントは日本語。 コメントに Issue の番号や経緯を書かない
- 音源を特定できる情報と個人のパスを、コード、文書、コミットに書かない
- Task 1 のコミットの時点では、vox-core と vox-app のテストが落ちていてよい (Task 2・3 で直す)。 どのタスクでも `cargo fmt --all -- --check` と `cargo clippy --workspace --all-targets -- -D warnings` は通す
- 遅いテストは、独立な部分に分けて同時に動かす。 省かない

## 実装計画で決めること (Issue の同名の節への答え)

| 項目 | 答え |
| --- | --- |
| 端が動ける向きと範囲を求める走査 | 続く列ごとに、前から 1 回、後ろから 1 回走査する。 詳しくは Task 1 の `### 解き方` |
| 選んだ音符を含まない続く列の条件を速く調べる方法 | `Operation::new` で 1 回だけ、音符ごとの「選んだ音符のない続く列の番号」と、列ごとの「M0 が値と違う手で決めた音符」の一覧を作る。 `first_broken` は表を引くだけにする |
| C7 の比べ方と `full_propagation.rs` | 今の `full_propagation.rs` は、本番と別に書かれた**これまでの規則**の解き方なので、`previous_rules.rs` に名前を変えて、値がすべて置けている版の比較に使う。 `full_propagation.rs` は、新しい規則を doc の文から書き直した遅い参照にし、`solve_matches_the_full_propagation` で突き合わせる |
| 期待値を変えるテストの一覧 | Task 1・2・3 の「落ちる見込みのテスト」。 実装者が実際に落ちたものと突き合わせ、f177 の表のどの行に当たるかを報告に書く |
| f176 の跳ぶ配置の、差し替える例 | 乱数の曲から、新しい規則で跳ぶ配置を、理由が 13 (前・後ろ)・14、0 から 1 フレームで跳ぶ、の 4 種類、最も音符の少ないものを選ぶ。 期待値は素朴な照合の参照と、手計算の両方で確かめる |
| 極端な値で範囲が狭まる 11 端の原因 | 調べない。 アプリの操作では起きず、素朴な照合 (C9) が条件どおりであることを確かめるため |
| C17 の測り方と記録の置き場所 | 手元の歌声の測定は、コミットしない計測コードで行い、記録は `docs/thoughts/2026-12-24-f177-measurement.md` に置く。 3000 音符の時間は、既存の計測テスト (`measure_timing_plan_with_3000_notes` など) に、1 列に続く曲を足して測る |
| 具体値と置き場所 | 各タスクに書く |

## 例の表 (単位は ms)

最短の長さは 100、c は長さ 40 の伸ばせない音符。 G は曲の頭が 5、長い間と曲の終わりが 10。 曲の長さは、書いていなければ 3000。 「手 (s, l)」は手の値 (開始、長さ) で、書いていない音符は手で決めていない。

### 時間マップ

| # | もとの配置と手の値 | 結果 |
| --- | --- | --- |
| E1 | A [1000,1400) 手 (1100,400)、c [1400,1440)、B [1440,1840) | A [1100,1500)、c [1500,1540)、B [1540,1840) |
| E2 | 同じ配置、A 手 (1000,500) | A [1000,1500)、c [1500,1540)、B [1540,1840) |
| E3 | 同じ配置、B 手 (1540,400) だけ | A [1000,1500)、c [1500,1540)、B [1540,1940) |
| E4 | A [1000,1400) 手 (1150,400)、c [1400,1440)、長い間、B [1600,2000) | A [1150,1550)、c [1550,1590)、B [1600,2000) |
| E5 | A [1000,1400) 手 (1100,400)、c [1400,1440)、B [1440,1840) 手 (1440,400) | A [1100,1400)、c [1400,1440)、B [1440,1840) |
| E6 (f111 の例 1) | B [1000,1300) 手 (1150,300)、C [1300,1600)、D [1600,1900) 手 (1500,300) | [1150,1400)、[1400,1500)、[1500,1800) |
| E7 (f111 の例 2) | 同じ配置、B 手 (1000,500)、D 手 (1550,300) | [1000,1450)、[1450,1550)、[1550,1850) |
| E8 (f111 の例 3) | 同じ配置で C は伸ばせない (長さ 300)、B 手 (990,305) | [990,1295)、[1295,1595)、[1595,1900) |
| E9 (反例 1) | 曲 2000。 B [100,500) 手 (600,400)、長い間、c [600,640)、D [640,1040) 手 (640,400) | B [490,590)、c [600,640)、D [640,1040) |
| E10 (反例 2) | 曲 425、終わりの間 0。 A [193,352)、B [352,425) 手 (160,210) (B の最短は 73) | A [193,293)、B [293,425) |
| E11 (開始の下限) | 曲 2000、終わりの間 0。 B [1000,1400) 手 (900,600)、c [1400,1440)、長い間、R [1600,2000) 手 (1300,700) | B [900,1300)、c [1300,1340)、R [1350,2000) |

### 操作の計画

| # | 配置と選択 | 操作 | 範囲 | 下限・上限の理由 |
| --- | --- | --- | --- | --- |
| P1 | A [1000,1400)、c [1400,1440)、B [1440,1840)。 A | 本体 | [-995, 1450] | 9 / 10 |
| P2 | 同じ。 A | 右端 | [-300, 1450] | 12 / 10 |
| P3 | 同じ。 B | 本体 | [-1295, 1150] | 9 / 10 |
| P4 | A [1000,1400)、c、B [1440,1840)、c [1840,1880)、D [1880,2280)。 B | 本体 | [-1295, 1010] | 9 / 10 |
| P5 | A [1000,1400)、c、B [1440,1840) 手 (1440,400)。 A | 本体 | [-995, 300] | 9 / 3 |
| P6 | 同じ。 A | 右端 | [0, 0] | 3 / 3 |
| P7 | A [1000,1400)、c [1400,1440)、長い間、B [1600,2000)。 A | 本体 | [-995, 150] | 9 / 6 |
| P8 | 同じ。 A | 右端 | [-300, 150] | 12 / 7 |
| P9 | c [100,140)、B [140,540)。 B | 本体 | [-95, 2450] | 9 / 10 |
| P10 | 曲 2540。 A [2000,2400)、c [2400,2440)。 A | 本体 | [-1995, 90] | 9 / 10 |
| P11 | Z [1000,1400) 手 (1000,400)、長い間、c [1500,1540)、B [1540,1940)。 B | 本体 | 下限 -390。 そこで Z [1000,1100)、c [1110,1150)、B [1150,1550) | 下限 8 |
| P12 | #0 [100,400) 手 (100,450)、#1 [400,500) は伸ばせない、長い間、#2 [700,1000)。 #2 | 本体 | 下限 -40 (#1 が動く手前) | 下限 8 |
| P13 | A [1000,1400)、c、D [1440,1840) の A と D を選ぶ | 右端 | [0, 0] | 1 / 1 |

P12 の M0 は #0 [100,550)、#1 [550,650) である。 P12 の #1 は長さ 100 で伸ばせない音符とし、出だしより後ろを無声にして作る。

## Review Focus

- **短い音符がいくつも続く**: 2 個、3 個と続く短い音符が全部同じ長さのままずれ、間も変わらない → Task 1 の C1 の表 (0・1・2 個) と総当たり
- **両側から手で決めた音符に挟まれて、逃げ場がない**: どの音符も最短を割らず、優先順位のとおり D が送られるか B が止まる → Task 1 の E6・E7 と乱数
- **ドラッグして離し、もう一度つかんで続ける・逆へ戻す**: 短い音符に値が残らず、元に戻すと全部がもとの位置に戻る → Task 3 の C13
- **動かした後の短い音符を分割・結合する**: 端と境の位置が変わらない → Task 2 の f120 の M3・M4 の読み替え
- **止まったのに理由が出ない**: どの配置でも、範囲の端の外で理由が 1 つ返る → Task 2 の総当たり・乱数の照合 (C12)

---

### Task 1: 時間マップの規則を直す

**Files:**
- Modify: `crates/vox-model/src/time_map/resolve.rs`、`mod.rs` (テストのモジュールの宣言)、`proptests.rs`、`full_propagation.rs` (新しい規則の参照に書き直す)、`segments.rs` (期待値 1 件)
- Rename: 今の `full_propagation.rs` の中身 → `previous_rules.rs` (これまでの規則の参照。 関数は `resolve_placements_previous`)

**Interfaces:**
- Consumes: `NoteLimits`、`GapLimits::keeps_len`、`Arith`、`Chain`
- Produces: 公開の形は変わらない。 `PlacementSolver::solve`・`solve_linear` の結果だけが変わる

### 解き方

1. **長さの範囲** (`build_chain` の `step[end_var]`): 手で決めた音符で、同じ続く列の後ろに手で決めた音符があれば (挟まる音符が 0 個以上)、最短以上・上限なし。 ほかの行は今のまま
2. **端の範囲** (`base`): 今の「動かない開始位置」と「終わりはもとの位置より後ろへ動かない」の 2 つを、次に置き換える。 手で決めていない音符の端ごとに
   - `has_prev` / `has_next`: 同じ続く列の前 / 後ろに手で決めた音符がある。 `rigid_prev` / `rigid_next`: さらに、そこからこの端までの音符がすべて伸ばせない (数え方は doc の「前」「後ろ」の箇条)
   - 左へ動ける = `has_next || rigid_prev || (終わりの端 && 列の最後の音符)`。 動けなければ `lo` をもとの位置にする
   - 右へ動ける = `has_prev || rigid_next`。 動けなければ `hi` をもとの位置にする
   - 動く量の限り: `!has_prev && rigid_next` なら `hi` = もと + max(0, D の希望の開始 − D のもとの開始)。 `!has_next && rigid_prev` なら `lo` = もと − max(0, A のもとの終わり − (A の値の開始 + 希望の長さ))。 手で決めた音符に面する端と、列の最後の音符の終わりには当てない。 ここの「D の希望の開始」は D の `manual` の開始である
3. **`has_fixed_end`**: この音符から曲の終わりまでの間がすべて長さを変えず、後ろがすべて手で決めていない伸ばせない音符のとき (0 個を含む)。 後ろから 1 回走査して求め、音符ごとに毎回たどらない
4. **開始の下限**: doc の「開始の下限」のとおり、前から順に 1 つの関数か小さい型で求め、手順 1 (`hoped`) と手順 4 (`start_for_fixed_end` の `forward_lo`) の両方で使う。 手順 1 では、`has_fixed_end` の音符の希望の位置を `start_for_fixed_end` で決める
5. **手順 5**: 手で決めていない音符の開始と終わりを、求めた範囲の中で、もとの位置に最も近い値にする (`clamp`)。 今の「開始は下限、終わりは上限」を置き換える

- [ ] **Step 1: 失敗するテストを書く** (`resolve.rs` の `tests`)
  - `short_neighbors_are_carried`: E1〜E5 の表。 それぞれ、くっつく場合と、c の前後に短い間 (1 フレームと、短い間の上限ちょうど) を挟む場合
  - `one_frame_past_the_short_gap_max_is_not_carried`: 上限の 1 フレーム先の間では、間が吸収し、c が動かない
  - `chains_of_short_notes_are_carried`: c が 0・1・2 個。 後ろ向き (E1 の形) と前向き (E3 で B を前へ)
  - `the_neighbor_absorbs_until_its_min_then_is_carried`: 伸ばせる隣 C [1400,1700)、その先 B [1700,2100)。 A を +200 と +201。 +200 では C が最短 (100) で B は動かず、+201 で C が 100 のまま 1 フレームずれ、B の開始が 1701 になる
  - `len_50_and_100_ms_boundaries`: 隣の長さが 50 ms と 100 ms の、ちょうどと 1 フレーム前後
  - `limits_overlap_in_order` の期待値を E6・E7 に、`limits_overlap_with_an_unstretchable_middle_note` を E8 に直す
  - `a_carried_edge_stops_at_what_the_hand_placed_note_asks`: E9 と、B の値の開始をもとの位置と 1 フレーム違いにしたもの
  - `fixed_end_uses_the_floor_of_the_start`: E10、E11
  - `a_column_without_hand_placed_notes_keeps_its_starts`: 前の長い間が G ちょうどと 1 フレーム先
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-model --lib time_map::resolve`。 追加したテストが、期待値の違いで落ちる
- [ ] **Step 3: `previous_rules.rs` と、新しい `full_propagation.rs` を用意する**。 新しい参照は doc の `### 時間マップ` の文から書き、`resolve.rs` の走査を写さない (端が動ける向きは、音符ごとに列を毎回たどる素朴な形でよい)
- [ ] **Step 4: 上の `### 解き方` を実装する**。 Step 1 のテストを通す
- [ ] **Step 5: 性質のテストを直す**
  - `solve_matches_the_full_propagation`: 新しい参照と、小さい曲の総当たりと乱数で一致する
  - 新規 `placements_match_the_previous_rules_when_every_value_is_met` (C7): 乱数の曲で、`previous_rules` の結果で手の値がすべて `start_differs`・`len_differs` とも偽の版は、新しい結果と一致する。 比べた版が 1000 以上あることも assert する
  - `time_map_invariants`: 手で決めていない音符が動かない条件を、doc の「端が動ける向き」と「動く量の限り」に直す
  - `limit_zero_matches_the_results_before_short_gaps` と `voiced_limit_zero_matches_the_results_before_voiced_consonants` は、記録したハッシュがこれまでの規則の結果なので、手で決めた音符がすべて値のとおりに置けている場面だけを記録し直して比べる形にする。 記録は、直す前のコード (このタスクの前のコミット) で取る
  - 解がなくてもとの配置へ戻る場面が 0 回であることの既存の assert は残す
- [ ] **Step 6: 残りの落ちるテストを直す**。 落ちる見込み: `resolve::tests` の `a_stretchable_note_after_a_short_gap_shrinks_down_to_its_min_len`、`an_unstretchable_auto_note_after_a_short_gap_holds_the_end`、`an_unstretchable_auto_note_before_a_short_gap_holds_the_start`、`changing_len_moves_the_glued_next`、`changing_len_moves_the_note_after_a_short_gap`、`extreme_manual_start_after_a_glued_auto_note_stops_at_its_min_len`、`limits_overlap_in_order_across_short_gaps`、`manual_next_is_sent_back_when_the_glued_middle_is_at_its_min`、`random_inputs_keep_the_invariants`、`short_neighbors`、`segments::tests::many_vowel_parts_keep_every_segment_non_empty_at_the_min_len`、`proptests` の `solver_matches_the_time_map`
- [ ] **Step 7: 変異で確かめる**: 量の限りを外す、左右を入れ替える、面する端にも量の限りを当てる、手順 1 だけ古い下限にする、`has_fixed_end` を「すぐ後ろ」だけにする。 どれもテストが落ちる。 元に戻す
- [ ] **Step 8: `cargo test -p vox-model`、fmt、clippy を通してコミット**: `feat: 伸び縮みできない隣の音符を同じ長さのままずらす (#361)`

### Task 2: 操作の計画の範囲と、止まった原因を直す

**Files:**
- Modify: `crates/vox-core/src/timing_plan.rs`、`timing_plan_tests.rs`、`split_merge_plan_tests.rs`、`timed_playback_tests.rs`、必要なら `timing_plan_playback_tests.rs`

**Interfaces:**
- Consumes: Task 1 の `PlacementSolver`
- Produces: `TimingPlan` と `TimingStop` の形は変わらない。 `TimingStop::NextFixedByHand` が右端でも返る。 `NextNotStretchable` は右端だけになる

- 範囲の条件
  - `Operation` に、選んだ音符のない続く列の番号と、列ごとの置けずにいる手で決めた音符の一覧を持つ。 `first_broken` は、その列の手で決めていない音符の開始が M0 から動く最初の u も返す。 除外は doc の 2 つ (手で決めた音符の直後の**伸ばせる**音符、値の側へ戻るのに伴う動き。 開始と長さの両方を見る)
  - 「長さを M0 より縮めない」条件は、同じ続く列の後ろに、選んだ音符か手で決めた音符があれば当てない
  - `Beyond::pushed` に、新しい条件が破れた音符も入れる
- 原因: `next_side_stop` と `previous_side_stop` は、鎖をたどって先 (音符、長い間、曲の端) を求めてから決める。 決め方は doc の `### 理由の文の一覧` の表と箇条のとおり。 「付いて来られる」の後回しは、鎖の先の音符 (6・8 では間の向こうの音符) で見る

- [ ] **Step 1: 失敗するテストを書く** (`timing_plan_tests.rs`)
  - `c9_short_neighbors_do_not_stop_the_edit`: P1〜P10 の範囲と理由
  - `c10_a_gap_is_used_up_before_the_far_column_moves`: P7 の上限と、その 1 フレーム先で B が動かないこと。 P11 の下限と、そこでの配置
  - `c10_an_unstretchable_note_right_behind_a_hand_placed_note_is_not_pushed`: P12。 同じ配置で #1 が伸ばせる場合は、-40 を越えて動く
  - `c12_two_selected_columns_around_a_short_note_stop_the_right_edge`: P13
  - `c11_a_hand_placed_note_behind_short_notes_keeps_its_value`: P5 で、挟まる短い音符が 0・1・2 個。 範囲の両端で B の開始が 1440 のまま
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-core --lib timing_plan`
- [ ] **Step 3: 範囲の条件と原因を実装する**。 Step 1 を通す
- [ ] **Step 4: 素朴な照合を直す** (`p4_ranges_match_the_naive_search_*`): `holds` に新しい条件を、doc の文から書く。 `cause_fact` を、鎖をたどる doc の表のとおりに直す。 `check_advice` (文のとおりに音符を足すと範囲が広がる) は、本体では新しい文の指す音符 (「その音符まで」「その間の向こうの音符まで」) を足す形にする。 短い音符 (50 ms 以下) が 1〜2 個続く列を、総当たりの場面と乱数の曲に加える。 理由が返らない端が 0 件であることを assert する
- [ ] **Step 5: 落ちるテストを直す**。 落ちる見込み
  - `timing_plan_tests`: `p1_a_note_resolved_shorter_than_its_manual_len_can_grow_back`、`p1_move_stops_where_the_next_note_of_a_lengthened_note_is_at_its_min`、`p2_a_base_that_moves_a_displaced_note_allows_only_zero`、`p3_right_edge_does_not_push_the_head_of_a_later_column`、`p4_a_pulled_hand_placed_note_stops_at_its_value`、`p4_an_unstretchable_auto_next_or_a_fixed_song_end_allows_only_zero`、`p6_*`、`p7_*`、`p9_*` のうち短い隣と置けずにいる音符のもの、`j1_the_range_ends_before_a_note_jumps`、`j3_*`、`j4_*`、`j5_*`
  - `split_merge_plan_tests`: `m2_a_split_that_would_move_a_displaced_note_is_refused`、`m3_split_a_note_stretched_by_a_neighbor_writes_both_values`、`m5_*` (9 件)。 `m3` には、ずれただけの音符の分割 (端と境の出力時刻が変わらず、2 つに値が書かれる) を足す。 `m5_exhaustive` で、f177 の表の 1 種類のほかに結合できない配置が見つかったら、期待値を変えずに報告する
  - `timed_playback_tests::e1_timed_playback_matches_the_direct_plan`: 前提を満たす配置に直す
- [ ] **Step 6: 変異で確かめる**: 列の条件を外す、除外を伸ばせない音符にも当てる、長さの側の「値へ戻る」を外す、鎖を 1 個だけたどる。 どれもテストが落ちる。 元に戻す
- [ ] **Step 7: `cargo test -p vox-core`、fmt、clippy を通してコミット**: `feat: 短い隣を越えて動かせる範囲と、止まった原因を直す (#361)`

### Task 3: 理由の文と画面のテスト

**Files:**
- Modify: `crates/vox-app/src/messages.rs`、`crates/vox-app/src/app_tests/timing_drag.rs`、`crates/vox-app/src/app_tests/timing_nudge.rs`

**Interfaces:**
- Consumes: Task 2 の `TimingStop`
- Produces: `timing_stop_message` の 6 つの文

文 (一字も変えない)

| `TimingStop` | 文 |
| --- | --- |
| `PreviousNotStretchable` | 前の手で動かした音符が短すぎて伸び縮みできないため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。 |
| `NextFixedByHand` | 後ろに手で動かした音符があるため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。 |
| `PreviousAtMinimum` | 前の手で動かした音符が短いため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。 |
| `GapToNextMove` | 後ろの音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。 |
| `GapToNextRightEdge` | 後ろの音符との間が足りないため、これ以上動かせません。先に間の向こうの音符だけを選んで右へ動かすと動かせます。 |
| `GapToPrevious` | 前の音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。 |

- [ ] **Step 1: 失敗するテストを書く**
  - `messages.rs` の文の表と、`timing_drag.rs` の `R2`・`R3`・`R5`・`R6`・`R7`・`R8` を新しい文にする
  - `timing_drag.rs`: `c14_the_body_and_the_right_edge_pass_a_short_neighbor`。 A・短い c・B の配置で、本体と右端を 100 ms 動かし、ドラッグの途中で c と B が E1・E2 の位置に描かれる。 1 フレーム目の動きでも c がずれる
  - `timing_nudge.rs`: `c14_the_arrows_pass_a_short_neighbor`。 → 1 回で A と c が 10 ms ずれる
  - `timing_drag.rs`: `c13_a_carried_note_is_not_marked_and_comes_back`。 c と B に値が書かれず、手で直した印と白い線が付かない。 元に戻すと全部がもとの位置へ戻る。 A の「タイミングを元に戻す」でも戻る
- [ ] **Step 2: 失敗を確かめる** (文のテストが落ちる。 C13・C14 は、Task 1・2 が済んでいるので初めから通る。 そのときは、`resolve.rs` の「右へ動ける」を一時的に外して落ちることを確かめ、元に戻す)
- [ ] **Step 3: `messages.rs` の文を替える**
- [ ] **Step 4: 残りの落ちるテストを直す** (短い隣で止まる配置を使う `d12_*`、`d6_a_lengthened_note_stops_with_its_length`、`k5_*` など)。 理由 1〜14 のどれも、画面のテストから消さない。 1 は P13、3 の右端は P6 の配置を使う
- [ ] **Step 5: `cargo test -p vox-app`、fmt、clippy を通してコミット**: `feat: 動かせない理由の文を、短い音符の先にあるものを指す文にする (#361)`

### Task 4: 測定と文書

**Files:**
- Create: `docs/thoughts/2026-12-24-f177-measurement.md`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/0042-time-map-shape-and-voice-stretch.md`、既存の計測テスト (1 列に続く 3000 音符の曲を足す)

- [ ] **Step 1: 時間を測る**: release で、`resolve_time_map` と `plan_timing` を、既存の曲と、3000 音符が 1 列に続く曲 (長さ 200 ms と 110 ms) で、直す前 (Task 1 の前のコミット) と今で測る。 ほかの重い処理と同時に動かさない。 1 本 1 分程度に収める
- [ ] **Step 2: 手元の歌声で測る** (C17): 長さ 200 ms 以上の音符を 1 つずつ選び、本体と右端の動かせる量と理由を求める。 1 ms 未満で止まる理由に、1・2・4・5 がないことを確かめる。 計測コードはコミットしない。 記録には「歌声 1〜4」とだけ書く
- [ ] **Step 3: 記録と文書を書く**: f177 の `### 文書` に挙げた箇所を、すべて直す。 理由の文の表は、2 回目の設計の表と文が一字も違わないことを確かめる
- [ ] **Step 4: 検査**: `pwsh scripts/check-adr.ps1`
- [ ] **Step 5: コミット**: `docs: 短い隣の音符を一緒にずらす規則を文書に反映し、測定を記録する (#361)`

### Task 5: 発音位置の計画 (f123) を新しい規則で確かめる

Task 2 の後、Task 3 の前に行う。

**Files:**
- Modify: `crates/vox-core/src/onset_plan_tests.rs`。 テストが実装の誤りを示したときだけ `onset_plan.rs`

**Interfaces:**
- Consumes: Task 1 の `PlacementSolver`、f123 の `OnsetPlan`
- Produces: なし (公開の形は変わらない)

- [ ] **Step 1: 落ちる 2 件を直す**: `o7_a_displaced_note_behind_blocks_both_directions` と `o7_a_displaced_note_in_front`。 手で決めた音符が値の位置に置けずにいる配置を、新しい規則で起きるものに替える (例: 手で決めた 2 つの音符の間が最短まで縮んでも足りない配置)。 期待値は規則から手で計算する
- [ ] **Step 2: 隣と一緒にずれただけの音符のテストを足す**
  - `o7_a_carried_note`: A [1000,1400) 手 (1000,500)、c [1400,1440)、B [1440,1840) のように c がずれている配置で、c と B の線を前後へ動かした範囲が、境を 1 つずつ調べた結果と一致する
  - `o11_a_carried_note_keeps_its_ends_and_the_others`: 同じ配置で線を動かしても、外側の端、動かした境、ほかの音符の端が、押した時点の位置のままである。 c が出だしの終わりより短い場合と長い場合
- [ ] **Step 3: 総当たりの配置 (`brute_songs`) に、伸ばせない短い音符を挟んで一緒にずれている曲を加える** (`o7_every_movement_matches_the_direct_check`)
- [ ] **Step 4: 変異で確かめる** (元の実装で初めから通るテストは、`kept_timings` の比較を一時的に緩めて落ちることを確かめ、元に戻す)
- [ ] **Step 5: `cargo test -p vox-core`、fmt、clippy を通してコミット**: `test: 一緒にずれた音符の発音位置を動かすテストを加える (#361)`

## 検証項目とタスクの対応

| 検証項目 | タスク |
| --- | --- |
| C1〜C8 | Task 1 |
| C9〜C12 | Task 2 |
| C13〜C15 | Task 3 |
| C16 | f111・f164 は Task 1、f119・f120・f176 は Task 2、f121・f122 は Task 3、f123 (O7・O11) は Task 5 |
| C17、C18 | Task 4 |
