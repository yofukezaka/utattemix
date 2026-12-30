# 配布物の検査を DLL に広げたときの判断 (Issue #512)

- 日付: 2026-12-30
- 対象: `scripts/check-package.ps1` の許す DLL の一覧、`scripts/test-package.ps1` の C4

## 1. Windows 10 の 1507 にあると文書から推定できない API セットの扱い

`onnxruntime.dll` が読み込む 40 個のうち、次の 4 つは、Microsoft の文書で 1507 にあることを推定できなかった。

| DLL | 文書に載る最初の版 |
| --- | --- |
| `api-ms-win-core-file-l1-2-2.dll` | 10.0.10586 |
| `api-ms-win-core-libraryloader-l1-2-1.dll` | 10.0.10586 |
| `api-ms-win-core-heap-l2-1-0.dll` | 10.0.14393 |
| `api-ms-win-core-kernel32-legacy-l1-1-6.dll` | 版の記載なし (Windows SDK の一覧に名前だけがある) |

選択肢。

- A: 一覧に足し、分かる最初の版と、確かめていないことを行に書いて、ユーザーに伝える
- B: 足さずに検査を落とし、DLL の作り方 (リンクするライブラリ) を変える

A を選んだ。 依頼が、1507 より後の版のものは版を書いて報告すると定めている。 実物は Windows 10 の 10.0.19045 と Windows 11 で動いた (ADR 0058)。 どの版までを対象にするかは、このタスクの範囲では決めない。

追記 (2026-12-31): 分離できるのは Windows 11 と Windows 10 の 22H2 (10.0.19045) だけとする方針になった。 それより古い Windows では分離を動かさないので、この 4 つが 1507 にあると言えないことは影響しない。 判定と画面は #468 が作る ([ADR 0064](../adr/0064-separator-package.md) の `### 古い Windows 10`)。

## 2. dev ビルドだけが読み込む `userenv.dll`

`test-package.ps1 -WithBuild` の C4 で、dev の `utattemix.exe` が `userenv.dll` (`GetUserProfileDirectoryW`) を読み込み、「黒い窓」のほかに「追加の部品」でも落ちた。 配布のビルドは読み込まない。

選択肢。

- A: C4 の期待値に、`utattemix.exe` の `userenv.dll` を literal で書く
- B: `userenv.dll` を許す一覧に足す
- C: C4 のビルドに `/OPT:REF` を足して、読み込みを消す

`userenv.dll` の読み込みは、このブランチが `crates/vox-app/src` と `Cargo.lock` を変えていないことから、もとからのものと判断した。 main そのものをビルドして確かめてはいない。

A を選んだ。 B は、ADR 0052 の「一覧は、今の実行ファイルが読み込む DLL だけを並べる」に反し、配布物の検査がゆるむ。 C は、試しても読み込みが消えなかった。

## 3. 許す DLL の一覧の分け方

最初は、`onnxruntime.dll` の API セットをすべて共通の一覧に足し、同じ ZIP の DLL も許していた。 レビューで、`utattemix.exe` や `vox-separator.exe` が `heap-l2-1-0` などを読み込んでも合格することが分かり、分け直した。

- 共通の一覧には、2 つの実行ファイルが実際に読み込むものだけを置く。 `d3d12.dll` は `vox-separator.exe` が読み込むので共通に置く
- DLL だけが読み込むものは、`onnxruntime.dll` 用と `dxcompiler.dll` 用の一覧に分け、その DLL にだけ許す。 実行ファイルと DLL の両方が読み込むもの (`kernel32.dll` など) は、共通の一覧にだけ置く
- ファイルごとに一覧を丸ごと持つ形は選ばなかった。 同じ DLL の出典を何度も書くことになる
- 同じ ZIP の DLL は許さない。 どのファイルも、読み込みの表では読み込んでいない
- main の取り込みで、モデルのダウンロード (#467) が `winhttp.dll` を共通の一覧に足した。 `utattemix.exe` 用の一覧に移した。 共通のままだと、`vox-separator.exe` と 2 つの DLL が通信の DLL を読み込んでも合格し、ADR 0058 が認めていない `onnxruntime.dll` の通信を見逃す。 共通の一覧の「実行ファイルが読み込むもの」という決め方は、通信の DLL には使わない
