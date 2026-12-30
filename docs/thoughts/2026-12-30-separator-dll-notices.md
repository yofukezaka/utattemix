# 配る DLL の許諾文の集め方で迷った扱い

- 日付: 2026-12-30
- 対象: Issue #512 の `licenses/dll-*.txt` と `scripts/update-license-notices.ps1`。 部品と区分の正本は [ADR 0058](../adr/0058-onnxruntime-webgpu.md) の `## 配る DLL の再配布`

法的な助言ではない。 このプロジェクトの判断の記録である。

## DXC の LICENSE.TXT の第三者の部分

- 選択肢: (a) 第三者の部分を末尾まで載せる、(b) `THE FOLLOWING LICENSES ARE FOR BUILD AND TEST DEPENDENCIES ONLY.` の前までを載せる
- 選んだもの: (b)。 その行より後は、ファイル自身がビルドとテストだけに使う依存だと書いていて、DLL に入らない。 GPL-2.0 の全文もそこに含まれ、載せると DLL が GPL の部品を持つように読める。 省いたことは、文の注記に書く

## 部品の持つ第三者の表示のファイル

- WIL の `ThirdPartyNotices.txt` は載せる。 ビルドが読んだ `wistd_*.h` は libc++ の写しで、このファイルがその表示である
- ONNX の `NOTICE` は載せる。 Apache-2.0 の 4(d) と、[ADR 0051](../adr/0051-license-notices.md) のクレートの `NOTICE` の扱いに合わせる
- GSL の `ThirdPartyNotices.txt` は載せない。 挙げているのは Google Test だけで、DLL に入らない

## RenderDoc の API のヘッダーの文

- 選択肢: (a) Dawn の `third_party/renderdoc/LICENSE.md` (RenderDoc 全体の文)、(b) `renderdoc_app.h` の冒頭の注記
- 選んだもの: (b)。 DLL に入るのはこのヘッダーだけである。 コメントの記号は外す (ソースの中の文をクレートで扱うときと同じ)

## 部品の版の書き方

- コミットで固定した部品 (cpuinfo、Eigen、SPIRV-Tools、SPIRV-Headers、DirectX-Headers) の版は、commit の先頭の 7 文字にする
- DXC の部品の版は、上流のタグの 1.8.2502 にする。 DLL の版は、NuGet の 1.8.2502.8 である

## 一覧の行のライセンス

- 選択肢: (a) 文の中に出るすべてのライセンスを `AND` で並べる、(b) ADR 0058 の区分の表の、部品の本体のライセンスだけを書く
- 選んだもの: (b)。 部品の中の第三者の表示は、文の本体で読める。 区分の判断は ADR 0058 が持つ

## 一覧の行の並び

- DLL の行は、フォントの行の後で、標準ライブラリの行の前に置く。 順は、`packaging/separator-dlls.json` の DLL の順、その中は `licenses/` のファイルの名前の順とする
