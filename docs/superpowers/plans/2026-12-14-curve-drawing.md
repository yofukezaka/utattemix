# ピッチカーブの描き直し (f055) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 「カーブを描く」を ON にして音符の中をなぞると、なぞった区間の目標のピッチカーブがマウスの軌跡に置き換わる。 その区間は描いた形のまま鳴り、両端は前後のカーブへ 30 ms でつながる。 描いたカーブは、音符のメニューの「描いたカーブを消す」で消せる。

**Architecture:**
- vox-model: `Note::has_render_edit` を、描いたカーブを持つ音符でも真にする。
- vox-render:
  - 目標の関数は、まず f047 の式で区間の外の目標を求める。 そのうえで、描いた区間、続く区間の中心の差のつなぎ、区間の端の 30 ms のつなぎを順に当てる。
  - 範囲の端の規則に使うため、レンダリングの範囲を受ける版の関数を足す。
  - キャッシュキーに、描いたカーブを足す。
- vox-core: `DrawNoteCurve` (トランザクションで受ける) と `ClearNoteCurves` を足す。
- vox-app:
  - 「音符」の欄に、チェックボックス「カーブを描く」を置く。
  - `NoteSelectTool` に、カーブを描くモードを足す。
  - 音符のメニューに「描いたカーブを消す」を足す。

**Tech Stack:** Rust、egui/eframe 0.38、egui_kittest 0.38

**Spec:**
- feature doc: [docs/superpowers/specs/2026-12-12-f055-curve-drawing.md](../specs/2026-12-12-f055-curve-drawing.md)
- design doc の `## 合意要件` (16〜19、23、28、35): [docs/superpowers/specs/2026-12-12-phase2-manual-editing-design.md](../specs/2026-12-12-phase2-manual-editing-design.md)

## Global Constraints

- 原則 2: 描いたカーブのない部分は、今と同じ音で鳴る。 ヌルテスト N1〜N5 と f047 の R1〜R17 の期待値 (literal) は変えない (CD12)。
- 期待値の変更が許されるのは、下の「意図した変更のテスト」の表にあるテストだけである。 それ以外の既存テストが落ちたら、期待値を変えずに止めて報告する。
- テストの期待値は literal で書く。 本番コードの関数で計算しない。 境界を持つ振る舞いは、境界の両側の値で確かめる。
- 時間の換算は、音源のサンプルレートで次のとおりとする。 48 kHz では R = 1440、2R = 2880、ホップ 240 である。
  - 30 ms: `R = sample_rate * 30 / 1000` サンプル
  - 60 ms: `2R`
- 描ける音高の範囲は `center.base` ± 1200 セントである。 定数は vox-core の `NOTE_CENTER_RANGE_CENTS` (1200.0) を使う。
- 文言は「カーブを描く」と「描いたカーブを消す」とする。
- 保存形式は変えない (版 4 のまま)。
- Phase 2 の範囲を超えない。

## この計画で決めたこと (feature doc の `## 実装計画で決めること` への答え)

1. **コマンドの形**
   - `Command::DrawNoteCurve { track: TrackId, note: NoteId, points: Vec<(SourceFrame, Cents)> }`。 点の値は音高の絶対値 (セント)。
   - `Command::ClearNoteCurves { track: TrackId, notes: Vec<NoteId> }`。
   - `setting_target` は、`DrawNoteCurve` では `Some(track)` (トランザクションで受ける)、`ClearNoteCurves` では `None` (1 回の `apply` で使う) を返す。

2. **軌跡から点の列を作る**
   - マウスの出来事ごと (押下と各 Move) に 1 点を作る。 時刻と音高は次のとおり求める。
     - 時刻: その音符の有効なタイミングの範囲に x を収め、元音源時刻に変える。 変えた値を `round_to_hop` でホップの倍数に丸め、`[src.start, src.end − 1]` に収める。
     - 音高: `PitchAxis::y_to_cents(pos.y − area.top())` で求める。 半音には合わせない。
   - 点はツールが `BTreeMap<SourceFrame, Cents>` で持ち、同じ時刻は後の点で上書きする。 これで「最後になぞった値」になる。
   - Move のたびに、表の全点を持つ `DrawNoteCurve` を `update_transaction` で適用する。

