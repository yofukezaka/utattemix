# ボーカル分離モデルの調査 (Phase 4 の準備)

- 日付: 2026-12-22
- 対象: Phase 4 のボーカル分離 ([spec.md](../spec.md)、[tech-spec.md](../tech-spec.md) の `vox-separator`、[tech-stack.md](../tech-stack.md) の `## 学習済みモデルの扱い`)
- 範囲: 公開されている資料だけで、ライセンス、大きさ、処理時間、品質を調べた。 モデルはダウンロードしておらず、分離も試していない
- 位置づけ: 調査の記録と提案であり、決定ではない。 決めるのは Phase 4 の設計ステージ。 法律の専門家の確認は受けていない

## 結論

1. 重みのライセンスが MIT で、品質も高い候補は 2 つある。 Mel-Band RoFormer (Kimberley Jensen 版) と SCNet-large。 どちらも作者が、重みは MIT で再配布してよいと書いている
2. ただし、2 つとも学習に非商用の条件の音源 (MUSDB18 など) を使っている。 その条件が重みに及ぶかは決着していない。 MUSDB18 の管理側の 1 人は、及ぶと答えている
3. 学習に使った音源の権利まで問題がないと確かめられた公開モデルは、見つからなかった
4. 推奨は「アプリに同梱せず、使う人が分離を初めて使うときに、内容を示して入手してもらう」。 第一候補は Mel-Band RoFormer (Kimberley Jensen 版)

## 候補の比較

品質は、ボーカルの SDR (dB。 大きいほどよい) を、同じ測り方の表の中だけで比べる。 A は MSST の一覧の Multisong、B は npm の `@audio/neural-separate` の表の MUSDB18 の試聴版 50 曲。 A と B の値どうしは比べられない。

| モデル | 重みのライセンス | 学習に使った音源 | 大きさ | SDR (A) | SDR (B) | 判断 |
| --- | --- | --- | --- | --- | --- | --- |
| Mel-Band RoFormer (Kimberley Jensen 版) | MIT (作者が明言) | 約 1400 曲。 MUSDB18 と MoisesDB を含み、残りは非公開 | 913 MB。 16 ビット小数の ONNX で 464 MB | 10.98 | 12.08 | 第一候補 |
| SCNet-large (作者の配布) | MIT (作者が明言。 ONNX にしたものの再配布も可) | MUSDB | ONNX で 169 MB。 8 ビット整数を混ぜて 45 MB | 9.05 | 11.00 | 第二候補 (軽い) |
| SCNet (小さい版、作者の配布) | 同上 | MUSDB | ONNX で 43 MB。 同じく 13 MB | 8.27 | 9.88 | 控え |
| Spleeter 2stems (Deezer) | 論文は「コードと学習済みモデルを MIT で配布」。 README はコードだけに触れる。 確認を求める Issue に回答がない | Deezer の社内の音源 (非公開)。 MUSDB18 は使っていない | ONNX で 39 MB × 2 | 未確認 | 未確認 | 品質が古い世代で、11 kHz (別の版で 16 kHz) より上を分離しない |
| Open-Unmix umxhq | Zenodo の表示は MIT | MUSDB18-HQ | 36 MB (ボーカルだけ) | 未確認 | 6.75 | 品質が低い |
| Open-Unmix umxl | CC BY-NC-SA 4.0 | 追加の音源を含む | 未確認 | 未確認 | 未確認 | 使わない |
| Demucs / HTDemucs (Meta) | MIT の対象外。 作者が「科学的な目的に限って提供」と回答 | MUSDB18 と追加の音源 | 174 MB | 8.24 | 8.86 | 使わない |
| BS PolarFormer、BS RoFormer (viperx 版) など MSST の一覧のほかの重み | 重みごとに違い、明記のないものが多い | 重みごとに違う | 未確認 | 11.00、10.87 | 未確認 | 明記がない限り使わない |
| becruily、pcunwa、GaboxR67 の派生版 | 表示なし、または CC BY-NC 4.0 | 不明 | 未確認 | 未確認 | 未確認 | 使わない |

