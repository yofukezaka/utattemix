# Microsoft の C ランタイムを実行ファイルに入れて配るときの条件

- 日付: 2026-12-22
- 対象: f151 (#281)、f153 (#283)、f155 (#285)
- きっかけ: f153 の実装で、静的に入れる C ランタイムに配布の条件が付いていると分かり、設計ステージに戻った

法的な助言ではない。 条文と前例を読んだ、このプロジェクトの判断の記録である。

## 確かめた条件

| 出典 | 配布する人への条件 |
| --- | --- |
| Windows SDK 10.0.26100.0 の `sdk_license.rtf` の `Distributable Code` (`libucrt.lib`) | 主要な機能を加える。 `.lib` はリンクした結果だけを配る。 配る人と使う人に、同じ程度に守る条件への同意を求める。 自分の著作権の表示をプログラムに出す。 Microsoft を請求から守り、補償する |
| [Visual Studio 2022](https://visualstudio.microsoft.com/license-terms/vs2022-ga-community/) の Community | 主要な機能を加える。 同意を求める。 著作権の表示と補償の条件はない |
| Visual Studio 2022 の Enterprise / Professional、[2026](https://visualstudio.microsoft.com/license-terms/vs2026-ga-community/) の Community と Enterprise / Professional | 上に、補償が加わる (請求が Distributable Code だけによる場合を除く) |

- 禁止されること: Microsoft の表示を変える、商標を名前に使う・公認と思わせる、Windows 以外で動かすために配る、悪意のある・人をだます・違法なプログラムに入れる (SDK)。 ソースの公開や改変の許可を条件とするライセンスの対象にする (SDK と Visual Studio)
- [Windows SDK の配布できるものの一覧](https://learn.microsoft.com/en-us/legal/windows-sdk/redist) は、`Lib\<版>\ucrt\x64` の `.lib` を挙げている。 `libucrt.lib` と `ucrt.lib` は、どちらもこのフォルダにある
- [Visual Studio の一覧](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution) に、`libcmt.lib` と `libvcruntime.lib` の名前はない。 [C ランタイムの文書](https://learn.microsoft.com/en-us/cpp/c-runtime-library/crt-library-features) は、静的に入れることを選択肢として説明し、デバッグ版だけを「Not redistributable」としている
- 同じ文書によると、動的リンクでも、起動のためのコード (`msvcrt.lib`) は必ず静的に入る
- 2026-12-22 の `windows-latest` は、Visual Studio Enterprise 2026 と Windows SDK を持つ Windows Server 2025 である ([一覧](https://github.com/actions/runner-images))

## 判断 1: C ランタイムの入れ方

- 選択肢:
  1. 今の設計どおり、すべて静的に入れる
  2. 動的リンクに戻す
  3. `vcruntime` だけを静的に入れ、UCRT は Windows のものを使う
- 選んだもの: 1
- 理由: 2 と 3 でも Microsoft のコードは残り、条件がなくなるとは言えない。 2 は「追加の部品が要らない」という要件とも両立しない。 3 は要件とは両立しそうだが、リンカーの設定が増え、確かめ直しも要る

## 判断 2: 条件の示し方

- 選択肢:
  1. 何も書かない
  2. ライセンスの一覧に、部品の条件と、MIT の対象外であることを書く
  3. 2 に加えて、起動のときに同意のボタンを出す
  4. 使う人にも Microsoft への補償を求める
- 選んだもの: 2
- 理由: [Python の Windows 版](https://raw.githubusercontent.com/python/cpython/main/PC/crtlicense.txt)、[NVDA](https://github.com/nvaccess/nvda/blob/master/copying.txt)、[Bridge](https://github.com/ComplyEaze/bridge/blob/main/NOTICE) が近い書き方をしている。 3 は手順が増え、前例も見つからなかった。 4 は [AESify](https://github.com/digidigital/AESify/blob/main/About.md) の例があるが、条文は使う人に補償させるよう明記しておらず、使う人の負担が重い
- 残る不確かさ: 「同意を求める」が文書だけで足りるかは、条文に明記がない

## 判断 3: 免責と補償

- Microsoft への補償は、公開する人と Microsoft の間の約束である。 使う人に向けた免責を書いても消えない。 補償を免れると書いている例は、読んだ範囲で見つからなかった
- 公開する人が補償を負うことを、ユーザーが了承した。 ADR 0052 に書き、使う人には求めない
- 使う人に向けては、MIT ライセンスにすでにある免責を、最初に読む説明に日本語でも書く。 Microsoft が作成・公認・サポートをしていないことは、ライセンスの一覧に書く

## 誤りだった場合

- Microsoft の条文か、使う Visual Studio・Windows SDK の版が変わって条件が増えたときは、一覧の文と ADR 0052 を見直す
- 専門家から、同意のボタンが要る、または静的に入れて配れないと言われたときは、公開を止めて設計ステージに戻す

## 反映しなかったレビューの軽い指摘

- **5 つ目の禁止事項 (ソースの公開や改変の許可を条件とするライセンスの対象にすること) を、一覧の文に名指しで足す**: 足さない。 ユーザーが承認した文は 4 つで、残りは「このほかは、Microsoft の定める条件に従います」で受けている。 条文が禁じるのは Microsoft のソースコードについてで、このアプリはそれを配らない。 当たらない理由は ADR 0052 に書く
- **条項を確かめた版と、GitHub で使われる版が違うときの扱いを、f153 に足す**: 足さない。 2026-12-22 の時点で、どちらの Windows SDK も 10.0.26100.0 で一致している。 ADR 0052 には両方の版を書くので、違えば気づける。 公開の前には、f157 の手順書で改めて比べる

## 後から反映した指摘

- **公開の手順書 (f157) に、条項と版の変化を確かめる段を足す**: 最初は、承認された変更の範囲の外なので見送った。 同じ日にユーザーが承認したので反映した。 試しの ZIP を GitHub で作った後に、実装者 (AI) が確かめ、結果を公開の準備の Issue に記録する。 比べる元として、ADR 0052 に確かめた版と日付を残す
- **タグの実行の環境も、試しの実行と比べる (f157)**: 配る ZIP はタグの push で改めてビルドされ、その間に GitHub の環境が変わりうるので反映した
