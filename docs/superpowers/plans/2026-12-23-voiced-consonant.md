# くっついた境の有声の子音を伸び縮みさせない時間マップ (f169 / #322) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** くっついた 2 つの音符の前の音符が伸び縮みするとき、境の手前の有声の子音を元の速さのまま、後ろの音符と一緒に動かす。

**Architecture:** 解析の F0 の谷から子音の始まりを見つける純粋な関数を、`time_map` の新しいモジュールに置く。 `layout` がくっついた境ごとに呼び、子音のうち母音の伸ばし部分にある長さ (C) を前の音符の材料に持たせる。 `segments` が P を決め、伸ばし部分の終わりの側を 1:1 にする。 位置と長さの解決 (`resolve`)、伸縮比、計画、キャッシュキーは変えない。 レンダラーは、作り直した声の終わりのつなぎの重みの形だけを、線形から二乗余弦に変える (実装中に、大きく縮めた場面で継ぎ目の基準を超えたため、設計を直した。 [判断の記録](../../thoughts/2026-12-23-rebuild-end-ramp-shape.md))。

**Tech Stack:** Rust (vox-model、vox-render、vox-core のテスト)、proptest

**Spec:** [f169](../specs/2026-12-23-f169-voiced-consonant.md)、見つけ方の正本は[design doc](../specs/2026-12-23-voiced-consonant-design.md) の `### 見つけ方`、区分の規則の正本は[土台の design doc](../specs/2026-12-22-phase3-time-foundation-design.md) の「音符の中の区分」

## Global Constraints

