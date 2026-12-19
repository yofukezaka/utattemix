# 開始位置のドラッグの更新でリサンプラーを作り直さない 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 開始位置のドラッグ (仮の版の更新) のたびに UI スレッドで `Resampler` を作るのをやめ、エンジンが持っているリサンプラーを、作った直後と同じ状態に戻して新しい入力の版番号の流れに使い回す。

**Architecture:** UI → エンジンに新しいメッセージ `EngineMessage::ReuseResamplers(ResamplerReuse)` を足す。 これは「このトラックの流れの、新しい入力の版番号には、今エンジンが持っているリサンプラー (同じトラック・流れ・レート・チャンネル数) を使い回せ」という明示の指示である。 UI (vox-core `Playback`) は、トランザクションの更新 (`Session::update_transaction` 系) で版番号が変わった流れにだけ、`Resampler::new` の代わりにこれを送る。 エンジン (vox-engine `ResamplerBank`) は、受け取ったときに未採用の置き場 (`inbox`) に同じ流れの使うリサンプラーがあれば、その鍵の版番号を書き換える。 なければ、採用済みの置き場 (`slots`) の同じ流れのものを、そのスナップショットを採用するときに引き継ぎ、版番号を書き換えて「まだ使い始めていない」状態にする。 次の `mix_track` は、使い始めていないリサンプラーを予備と入れ替えずに `start` (内部で `StreamResampler::reset`) で使い始めるので、作った直後のリサンプラーと同じ出力になる。 既存の `ResamplerDelivery` と、その受け取り・採用の振る舞いは変えない (既存のエンジンのテストはそのまま通る)。

**Tech Stack:** Rust (vox-engine、vox-core)。 新しい依存なし。

**Spec:** `docs/superpowers/specs/2026-12-17-f087-offset-drag-update-cost.md` (feature doc)、`docs/superpowers/specs/2026-12-17-code-review-followup-design.md` (design doc の `## 合意要件`)。 Issue #188。

## Global Constraints

- ドラッグを始めてから離すまでのどの更新 (1 回目を含む) でも、`StreamResampler` を作らない (UI スレッドでもほかのスレッドでも)
- 離したときに作るリサンプラーは、流れごとに使うものと予備の組を 1 回までとする (作らずに済むなら作らない)
- ドラッグ中の表示と音、離した後の再生 (ビット単位)、Undo の単位は今と同じ
- 入力の版番号の振り方は今のまま (開始位置補正が変わった更新のたびに新しい番号)。 ドラッグを離すまで再生に知らせない方法は採らない
- 更新が届いたときの切り替えの仕方は今と同じ (入力の版番号が変わるので組にならず、クロスフェードせずに新しい音だけを鳴らす)
- 開始位置の数値の入力 (`Session::apply` の `SetOffset`) は、今と同じく変更 1 回につき 1 回 (使うものと予備の組を) 送る
- 新しい版番号のたびに黙って `reset` して使い回す形にはしない。 使い回しは UI が明示して指示した流れだけ。 次の既存のテストは変えずに通す: `a_new_input_version_replaces_the_resampler_and_a_removed_track_releases_it`、`snapshot_is_not_adopted_until_every_needed_resampler_has_arrived`、`a_resampler_with_any_different_key_value_does_not_satisfy_the_snapshot` (crates/vox-engine/src/engine/resample_tests.rs)
- 既存のテスト (`drag_shifts_notes_by_the_net_change_once`、`input_versions_are_new_for_every_update_of_an_offset_transaction`、`p7_an_offset_change_rebuilds_the_resampler_once_and_a_pan_change_does_not` を含む) は期待値 (literal) を変えずに成功する
- オーディオコールバックの中で呼ぶ処理 (`ResamplerBank` のメソッド) は、メモリの確保・解放をしない (置き場は `with_capacity` で先に確保する)
- 全音符の複製、開始位置補正の値の持ち方・保存形式、再生の計画の作り直しの量は範囲外
- 新しい依存を加えない

## Review Focus

