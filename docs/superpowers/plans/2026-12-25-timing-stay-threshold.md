# 動かさない差の境を 10 ms に下げる (f185) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** タイミングの自動補正で、合わせる位置とのずれが 10 ms 以上の音符を動かすようにする。

**Architecture:** `beat_target.rs` の `STAY_BELOW_SECONDS` の値だけを変える。 手間の中心は、境に依存するテストの入力と期待値の作り直しと、文書の値を合わせることである。

**Tech Stack:** Rust、vox-core。 依存は増やさない。

**Spec:** [f185](../specs/2026-12-25-f185-timing-stay-threshold.md)、[design doc](../specs/2026-12-25-timing-stay-threshold-design.md)、Issue #410

## Global Constraints

- 本番コードの変更は `STAY_BELOW_SECONDS` を `0.02` から `0.01` にすることと、`beat_target.rs` の「ちょうど 20 ms の差は」のコメントだけ。 `KEPT_BIAS_SECONDS` (0.02) は変えず、2 つをまとめない
- 入力か期待値を変えてよい既存のテストは、feature doc の `### 以前の feature からの意図した変更` の表にあるものだけ。 ほかのテストが落ちたら、期待値を変えずに報告する。 コメントと `expect` の文だけの直しは、動かさない差を指すものなら表の外でもよい
- 推定の値、確信、残す偏りの幅、強さの割合の期待値は変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 20 ms・40 ms には別の意味の値もあるので、一括で置き換えない。 以前の feature doc は変えない
- ユーザーの確認が済むまで、文書に「確認済み」と書かない
- コミットメッセージは `<種別>: <要約> (#410)` の形で、要約は日本語

## Review Focus

追加で見つかったものはない。 前後の向き、曲の頭と遠い位置、手で選んだ細かさと `自動`、まとまり、手で決めた音符、確信の不足、偏りの大小は、S1〜S6 のテストに入れる。

## 「実装計画で決めること」への答え

| 項目 | 決定 |
| --- | --- |
| 具体値と置き場所 | Task 1 の表。 S1: `h6_*`、S2: `h6_only_the_first_note_of_a_cluster_decides` と `v3_*`、S3: `y11_*`、S4: `y12_*`、S5: 新しい `s5_*` 2 つ、S6: 既存の `h8_*`・`h7_*`・`h10_*`・`h11_*`・`y10_*`、S7: Task 2 |
| テストの改名 | Task 1 の表の「新しい名前」 |
| 偏りを境ちょうどに置く方法 | Y11 と同じく、45 ms (2160 フレーム) ずれた 30 音で、偏りを `bias_limit` に張り付ける。 S5 は `bias_limit` を 0.01、0.0099、0.03 にする |
| S4 のテンポ | 今の Y12 と同じ 120 BPM。 16 分の線は 125 ms おきで、30 ms のずれは隣の線から 95 ms 離れている |
| f182 の治具 | 小節の頭を動かす量を 0.03125 秒 (256 フレーム) から 0.015625 秒 (128 フレーム) にする。 動かない音符は 2 つの線の真ん中 (どちらからも 64 フレーム、約 7.8 ms)。 手で決める音符と動く音符は、動いた後の線から -224 フレームのままになる位置へ移す。 差が同じなので、強さ 0.002・0.004 と動く量 0・-1 (-0.448、-0.896 の丸め) は変わらない |
| 確認用のビルド | 本 worktree で `cargo build --release -p vox-app` を実行し、`target/release/utattemix.exe` の絶対パスを起動コマンドとしてユーザーに渡す。 worktree は確認が済むまで `git worktree lock` で残す |

---

### Task 1: 境を 10 ms にする

**Files:**
- Modify: `crates/vox-core/src/beat_target.rs`
- Test: `crates/vox-core/src/beat_target_tests.rs`、`beat_estimate_tests.rs`、`correction_plan_tests.rs`、`dev/timing_correction.rs`

- [ ] **Step 1: テストを新しい境に合わせる**

48 kHz では 10 ms は 480 フレーム、8192 Hz では 81.92 フレーム、8000 Hz では 80 フレーム。

`beat_target_tests.rs`

