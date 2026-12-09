# 0002: vox-io のエラー型に thiserror を使う

- 日付: 2026-12-10
- 対象クレート: thiserror
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- thiserror 2.0.21 は `derive(Error)` を提供する純粋な Rust のクレートで、OS に依存しない。 Windows (x64) で動く。
- `rust-version` は 1.77、`edition` は 2021 で、`rust-toolchain.toml` の 1.100.1 とワークスペースの edition 2024 から使える (確認したファイル: thiserror 2.0.21 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\thiserror-2.0.21\Cargo.toml`)。
- `docs/tech-stack.md` の主要ライブラリの表で、エラー処理の第一候補としている。 ワークスペースの依存にはすでに thiserror 1.0.69 が GUI ライブラリ経由で入っており、vox-io は 2.x を直接の依存にする。 両方の版が `Cargo.lock` に並ぶが、型を共有しないため衝突しない。

### メンテナンス状況

- 作者は dtolnay で、crates.io の記録では最新版は 2.0.21、クレートの最終更新は 2026-09-23、92 版を公開している。
- ダウンロード数は 20 億を超え (crates.io の記録)、Rust のエコシステムで最も広く使われるクレートの 1 つである。

### ライセンス

- `MIT OR Apache-2.0` (thiserror 2.0.21 と、そのマクロ本体の thiserror-impl 2.0.21 の `Cargo.toml` の `license`)。 MIT のままアプリを配布できる。 `docs/tech-stack.md` の「使ってよい」区分に当たり、`deny.toml` の `allow` に加える識別子はない。

### 処理速度と音質

- 音質には関係しない。 コンパイル時にマクロが `Display` と `Error` の実装を生成するだけで、実行時の負荷はない。

### 既存ライブラリとの競合

- 競合するエラー処理のライブラリはない。 `docs/tech-spec.md` の `## エラー処理` は、ライブラリ側 (vox-io など) は thiserror で型付きエラーを返し、アプリ側が anyhow で集約すると定めている。 本 ADR は前者のうち、vox-io の `LoadError` などに thiserror を使う。
- feature は既定 (`std`) のままにする。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。
- 撤退する場合は、`derive(Error)` を手書きの `impl Display` と `impl std::error::Error` に置き換える。 エラー型の公開の形 (列挙型の項目と持つ値) は変わらないため、呼び出し側への影響はない。

## 決定

- vox-io のエラー型 (`LoadError`、`DecodeError`、`SinkError`) に thiserror 2 を使う。 版の指定は `2` とし、`Cargo.lock` が 2.0.21 に固定する。
