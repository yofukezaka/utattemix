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

## ソースの中の許諾文の調べ方

[ADR 0051](../adr/0051-license-notices.md) の `### ソースのファイルの中の許諾文` の基準を、`onnxruntime.dll` の全部品に当てた。 調べた日は 2026-12-30 である。

- 対象のファイル: 確認用のビルドの `build.ninja` から `onnxruntime.dll` のリンクの入力をたどり、オブジェクトごとのソースと、`.ninja_deps` にある読んだヘッダーを集めた (どちらも読むだけで、ninja は実行していない)。 MASM の `include` するファイルは、ソースから追って足した。 ソース 1647、ヘッダー 2689、MASM の include 17 の、計 4353 ファイルである
- 対象の外: Visual Studio と Windows SDK のヘッダー (`.ninja_deps` に入らない) と、システムの import ライブラリ
- 許諾の語: 許諾文の書き出し (`Permission is hereby granted`、`Permission to use, copy, modify`、`Redistribution and use in source and binary forms`、`provided 'as-is'`、`Permission is granted`)、ライセンスの名前 (MIT、BSD、ISC、Apache、MPL、GPL と LGPL、Boost、public domain、`licensed under` など)、`SPDX-FileCopyrightText`、`SPDX-License-Identifier`
- 著作権の行: `Copyright`、`(c)`、`©`
- 由来の語: `derived from`、`ported from`、`taken from`、`adapted from`、`copied from`、`borrowed from`、`based on`、`originally`、`courtesy of`、`credit`。 ONNX Runtime のソースは、`ThirdPartyNotices.txt` に節がある名前 (XNNPACK、dlfcn、Pillow、g3log、scikit、Caffe、PyTorch、Torch、LLVM など) でも探した

部品ごとのファイルの数 (左) と、許諾の語のいずれかがあったファイルの数 (右)。

| 部品 | ファイル | 語のあるファイル |
| --- | --- | --- |
| ONNX Runtime | 1776 | 1742 |
| Tint | 809 | 809 |
| Dawn (生成したもの 26 を含む) | 483 | 469 |
| Abseil | 414 | 413 |
| Eigen | 365 | 339 |
| ONNX (生成したもの 6 を含む) | 162 | 156 |
| ONNX Runtime のビルドで生成したシェーダーなど | 83 | 76 |
| protobuf (生成したもの 1 を含む) | 77 | 75 |
| nlohmann/json | 45 | 45 |
| RE2 | 39 | 36 |
| FlatBuffers | 28 | 27 |
| Boost.Mp11 | 27 | 27 |
| cpuinfo | 22 | 1 |
| WIL | 11 | 11 |
| GSL | 10 | 10 |
| RenderDoc のヘッダー | 1 | 1 |
| SafeInt | 1 | 1 |

## 載せたもの

