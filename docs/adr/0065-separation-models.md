# 0065: ボーカル分離のモデルに蒸留版と本家版を採り、使う人がダウンロードする

- 日付: 2026-12-30
- 対象クレート: なし
- 状態: 採用

法的な助言ではない。 ライセンスと学習データの節は、配布元の文を読んだ上での、このプロジェクトの判断の記録である。

ボーカル分離には、Mel-Band RoFormer の 2 つのモデルを使う。 蒸留版は musetric の生徒モデル、本家版は Kimberley Jensen のモデルを audiojs が ONNX にしたものである (#467、[f225](../superpowers/specs/2026-12-28-f225-separation-models.md)、[design doc](../superpowers/specs/2026-12-28-vocal-separation-design.md))。 候補を比べた経緯は [モデルの調査](../thoughts/2026-12-22-vocal-separation-model-survey.md) にある。

## 確認した項目

### Windows 対応状況と Rust との互換性

- どちらも ONNX 形式で、ort と ONNX Runtime の WebGPU で動かす ([ADR 0058](0058-onnxruntime-webgpu.md))。 蒸留版は CPU でも動く。 動くことの確認の結果は ADR 0058 にある。

### メンテナンス状況

- どちらも版 (コミット) と SHA-256 を固定して受け取る。 配布元の更新は、自動では取り込まない。
- 蒸留版の配布元の README は、Musetric がこのモデルを使わなくなり、リポジトリは版を固定したビルドのために残すと書いている (`This repository stays for the builds that pin it.`)。 更新は期待しない。

### ライセンス

確認した日は、すべて 2026-12-30 である。 引用は配布元の生のファイルの文字のとおりで、行の折り返しだけを 1 行につないだ。

#### 蒸留版 (画面の作者 `musetric`、ライセンス `Apache-2.0`)

| 対象 | 出典と版 |
| --- | --- |
| 配るファイル | [`musetric/mel-band-roformer-duality-student-onnx`](https://huggingface.co/musetric/mel-band-roformer-duality-student-onnx/blob/741b477ba585290d0a5ca6310ad44230be544c62/README.md) @ `741b477ba585290d0a5ca6310ad44230be544c62` の README |
| 元の重み | [`musetric/mel-band-roformer-duality-student`](https://huggingface.co/musetric/mel-band-roformer-duality-student/blob/c9d2c65a65d820bdd4efdc7d62bb348998969592/README.md) @ `c9d2c65a65d820bdd4efdc7d62bb348998969592` の README (ONNX への変換の元と、配るファイルの README が書いている版) |
| 教師 | [`Aname-Tommy/Mel-Band-Roformer_Duality`](https://huggingface.co/Aname-Tommy/Mel-Band-Roformer_Duality/blob/07a189ffdceb69db0ddacc5175569bef59850016/README.md) @ `07a189ffdceb69db0ddacc5175569bef59850016` の README |

- 許諾文:
  - 配るファイル: メタデータは `license: apache-2.0`。 本文は `Apache-2.0, as the weights it is exported from.`。
  - 元の重み: メタデータは `license: apache-2.0`。 本文は `Apache-2.0, as the teacher's weights it starts from.`。
  - 教師: README はメタデータの `license: apache-2.0` だけである。
- 配るファイルの版に、LICENSE のファイルはない (README、`.gitattributes`、2 つのモデルのファイルだけ)。 README の上の文を許諾文とする。
- 学習データ:
  - 元の重みの蒸留に使った曲は `2,829 openly licensed tracks, 48.8 h` で、`No NonCommercial, NoDerivatives or ShareAlike material.`、`**Not trained on:** MUSDB18-HQ, which is used for evaluation only.` と書いている (元の重みの README)。
  - 蒸留は、教師の重みから始め、教師の出力を目標にしている (同じ README)。 教師の学習データは、musetric が教師を ONNX にしたリポジトリの README が `Training-data provenance of the upstream weights is undocumented.` としている ([`musetric/aname-mel-band-roformer-duality-onnx`](https://huggingface.co/musetric/aname-mel-band-roformer-duality-onnx/blob/670e4f761511b1d1023d676dacc3005c0b536a0e/README.md) @ `670e4f761511b1d1023d676dacc3005c0b536a0e`)。
  - 元の重みの README によると、教師は [`SYH99999/MelBandRoformerMergedSYHFTBeta1`](https://huggingface.co/SYH99999/MelBandRoformerMergedSYHFTBeta1) (MIT) の追加学習で、その元は本家版の重み [`KimberleyJSN/melbandroformer`](https://huggingface.co/KimberleyJSN/melbandroformer) (MIT) である。 このため、下の本家版の学習データの条件は、蒸留版にも関わりうる。

#### 本家版 (画面の作者 `Kimberley Jensen（ONNX への変換は audiojs）`、ライセンス `MIT`)

| 対象 | 出典と版 |
| --- | --- |
| 配るファイル | [`audiojs/mel-roformer`](https://huggingface.co/audiojs/mel-roformer/tree/c1aba02c00a0bee852d6754fe6ede8164f90a4b3) @ `c1aba02c00a0bee852d6754fe6ede8164f90a4b3` の `LICENSE` と README |
| 元の重み | [`KimberleyJSN/melbandroformer`](https://huggingface.co/KimberleyJSN/melbandroformer/tree/ac9b0614ab3cd7f77219e18ba494dfd93956c348) @ `ac9b0614ab3cd7f77219e18ba494dfd93956c348` |
| 作者の回答 | GitHub の [KimberleyJensen/Mel-Band-Roformer-Vocal-Model の Issue #18](https://github.com/KimberleyJensen/Mel-Band-Roformer-Vocal-Model/issues/18) (2026-04-22 の作者のコメント) |

- 許諾文:
  - 配るファイル: `LICENSE` は `MIT License` と `Copyright (c) Kimberley Jensen` で始まる MIT の全文である。 README は、メタデータが `license: mit`、本文が `MIT ([LICENSE](LICENSE)), as the checkpoint's repository states.` である。
  - 元の重み: README はメタデータの `license: mit` だけである。
  - 作者の回答: `I have changed the license to MIT on huggingface, that can apply to the Kim_Vocal_2 too, you are free to use these models and redistribute them in any way you like.` (質問は Kim_Vocal_2 の重みのライセンスについてである)。
- audiojs の README は、ONNX の元が、上の版の `MelBandRoformer.ckpt` (SHA-256 `87201f4d31afb5bc79993230fc49446918425574db48c01c405e44f365c7559e`) だと書いている。 元の重みのその版のファイルと一致する。
- 元の重みのリポジトリには、LICENSE のファイルも著作権の行もない。 著作権の行を求める Issue #18 のコメント (2026-12-25) には、確認した日の時点で回答がない。
- 学習データ: 作者は、約 1400 曲で、公開していないものと回答し、`the dataset does include the tracks from open datasets MUSDB18 and MoisesDB though.` と書いている ([Issue #3](https://github.com/KimberleyJensen/Mel-Band-Roformer-Vocal-Model/issues/3))。 MUSDB18 には非商用の条件があり、その条件が重みに及ぶかは決着していない。 学習済みモデルで商用の推論をするときにもデータセットの制限が及ぶかという問いに、MUSDB18 の管理側の 1 人 (sigsep のメンバー) は 2026-10-21 に「及ぶ」(`yes, they are`) と答えている ([モデルの調査](../thoughts/2026-12-22-vocal-separation-model-survey.md))。

### 処理速度と音質

- 開発に使う PC で測った時間とメモリと SDR は、[design doc](../superpowers/specs/2026-12-28-vocal-separation-design.md) の `## 実測値と確かめていないこと` にある。 蒸留版のほうが速くメモリが少なく、本家版のほうが SDR が高い。 聴き比べて一長一短と判断したので、選べる形にする。

### 既存ライブラリとの競合

- 依存ライブラリではなく、配布物にも入れない。 `THIRD-PARTY-NOTICES.txt` と `deny.toml` は変わらない。

### 未成熟・実験的な場合のリスクと撤退方法

- 学習データの条件が重みに及ぶと分かる、または許諾が変わる可能性がある。 撤退する場合は、vox-model の `SEPARATION_MODELS` からその行を消す。 ダウンロード済みのファイルは、使う人のパソコンに残る。
- 配布元がファイルを消すか移すと、ダウンロードに失敗し、「ダウンロード元にファイルが見つかりません」と知らせる。 ダウンロード済みのモデルは使える。

## 決定

- 2 つのモデルは同梱せず、使う人が「ボーカル分離のモデル」のウィンドウで `ダウンロード` を押して、配布元から受け取る。
- 同梱しないモデルは、重みのライセンスで採用を判断し、学習データの条件は、ウィンドウにいつも出す文 (`モデルのダウンロードと使用は自己責任でお願いします。 学習音源に利用制限のあるものが含まれるため、商用利用は各自で確認してください。`) で知らせる。
- 版と SHA-256 を `SEPARATION_MODELS` に固定する。 差し替えは、アプリの版を上げて行う。
- 既定は蒸留版とする。
