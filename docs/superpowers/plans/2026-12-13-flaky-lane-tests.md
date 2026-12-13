# app_tests::lane の不安定さの修正 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `app_tests::lane` のテストが時々失敗する原因を、失敗時の診断の出力で突き止められるようにし、原因を特定できたら直す。

**Architecture:** テストのコード (`crates/vox-app/src/app_tests.rs`) だけを変える。 Task 1 で `assert_close` と `calibrate` の失敗時の出力を増やす。 Task 2 で負荷をかけて再現を試み、原因を調べて報告する (コードは変えない)。 Task 3 (原因を直す) は Task 2 の報告を受けてオーケストレーターがこの計画に追記する。 原因を特定できなかったときは Task 3 を作らず、Task 1 だけをマージする。

**Tech Stack:** Rust、egui / eframe 0.38、egui_kittest 0.38 (`Harness`)

**Spec:** [docs/superpowers/specs/2026-12-13-f068-flaky-lane-tests.md](../specs/2026-12-13-f068-flaky-lane-tests.md) (design doc: [2026-12-13-flaky-lane-tests-design.md](../specs/2026-12-13-flaky-lane-tests-design.md))、Issue #141

## Global Constraints

- 変えるのはテストのコード (`crates/vox-app/src/app_tests.rs` と `crates/vox-app/src/app_tests/` 配下) だけ。 原因がアプリ本体にあり、直すとユーザーから見える挙動 (表示・操作の結果・文言) が変わるときは、実装を止めてオーケストレーターに報告する
- `#[ignore]` を付けない。 `EPSILON` (`1e-3`) は変えない (原因を特定し、その広げ方を要することを PR で説明できる場合を除く)
- 失敗を検出してやり直す処理、テストや CI の再実行の設定、`calibrate` の調整を目標に合うまで繰り返す直し方を入れない。 繰り返す以外に直し方がないと分かったら実装を止めて報告する
- 既存のテストの期待値 (literal) を変えない。 変える必要が分かったら実装を止めて報告する
- `crates/vox-app/src/vocal_editor.rs` のテストの `assert_close` は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- コミットメッセージは `<種別>: <要約>` で要約は日本語。 #141 を閉じるキーワード (`Closes`、`Fixes` など) をコミットメッセージに書かない (閉じるのは PR 本文で、原因を特定できたときだけ)

## Review Focus

1. `calibrate` が成功する通常の経路で、メッセージの文字列を毎回組み立てても挙動が変わらないこと (既存の全テストが期待値を変えずに通る) — Task 1 の Step 6 で全テストを流す
2. パニックの位置を取るフックが、ほかのテストのスレッドのパニックを横取りしたり出力を消したりしないこと — Task 1 のフックは、捕まえる指定をしたスレッドだけで記録し、ほかは元のフックに渡す
3. 表示幅を指定しない `calibrate` で、メッセージが目標の表示幅を「指定なし」と出すこと (`Fixture::new` の中の呼び出しと見分けるため) — Task 1 の T2 のテスト
4. 表示の高さの確認で失敗したときも、表示幅の確認で失敗したときと同じ値がすべて出ること — Task 1 の T2 のテスト
5. Task 2 の繰り返しの実行で、lane のテストが実行されなかった回を成功に数えないこと — Task 2 の数え方

---

## 実装計画で決めること への回答 (feature doc / Issue の同名の節)

| 項目 | 決定 |
| --- | --- |
| 再現の方法 | `cargo test -p vox-app --no-run` で作ったテストバイナリを、4 プロセス同時に `app_tests::` で絞って実行する回を 1 ラウンドとし、ラウンドを繰り返す (CPU に負荷をかけるため)。 加えて `cargo test --workspace` の繰り返しも行う (Task 2) |
| 再現を試す打ち切りの目安 | 100 ラウンド (lane のテストが実行された回で 400 回) か、60 分の早い方で 1 回も失敗しなければ「再現せず」とする |
| 直した後の繰り返しで失敗したときの調べ直しの打ち切り | 調べ直しは 1 回まで。 2 回目の直し方でも Task 3 の 50 回の実行で失敗したら、直す変更を取り除いて「原因を特定できなかったとき」に従う |
| 調査用に一時的に記録する値と方法 | Task 2 の中で、必要なら `eprintln!` で `calibrate` の各段階の値や、2 回の `harness.run()` の間に変わった状態 (ジョブの有無、トラック数、通知の有無など) を出す。 調査用の出力はコミットしない |
| 原因が分かったときの直し方 | Task 2 の報告を受けて Task 3 に書く |
| メッセージの書式 | 下の「メッセージの書式」のとおり。 表示幅の確認と表示の高さの確認で共通の文字列を使い、先頭の `what` だけを変える |
| `calibrate`・`calibrate_default` の `#[track_caller]` | 両方に付ける。 失敗の位置が `calibrate` を呼んだテストの行 (または `with_parts_and_theme` の行) になる |
| T1・T2 を確かめる手段と置き場所 | 新しいテストのモジュール `crates/vox-app/src/app_tests/calibrate.rs` に置く。 T1 は、指定したスレッドのパニックの位置とメッセージを記録するフックで取り出す。 T2 は、目標を達成できない値で `calibrate` を呼び、`catch_unwind` でメッセージを取り出す。 書式は組み立ての関数を literal の入力で確かめる |
| T3 のコマンドと判定 | 下の「繰り返しの実行」のとおり |
| 各検証項目を確かめる手段 | T1・T2 は `cargo test`。 T3 は「繰り返しの実行」のスクリプト。 T4〜T7 は PR の差分と本文の確認 (コードレビューとオーケストレーター) |

