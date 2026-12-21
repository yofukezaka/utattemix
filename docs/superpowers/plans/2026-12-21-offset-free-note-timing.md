# 開始位置補正で音符を複製しない 実装計画 (Issue #206 / f096)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符が開始位置補正を足す前の時刻を持つようにし、`Command::SetOffset` がトラックの `offset` だけを変えるようにする。 保存形式を版 7 に上げ、版 6 以前は開くときに読み替える。

**Architecture:** 音符の時刻の型は `TrackFrame` のまま、意味を「開始位置補正を 0 としたときの出力時刻」に改める。 使う側で補正を足すのは表示の `note_body_rect` だけで、音符を作る処理 (再解析・分割・結合) は補正 0 の時間の基準で時刻を作る。 読み替えは vox-io のモデルへの変換 (`track_from_json`) で、ファイルの版が 7 未満のときに、読み込んだ (切り詰めた後の) `offset` を音符の時刻から引く。 版の番号は `Migrations` に版 6 → 版 7 の恒等の関数を足して 7 にする。

**Tech Stack:** Rust、serde_json、egui

**Spec:** [docs/superpowers/specs/2026-12-20-f096-offset-free-note-timing.md](../specs/2026-12-20-f096-offset-free-note-timing.md) (design doc: [2026-12-20-history-memory-reduction-design.md](../specs/2026-12-20-history-memory-reduction-design.md))

## Global Constraints

- ユーザーに見える挙動 (画面の位置、当たり判定、再生とレンダリングの出力、Undo の単位) を変えない。 再生とレンダリングは `src` だけを使う今の経路を変えない
- 期待値を変えてよい既存のテストは、feature doc の `### 既存のテスト` の 3 つの区分だけ。 ほかは期待値を変えずに成功させる (T14)
- 版 6 以前 (版 1〜6) のファイルは読み替えて開け、7 より大きい版は今と同じく `NewerVersion` などで開けない。 アプリが書くファイルの版は 7
- 読み込みでファイルを書き換えない (原則 1)。 依存ライブラリを足さない。 件数の上限を入れない。 #185 の判断記録を編集しない
- テストの期待値は literal で書き、境界 (補正が負・0・正、版 6 と 7、版 7 と 8 など) は両側で確かめる

## 実装計画で決めること への答え

- **時刻の型:** `TrackFrame` のまま持つ (別の型を足すと音符・保存・表示・テストの全体に及び、変更の量が大きいため)。 `TimingLayers`・`OutputSpan` の doc コメントと `docs/tech-spec.md` に「音符の時刻は、開始位置補正を 0 としたときの出力時刻 (`TrackFrame` の値として持つが、開始位置補正を足していない)。 画面に置くときに、表示の時間の基準の開始位置補正を足す」と書く
- **`note_body_rect` の補正の足し方:** `span.start` に `timebase.offset()` を `i64::saturating_add` で足してから `seconds_at` に渡す (終わりも同じ足した開始から長さを足す)。 今の終わりの計算と同じく、`i64` に収まらなければ端で止める (アプリの作る値では起きない)
- **`VocalAnalysis::shifted`:** 消す (製品のコードで使わなくなり、テスト `shifted_moves_base_and_manual_starts_and_keeps_src` も消す。 区分 1 に当たる)
- **読み替えの場所:** モデルへの変換で行う。 `history.bin` の JSON は音源のサンプルレートを持たず、`MigrationFn = fn(Value) -> Value` では限度で切り詰めた `offset` を求められないため。 `Migrations::default()` の `project` と `history` に恒等の `migrate_project_v6_to_v7`・`migrate_history_v6_to_v7` を足し (今の版が 7 になる)、doc コメントに「音符の時刻の読み替えはモデルへの変換 (`track_from_json`) が、ファイルの版が 7 未満のときに行う」と書く。 `read_project` が読んだ元の版 (移行の前の `schema_version`) を `parse_project` と `parse_history` に渡し、`track_from_json` が `offset` を切り詰めた後に、版が 7 未満なら、そのトラックの全音符の `timing.base.start` と、値があれば `timing.manual.start` から、切り詰めた後の `offset` を引く
  - `history.bin` の読み込みのフレーズのキャッシュは、版が 7 未満のときは (フレーズの鍵, 引く `offset`) を鍵にする。 これで `offset` の違うトラックの項目は別の読み替えたフレーズを持ち、同じ `offset` の項目どうしは共有する。 鍵の名前は付け替えない (JSON を書き換えないため)
  - 「既定より新しい移行」を持つテスト用の `Migrations` (版 8 以上) でも、判断は元のファイルの版が 7 未満かどうかだけで行う