3. **30 ms のつなぎの形**
   - 時刻で線形につなぐ (f047 の `lerp` と同じ形)。 フレームの時刻は `frame * hop` (サンプル) とし、距離はサンプルで測る。
   - 区間の端の窓は次のとおり。 ここで `s`・`e` は描いた区間の最初と最後の点、`r_first`・`r_last` はレンダリングの範囲の最初と最後のサンプル。
     - 終わりの側: `W1 = min(e + R, r_last)`、`W0 = W1 − R`。 `W0 < t ≤ W1` のフレームは、次の式で求める。 `outside(t)` は f047 で求めた区間の外の目標で、`drawn(t)` は描いた区間の目標 (中心音高の有効値 + 相対値)。
       - `base = (t ≤ e なら drawn(t)、そうでなければ drawn(e))`
       - `target = lerp(base, outside(t), (t − W0) / R)`
     - 普段は `W0 = e` になる。 範囲の端が近いときは、足りない分が区間の内側に入る (範囲の端の規則)。
     - 始まりの側も、左右を逆にして同じ式で求める。 `W0 = max(s − R, r_first)`、`W1 = W0 + R`、重みは `(t − W0) / R` で、`t = W0` のとき `outside(t)` になる。
   - つなぎの窓が触れてよいフレームは、次をすべて満たすものに限る。
     - 有声のフレーム。
     - 区間の端のフレームと同じ有声の区間にあるフレーム。 有声でないフレームが来たら、その先は打ち切る。 つなぎを有声の区間の端の手前まで縮めることはしない。 f047 も、有声でない側の端ではつながない。
     - レンダリングの範囲の内側のフレーム。
     - ほかの描いた区間と、下の線形の区間に入らないフレーム。
   - 間を線形につなぐ規則は次のとおり。
     - 同じフレーズにある、続けて並ぶ 2 つの区間 (前の区間の最後の点を `p`、次の区間の最初の点を `q` とする) を見る。 `p < frame * hop < q` のフレーム (間のフレーム) が 1 つ以上あり、`q − p ≤ 2R` なら、間のフレームを `lerp(drawn(p), drawn(q), (t − p) / (q − p))` にする。 `drawn` は、それぞれの区間の音符の中心音高の有効値 + 相対値である。
     - 間のフレームが 0 個の組は「続く区間」とする (下の 4)。
   - 求める順序は、f047 → 描いた区間 → 続く区間の中心の差 → 線形の間 → 区間の端のつなぎ、とする。 `outside(t)` は f047 の値を指す。

4. **続く区間の中心の差**
   - 続く区間が別の音符にあり、2 つの音符の中心音高の有効値 `cA` と `cB` が違うときに当てる。
   - 境 `b = B.src.start` の前後 `w = min(50 ms, A の長さ / 2, B の長さ / 2)` で、描いた区間の中のフレームの中心を `lerp(cA, cB, (t − b + w) / (2w))` にし、相対値を足す。 長さはサンプルで測る。
   - `cA` と `cB` が等しいときは何もしない。

5. **塊の比較 (f053 からの申し送りへの答え)**
   - `same_target_values` には、`curve_override` を加えない。 描いた区間は、塊の代表の音符からではなく、フレーズのすべての音符の `curve_override` から音符ごとに求めるので、塊の後ろの音符のカーブも無視されない。
   - 塊は、f047 の式 (区間の外の目標) だけに使う。 判断は docs/thoughts/2026-12-14-f055-plan-decisions.md に記録した。
   - `RenderKey` を塊の単位にする検討は、本 Issue では行わない (同じ記録)。

6. **範囲を受ける関数**
   - vox-render に、次の 2 つの関数を足す。
     - `pitch_shift_curve_in(phrase: &Phrase, frames: &AnalysisFrames, range: SourceRange) -> Vec<f64>`
     - `target_pitch_curve_in(phrase: &Phrase, frames: &AnalysisFrames, range: SourceRange) -> Vec<Option<Cents>>`
   - 今の `pitch_shift_curve` と `target_pitch_curve` は、範囲を `[0, frames.len() * hop)` にして新しい関数を呼ぶ形にし、挙動を変えない。 既存のテストは変えない。
   - `PsolaRenderer` は、`input.range` を渡して `pitch_shift_curve_in` を使う。
   - 表示 (`vocal_editor_view.rs` の `curve_cents`) は、レンダリングと同じ範囲を使う。 そのため、`plan_segments` の範囲の計算を公開の純粋関数に切り出し、計画と表示の両方から呼ぶ。 関数は `vox_render::phrase_render_range(phrases: &[Arc<Phrase>], index: usize, source_frames: FrameCount, sample_rate: u32) -> SourceRange` とする。 `plan_segments` の挙動は変えない。

