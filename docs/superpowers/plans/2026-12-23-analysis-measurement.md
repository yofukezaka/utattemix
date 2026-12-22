# 測定のコマンドと数値の確定 実装計画 (Issue #256 / f128)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テンポ・キー・歌い出しの判定を手元の曲で測るコマンド `measure_analysis` を作り、その結果で design doc の初期値を確定させる。

**Architecture:** 処理の本体を `vox_core::dev::measure_analysis` に、入口を vox-core の example に置く (`shift_vocal` と同じ形)。 本体は、測る関数 (値を返す) と、文にする関数に分ける。 解析は vox-analysis の公開の関数をそのまま呼ぶ。

**Tech Stack:** Rust、vox-io (デコード)、vox-analysis。 新しい依存は加えない。

**Spec:** [f128](../specs/2026-12-22-f128-analysis-measurement.md)、[design doc](../specs/2026-12-22-phase3-tempo-key-offset-design.md) (`### 判定と探索の数値`、「設計ステージに戻す条件」)

## Global Constraints

- 識別子は英語、コメント・文書・出力は日本語。 新しい依存を加えない
- 結果は標準出力だけに出し、ファイルを書かない。 入力のファイルを変えない
- 出力と誤りの文に、ファイル名・パス・曲名・渡された引数の文字列を含めない。 誤りの文は `N 番目の引数` で示す
- 抜粋は 40 秒を 10 秒おき。 開始位置は前後 300 ms を 20 ms 刻み (31 通り)。 音符の始まりが 20 個以上の抜粋だけを数える。 戻ったとみなすのは、最も高い山が元の位置から 30 ms 以内 (ちょうどを含む)
- 解析の処理を変えない。 値を変えるのは、測定の結果で必要になったときだけ
- テストは合成した音だけを使い、1 件 5 秒以内、合計 20 秒以内 (デバッグビルド)。 期待値は literal か、f125〜f127 の公開の関数の結果とする
- 曲名・ファイル名・個人のパスを、コード・文書・コミットに書かない

## Review Focus

1. カラオケとボーカルのサンプルレートとチャンネル数が違う: それぞれの値で秒に直し、結果が変わらない (Task 1)
2. カラオケが 40 秒より短い、またはどの抜粋も音符が足りない: 0 個と出して、成功で終わる (Task 1)
3. サンプルレートが解析の範囲の外、空の音声: panic せず、何番目の引数かと理由を出す (Task 1)
4. ボーカルがカラオケより長い・短い: 曲の外の始まりは得点に 0 として数え、落ちない (Task 1)
5. 音声でないファイル: 理由だけを出し、パスを出さない (Task 1)

## 実装計画で決めること への答え

| 項目 | 答え |
| --- | --- |
| example の名前と引数 | `measure_analysis <カラオケ> [<ボーカル> [excerpts]]`。 3 番目は `excerpts` の語だけを受け付ける。 ほかの語と 4 個以上は使い方の文を出して失敗 |
| 出力の書式 | 1 行 1 項目の `項目: 値`。 キーは画面と同じ表記 (`E major`)。 BPM は小数第 3 位、時刻は秒の小数第 3 位、ずれは符号つきミリ秒の小数第 1 位、合い具合と相関は小数第 3 位、割合は `%` の小数第 1 位と `個数/回数` |
| 数えられる抜粋が 0 個 | `数えた抜粋: 0 個` と `探した回数: 0 回` を出し、割合と分布の欄は `—`。 終了コードは成功 |
| 分布の出し方 | 最小・10%・中央・90%・最大 (小さい順に並べ、`(個数 − 1) × 割合` を四捨五入した添字の値)。 山がなかった回数も出し、分布には含めない |
| 抜粋の作り方 | カラオケの PCM を切って `onset_envelope` を求め直す。 ボーカルの解析は曲全体で 1 回だけ行い、範囲 `[始まり, 始まり + 40 秒)` に入る始まりを使う。 アプリが短い曲を読み込んだときの条件に近づけるため |
| 開始位置をずらす方法 | 始まりの時刻に `k × 20 ms` (k = −15〜15) を足して、`ShiftRange::FULL` で探す。 戻ったかは `|位置 + k × 20 ms| ≤ 30 ms` で決める。 浮動小数点の誤差は 1 ns だけ許す |
| 有声の区間の始まり | F0 を持つフレームの続きの、最初のフレームの時刻 (f135 と同じ) |
| 確定した値を集める場所 | 今の `karaoke_tuning.rs`・`tempo/tuning.rs`・`alignment.rs` のまま。 コメントを「確定した値」に改める |
| テストの置き場所 | 本体のテストは `src/dev/measure_analysis.rs` の中。 example を起動するテストは作らず、`run` を直接呼ぶ (`shift_vocal` と同じ) |
| キーの「雑音」に、傾きの急な雑音 (約 12 dB/oct) を含めるか | 含めない。 白色・ピンク・1 次の低域通過を対象とし、急な雑音は既知の限界として書く。 理由は Task 2 の記録に書く |

---

### Task 1: 測定のコマンド

**Files:** Create `crates/vox-core/src/dev/measure_analysis.rs`、`crates/vox-core/examples/measure_analysis.rs`。 Modify `crates/vox-core/src/dev/mod.rs`、`docs/test-audio.md`

**Interfaces:**

