# select_level の段 1023 での打ち切り 実装計画 (f104 / #224)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `select_level` と `select_zoomed_source` が、1 px あたりのサンプル数 s が無限大のとき、どの `max_level` でも panic せず 1 秒以内に返るようにする。

**Architecture:** 2 つの関数が共有する `level_for` の入り口で `max_level` を 1023 に抑える。 s が有限なら今のループも段 1023 を超えないので、戻り値が変わるのは s が無限大で `max_level` が 1024 以上の入力だけである。

**Tech Stack:** Rust (vox-core)。 依存の追加なし。

**Spec:** `docs/superpowers/specs/2026-12-21-f104-select-level-cap.md` (合意要件は `docs/superpowers/specs/2026-12-21-select-level-and-test-followups-design.md`)

## Global Constraints

- 「s が無限大」は、拡大率が正の有限値で、`sample_rate` ÷ 拡大率が正の無限大になるときを指す
- s が無限大のとき、`max_level` が 8 以上なら `Level(min(max_level, 1023))`、8 未満なら `Samples` を返す
- s が有限の入力、s が無限大で `max_level` が 1023 以下の入力、拡大率が 0・負・NaN・無限大の入力では、戻り値を変えない
- `select_level` と `select_zoomed_source` の名前・引数・戻り値の型を変えない
- `reference_select_level` と `reference_select_zoomed_source` を変えない
- 既存のテストのアサートの期待値を変えない。 例外は d2 の `skipped` にかかわる 2 つのアサートだけ
- 変えるファイルは `crates/vox-core/src/peaks.rs` と `crates/vox-core/src/peaks_tests.rs` だけ
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない
- 識別子は英語、コメントは日本語

## Review Focus

仕様が暗に含む入力のうち壊れやすいものは、次のとおり Task 1 のテストで確かめる。

- s が f64 の最大値 (有限) のとき: 無限大と扱いを分けず、`Level(1023)` を返す
- s が 2^1023 をわずかに下回るとき: `Level(1022)` を返す (打ち切りが段を 1 つ多く返さない)
- `max_level` が 1022 のとき: 打ち切りの上限でなく `max_level` に従う
- `sample_rate` が 1 で拡大率が `f64::MIN_POSITIVE` のとき: s は有限で `Level(1022)` を返す
- 拡大率が不正で `max_level` が `u32::MAX` のとき: `Samples` を返す

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 打ち切りの書き方と定数 | `level_for` の先頭で `max_level.min(MAX_FINITE_LEVEL)` とする。 定数は `const MAX_FINITE_LEVEL: u32 = 1023;` (非公開)。 上限が 1 か所で決まり、ループの条件を増やさずに済む |
| 「1 秒以内」の確かめ方 | 呼び出しごとに `Instant` で経過時間を測り、1 秒未満をアサートする。 L1・L2 のすべての組に適用する |
| d2 の `max_level` の列 | 1023 と 1024 を足し、`[0, 7, 8, 9, 12, 1023, 1024, u32::MAX]` とする。 比べ方が分かれる境の両側を d2 に含めるため。 `i32::MAX` 前後は L1 のテストで確かめる |
| d2 の literal の期待値とアサート | 組の条件 (s が無限大かつ `max_level` が 1024 以上) に当たれば `PeakSource::Level(1023)` と比べる。 総数は `3 * (7 + 9 * 3) * 8`、literal と比べた組の数は 4 (`sample_rate` 44100・48000 × `max_level` 1024・`u32::MAX`) とアサートする |
| L1〜L4 の置き場所 | `crates/vox-core/src/peaks_tests.rs` の新しいテスト 3 件。 s が 2^1023 以上の有限の値は、`sample_rate` ÷ 2^1023 とその前後 1 ulp、さらにその半分 (s が 2^1024 で無限大) の 1 ulp 上 (s が `f64::MAX`) で作る |
| L6 を確かめる方法 | `cargo test --workspace` の成功と、`git diff --stat origin/main...HEAD -- crates` に 2 ファイルだけが出ること。 名前・引数・型は diff のレビューで確かめる |
| L7 を確かめる方法 | diff のレビュー |