7. **キャッシュキー**
   - `NoteKey` に `curve: Vec<Vec<(u64, u64)>>` を足す。 中身は区間ごとの `(frame, float_bits(cents))` の列で、`None` は空の列とする (f051 は空の `CurveOverride` を許さないので、区別できる)。

8. **「カーブを描く」の部品**
   - 「音符」の欄の最後 (揺れ・ふらつきのスライダーの下) に、チェックボックスとして置く。 チェックボックスの高さは 22 px、間隔は 6 px なので、`NOTE_SECTION_HEIGHT` は 128 から 156 にする。
   - 次のときは無効にする: 表示対象がない、または表示対象の音符が 0 個のとき。
   - 状態は `VocalEditorState.draw_curve: bool` (既定は false。 保存しない) に持つ。
   - 右ペインが「ガイド」のときは、`show_side_pane` の `SidePaneMode::Guide` の腕で false にする。
   - ON の間、ボーカル編集の右の領域の上では、ポインターを `CursorIcon::Crosshair` にする。

9. **描く操作の入り口**
   - `NoteSelectTool` にモードを足す。 `NoteSelectEnv` は `draw_curve: bool` と、x から「音符と元音源時刻」を求める情報を受ける。
   - ON のとき、押した点の時刻がどれかの音符の有効なタイミングの範囲にあれば (縦の位置は問わない)、その音符を描く対象にする。 範囲は `[start, end)` で、終わりは含めない。
   - 距離は、押した点からの縦横の距離 `hypot(dx, dy)` とし、4 px 以上でドラッグにする。 4 px 未満で離したらクリックとし、f051 のクリックの選択をそのまま行う。
   - ドラッグが始まったら (`can_begin`)、その音符だけを選び、起点にする。
   - ON の間は、音符の本体のドラッグで音高を変えない。 押した点の時刻がどの音符の範囲にもないときは、今のとおり範囲の選択になる。
   - 取り消し (Esc、フォーカスを失う、`CancelKind`) は、今の `NoteSelectTool` の取り消しの経路と同じ扱いにする。

10. **「描いたカーブを消す」**
    - `NoteMenuAction::ClearCurves` を、組 3 の「音高を元に戻す」の後に置く。
    - 有効かどうかは、`selected_notes_command` の試し適用 (`SelectedOperation::ClearCurves`) で決める。
    - 実行は `session.apply(Command::ClearNoteCurves { .. })` とする。

## 意図した変更のテスト

| テスト | 変更 |
| --- | --- |
| `crates/vox-model/src/analysis.rs` の `has_render_edit_is_false_for_gain_timing_and_unedited_notes` | 描いたカーブを持つ音符で真になる場合を、別のテストとして足す。 今の期待値は変えない。 このテストが描いたカーブを偽と確かめていれば、その 1 行だけを取り除き、新しいテストへ移す |
| `crates/vox-render/src/cache.rs` のキャッシュキーの単体テスト | `NoteKey` に `curve` が加わる。 キーの等しさの期待値は変えない |
| `crates/vox-app/src/app_tests/pitch_move.rs` の `LOW_WINDOW_HEIGHT` (296) | 欄が 28 px 高くなるので、テストの前提 (チェックボックスが音量のスライダーに重なる) を保つために窓の高さだけを改めてよい。 アサーションは変えない |
| `crates/vox-app/src/app_tests/scale_slider.rs` の `rf3_*` の窓の高さ | 同じ理由で、窓の高さの設定だけを改めてよい |
| `crates/vox-app/src/app_tests/pitch_move.rs` の `NOTE_MENU_LABELS` (pm8_* の 5 件) と、`split_merge_mute.rs` の `sm_note_menu_lists_the_f053_items_in_the_documented_order` | 音符のメニューに「描いたカーブを消す」が加わる (feature doc の `### 描いたカーブを消す`)。 「音高を元に戻す」の次に、この項目を足すことだけを許す。 ほかの項目と区切りは変えない (Task 5 の実装中に見つけ、計画を訂正した) |

