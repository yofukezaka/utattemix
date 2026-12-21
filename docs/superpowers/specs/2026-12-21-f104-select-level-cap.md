# f104: select_level の段を数えるループを段 1023 で打ち切る (feature doc)

- 日付: 2026-12-21
- design doc: [2026-12-21-select-level-and-test-followups-design.md](2026-12-21-select-level-and-test-followups-design.md)
- 対象クレート: vox-core (`crates/vox-core/src/peaks.rs` の製品のコードと doc コメント、`crates/vox-core/src/peaks_tests.rs`)
- 依存: なし

## 目的

`select_level` と `select_zoomed_source` は、1 px あたりのサンプル数 s が無限大のとき、段を数えるループが `max_level` に達するまで止まらず、`max_level` が大きいと panic するか長く返らない (#224)。 ループを段 1023 で打ち切り、s が無限大のときも `max_level` によらず panic せず 1 秒以内に返すようにする。 s が有限の入力と、s が無限大で `max_level` が 1023 以下の入力では、戻り値を変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。 コメントだけの項目は振る舞いを変えないので (a) の対象外とし、確かめられるように検証項目を置く。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. s が無限大 (拡大率が正の有限値で、サンプルレート ÷ 拡大率が正の無限大) のとき、panic せず 1 秒以内に返す。 `max_level` が 8 以上なら `Level(min(max_level, 1023))`、8 未満なら `Samples` | `### 打ち切り` | 対象。 doc コメントの更新は対象外 (コメントだけ) | L1、L2、L7 |
| 2. s が有限の入力と、無限大で `max_level` が 1023 以下の入力では戻り値を変えない。 名前・引数・意味を変えない。 外した 2 組を literal で比べる | `### 打ち切り`、`### 比べる相手のテスト (d2)`、`### 変えないもの` | 対象 | L2、L3、L4、L5、L6 |
| 5. ユーザーから見える挙動を変えない (f104 の部分。 ほかの feature に依存しない) | `### 今のコードの事実 (根拠)`、`### 変えないもの`、ヘッダーの「依存」 | 対象 (挙動を変えない部分)。 依存は対象外 (構成) | L3、L6 |

## 実装範囲

行番号は main (64bd0c3) の時点の値である。

### 今のコードの事実 (根拠)

- `level_for` (`crates/vox-core/src/peaks.rs` 215〜224 行) は、s が 256 以上なら段 8 から始め、`level < max_level && 2_f64.powi(level as i32 + 1) <= s` の間、段を 1 つずつ上げる。 s が無限大だと右の条件は常に真で、`level == max_level` になるまで止まらない。 `max_level` が `i32::MAX` を超えると、`level` が `i32::MAX` に達したところで `level as i32 + 1` があふれて panic する
- `Cargo.toml` の `[profile.test]` は `opt-level = 1` だけを指定し、テストのビルドでも整数あふれの検査は有効である
- s が有限なら、`2_f64.powi(1024)` は f64 で無限大になり s 以下にならないので、今のループは段 1023 を超えない。 例えば `sample_rate` が 1 で拡大率が `f64::MIN_POSITIVE` (2^-1022) のとき、s は 2^1022 で有限である。 `sample_rate` が 44100・48000 で拡大率が `f64::MIN_POSITIVE` のときは、s が f64 の最大値を超えて無限大になる
- `select_level` (174〜179 行) と `select_zoomed_source` (185〜200 行) は、どちらも `samples_per_pixel` (205〜210 行。 拡大率が正の有限値でないか、`max_level` が 8 未満なら `None`) の後に `level_for` を呼ぶ。 s が無限大なら `select_zoomed_source` の段 5 の条件 (32 以上 256 未満) には当たらない
- アプリの呼び出しは `crates/vox-app/src/timeline.rs` 646 行の `select_zoomed_source` の 1 か所だけで、`max_level` は 644 行の `WaveformPeaks::levels()` の終わり (`peaks.rs` 112〜114 行。 8 + 作った段の数 − 1) である。 段は段 8 のブロックが 1 つになるまで作る (`build_levels`、133〜144 行) ので、作った段の数は、段 8 のブロック数 (フレーム数 ÷ 256 の切り上げ。 フレーム数は `usize`) の 2 を底とする対数に 1 を足した数を超えず、`max_level` は 64 以下である。 フレーム数が 0 なら `max_level` は 7 である。 アプリが渡す入力は、打ち切りで戻り値が変わる範囲 (`max_level` が 1024 以上) に入らない
- `docs/spec.md`・`docs/tech-spec.md`・`docs/glossary.md` に `select_level` の記述はない。 `docs/tech-spec.md` 325 行は `select_zoomed_source` を挙げるが、s が無限大のときの値を書いていないので変えない

### 打ち切り

- 段を数えるループを段 1023 で打ち切る。 s が無限大のとき、`max_level` が 8 以上なら `Level(min(max_level, 1023))` を返す。 どの `max_level` でも panic せず、1 秒以内に返る (合意要件 1)
- 「s が無限大」は、合意要件 1 の括弧書きのとおり、拡大率が正の有限値で、`sample_rate` ÷ 拡大率が正の無限大になるときを指す。 拡大率が 0・負・NaN・無限大のときはこれに当たらず、今と同じく `Samples` を返す
- `max_level` が 8 未満のときは、s が無限大でも今と同じく `Samples` を返す (合意要件 1)
- 戻り値は入力の範囲ごとに次のとおり。 `select_level` と `select_zoomed_source` で同じ。 s の列の「無限大」は合意要件 1 の括弧書きの定義による

| s | `max_level` | 今 | 変更後 |
| --- | --- | --- | --- |
| 無限大 | 7 以下 | `Samples` | 同じ |
| 無限大 | 8〜1023 | `Level(max_level)` | 同じ |
| 無限大 | 1024〜`i32::MAX` | `Level(max_level)` (`max_level` が大きいと返るまで長い) | `Level(1023)` |
| 無限大 | `i32::MAX` + 1〜`u32::MAX` | panic (整数あふれ) | `Level(1023)` |
| 有限 | すべて | 1023 以下の段か `Samples` | 同じ |
| 拡大率が正の有限値でない (0・負・NaN・無限大) | すべて | `Samples` | 同じ |

- doc コメントを実装に合わせる。 `select_level` (169〜173 行) と `level_for` (212〜214 行) の「2^k ≤ s を満たす最大の k」は、s が無限大のときに段 1023 で打ち切ることを書き足さないと、実装と食い違う

### 比べる相手のテスト (d2)

- `crates/vox-core/src/peaks_tests.rs` 692〜749 行の d2 は、拡大率 (`sample_rate` の列 `[44100, 48000, 1]` ごとに 34 個) と `max_level` の列 `[0, 7, 8, 9, 12, u32::MAX]` のすべての組で、今の関数と、f098 の前の実装を凍結した比べる相手 (`reference_select_level` 655〜669 行、`reference_select_zoomed_source` 672〜689 行) を比べる。 拡大率が正の有限値で s が無限大で `max_level` が `u32::MAX` の 2 組は、比べる相手も panic するので、725〜732 行で外し、747〜748 行で `checked + skipped` と `skipped` の数を確かめている
- 除外とそのコメント (722〜732 行) をやめ、次の規則で全組を確かめる (合意要件 2)
  - s が無限大で `max_level` が 1024 以上の組は、比べる相手を呼ばずに、literal の期待値と比べる。 今外している 2 組はこれに当たる
  - それ以外の組は、今と同じく比べる相手と比べる
- 比べる相手の関数は変えない
- 除外をやめるのに伴って、`skipped` にかかわる 2 つのアサート (747〜748 行) を改める。 これは除外の仕組みの撤去であり、既存のアサートの期待値の変更に当たらない。 組の総数は、列を増やさない限り今と同じである
- literal で比べる組の説明を書くときは、s が無限大になる条件を正しく書く (`sample_rate` が 1 のときは、拡大率が `f64::MIN_POSITIVE` でも s は有限)

### 変えないもの

- s が有限の入力と、s が無限大で `max_level` が 1023 以下の入力での、`select_level` と `select_zoomed_source` の戻り値 (合意要件 2)
- `select_level` と `select_zoomed_source` の名前・引数・戻り値の意味 (公開の関数。 `crates/vox-core/src/lib.rs` 115 行) (合意要件 2)
- 既存のテスト (`crates/vox-core/src/peaks_tests.rs`、`crates/vox-app/src/timeline_tests.rs`、`crates/vox-app/src/timeline.rs` のテスト) のアサートの期待値 (literal)。 例外は d2 の `skipped` にかかわる 2 つのアサートだけ (`### 比べる相手のテスト (d2)`)
- アプリの呼び出し (`crates/vox-app/src/timeline.rs`) と、ユーザーから見える挙動 (合意要件 5)。 アプリが渡す `max_level` は 64 以下なので、波形の描画の結果は変わらない

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| L1 | s が無限大で `max_level` が 1024 以上のとき、`select_level` と `select_zoomed_source` が panic せず、1 秒以内に `Level(1023)` を返す | `max_level` が 1024、`i32::MAX` と `i32::MAX` + 1、`u32::MAX`。 `sample_rate` が 44100 と 48000 | 1 |
| L2 | s が無限大で `max_level` が 1023 以下のとき、`select_level` と `select_zoomed_source` が 1 秒以内に今と同じ値を返す (`max_level` が 8 以上なら `Level(max_level)`、8 未満なら `Samples`) | `max_level` が 7 と 8、1023 と 1024 | 1、2 |
| L3 | s が有限のすべての入力で、`select_level` と `select_zoomed_source` の戻り値が、凍結した比べる相手と同じ。 s が 2^1023 以上の有限の値のときも今と同じ値を返す | s が 2^1023 以上の有限の値と正の無限大の境目。 `sample_rate` が 1 で拡大率が `f64::MIN_POSITIVE` (s が 2^1022 で有限) | 2、5 |
| L4 | 拡大率が 0・負・NaN・無限大のとき、`max_level` が `u32::MAX` でも今と同じく `Samples` を返す | 拡大率が 0・負・NaN・無限大 | 2 |
| L5 | d2 が除外をやめ、s が無限大で `max_level` が 1024 以上の組 (今外している 2 組を含む) を literal の期待値と比べ、それ以外の組を変えていない比べる相手と比べて、成功する。 組の総数は列を増やさない限り今と同じ | s が無限大で `max_level` が 1024 以上の組と、それ以外の組 | 2 |
| L6 | `select_level` と `select_zoomed_source` の名前・引数・戻り値の型が変わらず、`### 変えないもの` の既存のテストがアサートの期待値 (d2 の `skipped` の 2 つを除く) を変えずに成功する。 `crates/vox-app/src/timeline.rs` が変わっていない | なし | 2、5 |
| L7 | `select_level` と `level_for` の doc コメントが、s が無限大のときに段 1023 で打ち切ることを含め、実装と食い違わない | なし | 1 |

## 受け入れ条件

1. `## 検証項目` の L1〜L7 をすべて満たす

## 実装計画で決めること

- 打ち切りの書き方 (ループの条件に段 1023 の上限を足すか、s が無限大のときの段を式で求めるか) と、1023 を定数にするかとその名前
- L1・L2 の「1 秒以内」を確かめる方法。 確かめられる方法 (呼び出しの経過時間を測って 1 秒と比べるなど) に限る。 `cargo test` にはテスト 1 件あたりの時間の上限がなく、CI (`.github/workflows/ci.yml` 37 行) は `cargo test --workspace` をそのまま実行するので、テストの時間の上限には任せられない
- d2 の `max_level` の列に、`u32::MAX` 以外の大きな値 (1023、1024、`i32::MAX` など) を足すか。 足す場合は組の総数のアサートを列に合わせる
- d2 で literal と比べる組の期待値の持ち方 (組の条件から求めるか、表で書くか) と、`skipped` にかかわる 2 つのアサートの改め方
- L1〜L4 の入力の組 (s が 2^1023 以上の有限の値になる拡大率の選び方を含む) を、新しいテストにするか d2 に含めるか
- L6・L7 を確かめる方法
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- 波形の描画で読む量、段の作り方、アプリの呼び出しの変更
- d2 の凍結した比べる相手 (`reference_select_level`・`reference_select_zoomed_source`) の変更
- `select_level` と `select_zoomed_source` の名前・引数・戻り値の意味の変更
- #225 のテストの指摘 (f105)。 d2 のコメントの扱いは design doc の `### feature の間の関係 (合意要件 5)` に従う
- 過去の feature doc (f098) と、作った時点の計画 (`docs/superpowers/plans/`) の文面の書き換え