| 今の名前 | 新しい名前 | 変えること |
| --- | --- | --- |
| `h5_a_muted_cluster_has_no_aim_whatever_the_status` | 同じ | 最後の音符を `long_note(144_240)` (線から 5 ms) にする。 期待値は変えない |
| `h6_a_difference_under_20_ms_stays_on_both_sides_of_the_line` | `h6_a_difference_under_10_ms_stays_on_both_sides_of_the_line` | 960 / 959 を 480 / 479 にする |
| `h6_only_the_first_note_of_a_cluster_decides` | 同じ | 今の 2 つの場合は変えずに、境の両側を足す (S2)。 `[note(48479, 53279), note(53279, 55679)]` は `[Stay]`、`[note(48480, 53280), note(53280, 55680)]` は `[aim_at(1.0)]`。 後ろの短い音符はどちらも 1.125 秒の線から約 15 ms |
| `h6_a_hand_placed_note_gets_the_same_target` | 同じ | 48959 / 48960 を 48479 / 48480 にする |

`beat_estimate_tests.rs`

| 今の名前 | 新しい名前 | 変えること |
| --- | --- | --- |
| `h6_auto_also_stays_under_20_ms` | `h6_auto_also_stays_under_10_ms` | 960 / 959 を 480 / 479 にする |
| `h7_two_iterations_follow_the_formulas` | 同じ | 狙いだけを `[aim_at(1.02), Stay, aim_at(3.27), Stay, aim_at(5.02), aim_at(6.145)]` にする。 1 番目は差が 10 ms ちょうど、2 番目は 5 ms、4 番目は確信が 0.7 未満、5 番目は 15 ms。 推定の値と確信は変えない |
| `h11_each_cluster_uses_the_lines_and_the_quarter_of_its_own_section` | 同じ | 狙いだけを `[aim_at(10.02), aim_at(11.895), aim_at(12.14498), aim_at(13.14498)]` にする。 1 つ目は差が 10 ms ちょうど、4 つ目は約 15 ms。 確信は変えない |
| `y11_a_cluster_stays_by_its_difference_from_the_aim` | 同じ | 場合を下の表にする。 `bias_limit` 0.015 と、100 秒・600 秒、前後の両方で確かめることは変えない |
| `y12_a_song_shifted_as_a_whole_moves_only_from_40_ms` | `y12_a_song_shifted_as_a_whole_moves_only_from_30_ms` | 1919 / 1920 を 1439 / 1440 にする。 動く量は (0.3, 144)、(0.5, 240)、(0.8, 384)、(1.0, 480) |

Y11 の場合 (線からのずれのフレーム、動くか)。 狙う位置は線の 720 フレーム後ろ:

| ずれ | 動くか | 意味 |
| --- | --- | --- |
| 960 | いいえ | 線から 20 ms、狙う位置から 5 ms |
| 120 | はい | 線から 2.5 ms、狙う位置から 12.5 ms |
| -240 | はい | 線から逆へ 5 ms、狙う位置から 20 ms |
| 1199 / 1200 | いいえ / はい | 狙う位置の後ろへ 479 / 480 フレーム |
| 241 / 240 | いいえ / はい | 狙う位置の前へ 479 / 480 フレーム |

S5 の新しいテストを Y12 の後ろに足す。 `shifted_column`、`aims`、`auto`、`run` を使う:

```rust
#[test]
fn s5_a_note_on_the_line_follows_a_bias_of_10_ms_or_more() {
    // (偏りの大きさ, 強さ 30%・50%・80%・100% で動く量)。 残すのは 20 ms まで
    let cases = [
        (0.0099, [0, 0, 0, 0]),
        (0.01, [144, 240, 384, 480]),
        (0.03, [288, 480, 768, 960]),
    ];
    for (bias_limit, amounts) in cases {
        for sign in [1_i64, -1] {
            let mut notes = shifted_column(sign * 2160);
            // 100 秒の線ちょうど
            notes.push(long_note(4_800_000));
            let settings = EstimateSettings {
                min_confidence: 0.0,
                bias_limit,
                ..EstimateSettings::default()
            };
            let result = run(&notes, &grid(120.0), &settings);
            for (strength, amount) in [0.3, 0.5, 0.8, 1.0].into_iter().zip(amounts) {
                assert_eq!(
                    aims(&notes, &result, strength)[30],
                    Some(sign * amount),
                    "{bias_limit} {sign} {strength}"
                );
            }
        }
    }
}

#[test]
fn s5_a_song_12_ms_off_moves_a_note_on_the_line_by_6_ms_at_half_strength() {
    for sign in [1_i64, -1] {
        // 12 ms (576 フレーム) ずれた 30 音と、線ちょうどの音。 24 ms ずれた音を足して、偏りを 12 ms に保つ
        let mut notes = shifted_column(sign * 576);
        notes.push(long_note(4_800_000));
        notes.push(long_note((4_896_000 + sign * 1152) as u64));
        let result = auto(&notes);
        let bias = estimate_of(&result).bias;
        assert!((bias - sign as f64 * 0.012).abs() < 1e-6, "bias {bias}");
        let moved = aims(&notes, &result, 0.5);
        assert_eq!(moved[..30], [Some(0); 30]);
        assert_eq!(moved[30..], [Some(sign * 288), Some(-sign * 288)]);
    }
}
```

`correction_plan_tests.rs`

| 対象 | 変えること |
| --- | --- |
| 冒頭の説明 | 20 ms のフレーム数に、10 ms は 81.92 フレームであることを足す (20 ms は残す偏りで使う) |
| `v3_a_short_note_moves_with_the_note_before_it_only_under_100ms` | 4 つ目を `(8079, 10400), (10400, 11199)` で `[None, None]` (先頭が 10 ms 未満) にする。 5 つ目に `(8080, 10400), (10400, 11199)` で `[Some((8000, 2320)), Some((10320, 799))]` (ちょうど 10 ms) を足す |
| `f182_r1_*` | 「線に近い音符」を `note(2, 16448, 18048)`、聞こえる開始を 16448 にする |
| `stay_note` | `note(1, 8256, 9856)`。 説明の 0.03125 秒を 0.015625 秒、128 フレームを 64 フレームにする |
| `hand_note` | `note(2, 16736, 18336)`。 小節の頭 0 秒で 16384、0.015625 秒で 16512 の線 |
| `move_note` | `note(3, 24928, 26528)`。 同じく 24576 と 24704 の線 |
| `f182_r2_*`〜`f182_r5_*` | 小節の頭の 0.03125 をすべて 0.015625 にする |
| `f182_r2_*` | `unmoved` の音符 2 を `note(2, 16448, 18048)` にする。 `held` は変えない |
| `f182_r3_*` | 強さ 1.0 の音符 2 の値を `(16512, 1600)` にする |
| `f182_r4_*` | `only_hand` を `stay_note(), note(2, 9856, 10496), note(3, 16736, 18336)`、`after_hand` を `note(1, 8544, 10144), note(2, 10144, 10784)` にする |
| `f182_r5_*` | 小節の頭だけ。 `note(4, 33248, 34848)` と強さの行は変えない |

V14 と `moved_lines_song` の 0.03125 は変えない。

`dev/timing_correction.rs`: `a_twenty_millisecond_difference_moves_and_nineteen_does_not` を `a_ten_millisecond_difference_moves_and_nine_does_not` に改名し、`(1010, 1310)` は狙い -10、補正前 1010、補正後 1000、値 `Some((1000, 300))`、`(1009, 1309)` は狙い 0、補正前後 1009、値 `None` にする。

- [ ] **Step 2: 落ちることを確かめる**

Run: `cargo test -p vox-core --lib`
Expected: 境を変えたテストがアサーションで FAILED。 `h5_*`・`f182_*`・`y12_a_consistently_*` は、今の境でも成功してよい

- [ ] **Step 3: `STAY_BELOW_SECONDS` を `0.01` にする**

215 行付近のコメントの「ちょうど 20 ms」も「ちょうど 10 ms」にする。 97 行の ±20 ms は変えない。

- [ ] **Step 4: 残りのコメントを合わせる**

動かさない差を指す「20 ms」だけを直す: `beat_estimate_tests.rs` の `h7_auto_finds_*` の「20 ms の境」、`h8_*` の「20 ms の境」と `expect` の「20 ms 以上ずれて」2 つ、`an_extreme_tempo_*` の「線から 20 ms 未満」。