`curve_override` を `Some` にしている既存のテストは、事前に調べた。 どれも、データの検査だけで、レンダリング・ジョブの数・音源との一致を確かめていない。 そのため、Task 1 で `has_render_edit` を変えても、期待値は変わらない見込みである。 対象のテストは次のとおり。
- vox-core の `command.rs` の `sm1_*` と `sm5_*`
- `recovery_tests.rs` の `ns15_*`
- `analysis_result.rs` の `ns14_*`
- vox-io の `project_tests.rs`

## Review Focus

1. 描いている途中で Undo、Esc、またはフォーカスを失ったとき、トランザクションが開いたまま残らない。
2. 有効なタイミングの範囲の右端ちょうどを押したときは描かない。 範囲の外になるので、範囲の選択になる。
3. 音符の長さが 30 ms より短い、または描いた区間が 1 ホップしかないとき、つなぎの窓が音符やフレーズの外へはみ出して panic しない。
4. 無音化した音符と、別のフレーズの隣の音符も、接していれば点が取り除かれる。 選択は変わらない。
5. 再生中に描いたときも、ドラッグの間の仮の版が再生に出る。 確定した後に、ジョブを出し直さない。

---

### Task 1: `has_render_edit` とキャッシュキー

**Files:**
- Modify: `crates/vox-model/src/analysis.rs` (`has_render_edit` とテスト)
- Modify: `crates/vox-render/src/cache.rs` (`NoteKey` とテスト)

**Interfaces:**
- Produces: `Note::has_render_edit` は、`curve_override.is_some()` でも真になる。 `RenderKey::new` は、描いたカーブの違いを区別する。

- [ ] **Step 1: 失敗するテストを書く**
  - `analysis.rs` に `cd8_has_render_edit_is_true_for_a_curve_override_only` を足す。 `curve_override` だけを持つ音符で真、`None` で偽になることを確かめる。
  - `cache.rs` に `cd8_curve_override_changes_the_key` を足す。 次の 3 つを確かめる。
    - 描いたカーブのない音符と、ある音符のキーが異なる。
    - 点の値が 1 つ違えば、キーが異なる。
    - 同じ点の列なら、キーが等しい。
    - 点の値の `-0.0` と `0.0` は、同じキーになる。
- [ ] **Step 2:** `cargo test -p vox-model cd8_` と `cargo test -p vox-render cd8_` を実行し、失敗することを確かめる。
- [ ] **Step 3:** 決めたことの 7 のとおり実装する。
- [ ] **Step 4:** `cargo test --workspace` を実行し、すべて通ることを確かめる (意図した変更の表のテスト以外は、期待値を変えない)。
- [ ] **Step 5:** コミットする。 メッセージは `feat: 描いたカーブを持つ音符をレンダリングの対象とキャッシュキーに入れる (f055)` とする。

### Task 2: 目標のピッチカーブに描いた区間とつなぎを入れる