### メッセージの書式

`calibrate` は、測った値を集めた `CalibrationReport` から次の 1 行の文字列を作り、`assert_close` の `what` に渡す。 数値は小数 3 桁、単位は px。

```
calibrate の表示幅 [目標: 表示幅=1000.000 表示の高さ=400.000 / ウィンドウ: 前=(1400.000, 800.000) 後=(1386.000, 812.000) / 1 回目の測定: 表示幅=1014.000 表示の高さ=388.000 / 調整後の測定: 表示幅=1000.000 表示の高さ=400.000]
```

- 先頭は、表示幅の確認なら `calibrate の表示幅`、表示の高さの確認なら `calibrate の表示の高さ`
- 表示幅を指定しないときは `表示幅=指定なし`
- `assert_close` は既存どおり `{what}: {actual} は {expected} のはず` でパニックする

### 繰り返しの実行 (T3、Task 2 の再現)

`cargo test --workspace 2>&1` を 1 回実行するごとに出力を調べる。

- lane のテストが実行された回: 出力に `^test app_tests::lane::.* \.\.\. (ok|FAILED)$` に当たる行が 1 行以上ある
- lane のテストが失敗した回: 出力に `^test app_tests::lane::.* \.\.\. FAILED$` に当たる行がある
- 数えるのは実行された回だけ。 実行された回が 50 回に達するまで続け、失敗が 0 回なら合格

---

### Task 1: assert_close と calibrate の失敗時の診断の出力

**Files:**
- Modify: `crates/vox-app/src/app_tests.rs` (`fn assert_close`、`Fixture::calibrate`、`Fixture::calibrate_default`、`mod calibrate;` の追加)
- Create: `crates/vox-app/src/app_tests/calibrate.rs` (T1・T2 のテストと、パニックを記録するフック)

**Interfaces:**
- Produces:
  - `#[track_caller] fn assert_close(actual: f64, expected: f64, what: &str)` (比較とメッセージは既存どおり)
  - `struct CalibrationReport { target_width: Option<f64>, target_height: f64, size_before: egui::Vec2, size_after: egui::Vec2, measured_before: (f64, f64), measured_after: (f64, f64) }` (`measured_*` は (表示幅, 表示の高さ)) を `app_tests.rs` に置く
  - `fn calibration_message(check: &str, report: &CalibrationReport) -> String` (`check` は `"表示幅"` か `"表示の高さ"`)
  - `#[track_caller] fn calibrate(&mut self, width: Option<f64>, height: f64)` と `#[track_caller] fn calibrate_default(&mut self, width: Option<f64>)` (手順と成功時の結果は既存どおり)
  - `calibrate.rs` の `fn capture_panic(f: impl FnOnce()) -> Option<(String, u32, String)>` (パニックした位置のファイル名・行・メッセージ。 パニックしなければ `None`)