| ID | 手段 | 期待値 |
| --- | --- | --- |
| L1・L2 | `cargo test -p vox-core infinite_samples_per_pixel` | 1 passed |
| L3 | `cargo test -p vox-core finite_samples_per_pixel_near` と d2 | 1 passed ずつ |
| L4 | `cargo test -p vox-core invalid_zoom_reads_samples` | 1 passed |
| L5 | `cargo test -p vox-core d2_selection` | 1 passed |
| L6 | 上の表のとおり | 全件成功、変更は 2 ファイル |
| L7 | レビュー | doc コメントが段 1023 の打ち切りを述べる |

---

### Task 1: 段の選択を段 1023 で打ち切る

**Files:**
- Modify: `crates/vox-core/src/peaks.rs` (169〜224 行の `select_level` と `level_for`。 定数は `MIN_LEVEL` の定義の近く)
- Test: `crates/vox-core/src/peaks_tests.rs`

**Interfaces:**
- Consumes: なし
- Produces: 公開の関数は変わらない

- [ ] **Step 1: 新しいテスト 3 件を足す**

`peaks_tests.rs` の d2 の後に置く。 `std::time::{Duration, Instant}` を import する。

```rust
/// 1 秒以内に返ることを確かめて、`select_level` と `select_zoomed_source` の戻り値を返す。
fn timed_selections(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> [PeakSource; 2] {
    [select_level, select_zoomed_source].map(|select| {
        let started = Instant::now();
        let source = select(sample_rate, pixels_per_second, max_level);
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "{sample_rate} {pixels_per_second} {max_level}: {elapsed:?}"
        );
        source
    })
}

#[test]
fn infinite_samples_per_pixel_stops_at_level_1023() {
    for sample_rate in [44100_u32, 48000] {
        // s は f64 の最大値を超えて無限大になる
        assert!((f64::from(sample_rate) / f64::MIN_POSITIVE).is_infinite());
        for (max_level, expected) in [
            (0_u32, PeakSource::Samples),
            (7, PeakSource::Samples),
            (8, PeakSource::Level(8)),
            (1022, PeakSource::Level(1022)),
            (1023, PeakSource::Level(1023)),
            (1024, PeakSource::Level(1023)),
            (2_147_483_647, PeakSource::Level(1023)),
            (2_147_483_648, PeakSource::Level(1023)),
            (u32::MAX, PeakSource::Level(1023)),
        ] {
            assert_eq!(
                timed_selections(sample_rate, f64::MIN_POSITIVE, max_level),
                [expected; 2],
                "{sample_rate} {max_level}"
            );
        }
    }
}

#[test]
fn finite_samples_per_pixel_near_the_f64_limit_is_unchanged() {
    // 拡大率が f64::MIN_POSITIVE でも、sample_rate が 1 なら s は 2^1022 で有限
    let mut cases = vec![(1_u32, f64::MIN_POSITIVE, 1022_u32)];
    for sample_rate in [44100_u32, 48000] {
        // s がちょうど 2^1023 になる拡大率。 割り算は正確
        let at_1023 = f64::from(sample_rate) / 2_f64.powi(1023);
        assert_eq!(f64::from(sample_rate) / at_1023, 2_f64.powi(1023));
        // s が 2^1024 で無限大になる拡大率。 1 ulp 上では s が f64 の最大値になる
        let overflowing = at_1023 / 2.0;
        assert!((f64::from(sample_rate) / overflowing).is_infinite());
        assert_eq!(f64::from(sample_rate) / overflowing.next_up(), f64::MAX);
        cases.extend([
            (sample_rate, at_1023.next_up(), 1022),
            (sample_rate, at_1023, 1023),
            (sample_rate, at_1023.next_down(), 1023),
            (sample_rate, overflowing.next_up(), 1023),
        ]);
    }
    for (sample_rate, pixels_per_second, expected_level) in cases {
        for (max_level, expected) in [
            (7_u32, PeakSource::Samples),
            (8, PeakSource::Level(8)),
            (1021, PeakSource::Level(1021)),
            (1023, PeakSource::Level(expected_level)),
            (1024, PeakSource::Level(expected_level)),
            (u32::MAX, PeakSource::Level(expected_level)),
        ] {
            let message = format!("{sample_rate} {pixels_per_second} {max_level}");
            assert_eq!(
                select_level(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
            assert_eq!(
                select_zoomed_source(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
            assert_eq!(
                reference_select_level(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
            assert_eq!(
                reference_select_zoomed_source(sample_rate, pixels_per_second, max_level),
                expected,
                "{message}"
            );
        }
    }
}

#[test]
fn invalid_zoom_reads_samples_even_with_the_largest_max_level() {
    for pixels_per_second in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            timed_selections(48000, pixels_per_second, u32::MAX),
            [PeakSource::Samples; 2],
            "{pixels_per_second}"
        );
    }
}
```