- [ ] **Step 5: 通ることを確かめる**

Run: `cargo test --workspace`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`
Expected: すべて成功。 `h7_auto_finds_the_played_line_more_often_than_the_nearest_sixteenth` と `h8_a_cluster_below_the_least_confidence_stays` が期待値を変えずに成功したことを、名前の行で示す

- [ ] **Step 6: f182 のテストが今も守っていることを変異で確かめる**

治具を作り直したので、`correction_plan.rs` の `rewrites_record` を常に `true` を返すように一時的に変え、`cargo test -p vox-core --lib f182` で落ちることを確かめて、元に戻す。

- [ ] **Step 7: コミット**

`feat: タイミングの自動補正で 10 ms 以上のずれを動かす (#410)`

### Task 2: 文書を合わせる

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/0047-beat-target-estimation.md`

行番号は 5988c813 の時点。 文は次のとおりにする。

- [ ] **Step 1: `docs/spec.md`**
  - 622 行の項目を次にする: `全体が同じだけずれた歌は、ずれが 30 ms 未満なら `自動` では動かない。 30 ms 以上なら、`自動` はずれを 20 ms 残した位置へ向けて動かす。 30 ms 未満のずれを直すには、トラックの開始位置を手で動かすか、細かさを手で選ぶ（手で選んだ細かさでも、線との差が 10 ms 未満の音符は動かない）。 30 ms 以上で、`自動` が残した分も直したいときは、これらのほかに、ガイドの ①-2 の歌い出しの補正も使える。`
  - 623 行 (2 か所)、624 行の「20 ms の判定」、647 行: 20 ms を 10 ms にする
  - 618 行の ±20 ms は変えない
- [ ] **Step 2: `docs/tech-spec.md`**
  - 271 行の「動かさない差（20 ms 未満）」を 10 ms にする。 同じ行の ±20 ms は変えない
  - 278 行の見出しと本文、279 行の「20 ms の境」を 10 ms にする。 275 行、277 行、988 行の ±20 ms は変えない
- [ ] **Step 3: `docs/glossary.md`** の 143 行: 「差が 20 ms 未満のまとまり」を 10 ms にする。 同じ行の ±20 ms は変えない
- [ ] **Step 4: ADR 0047**
  - 4 行の後に足す: `- 改訂: 2026-12-25 (動かさない差の境を 20 ms から 10 ms に下げた。 狙う線の推定は変えていない。 #410)`
  - 「状態」の行の試聴の合格を「境が 20 ms の音での 2 回目の試聴で合格した」と分かる形にし、10 ms では聴き比べをしていないことを書く。 画面での確認の結果はまだ書かない
  - `## 決定` の「差が 20 ms 未満のまとまりは動かさない」を 10 ms にし、[境を比べた測定の記録](../thoughts/2026-12-25-timing-stay-threshold-measurement.md) へリンクする
  - `## 理由` の「20 ms の境を入れると」と、試作の表の説明の「20 ms 未満は動かさない」は試作の値なので変えない
  - `## 確かめていないこと` の、耳で確かめた抜粋の項目と、最後の段落の「2 回目の試聴で合格した」に、境が 20 ms の音だったことを足す
- [ ] **Step 5: 確かめる**

Run: `git diff --stat`、`grep -nE "20 ms|40 ms" docs/spec.md docs/tech-spec.md docs/glossary.md docs/adr/0047-beat-target-estimation.md`
Expected: 残る値が、残す偏りの幅、試作と測定の値、別の機能の値だけである

- [ ] **Step 6: コミット**

`docs: 動かさない差の境 10 ms に説明を合わせる (#410)`

### Task 3: 検査とユーザーの確認 (オーケストレーター。 ファイルは変えない)

- [ ] 手順 4 の検査と最終ブランチレビュー、PR の作成
- [ ] release のビルドを作り、起動コマンドと試し方をユーザーに知らせて、OK を待つ
- [ ] OK の後: 確認の結果を測定の記録に書き足し、ADR 0047 の「状態」を合わせて同じ PR に入れ、マージする
