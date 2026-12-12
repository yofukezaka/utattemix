# 0009: リサンプルを vox-dsp ではなく vox-engine の内部に置く

- 日付: 2026-12-10
- 対象クレート: なし
- 状態: 採用

## 背景

[docs/tech-spec.md](../tech-spec.md) の `## クレート構成` は、リサンプルを vox-dsp (状態を明示した純粋な DSP 部品。 STFT、窓関数、PSOLA、クロスフェード、リサンプル、ディザ) の責務と定めている。 Phase 1 は vox-dsp を作らない ([design doc](../superpowers/specs/2026-12-09-phase1-foundation-design.md) の合意要件 2 のクレート一覧に vox-dsp がない)。 一方 f004 (全トラックの同時再生とオーディオ設定) は、トラックのサンプルレートが出力と違うときのリサンプルをエンジンに入れる。 [docs/tech-spec.md](../tech-spec.md) は、内容を変えた場合に理由を `docs/adr/` に残すと定めるため、本 ADR に残す (design doc の `### tech-spec からの変更`)。

## 選択肢

| 選択肢 | 内容 | 採否 |
| --- | --- | --- |
| A. vox-dsp に置く | tech-spec のとおり。 vox-dsp を新しく作り、リサンプルの部品をそこへ置く | 採らない |
| B. vox-engine の内部に置く | `crates/vox-engine/src/resample.rs` に rubato を包む `Resampler` を置く | 採る |

## 決定

B を採る。 リサンプルは vox-engine の内部 (`crates/vox-engine/src/resample.rs`) に置く。 vox-dsp を作る Phase (STFT、PSOLA などが入る Phase 2 以降) で、このリサンプルを vox-dsp へ移す。

## 理由

- Phase 1 のクレート一覧に vox-dsp がない。 リサンプルのためだけに vox-dsp を作ると、合意した構成を変えることになる。
- Phase 1 でリサンプルを使うのは、再生 (エンジン) のトラックごとのリサンプラーだけである。 リサンプラーは、遅延の補償に必要な状態 (読み始めのソースのフレーム、捨てる遅延の残り、出力のブロックの持ち越し) と入力のバッファをエンジンの再生位置と一緒に持つ。 エンジンと切り離した「状態を明示した純粋な部品」にするには、この状態の持ち方を後の Phase の使い方 (書き出し、PSOLA との組み合わせ) に合わせて決める必要があり、Phase 1 では判断の材料が足りない。
- vox-engine は vox-model 以外のワークスペースのクレートに依存しないため、リサンプルを vox-engine に置いても依存の向きは変わらない ([docs/tech-spec.md](../tech-spec.md) の `## クレート構成`)。

## 影響と扱い

- `Resampler` と `ResamplerDelivery` は vox-engine の公開 API である。 vox-core が UI 側でリサンプラーを作り、エンジンへ渡す。
- vox-dsp を作るときは、`Resampler` からエンジンの状態 (再生位置との対応) を切り離し、rubato を包む部分だけを vox-dsp へ移す。 エンジンは vox-dsp のリサンプラーを使う側になる。 そのとき、vox-engine の依存に vox-dsp を加える ([docs/tech-spec.md](../tech-spec.md) の「依存してよいもの」の表は、vox-engine が vox-model と cpal だけに依存すると定めている。 この表の更新も、そのとき ADR に残す)。
- rubato の依存の判断は [0008-engine-rubato.md](0008-engine-rubato.md) に残す。

## 追記 (2026-12-12)

Phase 2 round 1 (解析と表示) の設計 ([design doc](../superpowers/specs/2026-12-12-phase2-analysis-display-design.md)、[ADR 0027](0027-phase2-round1-analysis-model-and-worker-pool.md)) で、round 1 が vox-dsp と vox-analysis を作る。 上の決定は変えず、移す時期を次のとおり定める。

- round 1 では、vox-dsp を作っても `Resampler` を移さず、vox-engine の内部に置いたままとする。 round 1 は音を変えない (ヌルテストを変えずに通す) ため、再生経路のコードに触れない。
- `Resampler` は、再生経路をセグメント化する round 2 で vox-dsp へ移す。 そのとき、vox-engine の依存に vox-dsp を加え、tech-spec の `## クレート構成` の表を更新する。

## 追記 (2026-12-12、f045)

Phase 2 round 2 の f045 ([feature doc](../superpowers/specs/2026-12-12-f045-resampler-to-dsp.md)) で、上の「影響と扱い」のとおり、rubato を包む部分を vox-dsp へ移した。 音は変えていない。

- vox-dsp (`crates/vox-dsp/src/resample.rs`) に移したもの: `StreamResampler`。 rubato の方式の選択 (固定比 `Fft` で入力のバッファに収まる組は固定比、収まらない組は sinc 補間の `Async`)、遅延、入力のバッファと出力の 1 ブロック、ブロックごとの処理、使い始めの遅延の分の出力の破棄、内部の状態の初期化。 入力は呼び出し側のクロージャが入力のバッファへ書き、出力は呼び出し側のクロージャへ連続する区間ごとに渡す。 `INPUT_BUFFER_FRAMES` と `ResampleError` も vox-dsp で定義し、`INPUT_BUFFER_FRAMES` は vox-engine から同じ名前で再公開している。
- vox-engine (`crates/vox-engine/src/resample.rs`) に残したもの: `Resampler` (`StreamResampler` を 1 つ持つ。 再生位置との対応、トラックの入力の読み出し (開始位置補正とフェード)、左右の係数を掛けて出力に足す処理)、`ResamplerDelivery`、`ResamplerBank` (予備、回収スレッドへの手放しを含む)。 `Resampler`・`ResamplerDelivery` の公開 API と、vox-core のコードは変えていない。
- vox-engine が vox-dsp に依存する。 vox-engine の `[dependencies]` は vox-model、vox-dsp、cpal、arc-swap、rtrb、assert_no_alloc になり、rubato は外れた。 tech-spec の `## クレート構成` の表も合わせた。
- 選択肢と決定の内容は変えない。 上の「決定」の「このリサンプルを vox-dsp へ移す」を実施した記録である。
