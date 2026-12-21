# 同じ中身のフレーズを履歴の中で 1 つにまとめる 実装計画 (Issue #205 / f095)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 履歴に版を積むときに、その版で新しく作られたフレーズを中身で調べ、履歴にある同じ中身のフレーズの `Arc` を共有する。

**Architecture:** vox-model の `Phrase` に、ビット単位の中身の比較 `same_bits` とハッシュ `hash_bits` を置く。 vox-core の `History` が中身のハッシュから `Weak<Phrase>` への索引を持ち、`History::push` (版を積む唯一の入口) で新しいフレーズを索引の相手に置き換える。 `Session` はまとめた後の版を再生に知らせ、テスト用の切り替えでまとめる処理を止められるようにする。

**Tech Stack:** Rust、`std::collections::HashMap`、`std::hash::DefaultHasher`、`std::sync::Weak`

**Spec:** [docs/superpowers/specs/2026-12-20-f095-history-phrase-sharing.md](../specs/2026-12-20-f095-history-phrase-sharing.md) (design doc: [2026-12-20-history-memory-reduction-design.md](../specs/2026-12-20-history-memory-reduction-design.md))

## Global Constraints

- 積んだ版の値、Undo/Redo で辿る各版の値、表示、再生の出力、保存の `project.json` と `history.bin` のバイト列は、まとめない場合とビット単位で同じ。 保存形式とスキーマバージョンは変えない
- 「同じ中身」は、音符の列の長さと各音符のすべての項目が一致すること。 `f64` は `to_bits` で比べ、`-0.0` と `0.0` は違う中身。 ハッシュは候補を絞るだけで、一致した後に必ず `same_bits` で全部を比べる
- 調べるのは、積む版のフレーズのうち、積む前の現在の版のどのフレーズともポインターが同じでないものだけ。 引き継いだフレーズのハッシュは求めない
- 仮の版の更新 (`update_transaction`、`update_transaction_from_base`、`revert_transaction_draft`) ではまとめず、ハッシュも求めない。 `commit_transaction` の「始めたときの版と同じ中身なら積まない」判定は変えない
- 索引は、履歴の版が持たなくなったフレーズへの強い参照を持たない
- 依存ライブラリを足さない。 件数の上限を入れない。 #185 の判断記録 (`docs/thoughts/2026-12-20-history-growth.md`) を編集しない

## 実装計画で決めること への答え

- **索引の置き場所と形:** `History` の中に `index: HashMap<u64, Vec<Weak<Phrase>>>` を持つ。 `Weak` なので、版が捨てられたフレーズを生かさない。 Redo の側を捨てる `push` では、捨てた後に、`upgrade` できない項目と空になった鍵を索引から取り除く (`Vec` の中の `ArcInner` も残さない)。 照合のときも `upgrade` できない項目は飛ばす
  - Ruling: 捨てた版のフレーズが、履歴の外 (再生や表示が一時的に持つ版) でまだ生きていると、その `Arc` と共有することがある。 値はビット単位で同じなので、`### 変えないもの` のすべてを満たし、メモリも増えない。 厳密に「履歴に残る版だけ」に絞るには版ごとの参照数を索引で数える必要があり、確定のたびの費用が増えるため採らない (判断記録 `docs/thoughts/2026-12-21-f095-index-weak-references.md` にオーケストレーターが書く)