- 見つけ方は design doc の `### 見つけ方` の 4 つの手順、「範囲の数え方」、「有声でないフレーム」のとおり。 入力は解析のフレームの F0 と区別、音符の `src` だけ。 音高の編集、描いたカーブ、`timing.manual`、無音化は見ない
- くっついた境 (`src` の間が 0 フレーム) だけで探す。 短い間を挟む境では探さない
- `P = min(C, max(0, min(S, T) − K))`。 K は最短の長さを求めるときと同じ値 (`max(残す母音の長さ, 伸ばし部分の数)`)。 P は最後の伸ばし部分の終わりの側から取り、残り (S − P) に (T − P) を同じ比で配る
- 上限の既定値は 80 ms。 `TimeMapParams` の `Default` の 1 か所だけに置く。 0 と、長さの下限 (15 ms) 未満では、子音は見つからない。 ほかの数値は引数にせず、新しいモジュールの定数にする
- 音符の位置・長さ・2 つの印・伸縮比・範囲を外れたかは、どの入力でも上限 0 と完全に同じ
- `resolve.rs` の本番コード、vox-core の本番コード、計画、キャッシュキー、手法の版 (`psola-time-1`)、解析の手法の版、保存形式、画面は変えない。 vox-render の本番コードで変えてよいのは、`PsolaTimeRenderer` の `rebuild` の終わりのつなぎの重みと、そのコメントだけ。 今の経路の `PsolaRenderer` は変えない
- 終わりのつなぎの重み: 両端で傾きが 0、2 つの音の重みの和が常に 1。 作り直した声のすべての終わりに当てる (有声の子音の有無によらない)。 つなぎの始まりの位置と長さ、つなぎを入れない端、端数の量の規則、始まりの側の重み (線形) は変えない
- 既存のテストの期待値は変えない。 数値の既定値のテストに項目を加えるのと、構造体の新しい項目を埋めるのはよい。 合成した声に音高の谷ができて落ちるテストだけは、上限を 0 にして今の期待値のまま残し、報告に挙げる
- 品質の基準 (`SEAM_LIMIT`、半周期など) は緩めない。 満たさなければ止めて報告する (設計ステージに戻す)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 見つけた部分の名前は「有声の子音とみなす部分」。 「直前の子音とみなす部分」(間の中の無声の部分) の意味は広げない
- 上限のコマンド引数と試聴 (#240) は作らない
- コミットは `<種別>: <日本語の要約>` の形

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 名前と場所 | `TimeMapParams::voiced_consonant_max_ms: u32`。 見つける処理とほかの数値は `time_map/voiced_consonant.rs` |
| 80 ms の換算 | 解析のフレームの数は `ms / 5` の切り捨て (`Lengths::voiced_consonant_max_frames`、80 ms は 16)。 サンプル数は既存の四捨五入 (`Lengths::voiced_consonant_max`)。 フレームの数で始まりを決めた後、実際の `b` からサンプル数の上限より前へは出ないように切る |
| 境目が 2 つのフレームの境の中間 | 後ろへ寄せる (`(b + hop / 2) / hop`。 ほかの換算の四捨五入と同じ向き)。 前の音符の始まりと後ろの音符の終わりも同じ |
| 長さの下限の数え始め | 寄せた後のフレームの境から、フレームの数で比べる (3 以上) |
| 谷のある F0 の入力 | `fixture.rs` に、既存の `AnalysisFrames` の F0 をフレームの範囲ごとに書き換える `with_f0` を足す。 音のテストは、`SungPart::Vowel` を 200 Hz・180 Hz (40 ms)・200 Hz と続けて並べて作る |
| 前の結果との比べ方 | 規則を入れる前のコードで、F0 を乱数で変えた 400 場面の結果のハッシュを記録してコミットし、上限 0 で同じ値になることを確かめる。 上限 0 と既定の比較は proptest |
| 合成した声で谷ができるか | Task 3 で、品質テストの各場面を既定の上限と上限 0 で解決して区分を比べ、違う場面を報告に挙げる。 既存のテストが通るなら既定のまま、落ちるなら `render` に数値の組を渡せるようにして、そのテストだけ上限 0 にする |
| 重みの式とコメント | 今の線形の値 `x` (0〜1) に対して `0.5 − 0.5 cos(π x)`。 終わりの側だけに当てる。 `rebuild` の説明の「線形のつなぎ」を、始まりは線形、終わりは二乗余弦と書き分ける。 ほかの「線形」(小数の位置の補間など) は残す |
| 具体値と置き場所 | 各 Task に書く |

## Review Focus

- 解析のフレームの列より後ろまで続く音符、フレームが 0 個の解析 → panic せず、見つからない (Task 1)
- 前の音符が短い、または音源の長さで切られて空 → 探す範囲が空になり、見つからない。 後ろの音符が 1 フレームだけや空のときは、探す範囲は空にならず、前の音符の中で音高が戻れば見つかる (design doc の手順のとおり)。 どちらも panic しない (Task 1、Task 2 の proptest)
- 上限が `u32::MAX`、ホップが 1 や音源より長い → overflow せず、始まりは前の音符の始まりから 40 ms で止まる (Task 1、Task 2)
- 1 つの音符の両側に子音がある (A–B と B–C) → B の終わりの側だけが B の区分に効き、A の子音は B の出だしと一続きになる (Task 2)
- 境目の手前の有声のフレームの途中で境目が終わり、境目のあるフレームが無声 → 子音の後ろの端数の部分も 1:1 で、一続きの区分になる (Task 2)

---

### Task 1: 有声の子音を見つける

**Files:**
- Create: `crates/vox-model/src/time_map/voiced_consonant.rs`
- Modify: `crates/vox-model/src/time_map/params.rs`、`mod.rs` (`mod` の宣言)、`fixture.rs`

**Interfaces:**
- Produces:
  - `TimeMapParams::voiced_consonant_max_ms: u32` (既定 80)、`Lengths::voiced_consonant_max: u64`、`Lengths::voiced_consonant_max_frames: u64`
  - `pub(crate) fn voiced_consonant(frames: &AnalysisFrames, previous: SourceRange, next: SourceRange, lengths: &Lengths) -> Option<SourceRange>`。 呼ぶ側が `previous.end == next.start` を保証する。 返す範囲は [始まり, `previous.end`) で、空にならず、`voiced_consonant_max` より長くない
  - `fixture.rs`: `pub(crate) fn with_f0(frames: &AnalysisFrames, paints: &[(Range<usize>, f64)]) -> AnalysisFrames` (範囲の中の有声のフレームの F0 だけを順に書き換える)

フレームの数の定数 (フレームの間隔を 5 ms とみなす): 探す範囲の前 12・後ろ 5、前の音符の始まりから除く 8、後ろの音符の終わりから除く 2、前の窓 14、後ろの窓 14 (`m + 1` から `m + 15` の手前まで)、長さの下限 3。 深さの下限 40.0 セント、戻る割合 0.25。

手順 (`a`・`b`・`c` は前の音符の始まり・境目・後ろの音符の終わりを、最も近いフレームの境に寄せた番号):

1. `m` = [max(b − 12, a + 8), min(b + 5, c − 2)) の有声のフレームで F0 が最も低いもの (同じなら前)
2. 前の高さ = [max(m − 14, a), m) の最高、後ろの高さ = [m + 1, min(m + 15, c)) の最高。 深さ = min(前, 後ろ) − F0(m)。 40.0 未満なら `None`
3. 下の限界 = max(b − 上限のフレーム数, a + 8)。 `m` から前へ 1 フレームずつ見て、有声でないか、F0 が min(前, 後ろ) − 0.25 × 深さ 以上のフレームに達したら、その次が `q`。 先に下の限界に達したら `q` = 下の限界。 `m` が下の限界より前なら `q` = 下の限界
4. b − q が 3 未満 (負を含む) なら `None`。 min(q, m) から b までに有声でないフレームがあれば `None`
5. 始まり = max(q × hop, 境目 − `voiced_consonant_max`)

- [ ] **Step 1: 数値のテストを書く** (`params.rs`)。 既定値のテストに `voiced_consonant_max_ms == 80` を足す。 `voiced_consonant_max_is_converted_to_frames`: 48000 Hz で 3840 と 16、44100 Hz で 3528 と 16。 14 ms はフレームの数が 2、15 ms は 3、0 は 0 と 0
- [ ] **Step 2: 見つけ方のテストを書く** (`voiced_consonant.rs` の `tests`)。 基準の場面は、ホップ 5・1000 Hz、前の音符がフレーム [0, 60)、後ろの音符が [60, 120)、F0 は 6000、フレーム [52, 60) を 5900 に下げたもの。 期待は [260, 300)

| テスト | 場面と期待 |
| --- | --- |
| `finds_the_dip_before_a_touching_note` | 基準の場面 → 260 から。 谷が [52, 63) で境目の後ろまで続く場面でも 260 から。 最低点だけが境目の後ろ (フレーム 62 が 5890、[52, 62) が 5900) でも 260 から |
| `depth_boundary` | 谷を 5960 (深さ 40 ちょうど) → 見つかる、5960.5 → 見つからない。 前だけ・後ろだけを 5939 に下げて低い方で決まることも |
| `length_boundary` | 谷 [57, 60) (3 フレーム) → 285 から、[58, 60) → 見つからない |
| `search_range_boundary` | 1 フレームだけの最低点を 48・47、64・65 に置く。 範囲の外の最低点は選ばれない (範囲の中に別の浅い谷を置き、その結果になるか、見つからないこと)。 前の音符の始まりから 8 と 7、後ろの音符の終わりから 2 フレーム前とその 1 つ前も同じ |
| `window_boundary` | 前の高さになる唯一の高いフレームを m − 14 と m − 15 に、後ろの高さになるものを m + 14 と m + 15 に置く。 中なら見つかり、外なら見つからない |
| `steps_and_falls_are_not_consonants` | 上がるだけ・下がるだけの段差、下がらない境、下がったまま戻らない境 → 見つからない |
| `start_is_after_the_recovered_frame` | 深さ 100 で、谷の手前を 5975 (戻ったとみなす高さちょうど) → その次から、5974.5 → 谷の続きとみなし、さらに前から |
| `start_stops_at_the_limit` | 長い谷 [40, 60) (前の窓に高いフレームが入るよう `m` を選ぶ) → 上限 16 フレームの 220 から。 上限ちょうどの谷 [44, 60) は 220 から、[45, 60) は 225 から |
| `start_stops_40_ms_after_the_previous_start` | 前の音符が短く、谷が始まりの近くまで続く → 前の音符の始まり + 40 から |
| `first_of_equal_lowest_frames` | 同じ低さの谷が 2 つあり、間が戻る高さより上の場面 → 前の谷の始まりから |
| `edges_inside_a_frame` | 境目を 302 (フレーム 60 に寄る) と 303 (61 に寄る) に置いた始まりと、返す範囲の終わりが実際の境目であること。 ホップ 4 で境目がちょうど中間 → 後ろのフレームに寄る。 寄せた結果 80 ms を超える場面では、実際の境目 − 80 になる |
| `both_sample_rates` | 48 kHz (ホップ 240) と 44.1 kHz (ホップ 220) で、3 フレームの谷が見つかり、2 フレームの谷が見つからない。 `AnalysisFrames` のサンプルレートと `Lengths` をそれぞれの値で作る |
| `unvoiced_frames` | 途切れが `m` の直前 → 途切れの次から (長さが 3 以上のとき)。 `m` の直後 (境目の前)・境目の直前 → 見つからない。 始まりの直前 → 始まりは変わらない。 探す範囲・前の窓・後ろの窓のどれかに有声のフレームがない → 見つからない |
| `limit_below_the_minimum_finds_nothing` | 上限 0・14 ms → 見つからない、15 ms → 見つかり、長さ 15 |
| `degenerate_inputs_do_not_panic` | フレームが 0 個、音符が空、1 フレームの音符、フレームの列より後ろの音符、上限 `u32::MAX`、位置が `u64::MAX` の近く |

- [ ] **Step 3: 失敗を確かめる** `cargo test -p vox-model time_map::voiced_consonant` (スタブは `None` を返す) → 見つかるはずのテストが FAIL
- [ ] **Step 4: 実装する**。 番号の引き算は飽和か符号つきの広い整数で行い、panic しない
- [ ] **Step 5: 通ることを確かめる** `cargo test -p vox-model`、`cargo clippy -p vox-model --all-targets -- -D warnings`。 まだ本番から呼ばれないので、必要なら `#[cfg_attr(not(test), expect(dead_code))]` を付け、Task 2 で外す
- [ ] **Step 6: コミット** `feat: 音高の谷から有声の子音を見つける処理を加える (#322)`

---

### Task 2: 音符の中の区分

**Files:**
- Modify: `crates/vox-model/src/time_map/layout.rs`、`segments.rs`
- Test: 同じファイルの `tests`、`mod.rs` の `tests`、`fixture.rs`、`proptests.rs`

**Interfaces:**
- Consumes: Task 1 の `voiced_consonant`、`with_f0`、`Lengths` の 2 つの値
- Produces: `NoteLayout::vowel_keep: u64` (K)、`NoteLayout::voiced_consonant_len: u64` (C。 見つからなければ 0)

`layout_track` が、続く 2 つの音符の `src` の間が 0 フレームなら `voiced_consonant` を呼び、返った範囲と前の音符の `voiced_parts` の重なりの長さを `voiced_consonant_len` に入れる。 `push_note` は P を求め、最後の伸ばし部分の終わりの P を 1:1 にし、残りに `distribute_vowel` で T − P を配る。 最後の伸ばし部分の全体が P なら、その部分は配る対象から除く。 `vowel_totals` と `stretch_of` は変えない。

- [ ] **Step 1: 変更前の結果を記録する**。 `proptests.rs` に `voiced_limit_zero_matches_the_results_before_voiced_consonants` を足す。 `random_scene` の 400 場面 (短い間の上限は既定の 50) の有声のフレームの F0 を、別の乱数で 5 フレームごとに 5800〜6200 の間で変え、`Fnv` のハッシュを取る。 **区分の規則を変える前のコードで**値を記録し、`voiced_consonant_max_ms: 0` で比べる。 単独でコミットする (`test: 有声の子音の規則を入れる前の時間マップを記録する (#322)`)
- [ ] **Step 2: 失敗するテストを書く**。 基準の場面は 1000 Hz・ホップ 5、A [0, 300)・B [300, 600)・C [600, 900)、後ろに間 [900, 1200)、有声の音符、F0 6000、谷 [235, 300) (フレーム 47〜59、65 ms) を 5900

| テスト (場所) | 場面と期待 |
| --- | --- |
| `voiced_consonant_moves_with_the_next_note` (segments、C1) | B を +40: 区分は [0, 50) がずれ 0、[50, 235) が伸縮で出力 225、[235, …) がずれ +40 の 1:1 で B の出だしの終わり 350 まで一続き。 B を −40: 伸縮の出力 145、ずれ −40。 B の長さだけを +30 して B–C の境に谷を置く場面: B の伸縮だけが変わり、子音は C と同じずれ。 A と B の両方が `manual` を持つ組、フレーズの境をまたぐ境でも同じ |
| `the_segment_boundary_is_the_consonant_start` (segments、C1) | 1 フレーム (サンプル) 前の 234 が伸縮、235 が 1:1。 子音の始まりが A の出だしの中 (短い A) なら、出だしの後ろだけを数える |
| `short_notes_keep_the_vowel_first` (segments、C4) | design doc の `### 1:1 で写す長さ` の表の 4 行 (S・C・T と P・残りの母音)。 音符 1 つの材料と配置から区分を作って確かめる |
| `one_to_one_length_boundaries` (segments、C4) | min(S, T) − K が −1・0・1、C ちょうどとその前後。 T を最短から S + 100 まで 1 ずつ変え、P の変化が 1 以内で、P > 0 なら残りがもとも出力も K 以上 |
| `the_tail_of_the_last_vowel_part_is_one_to_one` (segments、C4) | 伸ばし部分が 2 つ (間に無声) で、P が最後の部分の一部・全体になる場面。 残りの部分が同じ比で伸縮し、長さ 0 の区分がない |
| `a_boundary_inside_a_frame_keeps_one_segment` (segments) | 境目がフレームの途中で、そのフレームが無声・有声のどちらでも、子音から B の出だしまでが一続き |
| `no_voiced_consonant_across_a_gap` (layout、C6) | 間が 0 なら `voiced_consonant_len` が 65、1 フレームなら 0 |
| `moving_both_notes_keeps_the_segments` (segments、C6) | A と B を同じ量だけ動かすと、A の区分が上限 0 と同じ |
| `the_boundary_at_the_time_is_used` (mod、C8) | 谷の手前の境を直した音符、谷の所で分割した 2 つ、結合した 1 つ。 前の 2 つは探し直した結果、結合は見つからない。 `muted` を片側・両側に付けても、`center.manual` と描いたカーブを変えても、区分が変わらない |

- [ ] **Step 3: proptest を広げる** (`proptests.rs`)。 `Scene` に、フレームごとの F0 (5500〜6500 のセント。 谷ができるよう、一定の値と 3〜16 フレームの下がりを混ぜる) と、有声の子音の上限 (0、14、15、1〜400、`u32::MAX`) を足す。 既存の不変条件 (T14) をそのまま確かめるほか、同じ場面の上限 0 の結果と `notes()` が完全に同じこと (C5)、`manual` のない場面と、もとの長さのままの音符の範囲の区分が上限 0 と同じこと (C6) を確かめる。 `extreme_manual_values_do_not_panic` に谷のある場面を加える
- [ ] **Step 4: 失敗を確かめる** `cargo test -p vox-model time_map` → 新しい区分のテストが FAIL
- [ ] **Step 5: 実装する**
- [ ] **Step 6: 通ることを確かめる** `cargo test -p vox-model`、`cargo test -p vox-render`、`cargo clippy -p vox-model --all-targets -- -D warnings`。 Step 1 のハッシュが変わらず、既存の期待値を変えていないこと
- [ ] **Step 7: コミット** `feat: くっついた境の有声の子音を伸び縮みさせない (#322)`

---

### Task 3: 終わりのつなぎの重み、音の確認、文書

**Files:**
- Modify: `crates/vox-render/src/time_render.rs` (`rebuild` とコメント)
- Modify: `crates/vox-core/tests/time_rendering_quality.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/0042-time-map-shape-and-voice-stretch.md` (b5ada9c で書いた分に足す)

**Interfaces:**
- Consumes: Task 2 の時間マップ、既存の `scene`・`with_notes`・`edited`・`render`・`seam_ratio_around`・`mismatched_samples`

歌声は、無音 200 ms、無声子音 40 ms、母音 400 ms (200 Hz)、40 ms (180 Hz)、400 ms (200 Hz)、無音 300 ms。 母音は 11520、谷の部品は [30720, 32640)、声の終わりは 51840。 `with_notes` で A [11520, 32640)・B [32640, 51840) を作る。 各テストは最初に、区分から求めた子音の長さが 720 から 3840 までにあり (見つからずに素通りしない)、上限 0 の結果と区分が違うことを確かめる。

「半周期」は、確かめる所の出力の声の、音高の周期の半分とする (移調なし 120、+200 は 106、−700 は 179)。 移調を合わせた B の位置は、波形の相関が周期の整数倍のずれを区別できないので、長さの変わらない B の終わりの下げの包絡で測ってよい。

- [ ] **Step 1: テストを直す** (C7。 作業ツリーの未コミットのテストから始める)
  - `a_voiced_consonant_moves_with_the_next_note_without_a_seam`: B の移動量を 89 から 12000 まで 331 ずつと、A の最短の長さの手前 (−16319) まで。 負の側は、浅い縮め方の不合格を通り抜けないよう 100 以下の刻みにし、−5459・−10779 を必ず含める。 端数が半周期 (120) の近くになる移動量 (周期 240 の倍数 + 119・120・121) も含める。 移調なしで、(1) 子音の始まりと B の始まりの継ぎ目が、元の声の母音の中 (上げ下げの 30 ms を除く。 谷を含む) の 2 階差の最大の `SEAM_LIMIT` 倍以下、(2) B の始まりの実際の位置が時間マップの位置から半周期以内、(3) 子音と B の出だしが、同じ 1 つのずれで写した元のサンプルとビット単位で同じ、(4) 母音の伸縮の区分の出力の終わりが期待の位置
  - `a_voiced_consonant_with_pitch_correction_has_no_seam`: A だけ・B だけ・両方の移調 (+200、−700)。 継ぎ目の基準は、A・B の移調の `seam_reference` と元の声の値の最も大きいもの。 位置は半周期以内。 変化量のつなぎ (境の前後 50 ms) の両端の継ぎ目も見る
  - `a_voiced_consonant_across_a_phrase_boundary_sounds_the_same`: フレーズの境をまたぐ組の音が、同じフレーズの組とビット単位で同じか、同じでなければ 1 つ目と 2 つ目の基準を満たす
  - `the_end_of_a_strongly_shortened_vowel_has_no_seam`: 上限 0 (有声の子音のない終わり) で、同じ歌声の A を −10000 から −16319 まで縮める。 100 以下の刻みで、−10059・−13449 を必ず含める。 伸縮の終わりの継ぎ目が基準を満たす
  - `the_limit_does_not_change_unaffected_audio` (C6): 時間の編集がない、全音符を同じ量だけ動かした、短い間を挟む、の 3 つで、既定と上限 0 の音 (どちらも同じレンダラー) がビット単位で同じ
- [ ] **Step 2: 失敗を確かめる** `cargo test -p vox-core --test time_rendering_quality` → 移調なし、フレーズの境、大きく縮めた終わりの 3 つが、継ぎ目の基準で FAIL (線形のまま)
- [ ] **Step 3: 重みのテストを `time_render.rs` に足し、失敗を確かめる**。 `the_end_of_a_rebuilt_voice_joins_with_a_smooth_ramp`: 作り直した部分の終わりのつなぎの出力が、作り直した声と相手の音を、literal の重み (長さ 240 の始まり・1/4・1/2・3/4・最後) で混ぜたものになる。 始まりの側は線形のまま。 2 つの音を直接取り出せる既存の補助がなければ、重みを求める小さな関数に分けて、その値を確かめる
- [ ] **Step 4: 実装する**。 `rebuild` の終わりの重みだけを変え、説明を直す
- [ ] **Step 5: 通ることを確かめる** `cargo test -p vox-render`、`cargo test -p vox-core --test time_rendering_quality`。 既存のテストの期待値は変えない。 通らないテストがあれば止めて報告する。 時間マップ側の検出力は、`push_note` の P を 0 にする変異と、1:1 の部分を 1 サンプルずらす変異で確かめ、元に戻す
- [ ] **Step 6: 既存の場面を調べる**。 既存の品質テストの場面で、既定と上限 0 の区分が違うものを報告に挙げる (前の報告で済んでいれば、その結果を引く)
- [ ] **Step 7: 文書を直す** (C11)。 f169 の `### 文書` に挙げた節だけを直す。 次の 1〜4 は b5ada9c にあるので、内容が今の設計と合うかを確かめ、5 と、4 の重みの形を足す
  1. `docs/spec.md` `### タイミング補正の共通ルール`: くっついた音符の境の手前で音高が一瞬下がる有声の子音も伸び縮みさせず後ろの音符と一緒に動かすことと、前の音符が短いときは母音を残すことを優先し子音も伸び縮みすること。 数値は書かない
  2. `docs/tech-spec.md` `### 時間マップ（TimeMap）`: 数値の組に `voiced_consonant_max_ms` (0 なら探さない)、言葉の定義の並び、見つけ方へのリンクと P の規則、1:1 で写すものの列挙
  3. `docs/glossary.md` `## 時間とテンポ`: 「時間マップの数値の組」「母音の伸ばし部分」の行と、「有声の子音とみなす部分」の行
  4. ADR 0042 の末尾の追記: 母音の伸ばし部分の中に 1:1 で写す部分ができること、作り直した声の終わりのつなぎの重みの形、それぞれの理由、f114 の試聴で確かめること。 本文は変えない
  5. `docs/tech-spec.md` `## レンダリングとキャッシュ` の「フレーズのレンダリング」: 作り直した部分の両端を「線形のつなぎ」とする記述の、終わりの側だけを新しい形に直す
- [ ] **Step 8: 検査** `pwsh scripts/check-adr.ps1`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
- [ ] **Step 9: コミット** `fix: 作り直した声の終わりのつなぎの折れ目をなくす (#322)` (本番コードとテスト)、文書は `docs: 作り直した声の終わりのつなぎの重みの形を書く (#322)`

## 検証項目と Task

| 検証項目 | Task |
| --- | --- |
| C2、C3 | 1 |
| C1、C4、C5、C9 | 2 |
| C6 | 2 (区分)、3 (音) |
| C7 (大きく縮めた終わりを含む)、C11 | 3 |
| C8 | 1 (有声でないフレーム)、2 (境の探し直し、無音化、音高の編集) |
| C10 | 2 と、全 Task の後の全クレートのテスト |