- [ ] **Step 1: 失敗するテストを書く (`calibrate.rs`)**

  `capture_panic` は、`std::sync::Once` で 1 回だけフックを差し込む。 フックは、スレッドローカルの記録先が有効なスレッドのパニックだけを記録し (出力しない)、それ以外は差し込む前のフックに渡す。 `f` は `std::panic::catch_unwind(AssertUnwindSafe(f))` で呼ぶ。

  ```rust
  #[test]
  fn t1_assert_close_reports_the_caller_line_just_above_epsilon() {
      let expected_line = line!() + 1;
      let caught = capture_panic(|| assert_close(1.0011, 1.0, "差が許容誤差を超える"));
      let (file, line, message) = caught.expect("差が 1.1e-3 ならパニックする");
      assert!(file.ends_with("calibrate.rs"), "位置は呼び出し元のファイル: {file}");
      assert_eq!(line, expected_line);
      assert_eq!(message, "差が許容誤差を超える: 1.0011 は 1 のはず");
  }

  #[test]
  fn t1_assert_close_does_not_panic_just_below_epsilon() {
      assert_eq!(capture_panic(|| assert_close(1.0009, 1.0, "差が許容誤差の手前")), None);
  }

  #[test]
  fn t2_message_lists_every_value_with_a_target_width() {
      let report = CalibrationReport {
          target_width: Some(1000.0),
          target_height: 400.0,
          size_before: egui::vec2(1400.0, 800.0),
          size_after: egui::vec2(1386.0, 812.0),
          measured_before: (1014.0, 388.0),
          measured_after: (1000.5, 400.0),
      };
      assert_eq!(
          calibration_message("表示幅", &report),
          "calibrate の表示幅 [目標: 表示幅=1000.000 表示の高さ=400.000 / ウィンドウ: 前=(1400.000, 800.000) 後=(1386.000, 812.000) / 1 回目の測定: 表示幅=1014.000 表示の高さ=388.000 / 調整後の測定: 表示幅=1000.500 表示の高さ=400.000]"
      );
  }

  #[test]
  fn t2_message_says_the_width_was_not_specified() {
      let report = CalibrationReport {
          target_width: None,
          target_height: 400.0,
          size_before: egui::vec2(1400.0, 800.0),
          size_after: egui::vec2(1400.0, 812.0),
          measured_before: (1014.0, 388.0),
          measured_after: (1014.0, 399.0),
      };
      assert_eq!(
          calibration_message("表示の高さ", &report),
          "calibrate の表示の高さ [目標: 表示幅=指定なし 表示の高さ=400.000 / ウィンドウ: 前=(1400.000, 800.000) 後=(1400.000, 812.000) / 1 回目の測定: 表示幅=1014.000 表示の高さ=388.000 / 調整後の測定: 表示幅=1014.000 表示の高さ=399.000]"
      );
  }
  ```

  実際の `calibrate` の失敗も確かめる (表示幅の確認と表示の高さの確認、表示幅の指定ありとなし)。 ウィンドウを負の大きさにはできないため、目標に届かない値で呼ぶ。

  ```rust
  #[test]
  fn t2_calibrate_fails_on_the_width_check_with_every_value() {
      let mut fixture = Fixture::new("t2w");
      let caught = capture_panic(|| fixture.calibrate(Some(-100000.0), 400.0));
      let (_, _, message) = caught.expect("届かない表示幅ではパニックする");
      assert!(message.starts_with("calibrate の表示幅 [目標: 表示幅=-100000.000 表示の高さ=400.000 / ウィンドウ: 前=("), "{message}");
      for part in ["後=(", "1 回目の測定: 表示幅=", "調整後の測定: 表示幅=", "表示の高さ="] {
          assert!(message.contains(part), "{part} がない: {message}");
      }
  }

  #[test]
  fn t2_calibrate_fails_on_the_height_check_without_a_width() {
      let mut fixture = Fixture::new("t2h");
      let caught = capture_panic(|| fixture.calibrate(None, -100000.0));
      let (_, _, message) = caught.expect("届かない表示の高さではパニックする");
      assert!(message.starts_with("calibrate の表示の高さ [目標: 表示幅=指定なし 表示の高さ=-100000.000 / ウィンドウ: 前=("), "{message}");
      for part in ["後=(", "1 回目の測定: 表示幅=", "調整後の測定: 表示幅="] {
          assert!(message.contains(part), "{part} がない: {message}");
      }
  }
  ```

  負の大きさで egui や egui_kittest が先に別のパニックを起こし、`calibrate` のメッセージに届かない場合は、目標の値の選び方を変えずに止めて報告する (届かない目標の作り方はオーケストレーターが決め直す)。

  `capture_panic` に渡すクロージャが `&mut fixture` を借りるため、`FnOnce` で受ける。 フックが記録するメッセージは、パニックのペイロード (`&str` か `String`) の文字列とする。

- [ ] **Step 2: テストが失敗することを確かめる**

  Run: `cargo test -p vox-app app_tests::calibrate::`
  Expected: コンパイルエラー (`CalibrationReport`・`calibration_message` が無い)。 `calibration_message` と `CalibrationReport` を本体なしのスタブ (`todo!()`) で置いた段階では、T1 の位置のテストが `assert_close` の中の行を指して FAIL、T2 のテストが FAIL する

