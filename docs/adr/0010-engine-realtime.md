# 0010: vox-engine のリアルタイム処理に rtrb、arc-swap、assert_no_alloc を使う

- 日付: 2026-12-10
- 改訂: 2026-12-12 (「個別に判断」区分のライセンスを例外で許可する形に改めた。 #106)
- 対象クレート: rtrb, arc-swap, assert_no_alloc
- 状態: 採用
- 例外で許可するライセンス: BSD-1-Clause (assert_no_alloc)

## 確認した項目

3 つのクレートは、`Cargo.lock` が固定する版のソースを読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\<クレート名>-<版>\`)。 `Cargo.toml` の版の指定は、`cargo add` が解決した最新の版に固定した。

### Windows 対応状況と Rust との互換性

- rtrb 0.4.1 (`rtrb-0.4.1\Cargo.toml`: `rust-version` 1.38)。 標準ライブラリの原子操作だけで作られた、OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 使った API (すべて `rtrb-0.4.1\src\lib.rs`): `RingBuffer::new(capacity) -> (Producer<T>, Consumer<T>)`、`Producer::push(value) -> Result<(), PushError<T>>` (満杯なら値を `PushError::Full(value)` で返す)、`Producer::slots()` (書き込める空き)、`Consumer::pop()`、`Consumer::peek() -> Result<&T, PeekError>` (取り出さずに先頭を見る)、`Consumer::is_abandoned()` (送り口が捨てられたか)。 `push` と `pop` は待たず、確保もしない (バッファは `RingBuffer::new` で一度だけ確保する)。 `Producer` と `Consumer` は `T: Send` なら `Send` で、`&mut self` で呼ぶ単一生産者・単一消費者のキューである。
- arc-swap 1.9.5 (`arc-swap-1.9.5\Cargo.toml`: `license` が `MIT OR Apache-2.0`)。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 使った API (`arc-swap-1.9.5\src\lib.rs`): `ArcSwap::from(Arc<T>)`、`store(Arc<T>)` (UI 側。 古い値の解放は呼び出したスレッドで起きる)、`load_full() -> Arc<T>` (「lock-free and wait-free」と doc に明記。 エンジン側)。
- assert_no_alloc 1.1.2 (`assert_no_alloc-1.1.2\Cargo.toml`: edition 2018)。 標準ライブラリの `GlobalAlloc` を包む純粋な Rust のクレートで、Windows (x64) で動く。 使った API (`assert_no_alloc-1.1.2\src\lib.rs`): `assert_no_alloc(|| ..)` (中での確保・解放を禁じる)、`permit_alloc(|| ..)` (中だけ許す)、`AllocDisabler` (グローバルアロケーターにして使う)、feature `disable_release` (既定。 リリースビルドで `assert_no_alloc` と `permit_alloc` が引数をそのまま呼ぶだけになる)、feature `warn_debug` (違反を abort でなく数え、`violation_count()` で読めるようにする)。 検出は、確保と解放のどちらでも `AllocDisabler::check` が行い、禁止中のスレッドなら `handle_alloc_error` (abort) か、`warn_debug` のときは数えるだけにする (禁止の深さを持つのはスレッドごとの `Cell`)。

### メンテナンス状況

- rtrb 0.4.1: 2026-10-25 に公開 (crates.io の API で確かめた)。 作者は mgeier (リポジトリ `github.com/mgeier/rtrb`)。 リアルタイムのオーディオ向けの定番のロックフリーのキューで、活発に保守されている。
- arc-swap 1.9.5: 2026-11-09 に公開 (同上)。 作者は vorner (リポジトリ `github.com/vorner/arc-swap`)。 広く使われ、保守されている。
- assert_no_alloc 1.1.2: 2021-08-03 に公開 (同上)。 作者は Florian Jung (リポジトリ `github.com/Windfisch/rust-assert-no-alloc`)。 約 5 年更新がないが、約 200 行の小さなクレートで、標準ライブラリの安定した API (`GlobalAlloc`、`thread_local!`) だけを使うため、更新がなくても動く。 issue への対応の様子はオフラインの調査では確かめていない。

### ライセンス

- rtrb 0.4.1 と arc-swap 1.9.5 は `MIT OR Apache-2.0` (各 `Cargo.toml` の `license`)。 `docs/tech-stack.md` の「使ってよい」区分で、`deny.toml` の `allow` に加える識別子はない。
- assert_no_alloc 1.1.2 は `BSD-1-Clause` (`Cargo.toml` の `license`。 `src\lib.rs` の冒頭にも同じ条項が書かれている)。 `docs/tech-stack.md` の「個別に判断」区分に当たり、「使わない」区分には当たらない。 BSD-1-Clause は、ソースの再配布のときに著作権表示・条件・免責を残すことだけを求める許容的なライセンスで (バイナリでの再配布には表示を求めない)、MIT のままアプリを配布できる。 したがって `BSD-1-Clause` を、`deny.toml` の例外 (`[[licenses.exceptions]]`) で assert_no_alloc にだけ許可する (この ADR の `- 例外で許可するライセンス:` の行)。 配布物の THIRD-PARTY-NOTICES には、他の依存と同じく、著作権表示と条件を載せる。
- アプリは MIT のオープンソースとして、ソースを公開リポジトリで、バイナリをインストーラー (MSI) とポータブル ZIP で配布する (`docs/tech-stack.md` の `## 配布`)。 assert_no_alloc は改変せずに、静的リンクで実行ファイルに入る。
- 許可を `allow` 全体ではなく例外のクレートに限るのは、あとから推移的に入るクレートが、ADR なしにこのライセンスで `cargo deny check licenses` を通らないようにするためである ([「個別に判断」区分のライセンスをクレートごとに許可する](../superpowers/specs/2026-12-12-license-exceptions-design.md))。

### 処理速度と音質

- rtrb: UI → エンジン (操作とリサンプラーの受け渡し)、エンジン → UI (エラー)、エンジン → 回収スレッド (使い終えたスナップショットとリサンプラー) の 3 本のキューに使う。 コールバックは `push`・`pop`・`peek`・`slots` だけを呼び、待たず、確保しない。 キューが満杯のときは、`push` が値を返すので、呼び出し側が手元に残せる (UI 側は送り直し、コールバックは保留の場所に置く)。 音質に影響しない。
- arc-swap: 再生用スナップショットの差し替えに使う。 UI が `store`、エンジンが `generation` (原子変数) の変化を見たときだけ `load_full` で `Arc` を取り込む。 `load_full` は、読み出したスレッドで最初の 1 回だけ、スレッドごとの管理用の領域を確保する (`arc-swap-1.9.5\src\debt\list.rs` の `LocalNode::with` → `Node::get` → `Box::leak(Box::<Node>::default())`)。 オーディオスレッドでの最初の取り込みで起きる、一度きりの確保なので、エンジンはその 1 回だけ `permit_alloc` で許す (`Engine::adopt_snapshot`)。 それ以降の読み出しと、すべての解放は確保も待ちもない。 取り込んだ `Arc` はエンジンが持ち、古くなったら回収スレッドへ送るため、解放は常に回収スレッドで起きる (UI 側の `store` が最後の参照を落とす場合は UI スレッド)。 音質に影響しない。
- assert_no_alloc: デバッグビルドでコールバックの中の確保と解放を検出する。 `Engine::process` の本体を `assert_no_alloc` で囲む。 通常の依存 (`[dependencies]`) にして `disable_release` を有効にする。 `Engine::process` が本番のコードで呼ぶためで、リリースビルドでは何もしないので処理速度に影響しない。 開発用の依存 (`[dev-dependencies]`) には `warn_debug` を有効にして加え、テストが `violation_count()` を数えてアサーションで落とす (abort だとテストの実行ごと止まるため)。 検出が働くには、実行ファイルがグローバルアロケーターに `AllocDisabler` を指定している必要がある。 vox-engine は自分のテストのバイナリで指定し (`lib.rs`)、アプリは `main.rs` で `#[cfg(debug_assertions)]` を付けて指定する。 音質に影響しない。

### 既存ライブラリとの競合

- 競合するクレートはない。 `docs/tech-stack.md` の主要ライブラリの表が、スレッド間通信に rtrb (リアルタイム用)、共有状態の差し替えに arc-swap、テストに assert_no_alloc を第一候補として挙げている。 `crossbeam-channel` (一般用。 ADR 0006) とは用途で分ける (ロックを使うかもしれない一般のキューは UI 側とワーカーに、コールバックに触れるキューは rtrb)。
- 回収スレッドと先読みのワーカーは標準ライブラリの `std::thread` で作る (追加の依存なし)。

### 未成熟・実験的な場合のリスクと撤退方法

- rtrb と arc-swap は成熟している。 メジャー版が上がると呼び出しの変更が要るが、`Cargo.lock` が版を固定する。
- assert_no_alloc は更新が止まっているが、検査のための道具で、製品の動作には影響しない。 撤退する場合は、`Engine::process` の `assert_no_alloc(..)` と `adopt_snapshot` の `permit_alloc(..)` の呼び出しを外し、`Cargo.toml` の依存と `deny.toml` の assert_no_alloc の例外を消す (コールバックの確保の検出は、確保を数える自作のアロケーターに置き換えられる)。
- rtrb の撤退は、`queues.rs`・`reclaim.rs`・`engine.rs` のキューの送受信 (`push`・`pop`・`peek`・`slots`) を別のロックフリーのキューに置き換える。 arc-swap の撤退は、スナップショットの受け渡しを rtrb のキューで `Arc<PlaybackSnapshot>` を送る形に置き換える (`Engine::adopt_snapshot` と `EngineHandle::swap_snapshot` だけが使っている)。

## 決定

- vox-engine のリアルタイム処理に rtrb (キュー)、arc-swap (スナップショットの差し替え)、assert_no_alloc (コールバックの確保の検出) を使う。 `Cargo.toml` の版の指定は `rtrb` 0.4.1、`arc-swap` 1.9.5、`assert_no_alloc` 1.1.2 (feature `disable_release`。 開発用の依存は feature `warn_debug`) とし、`Cargo.lock` が固定する。
- `BSD-1-Clause` を、`deny.toml` の例外で assert_no_alloc にだけ許可する (assert_no_alloc のライセンス)。
- アプリ (vox-app) の `main.rs` も `assert_no_alloc` (feature `disable_release`) を依存に加え、デバッグビルドで `AllocDisabler` をグローバルアロケーターに指定する。 `AllocDisabler` を指定した実行ファイルだけが、`Engine::process` の中の確保・解放を検出できるため (vox-engine・vox-core のテストの実行ファイルは、それぞれ自分で指定する)。 リリースビルドでは何もしない。 撤退は `main.rs` の指定と `crates/vox-app/Cargo.toml` の依存を消す。