| 部品 | ソース | 載せた文 | 置き方 |
| --- | --- | --- | --- |
| RE2 | `util/rune.cc`、`util/utf.h` | Lucent Technologies の表示と許諾文 | RE2 の文に足す |
| Dawn | `webgpu.h` (生成) | `"WebGPU native" developers` の BSD-3-Clause の全文 | Dawn の文に足す |
| Dawn | `src/dawn/common/LinkedList.h` | The Chromium Authors の表示 | 同上 (全文は Dawn の BSD-3-Clause) |
| nlohmann/json | `to_chars.hpp`、`serializer.hpp`、`hedley.hpp`、`cpp_future.hpp` | Florian Loitsch、Björn Hoehrmann、Evan Nemerson、The Abseil Authors の表示 | json の文に足す |
| Abseil | `absl/time/internal/cctz` | Google Inc. の表示 | Abseil の文に足す |
| ONNX Runtime | TensorFlow と Facebook の表示を持つファイル | 表示と Apache-2.0 の冒頭の文 | ONNX Runtime の文に足す (全文は一覧にある) |
| ONNX Runtime | MIT で、Arm、Oracle、Intel、NVIDIA、AMD、Huawei、NXP の表示を持つファイル | 著作権の行 | 同上 (全文は ONNX Runtime の MIT) |
| ONNX Runtime | `Barrier.h`、`EigenNonBlockingThreadPool.h` (MPL-2.0) | 著作権の行とソースの URL | 別の行にし、本文を Eigen の MPL-2.0 の全文と同じにして 1 つにまとめる |
| ONNX Runtime | `ThirdPartyNotices.txt` の 5 つの節 (下の節) | PyTorch と Caffe2、Caffe、scikit-learn、dlfcn-win32、Pillow | ONNX Runtime の文に足す |
| Eigen | `AlignedBox.h`、`MKL_support.h` | BSD-3-Clause の表示と全文 | 別の行「Eigen のソースの中の表示」 |
| Eigen | `Half.h` | Fabian Giesen の表示と文 (`onnxruntime_float16.h` の同じ表示はここでまとめる) | 同上 |
| Eigen | `SparseColEtree.h` と `SparseLU/`、`Eigen_Colamd.h`、`InverseSize4.h` | Xerox、University of Florida、Intel の許諾文 | 同上 |
| Eigen | `BFloat16.h` | TensorFlow の表示と Apache-2.0 の冒頭の文 | 同上 (全文は一覧にある) |
| Eigen | `BesselFunctionsImpl.h`、`SpecialFunctionsImpl.h` | Cephes (Stephen L. Moshier) の表示と許可 | 同上 |
| Eigen | `Amd.h`、`SimplicialCholesky_impl.h` | Timothy A. Davis の表示と、MPL-2.0 で配るという注記 | 同上 (全文は Eigen の MPL-2.0) |
| Eigen | `IncompleteLUT.h` | NOTE の全体 (SPARSKIT と University of Minnesota の著作権の行、GNU LGPL の語、原作者 Yousef Saad が MPL-2.0 への変更を許した文、URL) | 同上。 第三者の著作権の行と MPL-2.0 で配る許可があり、`Amd.h` などと同じ形なので載せる。 LGPL は元のライセンスの記述で、受け取るのは MPL-2.0 である |

文は、確認用のビルドのソースから抜き出し、コメントの記号を外した。 使ったソースは、固定した版の上流のファイルと、改行をそろえて一致することを確かめた。

## 文の置き方と一覧の行

- 部品の中の第三者の表示は、その部品の文の本文に足す。 同じ `対象:` の文を 2 つ置くと、一覧に同じ行が 2 つ出るためである
- Eigen の第三者の表示だけは、別の行にする。 Eigen の文の本文を MPL-2.0 の全文のままにすると、ONNX Runtime の MPL-2.0 のファイルと 1 つにまとまり、全文が 1 か所で済むためである
- 行のライセンスは、「Eigen のソースの中の表示」では BSD-3-Clause とする。 本文の BSD でない許諾文は識別子がないので、行には出さない

## 独自の文の判断

どれも [技術スタック](../tech-stack.md) の `## ライセンス` の表の例にない文である。 ADR 0051 の W3C-20150513 と SunPro の扱いに合わせ、本文を読んで、表示を残せば利用、複製、変更、配布を認める文であることを確かめ、MIT で配るアプリに入れられると判断した。 条件の表示は、一覧に文の全体を載せて満たす。

| 文 | 認めること | 条件 |
| --- | --- | --- |
| Lucent (RE2) | 目的を問わない利用、複製、変更、配布。 料金なし | この注記の全体を、写しと変更したものと、その説明の文書に含める |
| Xerox (SuperLU) | 利用と複製、変更と変更したものの配布 | 上の表示を残す。 変更したときはそう書く |
| University of Florida (COLAMD) | 利用、複製、変更、配布 | 著作権の表示、この文、入手先を、写しに残し、使う人が読めるようにする |
| Intel (`InverseSize4.h`) | 目的を問わない利用、複製、配布、派生物の作成。 料金なし | 著作権の表示とこの文を、写しに含める |
| Fabian Giesen (`Half.h`) | 再配布と利用 (変更の有無を問わない) | 条件はない |
| HPND (Pillow) | 目的を問わない利用、複製、変更、配布。 料金なし | 著作権の表示とこの文を、写しと説明の文書に含める。 作者の名前を宣伝に使わない |

Cephes (Stephen L. Moshier) は、上の表の文と違い、利用や配布の条件を定めた許諾文ではない。 作者の許可で Eigen に取り込まれ、Eigen の MPL-2.0 で受け取る。 一覧には、Eigen のソースの表示を残す。