- [ ] **Step 3: 実装する**

  - `assert_close` に `#[track_caller]` を付ける (本体は変えない)
  - `CalibrationReport` と `calibration_message` を `app_tests.rs` の `assert_close` の近くに置く。 書式は「メッセージの書式」のとおり (`{:.3}`)
  - `calibrate` は、既存の手順 (描画・測る・差だけ大きさを変える・描画・確かめる) の途中で `CalibrationReport` の値を集め、2 つの確認の `what` に `calibration_message("表示幅", &report)` と `calibration_message("表示の高さ", &report)` を渡す。 `size_before` は大きさを変える前の `self.size`、`size_after` は変えた後の `self.size`
  - `calibrate` と `calibrate_default` に `#[track_caller]` を付ける
  - `app_tests.rs` に `mod calibrate;` を加える (ほかの `mod lane;` などと同じ並び)

- [ ] **Step 4: テストが通ることを確かめる**

  Run: `cargo test -p vox-app app_tests::calibrate::`
  Expected: 6 件 PASS

- [ ] **Step 5: 変異で確かめる**

  `assert_close` の `#[track_caller]` を一時的に外して T1 の位置のテストが FAIL すること、`calibration_message` の `表示幅=指定なし` を一時的に別の文字列にして `t2_message_says_the_width_was_not_specified` と `t2_calibrate_fails_on_the_height_check_without_a_width` が FAIL することを確かめ、元に戻す

- [ ] **Step 6: 全体の検査**

  Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
  Expected: すべて成功。 既存のテストの期待値は変えていない

- [ ] **Step 7: コミット**

  ```bash
  git add crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests/calibrate.rs
  git commit -m "test: assert_close と calibrate の失敗時に呼び出し元と測った値を出す"
  ```

### Task 2: 再現と原因の調査 (コードは変えない)

**Files:** なし (調査用の一時的な変更はコミットしない。 終わったら `git status --porcelain` が空であること)

**Interfaces:**
- Consumes: Task 1 の `calibrate` の失敗時のメッセージ
- Produces: オーケストレーターへの報告 (下の Step 4 の形)

- [ ] **Step 1: 負荷をかけて再現を試みる**

  `cargo test -p vox-app --no-run` でテストバイナリを作り、そのパス (`target/debug/deps/vox_app-*.exe` のうち最新のもの) を 4 プロセス同時に `app_tests::` を引数にして実行する回を 1 ラウンドとする。 各プロセスの出力をファイルに残し、「繰り返しの実行」の判定で lane のテストが実行されたか・失敗したかを数える。 100 ラウンドか 60 分の早い方で打ち切る。 失敗したら、その出力の `---- app_tests::... stdout ----` の節を全文残す

- [ ] **Step 2: コードから候補を調べる**

  `wait_jobs` の後に、別のスレッドからの通知 (出力デバイス、読み込み・解析の状態、自動保存、通知の表示など) で `timeline_width()` や `lanes_view_height()` を決める配置が変わりうる経路を、`crates/vox-app/src` と `vox-core` の `Session` から洗い出す。 候補ごとに、2 回の `harness.run()` の間に変わると表示幅か表示の高さがどれだけ変わるかを書く

- [ ] **Step 3: 再現した場合は仕組みを確かめる**

  Step 1 で失敗したときは、Step 2 の候補のうち出力の値 (どちらの呼び出しか、どの値がずれたか) と合うものを、調査用の一時的な出力 (`eprintln!`) や、その経路を意図的に遅らせる一時的な変更で確かめる。 仕組みを説明できるところまで進める。 一時的な変更は元に戻す

- [ ] **Step 4: 報告する**

  次を報告する: (a) 実行したラウンド数・時間・lane のテストが実行された回数・失敗の回数、(b) 失敗した場合の出力全文、(c) 原因の候補と根拠、(d) 原因を特定できたか (失敗の仕組みを出力か再現で説明できたか)、(e) 特定できた場合の直し方の案と、それがアプリ本体を変えるか・ユーザーから見える挙動を変えるか・既存のテストの期待値を変えるか・`calibrate` の繰り返しに当たるか

### Task 3: 読み込みの後に出力ストリームの開き直しを待つ (Task 2 の報告を受けて追記)