- **引き算が `i64` に収まらないとき:** `checked_sub` が `None` なら不正なファイルとする (`project.json` は今の不正な値と同じ扱いで開けない、`history.bin` は編集履歴を読み込めない)。 アプリが書いたファイルでは起きない
- **読み替えの後に中身が同じになったフレーズ:** まとめない (次の保存で中身のハッシュにより 1 つになる。 f095 の確定の共有にも影響しない)
- **ADR:** 書く。 `docs/adr/0040-note-timing-without-offset-and-schema-v7.md` に、ADR 0038 と同じ形 (背景、選択肢の表、決定) で、音符の時刻が開始位置補正を含まないことと保存形式の版 7 を記録し、ADR 0017 の `TrackFrame` の関係を音符については改めることを書く。 `- 対象クレート: なし`
- **`a_draft_with_new_arcs_and_the_same_values_as_the_base_pushes_nothing_on_commit` の別の `Arc` の版:** 製品のコマンドで作る。 テストの基の文書で、音符 1 つに `center.manual` (たとえば 5000.0) を持たせておき (`reset_with_analysis` の組み立てで与え、履歴は積まない)、トランザクションの中で `update_transaction` に `SetNoteCenters` でその音符を別の値 (5100.0) にし、もう一度元の値 (5000.0) にする。 仮の版は値が基の版と同じで、ドキュメント・トラック・そのフレーズの `Arc` が別になる。 テストの期待値と確かめる性質 (`!Arc::ptr_eq` の 3 つ、`**session.document() == *base`、確定が `false`、`history_len` が 0、最初の音符の開始) は変えない。 製品のコマンドで作れなかった場合だけ、テストの補助の関数でフレーズを複製したドキュメントを使い、完了報告に理由を書く
- **「今」の値・位置と比べる方法:** 補正を足した位置を式で求めた literal の値で比べる (変更の前に記録した値は使わない)。 位置を比べるテスト (T2・T3・T7) は実装の前から成功しうる
- **T11 の `history.bin`:** vox-io のテストの中で手で組み立てた版 6 の JSON (既存の版 6 の書き込みの補助の関数があればそれを使う) で作る
- **版の番号に依存する既存のテスト:** 新しい版として使う値は 8 (8 を「既定より新しい」に使っているテストは 9)。 名前の改め方は、名前の中の版の番号を、改めた後の値に替える (`..._version_6_...` → `..._version_7_...`、`v7_is_newer_version` → `v8_is_newer_version`、`p2_version_6_is_migrated_and_version_8_is_newer` → `p2_version_7_is_migrated_and_version_9_is_newer`、`write_project_v6` → `write_project_v7`、`saved_v6` → `saved_v7`)。 今の版を表す golden の `"schema_version": 6` は 7 に改める。 版 1〜5 を表すテストと fixture は改めない。 一覧は調べた結果 (下の「既存のテストの区分」) を出発点にし、実装者が `git grep` で漏れを確かめて完了報告に一覧を書く
- **実装の前から成功する項目の RED:** T2〜T8、T14 は、実装の後に一時的な変異 (`note_body_rect` で補正を足さない、`SetOffset` で `shifted` 相当のずらしを戻す、など) を入れて失敗することを確かめ、戻す (コミットしない)。 完了報告に失敗の出力を貼る
- **確かめる手段:** すべて `cargo test`。 M1 は計測と判断記録 (オーケストレーターが行う)

### 既存のテストの区分 (調べた結果。 行番号は e8d4cdd の時点)