1. **使い回す元がないまま指示が届く**: 指示に合うリサンプラーがエンジンのどこにもないと、そのスナップショットは `can_adopt` が偽のままで採用されず、全トラックの音が古い版のまま止まる (UI は `delivered` を進めているので、本物を送り直さない)。 UI は「受け渡し済みの鍵 (`delivered`) に、同じトラック・流れ・トラックのレート・出力のレートの鍵がある」ときだけ指示を送る。 それでも満たせない指示 (元がない、チャンネル数が違う) は、エンジンが受け取ったときに分かる (キューは先入れ先出しなので、受け取った時点で `slots`・`inbox` に元がなければ以後も来ない)。 そのときエンジンは予備の要求 (`spare_wanted`) と同じ形で UI に知らせ、UI はその流れの `delivered` を消して今のスナップショットの本物の受け渡しを送る (戻り道)。 指示は捨てない (置き場が満杯なら `can_receive` と同じくキューに残す)。 Task 1 の E6 と Task 2 の R4 で確かめる
2. **チャンネル数の違う元**: 同じトラック ID で再リンクなどによりチャンネル数が変わった後に使い回すと、`mix_track` のチャンネル数の検査で鳴らなくなる。 エンジンは元のチャンネル数がスナップショットのトラックと同じときだけ使い回し、違えば 1 の戻り道に乗せる (E5)
3. **使い始めた元を予備と入れ替えてしまう**: 使い回した元が「使い始めた」状態のままだと、`mix_track` が予備と入れ替え、予備の補充で UI がリサンプラーを作る。 引き継ぐときに「使い始めていない」状態に戻す (E2、R1 の作った数 0)
4. **途中の版を飛ばして採用する**: ドラッグが速く、エンジンが途中のスナップショットを飛ばして最新を採るとき、古い指示が置き場に残り続けない (E4)
5. **ストリームの開き直し (出力のレートの変更) とドラッグが重なる**: 開き直しの間は `sync_resamplers` が何も送らない。 開き直しの後は、出力のワーカーが渡した補正後の流れのリサンプラーの鍵で `delivered` を埋め直す (playback.rs `opened`) ので、その流れは使い回せる (R2 (c))

---

### Task 1: エンジンが UI の指示でリサンプラーを使い回す (vox-engine)

**Files:**
- Modify: `crates/vox-engine/src/resample.rs` (`ResamplerReuse`、`ResamplerBank` の受け取り・`can_adopt`・`adopt`、`Resampler` を使い始めていない状態に戻す関数)
- Modify: `crates/vox-engine/src/queues.rs` (`EngineMessage::ReuseResamplers`)
- Modify: `crates/vox-engine/src/engine.rs` (`receive_messages` で新しいメッセージを受け取る)
- Modify: `crates/vox-engine/src/lib.rs` (`ResamplerReuse` を公開)
- Test: `crates/vox-engine/src/engine/resample_tests.rs` (足すだけ。 既存のテストは変えない)

**Interfaces:**
- Produces:
  - `pub struct ResamplerReuse { pub track: TrackId, pub layer: StreamLayer, pub input_version: u64, pub track_rate: u32, pub output_rate: u32 }` (`Clone, Copy, Debug, PartialEq, Eq`)
  - `EngineMessage::ReuseResamplers(ResamplerReuse)`
  - `vox_engine::ResamplerReuse` (lib.rs から公開)

