# 0030: 解析のフレームの並列計算に rayon を使う

- 日付: 2026-12-12
- 対象クレート: rayon
- 状態: 採用

## 確認した項目

rayon は、`Cargo.lock` が固定する版 (1.12.0。 内部の rayon-core は 1.13.0) の `Cargo.toml` を読んで確かめた。 場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 vox-analysis (f027 で新しく作るクレート) の `[dependencies]` に、版の指定 `1.12.0` で加える。 使い道は次の 2 つである ([ADR 0027](0027-phase2-round1-analysis-model-and-worker-pool.md) が、ワーカープールの設計を定めている)。

- vox-analysis (f027): pYIN のフレームごとの候補の計算 (累積平均正規化差分関数と候補の確率) を、256 フレームの区切りごとに `par_iter` で並列にし、順番を保って `collect` する。 ビタビ (HMM の経路の計算) はフレームの間に依存があるため、順に計算する。 1 つのフレームの計算は 1 つのスレッドの中で閉じ、フレームの間で浮動小数点の値を足し合わせない。 そのため、スレッドの数によらず同じ結果 (ビット単位で同じ `F0Track`) になる。 並列の計算は、呼び出し側のスレッドプールの中で動く (`ThreadPool::install` の中から呼ぶと、そのプールのスレッドで動く。 プールの外から呼ぶと、rayon の既定のグローバルプールで動く)。
- vox-core (f032): ワーカープール。 vox-core が `rayon::ThreadPoolBuilder` でスレッドプールを 1 つ作り、ジョブ (読み込み、プロジェクトを開く、再リンク、解析) の本体は 1 ジョブ 1 スレッドのまま動かし、重い計算 (解析のフレームの計算) だけをプールに出す。 プールの作成は f032 の範囲で、f027 では作らない。 f032 は vox-core の `[dependencies]` にも rayon を版の指定 `1.12.0` で加えた。 その追加の確認は、下の「### vox-core への追加 (f032)」に書く。

### Windows 対応状況と Rust との互換性

- rayon 1.12.0 と rayon-core 1.13.0 (`Cargo.toml`: `rust-version` 1.80)。 プロジェクトの 1.100 より低い。 スレッドは `std::thread` で作り、Windows 固有のコードを持たないため、Windows (x64) で動く。 vox-analysis の `cargo test -p vox-analysis` を Windows 11 Pro (10.0.26300) で実行し、すべて通ることを確かめた (`thread_count_does_not_change_result` が、スレッドの数 1 と 4 のプールで `F0Track` が `to_bits` で同じことを確かめる)。
- feature は既定のままとする。 rayon-core の `web_spin_lock` (WebAssembly 用。 任意の依存 `wasm_sync` を有効にする) は使わない。
- 使う API: `rayon::prelude::*` の `IntoParallelIterator::into_par_iter` (フレームの番号の `Range`)、`ParallelIterator::map_init` (並列の計算の単位ごとに解析器を 1 つ作る)、`ParallelIterator::collect::<Vec<_>>()` (indexed な並列イテレーターから集めるため、元の順番を保つ)、`rayon::ThreadPoolBuilder`・`ThreadPool::install` (f032 と、スレッドの数を変えるテスト)。
- 依存するクレートは、rayon-core 1.13.0 (`crossbeam-deque` 0.8.8、`crossbeam-utils` 0.8.23)、`either` 1.19.0、`crossbeam-epoch` 0.9.21 (`crossbeam-deque` の依存) である (`cargo tree -p vox-analysis -e normal`)。 `either` と `crossbeam-utils` は、すでに `Cargo.lock` にある。 本 ADR の変更で `Cargo.lock` に加わるのは、`rayon`、`rayon-core`、`crossbeam-deque`、`crossbeam-epoch` と、`vox-analysis` のパッケージの項目である (`git diff Cargo.lock` で確かめた)。

### vox-core への追加 (f032)

- 使う API: `rayon::ThreadPoolBuilder::new()`、`ThreadPoolBuilder::num_threads` (スレッドの数。 `max(1, available_parallelism − 1)`)、`ThreadPoolBuilder::thread_name` (スレッドの名前。 `analysis-pool-{index}`)、`ThreadPoolBuilder::build` (作れなければ `Err`。 プールを持たないまま解析のジョブを始め、本体が失敗を返す)、`ThreadPool::install` (解析のジョブの本体が `analyze_vocal` をプールの中で呼ぶ)。 `ThreadPool` は `Arc` で包み、セッションが 1 つだけ持つ。 プールを作る時点とスレッドの数・名前は `docs/tech-spec.md` の `## スレッド設計` に書く。
- 増えたクレート: `Cargo.lock` の `git diff origin/main...HEAD -- Cargo.lock` で、増えたのは `vox-core` の依存の列の `rayon` と `vox-analysis` の 2 行だけで、新しいパッケージの項目はない。 `cargo tree -p vox-core -e normal` で、rayon の依存は rayon-core 1.13.0、`crossbeam-deque` 0.8.8、`crossbeam-epoch` 0.9.21、`crossbeam-utils` 0.8.23、`either` 1.19.0 で、上の vox-analysis と同じ版である (`crossbeam-utils` は crossbeam-channel の依存として、すでに vox-core の依存の木にある)。 同じ変更で vox-core が `vox-analysis` に依存するため、vox-analysis の依存 (vox-dsp、`realfft` 3.5.1、`rustfft` 6.4.1 とその依存。 [ADR 0028](0028-rustfft.md)、[ADR 0029](0029-realfft.md)) も vox-core の依存の木に入るが、どれもすでに `Cargo.lock` にあり、ADR がある。
- ライセンス: 上のクレートはすべて、上の「ライセンス」のとおり `MIT OR Apache-2.0` である。 `cargo deny check licenses` を 2026-12-12 に実行し、`licenses ok` を得た。 `deny.toml` の `allow` に加える識別子はない。
- 音質: ワーカープールは解析の計算だけに使い、再生・書き出しの音の経路とオーディオのコールバックに入らない。 スレッドの数によらず解析の結果は同じ (上の「処理速度と音質」)。

