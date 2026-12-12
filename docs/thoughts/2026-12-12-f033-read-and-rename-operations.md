# f033: 確かめの読み取りの操作と、リネームの契約

- 日付: 2026-12-12
- 対象: f033 (#82) の実装計画 ([docs/superpowers/plans/2026-12-12-analysis-file-rewrite.md](../superpowers/plans/2026-12-12-analysis-file-rewrite.md))

## 1. 保存での確かめの読み取り

- 選択肢
  - (A) 既存の `FileOps::open_read` で開いて全バイトを読む
  - (B) `FileOps` に確かめ専用の `read_all` を足す (既定は `std::fs::read`)
- 選んだもの: (B)
- 理由: vox-core と vox-app のテストの `ScriptFs` は、`open_read` を `Op::OpenRead` として操作の記録に入れる。 (A) では、保存のたびに記録が増え、既存のテストの期待値が変わる (B9 に反する)。 (B) の既定の実装を上書きする偽のファイル操作はないため、記録は増えない。 読み取りの失敗は、vox-io の `FaultyFs` の `read_all` の上書きで差し込む
- 自動保存は、既存の `AutosaveFs::read_file` を使う。 これを上書きする偽のファイル操作はなく、記録にも入らないため、操作を足さない

## 2. 既存のファイルの置き換え

- 選択肢
  - (A) `FileOps::rename` の契約 (「`to` があれば置き換えずに失敗してよい」) を「`to` にファイルがあれば置き換える」に改める
  - (B) 置き換え専用の操作を足す
- 選んだもの: (A)
- 理由: 本番の実装 (`std::fs::rename`) は、Windows で既存のファイルを置き換える (`MoveFileExW` の `MOVEFILE_REPLACE_EXISTING`)。 偽のファイル操作もすべて `std::fs::rename` に委ねている。 操作を足すと、置き換えと新規の 2 つの経路ができるが、振る舞いは変わらない。 契約の文と実装を合わせ、置き換えをテストで確かめる

## 3. 確かめの関数の置き場所

- 選択肢
  - (A) 保存 (`project.rs`) と自動保存 (`autosave_files.rs`) にそれぞれ書く
  - (B) `analysis_file.rs` に 1 つ置き、読み取りをクロージャで受けて共有する
- 選んだもの: (B)
- 理由: 2 つのファイル操作の口 (`FileOps`・`AutosaveFs`) は別の型だが、判定の規則 (一致・不一致・読めない) は同じである。 規則が分かれて食い違うのを避ける