- 区分 1 (開始位置の変化で音符の時刻がずれることを確かめる): `crates/vox-core/src/history_tests.rs` 590 `drag_shifts_notes_by_the_net_change_once` (期待値を 4800 に)、648 `a_draft_with_a_changed_note_value_is_pushed_on_commit_and_a_discard_returns_to_the_base` (`4800 + 300` などを 4800 に。 確かめる性質「値の違う仮の版は確定で積み、破棄で基の版に戻る」は、開始位置補正の値で確かめる)、`crates/vox-model/src/analysis.rs` 1340 `shifted_moves_base_and_manual_starts_and_keeps_src` (消す)、`crates/vox-core/src/command.rs` 1276・1287・1299 の `set_offset_*` (音符の時刻が変わらず、`offset` が変わることを確かめる形に改める。 切り詰めの期待値 ±172_800_000 は変えない)
- 区分 2 (開始位置補正で音符の時刻がずれることを前提にした `project.json` の中身): 実装者が見つけたものを完了報告に挙げる
- 区分 3 (版の番号): 今の版が 6 であることを確かめるもの → 7。 `crates/vox-io/src/project_tests.rs` 590・1279・3631・4456・4489・6328・6337・6341・7236・7787、補助の関数 `write_project_v6` (8314)・`saved_v6` (7669)、golden の `"schema_version": 6` (531・2598・2625・2676・2742・2793・3220・3837)、`crates/vox-core/src/project_tests.rs` 2143、`autosave_tests.rs` 1086、`recovery_tests.rs` 779・1967・1988・2123・2163・2201、`pitch_marks_tests.rs` 1546・1607、`crates/vox-app/src/app_tests/project.rs` 1971・2814。 7 を「アプリより新しい版」に使うもの → 8 (8 を使うものは 9)。 vox-io `project_tests.rs` 1292・1348・1361・8191〜8214、vox-core `project_tests.rs` 1139・2119・2159・2182、`autosave_tests.rs` 1105〜1116、`recovery_tests.rs` 996・1768〜1780、`app_tests/project.rs` 1955・2000・2031・2854、`app_tests/autosave.rs` 2044・2073

## Review Focus

- 開始位置補正が限度の外側の値で保存された版 6 のファイル: 切り詰めた後の値を引くこと (T9 の限度の外側の場合)
- `history.bin` の版が `project.json` の版と違うファイル: 今と同じく読み込まない (版 6 の `project.json` と版 7 の `history.bin` の組で、版 7 の読み替えを当てないこと)。 Task 2 のテスト `a_v6_project_with_a_v7_history_header_does_not_read_the_history`
- ドラッグ中の仮の版: `update_transaction` で `SetOffset` を何度当てても、フレーズの `Arc` が基の版と同じ (T1 の仮の版の場合)
- 解析結果を持たないトラックの `SetOffset` と、版 6 のファイルの解析結果のないトラック: 落ちずに今どおり (T1・T9)
- 開始位置補正が負のトラックの表示で、音符の時刻が 0 より小さい位置に来るとき: `note_body_rect` が今と同じ四角を返す (T2 の負の補正)

---

### Task 1: 音符の時刻から開始位置補正を外す (vox-model、vox-core、vox-app)

**Files:**
- Modify: `crates/vox-core/src/command.rs` (`SetOffset` で `shifted` を呼ばない。 `ApplyAnalysis` の時間の基準を `TrackTimebase::new(sample_rate, FrameOffset(0))` に)
- Modify: `crates/vox-core/src/note_edit.rs` と、その呼び出し元 (分割・結合で `base_timing` に渡す時間の基準を補正 0 に)
- Modify: `crates/vox-model/src/analysis.rs` (`shifted` とそのテストを消す。 `TimingLayers`・`OutputSpan` の doc コメント)
- Modify: `crates/vox-app/src/vocal_editor_view.rs` (`note_body_rect`)
- Modify: 区分 1 のテスト (`history_tests.rs`、`command.rs`)
- Test: `crates/vox-core/src/command.rs`・`history_tests.rs`・`note_edit` のテスト、`crates/vox-app/src/app_tests/` のボーカル編集と半透明の音符のテスト

**Interfaces:**
- Produces: 音符の `timing` は補正を足す前の時刻。 `note_body_rect(geometry, timebase, note)` は `timebase.offset()` を足した位置に置く (シグネチャは変えない)