**原因 (Task 2 の報告 `task-2-report.md` から):** 起動直後はステータス表示に「歌ってみたボーカルがない」知らせ (`RateFallback::NoCoverVocal`) が 1 行ある。 44100 Hz の音源を読み込むと、出力ストリームの開き直しがワーカースレッドで非同期に進み、知らせはその完了後に消える。 `Fixture::load` の `wait_jobs` はこの開き直しを待たない。 知らせが消えるとステータス表示が 19 px 低くなり、表示の高さが 400 から 419 に変わる。 消えるのが `calibrate` の 2 回の描画の間なら `calibrate の表示の高さ [... 調整後の測定: 表示幅=1000.000 表示の高さ=419.000]: 419 は 400 のはず` で失敗し、`calibrate` の後なら押す位置が 19 px ずれて `o5_b` や `zoom_to_25600` が失敗する。 48000 Hz の音源は開き直しがなく失敗しない。 負荷をかけた実行で lane のテストが実行された 120 回中 12 回失敗した。

**Files:**
- Modify: `crates/vox-app/src/app_tests.rs` (`Fixture::load`)
- Test: `crates/vox-app/src/app_tests/calibrate.rs` (または `lane.rs`。 置き場所は実装者が決める)

**Interfaces:**
- Consumes: `vox_core::Session::wait_audio_idle(&mut self)` (`crates/vox-core/src/session.rs`。 オーディオ出力のワーカーの結果と設定の書き込みを待つ)、`Fixture::session_mut()` (`app_tests/audio.rs` に既にある)、`vox_engine::FakeOutput::block_opens` / `release_opens` / `wait_until_open_blocked` (`crates/vox-engine/src/fake_output.rs`)
- Produces: `Fixture::load(&mut self, path: &Path)` は、ジョブの完了に加えて出力ストリームの開き直しの完了まで待ち、結果を描画に反映してから戻る

- [ ] **Step 1: 失敗するテストを書く**

  開き直しが遅れても、`load` から戻った時点で知らせが消えていることを確かめるテスト。 フィクスチャの `FakeOutput` の `block_opens` で開き直しを止め、別のスレッドで `wait_until_open_blocked` の後に少し置いてから `release_opens` する。 `load_wav("lane.wav", 44100, 44100)` から戻った直後に、(1) 「歌ってみたボーカルがない」知らせの文言のラベルが画面にないこと、(2) `lanes_view_height()` を `calibrate_default(Some(1000.0))` の後に読んで 400 であることを確かめる。 知らせの文言は本体のコードの文字列を literal で書く (本体の定数を参照しない)。 フィクスチャの `FakeOutput` に手が届かない場合は、`with_config` で `FakeOutput` の `Arc` を保持して差し込む。 待つ時間はテストの合否を左右させない (直した後は `load` が `release_opens` まで待つので、置く時間に関係なく成功する)。 加えて、44100 Hz の読み込みの直後に知らせが消えていることを、`block_opens` を使わない形でも 1 件確かめる

- [ ] **Step 2: テストが失敗することを確かめる**

  Run: `cargo test -p vox-app app_tests::<置いたモジュール>::<テスト名>`
  Expected: FAIL (知らせがまだ出ている、または表示の高さが合わない)

- [ ] **Step 3: 実装する**

  `Fixture::load` で、`wait_jobs()` の後に `self.session_mut().wait_audio_idle()` と `self.harness.run()` を呼ぶ。 `wait_jobs` 自体は変えない (解析のジョブなど、読み込み以外でも使うため)。 `load` を経ずに `start_load` と `wait_jobs` で読み込んでから `calibrate` する経路が `app_tests` にあれば、同じ待ちを入れるかを grep で確かめて報告する (入れたら報告に書く)

  実装では `settle()` (`wait_audio_idle` と `run_steps(3)`) と `run()` にした (理由は docs/thoughts/2026-12-14-f068-wait-in-fixture-load.md)

- [ ] **Step 4: テストが通ることを確かめる**

  Run: 同じテストと `cargo test -p vox-app app_tests::`
  Expected: PASS。 既存のテストの期待値は変えない

- [ ] **Step 5: 繰り返しの実行で確かめる (T3)**

  (1) Task 2 と同じ負荷のかけ方 (テストバイナリを 4 プロセス同時に `app_tests::` で実行) を 30 ラウンド行い、lane のテストの失敗が 0 であること。 (2) 「繰り返しの実行」のとおり `cargo test --workspace` を、lane のテストが実行された回が 50 回に達するまで続け、lane のテストの失敗が 0 であること。 結果 (回数、失敗の数、lane 以外の失敗があればそのテスト名) を報告に書く

- [ ] **Step 6: 全体の検査とコミット**

  Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
  ```bash
  git add crates/vox-app/src/app_tests.rs crates/vox-app/src/app_tests/<変更したテストのファイル>
  git commit -m "test: 読み込みの後に出力ストリームの開き直しを待ち、lane のテストの不安定さを直す"
  ```
