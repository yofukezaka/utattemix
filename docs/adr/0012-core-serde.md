# 0012: vox-core の設定ファイル (settings.json) の読み書きに serde と serde_json を使う

- 日付: 2026-12-10
- 対象クレート: serde, serde_json
- 状態: 採用

## 確認した項目

2 つのクレートは、`Cargo.lock` が固定する版のソースを読んで確かめた。 ソースの場所は `cargo metadata --format-version 1` の `manifest_path` で調べた (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\<クレート名>-<版>\`)。 serde は eframe の依存として `Cargo.lock` にすでにあった (1.0.230)。 serde_json は新しく加える (1.0.157)。 `Cargo.toml` の版の指定は、`cargo add` が解決した最新の版とした。

### Windows 対応状況と Rust との互換性

- serde 1.0.230 (`serde-1.0.230\Cargo.toml`: `rust-version` 1.71)。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 `derive` feature で `serde_derive` の `Serialize` を使う (`serde-1.0.230\src\lib.rs` が `serde_derive::{Deserialize, Serialize}` を再公開する)。 `serde_derive` 1.0.230 も `Cargo.lock` にすでにある。 `rust-version` はプロジェクトの 1.100 より低い。
- serde_json 1.0.157 (`serde_json-1.0.157\Cargo.toml`: `rust-version` 1.71)。 OS に依存しない純粋な Rust のクレートで、Windows (x64) で動く。 feature は既定の `std` だけを使い、`preserve_order` は有効にしない。 使った API:
  - `serde_json::from_slice::<Value>(&[u8])` (`src\de.rs`)。 バイト列が UTF-8 でない場合と、JSON の後ろに余計な文字が続く場合は `Err` を返す。 設定ファイルの読み込みで、形式が違う場合として扱う。
  - `Value`、`Value::as_object`、`Map::get`、`Number::as_u64` (`src\value\mod.rs`、`src\number.rs`)。 `as_u64` は小数点のある数 (`48000.0`) と負の数に `None` を返すので、選択肢の整数だけを受け付ける判定にそのまま使える。 キーの有無・型・値の判定は、`Serialize` / `Deserialize` の派生より `Value` で明示的に行う (キーがないものを `Option` が `None` として受け付けてしまうため)。
  - `serde_json::to_vec_pretty(&T)` (`src\ser.rs`)。 書く側は `#[derive(Serialize)]` の構造体で、フィールドの宣言順がファイルのキーの順になる。
- 依存は itoa 1.0.19 (`MIT OR Apache-2.0`)、zmij 1.0.23 (`MIT`)、memchr 2.8.4 (`Unlicense OR MIT`。 すでに `Cargo.lock` にある)、serde_core 1.0.230 (すでにある) である。 itoa と zmij は新しく `Cargo.lock` に加わる。

### メンテナンス状況

- serde 1.0.230 は 2026-12-08、serde_json 1.0.157 は 2026-12-07 に公開 (crates.io の API で確かめた。 どちらも yanked でない)。 リポジトリは `github.com/serde-rs/serde` と `github.com/serde-rs/json`。 ダウンロード数は 2 つとも約 18 億回で、Rust の直列化の事実上の標準であり、`docs/tech-stack.md` の主要ライブラリの表が編集データのシリアライズに挙げている。

### ライセンス

- serde・serde_json・serde_derive・serde_core・itoa は `MIT OR Apache-2.0`、zmij は `MIT`、memchr は `Unlicense OR MIT` (各 `Cargo.toml` の `license`)。 どれも `docs/tech-stack.md` の「使ってよい」区分に当たり、MIT のままアプリを配布できる。 `cargo deny check licenses` は追加の許可なしで通る (`deny.toml` の `allow` に加える識別子はない)。

### 処理速度と音質

- 音質には関係しない。 `settings.json` は数行の小さなファイルで、起動時に 1 回読み、設定を選ぶたびにワーカースレッドで書くだけである。 オーディオコールバックでは使わない。

### 既存ライブラリとの競合

- 競合するクレートはない。 serde は eframe の依存としてすでに使われている。 手書きの JSON の読み書きも考えられるが、文字のエスケープ (デバイスの名前に `"` や `\` が入る) や数の形式を自前で扱うことになり、誤りやすい。 `docs/tech-stack.md` が編集データのシリアライズに serde と serde_json を選んでいるため、後の feature (プロジェクトの保存・読み込み) と同じクレートに揃える。

### 未成熟・実験的な場合のリスクと撤退方法

- 成熟したクレートで、実験的ではない。
- 撤退する場合は、`vox-core` の `settings_store.rs` の読み書き (`parse_settings` と `encode_settings`) を別の JSON のクレートに置き換える。 `AudioSettings` と `read_settings`・`write_settings` の公開 API は変わらない。

## 決定

- vox-core の `settings.json` の読み書きに serde 1.0.230 (`derive` feature) と serde_json 1.0.157 を使う。 `Cargo.toml` の版の指定はそれぞれ `1.0.230` と `1.0.157` とし、`Cargo.lock` が固定する。
- `deny.toml` の `allow` に加えるライセンスはない。

## 追記: vox-io のプロジェクトの形式 (project.json と history.bin) にも使う

- 日付: 2026-12-10
- 対象クレートは変わらない (serde、serde_json)。 新しい依存クレートは加えない。
- `vox-io` の `project.rs` と `project_format.rs` が、プロジェクトの `project.json` と `history.bin` の JSON の読み書きに serde 1.0.230 (`derive` feature) と serde_json 1.0.157 を使う。 書く側は `#[derive(Serialize)]` の構造体 (フィールドの宣言順がキーの順)、読む側は `Value` を明示的に検査する (上の `### Windows 対応状況と Rust との互換性` と同じ理由)。
- `vox-io` では serde_json の `float_roundtrip` feature を有効にする (`serde_json-1.0.157\Cargo.toml` の `float_roundtrip = []`、`src\de.rs` の `#[cfg(feature = "float_roundtrip")]`)。 feature を外すと、小数の文字列から 64 bit 浮動小数点数への変換が最後の 1 ビットを外すことがあり (`0.9999999999999999` を読むと `1.0` になることを、`vox-io` のテスト `roundtrip_restores_every_64_bit_float_bit_for_bit` で確かめた)、feature doc の「音量・パンと表示設定の 64 bit 浮動小数点数は、保存して読み込むとビット単位で同じ値に戻る」を満たせない。 書き込みは feature の有無にかかわらず最短の表記で、feature を有効にした読み込みで元の値に戻る。 Cargo の feature は同じビルドの中で統合されるため、`vox-core` の設定ファイルの読み込みにも効く (読み込みが少し遅くなるだけで、読んだ値は正しくなる方向にしか変わらない)。

## 追記: 読む側も同じ型定義へ変換する (f014)

- 日付: 2026-12-11
- 対象クレートは変わらない (serde、serde_json)。 新しい依存クレートは加えない。 上の追記 (vox-io のプロジェクトの形式) の「読む側は `Value` を明示的に検査する」を改める。 既存の記述は消さない。
- `vox-io` の `project_format.rs` は、`project.json` と `history.bin` の JSON の形を、`Serialize` と `Deserialize` の両方を持つ所有する型の 1 組で表す。 書く側と読む側はこの型を使い、形を 2 回書かない。 読む側は、バイト列を `serde_json::Value` として読み → 版を確かめ → 移行関数を `Value` に適用し → `&Value` を `Deserializer` として型へ変換し (読む前に `Value` を複製しない。 `serde_json-1.0.157\src\value\de.rs` の 817 行) → モデルへの変換で値の範囲を確かめて範囲の端にする、の順で行う。 `Value` を手で検査する部品 (`field`、`string_field`、`i64_field` など) はなくした。
- `Value` を経由する理由は 2 つある。 (1) 移行関数 (`Migrations`) が `Value` に対して働く。 (2) 同じキーが 2 回現れる JSON を、バイト列から型へ直接読むと `duplicate field` で失敗する。 `Value` にするときは `Map::insert` で順に入れるため後の値が残り、今の「後の値を使う」扱いを保てる (`serde_json-1.0.157\src\value\de.rs` の 121-148 行)。
- 欠けたキーを今と同じく不正にするため、`Option` と `#[serde(default)]` を使わない。 `serde_derive` は、既定値の指定がないフィールドが欠けたとき `serde::__private::de::missing_field` に任せ、これは `Option<T>` のときだけ `None` にして、`String`・`i64`・`f64`・`bool`・`Vec`・`BTreeMap` ではエラーにする (`serde-1.0.230\src\private\de.rs` の 24-62 行、`serde_derive-1.0.230\src\de.rs` の `expr_is_missing`、765-805 行)。 未知のキーを無視する今の扱いを保つため、`#[serde(deny_unknown_fields)]` も使わない。
- 整数は、今の `as_i64`・`as_u64` と同じ受け付け方になるよう、型で決める。 `id`、`next_track_id`、`fade_in`、`fade_out`、`offset` は `i64`、`sample_rate`、`channels`、`frames`、`current` は `u64`。 `Value` の数は `visit_u64`・`visit_i64`・`visit_f64` のどれかで渡され (`serde_json-1.0.157\src\number.rs` の 549-551 行)、整数の型は小数の形 (`1.0`、`1e2`) を受け付けず、範囲を超える整数も受け付けない。 `f64` の型は整数の形も受け付ける (`serde_core-1.0.230\src\de\impls.rs` の 458-463 行。 `visit_i64`・`visit_u64` も受ける)。 書く側は、モデルの値を `i64::try_from` で変換し、収まらない値 (識別子、次の識別子、フェードの長さ) は書かずに保存の失敗にする。 書き出すバイト列は変わらない (ゴールデンのテストで確かめた)。
- derive した構造体は、`Value` の配列 (値を位置で並べたもの) からも読めてしまう (`serde_json-1.0.157\src\value\de.rs` の `deserialize_struct`、所有の `Value` では 482-496 行、実装が使う `&Value` では 1009-1022 行が `Value::Array` を `visit_array` に渡す)。 今の読み込みはオブジェクト以外を拒むため、各階層で「JSON のオブジェクトだけ」を受け付ける。 `Deserializer::deserialize_map` を呼ぶ `Object<T>` の型を置き (`Value::deserialize_map` はオブジェクト以外を拒む。 所有の `Value` では同 472-480 行、`&Value` では同 999-1007 行)、`serde::de::value::MapAccessDeserializer` (`serde_core-1.0.230\src\de\value.rs`) で `T` を読む。 構造体のフィールドには `#[serde(deserialize_with = ...)]` でこの型を使う。 `deserialize_with` を付けたフィールドは、欠けたキーが `missing_field` のエラーになる。
- `history.bin` の `tracks` は、キーから `Value` への対応 (`HistoryJson<Value>`) として読み、`versions[].tracks` が参照する項目だけを `TrackJson` に変換する。 どの版も参照しない項目は、今と同じく検査しない。 書く側は同じ型を `HistoryJson<TrackJson>` として使う。 これが「形を 2 回書かない」の唯一の例外である。
- `session.json` (自動保存) は揃えない。 読む側が `project_path` に null を許し、型にすると `Option` が要るため。
