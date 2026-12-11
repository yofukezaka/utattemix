# f026: Phase 2 round 1 の設計を CLAUDE.md・tech-spec・glossary と ADR に反映する (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-phase2-analysis-display-design.md](2026-12-12-phase2-analysis-display-design.md)
- 対象: [CLAUDE.md](../../../CLAUDE.md)、[docs/tech-spec.md](../../tech-spec.md)、[docs/glossary.md](../../glossary.md)、`docs/adr/`
- 依存: なし (round 1 で最初にマージする)

## 目的

CLAUDE.md の現在の Phase を 2 にし、Phase 2 の行に round 3 で作る 3 つの機能を加える。 design doc の `## 設計` の決定を [docs/tech-spec.md](../../tech-spec.md) と [docs/glossary.md](../../glossary.md) に反映し、tech-spec からの変更を ADR に残す。 設計の中身は design doc を正本とし、本 feature はそれを各文書のどこにどう反映するかを定める。 コードは変更しない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 本 feature の検証項目は、文書の記述を読んで確かめる項目である。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 3. 現在の Phase を 2 にし、Phase 2 の行に 3 つを加える | `### CLAUDE.md の書き換え` | 対象 | D1、D2 |

- tech-spec・glossary・ADR の更新は合意要件の項目ではなく、[docs/tech-spec.md](../../tech-spec.md) (変えた理由を `docs/adr/` に残す) と [docs/glossary.md](../../glossary.md) (新しい用語を表に加えてから使う) の定めによる。 検証項目 D3〜D8 で確かめる

## 実装範囲

### CLAUDE.md の書き換え

- `現在の Phase：1` を `現在の Phase：2` にする
- `## リリース段階` の表の Phase 2 の行に、「揺れの量の調整」「削除 (無音化)」「複数選択」を加える。 既存の項目は残す
- ほかの節は変えない

### tech-spec.md の書き換え

[docs/tech-spec.md](../../tech-spec.md) の各節を次のとおりに書き換える。 書き換え後の文面は実装計画で決める。 各節の記述は design doc の `## 設計` の該当節と矛盾しないこと。