- **開いた履歴の索引を作る時点:** `History::new` と `History::from_parts` の中で、すべての版のフレーズ (ポインターで重複を除く) から作る。 このハッシュは S2 の回数に数えない
- **ハッシュの関数:** `std::hash::DefaultHasher::new()` に `Phrase::hash_bits` でビット列を流す (`DefaultHasher::new()` は鍵が固定で、同じ実行の中で同じ値)。 `History` は `hash: fn(&Phrase) -> u64` を持ち、既定は `phrase_hash`。 S3 のために `#[cfg(test)] fn set_hash_for_test(&mut self, hash: fn(&Phrase) -> u64)` で差し替える
- **中身の比較とハッシュの置き場所:** vox-model の `impl Phrase` に `pub fn same_bits(&self, other: &Phrase) -> bool` と `pub fn hash_bits<H: std::hash::Hasher>(&self, state: &mut H)` を置く。 `Note`・`Layered`・`SourceRange`・`TimingLayers`・`OutputSpan` は構造体を分解して受け取る (項目を足すとコンパイルが通らない)。 `CurveOverride`・`CurveSpan` は公開の `spans()`・`points()` で読む
- **同じ版の中の新しいフレーズどうし:** 共有する (積む版のフレーズを順に調べ、相手がなければその場で索引に加えるので、後のフレーズが前のフレーズと共有する)
- **`Arc<Document>` とトラックの `Arc` の作り直し:** 置き換えるフレーズが 1 つ以上あるトラックだけを作り直し (`Track` を clone して `analysis.phrases` を替える)、作り直したトラックが 1 つ以上あるときだけ `Document` を作り直す。 置き換えがなければ渡された `Arc<Document>` をそのまま積む
- **`commit_transaction` で再生に知らせるか:** 知らせない (今のまま)。 値が同じなので、再生の計画のポインターの近道 (`segment_planner.rs` 419 行) が外れても、同じ値からの鍵でキャッシュに当たり、出力は変わらない。 S9 で確定の直後と次の編集の後の出力を比べて確かめる
- **`apply_now` で知らせる版:** `History::push` の後の `self.history.current()` (まとめた後の版) を `document_changed` の `new` に渡す
- **「まとめない場合」の切り替え:** `History` に `sharing: bool` (既定は真) と `pub(crate) fn set_sharing(&mut self, enabled: bool)` を置く。 偽のときの `push` は今と同じ (索引を引かず更新もしない)。 `Session` に `phrase_sharing: bool` (既定は真) を持ち、履歴を作り直す 3 か所 (`Session::new` 331 行、`reset_for_test` 704 行、開く・新規・復旧の 1621 行) の後に `self.history.set_sharing(self.phrase_sharing)` を呼ぶ。 `#[cfg(any(test, feature = "test-hooks"))] pub fn set_phrase_sharing_for_test(&mut self, enabled: bool)` で切り替える (vox-app のテストからも使う)
  - 偽から真に戻すことはテストで使わない。 `set_sharing(true)` は索引を作り直す
- **S2・S5 の回数:** `History` に `#[cfg(test)] commit_hashes: usize` を持ち、`push` の中で積む版のフレーズについてハッシュを求めるたびに 1 足す (索引を作るときのハッシュは数えない)。 `#[cfg(test)] pub(crate) fn commit_hashes_for_test(&self) -> usize` で読み、`Session` に `#[cfg(test)] pub(crate) fn phrase_hashes_for_test(&self) -> usize` を置く
- **`docs/tech-spec.md` の文面:** `## 編集と Undo/Redo` の「Undo/Redo は版のスタックで実装する。」の項目の直後に次の項目を足す (Task 3 で書く)

  > - 版を積むとき（`History::push`。確定とコマンドの適用の両方が通る）、積む版のフレーズのうち、積む前の現在の版から引き継いでいない `Arc` だけを中身で調べ、履歴にすでにある同じ中身のフレーズの `Arc` に置き換える。中身が同じとは、音符の列の長さと各音符のすべての項目が一致することで、浮動小数点はビット単位で比べる（`-0.0` と `0.0` は別。`Phrase::same_bits`）。ハッシュ（`Phrase::hash_bits`）は候補を絞るだけで、一致した後に全部を比べる。索引は `History` が `Weak` で持ち、履歴が持たなくなったフレーズを生かさない。仮の版の更新ではまとめない。補正と取り消しを繰り返しても、版ごとに増えるのはドキュメントと変わったトラックの `Arc` だけになる（f095。`docs/thoughts/2026-12-20-history-growth.md`）。

- **計測のコード:** `history_growth.rs` 384 行は `History::push` を呼ぶので、直さずに同じ入口を通る
- **(a)・(m)・(c) の取り直し:** 参考として (a)・(m)・(c) も取り直す (オーケストレーターが手順 4 で行う。 M1 の判定は (b) だけ)
- **実装の前から成功する項目の RED:** S9・S10・S11 は、まとめる処理の有無で値が変わらないことを確かめるテストで、実装の前から成功する。 RED の代わりに、`History::push` で置き換えたフレーズの最初の音符の `gain_db.base` に 1.0 を足す一時的な変異を入れて S9・S10 のテストが失敗することを確かめ、変異を戻す (変異のコミットはしない)。 完了報告に失敗の出力を貼る
- **確かめる手段:** すべて `cargo test` のテスト。 M1 は計測 (`cargo test -p vox-core --release history_growth -- --ignored --nocapture --test-threads=1`) と判断記録

## Review Focus

