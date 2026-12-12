# f045: リサンプラーを vox-dsp へ移す (feature doc)

- 日付: 2026-12-12
- design doc: [2026-12-12-phase2-render-foundation-design.md](2026-12-12-phase2-render-foundation-design.md)
- 対象クレート: vox-dsp、vox-engine
- 依存: なし。 f046・f047 とは独立。 f048 は本 feature に依存する

## 目的

vox-engine の内部にあるリサンプラーのうち、rubato を包む部分を vox-dsp へ移す ([ADR 0009](../../adr/0009-resampler-location.md))。 f048 がリサンプラーに渡す入力をセグメントの列に作り替える前に、リサンプラーと入力の境界を決めておき、f048 で同じ部品を 2 度作り直さないようにする。 音は変えない。 あわせて、[docs/spec.md](../../spec.md) にビット一致の前提 (サンプルレート) と、足し合わせにリミッターを入れないことを明記する (合意要件 12)。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 2. 編集値のないプロジェクトの再生音とヌルテスト | `### 移すものと残すもの` | 対象 | RS1、RS5 |
| 12. spec.md の 2 点 | `### 文書` | 対象 (文書の検査) | RS6 |
| 19. リサンプラーを vox-dsp へ移す、音は変えない | `### 移すものと残すもの`、`### 依存`、`### 文書` | 対象 | RS1〜RS6 |

## 実装範囲

### 移すものと残すもの

| 置き場所 | 置くもの |
| --- | --- |
| vox-dsp (移す) | rubato の 2 つの方式の選び方 (固定比 (`Fft`) で入力のバッファに収まる組は固定比、収まらない組は sinc 補間 (`Async`))、遅延の求め方、入力のバッファと出力の 1 ブロック、ブロックごとの処理、使い始めの遅延の分の出力を捨てる処理、内部の状態の初期化 |
| vox-engine (残す) | 再生位置との対応 (次に入力する元音源のフレーム、次に出す出力のフレーム、続きから使えるかの判定)、トラックの入力の読み出し (開始位置補正とフェードを当てた値)、左右の係数を掛けて出力に足す処理、受け渡しの仕組み (`ResamplerDelivery`・`ResamplerBank`、予備、回収スレッドへの手放し) |

