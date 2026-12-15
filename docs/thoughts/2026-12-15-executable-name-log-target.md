# 実行ファイル名の変更で、vox-app のログの target を保つ方法

- 日付: 2026-12-15
- 対象: f077 (実行ファイル名を `utattemix.exe` にする) のログの扱い
- 背景: bin のターゲット名を `utattemix` にすると、bin のクレート名が変わり、tracing の既定の target が `vox_app::...` から `utattemix::...` に変わる。 vox-core の購読者は `vox_core` と `vox_app` に絞っているため (`crates/vox-core/src/logging.rs`)、そのままでは vox-app のログがファイルに書かれなくなる
- 選択肢:
  1. vox-core の `Targets` に `utattemix` を INFO 以上で加える (`vox_app` も残す)
  2. vox-app の各ログに `target: "vox_app::..."` を明示する
- 選んだもの: 1
- 理由:
  - 絞り込みの設定が vox-core の 1 か所に集まり、vox-app のログ呼び出しを増やすたびに `target:` を書き忘れる事故がない
  - 既存の vox-core のテストは `target: "vox_app::startup"` で絞り込みを確かめており、`vox_app` を残せば期待値を変えずに通る
  - 2 は、各ログの呼び出しに手を入れる範囲が広く、新しいログを足すたびに同じ書き方を守る必要がある