- 音符が 0 個のフレーズはない (`Phrase::new` が拒む) が、解析結果のないトラック (`analysis: None`) と、フレーズが 0 個のトラックがある版を積んでも落ちないこと: Task 2 のテスト `push_keeps_a_version_with_tracks_without_phrases`
- 同じ版の中に同じ `Arc` が 2 回現れる (トラックをまたいで同じフレーズを共有している) とき、置き換えが両方で一貫すること: Task 2 のテスト `a_phrase_shared_by_two_tracks_is_replaced_in_both`
- `commit_transaction` の後、表示側 (`app.rs` 1365 行の `refresh_note_selection`) がポインターの違いで選択を外さないこと: Task 4 のテスト
- 開き直した履歴の版の `Arc` を相手にして共有したまま保存し直しても、`history.bin` のフレーズの重複除去が同じバイト列を書くこと: S10
- Undo の位置 0 で `push` しても (Redo の側を全部捨てる) 索引の掃除が落ちないこと: Task 2 の S7 のテストで位置 0 から積む

---

### Task 1: `Phrase` のビット単位の比較とハッシュ (vox-model)

**Files:**
- Modify: `crates/vox-model/src/analysis.rs` (`impl Phrase` に 2 つの関数、`#[cfg(test)]` のテスト)

**Interfaces:**
- Produces: `Phrase::same_bits(&self, other: &Phrase) -> bool`、`Phrase::hash_bits<H: std::hash::Hasher>(&self, state: &mut H)`

- [ ] **Step 1: テストを書く** (`analysis.rs` の既存のテストのモジュール、なければ `#[cfg(test)] mod phrase_bits_tests`)
  - `same_bits_is_true_for_equal_phrases_and_their_hashes_match`: 同じ値で別に作った 2 つのフレーズ (2 音符、`curve_override` と `tags` を持つ) で `same_bits` が真、`DefaultHasher::new()` に `hash_bits` を流した値が等しい
  - `same_bits_is_false_when_one_value_differs`: 1 音符の `gain_db.base` だけを 0.5 と 0.25 にしたもので偽。 `center.auto` の `Some`/`None`、`tags` の 1 つ、`curve_override` の点の相対値 1 つ、`timing.manual`、`pitch_correction_held`、音符の数 (1 と 2) でもそれぞれ偽
  - `same_bits_treats_negative_zero_as_different`: `gain_db.base` が `0.0` と `-0.0` だけ違う 2 つで、`==` は真、`same_bits` は偽、`hash_bits` の値が違う
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-model same_bits` がコンパイルエラー (関数がない)
- [ ] **Step 3: 実装する** — 上の「中身の比較とハッシュの置き場所」のとおり。 `hash_bits` は音符の数、各音符の各項目 (`f64` は `to_bits`、`Option` は判別子と中身、`tags` は数と各要素、カーブは区間の数・点の数・各点) を流す
- [ ] **Step 4: 成功を確かめる** — `cargo test -p vox-model` 失敗 0
- [ ] **Step 5: コミット** — `feat: Phrase にビット単位の比較とハッシュを加える`

### Task 2: `History` の索引と積むときの共有 (vox-core)

**Files:**
- Modify: `crates/vox-core/src/history.rs`
- Create: `crates/vox-core/src/history_index_tests.rs` (`history.rs` の末尾に `#[cfg(test)] #[path = "history_index_tests.rs"] mod index_tests;`。 既存の `*_tests.rs` の置き方に合わせてよい)

**Interfaces:**
- Consumes: Task 1 の `Phrase::same_bits`・`Phrase::hash_bits`
- Produces: `History::push(&mut self, version: Arc<Document>)` (まとめた後の版が `current()`)、`History::set_sharing(&mut self, enabled: bool)`、`#[cfg(test)] History::set_hash_for_test(&mut self, hash: fn(&Phrase) -> u64)`、`#[cfg(test)] History::commit_hashes_for_test(&self) -> usize`、`fn phrase_hash(phrase: &Phrase) -> u64`

