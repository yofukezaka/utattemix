# 自動で合わせる位置に歌い手のずれを残す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `自動` の合わせる先を「狙う線 + 残す偏り b'」に変え、測定のコマンドの強さに 30% を足す (Issue #269 の、1 回目の試聴の後の直し)。

**Architecture:** `beat_targets` の `自動` の経路だけで、推定した偏りを ±20 ms に収めて線に足す。 補正の計画と 2 つの開発用コマンドは `beat_targets` の結果を使うので、コードを変えずに従う。

**Tech Stack:** Rust。 新しい依存は足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f140-timing-measurement.md` (`### 狙う位置`、`### 測定のコマンド`、`### 以前の feature からの意図した変更`、`### 文書`、Y1・Y9〜Y14)、design doc `docs/superpowers/specs/2026-12-22-phase3-beat-timing-design.md` (`### 言葉`、`### 線と推定`)

前の計画 [2026-12-25-timing-measurement.md](2026-12-25-timing-measurement.md) の Global Constraints のうち、「補正の規則を変えない」「強さの 50%・80%・100%」のほかは、そのまま守る。

## Global Constraints

- 残す幅は ±20 ms、動かさない差は狙う位置との差が 20 ms 未満 (ちょうどは動かす)。 1 µs の差を同じとみなす今の扱いを変えない
- 使う偏りは、推定が返す `estimate.bias` (40 回目の更新の後の値)。 `BeatTargets::estimate` には、収める前の値をそのまま返す
- 確信、狙う線の選び方、推定の式と数値、「推定できない」の決まり、`自動` 以外の細かさ、記録、保存形式、音高の補正、画面を変えない
- 残す幅は測定のコマンドの引数にしない。 `EstimateSettings` にも入れない
- 期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 識別子は英語、コメントと文書は日本語。 曲名・個人のパスを書かない
- 期待値か入力を変えてよい既存のテストは、f140 の `### 以前の feature からの意図した変更` の表にあるものだけ (名前の変更に伴う機械的な置き換えは除く)。 ほかに落ちるテストがあれば、期待値を変えずに報告する
- 乱数の歌や推定の結果に頼る期待値は、式を別に書いて求める (今のテストと同じやり方)

## 実装計画で決めたこと

前の計画の表で決めたものは変えない。 加えて決めたものは次のとおり。

| 項目 | 決定 |
| --- | --- |
| `BeatTarget::Line` の名前 | `BeatTarget::At` に改める。 「合わせる位置の出力時刻」の意味にし、doc コメントも合わせる |
| 狙う線も返すか | 返さない。 狙う線は、狙う位置から b' を引けば分かり、製品のコードは使わない |
| 残す幅の定数 | `beat_target.rs` の `KEPT_BIAS_SECONDS: f64 = 0.02`。 `STAY_BELOW_SECONDS` とは値が同じでも別の定数にする |
| b を境ちょうどに置く方法 | `EstimateSettings` の `bias` を望む値、`iterations` を 1 とするのでは b が更新されるので、`bias_limit` で収める。 例: 40 ms 遅れた列に `bias_limit: 0.02` を渡すと b は 20 ms ちょうどになる |
| Y12 のテンポ | 120 BPM (16 分の間隔は 125 ms) |
| 期待値を変えるテスト | f140 の表のとおり。 実際に落ちたものとの突き合わせを、完了報告に書く |
| 測定の強さ | `CONDITIONS` を、`自動` の 30・50・80、`16分` の 30・50・80 の順の 6 つにする |

## Review Focus

- 狙う位置との差が 20 ms ちょうどで、線 + b' の足し算の丸めのために動かなくなる
- 前のめりの歌 (b が負) で、符号が逆になる
- `estimate` に収めた後の値を返してしまい、測定の「偏り」の列が ±20 で頭打ちになる
- 確信を、狙う位置との差で計算し直してしまう
- 選んだ音符だけの補正で、選んだ音符だけから b を求めてしまう

---

### Task 1: `自動` の狙う位置と、測定の強さ

**Files:**
- Modify: `crates/vox-core/src/beat_target.rs`、`correction_plan.rs` (名前だけ)、`dev/measure_timing_correction.rs`、名前の変更が及ぶファイル
- Test: `crates/vox-core/src/beat_estimate_tests.rs`、`beat_target_tests.rs`、`correction_plan_tests.rs`、`dev/measure_timing_correction.rs` のテスト
- Docs: `docs/tech-spec.md`、`docs/glossary.md`、`docs/test-audio.md`、`docs/adr/0047-beat-target-estimation.md`

