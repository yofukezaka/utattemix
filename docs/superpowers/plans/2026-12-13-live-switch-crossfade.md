# f049: 再生中の切り替えのクロスフェード 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 再生中にエンジンが新しい再生用スナップショットを使い始めるとき、新旧を 10 ms だけ同時に鳴らし、中身が変わった要素と変わった係数 (音量・パン・ミュート・ソロ) だけを線形に切り替える。 同じ中身の要素は新しい方のサンプルをそのまま出す。

**Architecture:** vox-engine の `Engine` が切り替えの状態 `LiveSwitch` (古いスナップショット、経過の出力のフレーム数、長さ、次に続く出力のフレーム) を持つ。 `Mixer` は同じレートのトラックをフレームごとに新旧で比べて混ぜ、`ResamplerBank` はリサンプラーの入力の段 (トラックのレート) で新旧を混ぜて、出力の段で係数を線形に変える。 切り替えの途中に届いたスナップショットは今の `candidate` で待たせる。

**Tech Stack:** Rust (edition 2024)、assert_no_alloc、arc-swap、rtrb

**Spec:** [docs/superpowers/specs/2026-12-12-f049-live-switch-crossfade.md](../specs/2026-12-12-f049-live-switch-crossfade.md) (Issue #102)。 design doc: [2026-12-12-phase2-render-foundation-design.md](../specs/2026-12-12-phase2-render-foundation-design.md)

## Global Constraints

- オーディオコールバックの中でメモリの確保・解放をしない (assert_no_alloc)。 古いスナップショットは回収スレッドへ送る (コールバックの中で解放しない)
- 切り替えのないトラック (新旧で中身も係数も入力の版番号も変わらないトラック) と、切り替えの終わった後の出力は、今の経路とビット単位で同じにする
- 端の値を線形の式に任せない。 経過 0 のフレームは旧のサンプル・旧の係数そのもの、経過が長さ以上のフレームは今の (新しいものだけの) 経路、同じ中身のフレームは新しいサンプルそのものを使う分岐をコードに書く (`a * (1 − t) + b * t` は t = 0、1 でもビット単位で端と一致するとは限らないため)
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- `## 以前の feature からの意図した変更` の表に挙げたテスト以外の既存テストの期待値 (literal) を変えない (X11)。 表にないテストが失敗したら、そのテストを書き換えずに作業を止めて報告する
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 切り替えの間に持つ状態の形 | `Engine` に `switch: Option<LiveSwitch>` を加える。 `struct LiveSwitch { previous: Arc<PlaybackSnapshot>, elapsed: u64, length: u64, next_position: u64 }`。 `elapsed` は切り替えの始まりから混ぜた出力のフレーム数、`length` は `crossfade_frames(output_rate)` (出力のレート ÷ 100 の切り捨て)、`next_position` は次に混ぜる出力のフレーム番号 (再生位置の連続を見る)。 待っている次のスナップショットは今の `candidate` をそのまま使う (切り替えの間は採用しない) |
| 新旧の係数を求める場所 | 係数は今のとおり UI 側で求めた `TrackMix` の `left_gain`・`right_gain` を新旧のスナップショットから読む。 新旧のトラックの組は、ミキサー (`Mixer::add_track`) とリサンプラーの置き場 (`ResamplerBank::mix_track`) が、新しいトラックの `TrackId` で古いスナップショットの `tracks` を線形に探して作る (確保なし)。 組にするのは、識別子・入力の版番号・サンプルレート・チャンネル数がすべて同じトラックだけ。 それ以外 (追加・削除・版番号の違い) は新しい方だけを鳴らす |
| 切り替えを始める条件 | 採用のとき、再生中 (`transport.is_playing()`) で、新しいスナップショットのいずれかのトラックが古いものと組になり、`TrackPlayback::needs_crossfade(previous)` が真のとき。 偽 (係数が同じで、重なる要素がすべて同じ中身) なら今のとおりすぐに採用し、古いものを回収スレッドへ送る (切り替えを持たない。 `realtime_tests` の満杯の保留の場所のテストのように、中身の同じ差し替えを続けても次々に採用される) |
| 新旧の要素を比べる方法 | フレームごとに比べる。 `TrackInput::same_content_at(&self, previous: &TrackInput, index: u64) -> bool` が、元音源時刻のフレーム `index` を覆う要素を新旧それぞれ二分探索 (`element_index`) で探し、両方なし → 真、片方だけ → 偽、両方あり → `PlaybackSegment::same_content`。 切り替えの間 (最長 3840 フレーム = 384000 Hz ÷ 100) だけ行うので、要素の境ごとにまとめない。 切り替えを始めるかの判定 `needs_crossfade` は、要素の列の範囲を 2 本の指で突き合わせ、重なる区間に中身の違う組があるか、片方だけが覆う区間があるかを見る |
| 混ぜ方 (同じレートのトラック) | 出力のフレーム k (切り替えの中の通し番号 e = `elapsed + k`) について、t = e as f32 / length as f32。 e = 0 なら旧のサンプル × 旧の係数、e ≥ length なら今の経路 (新しいサンプル × 新しい係数)。 その間は、サンプルが同じ中身なら新しいサンプル、違えば `old * (1.0 − t) + new * t`。 係数が同じなら新しい係数、違えば `g_old * (1.0 − t) + g_new * t`。 出力には `sample * gain` を足す |
| 混ぜ方 (リサンプルするトラック) | 中身はリサンプラーの入力の段で混ぜる。 リサンプラーに `crossfade_from: Option<u64>` (入力の窓の始まりのソースのフレーム) を持たせ、切り替えの間に最初にそのトラックを混ぜるとき、その時点の `next_source` (まだ入力していない最初のソースのフレーム) を入れる。 入力の窓は `[crossfade_from, crossfade_from + crossfade_frames(track_rate))`。 `fill` で新しい入力を書いた後、窓の中のフレーム i について、同じ中身でなければ旧の入力 (`TrackInput::of(previous)` の `index_at`・`frame_at`。 フェードと開始位置補正は版番号が同じなので新旧で同じ) と `old * (1 − t) + new * t` (t = (i − crossfade_from) / 窓の長さ。 i = crossfade_from は旧そのもの) で混ぜる。 係数はリサンプラーの出力の段で、同じレートのトラックと同じ式で、出力のフレームの経過 (`elapsed`) から t を求めて線形に変える。 リサンプラーは作り直さず、新旧で共有する |
| トラックのレートと出力のレートの経過のそろえ方 (リサンプラーの遅延を含む) | 係数は出力のレートで、切り替えの始まりの出力のフレームから数える。 中身は入力のレートで、`next_source` から数える。 リサンプラーの入力は、遅延とブロックの分だけ出力より先に進んでいるため、`scale_rounded(from, …)` で始まりを決めると、最初に入力するフレームの重みが 0 より大きくなり段差になる。 そのため入力の窓の始まりは `next_source` とする。 窓が出力の 10 ms より後まで続くことがあるので、切り替えを終えるのは「`elapsed ≥ length`」かつ「`ResamplerBank::crossfades_settled()` が真 (どのリサンプラーも、窓を持たないか、`next_source ≥ 窓の終わり`)」のときとする。 トラックの終端に達して入力が進まなくなったリサンプラーは、`mix_track` で `from ≥ end` を見たときに窓を消す |
| 切り替えを終える場面 | (1) 上の 2 つの条件がそろったとき (コールバックの終わりで判定)。 (2) シーク・停止・一時停止 (`apply_transport` の `Seek`・`Stop`・`Pause`)。 (3) コールバックの終わりで再生していない (終端に達して止まった)。 (4) ループの折り返し: チャンクの `from` が `next_position` と違えば、そのチャンクを混ぜる前に終える (シークも同じ形で拾える)。 (5) `ResamplerInputOverflow` の巻き戻し。 (6) `set_output_rate`・`restore_transport` (コールバックの外)。 終えるときは `ResamplerBank::end_switch()` で全リサンプラーの `crossfade_from` を消し、`previous` を回収スレッドへ送る。 送る場所がなければ (`free_room() < 1`)、`elapsed = length` にして混ぜ方を新しいものだけにしたまま `switch` を残し、次のコールバックの初めに送り直す (その間 `candidate` は採用しない) |
| 一時停止の扱い | feature doc は一時停止の途中の切り替えを定めていない。 停止と同じく切り替えを終える (feature doc が一時停止中を「再生していないとき」として停止と同じに扱うため)。 判断を `docs/thoughts/2026-12-13-f049-pause-ends-switch.md` に記録する |
| X3 の「丸めの誤差」の許容量 | 一定の値 x の入力で、隣り合う出力のフレームの差の上限を `|x| × |g_new − g_old| ÷ length + 4.0 × f32::EPSILON × |x| × max(|g_old|, |g_new|)` とする (k = 4: `g_old * (1 − t)`・`g_new * t`・その和・x との積の 4 回の丸めで、それぞれ最大 0.5 ulp。 余裕を見て 1 回 1 ulp とする)。 テストでは数値を literal で書く (例: x = 0.5、g_old = 1.0、g_new = 0.5、length = 480 なら `0.5 * 0.5 / 480.0 + 4.0 * f32::EPSILON * 0.5`) |
| 意図した変更の表のテストの名前 | `## 以前の feature からの意図した変更` の表を参照 |
| 各検証項目を確かめる手段・置き場所 | すべて `cargo test`。 新しいテストは `crates/vox-engine/src/engine/live_switch_tests.rs` (engine.rs の末尾に `#[cfg(test)] mod live_switch_tests;` を足す) と、`snapshot.rs` の `mod tests`。 X12 は文書の確認 (Task 4 の手順で `grep`)。 各タスクのテスト名を参照 |

### 名前 (glossary に加える)

| 用語 | コード上の名前 |
| --- | --- |
| 再生中の切り替え | `LiveSwitch` (`Engine::switch`) |
| 切り替えの長さ | `crossfade_frames` (サンプルレート ÷ 100 の切り捨て) |
| 切り替えが要るか | `TrackPlayback::needs_crossfade` |
| フレームの同じ中身 | `TrackInput::same_content_at` |

## 以前の feature からの意図した変更

| テスト | 変える形 |
| --- | --- |
| `crates/vox-engine/src/engine/mix_tests.rs` の `a_swap_that_only_changes_the_gains_keeps_the_resampler` | 差し替えの後の読み出しを `read(256)` から、切り替えの 480 フレームを読み捨てた後の `read(256)` に変え、その最後のフレームで係数 0.5 を確かめる (期待値 0.25 と許容 1e-3 は変えない) |
| `crates/vox-core/src/playback_tests.rs` の `p1_mute_and_pan_applied_between_callbacks_sound_from_the_next_callback` | ミュート・その解除とパンの変更の後に、切り替えの 480 フレームを読み捨ててから `read_stereo(256)` で確かめる (期待値は変えない) |
| `crates/vox-core/src/playback_tests.rs` の `p1_volume_applies_to_the_next_callback_and_undo_restores_it` | 音量の変更と Undo の後に、切り替えの 480 フレームを読み捨ててから確かめる (期待値は変えない) |
| `crates/vox-core/src/playback_tests.rs` の `p6_a_transaction_update_applies_from_the_next_callback` | トランザクションの仮の版でのミュート (再生中の係数の変更) と、その破棄の後に、切り替えの 480 フレームを読み捨ててから確かめる (期待値は変えない) |
| `crates/vox-core/src/playback_tests.rs` の `p3_editing_while_playing_never_allocates_in_the_callback` | 各操作の後の読み出しを、切り替えが終わって次の版が採用されるまでの長さ (480 フレーム以上。 例: `rig.read(256)` を 3 回) にする。 確保の検出と `resampler_count` の期待値は変えない |
| `crates/vox-engine/src/engine/segment_list_tests.rs` の `s10_a_rendered_element_is_freed_on_the_reclaim_thread` | 差し替えの後に、切り替えの 480 フレームを読んでから解放を待つ (古い版は切り替えが終わるまで持つため)。 期待値は変えない |

- 書き換えたテストの名前の `next_callback` は変えない (名前を変えると、どのテストを書き換えたかを追えなくなるため。 コメントで「切り替えの 10 ms の後」と書く)
- feature doc の表にある f048 の S5・S7 (`crates/vox-core/src/render_playback_tests.rs`) は、`play_from_the_start` が終端まで読んで止まった後に差し替えるので、停止中の差し替え (切り替えない) になり、書き換えない見込み。 失敗したら書き換えずに報告する

## Review Focus

1. 端の値: 経過 0 のフレームが旧そのもの、経過 length のフレームが新しいものだけの出力とビット単位で同じ (X2・X3)。 線形の式で端を作っていないこと
2. 切り替えの途中に届いたスナップショット: 同時に鳴るのが 2 つの版までで、今の切り替えが終わった次のコールバック以降に次の切り替えが始まる (X7)
3. リサンプルするトラックの入力の窓の始まりが `next_source` で、窓が終わるまで古いスナップショットを手放さない (X8)
4. コールバックの中の確保・解放 (X9)。 回収スレッドへの送り口が満杯のときに古いスナップショットを手放さない
5. 中身の同じ差し替えは切り替えを始めない (`needs_crossfade` が偽) — 既存の `realtime_tests` の満杯の保留の場所のテストが変わらずに通る

---

### Task 1: vox-engine — 切り替えの判定の部品 (snapshot.rs)

**Files:**
- Modify: `crates/vox-engine/src/snapshot.rs`

**作るもの:**
- `pub(crate) fn crossfade_frames(sample_rate: u32) -> u64` (= `sample_rate / 100` の切り捨て)
- `TrackInput::same_content_at(&self, previous: &TrackInput<'_>, index: u64) -> bool` (`## 実装計画で決めること への回答` の「新旧の要素を比べる方法」)
- `TrackPlayback::needs_crossfade(&self, previous: &TrackPlayback) -> bool`: 識別子・入力の版番号・サンプルレート・チャンネル数のどれかが違えば偽 (組にならない)。 同じなら、`left_gain`・`right_gain` のどちらかがビット単位で違うか、要素の列に中身の違う重なり (または片方だけが覆う区間) があれば真。 `Arc::ptr_eq` で列が同じなら列の比較を省いてよい

**テスト (`snapshot.rs` の `mod tests`):**
- [ ] `crossfade_frames_is_a_hundredth_rounded_down`: 48000 → 480、44100 → 441、8001 → 80、99 → 0、100 → 1
- [ ] `same_content_at_compares_the_elements_covering_the_frame`: 新 `[0,3) Source / [3,5) Rendered A / [5,8) Source`、旧 `[0,3) Source / [3,5) Rendered B / [5,8) Source` で、index 2 → 真、3 → 偽、4 → 偽、5 → 真 (境界の両側)。 同じ `Arc` の A 同士なら 3 → 真。 新旧の長さが違う (新 8 フレーム、旧 6 フレーム) とき、index 5 → 偽 (旧だけ覆わない)、index 8 → 真 (どちらも覆わない)
- [ ] `needs_crossfade_is_false_for_the_same_contents_and_gains`: 列が別の `Arc` でも、どちらも `Source` の 1 要素 (値が違っても) で係数が同じなら偽
- [ ] `needs_crossfade_is_true_for_a_changed_rendered_element`: 上の A と B の列で真。 A 同士 (同じ `Arc`) で偽
- [ ] `needs_crossfade_is_true_for_a_changed_gain`: 列が同じで、`left_gain` だけ 1.0 → 0.5 で真。 右だけでも真
- [ ] `needs_crossfade_is_false_when_the_tracks_do_not_pair`: 識別子、入力の版番号、サンプルレート、チャンネル数のそれぞれだけが違う 4 通りで、係数と列が違っても偽

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo clippy -p vox-engine --all-targets -- -D warnings` → コミット `feat: 再生中の切り替えの判定の部品を加える (#102)`

---

### Task 2: vox-engine — エンジンの切り替えと同じレートのトラックの混ぜ方

**Files:**
- Modify: `crates/vox-engine/src/engine.rs` (`LiveSwitch`、採用・終了の流れ、チャンクの連続の確認)
- Modify: `crates/vox-engine/src/mixer.rs` (`mix` に切り替えの情報を渡し、同じレートのトラックを新旧で混ぜる)
- Modify: `crates/vox-engine/src/resample.rs` (この Task では `ResamplerBank::mix_track` の引数を合わせるだけ。 リサンプルするトラックの混ぜ方は Task 3)
- Create: `crates/vox-engine/src/engine/live_switch_tests.rs`
- Modify: `crates/vox-core/src/playback_tests.rs` (意図した変更の表の 2 つ)

**流れ (`Engine::process_inner`):**
1. `receive_messages` (`Seek`・`Stop`・`Pause` で切り替えを終える)
2. 終えた切り替えの古いスナップショットが送り残っていれば、送る
3. `adopt_snapshot`: `switch` があれば採用しない。 なければ今のとおり採用し、`再生中 && いずれかのトラックが needs_crossfade` なら、古いものを送らずに `LiveSwitch { previous, elapsed: 0, length: crossfade_frames(output_rate), next_position: transport.position() }` にする
4. チャンクのループ: `from != switch.next_position` なら混ぜる前に切り替えを終える。 混ぜた後に `elapsed += chunk`、`next_position = from + chunk`
5. コールバックの終わり: 再生していなければ終える。 `elapsed ≥ length && bank.crossfades_settled()` なら終える (この Task では `crossfades_settled` は常に真を返す仮の形でよい。 Task 3 で中身を入れる)

**ミキサー:** `Mixer::mix(&mut self, bank, tracks, switch: Option<SwitchView<'_>>, from, out)`。 `SwitchView { previous: &[TrackPlayback], elapsed: u64, length: u64 }`。 同じレートのトラックは、組になる古いトラックがあり、`elapsed < length` のときだけ、フレームごとに `## 実装計画で決めること への回答` の「混ぜ方 (同じレートのトラック)」で混ぜる。 それ以外は今のループのまま。

**テスト (`live_switch_tests.rs`。 出力 48000 Hz、`Rig::read` のコールバックは 256 フレームなので、480 フレームの切り替えは 2 つのコールバックにまたがる):**
- [ ] `x1_unchanged_elements_are_bit_identical_during_the_switch`: 48000 Hz モノラル、`[0,1000) Source (0.25)`・`[1000,2000) Rendered (0.5)`・`[2000,3000) Source (0.25)` の版で 900 から再生し、1 フレーム読んだ後、`[1000,2000)` を `Rendered (0.75)` にした版に替える。 切り替えの 480 フレームのうち、フレーム 901〜999 (`Source`) は、新しい版で最初から鳴らした出力とビット単位で同じ (境界: 999 は同じ、1000 は違う)
- [ ] `x2_a_changed_element_fades_linearly_from_old_to_new`: 1000 から再生し、1 フレーム目の前に差し替える形 (再生 → 差し替え → 読み出し)。 経過 0 の出力が 0.5、120 が 0.5625、240 が 0.625、360 が 0.6875、479 が `0.5 < v < 0.75` かつ `|v − 0.75| ≤ 0.25 / 480.0 + 4.0 * f32::EPSILON`、480 以降の 256 フレームが新しい版だけで鳴らした出力とビット単位で同じ (境界: 経過 0 と 480 の両側として 1 と 479 も確かめる)
- [ ] `x3_a_volume_change_ramps_over_10_ms`: 0.5 の一定のトラック、係数 1.0 → 0.5 (`gain_only`)。 経過 0 が 0.5、240 が 0.375、480 が 0.25。 隣り合うフレームの差が `0.5 * 0.5 / 480.0 + 4.0 * f32::EPSILON * 0.5` 以下。 480 から後の 256 フレームが、係数 0.5 で最初から鳴らした出力 (同じ再生位置) とビット単位で同じ
- [ ] `x4_pan_mute_and_solo_ramp_like_the_volume`: パン 0 → −1 (右が 1.0 → 0.0)、ミュート (左右 1.0 → 0.0)、ミュートの解除 (0.0 → 1.0)、ソロ (2 トラックで B をソロにして A の係数 1.0 → 0.0、解除で 0.0 → 1.0)。 それぞれ経過 0・240・480 の値 (0.5 の入力で 0.5・0.25・0.0、解除は 0.0・0.25・0.5) と、X3 と同じ形の差の上限
- [ ] `x5_a_track_without_changes_is_bit_identical_during_the_switch`: トラック 1 (パン −1、左だけ) は変えず、トラック 2 (パン +1、右だけ) の係数を変える。 左の出力が、切り替えのない再生とビット単位で同じ
- [ ] `x6_changes_while_stopped_or_paused_apply_from_the_first_frame`: 停止中と一時停止中のそれぞれで、係数と中身を変えてから再生すると、最初のフレームから新しい版だけの出力 (経過 0 の旧の値でない)。 境界の反対側として、再生中の同じ変更は経過 0 が旧の値
- [ ] `x7_a_snapshot_arriving_during_the_switch_waits_for_it_to_end`: A → B (係数 1.0 → 0.5) の切り替えの経過 100 で C (係数 0.25) を差し替えると、経過 240 は A・B の混ぜ合わせ (0.375)、480 は B (0.25) そのもの、その後 C への切り替えが B から始まり、C への切り替えの始まりから 480 フレームの後は C (0.125)。 C への切り替えは、A・B の切り替えが終わったコールバック (経過が 480 以上になったコールバック) の次のコールバックの最初のフレームから始まる。 テストは読み出しの区切り (例: `read(100)` の後に C を差し替え、その後は `read_one_callback(256)` を続ける) から、そのフレーム番号を literal で書く (この例では、切り替えの始まりから 612 フレーム目)。 境界として、その 1 フレーム前が B そのもの (0.25)、そのフレームが経過 0 の B (0.25)、その 240 フレーム後が B・C の混ぜ合わせ (0.1875) であることを確かめる
- [ ] `x7_seek_stop_pause_and_loop_wrap_end_the_switch`: 切り替えの経過 100 での、シーク (直後のフレームが新しい版だけ)、停止 (次の再生の最初のフレームが新しい版だけ)、一時停止 (再開の最初のフレームが新しい版だけ)、ループの折り返し (折り返しの後の最初のフレームが新しい版だけ)。 境界の反対側として、折り返しの 1 フレーム前は混ぜ合わせ
- [ ] `x9_the_switch_never_allocates_and_the_old_snapshot_is_freed_on_the_reclaimer`: `probe_segment` の `Rendered` 要素を持つ版から替え、切り替えの途中 (経過 100) では解放されず、終わった後に `vox-engine-reclaim` のスレッドで解放される。 切り替えの間の全コールバックは `Rig::callback` の確保の検出を通る
- [ ] `x9_a_full_reclaim_queue_keeps_the_old_snapshot_until_there_is_room`: 回収スレッドを止め (`set_reclaim_paused`)、送り口を満杯にした状態で切り替えが終わっても、古いスナップショットは解放されず、出力は新しい版だけで、次のスナップショットは採用されない。 回収スレッドを再開すると送られ、次のスナップショットが採用される
- [ ] `x10_an_input_version_change_switches_without_a_crossfade`: 開始位置補正を変えた (版番号を変えた) 版に替えると、経過 0 から新しい版だけの出力。 境界の反対側として、版番号が同じで中身だけ変わると経過 0 は旧の値
- [ ] `x10_added_and_removed_tracks_switch_without_a_crossfade`: 再生中のトラックの追加と削除で、経過 0 から新しい版だけの出力

**意図した変更:** `playback_tests.rs` の p1 の 2 つを、`## 以前の feature からの意図した変更` の表のとおりに書き換える。

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` で表にないテストが失敗しないことを確かめる → clippy → コミット `feat: 再生中の切り替えで同じレートのトラックをクロスフェードする (#102)`

---

### Task 3: vox-engine — リサンプルするトラックの切り替え

**Files:**
- Modify: `crates/vox-engine/src/resample.rs` (`Resampler::crossfade_from`、`render_add` の入力の混ぜ方と係数の変え方、`ResamplerBank::mix_track`・`end_switch`・`crossfades_settled`)
- Modify: `crates/vox-engine/src/engine.rs` (`crossfades_settled` を終える条件に使う)
- Modify: `crates/vox-engine/src/engine/live_switch_tests.rs`、`crates/vox-engine/src/engine/mix_tests.rs` (意図した変更の表の 1 つ)

**作るもの:** `## 実装計画で決めること への回答` の「混ぜ方 (リサンプルするトラック)」と「経過のそろえ方」のとおり。 入力の混ぜ方は窓の中のフレームだけをフレームごとに行い、作業用のバッファを確保しない。 `crossfade_from` は `start` (シーク・折り返し・使い始め) で消す。

**テスト:**
- [ ] `x8_a_resampled_track_crossfades_before_the_resampler_without_a_new_resampler`: 44100 Hz モノラル、出力 48000 Hz。 `[0,44100)` を `Source (1000 Hz の正弦波 0.5)` にした版と、`[0,44100)` を 1 要素の `Rendered` (同じ正弦波の位相を 90 度ずらしたもの) にした版を用意する。 前者で 10000 から再生し 1000 フレーム読んだ後、後者に替える。 (a) `active_serial(1)` と `resampler_count`・`spare_count` が替える前と同じ。 (b) 新旧それぞれの版だけで同じ位置から鳴らした出力 (2 つの基準の `Rig`) から、隣り合うフレームの差の最大 `d_old`・`d_new` と、差の絶対値の最大 `m` を求め、切り替えの始まりから 2000 フレームの出力の隣り合うフレームの差が `max(d_old, d_new) + m / 480.0` 以下。 (c) 切り替えの始まりから 2000 フレームの後は、新しい版だけの出力とビット単位で同じ (窓が終わった後)。 境界として、切り替えの最初のフレームの差も (b) に含める
- [ ] `x8_the_old_snapshot_outlives_the_input_window`: 上と同じ設定で、出力の経過が 480 に達したコールバックの後も、リサンプラーの入力の窓 (441 フレーム) が終わるまでは古いスナップショットを解放しない (`probe_segment` 相当で確かめる。 44100 Hz の `Rendered` 要素を作れるよう、テストの中で `SegmentSamples` を実装した型を使ってよい)
- [ ] `x3_a_volume_change_on_a_resampled_track_ramps_over_10_ms`: 44100 Hz の 0.5 の一定のトラックで係数 1.0 → 0.5。 経過 480 の後の 256 フレームの最後が 0.25 ± 1e-3、隣り合う差が `0.5 * 0.5 / 480.0 + 1e-3` 以下 (リサンプラーの出力のリプルを 1e-3 とみる)
- [ ] `x9_switching_a_resampled_track_never_allocates`: リサンプルするトラックの中身と係数を同時に変える切り替えを、コールバックの大きさ 1・256・4096 で読み、確保の検出を通る

**意図した変更:** `mix_tests.rs` の `a_swap_that_only_changes_the_gains_keeps_the_resampler` を表のとおりに書き換える。

- [ ] テストを書いて RED を確認 → 実装 → GREEN → `cargo test --workspace` → clippy → コミット `feat: リサンプルするトラックの再生中の切り替えをクロスフェードする (#102)`

---

### Task 4: 文書 (X12)

**Files:**
- Modify: `docs/tech-spec.md` (`## レンダリングとキャッシュ` の 8. 差し替え)
- Modify: `docs/glossary.md`

**書くこと:**
- tech-spec の 8. の最後の文 (「この切り替えのクロスフェードは f049 で作る。 f048 の時点では、新しいスナップショットにすぐ差し替える」) を、切り替えの長さ (出力のレート ÷ 100 = 10 ms。 リサンプルするトラックの中身はトラックのレート ÷ 100)、線形の形 (等パワーにしない理由)、新旧で同じ中身のフレームは新しいサンプルをそのまま出すこと、切り替えの途中に届いた版は今の切り替えが終わってから使うこと (同時に鳴らすのは 2 つの版まで)、切り替えない場合 (停止中・一時停止中に届いた版、変わらないトラック、入力の版番号の違うトラックと追加・削除、シーク・停止・一時停止・ループの折り返しで終えること)、リサンプルするトラックは入力の段で混ぜて古いスナップショットを入力の窓が終わるまで持つこと、に書き換える
- glossary の再生の表に `## 実装計画で決めること への回答` の「名前」の 4 行を加える (既存の `PlaybackSegment` の行の「f049 が新旧の比較に使う」はそのまま)

- [ ] 書く → `grep -n "LiveSwitch\|crossfade_frames\|needs_crossfade\|same_content_at" docs/glossary.md` で 4 つが出る → `grep -n "10 ms" docs/tech-spec.md` で 8. の項目が出る → コミット `docs: 再生中の切り替えのクロスフェードを tech-spec と glossary に書く (#102)`

---

### Task 5: 完了検証 (検証のみ)

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` がすべて通る
- [ ] X11: 表に挙げた 3 つ以外の既存テストの期待値 (literal) を変えていない (`git diff origin/main...HEAD -- '*tests*.rs' '*_tests/*.rs'` で確かめる)