- Consumes: `dev::shift_vocal::read_input`、`analyze_job::{SAMPLE_RATE_RANGE, to_mono}`、vox-analysis の `analyze_tempo`・`analyze_key`・`analyze_vocal`・`Pyin`・`onset_envelope`・`search_alignment`・`is_worth_moving`、キーの表示の関数 (今あるものを探して使う)
- Produces: `pub fn run(args: &[String], out: &mut dyn std::io::Write) -> Result<(), String>`。 example は標準出力を渡し、失敗なら文を標準エラーに出して失敗の終了コードにする
- 内部: 始まりの列 (`note_starts`・`voiced_starts`) を作る関数、抜粋を測る関数 (PCM・サンプルレート・始まりの列を受け取り、集計の構造体を返す)、文にする関数を分ける。 抜粋の関数は、ボーカルの解析なしでテストできるようにする

**出す項目:**

- カラオケ: 区切りごとの始まり (最初は `曲の先頭`)・BPM・小節の頭、または `テンポ: 判定できない`。 キーの上位 3 つと相関、または `キー: 判定できない`。 テンポとキーのそれぞれにかかった時間
- ボーカルつき: 音符の始まりと有声の区間の始まりの個数、最良の位置と合い具合、ほかの候補、`動かす`/`動かさない`。 合う位置がないときは理由。 `LowFit` ならその山の位置と合い具合も。 かかった時間
- `excerpts` つき: 数えた抜粋の個数、探した回数、戻った割合、合い具合が基準以上の割合、山がなかった回数、分布

- [ ] **Step 1:** テストを先に書く
  - S1: 合成した伴奏 (`vox_testkit::accompaniment`。 120 BPM、12 秒) で、カラオケだけの出力に決めた項目があり、BPM・小節の頭・キーが `analyze_tempo`・`analyze_key` の結果と一致する。 ボーカルつきは合成したボーカルで、`search_alignment` の結果と一致する。 結果を文にする関数へ、`Found`、`LowFit`、ほかの理由 4 つを直接渡し、それぞれの文を確かめる
  - S1 (抜粋の関数): 60 秒の伴奏と、拍に合わせた始まりで、抜粋の数 (3)、回数 (93)、戻った割合を確かめる。 音符が 20 個と 19 個の抜粋。 山がない場合の数え方。 40 秒ちょうどと、わずかに短いカラオケ
  - S2: 引数が 0 個・4 個、3 番目が違う語、ないファイル、音声でないファイル、空の音声で `Err`
  - S3: 特徴のある名前のフォルダとファイルで、S1 と S2 のすべての出力と誤りの文に、その名前とパスが出ない
  - S4: 実行の前後で、入力のバイト列とフォルダの中のファイルの一覧が同じ
  - Review Focus の 1〜5
- [ ] **Step 2:** 失敗を確かめてから実装し、通す
- [ ] **Step 3:** `docs/test-audio.md` の「手元だけで使う素材」に、コマンドの使い方 (3 通り。 `--release` で動かす) と、結果の書き方 (数値と所見だけを `docs/thoughts/` に書き、曲名・ファイル名は書かない。 正しい組と違う組の作り方) を書く
- [ ] **Step 4:** `cargo test -p vox-core`、clippy、fmt を通し、`feat: カラオケの解析を手元の曲で測るコマンドを作る` でコミットする

### Task 2: 測定と記録 (オーケストレーターが行う)

**Files:** Create `docs/thoughts/2026-12-23-analysis-measurement.md`

- [ ] **Step 1:** 手元の 4 曲と、2 曲の正しい組・違う組を、Task 1 のコマンドで測る。 無音・雑音 (白色、ピンク、1 次の低域通過)・一定の音で、テンポとキーの判定を測る
- [ ] **Step 2:** 「設計ステージに戻す条件」のそれぞれと照らす。 当たれば確定させず、設計ステージに戻す
- [ ] **Step 3:** 数値と所見、測っていない条件、キーの「雑音」の範囲の決め方を記録し、コミットする

### Task 3: 数値の確定と文書

**Files:** Modify design doc、f125 の feature doc、`docs/tech-spec.md`、`docs/glossary.md`、ADR 0043・0044、`karaoke_tuning.rs`・`tempo/tuning.rs` のコメント

- [ ] **Step 1:** design doc の `### 判定と探索の数値` の表を「確定した値」に改め、Task 2 の測定を根拠に加える。 ずらす間隔 4 ms の行を加える。 値は実装と 1 つずつ照らす
- [ ] **Step 2:** design doc の古くなった記述を直す: 区切りの許容の行 (長さと BPM の差のほかの条件も要ると分かるように)、「自動の区切り」の「実際の曲では測っていない」(4 曲で区切りが入らないことは測った。 途中でテンポが変わる実際の曲は測っていない)、キーの「雑音」の範囲。 f125 の「合成した音で決めて」を、手元の 4 曲を切った窓の測定も使ったと分かるように直す
- [ ] **Step 3:** `docs/tech-spec.md`: テスト戦略に、合成した音の自動テストが保証することと、しないことを書く。 「初期値で f128 が確定する」を確定した形に改め、測定の結果と、測っていない条件を反映する。 glossary・ADR・コードのコメントの同じ記述も改める
- [ ] **Step 4:** `cargo test -p vox-analysis`、clippy、fmt、`scripts/check-adr.ps1` を通し、`docs: カラオケの解析の数値を確定させる` でコミットする
