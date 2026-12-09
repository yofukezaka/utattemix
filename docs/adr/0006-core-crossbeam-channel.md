# 0006: vox-core のジョブの結果の受け渡しに crossbeam-channel を使う

- 日付: 2026-12-10
- 対象クレート: crossbeam-channel
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- crossbeam-channel 0.5.17。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 `edition` は 2021、`rust-version` は 1.60 で、`rust-toolchain.toml` の 1.100.1 とワークスペースの edition 2024 から使える (確認したファイル: crossbeam-channel 0.5.17 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\crossbeam-channel-0.5.17\Cargo.toml`)。
- 使う feature は既定の `std` だけである (`crossbeam-utils/std` を有効にする)。
- 使った API: `crossbeam_channel::unbounded::<T>() -> (Sender<T>, Receiver<T>)` (`src\channel.rs`)、`Sender::send(&self, T) -> Result<(), SendError<T>>`、`Receiver::try_recv(&self) -> Result<T, TryRecvError>`。 ワーカースレッドが読み込みの結果を 1 つの `Sender` の複製から送り、UI スレッドが毎フレーム `try_recv` で受け取る。 受け取る順が、ジョブの完了した順になる。
- 依存は crossbeam-utils 0.8.23 (`MIT OR Apache-2.0`) だけで、すでに `Cargo.lock` にある (GUI ライブラリ経由)。

### メンテナンス状況

- crossbeam プロジェクト (crossbeam-rs) が保守するクレートで、Rust のエコシステムで広く使われている。 `docs/tech-stack.md` の主要ライブラリの表で、スレッド間通信 (一般用) の第一候補としている。

### ライセンス

- `MIT OR Apache-2.0` (crossbeam-channel 0.5.17 と crossbeam-utils 0.8.23 の `Cargo.toml` の `license`)。 MIT のままアプリを配布できる。 `docs/tech-stack.md` の「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。

### 処理速度と音質

- 音質には関係しない。 読み込みのジョブの結果 (完了・失敗・キャンセル) をジョブごとに 1 回送るだけで、負荷は無視できる。 オーディオコールバックでは使わない (リアルタイム用のキューは rtrb を使う。 `docs/tech-stack.md`)。

### 既存ライブラリとの競合

- 競合するライブラリはない。 標準ライブラリの `std::sync::mpsc` でも同じことができるが、`docs/tech-stack.md` が一般用のスレッド間通信に crossbeam-channel を選んでいるため、後の feature (解析・レンダリングのジョブ) と同じクレートに揃える。
- vox-core のテストが、期待するハッシュ (`pcm\<ハッシュ>.pcm` のファイル名) を求めるために blake3 を dev-dependency として使う (`blake3::hash` を直接呼ぶ。 `docs/superpowers/specs/2026-12-09-f003-audio-load-timeline.md` の `## テスト`)。 blake3 の確認は [0004-io-blake3-memmap2.md](0004-io-blake3-memmap2.md) に従い、本 ADR では新しい確認をしない。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。
- 撤退する場合は、`std::sync::mpsc` の `channel` に置き換える。 vox-core の内部 (ジョブの結果を送る `Sender` と受ける `Receiver`) だけの変更で、`Session` の公開 API は変わらない。

## 決定

- vox-core のジョブの結果の受け渡しに crossbeam-channel を使う。 版の指定は `0.5.17` とし、`Cargo.lock` が 0.5.17 に固定する。
- vox-core の dev-dependency に blake3 を加える (テストの期待値の計算だけに使う)。