- [ ] **Step 1: テストを書く** (`History` を直接使う。 文書は `Document::from_parts` と `Track` の `analysis.phrases` で組み立てる)
  - S1 の単体: 版 A (フレーズ p, q) → p を値 1 つ違いの p' に替えた版 B → p と同じ値で新しく作った p'' の版 C を積むと、`current()` の 1 つ目のフレーズが `Arc::ptr_eq(_, &p)`。 q は引き継ぎのまま `ptr_eq`。 B の p' は A の p と共有されない (境界: 中身が同じか、値が 1 つだけ違うか)
  - S2 `only_new_phrases_are_hashed_on_push`: フレーズ 3 つの版から 1 つだけ新しくした版を積むと `commit_hashes_for_test()` が 1 増える。 `from_parts` で 5 フレーズの履歴を作った直後は 0
  - S3 `a_hash_collision_with_different_content_does_not_share`: `set_hash_for_test(|_| 7)` にして、中身の違うフレーズの版を積んでも `ptr_eq` でない。 同じ中身なら共有する
  - S4 の単体 `negative_zero_is_not_shared`: `-0.0` と `0.0` だけ違うフレーズは共有されない
  - S7 `discarded_redo_versions_are_not_kept_alive_by_the_index`: 版 A → B (新しいフレーズ r) → Undo を 2 回 (位置 0) → 別の版 C を積む。 積む前に `Weak` で r を持ち、積んだ後に `Weak::upgrade` が `None` (テストの側で r の `Arc` を落としてから確かめる)
  - S8 `a_rebuilt_history_does_not_share_with_the_old_one`: 履歴 1 に p を積み、`History::new` で作った履歴 2 に p と同じ中身の新しいフレーズを積むと、p と `ptr_eq` でない
  - 同じ版の中: `new_phrases_in_one_version_share_with_each_other` (2 トラックに同じ中身の別の `Arc` を置いた版を積むと 2 つが `ptr_eq`)
  - `a_phrase_shared_by_two_tracks_is_replaced_in_both`、`push_keeps_a_version_with_tracks_without_phrases` (Review Focus)
  - `sharing_off_pushes_the_version_unchanged`: `set_sharing(false)` の後に積んだ版が渡した `Arc<Document>` と `ptr_eq`
  - 置き換えがないときは渡した `Arc<Document>` と `ptr_eq` (作り直さない)
- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core history::index_tests` が失敗 (関数がないかまとめない)
- [ ] **Step 3: 実装する** — 上の「実装計画で決めること への答え」のとおり。 `push` の手順: (1) Redo の側を捨てる (捨てた版があれば索引の掃除) (2) `sharing` が真なら、積む前の現在の版のフレーズのポインターの集合を作り、積む版の各トラックのフレーズのうち集合にないものについて、同じ版の中で置き換え済みのポインターは同じ置き換えを使い、そうでなければ `hash` を求めて (`commit_hashes` を 1 足す) 索引の鍵の `Weak` を `upgrade` して `same_bits` で比べ、一致すれば置き換え、なければ索引に加える (3) 置き換えがあれば作り直して積む
- [ ] **Step 4: 成功を確かめる** — `cargo test -p vox-core` 失敗 0 (既存の `history_tests.rs` を含む)
- [ ] **Step 5: コミット** — `feat: 履歴に版を積むときに同じ中身のフレーズを共有する`

### Task 3: `Session` の経路、切り替え、保存と再生の一致 (vox-core)

**Files:**
- Modify: `crates/vox-core/src/session.rs` (`apply_now`、`phrase_sharing`、`set_phrase_sharing_for_test`、`phrase_hashes_for_test`、履歴を作り直す 3 か所)
- Create: `crates/vox-core/src/phrase_sharing_tests.rs` (`session.rs` か `lib.rs` の既存の `*_tests.rs` の登録に合わせる)
- Modify: `docs/tech-spec.md` (`## 編集と Undo/Redo` に上の文面の項目を足す)

**Interfaces:**
- Consumes: Task 2 の `History` の関数
- Produces: `#[cfg(any(test, feature = "test-hooks"))] Session::set_phrase_sharing_for_test(&mut self, enabled: bool)`、`#[cfg(test)] Session::phrase_hashes_for_test(&self) -> usize`

テストの文書は、既存のテストの組み立て (`render_playback_tests.rs` の解析結果つきの文書、`project_tests.rs`・`recovery_tests.rs` の保存と開く仕掛け) を使う。 「まとめない場合」は、同じ組み立てで `set_phrase_sharing_for_test(false)` にしたもう 1 つのセッションで同じ操作をした結果とする。 値の比較は、版ごとに `Document` の `==` と、全フレーズの `Phrase::same_bits` の両方で行う。

