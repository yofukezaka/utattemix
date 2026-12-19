# f091 `Fixture::load` を通らないテストの経路でも出力ストリームの開き直しを待つ Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `Fixture::load` を通らない読み込み・開く・差し替え・「新規プロジェクト」の後のテストの経路で、出力ストリームの開き直しの結果と配置の落ち着きを待ってからテストの本体に進むようにする。

**Architecture:** `app_tests.rs` の `Fixture` に、開き直しを待つ補助の関数 2 つ (`wait_reopen` と `wait_jobs_and_reopen`) を足す。 どちらも `Fixture::load` と同じ形 (`settle` のあとに `harness.run()`) で待つ。 `open_dir` と `replace_by_opening_a_project` はこの補助の関数で待つように変え、テストと補助の関数の `start_load` などの後の `wait_jobs()` を、`### 待つ経路` の規則に当たるものだけ置き換える。 アプリのコードは変えない。

**Tech Stack:** Rust、egui_kittest (`Fixture::harness`)、vox-engine の `FakeOutput` (`block_opens` / `release_opens` / `wait_until_open_blocked`)

**Spec:** `docs/superpowers/specs/2026-12-19-f091-test-wait-output-reopen.md` (design doc: `docs/superpowers/specs/2026-12-19-carryover-perf-and-test-design.md`、Issue #144)

## Global Constraints

- 変えてよいファイルは `crates/vox-app/src/app_tests.rs` と `crates/vox-app/src/app_tests/` 配下だけ (T4)。 アプリのコードに関数を足さない
- 既存のテストの期待値 (literal) と、確かめている内容を変えない。 待ちを足すだけにする (T5)
- 待ち方は `Fixture::load` と同じ形 (`self.settle(); self.harness.run();`)。 結果を見て条件が満たされるまで描画を繰り返す形にしない
- `Fixture::load` の本体は変えない (範囲外)
- `Fixture::wait_jobs` の本体は変えない (解析のジョブの待ちにも使われるため。 f068 の判断記録の「判断 1」)

## 実装計画で決めること への答え

### 待ちを入れる場所

- `Fixture::wait_reopen(&mut self)` を `app_tests.rs` の `impl Fixture` (`wait_jobs` の直後) に足す。 本体は `self.settle(); self.harness.run();` の 2 行。 「新規プロジェクト」が確認なしで済んだ直後のように、ジョブを待たずに操作が完了する経路で使う
- `Fixture::wait_jobs_and_reopen(&mut self)` を同じ場所に足す。 本体は `self.wait_jobs(); self.wait_reopen();`。 読み込み・開く・差し替えのジョブの終わりを待つ経路で使う
- `wait_jobs` には入れない (Global Constraints)。 「新規プロジェクト」を選ぶ専用の補助の関数は作らない (確認ダイアログが出るかどうかで完了の時点が違い、選ぶ・答えるの手順は既存のテストのままにして、完了した後に `wait_reopen` / `wait_jobs_and_reopen` を 1 行足すほうが既存のテストを変えずに済むため)
- `Fixture::open_dir` と `Fixture::replace_by_opening_a_project` の `self.wait_jobs(); self.harness.run();` を `self.wait_jobs_and_reopen();` に置き換える。 `open_outcome` などは `open_dir` を通るので、それだけで待つ

### 待つ経路の規則に当たる箇所の一覧

規則: 出力のレートを変えうる操作 (トラックの読み込み (メニュー・`session_mut().start_load`・ドロップ)、プロジェクトを開く、差し替え、「新規プロジェクト」) が完了するのを待ち、その後にテストの本体 (確認や次の操作) が続く経路。 `Fixture::load` を通るものは除く。

置き換えるもの (`wait_jobs()` → `wait_jobs_and_reopen()`。 「新規プロジェクト」が確認なしで完了した直後は `wait_reopen()` を足す。 確認に「保存しない」などで答えてから `wait_jobs()` で待つものは `wait_jobs_and_reopen()` に置き換える):

| ファイル | 箇所 (行は main の 4a88724 時点) |
| --- | --- |
| `app_tests.rs` | 補助なしの `start_load` + `wait_jobs`: 1005、2305、2317、2335、2349、2363、2382、2393、2404、2418、2429 |
| `app_tests/analysis.rs` | 274 |
| `app_tests/audio.rs` | `load_numbered` (159)、427、774、816、853、863、891 |
| `app_tests/autosave.rs` | 1599 (`session_mut().start_load` の後の 1600)。 「新規プロジェクト」の 1767 (確認の後の 1769)、2076 |
| `app_tests/auto_correction.rs` | 「新規プロジェクト」の 983、1118、1684 |
| `app_tests/compare.rs` | 183、「新規プロジェクト」の 263 |
| `app_tests/curve_draw.rs` | 「新規プロジェクト」の 257 |
| `app_tests/drop_load.rs` | `loaded_by_menu` (100)、`loaded_by_drop` (114)、137、157、328、384 (止めた読み込みを放した後の `wait_jobs`)、398、415、441 のうち、その後にテストの本体が続くもの |
| `app_tests/guide.rs` | 981、1601、1639・1641、1858 |
| `app_tests/inspector.rs` | 1256 (止めた読み込みを放した後) |
| `app_tests/key_select.rs` | 351、「新規プロジェクト」の 203、265 |
| `app_tests/layout_and_hints.rs` | 「新規プロジェクト」の 54 |
| `app_tests/logging.rs` | 144 |
| `app_tests/loudness_graph.rs` | 「新規プロジェクト」の 1124 |
| `app_tests/note_selection.rs` | 「新規プロジェクト」の 287 |
| `app_tests/other_vocal_overlay.rs` | 277、351 |
| `app_tests/panes.rs` | 「新規プロジェクト」の 862、1009 |
| `app_tests/pitch_move.rs` | 「新規プロジェクト」の 131 |
| `app_tests/project.rs` | `open_dir`、`replace_by_opening_a_project`、3133、「新規プロジェクト」を選ぶテスト (`file_item("新規プロジェクト")` を全件検索して、上の規則で分ける) |
| `app_tests/theme.rs` | `load_roles` (84) |
| `app_tests/vocal_editor.rs` | 415 |

上の表は `rg -n 'start_load\(|file_item\("新規プロジェクト"\)|drop_files\(' crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests` の結果を規則で分けたもの。 実装者はこの検索をやり直し、表から漏れた箇所があれば同じ規則で分ける。

置き換えないもの (対象にしない):

- 途中の状態を確かめるもの: `app_tests.rs` の u7 (1184)、u8 (1202、キャンセルしてトラックを加えない)、u14 (1270)、u16 (1641)、u21 (1225・1227) の `Fixture::stopping` を使うテスト。 テストの最後の片付けの `wait_jobs` (後に確認が続かないもの) も置き換えない
- `drop_load.rs` の `wait_jobs_started` で途中を確かめる部分 (267〜278 の途中、380〜381、461 の「新規プロジェクト」とその後の途中の状態の確認)
- `menu.rs` のジョブの最中のメニューの状態を確かめるテスト (707〜 の `PROJECT_ITEMS`)
- `autosave.rs` 1869・2010、`project.rs` 3216: 復旧などの別のジョブを止めたまま `step_until` で読み込みの終わりだけを待ち、止めている間の状態を確かめるテスト
- `autosave.rs` 288、`project.rs` 313: `Fixture` を使わずに `Session` だけでプロジェクトを作る補助の関数 (描画がない)
- 開き直しを止めたまま (`block_opens` を放す前に) 確かめるテスト (`audio.rs`・`calibrate.rs` にある既存のもの)

### T1〜T3 のテストの作り方

- 置き場所: `crates/vox-app/src/app_tests/calibrate.rs` の `// ---- 読み込みの後の出力ストリームの開き直し (Issue #141) ----` の節の末尾に、`// ---- Fixture::load を通らない経路の開き直しの待ち (Issue #144) ----` の節を足して置く
- 形は同じ節の `load_waits_for_the_stream_reopen_so_the_no_cover_vocal_notice_is_gone` (193〜227 行) に合わせる: `FakeOutput::new(vec![super::audio::speakers()])` と `Fixture::with_audio`、`fake.block_opens()`、別のスレッドで `wait_until_open_blocked()` のあと 1 秒置いて `release_opens()`、確かめた後に `releaser.join().unwrap()`
- どの補助の関数の経路で確かめるか: T1 は `start_load` + `wait_jobs_and_reopen`、T2 は `open_dir`、T3 は「新規プロジェクト」(確認なしで完了する状態) + `wait_reopen`

### T4 を確かめる方法

worktree で `git diff --name-only origin/main...HEAD` を実行し、出力が `docs/superpowers/plans/2026-12-19-test-wait-output-reopen.md`、`docs/thoughts/` 配下の判断記録、`crates/vox-app/src/app_tests.rs`、`crates/vox-app/src/app_tests/` 配下だけであることを確かめる (オーケストレーターが手順 4 で実行する)。

### 負荷の下での繰り返しの実行

行う。 回数は 5 回。 `cargo test -p vox-app` を既定の並列で 5 回続けて実行し、5 回とも失敗 0 であることを確かめる (オーケストレーターが手順 4 で実行する)。 f068 の 120 回は観測した失敗の再現と解消の確認のためで、本 Issue は失敗を観測していない予防の変更のため、回数を減らす。

### 各検証項目を確かめる手段

| ID | 手段 | 期待値 | 置き場所 |
| --- | --- | --- | --- |
| T1 | `cargo test -p vox-app wait_jobs_and_reopen_waits_for_the_stream_reopen_after_start_load` | PASS | `calibrate.rs` |
| T2 | `cargo test -p vox-app open_dir_waits_for_the_stream_reopen` | PASS | `calibrate.rs` |
| T3 | `cargo test -p vox-app new_project_wait_reopen_waits_for_the_stream_reopen` | PASS | `calibrate.rs` |
| T4 | 上の `git diff --name-only` | 上の一覧のファイルだけ | — |
| T5 | `cargo test --workspace` と、レビューでの `git diff origin/main...HEAD -- crates` の確認 (消した行が `wait_jobs()` / `harness.run()` の待ちだけで、`assert` の literal を変えていない) | 失敗 0 | — |

## Review Focus

- 確認ダイアログが出る「新規プロジェクト」: 確認に答える前に `wait_reopen` を入れると、ダイアログが出ている間に待つことになる。 答えて完了した後に入れていること
- ストリームの開き直しが起きない経路 (読み込みの失敗、レートが変わらない読み込み) でも `wait_jobs_and_reopen` が止まらずに戻ること (`wait_audio_idle` は要求がなければすぐ戻る)。 既存のテストの成功で確かめる
- 再生中のテストでの `wait_reopen`: `settle` は `run_steps(3)` で決まった回数だけ描画するが、後の `harness.run()` は再生中だと描画を求め続ける。 再生を始めた後の箇所に足していないこと
- `Fixture::stopping` を使うテストで、止めた読み込みを放す前に待ちを入れていないこと (放す前に入れると `wait_jobs` が終わらない)
- 置き換えた箇所で、元の `wait_jobs()` の後にあった `harness.run()` を残して二重に描画しても結果は変わらないが、`open_dir` と `replace_by_opening_a_project` は置き換えで 1 行にまとめる

---

### Task 1: 待ちの補助の関数と T1〜T3 のテスト

**Files:**
- Modify: `crates/vox-app/src/app_tests.rs` (`wait_reopen`、`wait_jobs_and_reopen` を `wait_jobs` の直後に足す)
- Modify: `crates/vox-app/src/app_tests/project.rs` (`open_dir`、`replace_by_opening_a_project`)
- Test: `crates/vox-app/src/app_tests/calibrate.rs`

**Interfaces:**
- Produces: `Fixture::wait_reopen(&mut self)`、`Fixture::wait_jobs_and_reopen(&mut self)` (どちらも `app_tests.rs` の `impl Fixture`。 `app_tests/` のモジュールから呼べる可視性にする。 既存の `start_load` などと同じ `fn` (同じ親モジュールの子から呼べる) でよい)

- [ ] **Step 1: T1〜T3 のテストを書く**

3 つとも、`load_waits_for_the_stream_reopen_so_the_no_cover_vocal_notice_is_gone` と同じ `fake` / `releaser` の形を使う。 確かめる部分は次のとおり。

```rust
#[test]
fn wait_jobs_and_reopen_waits_for_the_stream_reopen_after_start_load() {
    // with_audio("reopen_start_load", &fake, None)。 起動直後は NO_COVER_VOCAL_NOTICE が出ている
    // fake.block_opens() と releaser を用意してから:
    let path = fixture
        .tmp
        .write("lane.wav", &wav_pcm16(1, 44100, &vec![1000i16; 44100]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs_and_reopen();
    assert!(!fixture.has_label(NO_COVER_VOCAL_NOTICE), "待ちから戻った時点で知らせが消えている");
    let tabs_top = fixture.app().layout().lower_tabs.map(|rect| rect.top());
    fixture.harness.run_steps(3);
    assert_eq!(fixture.app().layout().lower_tabs.map(|rect| rect.top()), tabs_top, "待ちから戻った時点で下段の位置が落ち着いている");
    releaser.join().unwrap();
}

#[test]
fn open_dir_waits_for_the_stream_reopen() {
    // with_audio("reopen_open_dir", &fake, None)。 起動直後は NO_COVER_VOCAL_NOTICE が出ている
    // 44100 Hz・44100 フレームの WAV を一時フォルダに書き、それを参照するプロジェクトを
    // super::project::make_project(fixture.tmp.path(), "reopen_project", &[&path], &[]) で作る
    // fake.block_opens() と releaser を用意してから:
    fixture.open_dir(&dir);
    assert_eq!(fixture.track_count(), 1, "開けた");
    assert!(!fixture.has_label(NO_COVER_VOCAL_NOTICE), "開いて戻った時点で知らせが消えている");
    // 下段の位置が続けて 3 回描画しても動かない (T1 と同じ確かめ方)
    releaser.join().unwrap();
}

#[test]
fn new_project_wait_reopen_waits_for_the_stream_reopen() {
    // with_audio("reopen_new_project", &fake, None)。 44100 Hz・44100 フレームの WAV を
    // fixture.load(&path) で読み込み、NO_COVER_VOCAL_NOTICE が消えていることを確かめる
    // 変更のない状態にするため save_as("reopen_new") で保存する (確認なしで「新規プロジェクト」になる)
    // fake.block_opens() と releaser を用意してから:
    fixture.file_item("新規プロジェクト");
    assert!(!fixture.has_label(super::project::CONFIRM), "確認なしで新規プロジェクトになる");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    assert!(fixture.has_label(NO_COVER_VOCAL_NOTICE), "待ちから戻った時点で知らせが出ている");
    // 下段の位置が続けて 3 回描画しても動かない (T1 と同じ確かめ方)
    releaser.join().unwrap();
}
```

`make_project`、`CONFIRM`、`save_as` の可視性が足りなければ、`pub(super)` を付ける (テストのコードの中なので T4 に収まる)。

- [ ] **Step 2: RED を確かめる**

Run: `cargo test -p vox-app open_dir_waits_for_the_stream_reopen`
Expected: FAIL (今の `open_dir` は開き直しを待たないため、「開いて戻った時点で知らせが消えている」が失敗する。 開き直しを放す前に戻る)

T1 と T3 は、まず `wait_jobs_and_reopen()` / `wait_reopen()` の代わりに今の待ち (`wait_jobs()` / 何もしない) で書いて FAIL を確かめ、そのあと補助の関数に書き換える。 確かめた FAIL の出力を完了報告に貼る。

- [ ] **Step 3: `wait_reopen` と `wait_jobs_and_reopen` を足し、`open_dir` と `replace_by_opening_a_project` の `self.wait_jobs(); self.harness.run();` を `self.wait_jobs_and_reopen();` に置き換える**

doc コメントに、`Fixture::load` と同じ理由 (開き直しの結果は次の描画で反映され、消えた・出た知らせの分の配置はその次の描画で落ち着く。 Issue #141・#144) を書く。

- [ ] **Step 4: GREEN を確かめる**

Run: `cargo test -p vox-app reopen`
Expected: 既存の 2 つと新しい 3 つを含めて PASS

Run: `cargo test -p vox-app project::`
Expected: PASS (`open_dir` を使う既存のテストが期待値を変えずに成功する)

- [ ] **Step 5: Commit**

```bash
git add crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests/project.rs crates/vox-app/src/app_tests/calibrate.rs
git commit -m "test: 開く・読み込み・新規プロジェクトの後に出力ストリームの開き直しを待つ補助の関数を足す"
```

### Task 2: 待つ経路の各箇所に待ちを入れる

**Files:**
- Modify: `### 待つ経路の規則に当たる箇所の一覧` の表のファイル (`crates/vox-app/src/app_tests.rs` と `crates/vox-app/src/app_tests/` 配下)

**Interfaces:**
- Consumes: Task 1 の `Fixture::wait_reopen()`、`Fixture::wait_jobs_and_reopen()`

- [ ] **Step 1: 検索をやり直して箇所を確定する**

Run: `rg -n 'start_load\(|file_item\("新規プロジェクト"\)|drop_files\(' crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests`
表と「置き換えないもの」に当てはめ、どちらにも当たらない箇所は同じ規則で分ける。 分けた結果 (置き換えた箇所と、置き換えなかった箇所とその理由) を完了報告に表で書く。

- [ ] **Step 2: 表の箇所を置き換える**

- `start_load` / ドロップ / `session_mut().start_load` の後の `wait_jobs()` → `wait_jobs_and_reopen()`
- 確認なしで完了する「新規プロジェクト」の `file_item("新規プロジェクト")` の直後 → `wait_reopen()` を 1 行足す
- 確認に答えてから `wait_jobs()` で待つ「新規プロジェクト」 → その `wait_jobs()` を `wait_jobs_and_reopen()` に置き換える
- `assert` とその literal、操作の順序は変えない

- [ ] **Step 3: テストを実行する**

Run: `cargo test -p vox-app`
Expected: 失敗 0 (`test result: ok.`)

Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 警告 0

- [ ] **Step 4: Commit**

```bash
git add crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests
git commit -m "test: Fixture::load を通らない読み込み・新規プロジェクトの後でも出力ストリームの開き直しを待つ"
```
