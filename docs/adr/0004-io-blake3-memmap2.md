# 0004: 音源の同一性の確認に blake3、デコード済み PCM の読み出しに memmap2 を使う

- 日付: 2026-12-10
- 対象クレート: blake3, memmap2
- 状態: 採用

## 確認した項目

### Windows 対応状況と Rust との互換性

- blake3 1.8.9。 Windows (x64) で動く。 `edition` は 2024 で、ワークスペースと同じである (確認したファイル: blake3 1.8.9 の `Cargo.toml`。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた。 `%CARGO_HOME%\registry\src\index.crates.io-<hash>\blake3-1.8.9\Cargo.toml`)。
  - 使う feature は既定の `std` だけとする (`rayon`、`mmap`、`digest` などは有効にしない。 ハッシュはファイルを順に読みながら 1 スレッドで求め、進捗を区切りごとに通知するため)。
  - x86_64 の Windows (MSVC) では、`build.rs` が SSE2・SSE4.1・AVX2 の実装をアセンブリ (`c/blake3_sse2_x86-64_windows_msvc.asm` など) として `cc` クレートでビルドする (`blake3-1.8.9\build.rs` の `build_sse2_sse41_avx2_assembly` と `use_msvc_asm`)。 MSVC のビルドツールは Rust の `x86_64-pc-windows-msvc` ターゲットを使う時点で必要なため、追加の前提は増えない。 `cargo build` と `cargo test` が本環境で成功することを確かめた。
  - 使った API: `blake3::Hasher::new()`、`Hasher::update(&mut self, &[u8])`、`Hasher::finalize(&self) -> Hash`、`Hash::as_bytes() -> &[u8; 32]`、`Hash::to_hex()` (`blake3-1.8.9\src\lib.rs`)。 `finalize` の 32 バイトを `vox_model::SourceHash` に入れる。 テストの期待値は、blake3 の `blake3::hash` を直接呼んで求める。
- memmap2 0.9.12。 `edition` は 2021、`rust-version` は 1.65 で、`rust-toolchain.toml` の 1.100.1 から使える (確認したファイル: memmap2 0.9.12 の `Cargo.toml`)。 Windows では `CreateFileMappingW` と `MapViewOfFile` を直接呼ぶ実装 (`memmap2-0.9.12\src\windows.rs`) で、追加の依存は Unix 用の `libc` だけである (Windows のビルドには入らない)。
  - 使った API: `memmap2::Mmap::map(&File) -> io::Result<Mmap>` (`unsafe`。 `memmap2-0.9.12\src\lib.rs`)。 `Mmap` は `Deref<Target = [u8]>` で、`Send + Sync` である。 長さ 0 のファイルは、エラーにならず空のスライスのマップになる (`memmap2-0.9.12\src\windows.rs` の `empty_slice_ptr`)。 vox-io はマップしたあとでヘッダーの長さを確かめるため、0 バイトのファイルは「形式が違う」エラーになる (`cache::tests::open_rejects_an_empty_file_and_a_bad_header` で確かめた)。
  - `Mmap::map` は `unsafe` である。 マップしている間にほかのプロセスがファイルを書き換えると、読む内容が変わる (feature doc の L21 は、書き換えがマップに見えることを確かめる)。 vox-io は、書き終えてからリネームした `.pcm` だけをマップし、アプリ自身は書き換えない。 `unsafe` は `crates/vox-io/src/cache.rs` の `PcmMap` の 2 か所 (`Mmap::map` と、マップの位置 32 からの `align_to::<f32>`) に限り、`SAFETY` のコメントに根拠を書く。

### メンテナンス状況

- blake3: リポジトリは BLAKE3-team/BLAKE3。 crates.io の記録では最新版 1.8.9 は 2026-12-01 に公開され (1.8.8 は 2026-11-26、1.8.7 は 2026-08-20)、クレートは 2019-09-17 に作られ、48 版を公開している。 ダウンロード数は 2.5 億を超える (crates.io の記録)。 BLAKE3 の作者たちが保守する公式の実装である。
- memmap2: リポジトリは RazrFalcon/memmap2-rs。 crates.io の記録では最新版 0.9.12 は 2026-10-21 に公開され (0.9.11 は 2026-06-22、0.9.10 は 2026-02-15)、クレートは 2020-01-18 に作られ、37 版を公開している。 ダウンロード数は 4.7 億を超える (crates.io の記録)。 保守が止まった memmap の後継として広く使われている。