- [ ] **Step 1: テストを書く**
  - T1 (`command.rs`): 解析結果を持つトラックに `SetOffset` で 1000、-500、同じ値を当てると、`offset` が 1000、-500 になり、フレーズの `Arc` が前の版と `ptr_eq`、音符の `timing.base.start` が 4800 のまま。 同じ値は版を作らない (`None`)。 解析結果のないトラックも `offset` だけ変わる。 トランザクションの `update_transaction` で `SetOffset` を 3 回当てても、仮の版のフレーズが基の版と `ptr_eq`
  - T4 (`command.rs` か再解析のテスト): 開始位置補正 1000 のトラックで再解析すると、新しい音符の `timing.base.start` が「補正 0 で同じ解析をしたときの値」と同じ literal (残したフレーズの音符の時刻も補正を引いた値)、識別子と補正の記録は補正 0 のときと同じ。 補正 0 のトラックでは今と同じ値
  - T5 (`note_edit` のテスト): 開始位置補正 1000 のトラックで分割・結合すると、できた音符の `timing.base.start` が補正 0 のときと同じ literal
  - T2・T3・T7 (vox-app): 開始位置補正が -500・0・1500 のトラックで、表示対象の音符の四角 (左端と右端) が、補正を足した出力時刻から求めた literal の位置。 開始位置補正を変えると、音符・ピッチカーブ・声の大きさのグラフの横の位置が同じ量だけ動く。 補正の違う 2 本のボーカルのトラックで、半透明の音符がそれぞれ自身の補正で置かれる。 数値の入力 1 回とドラッグ 1 回が 1 回の Undo で戻り、戻した版と Redo した版の四角が literal の位置。 同じ値の入力と、量が 0 に戻ったドラッグは版を積まない。 既存のテストで同じことを確かめているものがあれば、それを使い新しく書かない (完了報告に挙げる)
- [ ] **Step 2: 失敗を確かめる** — T1・T4・T5 が失敗 (今は時刻がずれる)。 T2・T3・T7 は Step 4 の後に変異で確かめる
- [ ] **Step 3: 実装する** — 上の Files のとおり。 区分 1 のテストを「実装計画で決めること への答え」のとおり改める
- [ ] **Step 4: 成功を確かめる** — `cargo test --workspace` 失敗 0 (区分 1 以外の既存のテストは期待値を変えない。 版の番号のテストはこのタスクでは変えない)。 `note_body_rect` で補正を足さない変異で T2・T3・T7 が失敗し、`SetOffset` で音符をずらす変異で T1 が失敗することを確かめて戻す
- [ ] **Step 5: コミット** — `feat: 音符の時刻から開始位置補正を外し、開始位置補正の変更で音符を複製しない`

### Task 2: 保存形式の版 7 と読み替え (vox-io、vox-core、vox-app のテスト)

**Files:**
- Modify: `crates/vox-io/src/project.rs` (`Migrations::default()` に恒等の 6 → 7、`read_project` から元の版を渡す)
- Modify: `crates/vox-io/src/project_format.rs` (`parse_project`・`parse_history`・`track_from_json` に元の版を渡し、7 未満なら引く。 フレーズのキャッシュの鍵)
- Modify: 区分 3 のテスト (vox-io、vox-core、vox-app)
- Modify: `docs/tech-spec.md` の `## 永続化` (版 6 の項目の後に版 7 の項目)
- Test: `crates/vox-io/src/project_tests.rs`、`crates/vox-core/src/recovery_tests.rs`

**Interfaces:**
- Consumes: Task 1 の音符の時刻の意味
- Produces: 今の版 7。 `parse_project(.., file_version: u32)`、`parse_history(.., file_version: u32)` (引数の位置は実装者が決める)

- [ ] **Step 1: テストを書く**
  - T9: 版 6 の `project.json` で、`offset` が -500・0・1500 と、限度の外側 (限度は `FrameOffset::limit(sample_rate)`。 44100 Hz なら 3600 秒分の 158_760_000) の値 (たとえば 200_000_000 → 158_760_000 を引く) のトラックの、`timing.manual` があるものとないものの音符が、`timing.base.start` と `timing.manual.start` が「ファイルの値 − 切り詰めた後の offset」の literal になり、`src` などほかの値は変わらない。 解析結果のないトラックも開ける
  - T10: 版ごとに `offset` の違う (0 → 1000 → -300) 版 6 の `history.bin` を開くと、各版の音符の時刻が「ファイルの値 − その版のトラックの offset」の literal
  - T11: 同じフレーズの鍵を `offset` 0 と 1000 の 2 つのトラックの項目が参照する版 6 の `history.bin` で、それぞれの版の音符の時刻がその版の offset を引いた値になり、同じ offset の 2 つの項目は同じ `Arc` のフレーズを持つ
  - T12 (`recovery_tests.rs`): 版 6 の自動保存のフォルダから復旧すると T9・T10 と同じ値になり、元の `project.json` と `history.bin` のバイト列が変わらない
  - T13: 版 7 で保存した 2 つのファイルの版が 7 で、開き直すと同じドキュメントと履歴。 版 6 から開いて保存すると版 7 で書かれ、音符の時刻は読み替えた値
  - T15: 版 6 は読み替え、版 7 は読み替えない (同じ JSON の中身で版の番号だけを変えた 2 つで、音符の時刻が違う literal)。 版 8 は `project.json` も `history.bin` のヘッダーも `NewerVersion` などで開けない
  - Review Focus: 版 6 の `project.json` と版 7 の `history.bin` のヘッダーの組で、今と同じく編集履歴を読み込まない
  - 引き算が `i64` に収まらない版 6 のファイル (`timing.base.start` が `i64::MIN + 10`、`offset` が 1000) は不正として開けない