- [ ] **Step 2: d2 を改める**

`d2_selection_matches_the_previous_implementation_for_every_input` を次のとおり変える。 比べる相手の関数は変えない。

- `max_level` の列を `[0_u32, 7, 8, 9, 12, 1023, 1024, u32::MAX]` にする
- 722〜732 行の除外とコメントを消す。 代わりに、拡大率が正の有限値で s が無限大で `max_level >= 1024` の組では、比べる相手を呼ばずに `select_level` と `select_zoomed_source` を literal の `PeakSource::Level(1023)` と比べ、`compared_with_literal` を 1 増やす。 それ以外の組は今と同じ比べ方のまま。 `checked` はどちらの組でも 1 増やす
- 分岐のコメントに書くこと: 比べる相手はこの組で段 1023 を超えて数え続ける (`max_level` が大きいと panic する) ため literal と比べること、`sample_rate` が 1 のときは拡大率が `f64::MIN_POSITIVE` でも s が有限なのでこの組に入らないこと
- 末尾の 2 つのアサートを次に替え、`skipped` をなくす

```rust
    assert_eq!(checked, 3 * (7 + 9 * 3) * 8);
    // sample_rate が 44100 と 48000 の MIN_POSITIVE で、max_level が 1024 と u32::MAX の組
    assert_eq!(compared_with_literal, 4);
```

- [ ] **Step 3: RED を確かめる**

Run: `cargo test -p vox-core infinite_samples_per_pixel` と `cargo test -p vox-core d2_selection`
Expected: どちらも `max_level` が 1024 の組の `assert_eq!` で FAILED (`Level(1024)` と `Level(1023)` の食い違い)。

`finite_samples_per_pixel_near_the_f64_limit_is_unchanged` と `invalid_zoom_reads_samples_even_with_the_largest_max_level` は、今の挙動を保つことの確認なので、実装の前から成功する。 Step 5 で変異によって確かめる。

- [ ] **Step 4: 実装する**

`peaks.rs` に非公開の `const MAX_FINITE_LEVEL: u32 = 1023;` を足し、`level_for` の段を数える前に `max_level` を `max_level.min(MAX_FINITE_LEVEL)` に抑える。 シグネチャは変えない。

- 定数の doc コメント: 2^1023 は f64 で有限に表せる最大の 2 の累乗で、s が有限なら段はこれを超えないこと
- `select_level` と `level_for` の doc コメント: 段の上限が `max_level` と 1023 の小さいほうであり、s が無限大のときもそこで打ち切ることを書き足す

- [ ] **Step 5: GREEN と変異を確かめる**

Run: `cargo test -p vox-core peaks`
Expected: 全件 ok。

次の変異を 1 つずつ入れ、書いたテストがアサーションで落ちることを確かめて、元に戻す。

| 変異 | 落ちるテスト |
| --- | --- |
| `MAX_FINITE_LEVEL` を 1022 にする | `finite_samples_per_pixel_near_the_f64_limit_is_unchanged` |
| `samples_per_pixel` の `pixels_per_second > 0.0` を `>= 0.0` にする | `invalid_zoom_reads_samples_even_with_the_largest_max_level` |

- [ ] **Step 6: 全体を検査してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
Expected: すべて成功。 `git diff --stat` に `peaks.rs` と `peaks_tests.rs` だけが出る。

コミットメッセージ: `fix: 1 px あたりのサンプル数が無限大のときの段の選択を段 1023 で打ち切る (#224)`
