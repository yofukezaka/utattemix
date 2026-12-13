# VoiceRenderer と PSOLA 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 音符の編集値 (中心音高・揺れの倍率・ドリフトの倍率・無音化) からフレーズの音を作る `VoiceRenderer` と、その唯一の実装の PSOLA (`PsolaRenderer`)、セグメントの計画 (`plan_segments`)、試聴のコマンド (`shift_vocal`)、合成信号の音質の回帰テストを作る。 アプリの再生と画面は変えない。

**Architecture:** vox-model に `Note::has_render_edit`。 vox-dsp に、モノラルの区間を 1 周期ごとに切り出して間隔を変えて重ね合わせる PSOLA の部品 (`psola_shift`)。 vox-render に `plan_segments`・目標のピッチカーブ (`pitch_shift_curve`・`target_pitch_curve`)・`VoiceRenderer`・`PsolaRenderer`。 vox-testkit にフォルマントを持つ母音の合成信号。 音質の回帰テストは、`Pyin` (vox-analysis) と vox-render の両方に依存できる vox-core の結合テストに置く。 試聴のコマンドは vox-core の example で、処理の本体は `vox_core::dev` に置いてテストする。

**Tech Stack:** Rust (edition 2024)、realfft (vox-dsp 経由)、rayon (Pyin が使う)