### メンテナンス状況

- rayon 1.12.0 は 2026-04-14 に公開 (crates.io の API で 2026-12-12 に確かめた。 yanked でない)。 前の版は 1.11.0 (2025-08-12)、1.10.0 (2024-03-24)、1.9.0 (2024-02-27) で、どれも yanked でない。 rayon-core 1.13.0 は 2025-08-12 に公開 (yanked でない)。 累計のダウンロード数は rayon が 7.4 億である。
- リポジトリは `github.com/rayon-rs/rayon` (`Cargo.toml` の `repository`) で、アーカイブされていない。 最後の push は 2026-10-27 である。 未解決は 245 件 (issue とプルリクエストの合計。 GitHub の API で 2026-12-12 に確かめた)。 件数が多いが、Rust のデータ並列の事実上の標準で、多数のクレートが使う。 crossbeam の各クレートも、リポジトリはアーカイブされておらず、すでに本プロジェクトの依存 (crossbeam-channel。 [ADR 0006](0006-core-crossbeam-channel.md)) に crossbeam-utils がある。

### ライセンス

- rayon 1.12.0、rayon-core 1.13.0、`crossbeam-deque` 0.8.8、`crossbeam-epoch` 0.9.21、`either` 1.19.0、`crossbeam-utils` 0.8.23 は、すべて `MIT OR Apache-2.0` (`cargo metadata` の `license`)。 `docs/tech-stack.md` の「使ってよい」区分に当たる。 `cargo deny check licenses` を実行し、`licenses ok` を得た。 `deny.toml` の `allow` に加える識別子はない。

### 処理速度と音質

- 音質には関係しない。 並列にするのは、読み込んだ音声の解析 (F0 の候補の計算) だけで、再生・書き出しの音の経路に入らない。 オーディオのコールバックでは使わない。 `par_iter` の `collect` は順番を保ち、1 つのフレームの計算はほかのフレームの値を使わないため、並列にしても結果は逐次の計算と変わらない (スレッドの数によらず同じ結果になる)。
- 速度は、フレームごとの計算が互いに独立なので、CPU のコアの数にほぼ比例して速くなる。 pYIN のフレームごとの計算 (FFT による差分関数と閾値ごとの候補の探索) が解析の時間の大半を占め、ビタビは順に計算しても軽い。 256 フレームの区切りごとにキャンセルの確認と進捗の報告をするので、並列の計算の途中でもキャンセルは区切りの終わりまでに効く。

### 既存ライブラリとの競合

- 競合するクレートはない。 既存の依存 (`std::thread`、crossbeam-channel) と役割が重ならない。 rayon のワーカープールは解析・レンダリングなどの計算専用で、オーディオのリアルタイムのスレッド ([ADR 0010](0010-engine-realtime.md)) とは分ける (リアルタイムのスレッドから rayon を呼ばない)。 [ADR 0020](0020-segment-list-and-live-switch.md) が、レンダリングの並列実行に rayon を使うと定めており、本 ADR と整合する。 自前で `std::thread` と `crossbeam-channel` を使って並列化する案もあるが、仕事の分割・順番を保つ集め直し・スレッドの数の調整を自前で書くことになり、rayon が提供するものを再実装するだけなので採らない。 `docs/tech-stack.md` の「並列処理」の行も rayon を挙げる。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。 API は安定している (1.x)。
- 撤退する場合は、vox-analysis の並列の計算 (`into_par_iter().map_init(..).collect()` の 1 か所) を、`std::thread::scope` による区切りの分割か、逐次の `iter()` に置き換える。 計算がフレームごとに独立で、結果の集め方は順番を保つだけなので、`F0Track` の値は変わらない (速度だけが変わる)。 vox-core のワーカープール (f032) の撤退は、`Session` の `analysis_pool` と `AnalyzeJob` の `pool.install(..)` をなくし、解析のジョブのスレッドで `analyze_vocal` を直接呼ぶ。 vox-analysis の並列の計算を逐次の `iter()` に置き換えれば、vox-core から rayon の依存を外せる。 解析の結果の値は変わらない。

## 決定

- vox-analysis の `[dependencies]` に rayon 1.12.0 (feature は既定のまま) を加える。 `Cargo.lock` が版を固定する。
- pYIN のフレームごとの候補の計算は rayon で並列にし、順番を保って集める。 ビタビは順に計算する。
- ワーカープール (vox-core) は f032 で作り、vox-core の `[dependencies]` に rayon 1.12.0 を加える。 f027 では作らず、呼び出し側のスレッドプールの中で動く。
- `deny.toml` の `allow` に加えるライセンスはない。
