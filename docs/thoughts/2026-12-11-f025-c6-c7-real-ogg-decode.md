# f025 の C6・C7 を実際の Ogg のデコードで確かめる手段

- 日付: 2026-12-11
- 対象: Issue #52 (f025) の Task 2。 検証項目 C6 (走査の間の割合が 0 で、デコードの段階の割合が減らない) と C7 (`check_cancel` を実装しない受け手で、キャンセルせずに今と同じ結果)

## 課題

実装計画は、C6・C7 を通常の `cargo test` で確かめ、C7 は形式とサンプル数を literal で書くとした。 しかし、テストの中で組み立てられる合成の Ogg は Ogg FLAC で、symphonia は Ogg FLAC をデコードできない (`flac_ogg_tests.rs` で `Unsupported`)。 合成の Ogg では、走査の後にデコードが成功する入力を作れない。

## 選択肢

1. 通常の `cargo test` では、合成の入力とテスト用のデコーダーで確かめられる部分 (C6 は `CacheSink` の通知の割合、C7 は合成の Ogg の結果が今と同じ `Unsupported`) を確かめ、実際の Ogg Vorbis での走査からデコードへの移り変わりは、ffmpeg で作った入力を使う `#[ignore]` のテストで確かめる
2. Ogg Vorbis のファイルをリポジトリに追加して通常の `cargo test` で確かめる
3. Ogg Vorbis のエンコーダーを依存に足して、テストの中で作る

## 選んだもの

1 を選ぶ。

- 2 は `docs/test-audio.md` の方針 (コードで生成する合成信号を第一とする) と feature doc の「リポジトリに音声ファイルを追加しない」に反する
- 3 は依存の追加で、ADR とライセンスの確認が要り、この Issue の範囲を超える
- C1〜C3 の読み込みのテストは、実際の走査で、走査の間の割合が 0 であることを通常の `cargo test` で確かめている。 1 で通常の `cargo test` から外れるのは、実際の Ogg Vorbis のデコードへの移り変わりだけである
- 誤りだった場合の代償は、ffmpeg のない CI で C6・C7 の実際のデコードの部分の退行を見逃しうることで、手元で `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` を実行すれば確かめられる