- [ ] **Step 1: テストを書く**
  - S1 `apply_now`: `ApplyPitchCorrection` → `ClearPitchCorrection` で、取り消しの版の各フレーズが補正の前の版の同じ位置のフレーズと `ptr_eq`。 もう一度 `ApplyPitchCorrection` で、1 回目の補正の版のフレーズと `ptr_eq`。 補正量を 1 回目と変えた (値が違う) 2 回目は `ptr_eq` でない
  - S1 `commit_transaction`: トランザクションで `SetNoteCenters` を当てて確定 → もう一度トランザクションで元の値に戻して確定 → 戻した版のフレーズが最初の版のフレーズと `ptr_eq`
  - S5 `drafts_are_not_shared_until_commit`: 最中に `update_transaction`・`update_transaction_from_base`・`revert_transaction_draft` を呼ぶ間、`phrase_hashes_for_test()` が増えず、仮の版のフレーズが履歴の同じ中身のフレーズと `ptr_eq` でない。 確定の後に `ptr_eq` になる
  - S2 の経路: `apply_now` で 1 フレーズだけ変えるコマンドの後に `phrase_hashes_for_test()` が 1 増える
  - S6: 補正 → 取り消し → 補正の前の状態に戻る版がある履歴を保存して開き (と、復旧の経路で戻し)、開いた後に補正をかけると、開いた履歴の補正の版のフレーズと `ptr_eq`
  - S8: 新規 (`new_project`)・開く・復旧の後に、前の履歴だけにあったフレーズと同じ中身の版を積んでも `ptr_eq` でない
  - S4: `-0.0` と `0.0` だけ違うフレーズの版 (`push_version_for_test` で積む) が共有されず、保存した `project.json` と `history.bin` のバイト列が、まとめない場合と同じ
  - S9 (vox-core の分): 補正・取り消し・`SetNoteCenters`・開始位置のドラッグ (トランザクションの `SetOffset`)・Undo/Redo を混ぜた列で、各版の値と、Undo/Redo で辿る各版の値が、まとめない場合と同じ。 再生の出力 (既存の `render_playback_tests.rs` の出力を読む仕掛け) を、確定の直後と、その次の編集の後の両方で、まとめない場合とサンプルの `to_bits` で比べる
  - S10: S9 の列の後に保存した `project.json` と `history.bin`、それを開いてさらに `SetNoteCenters` を 1 つ当てて保存したものが、まとめない場合とバイト列で同じ
- [ ] **Step 2: 失敗を確かめる** — S1・S2・S4 (共有されないことは成功しうる)・S5・S6 が失敗。 S9・S10 は実装の前から成功するので、Task 2 の `push` に「置き換えたフレーズの最初の音符の `gain_db.base` に 1.0 を足す」一時的な変異を入れて失敗することを確かめ、戻す
- [ ] **Step 3: 実装する** — `apply_now` は `self.history.push(new)` の後に `let new = Arc::clone(self.history.current());` を `document_changed` に渡す。 切り替えは上のとおり。 `docs/tech-spec.md` に文面を足す
- [ ] **Step 4: 成功を確かめる** — `cargo test -p vox-core` 失敗 0。 #187 の `same_content`、#188 のリサンプラーの使い回しのテスト、`history_tests.rs`、`playback_tests.rs`、保存のテストが期待値を変えずに成功する (S11)
- [ ] **Step 5: コミット** — `feat: 確定でまとめた版を再生に知らせ、まとめない場合と比べる切り替えを加える`

### Task 4: 表示の一致 (vox-app)

**Files:**
- Create or Modify: `crates/vox-app/src/app_tests/` の中のテスト (ボーカル編集のテストのファイルに置く)

**Interfaces:**
- Consumes: Task 3 の `Session::set_phrase_sharing_for_test`

- [ ] **Step 1: テストを書く** — `s9_note_rects_match_with_and_without_phrase_sharing`: 解析結果つきのボーカルを読み込んだ 2 つの `Fixture` (片方は `session_mut().set_phrase_sharing_for_test(false)`) で、補正 → 取り消し → 音符のドラッグ (確定) → Undo → Redo の各段のあとに、ボーカル編集の音符の四角の一覧と選択が両方で同じ (四角は `f32` の `to_bits` で比べる)。 確定の後に選択が外れないこと (Review Focus) も同じテストで確かめる
- [ ] **Step 2: 実装の前から成功するので、Task 3 と同じ一時的な変異で失敗することを確かめて戻す**
- [ ] **Step 3: 成功を確かめる** — `cargo test -p vox-app` 失敗 0
- [ ] **Step 4: コミット** — `test: フレーズを共有しても表示が変わらないことを確かめる`

## 検証 (オーケストレーターが手順 4 で行う)

- 4 つの検査 (fmt、clippy、test、deny)
- M1: `cargo test -p vox-core --release history_growth -- --ignored --nocapture --test-threads=1` で (a)・(b)・(m)・(c) を取り直し、`docs/thoughts/<実施日>-f095-history-phrase-sharing-measurement.md` に、環境、コミット、コマンド、#185 の (b) の値と並べた (b) の値 (`history.bin`、編集履歴のメモリ、版あたりの `Arc`、プロセスのメモリ、ワーカーの直列化の時間) を書く。 f096 は未マージと書く。 (b) の版あたりの編集履歴のメモリとワーカーの直列化の時間が #185 の値より小さく、版あたりの `history.bin` の増えが #185 の値以下であることを確かめる