**Spec:** `docs/superpowers/specs/2026-12-12-f047-voice-renderer-psola.md` (Issue #100、design doc `docs/superpowers/specs/2026-12-12-phase2-render-foundation-design.md`)

## Global Constraints

- アプリの再生経路と画面を変えない。 Phase 1・Phase 2 準備・GUI の骨格・round 1・f046 の既存テストの期待値 (literal) を変えない (R14)
- 外部クレートを足さない。 vox-render の `[dependencies]` に足すのは vox-dsp だけ。 機能クレート (vox-analysis・vox-render・vox-engine・vox-io) どうしは、dev-dependencies も含めて互いに依存しない (docs/tech-spec.md のクレート構成)
- vox-dsp はワークスペースのほかのクレートに依存しない (`&[f32]`・`usize`・`f64` で書く)
- 同じ入力からは、スレッドの数によらずビット単位で同じ結果を返す
- 音質の基準 (F0 の誤差 5 セント、包絡の差の上乗せ 1.5 dB (100〜220 Hz の段)・5.5 dB (220 Hz より上 400 Hz 以下の段)。 feature doc の 2026-12-13 の改訂) は緩めない。 満たせないときは基準を変えずに BLOCKED で報告する (オーケストレーターがエスカレーションする)
- テストの期待値は literal で書く。 境界は両側で確かめる
- 音量 (`gain_db`)・開始位置と長さ (`timing`) はレンダリングに使わない
- 入力の音声ファイルを変更しない。 手元の音源・個人のパスをリポジトリに入れない

## 実装計画で決めること への答え

- **`has_render_edit`:** `pub fn has_render_edit(&self) -> bool` (`crates/vox-model/src/analysis.rs` の `impl Note`)。 `center.effective() != center.base || modulation_scale.effective() != modulation_scale.base || drift_scale.effective() != drift_scale.base || muted`。 `Cents` は `f64` の `==` で比べる (`Cents(-0.0) == Cents(0.0)`、NaN は不一致)
- **`plan_segments`** (`crates/vox-render/src/plan.rs`): `pub fn plan_segments(phrases: &[Arc<Phrase>], source_frames: FrameCount, sample_rate: u32) -> Vec<PlannedSegment>`。 `pub enum PlannedSegment { Source(SourceRange), Render { phrase: Arc<Phrase>, range: SourceRange } }` (`Debug, Clone, PartialEq`)。 のりしろは片側ごとに `min(sample_rate * 20 / 1000, gap / 2)` (整数の切り捨て)。 `gap` はその側の隣のフレーズ (編集値の有無によらない) の最も近い音符までのフレーム数。 隣がなければ `sample_rate * 20 / 1000`。 範囲は `[0, source_frames)` で切り詰める。 長さ 0 の `Source` は入れない
- **目標のピッチカーブ** (`crates/vox-render/src/target.rs`): `pub fn pitch_shift_curve(phrase: &Phrase, frames: &AnalysisFrames) -> Vec<f64>` (解析のフレームごとの変化量 (セント)。 有声でないフレームは 0) と `pub fn target_pitch_curve(phrase: &Phrase, frames: &AnalysisFrames) -> Vec<Option<Cents>>` (有声のフレームは `f0 + 変化量`、ほかは `None`)。 音符の中の有声のフレーム i の生の目標は `center.effective() + drift_i × drift_scale.effective() + (f0_i − center.base − drift_i) × modulation_scale.effective()` (`drift_i` が `None` なら 0)。 音符 n の範囲は `n.src` に始まりが入るフレーム (`i × hop ∈ [src.start, src.end)`)
- **境界のつなぎ:** 同じ有声の区間の中で変化量が変わる境界ごとに、線形のつなぎを置く。 (1) 音符と音符の境界 `b` (後の音符の `src.start`) では、`W = min(50 ms, 前の音符の長さ / 2, 後の音符の長さ / 2)` として、`[b − W, b + W]` で前の音符の変化量から後の音符の変化量へ線形に移す。 (2) 音符と、音符の外の有声のフレームの境界では、つなぎを音符の内側にだけ置く: `W = min(50 ms, 音符の長さ / 2)` として、音符の始まりなら `[start, start + W]` で 0 から音符の変化量へ、終わりなら `[end − W, end]` で音符の変化量から 0 へ。 音符の外の有声のフレームの変化量は常に 0 (のりしろとレンダリングの範囲の外では 0 になる)。 つなぎは解析のフレームの時刻 `i × hop` で評価する。 境界から 50 ms より離れたフレームは生の目標のまま (100 ms 未満の音符では W が短くなるだけで、目標の式は変えない)
- **`VoiceRenderer`** (`crates/vox-render/src/renderer.rs`):

```rust
pub trait VoiceRenderer: Send + Sync {
    /// レンダリングの手法の名前と版 (f048 がキャッシュキーに入れる)。 PsolaRenderer は "psola-1"
    fn method(&self) -> &'static str;
    fn render(&self, input: &PhraseRenderInput<'_>) -> RenderedSegment;
}
pub struct PhraseRenderInput<'a> {
    pub source: &'a dyn SourceSamples,
    pub phrase: &'a Phrase,
    pub range: SourceRange,
    pub frames: &'a AnalysisFrames,
    pub pitch_marks: &'a PitchMarks,
}
pub struct RenderedSegment { pub range: SourceRange, pub samples: Vec<f32> }
pub struct PsolaRenderer;
```

- **前提の確かめ方:** `debug_assert_eq!` で `source.sample_rate()`・`frames.sample_rate()`・`pitch_marks.sample_rate()` の一致と、`range.end <= source.frames()` を確かめる。 リリースでは panic しない: 範囲は `[0, source.frames())` に切り詰め、音源の外のマーク・フレームは使わない
- **vox-dsp の PSOLA の部品** (`crates/vox-dsp/src/psola.rs`): `pub fn psola_shift(signal: &[f32], marks: &[usize], ratios: &[f64], out: &mut [f32])`。 `signal` は 1 チャンネルの有声の区間、`marks` はその中の狭義に増える位置、`ratios` はマークごとの周波数の比 (`2^(変化量/1200)`)、`out.len() == signal.len()`。 マークが 2 つ未満なら `out` に `signal` を写す。 手順: (a) 分析のマーク m_i の切り出しは、左の幅 `m_i − m_{i−1}`・右の幅 `m_{i+1} − m_i` の非対称な Hann 窓 (端のマークは内側の幅を両側に使う)。 (b) 合成の位置は f64 で積算する: `τ_0 = m_0`、`τ_{k+1} = τ_k + D_j / ratio_j`。 `j` は `round(τ_k)` に最も近い分析のマーク (同じ距離なら前)、`D_j` は前方の間隔 `m_{j+1} − m_j` (最後のマークでは `m_j − m_{j−1}`)。 切り出しを置く位置は `t_k = round(τ_k)`。 合成のマークは、置く切り出しの窓の左の端 (`t_k − 左の幅`) が `signal.len()` に届くまで置き (比が 1 未満でも窓が信号の終わりまで届くように)、最後の分析のマークより後は最後のマークの切り出しを使う (窓の端で元の信号へ不連続に切り替わらないように)。 比が 1 の特例は設けない。 比は `[0.5, 2.0]` に収める (0.5 未満では窓の和が 0 の隙間ができるため。 doc に書く)。 (b2) **位相の合わせ直し:** 比がちょうど 1.0 のマークが 2 つ以上続く区間の最初のマークをアンカーとし、τ がアンカーにちょうど重なるように、アンカーの手前の比が 1 でないマークで間隔を補正する。 補正量はアンカーと、補正しなければ届く位置の差を、最も近い周期の整数倍で割った余り (絶対値が周期の半分以下)。 補正はアンカーの手前の 50 ms (target.rs のつなぎの W と同じ場所) に集め、滑らかな形 (例: Hann の重み) で配る。 1 マークあたりの補正は周期の 5% までとし、手前で直しきれない分はアンカーの後ろへ同じ上限で持ち越す (その場合、入力と一致するのは合わせ終えた後から)。 補正しても比は `[0.5, 2.0]` を超えない。 これで、編集した音符の後の比 1 の区間・のりしろで、合わせ終えた後の出力が入力と 1e-6 以内で一致し、元の音とのクロスフェードで打ち消し合いや不連続が起きない。 補正は、上限を超えた分を窓の中のまだ上限に届いていないステップへ配り直し、窓の中の毎ステップで実際に進んだ位置から立て直す (220 Hz・400 Hz はほとんどの場合アンカーで合わせ終える)。 ただし低い声 (100 Hz 前後) と、220 Hz の −200 セントで差が周期の約 41% を超える場合は持ち越しが残り、20 ms ののりしろを超えることがある (既知の限界)。 補正の間は 1 周期あたり最大で約 85 セントの寄り道が起きるので、試聴で「低い声・小さい移調の音符の終わりで音高が一瞬揺れないか」を確かめる。 `psola_shift` はサンプルレートを知らないので、50 ms は `psola_shift_with_span(signal, marks, ratios, align_span, out)` の `align_span` で渡す (`psola_shift` は 48 kHz の 2400 を使う)。 比 1 の特例 (比の値で進め方を切り替える) とは違い、合わせ終える地点を決めるだけで、補正は比が 1 でないマークで行う。 (c) 各合成のマークに、最も近い分析のマークの切り出しを中心を合わせて足し、同じ位置に窓の値も足す。 (d) 窓の和が 1e-6 より大きいサンプルは和で割る。 和がそれ以下のサンプル (最初の合成のマークより前、最後より後) は `signal` の値を使う。 比が 1 のときは `τ_k` が分析のマークに一致し続け、隣り合う窓の和が 1 になるので、マークの間隔によらず、最初と最後のマークの間は入力と 1e-6 以内で一致する
- **`PsolaRenderer::render` の手順:** (1) 出力を範囲の元のサンプルで初期化する。 (2) 範囲と重なる有声の区間 (連続した `Voiced` のフレーム。 区間は `[i × hop, (j + 1) × hop)` を音源の長さで切ったもの) ごとに、区間の全体 (範囲の外にはみ出す部分も含む) のサンプルをチャンネルごとに取り出し、区間の中のピッチマークと、マークの時刻で `pitch_shift_curve` を線形補間した比で `psola_shift` を呼ぶ。 両チャンネルに同じマークと比を使う。 (3) 区間の両端の内側で `min(5 ms, 区間の長さ / 2)` の線形のつなぎ (元 → PSOLA、PSOLA → 元) を掛けて、範囲と重なる部分を出力に書く (有声の区間の外のサンプルは元のまま)。 (4) 無音化した音符ごとに、`src` の内側で始まり 5 ms で 1→0、終わり 5 ms で 0→1 (範囲が 10 ms 未満なら半分ずつ)、その間 0 の線形の係数を掛ける。 (5) のりしろ (範囲の始まりから最初の音符の始まりまで、最後の音符の終わりから範囲の終わりまで) では、元のサンプルとレンダリング結果を線形にクロスフェードする (範囲の端で元 100%、音符の端でレンダリング 100%)。 のりしろが 0 の側ではクロスフェードしない。 並列にしない (同じ入力からビット単位で同じ結果)
- **フォルマントの母音** (`crates/vox-testkit/src/formant.rs`): `pub fn formant_envelope_db(frequency: f64) -> f64` (3 つの 2 極の共振 F1 = 700 Hz・帯域 130 Hz、F2 = 1220 Hz・帯域 70 Hz、F3 = 2600 Hz・帯域 160 Hz の振幅応答 `F^2 / sqrt((F^2 − f^2)^2 + (B f)^2)` の積の dB) と `pub fn formant_voice(sample_rate: u32, frames: usize, pitch_cents: impl Fn(usize) -> f64, amplitude: impl Fn(usize) -> f64) -> FormantVoice`。 `pub struct FormantVoice { pub samples: Vec<f32>, pub cycle_starts: Vec<usize> }`。 各サンプルで基本の位相を積算し、ナイキストの 0.9 倍以下の各倍音 k を振幅 `10^(formant_envelope_db(k f(t)) / 20)` (全体を最大 0.3 に正規化) で足す。 `cycle_starts` は基本の位相が 2π の倍数を越えたサンプル (テストが与えるピッチマークの正解)
- **音質の回帰テストの置き場所と測り方:** `crates/vox-core/tests/psola_quality.rs`。 信号は 48000 Hz、0.1 秒の無音 + 1.0 秒の母音 (始まりと終わりに 5 ms の上げ下げ) + 0.1 秒の無音。 音高は 100・220・400 Hz の一定と、220 Hz を中心にしたビブラート (5.5 Hz、±50 セント)。 解析のフレームの値は `AnalysisFrames::new` で与える (ホップ 240、母音のフレームは `Voiced` で F0 は正解、ドリフトは 0、ほかは `Silence`)。 ピッチマークは `cycle_starts`。 音符は母音の範囲の 1 つ (中心音高の解析値は正解の中心)。 判定対象は音符の始まりと終わりから 50 ms を除いた範囲。 F0 は変換後の音を `Pyin` で測り、判定対象のフレームで `|Pyin の F0 − target_pitch_curve|` の中央値を取る。 解析のフレーム i の F0 の正解と目標は、サンプル `i × hop` の瞬時の音高とする (Pyin のフレームの時刻の取り方をコードで確かめ、違えばそれに合わせて報告する)。 倍音の振幅は、判定対象の中の 10 ms ごとの時刻 t で、t を中心に目標の周期の 4 倍の長さの Hann 窓で切り出し、テストのコードの中に書いた直接の DFT (Goertzel) で、目標の F0 の k 倍 (5 kHz 以下) の ±F0/2 を 1 Hz 刻みで評価した最大の振幅 (dB) を倍音の振幅とする (中心の周波数だけで評価しない。 依存は足さない)。 差 `振幅 − formant_envelope_db(k f)` から全体の平均を引いた値の二乗平均の平方根を包絡の差とする。 **測定器の確かめ:** 変換しない元の信号 (一定の音高・ビブラート・ドリフトの 3 種。 移調量 0 の目標) を同じ方法で測り、F0 の誤差の中央値が 1 セント以下、包絡の差が 0.5 dB 以下であることを最初のテストで確かめる。 これを満たせない測り方なら、PSOLA の合否を判定できないので BLOCKED で報告する
- **試聴のコマンド:** `crates/vox-core/examples/shift_vocal.rs` は `vox_core::dev::shift_vocal::run(args: &[String], workspace_root: &Path) -> Result<(), String>` を呼ぶだけ (`workspace_root` は `concat!(env!("CARGO_MANIFEST_DIR"), "/../..")`)。 本体は `crates/vox-core/src/dev/shift_vocal.rs` (`#[doc(hidden)] pub mod dev`)。 PCM (インターリーブ)・チャンネル数・サンプルレート・移調量から中間の結果 (`AnalysisFrames`・`PitchMarks`・編集した `Vec<Arc<Phrase>>`・`Vec<PlannedSegment>`) を返す `pub fn prepare(...) -> Prepared` と、それから出力のサンプルを作る `pub fn render(...) -> Vec<f32>` に分け、`run` もテスト (R12) もこれを使う。 入力のデコードは vox-io の `DefaultDecoder::decode` に自前の `DecodeSink` を渡してメモリに集める (PCM のキャッシュを書かない)。 解析は `to_mono` → `analyze_vocal(&Pyin::new())` → `estimate_pitch_marks` → round 1 の解析のジョブと同じ音符の作り方 (`notes_from_output` を `pub(crate)` のまま `dev` から呼ぶ) → すべての音符の `center.manual = Some(base + 移調量)`。 出力は `wav_f32` で組み立てる。 エラーの文は `使い方: shift_vocal <ボーカルのファイル> <移調量 (セント)> <出力のファイル>`、`移調量は -1200 以上 1200 以下の整数で指定してください: <値>`、`入力を読めません: <理由>`、`出力のファイルがリポジトリの作業ツリーの中にあります: <パス>`、`出力のファイルが入力と同じです`、`出力のファイルがすでにあります: <パス>`。 **作業ツリーの判定:** 禁止するフォルダは `workspace_root`、その `.git` から求めた main のチェックアウト (`.git` がファイルなら `gitdir:` の先の `commondir` を辿った共通の `.git` の親、フォルダなら `workspace_root` 自身)、共通の `.git` の `worktrees/*/gitdir` に書かれた各 worktree の `.git` の親。 出力のファイルの親フォルダを `canonicalize` し、`canonicalize` した禁止のフォルダのどれかで始まれば拒む (git を起動しない)
- **各検証項目の手段:** すべて `cargo test`。 R1・R2・R3・R8 の音質の部分・R9 の F0・R17 は `crates/vox-core/tests/psola_quality.rs`。 R4・R5・R6 のビット単位・R8 の長さと端と決定性・R9 のビット単位・R10・R11 は `crates/vox-render/tests/psola_renderer.rs`。 R6・R16 の判定は vox-model の単体テスト。 R7・R16 の計画は `crates/vox-render/src/plan.rs` の tests。 R12・R13 は `crates/vox-core/tests/shift_vocal.rs`。 R15 は文書のタスクの確かめのコマンド

## Review Focus

- 有声の区間がレンダリングの範囲の外まで続く → 範囲の外のサンプルは出力に入らず、のりしろの中で元の音へつながる (Task 5 のテスト)
- マークが 0・1 個の有声の区間、ピッチマークのない (空の) `PitchMarks` → panic せず元のサンプル (Task 3・5)
- 移調量 0 (manual = base) → `plan_segments` で音源を参照し、試聴のコマンドの出力が入力とビット単位で同じ (Task 2・7)
- 音源の先頭・末尾に接するフレーズ → 範囲が `[0, source_frames)` を出ない (Task 2)
- 出力先が worktree の中・main のチェックアウトの中・`..` を含むパス・大文字小文字の違うパス → 拒む (Task 7)

---

### Task 1: `Note::has_render_edit`

**Files:** Modify `crates/vox-model/src/analysis.rs`
**Interfaces:** Produces `Note::has_render_edit(&self) -> bool`

- [ ] **Step 1: テストを書く** (`analysis.rs` の tests): R6 (中心音高・揺れの倍率・ドリフトの倍率の `manual` のそれぞれだけを解析値と違う値で持つ音符と `muted` だけで真。 `gain_db`・`timing` の `manual` だけと、手で直した値のない音符で偽) と R16 (3 つの `manual` を解析値と同じ値で 1 つずつと 3 つすべてで偽、`f64::from_bits(base.to_bits() + 1)` の 1 ULP 違いで真、解析値 `0.0` に `manual` `-0.0` で偽、`manual` が NaN で真)。 `has_manual_edit` の既存テストは変えない
- [ ] **Step 2〜4:** 失敗の確認、実装、成功の確認 (`cargo test -p vox-model`)
- [ ] **Step 5: コミット** (`feat: 音を作り直す編集値を持つ音符の判定を加える`)

### Task 2: `plan_segments`

**Files:** Create `crates/vox-render/src/plan.rs`。 Modify `crates/vox-render/src/lib.rs`
**Interfaces:** Consumes Task 1。 Produces `plan_segments`、`PlannedSegment`

- [ ] **Step 1: テストを書く** (48000 Hz。 20 ms = 960 フレーム)
  - 編集値を持つフレーズがない (フレーズなし、`gain_db`・`timing` の `manual` だけ、解析値と同じ値の `manual` だけ) → `[Source(0..N)]`
  - R7: 編集値を持つフレーズの前後の隣のフレーズとの間が 0・39 ms (1872)・40 ms (1920)・41 ms (1968)・100 ms (4800) のそれぞれで、隣が編集値を持つときと持たないときに、のりしろが 0・936・960・960・960。 レンダリングの範囲が隣の音符にかからず、2 つのレンダリングの範囲が重ならない
  - 音源の先頭 (音符の始まり 100) と末尾 (音符の終わり N − 100) に接するフレーズ → 範囲は 0 と N で切り詰め
  - 列が `[0, N)` を隙間・重なりなく覆い、隣り合う `Source` は 1 つにまとまる
  - R16: 同じ値の `manual` と違う値の `manual` の音符を含むフレーズはレンダリングの範囲になる
- [ ] **Step 2〜4:** 失敗の確認、実装、成功の確認 (`cargo test -p vox-render`)
- [ ] **Step 5: コミット** (`feat: セグメントの計画 plan_segments を加える`)

### Task 3: PSOLA の部品とフォルマントの母音

**Files:** Create `crates/vox-dsp/src/psola.rs`、`crates/vox-testkit/src/formant.rs`。 Modify 両方の `lib.rs`
**Interfaces:** Produces `vox_dsp::psola_shift`、`vox_testkit::{formant_voice, formant_envelope_db, FormantVoice}`

- [ ] **Step 1: テストを書く**
  - `psola_shift`: 比 1 で、最初と最後のマークの間が入力と 1e-6 以内で一致。 周期 480 のパルス列 (`pulse_train`) に比 `2^(200/1200)` で、出力のパルスの間隔 (極大の位置の差) が `round(480 / 2^(1/6)) = 428` ±1。 マーク 0 個・1 個で出力 = 入力。 同じ入力で 2 回同じビット列
  - `formant_envelope_db`: 700 Hz・1220 Hz・2600 Hz が近くの周波数 (±100 Hz) より大きい (極大)。 `formant_voice` の `cycle_starts` が一定の 200 Hz で 240 おき (±1)
- [ ] **Step 2〜4:** 失敗の確認、実装、成功の確認 (`cargo test -p vox-dsp -p vox-testkit`)
- [ ] **Step 5: コミット** (`feat: PSOLA の部品とフォルマントを持つ母音の合成信号を加える`)

### Task 4: 目標のピッチカーブ

**Files:** Create `crates/vox-render/src/target.rs`。 Modify `crates/vox-render/src/lib.rs`
**Interfaces:** Produces `pitch_shift_curve`、`target_pitch_curve`

- [ ] **Step 1: テストを書く** (`AnalysisFrames::new` で与えた値。 ホップ 240)
  - 1 音符で `center.manual = base + 200`: 判定のフレームの変化量が 200 (音符の始まりの W = 50 ms のつなぎの中を除く)。 音符の外の有声のフレームは 0、無声は 0
  - 揺れの倍率 0・0.5・2 とドリフトの倍率 0・0.5・2 で、目標が式どおり (literal の値で比べる)
  - R17 の目標側: 変化量 0 と 200 の隣り合う 2 音符で、境界の前後 50 ms の中で目標が単調に移り、50 ms より離れたフレームで生の目標と等しい。 100 ms 未満の音符 (60 ms) では W = 30 ms
- [ ] **Step 2〜4:** 失敗の確認、実装、成功の確認
- [ ] **Step 5: コミット** (`feat: 音符の編集値から目標のピッチカーブを求める`)

### Task 5: `VoiceRenderer` と `PsolaRenderer`

**Files:** Create `crates/vox-render/src/renderer.rs`、`crates/vox-render/tests/psola_renderer.rs`。 Modify `crates/vox-render/Cargo.toml` (`vox-dsp` を足す。 dev-dependencies に `vox-testkit`)、`lib.rs`
**Interfaces:** Consumes Task 2〜4。 Produces `VoiceRenderer`、`PhraseRenderInput`、`RenderedSegment`、`PsolaRenderer`

- [ ] **Step 1: テストを書く** (`formant_voice` と、テストの `SourceSamples` の実装)
  - R4: 無音化した音符の範囲の内側の両端 5 ms を除くサンプルがすべて 0、両端 5 ms で係数が単調、範囲の外は無音化しない場合と等しい。 10 ms 未満 (8 ms) の音符で半分ずつ。 直前の無声 (雑音) のフレームのサンプルは無音にならない
  - R5: 有声の区間から 10 ms より離れた無声 (雑音)・無音のサンプルが元とビット単位で同じ (10 ms ちょうどの前後で確かめる)
  - R6: 中心音高の `manual` に加えて `gain_db` の `manual` を持つ音符のレンダリングが、持たない場合とビット単位で同じ
  - R8 (長さ・端・決定性): 長さが範囲のフレーム数 × チャンネル数、のりしろが 1 フレーム以上の側の端のサンプルが元と等しい、編集していない音符の範囲が元とビット単位で一致しない、2 回と rayon のプールのスレッド 1・4 でビット単位で同じ
  - R9: 左右が同じステレオで左右の結果がビット単位で同じ
  - R10: テスト用の `VoiceRenderer` の実装を `&dyn VoiceRenderer` として `PsolaRenderer` と同じ関数に渡せる
  - R11: 有声のフレームが 0 個のフレーズで、範囲のサンプルが元とビット単位で同じ。 空の `PitchMarks` でも panic しない
  - Review Focus: 有声の区間が範囲の外まで続く場合、範囲の外のサンプルは出力に含まれない
- [ ] **Step 2〜4:** 失敗の確認、実装、成功の確認 (`cargo test -p vox-render`)
- [ ] **Step 5: コミット** (`feat: VoiceRenderer と PSOLA のレンダラーを加える`)

### Task 6: 音質の回帰テスト

**Files:** Create `crates/vox-core/tests/psola_quality.rs` (vox-core の既存の依存だけを使う)
**Interfaces:** Consumes Task 3〜5

- [ ] **Step 1: 測定器の確かめのテストを書き、通す** (「音質の回帰テストの置き場所と測り方」の測定器の確かめ)。 通らなければ測り方を直す。 直しても通らなければ BLOCKED
- [ ] **Step 2: 音質のテストを書く**
  - R1: 一定の 100・220・400 Hz の母音で、移調量 −400・−200・−100・−50・+50・+100・+200・+400 セントのそれぞれで、F0 の誤差の中央値 ≤ 5 セント、包絡の差 ≤ 2 dB (±50・±100)・3 dB (±200)・4 dB (±400) (Step 5 で上乗せの基準に改める)
  - R2: ビブラートの母音で R1 と同じ
  - R3: ビブラート (5.5 Hz・±50 セント) とドリフト (1 秒で +60 セントの直線) を持つ 220 Hz の母音 (ドリフトの正解をフレームに与える) を `PsolaRenderer` で直接レンダリングし、揺れの倍率とドリフトの倍率をそれぞれ 0・0.5・1・2 にして、F0 と目標の差の中央値 ≤ 5 セント。 倍率 0 の目標には揺れ (またはドリフト) がないので、目標との差の中央値 ≤ 5 セントで、揺れが残らないことを確かめる (振れ幅は Pyin のぶれで不安定なので使わない)。 中心音高の `manual` (+100) と倍率を同時に持つ音符でも同じ
  - R8 (音質): 2 音符のうち 1 つだけ +200 のフレーズで、編集していない音符の範囲の F0 の誤差 (目標は元の F0) と包絡の差が ±50 セントの基準 (5 セント・2 dB) を満たす
  - R9 (F0): 左右が違う信号 (左は 220 Hz の母音、右は同じ音高の列で位相を 90 度ずらし、倍音の振幅を 1/k にした `voice` 相当の信号。 ピッチマークは左の `cycle_starts`) のステレオで、左右とも R1 の基準
  - R17: 一定の 220 Hz の母音の同じ有声の区間で隣り合う 2 音符 (後ろだけ +200) で、境界の前後 50 ms の中の隣り合う解析のフレームの変換後の F0 の差が 200 セントより小さく、50 ms より離れたフレームで目標との差が 5 セント以下
- [ ] **Step 3: 成功を確かめる** (`cargo test -p vox-core --test psola_quality`)。 基準を満たさなければ、基準を変えずに PSOLA の実装 (Task 3・5 の部品) を直す。 直せなければ BLOCKED で、移調量ごとの実測値を添えて報告する。 テストの実行時間 (デバッグビルド) を報告する。 120 秒を超えるなら、母音の長さを 0.6 秒にしてよい (報告する)
- [ ] **Step 4: コミット** (`test: PSOLA の音質の回帰テストを加える`)
- [ ] **Step 5: 包絡の基準を上乗せの 2 段に改める** (feature doc の 2026-12-13 の改訂。 PR #125)
  - `ideal_envelope_rms(pitch_hz: f64, shift_cents: f64) -> f64` をテストに足す。 求め方は `docs/thoughts/2026-12-13-f047-envelope-criterion-at-400hz.md` の `## 理想の復元の差の取り決め` のとおり (元の倍音 k·f を 20 kHz を超えるまで、目標の倍音 k·t ≤ 5 kHz、dB の線形補間、f より下は f の値、平均を除いた RMS)。 値は `formant_envelope_db` から求め、`PsolaRenderer` を使わない。 ビブラートは中心 220 Hz の −50〜+50 セントを 5 セント刻みにした 21 個の音高での最大
  - `ideal_envelope_rms` のテスト: 移調量 0 で 0 (1e-9 以下)。 2026-12-13 の調べの値と合う: 400 Hz −100 セントで 2.77 dB、220 Hz +100 セントで 1.43 dB、100 Hz −400 セントで 0.22 dB (それぞれ ±0.01)
  - R1・R2: 判定を `envelope_rms − ideal_envelope_rms ≤ 段の基準` に改める。 段は信号の中心の音高で決め、220 Hz 以下 (ビブラートを含む) は 1.5 dB、220 Hz より上は 5.5 dB。 出力に、変換後の差・理想の復元の差・上乗せの 3 つを出す。 `envelope_limit` は消す
  - R8: 編集していない音符は移調量 0 なので、上乗せは変換後の差そのもの。 基準は 220 Hz の段の 1.5 dB
  - 段の境のテスト: 段を返す関数 (`envelope_excess_limit(center_hz: f64) -> f64`) が 220.0 で 1.5、220.0 より少し上 (220.001) で 5.5、400.0 で 5.5
  - 成功を確かめ (`cargo test -p vox-core --test psola_quality`)、コミット (`test: 包絡の基準を理想の復元からの上乗せに改める`)

### Task 7: 試聴のコマンド

**Files:** Create `crates/vox-core/src/dev/mod.rs`、`crates/vox-core/src/dev/shift_vocal.rs`、`crates/vox-core/examples/shift_vocal.rs`、`crates/vox-core/tests/shift_vocal.rs`。 Modify `crates/vox-core/src/lib.rs` (`#[doc(hidden)] pub mod dev;`)
**Interfaces:** Consumes Task 1・2・5。 Produces `vox_core::dev::shift_vocal::run`

- [ ] **Step 1: テストを書く** (`TempDir` と `wav_f32` の合成信号。 `workspace_root` はテストが作った一時フォルダの疑似リポジトリ (`.git` フォルダを持つ main と、`.git` ファイルを持つ worktree) を渡す)
  - R12: 出力が入力と同じサンプルレート・チャンネル数・フレーム数の 32-bit float の WAV。 `Source` の範囲は入力とビット単位で同じ、`Render` の範囲は `plan_segments` と `PsolaRenderer` で直接作った結果とビット単位で同じ。 移調量 0 で全サンプルが入力と同じ。 −1200・1200 は受け付け、−1201・1201・`1.5`・`abc` は拒む
  - R13: 出力が疑似の worktree の中・疑似の main のチェックアウトの中 (worktree の外)・入力と同じ・すでにある・引数が 2 つ・入力が読めない、のそれぞれで `Err`、何も書かず、入力のバイト列が変わらない。 外 (一時フォルダの別の場所) なら `Ok`
- [ ] **Step 2〜4:** 失敗の確認、実装、成功の確認 (`cargo test -p vox-core --test shift_vocal` と `cargo build --release -p vox-core --example shift_vocal`)
- [ ] **Step 5: コミット** (`feat: 試聴のコマンド shift_vocal を加える`)

### 試聴 (オーケストレーター)

Task 1〜7 が終わり R1〜R13 が成功したら、オーケストレーターが実装を止め、ユーザーに試聴を依頼する (feature doc の `### 試聴`)。 合否と所見が伝わるまで Task 8 に進まない。

### Task 8: 文書と試聴の記録

**Files:** Create `docs/adr/<次の番号>-psola-behind-voice-renderer.md` (`- 対象クレート: なし`。 計画の時点では 0032)、`docs/thoughts/YYYY-MM-DD-psola-listening.md`。 Modify `docs/tech-spec.md` (`## ボーカル処理` の「差し替え可能にする」、`## テスト戦略` の「音質の回帰テスト」の行、`## フェーズごとの実装の要点` の round 2 の行)、`docs/glossary.md` (`VoiceRenderer`、`PsolaRenderer`、のりしろ、目標のピッチカーブ、`plan_segments`、`Note::has_render_edit`)

- [ ] **Step 1:** 試聴の記録 (日付、8 通りの移調量、移調量ごとの所見、ユーザーが伝えた合否。 音源・楽曲が分かる情報は書かない)
- [ ] **Step 2:** ADR (決定、理由: design doc の `## 検討した代替案`、試聴の結果)
- [ ] **Step 3:** tech-spec の 3 箇所と glossary
- [ ] **Step 4: 確かめる:** `pwsh scripts/check-adr.ps1` の最後の行が `True`、`Select-String -Path docs/glossary.md -Pattern 'VoiceRenderer|PsolaRenderer|plan_segments|has_render_edit|のりしろ|目標のピッチカーブ'` が 6 行以上
- [ ] **Step 5: コミット** (`docs: PSOLA の採否と試聴の結果を ADR・仕様・用語集に書く`)