- [ ] **Step 1: 失敗するテストを書く** (resample_tests.rs の末尾。 既存の補助 (スナップショットの組み立て、エンジンの駆動、出力の読み出し) を使う)
  - E1 `a_reuse_lets_a_new_input_version_adopt_without_a_new_resampler`: 44100 → 48000 のトラックを v1 で鳴らし (本物の受け渡し)、`ReuseResamplers { input_version: v2, .. }` を送ってから v2 のスナップショットを公開する。 次のコールバックで v2 が採用され (公開の版が進む)、`resampler_count()` は 1 のまま、回収スレッドへ送ったリサンプラーは 0 個
  - E2 `a_reused_resampler_sounds_bit_identical_to_a_fresh_one` を `Fft` を使うレートの組 (44100 → 48000) と `Async` を使うレートの組 (`Resampler::uses_fft` が偽になる組。 既存のテストが使う組から選ぶ) の 2 つで: 同じ入力で、(a) v1 を数コールバック鳴らした後、使い回しで v2 (開始位置補正を変えたトラック) に切り替えたエンジンと、(b) 同じ時点で v2 の本物の新しいリサンプラーを受け渡して切り替えたエンジンの出力が、採用するコールバックとその前後のコールバックでビット単位で等しい。 切り替えの時点は、リサンプラーが出力のブロックを読みかけている位置 (コールバックのフレーム数を出力のブロックの大きさの倍数でない値にし、`staged_len` が 0 でない時点) にする (`reset` が戻さない状態があれば失敗するように)。 切り替えでクロスフェードしない (新しい開始位置補正の音だけ) ことも、(b) と等しいことで確かめる。 使い回した後に予備が消費されていない (`spare_count()` が切り替えの前と同じ)
  - E3 `a_reuse_rekeys_an_unadopted_delivery_in_the_inbox`: v1 の本物の受け渡しがまだ採用されていない (v1 のスナップショットをまだ公開していない) ときに v2 の指示が届くと、v2 のスナップショットはその受け渡しで採用され、v1 の鍵の受け渡しは残らない (`resampler_count()` 1)
  - E4 `a_reuse_for_a_skipped_version_does_not_linger`: v2・v3 の指示を続けて送り、v3 のスナップショットだけを公開する (v2 は飛ばす)。 v3 が採用され、その後の v4 (本物の受け渡し) も今と同じく採用される。 採用の後に置き場に残る指示の数 (テスト用の数え口) は 0
  - E5 `a_reuse_needs_the_same_rates_and_channels`: 元のトラックのレート・チャンネル数が違うと使い回さず、失敗として知らせる (E6 の口に出る)。 その後に本物の受け渡しが届くと採用される
  - E6 `a_reuse_without_a_source_is_reported`: 元のない指示を受け取ると、エンジンはそのトラックと流れを失敗として知らせ (テスト用でない公開の口。 例 `EngineHandle::reuse_failed() -> Option<(TrackId, StreamLayer)>`、予備の要求と同じくアトミックに 1 件)、指示を置かない。 その後に同じ鍵の本物の受け渡しが届けば採用される
  - E8 `a_reuse_adoption_merges_a_spare_only_delivery`: 使い回しで採用する流れに、新しい鍵の予備だけの受け渡し (`active: None, spare: Some`) が `inbox` にあれば、採用のときにまとめ、`inbox` に残らない
  - E7 `receiving_and_adopting_a_reuse_does_not_allocate`: E1 の受け取りと採用のコールバックで、既存の確保の検査 (コールバックの中の確保の数え口) が 0
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-engine reuse` が、`ResamplerReuse` がないためにコンパイルで失敗する
- [ ] **Step 3: 実装する**
  - `Resampler` に、`started = false`、`crossfade_from = None` にする関数 (例 `make_unstarted`) を足す。 これで次の `mix_track` は予備と入れ替えず、`start` (内部で `StreamResampler::reset`) で使い始める
  - `ResamplerBank` に、使い回しの指示の置き場 `reuses: Vec<ResamplerReuse>` (容量 `MAX_RESAMPLER_TRACKS`、`new` で確保) を足す
  - 受け取り `deliver_reuse(reuse)`:
    1. 出力のレートが今と違えば捨てる
    2. `inbox` に、同じトラック・流れ・トラックのレートで使うリサンプラーを持つ受け渡しがあれば、版番号が最も大きいものの `input_version` を指示の値に書き換える (同じ鍵の受け渡しがすでにあればまとめる。 指示は置かない)
    3. なければ、`slots` に同じトラック・流れ・トラックのレートで使うリサンプラーを持つものがあれば、同じトラック・流れの指示を置き換えて (なければ足して) 置く
    4. どちらにもなければ (元がない)、失敗として知らせる (E6 の口)。 指示は置かない
  - 指示の置き場が満杯で置けない指示は、`ResamplerDelivery` の `can_receive` と同じく受け取らずキューに残す (`can_receive_reuse`)。 同じトラック・流れは置き換えるので `slots` の流れの数を超えず、実際には起きない (`debug_assert` で示す)
  - 元はあるがチャンネル数がスナップショットのトラックと違う (`can_adopt`・`adopt` で分かる) 指示も、失敗として知らせて置き場から取り除く
  - `can_adopt`: 今の条件に加え、合う受け渡しがない流れでも、合う指示 (5 つの値が一致) があり、`slots` に同じトラック・流れ・トラックのレートで、使うリサンプラーのチャンネル数がトラックと同じものがあれば真
  - `adopt`: 合う受け渡しがない流れは、合う指示があれば、`slots` のその元を取り出し、`input_version` を書き換え、使うリサンプラーを使い始めていない状態にして使う (予備はそのまま引き継ぐ)。 そのうえで、今の経路と同じく、新しい鍵に合う `inbox` の受け渡し (予備だけのものを含む) を `merge` でまとめる。 採用の後、指示の置き場から、採用したスナップショットの同じトラック・流れの版番号以下のものを取り除く。 スナップショットにないトラックの指示は、`purge_stale_inbox` の `include_removed` と同じ規則で取り除く
  - 失敗の知らせは、予備の要求 (`publish_spare_wanted`・`decode_spare_wanted`) と同じくアトミックな 1 件の値で公開し、UI が読んで消す形にする (確保をしない)
  - `engine.rs` の `receive_messages` で `EngineMessage::ReuseResamplers` を受け取り (`deliver_reuse` の後に `adopt_arrived` は要らない)、`queues.rs` の `Debug` に足す
  - 置き場に残る指示の数を返すテスト用の口 (`#[cfg(test)]`) を足す