- 許可の文 (Release 2.8 の表示に続く、作者とのメール) は、`BesselFunctionsImpl.h` と `SpecialFunctionsImpl.h` の冒頭に同じものがある。 一覧には `BesselFunctionsImpl.h` の表示として 1 回だけ載せる
- `SpecialFunctionsImpl.h` の表示として一覧に載せる Release 2.2 の注記には、許可の文自体がない

## ONNX Runtime の ThirdPartyNotices.txt

- 選択肢: (a) ファイルの全体を載せる、(b) 載せない、(c) DLL に入るコードに当たる節だけを載せる
- 選んだもの: (c)
- 全体を載せない理由: このファイルは、すべてのビルドの指定の第三者をまとめたもので、`onnxruntime.dll` に入らないもの (学習用の Open MPI、CUDA 用の cutlass、OpenSSL、Android、React Native など) を含む。 載せると、DLL の中身を取り違える。 部品は、リンクとヘッダーから調べた [ADR 0058](../adr/0058-onnxruntime-webgpu.md) の表による
- 節を載せる理由: ADR 0051 は、由来の記述だけのものは載せないが、上流のリポジトリに別の許諾文のファイルがあると分かっているものは載せる。 このファイルがそれに当たる
- 載せた節: コンパイルする x64 のコードに由来の記述があるもの。 PyTorch と Caffe2 (`softmax_shared.cc`、`math_cpu.cc`)、Caffe (`math_cpu.cc`)、scikit-learn (`murmur_hash3.cc`)、dlfcn-win32 (`windows/env.cc`)、Pillow (`upsamplebase.h`)

## 載せなかったもの

| もの | 場所 | 理由 |
| --- | --- | --- |
| `qdwconv_kernelsize.cpp` の Facebook と Google の BSD-3-Clause | ONNX Runtime の MLAS | 48〜620 行の `#if defined(MLAS_TARGET_ARM64)` の中にすべてのコードがあり、外は `#include` と `extern "C"` だけで、x64 の DLL に入らない |
| XNNPACK の節 | `activate_fp16.cpp`、`quantize.cpp`、`compute.cpp` | `activate_fp16.cpp` の移植は `MLAS_TARGET_ARM64` の中、`quantize.cpp` の記述は `MLAS_SSE2_INTRINSICS` でないときの `#else` の中にある。 `compute.cpp` は参照したという記述である |
| LLVM | `inlined_containers_fwd.h` | SPDX が `Apache-2.0 WITH LLVM-exception` で、例外が、オブジェクトの形で配るときの表示の条件を外す。 著作権の行もない |
| g3log の節 | `logging/capture.cc` | Unlicense で、条件がない |
| huggingface/transformers の節 | `beam_search_scorer.h` | 節は Apache-2.0 の全文だけで著作権の行がなく、全文は一覧にある |
| MurmurHash3 | `murmurhash3.cc`、`murmur_hash3.cc` | 公開ドメインで、条件がない |
| `Used under MIT license` (Fekir の blog の着想) | `span_utils.h` | 着想の記述で、著作権の行がない |
| 由来の記述だけ (`ThirdPartyNotices.txt` に節がないもの) | gsl-lite、MSVC STL、ggml、TensorFlow の操作の着想、Torch の影響、JAMA、netlib、LAPACK、Hacker's Delight、ブログの並べ替え、cppfront (GSL)、llvm::ArrayRef (ONNX)、Murmur3 と Intel の論文 (Abseil) | 著作権の行がない |
| `tzfile.h` | Abseil の cctz | 公開ドメインの記述で、条件がない |
| Eigen の寄与者の著作権の行 (Julien Pommier、NVIDIA、Arm、Intel、Dmitry Vyukov など) | Eigen の MPL-2.0 のファイル | Eigen 自身の著作者の行で、別の由来の表示として扱わない。 MPL-2.0 はソースの入手先を知らせることを求め、一覧に URL がある |
| 部品自身の著作者の行 | 各部品 | 部品の文で扱う |

## dxcompiler.dll のソース

`dxcompiler.dll` は Microsoft が配るもので、こちらでコンパイルしていないので、ソースの中の許諾文は調べていない。 ADR 0058 が決めた文書の文を載せる。