| 節 | 書き換える内容 | design doc の節 |
| --- | --- | --- |
| `## 全体構成`・`## クレート構成` | vox-dsp と vox-analysis を「Phase 2 で作成」にする。 vox-dsp の依存を rustfft・realfft、vox-analysis の依存を vox-dsp・vox-model・rayon とする。 vox-core の依存に rayon (ワーカープール) を加える。 リサンプルは round 1 では vox-engine の内部に置いたままとし、round 2 で vox-dsp へ移す | `### クレートと依存の追加` |
| `### ドキュメント（Document）` | トラックが解析結果 (`VocalAnalysis`。 解析のフレームの値のファイルのハッシュと、フレーズの塊の列) を持つ | `### 解析結果の持ち方` |
| `### 音符（Note）` | 構造体の例を、design doc の `### 解析結果の持ち方` の形 (`center` は中心音高そのもの、ドリフトの値は解析のフレーム (`AnalysisFrames`) の値に置き、モジュレーションは F0・中心音高・ドリフトから求めて保存しない、round 1 の `Layered` は `base` と `manual`、`TimingLayers` は `base` と `manual`) に改める。 自動補正値・クオンタイズ・オリジナル基準の層の型は、それぞれの補正を設計するときに加え、保存形式には round 1 から `null` の鍵を置くことを書く。 開始位置補正を変えると音符の出力時刻をずらすこと、手で直した値を持つ音符の定め、フレーズの規則 (100 ms) を書く | `### 解析結果の持ち方`、`### 保存形式の版 2` |
| `## 編集と Undo/Redo` | 解析の結果と解析し直した結果は、それぞれ 1 つの履歴として積むことを書く | `### 解析のジョブ`、`### 解析し直す` |
| `## 解析アルゴリズム` | F0 推定は pYIN を自前で実装し、`F0Estimator` の裏に置くこと。 推定する音高の範囲。 有声・無声・無音の区別。 音符の信頼度の求め方。 解析のフレームの値を `analysis\` のファイルに置き、音符をドキュメントに置くこと | `### 解析の流れと出力`、`### 解析結果の持ち方` |
| `## スレッド設計` | ワーカープールは vox-core が作る rayon のスレッドプール 1 つで、ジョブの本体は 1 ジョブ 1 スレッドのまま、重い計算だけをプールに出すこと。 解析のジョブ (`JobKind::Analyze`) | `### 解析のジョブ` |
| `## GUI の実装` | ボーカル編集の表示対象の規則、`PitchAxis` が表示できる音高の範囲と縦の拡大率を持つこと、ボーカル編集のマウスホイールの割り当て | `### 表示対象のトラック`、`### ボーカル編集の表示` |
| `## 永続化` | 版 2 (`history.bin` の重複除去をフレーズの塊の単位にする)。 `analysis\` のファイルの名前の規則、保存の前に書くこと、参照されないファイルを保存の後に消すこと、自動保存のセッションのフォルダにも置くこと、欠けた・壊れたファイルの扱い | `### 保存形式の版 2`、`### 解析結果のファイル` |
| `## テスト戦略` | 解析の精度を合成信号で確かめること、解析時間を性能の対象に足すこと | `### 精度の検証とベンチマーク` |
| `## フェーズごとの実装の要点` | Phase 2 の行を round 1〜3 に分け、round 1 で作るもの (vox-dsp、vox-analysis、解析、版 2、`analysis\`、ワーカープール、ボーカル編集の表示) と、round 2 以降のもの (再生経路のセグメント化、`VoiceRenderer`、リサンプラーの移動、編集と補正) を書く | `### 全体の方針`、`### feature 分割と依存` |

- 各節で、出典の ADR (`### ADR` で書くもの) にリンクする

### glossary.md の書き換え

[docs/glossary.md](../../glossary.md) に次の行を加える。 意味の欄の文面と置く区分は実装計画で決める。 名前と意味は design doc に従う。

| 用語 | コード上の名前 |
| --- | --- |
| 音符の識別子 | `NoteId` |
| トラックの解析結果 | `VocalAnalysis` |
| 解析のフレームの値 | `AnalysisFrames` |
| フレームの区別 (有声・無声・無音) | `FrameClass` (`Voiced`、`Unvoiced`、`Silence`) |
| 解析結果のハッシュ | `AnalysisHash` |
| 出力上の範囲 | `OutputSpan` |
| 表現のタグ | `ExpressionTag` |
| F0 推定器 | `F0Estimator` |
| pYIN | `Pyin` |
| 解析の進捗の口 | `AnalysisProgress` |
| ボーカルの解析 | `analyze_vocal` |
| ボーカルの解析の出力 | `VocalAnalysisOutput` |
| フレーズへのまとめ | `group_phrases` |
| F0 推定の結果 | `F0Track` |
| 解析した音符 | `AnalyzedNote` |
| 短時間フーリエ変換 | `Stft` |
| ハン窓 | `hann` |
| トラックの解析結果の置き換え | `Document::with_track_analysis` |
| 手で直した値を持つか | `Note::has_manual_edit` |
| 解析のフレームの値を引く・加える | `Session::analysis_frames`、`Session::insert_analysis_frames` |
| 解析結果のファイルのバイト列の作成・読み取り・ハッシュ | `encode_analysis_frames`、`decode_analysis_frames`、`analysis_hash` |
| 解析のジョブ | `JobKind::Analyze` |
| ワーカープール | `worker pool` |
| 解析し直す | `reanalyze` |
| 表示対象 (ボーカル編集) | `vocal_editor_target` |

- 上の表は、複数の feature が使う名前と、設計の説明に使う名前に限る。 1 つの feature の中だけで使う名前 (f027 の pYIN の内部の型、f028 の発音検出と HMM の内部の型、f031 の描画の内部の型など、実装計画で名前を決めるもの) は、その feature の PR で glossary に加える
- 既存の「解析値・自動補正値・手動値」(`base`、`auto`、`manual`) の行と「タイミングの層」(`TimingLayers`) の行に、round 1 は `base` と `manual` だけを持つことを加える。 `中心音高` (`center`) の行を、中心音高そのものの層である意味に合わせる

### ADR

[docs/adr/README.md](../../adr/README.md) の書き方に従い、依存ではない判断の ADR (`- 対象クレート: なし`) を書く。 書式は ADR 0017〜0023 と同じく、背景・選択肢・決定・理由・影響と扱いを書く。 番号は 0027 とし、本 feature より先に別の ADR がマージされていれば、その次の番号にする。

| 題 | tech-spec の記述 | 変更後 |
| --- | --- | --- |
| Phase 2 round 1 の解析結果の持ち方とワーカープール | `Note` の `center` は中心音高のずらし量、`analysis: NoteAnalysis` を持つ。 `Layered` と `TimingLayers` はすべての層を持つ。 ワーカープールが解析・レンダリング・ピーク・保存を行う | `center` は中心音高そのもの。 ドリフトは解析のフレーム (`AnalysisFrames`) の値に置く。 モジュレーションは F0・中心音高・ドリフトから求め、保存しない。 round 1 の層は `base` と `manual` だけで、ほかの層の型は補正とともに加える (保存形式には `null` の鍵を置く)。 解析の結果は 1 つの履歴として積む。 開始位置補正を変えると音符の出力時刻をずらす。 ワーカープールは重い計算だけを受け、ジョブは 1 ジョブ 1 スレッドのまま |

- [ADR 0021](../../adr/0021-onset-detection-and-timing-layers.md) に追記を加え、`quantize`・`original` の層の型は Phase 3 以降で加え、round 1 は保存形式に `null` の鍵だけを置くことを書く。 既存の記述は消さない
- [ADR 0009](../../adr/0009-resampler-location.md) に追記を加え、vox-dsp を作る round 1 ではリサンプラーを移さず、round 2 で再生経路をセグメント化するときに移すことを書く。 既存の記述は消さない
- ADR の「理由」には、design doc の `## 設計` の該当節と `## 検討した代替案` の内容を書く

## 検証項目

各項目は、書き換えた文書を読んで確かめる。

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| D1 | CLAUDE.md の現在の Phase が 2 である | 1 と 2 の切り替わり | 3 |
| D2 | CLAUDE.md の Phase 表の Phase 2 の行が「揺れの量の調整」「削除 (無音化)」「複数選択」を含み、書き換え前の Phase 2 の行の項目がすべて残っている。 Phase 1・Phase 3〜6 の行と、CLAUDE.md のほかの節が変わっていない | 加えた 3 つと既存の項目 | 3 |
| D3 | tech-spec の `### tech-spec.md の書き換え` の表の各節が、表の内容を書いており、design doc の `## 設計` の該当節と矛盾しない | なし | なし (規約の定め) |
| D4 | tech-spec の `## クレート構成` で、vox-dsp と vox-analysis が作成済みの扱いで、依存が表のとおり (vox-core が rayon に依存することを含む) であり、リサンプルの置き場所が round 2 で移す記述になっている | round 1 (移さない) と round 2 (移す) の切り分け | なし (規約の定め) |
| D5 | glossary に `### glossary.md の書き換え` の表の行がすべてあり、「解析値・自動補正値・手動値」・「タイミングの層」・「中心音高」の行が表の下の箇条のとおりに改められている | なし | なし (規約の定め) |
| D6 | `docs/adr/` に `### ADR` の表の ADR があり、`- 対象クレート: なし` の行と、背景・選択肢・決定・理由・影響と扱いを持つ。 ADR 0021 と ADR 0009 に追記があり、既存の記述が残っている。 tech-spec の書き換えた各節が出典の ADR にリンクしている | なし | なし (規約の定め) |
| D7 | ADR の検査を通る (依存を変えていない) | なし | なし (規約の定め) |
| D8 | 本 feature の変更が `CLAUDE.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/` だけに収まり、コード (`crates/`) と `docs/spec.md` を変えていない | なし | 3 |

## 受け入れ条件

1. `## 検証項目` の D1〜D8 をすべて満たす

## 実装計画で決めること

- CLAUDE.md・tech-spec・glossary の書き換え後の文面と、節の中の配置 (Phase 2 の行に 3 つを加える位置を含む)
- glossary の新しい行を置く区分
- ADR の本文の文面
- 各検証項目を確かめる手段 (目視か検証コマンドか)、その期待値

## 範囲外

- コードの変更。 合意要件 4〜16 の実装は f027〜f032 が行う
- [docs/spec.md](../../spec.md) の変更 (round 1 の機能は spec.md の記述の範囲に収まる)
- f027〜f032 が実装で決める細目 (解析結果のファイルの形式、HMM の内部など) の tech-spec への反映 (それぞれの feature の PR で合わせる)
- rustfft・realfft・rayon の ADR (依存を加える f027 の PR に含める)