### ライセンス

- blake3 1.8.9: `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception` (`Cargo.toml` の `license`)。 `OR` の選択肢のうち `Apache-2.0` は `docs/tech-stack.md` の「使ってよい」区分に当たり、`Apache-2.0` を選んで MIT のアプリに組み込める。 `deny.toml` の `allow` にある `Apache-2.0` で満たされ、`CC0-1.0` を `allow` に加える必要はない (`cargo deny check licenses` で確かめた)。
- memmap2 0.9.12: `MIT OR Apache-2.0` (`Cargo.toml` の `license`)。 「使ってよい」区分に当たり、`allow` に加えるライセンスはない。
- blake3 が入れる推移的な依存 (arrayvec、cfg-if、constant_time_eq、cpufeatures と、ビルド用の cc) も、`deny.toml` の既存の `allow` で足りる (`cargo deny check licenses` が成功することで確かめた)。 配布物のライセンス表記 (THIRD-PARTY-NOTICES) には、blake3 は Apache-2.0 を選んだ旨とあわせて含める。

### 処理速度と音質

- 音質には関係しない。 blake3 は読み込んだファイルの内容の同一性だけに使い、音声データを変えない。
- blake3 は SIMD (SSE2・SSE4.1・AVX2) を使い、同種のハッシュ (SHA-256 など) より速い。 数百 MB のファイルでも、ディスクの読み出しの速度が支配的になる。 ハッシュは UI スレッドではなくジョブのスレッドで求め、256 KiB ごとに進捗を通知する。
- memmap2 のマップは、デコード済み PCM をヒープに複製せず、OS のページキャッシュから読む。 10 分のステレオ音源 (48 kHz、32-bit float で約 230 MB) を複数並べてもメモリを圧迫しないという `docs/tech-spec.md` の `### 音源 (Source)` の要件を満たす。 読み込みの負荷はアクセスしたページの分だけになる。

### 既存ライブラリとの競合

- 競合するライブラリはない。 `docs/tech-stack.md` の主要ライブラリの表が、ハッシュに blake3、大きなファイルの読み出しに memmap2 を第一候補としている。 ハッシュの用途 (音源の同一性、`docs/tech-spec.md` の「識別子は内容のハッシュ (blake3)」) と、メモリマップの用途 (デコード済み PCM のキャッシュ) は、どちらも本クレートが唯一の使い手である。
- blake3 の `mmap` feature は有効にしない (memmap2 を blake3 経由で入れず、本 ADR で直接の依存にする)。 ファイルの読み取りは `FileOps` 経由で行い、テストが読み取りのエラーを差し込めるようにするため。

### 未成熟・実験的な場合のリスクと撤退方法

- どちらも成熟したクレートで、実験的ではない。
- blake3 から撤退する場合は、別の暗号学的ハッシュ (SHA-256 など) に置き換える。 ただし音源の識別子の形式 (64 桁の 16 進数) と、既存のキャッシュファイル名 (`pcm\<ハッシュ>.pcm`) が変わるため、キャッシュは作り直しになる。 `SourceHash` の型 (32 バイト) は変わらない。
- memmap2 から撤退する場合は、`.pcm` を `std::fs::read` でヒープに読む実装に置き換える。 `PcmMap` の公開の形 (`samples()` など) は変わらず、メモリの使用量だけが増える。

## 決定

- vox-io に `blake3 = "1"` (`Cargo.lock` が 1.8.9 に固定する、既定の feature) と `memmap2 = "0.9"` (0.9.12) を直接の依存として追加する。
- `unsafe` は `PcmMap` のマップと、そのサンプルの読み出しの 2 か所に限る。