- [ ] **Step 2: 失敗を確かめる** — T9〜T13・T15 が失敗
- [ ] **Step 3: 実装する** — 上のとおり。 区分 3 のテストを改める (名前の改め方は「実装計画で決めること への答え」)。 `docs/tech-spec.md` の `## 永続化` に版 7 の項目 (スキーマバージョンを 7 にすること、音符の時刻に開始位置補正を足す前の値を書くこと、版 6 以前は読み込みで切り詰めた後の `offset` を引くこと、`history.bin` はトラックの項目ごとの `offset` を引くこと、ADR 0040) を足す
- [ ] **Step 4: 成功を確かめる** — `cargo test --workspace` 失敗 0。 区分 3 の改めたテストの一覧を完了報告に書く
- [ ] **Step 5: コミット** — `feat: 保存形式を版 7 にし、版 6 以前の音符の時刻を読み替える`

### Task 3: 再生とレンダリングの一致、文書 (vox-core、docs)

**Files:**
- Test: `crates/vox-core/src/render_playback_tests.rs` (またはその子モジュール)
- Modify: `docs/tech-spec.md` (音符の時刻と `TrackFrame` の記述。 120・127・138 行付近)
- Create: `docs/adr/0040-note-timing-without-offset-and-schema-v7.md`

- [ ] **Step 1: テストを書く** — T6: 開始位置補正 1000 のトラックで、音符を編集した部分と編集していない部分、補正率 0% の部分を含む再生の出力 (補正前の流れを含む) とレンダリングの出力を読み、編集していない部分と補正率 0% の部分が元の音とサンプルの `to_bits` で同じ、編集した部分の範囲が補正 0 のトラックと同じ `src` の範囲であることを確かめる。 T8: f087 の R1〜R3、A1、A2 に当たる既存のテスト (`history_tests.rs`・`playback_tests.rs` のリサンプラーの使い回しのテスト) が成功することを完了報告に名前で挙げる
- [ ] **Step 2: 変異で失敗を確かめる** — T6 は実装の後に書くので、再生の計画が `src` の代わりに `timing` を使うような変異は入れず、編集した部分の範囲を補正 0 と比べる assert が、開始位置補正を `src` に足す一時的な変異で失敗することを確かめて戻す
- [ ] **Step 3: 文書を書く** — `docs/tech-spec.md` の 120 行 (`TimingLayers` の `base` の説明)・127 行 (開始位置補正のコマンド)・138 行 (`TrackFrame` の表の行) を、音符の時刻は開始位置補正を足す前の時刻で、開始位置補正のコマンドはトラックの値だけを変え、表示で補正を足すことに改める。 ADR 0040 を書く
- [ ] **Step 4: 成功を確かめる** — `cargo test --workspace` 失敗 0
- [ ] **Step 5: コミット** — `docs: 音符の時刻の単位と保存形式の版 7 を文書に書く`

## 検証 (オーケストレーターが手順 4 で行う)

- 4 つの検査 (fmt、clippy、test、deny) と `pwsh scripts/check-adr.ps1`
- M1: `cargo test -p vox-core --release history_growth_c_offset -- --ignored --nocapture --test-threads=1` で (c) を取り直し (参考に (b)・(m) も)、`docs/thoughts/<実施日>-f096-offset-free-note-timing-measurement.md` に #185 の (c) の値と並べて書く。 f095 はマージ済みと書く。 版あたりの `Arc` の増えが 2 (`Document` とトラック) で、版あたりの `history.bin` の増えがトラックの項目 1 つと版の項目 1 つの分だけであることを確かめる