**Interfaces:**
- Produces: `BeatTarget::At(Seconds)` (旧 `Line`)。 `beat_targets` の引数と、`BeatTargets`・`ClusterTarget` の形は変えない

- [ ] **Step 1: 名前だけを変える。** `BeatTarget::Line` を `At` にし、`cargo test -p vox-core` が通ることを確かめる (動きは変わらない)
- [ ] **Step 2: 失敗するテストを書く。** すべて 120 BPM。 遅れと前のめりの両方で書く
  - Y10: 全体が一様に d ms ずれた列 (20 音以上) と、線から外れた調べる音を使い、狙う位置を literal で確かめる。 b が 0、+19 (内側)、+20 ちょうど、+21 (外側)、+40 の端 (`bias_limit`) と、その負。 b の外側と端では、狙う位置が線 ±20 ms になる。 `BeatTargets::estimate` の `bias` は収める前の値である
  - Y10 (式): `correction_plan_tests.rs` で、強さ 100% と 50% の、限界に当たらない音符の補正後の開始フレームを literal で確かめる
  - Y11: b が +15 ms (と −15 ms) の列で、線から +30 ms の音は動かない。 線から −10 ms の音は動く。 狙う位置との差が 960 フレーム (20 ms) ちょうどは動き、959 は動かない (前と後ろ)。 b の端数で境がずれないよう、`bias_limit` で b をちょうどの値に置いてよい
  - Y12: 偏りが −18 ms で、ばらつきが小さい列 (例: −18 ms を中心に ±5 ms を交互) と、その符号を逆にした列は、強さ 30・50・80・100% のどれでも全音符が動かない。 全体が 1919 フレームずれた列は動かず、1920 フレーム (40 ms) ずれた列は、線から 20 ms の位置に向けて、強さの分だけ動く (30% で 288、50% で 480、80% で 768、100% で 960 フレーム)
  - Y13: `h7_two_iterations_follow_the_formulas` の推定の値と確信の期待値、`h9_*` の「推定できない」、`自動` 以外のテストが、変えずに通る
  - Y14: 選んだ音符だけの補正の値が、全体の補正と同じになる (`v10_the_auto_lines_...` を、動く音符のある列に作り直す)。 偏りの違う 2 トラックで、それぞれの偏りが残る (`v11_each_track_...`)
  - Y1: 測定の表に `自動` と `16分` の 30・50・80 の行がこの順に出る。 30% の行も、直接渡した結果と一致する
- [ ] **Step 3: 新しい振る舞いのテストが、期待した理由で落ちることを確かめる**
- [ ] **Step 4: 実装する。** `auto_aims` で `estimation.estimate.bias.clamp(-KEPT_BIAS_SECONDS, KEPT_BIAS_SECONDS)` を 1 回求め、`likely_aim` が確信の判定の後に、線 + b' を `aim` に渡す。 `CONDITIONS` を 6 つにする
- [ ] **Step 5: `cargo test -p vox-core` が通ることを確かめる。** f140 の表にない既存のテストの期待値を変えていないことを `git diff` で確かめる
- [ ] **Step 6: 文書を直す。** f140 の `### 文書` に挙げた箇所をすべて直す。 ADR 0047 は `- 改訂:` の行を足し、「状態」、`## 決定` の合わせる先と 20 ms の境、試聴についての記述を今の状態 (1 回目は合格でなく、合わせる先を直した。 2 回目の試聴はまだ) に合わせる。 理由と数値は [測定の記録](../../thoughts/2026-12-25-f140-timing-measurement.md) の `## 試聴` にある。 `docs/spec.md` は変えない
- [ ] **Step 7: 検査とコミット。** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`pwsh scripts/check-adr.ps1`。 コミットは `feat: 自動の補正で歌い手の一貫したずれを残す (#269)` と、測定の強さと文書を分けてよい

### 検証 (オーケストレーター。 ファイルの変更は記録だけ)

- [ ] 手元の 2 曲で測り直す。 `自動`・50% が f140 の `### 測定と確定` の試作の表と一致するか、「設計ステージに戻す条件」と推定に要る個数 (20) を確かめ、測定の記録に書く
- [ ] f140 の `### 試聴` のとおりに音を作り直し、ユーザーに 2 回目の試聴を頼む