- Kimberley Jensen 版のライセンスは、2025-06-17 に GPL-3.0、2026-04-22 に MIT へ変わった。 MIT に変えたときに、作者は「自由に使い、どのようにでも再配布してよい」と書いている
- 大きさと SDR (B) は `@audio/neural-separate` 0.7.1 の表の値で、自分では測っていない。 Kimberley Jensen 版の 913 MB と 464 MB は、配布元のファイルの大きさで確かめた

## 学習に使った音源の条件

重みのライセンスと、学習に使った音源の条件は別の話である。

- MUSDB18-HQ は、Zenodo で「教育目的だけ。 権利者の明示の許可なく商用に使わない」とされ、一部の曲は CC BY-NC-SA である
- 「学習済みモデルで商用の推論をするときにも、データセットの制限が及ぶか」という問いに、sigsep のメンバーは 2026-10-21 に "yes, they are" と答えた
- 一方で、MSST の作者は、自分の重みを MIT で配りながら「学習に使った音源すべての著作権を持つわけではない。 商用への組み込みは自分の責任で」と書いている
- Kimberley Jensen 版について、学習データの条件が重みに及ぶかを尋ねる Issue が複数あるが、確かめた範囲では作者の回答がない

本アプリは無料だが、MIT で配るので、受け取った人は商用にも使える。 重みを同梱すると、この決着していない条件ごと、MIT のアプリの一部として配ることになる。

## 処理時間と必要な性能

どれもほかの人の測定で、本アプリが想定するパソコンでの値ではない。 4 分の曲の時間は、実時間比からの計算である。

| モデル | 環境 | 実時間比 (処理時間 ÷ 曲の長さ) | 4 分の曲 |
| --- | --- | --- | --- |
| Mel-Band RoFormer | RTX 4080、CUDA | 約 0.03 | 約 7 秒 |
| Mel-Band RoFormer | ノート PC の RTX 4070 | 約 0.33 | 約 80 秒 |
| Mel-Band RoFormer | CPU | 1.4 | 約 5 分半 |
| SCNet-large | CPU (混んだ状態) | 2.1 | 約 8 分半 |
| SCNet | CPU (混んだ状態) | 0.70 | 約 3 分 |
| Spleeter 2stems | CPU、1 スレッド | 0.079 | 約 19 秒 |

- Mel-Band RoFormer の CPU の測定は、機械が確かめられていない。 SCNet の測定は、ほかの仕事で混んだ機械のものなので、上限とみる。 ふつうの Windows のノート PC では、Mel-Band RoFormer がこれより遅くなることがありうる
- グラフィックスのメモリは、16 ビット小数で処理を最適化した版で約 3.1 GB、32 ビット小数の版で約 10.5 GB という報告がある (RTX 4080、CUDA)
- 入力は 44.1 kHz のステレオである。 48 kHz の曲は、分離の前後でサンプルレートを変換する必要がある
- DirectML での測定は見つからなかった

## 技術の前提で見直すこと

- tech-stack は GPU の第一候補を DirectML としているが、DirectML は保守だけの段階 (maintenance mode) に入った。 Microsoft は、Windows 11 24H2 以降では Windows ML を検討するよう案内している。 Phase 4 の設計で、DirectML のまま進めるか、Windows ML にするか、CPU だけで始めるかを決め直す
- `ort` は 2.0.0-rc.15 (2026-10-19) が最新で、正式版の 2.0.0 はまだない

## 配り方の選択肢