**Files:**
- Modify: `crates/vox-render/src/target.rs`、`crates/vox-render/src/plan.rs`、`crates/vox-render/src/renderer.rs`、`crates/vox-render/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 の `has_render_edit`。
- Produces: `pitch_shift_curve_in`、`target_pitch_curve_in`、`phrase_render_range` (決めたことの 6)。

- [ ] **Step 1: 失敗するテストを書く (target.rs の `mod tests`)**
  - 前提は、今の補助 `frames_with`、`RATE = 48_000`、`HOP = 240` である。 R = 1440 サンプル (6 ホップ)。
  - `cd5_drawn_span_follows_center_and_ignores_scales`
    - 描いた区間の中のフレームの目標が `center.effective + 相対値` (点の間は線形補間) になる。
    - 中心を +300 すると、目標も +300 になる。
    - 揺れ・ふらつきの倍率が 0.0、1.0、2.0 のどれでも、描いた区間の中の目標は同じ。
  - `cd7_edge_ramp_reaches_outside_target_within_30ms`
    - 描いた区間の端と区間の外の目標の差が 200 セントのとき、端の外の 6 フレームでは、隣り合うフレームの差が 200 より小さい。
    - 7 フレーム目 (1680 サンプル) から外は、f047 の値と一致する。
    - 描いた区間の中のフレームは変わらない。
  - `cd7_ramp_stops_at_the_end_of_the_voiced_run`
    - 端から 3 フレーム先で有声が終わるとき、そこから先のフレームは触らない。
  - `cd7_ramp_moves_inside_when_the_render_range_is_near`
    - 範囲の最後のサンプルが、描いた区間の最後の点から 720 サンプル (3 ホップ) 先にあるとき、範囲の端のフレームの目標が f047 の値になる。
    - 足りない 3 ホップ分のつなぎは、区間の内側の端に入る。
  - `cd7_gap_of_60ms_is_joined_linearly` と `cd7_gap_longer_than_60ms_uses_two_ramps`
    - 2 つの区間の間が 2880 サンプルのときは、間が線形につながる。
    - 間が 3120 サンプルのときは、それぞれの端の 30 ms のつなぎになる。
  - `cd14_continuous_spans_match_the_unsplit_span`
    - 1 つの区間を `at − 1` と `at` で切った 2 つの区間を、接する 2 つの音符に持たせる (中心は同じ)。 目標が、切る前の 1 つの区間の目標と 1e-9 以内で同じになる。
  - `cd14_moved_continuous_span_blends_center_within_50ms`
    - 後ろの音符の中心だけ +200 すると、境の前後で隣り合うフレームの差が 200 より小さい。
    - 境から 50 ms (2400 サンプル) より外では、「中心の有効値 + 相対値」のままである。
  - `cd15_cross_phrase_edges_return_to_f0_at_the_boundary`
    - フレーズの最後の音符が境まで描かれ、範囲の端が境にあるとき、範囲の端のフレームの変化量が 0 になる。
  - `phrase_render_range_matches_plan_segments`
    - 次の 3 つの場合で、レンダリングするフレーズごとに、`phrase_render_range` が `plan_segments` の範囲と等しいことを確かめる。
      - 隣のフレーズとの隙間が 40 ms 未満のとき
      - 隙間が 0 のとき
      - 編集したフレーズが続くとき (`cursor` が効く場合)
  - 範囲を受けない今の関数の既存テストは、すべてそのまま通ること。
- [ ] **Step 2:** `cargo test -p vox-render` を実行し、新しいテストが失敗することを確かめる。
- [ ] **Step 3:** 決めたことの 3〜6 のとおり実装する。
  - `phrase_render_range` は `plan.rs` から切り出す。 `plan_segments` の既存のテストは変えない。
  - `PsolaRenderer::render` が `pitch_shift_curve_in` を使うようにする。
- [ ] **Step 4:** `cargo test --workspace` を実行し、すべて通ることを確かめる。 R1〜R17 と N1〜N5 の期待値を変えていないこと。
- [ ] **Step 5:** コミットする。 メッセージは `feat: 描いた区間と 30 ms のつなぎを目標のピッチカーブに入れる (f055)` とする。

### Task 3: `DrawNoteCurve` と `ClearNoteCurves`

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/note_edit.rs`

**Interfaces:**
- Produces: 決めたことの 1 のコマンド。 `note_edit::draw_note_curve(analysis, note, points, timebase) -> Option<VocalAnalysis>` を置き、`split_curve` を再利用する。

- [ ] **Step 1: 失敗するテストを書く (`command.rs` のテスト。 補助は `pm_note`、`curve_of`)**
  - `cd1_points_are_relative_to_the_effective_center_and_clamped`
    - `center.base` が 6000 で、手動値が 6100 のとき、7200 の点は相対値 1100、7201 の点は 7200 に寄せて 1100、4800 の点は -1300、4799 の点は -1300 になる。
  - `cd1_points_outside_src_are_dropped_and_two_are_required`
    - `src.start − 1` と `src.end` の点は捨てる。 `src.start` と `src.end − 1` の点は残す。
    - 残りが 1 点なら `None`、2 点なら `Some`。
    - 同じ時刻の点が 2 つあれば、後の点を残す。
    - NaN を含めば `None`。
  - `cd1_old_points_within_30ms_are_cut`
    - 新しい区間が [10000, 12000] のとき、取り除く範囲は [8560, 13440] になる。
    - 今の区間 [8000, 9000] は、8559 に補間の点を持って切れる。
    - 今の区間 [13000, 14000] は、13441 から始まる。
    - 今の区間 [8000, 8559] は変わらない。 取り除く範囲の外なので、切らない。
  - `cd1_touching_neighbours_are_trimmed_and_others_are_not`
    - 接する前後の音符 (無音化したもの、別のフレーズのものを含む) の点は、取り除く範囲の分だけ消える。
    - 1 サンプル離れた音符の点は、消えない。
    - 区間がすべて消えた音符は、`curve_override` が `None` になる。
    - 選択は変えない。
  - `cd1_result_keeps_curve_override_invariants`
    - 結果のすべての音符が、`CurveOverride::new(spans, src)` で作り直せる。
  - `cd1_draw_note_curve_is_accepted_by_a_transaction`
    - `update_transaction` を 2 回 (区間を広げる) 行ってから `commit` すると、履歴が 1 段になる。
  - `cd2_clear_note_curves_clears_and_returns_none_without_curves`