- vox-dsp の部品は、入力のサンプルを呼び出し側から受け取る形にし、vox-engine の型 (`TrackInput` など) に依存しない。 部品の名前と、入力の受け取り方 (スライスか、入力を書き込む口か) は実装計画で決める
- vox-engine の公開 API は変えない。 `Resampler` (`new`、`latency_frames`、`input_capacity_frames`)、`ResamplerDelivery`、`INPUT_BUFFER_FRAMES` は今の名前と意味のまま vox-engine から使える。 vox-core のコードは変えない
- オーディオコールバックの中で呼ぶ処理 (ブロックの処理、出力を捨てる処理、初期化) は、vox-dsp に移した後もメモリの確保・解放をしない ([ADR 0010](../../adr/0010-engine-realtime.md))。 確保は作るとき (UI 側かワーカー) だけに行う
- 方式の選び方、ブロックの大きさ、遅延の値、sinc 補間のパラメーター、入力のバッファの大きさ (1 チャンネルあたり 790528 フレーム) は今のまま変えない
使っている rubato の API (rubato 5.1.0 で確かめた。 クレート内のパスは `%CARGO_HOME%\registry\src\index.crates.io-<hash>\rubato-5.1.0\` からの相対):

| API | 出典 |
| --- | --- |
| `Fft::new_custom` (固定比。 `FixedSync::Both`) | `src\synchro.rs` の 280 行 (`new_custom`)、39 行 (`FixedSync`) |
| `Async::new_sinc` (sinc 補間。 `FixedAsync::Output`) | `src\asynchro.rs` の 297 行 (`new_sinc`)、22 行 (`FixedAsync`) |
| `Resampler::process_into_buffer`、`output_delay`、`reset` (トレイト) | `src\lib.rs` の 263 行、482 行、488 行 |

- 移すのはこれらの呼び出しの置き場所だけで、引数と呼び出しの順は変えない

### 依存

- vox-dsp の `[dependencies]` に rubato (5.1.0) を加える。 vox-engine の `[dependencies]` から rubato を外し、vox-dsp を加える
- vox-dsp はワークスペースのほかのクレートに依存しないまま (rustfft、realfft、rubato だけ) とする
- 新しいクレートの追加ではないため、新しい ADR は書かない。 rubato の判断は [ADR 0008](../../adr/0008-engine-rubato.md) にあり、ADR の検査 (`- 対象クレート: ` の行) は変わらずに通る

### 文書

- [docs/spec.md](../../spec.md) の `## トラックと再生` に、次の 2 点を加える (合意要件 12)。 どちらも今の挙動を書くもので、コードは変えない
  - 「ビット単位で同一」(CLAUDE.md の原則 2) は、トラックの音源と出力のサンプルレートが同じ場合の保証である。 違う場合は、再生時に 1 回だけリサンプルする
  - Phase 6 でマスター処理を入れるまで、トラックの足し合わせにリミッターを入れない
- [ADR 0009](../../adr/0009-resampler-location.md) に追記する: round 2 の f045 で rubato を包む部分を vox-dsp へ移したこと、vox-engine に残したもの、vox-engine が vox-dsp に依存すること
- [ADR 0008](../../adr/0008-engine-rubato.md) に追記する: rubato を直接の依存に持つクレートが vox-engine から vox-dsp に変わったこと
- [docs/tech-spec.md](../../tech-spec.md) の `## クレート構成` を合わせる
  - vox-dsp の「依存してよいもの」に rubato を加える
  - vox-engine の「依存してよいもの」を、実際の依存 (vox-model、vox-dsp、cpal、arc-swap、rtrb、assert_no_alloc) に合わせる
  - 「リサンプルは、round 1 では vox-engine の内部…」の段落を、vox-dsp へ移したことと、vox-engine に残したものの記述に改める
- [docs/glossary.md](../../glossary.md) の `Resampler` の行と、vox-dsp に置く部品の名前を合わせる

### 以前の feature からの意図した変更

なし。 リサンプルを使う既存のテスト (vox-engine の `resample.rs` の単体テストと `engine/resample_tests.rs`、vox-core の再生のテスト) は期待値を変えない。 vox-dsp に移した部分の単体テストは、テストごと vox-dsp に移してよい (期待値は変えない)。

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| RS1 | 移す前の vox-engine のリサンプラーと移した後のリサンプラーに、同じトラックの入力 (フェードと開始位置補正を含む) を与えると、出力がビット単位で同じである。 レートの組は、よく使われるレート (既存の vox-engine の `resample.rs` のテストの `COMMON_RATES` の 14 のレート) の、同じレートを除くすべての組と、固定比では入力のバッファに収まらず sinc 補間になる組 (263511 Hz → 8000 Hz、383999 Hz → 8000 Hz、383999 Hz → 8001 Hz) を含む。 使い始め・続き・シーク (予備との入れ替え) の後を含む | 263509 Hz → 8000 Hz (固定比) と 263511 Hz → 8000 Hz (sinc 補間)。 使い始めの遅延の分を捨てる区間 | 2、19 |
| RS2 | vox-dsp に移した部品で、遅延の値、使い始めに要る入力のフレーム数、方式の選び方が、移す前の vox-engine の値と同じである | 固定比と sinc 補間の切り替わり | 19 |
| RS3 | リサンプルするトラックを含む再生で、オーディオコールバックの中でメモリの確保・解放が起きない (assert_no_alloc) | なし | 19 |
| RS4 | vox-dsp の `[dependencies]` が rustfft・realfft・rubato だけ、vox-engine の `[dependencies]` に rubato がなく vox-dsp がある。 ADR の検査とライセンス検査を通る | なし | 19 |
| RS5 | Phase 1・Phase 2 準備・GUI の骨格・round 1 の既存のテスト (ヌルテスト N1〜N5、リサンプルのテストを含む) が、期待値 (literal) を変えずに成功する | なし | 2、19 |
| RS6 | [docs/spec.md](../../spec.md) の `## トラックと再生` に `### 文書` の 2 点があり、[ADR 0009](../../adr/0009-resampler-location.md)・[ADR 0008](../../adr/0008-engine-rubato.md) に追記があり、tech-spec の `## クレート構成` の vox-dsp・vox-engine の依存が実際の Cargo.toml と一致する | なし | 12、19 |

## 受け入れ条件

1. `## 検証項目` の RS1〜RS6 をすべて満たす

## 実装計画で決めること

- vox-dsp に置く部品の名前と、入力の受け取り方、vox-engine の `Resampler` との分け方 (フィールドの割り振り)
- RS1 で、移す前の出力をどう得るか (移す前のコミットで記録した値と比べるか、移す前の実装をテストの中に残して比べるか)
- vox-dsp に移す単体テストの範囲
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値、テストの置き場所

## 範囲外

- リサンプラーの方式・パラメーターの変更
- 書き出しのリサンプル (Phase 3)
- 再生経路のセグメント化 (f048)