| 案 | 利点 | 欠点 |
| --- | --- | --- |
| A. アプリに同梱する | 入れたらすぐ使える | 学習データの条件が決着しないまま再配布する。 約 8 MB の ZIP が 400 MB を超える (SCNet-large なら約 50 MB から) |
| B. 同梱せず、分離を初めて使うときに、使う人の操作で入手する。 作者、ライセンス、学習データの注意、大きさを先に示す | 重みを自分たちのリリースに含めない。 使わない人の負担がない。 モデルを差し替えやすい | 初回に通信と 464 MB の空きが要る。 配布元が消えると入手できない |
| C. 分離は作らず、分離済みの音源を読み込んでもらう | 権利と処理時間の問題がない | 使う人が別の道具を覚える必要があり、「手順に沿って進めるだけ」という目的に合わない |

**推奨は B。** 理由は次のとおり。

- 目的 (知識がなくても手順に沿って進められる) を保ちながら、決着していない条件の重みを自分たちのリリースに含めずに済む
- 重みのライセンスの表示は MIT なので、tech-stack の今の基準は満たす。 今の基準は、学習データの条件を判断に含めるかを定めていない。 Phase 4 の設計で定める必要がある
- C は [spec.md](../spec.md) に「分離の品質が足りない場合は、別に用意したボーカル音源を読み込める」とあり、B の控えとして併せて残る。 入手できないときや、パソコンの性能が足りないときの逃げ道になる

B でも、配布元の案内と自動の入手が権利の問題をなくすわけではない。 小さくするだけである。

## 次に確かめること

- 手元の曲での分離の品質と、CPU での処理時間。 モデルのダウンロード (464 MB) が要るため、ユーザーの確認を得てから行う
- ONNX にしたものを、公開されている第三者の変換から選ぶか、元の重みから自分たちで作るか
- 分離したボーカルで、ピッチ解析と音符分割が使える精度になるか

## 出典 (2026-12-22 に確認)

- Mel-Band RoFormer: [モデルカード](https://huggingface.co/KimberleyJSN/melbandroformer)、[ライセンスの回答](https://github.com/KimberleyJensen/Mel-Band-Roformer-Vocal-Model/issues/18)、[学習データの回答](https://github.com/KimberleyJensen/Mel-Band-Roformer-Vocal-Model/issues/3)、[学習データの条件の質問](https://github.com/KimberleyJensen/Mel-Band-Roformer-Vocal-Model/issues/24)、[ONNX (464 MB)](https://huggingface.co/phuongnse/mel-roformer-kim-onnx)、[RTX 4080 の測定](https://huggingface.co/nyatori/mel-band-roformer-vocals-onnx)、[RTX 4070 の報告](https://github.com/better-lyrics/composer)
- SCNet: [重みのライセンスの回答](https://github.com/starrytong/SCNet/issues/35)、[リポジトリ](https://github.com/starrytong/SCNet)
- Spleeter: [論文](https://joss.theoj.org/papers/10.21105/joss.02154.pdf)、[リポジトリ](https://github.com/deezer/spleeter)、[重みのライセンスの質問](https://github.com/deezer/spleeter/issues/898)、[ONNX と CPU の測定](https://k2-fsa.github.io/sherpa/onnx/source-separation/models.html)
- Open-Unmix: [umxhq](https://zenodo.org/records/3370489)、[リポジトリ](https://github.com/sigsep/open-unmix-pytorch)
- Demucs: [重みの条件の回答](https://github.com/facebookresearch/demucs/issues/327)
- MUSDB18: [MUSDB18-HQ](https://zenodo.org/records/3338373)、[重みへの制限の回答](https://github.com/sigsep/sigsep-mus-db/issues/87)
- 比較の表: [MSST の一覧](https://github.com/ZFTurbo/Music-Source-Separation-Training/blob/main/docs/pretrained_models.md)、[MSST の重みのライセンス](https://github.com/ZFTurbo/Music-Source-Separation-Training/issues/245)、[@audio/neural-separate](https://www.npmjs.com/package/@audio/neural-separate)
- 推論の環境: [DirectML](https://github.com/microsoft/DirectML)、[ort](https://crates.io/crates/ort)