- [ ] **Step 2:** `cargo test -p vox-core cd1_ cd2_` を実行し、失敗することを確かめる。
- [ ] **Step 3:** feature doc の `### コマンド` のとおり実装する。
  - 取り除く範囲の切り方は、前の側を `split_curve(curve, a − R)` の前側、後ろの側を `split_curve(curve, b + R + 1)` の後ろ側とする。 取り除く範囲に丸ごと入る区間は捨てる。
  - 「接する」は、`MergeNotes` と同じく、フレーズをまたいで平らに並べた列の前後で、`src.end == src.start` の音符とする。
  - 結果が変わらなければ `None` を返す。
- [ ] **Step 4:** `cargo test --workspace` を実行し、すべて通ることを確かめる。
- [ ] **Step 5:** コミットする。 メッセージは `feat: 描いたカーブを置き換えるコマンドと消すコマンドを加える (f055)` とする。

### Task 4: 音への反映のテスト

**Files:**
- Test: `crates/vox-core/tests/psola_quality.rs`、`crates/vox-core/src/render_playback_tests.rs`、`crates/vox-core/src/null_tests.rs`

**Interfaces:**
- Consumes: Task 1〜3。

- [ ] **Step 1: テストを書く**
  - CD6 `cd6_drawn_span_meets_the_f0_limit`
    - 描いた区間の中のうち、両端から 30 ms を除くフレームで、`f0_error_median` が `F0_LIMIT` 以下であることを確かめる。 R1 と同じ測り方にする。
  - ジョブの数を確かめるテストでは、基準を取る前に、動いているジョブの結果がすべて届くまで待つ。 #110 の VA2 と同じ理由で、待たないと、範囲が重なったジョブが出ず、テストが誤って合格する。 次の CD8・CD9・CD15 のどれにも、この規則を当てる。
  - CD8 `cd8_a_curve_only_phrase_renders_and_same_curves_reuse_the_result`
    1. カーブ A を描き、ジョブが出ることを確かめる。 結果が届くまで待つ。
    2. カーブ B を描き、ジョブが増えることを確かめる。 結果が届くまで待つ。
    3. Undo で A に戻す。 キャッシュに当たるので、ジョブが増えないことを確かめる。
    - 同じ版を 2 回適用する形にはしない。 2 回目のコマンドは `None` になるので、キャッシュを確かめられない。
  - CD9 `cd9_clearing_curves_plays_the_source`
    - `ClearNoteCurves` の後は、ジョブを出さずに音源とビット単位で同じ出力になる。 確かめ方は f054 の VA2 と同じで、基準は描いたときのジョブの結果を待ってから取る。
  - CD7 `cd7_range_edge_has_no_step_in_playback`
    - 描いた区間がフレーズの最後の音符の終わりまであり、その先も有声が続くとき、再生の出力で範囲の端の前後の F0 に段差がない。 前後 30 ms の F0 の、隣り合う測定点の差が 200 セントより小さいことを確かめる。
  - CD15 `cd15_cross_phrase_boundary_has_no_step` と `cd15_previous_phrase_key_changes_only_when_its_points_are_removed`
    - 別のフレーズにある 2 つの音符を、それぞれ境まで描く。 再生の出力で、境の前後に段差がない。
    - 後ろの音符だけを描き直したとき、前のフレーズのジョブは、隣の音符の点が取り除かれたときだけ出る。 2 つの場合を確かめる。
      - 点が取り除かれる場合: 境から 30 ms 以内に点がある。 前のフレーズのジョブが出る。
      - 点が取り除かれない場合: 境から 30 ms 以内に点がない。 前のフレーズのジョブが出ない。
    - どちらも、描き直す前に、前のフレーズのジョブの結果が届くまで待ってから基準を取る。 前のフレーズのジョブを数えるには、`rendered_ranges` か、ジョブの範囲で数える。
  - これらのテストは、Task 1〜3 の後に書くので、最初から通ることがある。 そのときは、変異で落ちることを確かめる。 変異は次の 3 つとする。
    - `has_render_edit` から描いたカーブの条件を外す。
    - 描いた区間で f047 の式を使う。
    - キャッシュキーから `curve` を外す。
