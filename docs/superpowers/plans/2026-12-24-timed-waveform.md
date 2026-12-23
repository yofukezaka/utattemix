# 上段の波形が時間マップを使う Implementation Plan (#245)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 時間の編集がある歌ってみたボーカルのレーンで、波形を聞こえる位置に描く。

**Architecture:** 時間の編集があるレーンだけ、画面の 1 px の列を先に決め、列の左右の端を時間マップで元音源時刻に写して、その範囲の最小と最大を読む。 時間マップは隙間のない単調な写しなので、1 つの列が読むのは元音源のひと続きの範囲になり、区分ごとの場合分けがいらない。 時間の編集がないレーンは、今の関数をそのまま通る。

**Tech Stack:** Rust、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f118-timed-waveform.md`

## Global Constraints

- 時間の編集がないトラックと、歌ってみたボーカル以外のトラックは、縦線の列も、読むサンプルとブロックの数も今と同じ。 今の波形のテストの期待値は変えない
- 1 回の描画で読む数は表示の幅に比例し、音源の長さに比例しない。 1 列あたり 32 以下
- 描くのは音源の波形。 音高の変更、無音化、フェードは出さない
- 時間マップの規則、再生の音、ボーカル編集の表示は変えない
- テストの期待値は literal か、独立に書いた素朴な計算で作る。 本番の列の関数で作らない
- コード内の名前は英語、コメントと文書は日本語。 個人のパス・音源のファイル名・曲名を書かない

## Review Focus

- 開始位置補正が負で、曲の頭が表示の左端より前にある: 音源の外の列は描かず、中の列だけがずれなく出る
- 音源の終わりが表示の途中にある: 終わりの後に縦線が出ない
- 1 px に多くの区分が入る縮小表示: 列が元音源のひと続きの範囲を読み、欠けも読みすぎもない
- 1 px に 1 サンプルも入らない拡大表示で、さらに母音を伸ばした所: 線が途切れない
- 長さが 32 サンプルより短い音源、長さ 0 の音源: panic しない

---

### Task 1: 時間の編集があるレーンの波形

**Files:** Modify: `crates/vox-app/src/timeline.rs` (`LaneSource`、`waveform_columns_counted`)、`app.rs` (`LaneSource` を作る所)、`docs/spec.md`、`docs/tech-spec.md`、必要なら `docs/glossary.md`。 Test: `timeline_tests.rs`、`app_tests/time_map_view.rs`

**Interfaces:**
- Consumes: `Session::time_map(TrackId) -> Option<Arc<TimeMap>>`、`TimeMap::has_time_edit()`、`TimeMap::source_at(f64) -> f64` (出力時刻 → 元音源時刻。 どちらも開始位置補正を足す前のフレーム)
- Produces:
  - `LaneSource` に `pub time_map: Option<Arc<TimeMap>>` を足す。 時間の編集があるときだけ `Some`。 `app.rs` は、役割が歌ってみたボーカルで `has_time_edit()` が真のときだけ入れる
  - `fn timed_waveform_columns_counted(vp: &TimeAxis, lane: &LaneSource<'_>, map: &TimeMap, channel: usize) -> (Vec<Column>, usize)`。 `waveform_columns_counted` は、`time_map` が `Some` ならこれを呼び、`None` なら今の処理をそのまま行う

列の求め方:
1. 列 c (0 以上、表示幅未満の整数) の出力時刻の範囲は、`(表示開始の秒 + c ÷ 拡大率) × レート − 開始位置補正` から、c + 1 の同じ式まで。 [0, N) と重ならない列は作らない。 重なる部分に切る
2. 両端を `source_at` で写す。 列の右端は次の列の左端なので、写すのは 1 列に 1 回にする
3. 列に入るサンプルは、写した範囲 [a, b) にある番号の `first..end` (整数との差が 1e-6 未満なら、その整数とみなす。 今の `visible_range` と同じ)。 個数を n とする
4. n が 32 未満なら、サンプルを直接読む。 1 つ前のサンプル (`first − 1`。 なければ省く) も入れて、前の列とつなげる。 n が 0 のときは、`first − 1` と `first` (音源の中にあるもの) を読む。 読む数は 32 以下
5. n が 32 以上 256 未満なら段 5、256 以上なら `2^k ≤ n` の最大の段 (`levels()` の終わりが上限)。 先頭のサンプルが `first..end` にあるブロックだけを読む (今と同じく、ブロックは先頭の時刻の列に入れる)。 1 列の読む数は、段 5 で 8 以下、それより上で 2 以下
6. 段がない短い音源は、サンプルを直接読む (音源が 256 サンプルに満たないときだけなので、読む数は限られる)

`## 実装計画で決めること` への答え: 区分ごとの縦線は求めず、列の端を写す。 読む段は、列ごとに入るサンプルの数で選ぶので、伸縮した所でも合う。 多くの区分が入る列も、ひと続きの範囲として読む。 読む数の上限は 1 列 32。 テストは `timeline_tests.rs` (列と読む数) と `app_tests/time_map_view.rs` (画面)

- [ ] **Step 1: 落ちるテストを書く**
  - X1: `time_map` が `None` の今のテストが、期待値を変えずに通る。 加えて `app_tests` で、時間の編集がない歌ってみたボーカルと、手の値を持つカラオケ以外の役割のトラックで、`LaneSource::time_map` が `None` になる
  - X2: 音符を動かした時間マップで、1:1 の区分の中の列が、同じ音源をずれの分だけ動かした今の描き方の列と、左右 1 列の範囲に収まる (今の `assert_within_one_column`)。 離れた音符の列は、時間の編集がないときと同じ範囲に収まる
  - X3: 伸ばした母音・縮めた間に、1 サンプルだけの山を置き、手で求めた列に出る。 表示の中のすべての列に縦線が 1 本ずつあり、すき間も重なりもない。 区分の境が 1 px の列の途中に来る拡大率を含める
  - X4: 1 px あたりのサンプル数が 0.75、1、31.9、32、255.9、256、4096、96000 で、X2・X3 が成り立ち、1 列の読む数が 32 以下。 音源の長さを 10 倍にしても、読む数が増えない。 比べる相手は、サンプルを 1 つずつ写して列にまとめる素朴な計算をテストに書く
  - X5: 開始位置補正 −24000・0・24000 とステレオで、音符の始まりに置いた山の列が、音符の本体の左端の列と一致する (画面のテスト)
  - X6: 解析結果の差し替えか、使えるテストの口で時間マップが変わると、同じ描画で波形の列が動く
  - Review Focus の 5 つ
- [ ] **Step 2:** `cargo test -p vox-app` で落ちることを見る
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 文書を直す**: `docs/spec.md` の `## 波形とタイムライン` (歌ってみたボーカルの波形が、開始位置と長さの変更を反映した位置に出ること。 間の中の波形は近似であること)、`docs/tech-spec.md` の `## GUI の実装` の波形の項目
- [ ] **Step 5:** `cargo fmt --all`、`cargo clippy -p vox-app --all-targets -- -D warnings`、`cargo test -p vox-app` が通る。 10 分・3000 音符の時間マップで、全体表示の列を求める時間を release で測り、報告に書く
- [ ] **Step 6: コミット** `feat: 上段の波形を、時間の編集を反映した位置に描く (#245)`