- [ ] **Step 4: 通ることを確かめる**: `cargo test -p vox-engine` がすべて成功する (既存のテストの期待値は変えていない)
- [ ] **Step 5: コミット**: `perf: エンジンが UI の指示でリサンプラーを使い回せるようにする`

---

### Task 2: ドラッグ中の更新でリサンプラーを作らず使い回しを指示する (vox-core)

**Files:**
- Modify: `crates/vox-core/src/playback.rs` (`document_changed` の使い回しの指定、`sync_resamplers`、`Resampler::new` の数え口)
- Modify: `crates/vox-core/src/output_worker.rs` (`Resampler::new` を数え口のある関数に寄せる)
- Modify: `crates/vox-core/src/session.rs` (トランザクションの更新で使い回しを指定する)
- Modify: `docs/tech-spec.md` (リサンプラーの受け渡しの節に、トランザクションの更新では使い回しを指示することを 1〜2 文)
- Test: `crates/vox-core/src/playback_tests.rs` (足すだけ)

**Interfaces:**
- Consumes: `vox_engine::ResamplerReuse`、`EngineMessage::ReuseResamplers` (Task 1)
- Consumes (Task 1 の失敗の知らせ): Task 1 が公開した口 (例 `EngineHandle::reuse_failed()`)
- Produces: `Playback::document_changed` に使い回しを指定する口 (例: 引数 `reuse: ResamplerReusePolicy` の `enum { Build, ReuseOffsetDrag }`、または別の関数)。 テスト用に `#[cfg(test)] fn resamplers_built(&self) -> u64` (この `Playback` が作ったリサンプラーの累計。 `sync_resamplers`・`refill_spares`・出力のワーカーのすべての `Resampler::new` を数える。 `cargo test` はテストを同じプロセスで並行に走らせるので、プロセス全体の `static` にせず、`Playback` ごとの `Arc<AtomicU64>` を持ち、出力のワーカーにも渡す) と、`#[cfg(test)] fn set_resampler_reuse(&mut self, enabled: bool)` (偽なら今のとおり毎回作る。 R3・A2 の比べる相手)