- [ ] **Step 2:** `cargo test --workspace` を実行し、すべて通ることを確かめる。 変異の確認を報告に貼る。
- [ ] **Step 3:** コミットする。 メッセージは `test: 描いたカーブが音に反映されることを確かめる (f055)` とする。

### Task 5: vox-app の「カーブを描く」、描く操作、メニュー

**Files:**
- Modify: `crates/vox-app/src/note_section.rs`、`vocal_editor.rs`、`note_select_tool.rs`、`app.rs`、`app/input.rs`、`app/note_ops.rs`、`note_menu.rs`、`vocal_editor_view.rs`
- Test: `crates/vox-app/src/app_tests/curve_draw.rs` (新規。 `app_tests.rs` に登録する)

**Interfaces:**
- Consumes: Task 2 の `target_pitch_curve_in` と `phrase_render_range`、Task 3 のコマンド。

- [ ] **Step 1: 失敗するテストを書く**
  - CD3
    - `cd3_draw_curve_starts_off_and_is_not_saved`: 起動直後、新規、開く、作り直し (再起動) のどれでも OFF である。 前例は `snap_to_semitone` のテスト (`app_tests/pitch_move.rs:106` 付近)。
    - `cd3_switching_to_guide_turns_it_off`: 「ガイド」に切り替える前は ON、切り替えた後は OFF である。
    - `cd3_disabled_without_notes`: 音符が 0 個のときは無効、1 個のときは有効である。
  - CD4
    - `cd4_dragging_inside_the_note_time_draws_and_selects_it`: 本体の外の縦の位置から右へなぞると、描いた値の目標になり、その音符だけが選ばれる。
    - `cd4_trajectory_stops_at_the_note_end`
    - `cd4_press_outside_note_time_selects_a_range`: 右端ちょうどを押した場合も含む。
    - `cd4_off_drag_moves_the_pitch`
    - `cd4_three_px_is_a_click_and_four_px_draws`
  - CD10 `cd10_one_drag_is_one_undo_step` と `cd10_clear_curves_is_one_undo_step`
  - CD11 `cd11_curve_shows_drawn_values_during_and_after_the_drag`: 表示の目標の値で確かめる。
  - CD9 `cd9_clear_curves_menu_is_enabled_only_with_a_curve`: 描いたカーブを持つ音符が 0 個と 1 個の場合を確かめる。
  - Review Focus 1 `rf1_cancel_while_drawing_leaves_no_open_transaction`: Esc とフォーカスを失った場合を確かめる。
- [ ] **Step 2:** `cargo test -p vox-app cd` を実行し、失敗することを確かめる。
- [ ] **Step 3:** 決めたことの 2、8、9、10 のとおり実装する。 表示は、決めたことの 6 の範囲を使う。
- [ ] **Step 4:** `cargo test --workspace` を実行し、すべて通ることを確かめる。 意図した変更の表の窓の高さ以外は変えない。
- [ ] **Step 5:** コミットする。 メッセージは `feat: 「カーブを描く」でピッチカーブをなぞって描き直せるようにする (f055)` とする。

### Task 6: 文書

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1:** feature doc の `### 文書` のとおりに改める (CD13)。
  - spec.md の「ピッチカーブ編集」の行。
  - tech-spec の `## ボーカル処理（ピッチシフト・時間伸縮）` と `## レンダリングとキャッシュ`。 決めたことの 3〜7 を書く。
  - glossary の「カーブを描く」、`DrawNoteCurve`、`ClearNoteCurves`、`Note::has_render_edit` の行。
- [ ] **Step 2:** `cargo test --workspace` を実行する。
- [ ] **Step 3:** コミットする。 メッセージは `docs: ピッチカーブの描き直しを spec・tech-spec・glossary に反映する (f055)` とする。
