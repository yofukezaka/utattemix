# 0024: アプリの動作の記録 (ログ) に tracing と tracing-subscriber を使う

- 日付: 2026-12-11
- 対象クレート: tracing, tracing-subscriber
- 状態: 採用

## 確認した項目

ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 下のパスは、`%CARGO_HOME%\registry\src\index.crates.io-<hash>\` の下の、各クレートのルートからの相対パスで書く。

### Windows 対応状況と Rust との互換性

- tracing 0.1.44 と tracing-subscriber 0.3.23 (どちらも `Cargo.lock` が固定する版。 tracing 0.1.44 は winit の推移依存としてすでに `Cargo.lock` にあった)。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 どちらも `edition` は 2018、`rust-version` は 1.65.0 で、`rust-toolchain.toml` の 1.100.1 から使える (確認したファイル: 各クレートの `Cargo.toml`)。
- tracing-subscriber の feature は `default-features = false` で `fmt` と `std` だけを有効にする。 既定の `ansi` (色)、`tracing-log`、`smallvec` は使わない。 `fmt` は `registry` (sharded-slab、thread_local) と `std` を有効にする (`tracing-subscriber-0.3.23\Cargo.toml` の `[features]`)。 ターゲットで絞る `filter::Targets` と、層ごとの絞り込み `Layer::with_filter` は、この 2 つの feature (`std`、`registry`) だけで使える (`src\filter\mod.rs` の `feature! { #![any(feature = "std", feature = "alloc")] pub mod targets; ... }`、`src\layer\mod.rs` の `with_filter` の `#[cfg(all(feature = "registry", feature = "std"))]`)。 `env-filter` (regex に依存する) は使わない。 tracing は既定の feature (`std`、`attributes`) のままとする。
- 使った API (すべて `fmt` の購読者とスレッドごとの既定の購読者の範囲に限る)。
  - `tracing_subscriber::registry() -> Registry` (`src\lib.rs`)、`tracing_subscriber::layer::SubscriberExt::with` (`src\layer\mod.rs`)、`tracing_subscriber::fmt::layer() -> fmt::Layer` と `Layer::with_ansi(bool)`・`with_writer(W)` (`src\fmt\fmt_layer.rs`)。 `with_ansi(false)` は `ansi` feature がなくても使え、色を出さない (同ファイルの `Layer::with_ansi` の doc)。 `with_ansi(true)` だけが feature を要求する。
  - `tracing_subscriber::Layer::with_filter(filter)` と `tracing_subscriber::filter::Targets::new()`・`Targets::with_target(target, level)` (`src\layer\mod.rs`、`src\filter\targets.rs`)。 `Targets` は、ターゲットの名前が前方一致する出来事を、指定した重要度以上だけ通す。 `vox_core`・`vox_app`・`utattemix` を INFO 以上にし、ほかのターゲットは通さない。 `utattemix` は、vox-app の bin のクレート名 (実行ファイル名 `utattemix.exe`) で、vox-app の出来事のターゲットの先頭になる。
  - `tracing_subscriber::fmt::MakeWriter<'a>` (`type Writer: io::Write` と `fn make_writer(&'a self) -> Self::Writer`。 `src\fmt\writer.rs`)。 `fmt` の層は、1 つの出来事を 1 つのバッファに整形し終えてから、`make_writer_for` で作った書き込み先に `write_all` で 1 回だけ渡す (`src\fmt\fmt_layer.rs` の `on_event`)。 この性質を使い、書き込み先の drop を「1 つの出来事の行の終わり」として、ログの専用のスレッドへ行を渡す。
  - 時刻は既定の `SystemTime` で、`src\fmt\time\mod.rs` の `FormatTime for SystemTime` が `src\fmt\time\datetime.rs` で UTC の `YYYY-MM-DDTHH:MM:SS.ffffffZ` に整形する。 `time`・`chrono` の feature は要らない。
  - `tracing::Dispatch::new(subscriber)`、`Dispatch::clone`、`tracing::Level`、`tracing::dispatcher::{set_default, with_default, get_default, set_global_default}` (`tracing-0.1.44\src\dispatcher.rs` と `src\lib.rs`。 実体は tracing-core 0.1.36 の `src\dispatcher.rs`)。 `set_default` と `with_default` はスレッドごとの既定、`set_global_default` は全体の既定を設定する。 `get_default` は、スレッドごとの既定がなければ全体の既定を返す。
  - `tracing::info!`・`warn!`・`error!` (`tracing-0.1.44\src\macros.rs`)。
- `Cargo.lock` に新しく加わったパッケージは、直接の依存の tracing-subscriber 0.3.23 と、推移依存の sharded-slab 0.1.7・thread_local 1.1.10・tracing-attributes 0.1.31 (proc-macro。 proc-macro2・quote・syn はすでにあった) の 4 つである。 tracing 0.1.44 と tracing-core 0.1.36 は winit の推移依存としてすでにあり、tracing-core の依存に once_cell (すでにあった) が加わっただけである。 sharded-slab が使う lazy_static 1.5.1 もすでにあった。 `git show 8ebda66 -- Cargo.lock` と `cargo tree -p vox-core -e normal` で確かめた。

### メンテナンス状況

- tokio プロジェクトの tokio-rs/tracing が保守し、Rust のエコシステムで広く使われている。 最新の版の日付は、`tracing-subscriber-0.3.23\CHANGELOG.md` が 2026-03-13、`tracing-0.1.44\CHANGELOG.md` が 2025-12-18。 tracing-subscriber 0.3 系は、リリースの間隔が数か月で続いている。

### ライセンス

- tracing 0.1.44、tracing-subscriber 0.3.23、tracing-attributes 0.1.31、sharded-slab 0.1.7 は `MIT`、thread_local 1.1.10 は `MIT OR Apache-2.0` (各クレートの `Cargo.toml` の `license`)。 MIT のままアプリを配布できる。 `docs/tech-stack.md` の「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。
- tracing-subscriber の `src\fmt\time\datetime.rs` は musl の MIT ライセンスの日付計算を含む。 これも MIT で、配布物のライセンス表記 (THIRD-PARTY-NOTICES) に含める対象に変わりはない。

### 処理速度と音質

- 音質には関係しない。 オーディオコールバックからは使わない (vox-engine は tracing に依存しない。 `docs/superpowers/specs/2026-12-11-f013-logging.md`。 ただし、コールバックが panic したときの記録だけは例外とする。 下の `## 改訂 (2026-12-22、f153)`)。 UI スレッドとワーカーは、1 つの出来事を 1 回整形してキュー (容量 1024) に `try_send` するだけで、ファイルの I/O を待たない。 キューが満杯の行は捨てる。 ログの重要度が INFO 以上の出来事だけを書き、出来事はジョブの開始・完了など 1 操作に数行の頻度である。

### 既存ライブラリとの競合

- 競合するライブラリはない。 winit が tracing 0.1.44 を推移依存として使っており、同じ版に揃う。 tracing を使う依存は winit だけで、その出来事 (ターゲットは `winit` で始まる) は、`Targets` の絞り込みで書かない。 書くのは、ターゲットが `vox_core`・`vox_app`・`utattemix` で始まる INFO 以上の出来事だけである。
- 選ばなかった候補: tracing-appender (tracing-subscriber と同じプロジェクトのクレート)。 ファイルの回転 (日・時間ごと) と最大の個数の指定を持つが、1 ファイルの大きさの上限 (10 MiB で以後の行を書かない) と、`<起動時刻の Unix ミリ秒>-<プロセス ID>.log` というファイル名の規則 (ADR 0015 の自動保存のセッションと同じ規則) を持てない。 そのため、書き込み先は自前の `MakeWriter` とログの専用のスレッドで作る。 `log` クレートの `env_logger` などは、`tracing` の出来事を扱えないため選ばない。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。 使う API は、安定した `fmt` の購読者と `MakeWriter` に限り、`tracing_unstable` の cfg が要る機能は使わない。
- 撤退する場合は、`tracing` の出来事の記述 (`tracing::info!` など) を残したまま、購読者を作る `vox_core::logging::start` の中身だけを置き換える。 ログを出す箇所は vox-core と vox-app に限る。

## 決定

- vox-core に tracing 0.1 (`tracing = "0.1"`) と tracing-subscriber 0.3 (`default-features = false`、`features = ["fmt", "std"]`) を、vox-app に tracing 0.1 を直接の依存として加える。 `Cargo.lock` は tracing 0.1.44、tracing-subscriber 0.3.23 に固定する。
- ログの購読者は、tracing-subscriber の `registry` に、`fmt` の層 (ログの専用のスレッドへ行を渡す自前の `MakeWriter` を書き込み先にする) を載せ、`Targets` で `vox_core`・`vox_app`・`utattemix` の INFO 以上だけに絞って作る。 tracing-appender は使わない。
- vox-engine・vox-io・vox-render・vox-model の `[dependencies]` には tracing を加えない。

## 改訂 (2026-12-22、f153)

オーディオコールバックの panic だけは、ログに書く。 次の 4 点を決める。

- 書くもの: panic のフック (`vox_core::panic_log::install`。 vox-app の `main` が、購読者を設定した後に 1 回だけ入れる) が、プロセスのすべてのスレッドの panic について、ERROR の行を 1 行書く。 内容 (`&str` か `String` のときだけ。 フィールド名は `panic_message`) と、位置 (ソースのファイル名と行) を書く。 前からあるフックも続けて呼ぶ。 ワーカーの panic は、従来の「捕まえた」という行と合わせて 2 行になる。
- 待ち: 書き終えるのを待つのは、`install` を呼んだスレッド (UI スレッド) の panic だけで、最大 `SHUTDOWN_WAIT` (2 秒) とする。 オーディオコールバックを含むほかのスレッドでは待たない。
- 例外の範囲: コールバックから出すのは、この panic の行だけとする。 正常な処理と、キューで UI スレッドに知らせる異常 (今のとおり UI スレッドが書く) では、これまでどおりコールバックからログを出さない。
- 理由: コールバックからログを出さない決まりは、再生中に音を途切れさせないためのものである。 コールバックが panic した時点で、その再生はすでに続けられない。 panic の仕組みもメモリを確保するので、守るべき性質はもう失われている。 記録がなければ、突然音が止まった理由を知る方法がない。 なお、開発用のビルドでは、コールバックの中の確保を assert_no_alloc が見つけると、その場でプロセスが止まるため、ログに残らないことがある。 配布する版ではこの検出は働かない。

選定した依存と、ほかの項目の判断は変えない。