- [ ] **Step 1: 失敗するテストを書く** (playback_tests.rs。 既存の `resampled_sine_rig` などの補助を使う)
  - R1 `r1_dragging_an_offset_builds_no_resampler_until_release` (44100 のトラック、出力 48000): `begin_transaction` の後、`SetOffset` の `update_transaction` を 1 回目・2 回目・最後と当て、そのたびに数コールバック読む。 どの更新の後も `resamplers_built()` は始める前と同じ (literal の差 0)。 離して (確定) からも 0。 その後の `SetPan` でも 0 (受け渡し済みの鍵がドラッグの最後の版に合っている)。 比較の補正前の流れを鳴らしているトラックでも同じ (始める前の差は 0)。 2 本目のトラック (ドラッグしない) も作らない
  - R2 `r2_offset_changes_build_as_before_for_numeric_input_and_same_rate_tracks`: (a) 48000 のトラックのドラッグで `resamplers_built()` の差 0。 (b) 数値の入力の `SetOffset` (`Session::apply`) は 1 回につき `rebuilds_sent()` が 1 増え、`resamplers_built()` が 2 (使うものと予備) 増える。 (c) 出力のレートを変えて開き直した後 (出力のワーカーが補正後の流れのリサンプラーを渡し、その鍵で `delivered` を埋め直す) のドラッグでは、更新の 1 回目から作らない (開き直しそのものが作る分は、開き直しの前後で数えて除く)
  - R4 `r4_a_failed_reuse_falls_back_to_building`: エンジンが使い回しの失敗を知らせたとき (テストでは、ドラッグの前にエンジンの元を失わせる。 例: 比較の補正前の流れを、元のない状態で指示させる、または Task 1 の失敗の口を直接起こせる経路)、UI は次の処理の回でその流れの `delivered` を消して今のスナップショットの本物の受け渡しを送り、スナップショットが採用されて音が新しい開始位置補正になる。 作った数は使うものと予備の 2
  - R3 `r3_dragging_while_playing_sounds_as_a_fresh_resampler` (`Fft` の組 44100 → 48000 と `Async` の組の 2 つ): 再生中に、使い回しありの rig と `set_resampler_reuse(false)` の rig で同じ操作 (ドラッグの更新 3 回、それぞれの後に数コールバック) をし、読んだ出力がビット単位で等しい
  - A1 `a1_an_offset_drag_commits_one_undoable_version`: 離したときに積む版が、始めたときの版に `SetOffset` (離した時点の値) を当てた版と値で等しい。 1 回の Undo で始める前の版、Redo で戻る。 動かした量が 0 に戻って離したときは履歴を積まない (使い回しありで)
  - A2 `a2_playback_after_release_matches_always_building`: リサンプラーを使うトラック・使わないトラック・比較の補正前の流れを鳴らすトラックで、使い回しありと `set_resampler_reuse(false)` の rig の、離した後の再生の出力がビット単位で等しい (離した後に `SetPan` を挟んだ場合も)
- [ ] **Step 2: 失敗を確かめる**: `cargo test -p vox-core r1_` などが、口がないためにコンパイルで失敗する (または R1 が作った数 4 などで失敗する)
- [ ] **Step 3: 実装する**
  - `Resampler::new` の呼び出しを vox-core の 1 つの関数に寄せ、`#[cfg(test)]` の数え口 (`Playback` ごとの `Arc<AtomicU64>`) で数える (出力のワーカーの分も)
  - `Session::update_transaction`・`update_transaction_from_base`・仮の版を置き換える経路 (session.rs 622 行付近) で、当てるコマンドが `Command::SetOffset` のときの `document_changed` だけ、使い回しを指定する (フェードのスライダーなど、ほかのコマンドの更新は今のまま)。 `apply`・Undo/Redo・破棄 (`discard_transaction`)・そのほかも今のまま
  - 使い回しの失敗の知らせは、`refill_spares` と同じ回 (UI の毎フレームの処理) で読み、その流れの `delivered` を消して、使い回しを指定せずに `sync_resamplers` を呼ぶ
  - `sync_resamplers` は、使い回しの指定があり、`delivered` に同じ (トラック、流れ) の鍵があって、トラックのレートと出力のレートが同じで版番号だけが違うときは、`Resampler::new` の代わりに `EngineMessage::ReuseResamplers` を送り、`delivered` を新しい鍵にする。 それ以外は今のとおり。 `set_resampler_reuse(false)` のときは使い回しを指定されても今のとおり作る
  - 指示は「使うリサンプラーを作り直す受け渡し」(`rebuilds_sent`) には数えない。 キューに送れたメッセージの累計 (`pushed`) の扱いは、既存のテストの期待値を変えない形にする (変わるなら止めて報告する)
  - 確定 (commit) は今のとおり再生に知らせない (`delivered` はドラッグの最後の版の鍵になっている)
  - `docs/tech-spec.md` の更新
- [ ] **Step 4: 通ることを確かめる**: `cargo test --workspace` がすべて成功する (既存のテストの期待値は変えていない)、`cargo clippy --workspace --all-targets -- -D warnings` が警告 0
- [ ] **Step 5: コミット**: `perf: 開始位置のドラッグの更新でリサンプラーを作らず使い回しを指示する`
