# 0062: モデルのダウンロードに WinHTTP、検証に sha2 を使う

- 日付: 2026-12-30
- 対象クレート: sha2, windows-sys
- 状態: 採用

分離のモデルは、使う人が `ダウンロード` を押したときに HTTPS で受け取り、大きさと SHA-256 を確かめてから使う (#467、[f225](../superpowers/specs/2026-12-28-f225-separation-models.md))。 通信には Windows の WinHTTP を windows-sys で呼び、SHA-256 には sha2 を使う。

## 確認した項目

### Windows 対応状況と Rust との互換性

- sha2 0.11.3。 Rust で書かれた SHA-2 の実装である。 `rust-version` は 1.88 で、`rust-toolchain.toml` の 1.100.1 で使える (確認したファイル: sha2 0.11.3 の `Cargo.toml`)。
- sha2 は x86 と x86_64 では、実行時に cpufeatures で SHA 拡張命令 (SHA-NI) の有無を調べ、あれば `src/sha256/x86_sha.rs` を、なければソフトウェアの実装を使う (確認したファイル: `src/sha256.rs`)。 SHA-NI の呼び出しには、クレートの中で `unsafe` を使う。 本アプリのコードに `unsafe` は要らない。
- windows-sys 0.61.2 の feature `Win32_Networking_WinHttp` (依存は `Win32_Networking` → `Win32`) に、使う宣言がある (確認したファイル: windows-sys 0.61.2 の `Cargo.toml`、`src\Windows\Win32\Networking\WinHttp\mod.rs`)。 `WinHttpOpen`、`WinHttpConnect`、`WinHttpOpenRequest`、`WinHttpSetTimeouts`、`WinHttpSetOption`、`WinHttpSendRequest`、`WinHttpReceiveResponse`、`WinHttpQueryHeaders`、`WinHttpReadData`、`WinHttpCloseHandle` (いずれも `winhttp.dll`)。
- プロキシの指定の `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` は、Windows 8.1 以降で使える (確認した文書: [WinHttpOpen](https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpopen)、2026-12-30)。
- `winhttp.dll` は `scripts/check-package.ps1` の許す一覧になかったので、[ADR 0052](0052-release-distribution.md) の足し方で加えた。 許すのは `utattemix.exe` だけである ([ADR 0064](0064-separator-package.md))。

### メンテナンス状況

- sha2 0.11.3 は 2026-11-30 の版で、crates.io の最新の安定版であり、取り下げられていない。 `RustCrypto/hashes` はアーカイブされておらず、2026-12-29 に更新があった (crates.io と GitHub の API、2026-12-30)。
- windows-sys は Microsoft の `windows-rs` が生成する ([ADR 0016](0016-app-windows-sys.md))。 使う 0.61.2 は 2025-10-06 の版で、取り下げられていない。 最新は 0.101.0 (2026-11-30) だが、ほかの依存と同じ版にそろえる。
- 比べた ureq (3.6.1、2026-12-26) と reqwest (0.13.6、2026-12-29) も保守が続いている。 保守の状況は選定の決め手ではない。

### ライセンス

- sha2 は `MIT OR Apache-2.0`。 一緒に新しく入る digest 0.11.3、block-buffer 0.12.3、crypto-common 0.2.2、hybrid-array 0.4.16、typenum 1.20.1 も `MIT OR Apache-2.0` (各クレートの `Cargo.toml`)。 cfg-if と cpufeatures は、すでに `Cargo.lock` にある版を使う。
- windows-sys は `MIT OR Apache-2.0`。
- すべて「使ってよい」区分で、`deny.toml` に加える識別子も例外もない。 `cargo deny check licenses` で確かめた。
- 新しく入るクレートのソースを、[ADR 0051](0051-license-notices.md) の基準で著作権の行と由来の語で調べた。 sha2 の `aarch64_sha2.rs` などに「mbedtls から作り変えた」という記述があるが、著作権の行がなく、x86_64 向けにはコンパイルされないので、`licenses/` には足さない。
- WinHTTP は Windows の一部で、配布物に何も加えない。 TLS と証明書の確かめは Windows が行うので、証明書の束を実行ファイルに入れず、そのライセンスも増えない。

### 処理速度と音質

- 音には関係しない。
- SHA-256 は、開発に使う PC (SHA-NI あり) のリリースのビルドで、メモリ上の 443 MiB (本家版のモデルとほぼ同じ大きさ) を 0.21 秒で計算した。 ファイルを読む時間は含まない。 SHA-NI のない CPU では測っていない。
- WinHTTP の受け取りの速さは測っていない。

### 既存ライブラリとの競合

- 今の Windows 向けのビルドに、HTTP のクレートも SHA-256 のクレートもない。 音源のハッシュの blake3 ([ADR 0004](0004-io-blake3-memmap2.md)) は、配布元と突き合わせる SHA-256 には使えない。
- 比べた案 (依存の一覧とライセンスは、各案だけを依存にした作業用のクレートで `cargo tree -e normal --target x86_64-pc-windows-msvc` と `cargo deny check licenses` を 2026-12-30 に流して確かめた):

| 案 | 結果 |
| --- | --- |
| WinHTTP を windows-sys で呼ぶ (採用) | 新しいクレートがない。 TLS、証明書、プロキシの設定を Windows に任せられる。 代わりに `unsafe` の FFI を自分で書く |
| ureq 3.6.1 + rustls (既定の feature) | webpki-roots 1.0.12 (`CDLA-Permissive-2.0`) が入り、`deny.toml` の `allow` にないので検査に落ちる。 C で書かれた aws-lc-sys も入る |
| ureq 3.6.1 + native-tls (SChannel) | feature `native-tls` は webpki-root-certs 1.0.12 (`CDLA-Permissive-2.0`) も入れ、検査に落ちる。 `native-tls-no-default` なら入らないが、ureq、ureq-proto、native-tls、schannel、http などのクレートが増える |
| reqwest 0.13.6 (`blocking`、`native-tls`) | tokio、hyper、tower などが入る |
| SHA-256 を Windows の CNG (`BCrypt*`) で計算する | 新しいクレートはないが、`unsafe` が増え、vox-io も windows-sys に依存する |

### 未成熟・実験的な場合のリスクと撤退方法

- sha2 は 0.x だが、使うのは `Sha256` の `new`、`update`、`finalize` だけである。 撤退する場合は、`vox-io` の `model_files.rs` の計算を別の実装に置き換える。
- WinHTTP は Windows の安定した API である。 撤退する場合は、vox-core の通信の口 (`ModelTransport`) の実装だけを置き換える。
- 認証を求めるプロキシの下での動きは確かめていない。 既定の資格情報を送らないので、通らない見込みである。

## 決定

- モデルの検証に sha2 を使う。 版の指定は `0.11`、`default-features = false` (`alloc` と `oid` は使わない)。 `Cargo.lock` が 0.11.3 に固定する。
- モデルのダウンロードには、vox-core から WinHTTP を呼ぶ。 版の指定は ADR 0016 と同じ `0.61` で、vox-core の windows-sys に feature `Win32_Networking_WinHttp` を加える。 `unsafe` は通信の実装のファイル (`winhttp_transport.rs`) にだけ置く。
- WinHTTP の設定 (既定値は [Option flags](https://learn.microsoft.com/en-us/windows/win32/winhttp/option-flags)、[WinHttpSetTimeouts](https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpsettimeouts)、[Authentication in WinHTTP](https://learn.microsoft.com/en-us/windows/win32/winhttp/authentication-in-winhttp) で 2026-12-30 に確かめた):
  - プロキシは `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` で、Windows と使う人の設定に従う。
  - HTTPS (`WINHTTP_FLAG_SECURE`) だけを使う。 証明書の確かめは既定のままとし、エラーを無視する指定はしない。
  - 待ち時間の上限は、名前の解決、接続、送信が 30 秒、受信が 60 秒。 受信は 1 回の読み込みごとで、全体の時間ではない。 応答のヘッダーを受け取り終えるまでの上限は既定 (90 秒) のままとする。
  - クッキーを使わない (`WINHTTP_DISABLE_COOKIES`)。
  - Windows の既定の資格情報を送らない (`WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH`)。 既定 (`MEDIUM`) は、イントラネットには送る。
  - HTTPS から HTTP への転送をたどらない (`WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP`)。 これは既定だが、明示する。 たどらなかった転送は 3xx の応答のまま返る。
