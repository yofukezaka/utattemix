# onnxruntime.dll を作るスクリプトの書き方

- 日付: 2026-12-30
- 対象: Issue #512 の `packaging/onnxruntime/build.ps1`

## CMake と Ninja の取り方

- 選択肢
  - GitHub の実行環境に入っているもの (CMake 3.31.6、Ninja 1.13.2) を使い、版だけを確かめる
  - 作業フォルダの Python の仮想環境に、版を固定して pip で入れる
- 選んだもの: 仮想環境に入れる (`cmake==3.31.10`、`ninja==1.13.2`)
- 理由: ADR 0058 の確認で通った組み合わせと同じになる。 実行環境の更新で版が変わらない。 手元 (Enterprise がない PC) でも同じ手順で動く

## フォルダの場所の探し方

- 選択肢
  - `scripts/check-package.ps1` の探す関数を、共通のファイルに移して使う
  - `build.ps1` に、同じ探し方を短く書く
- 選んだもの: `build.ps1` に書く。 探す 3 つの場所は、今までどおり `scripts/package-paths.ps1` を使う
- 理由: `check-package.ps1` は同じ Issue の別の作業で直すので、この作業では変えない

## vcvars64.bat の環境の取り込み方

- 選択肢
  - `chcp 65001` をしてから `set` の出力を UTF-8 で読む
  - コードページを変えずに `set` の出力を読む
- 選んだもの: コードページを変えない
- 理由: 日本語の Windows (ANSI が 932) で `chcp 65001` にすると、その後の CMake の構成が `CMakeFiles\rules.ninja` がないと言って失敗した。 コードページを 932 に戻すと通った。 CMake の中の原因は調べていない
