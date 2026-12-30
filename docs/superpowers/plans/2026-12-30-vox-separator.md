# vox-separator Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 曲をボーカルとカラオケに分ける別のプロセス `vox-separator.exe` と、それを起動するアプリの側の口 `VocalSeparator` を作る (Issue #466)。

**Architecture:** モデルの一覧と GPU の下限の判定は vox-model、複素数の STFT は vox-dsp、独自のチャンク付きの WAV の書き込みは vox-io に置く。 新しいクレート vox-separator は、音の計算と引数・出力の処理をライブラリに持ち、GPU の一覧と推論は `Backend` のトレイトの裏に置いて、偽物で確かめる。 vox-core の `ProcessSeparator` が子のプロセスを起動し、ジョブ オブジェクトでアプリと一緒に終わらせる。

**Tech Stack:** Rust、ort 2.0.0-rc.15 (load-dynamic、WebGPU)、windows 0.62 (DXGI、D3D12)、windows-sys 0.61 (ジョブ オブジェクト)、realfft、rubato、serde_json

**Spec:** `docs/superpowers/specs/2026-12-28-f224-vox-separator.md`、`docs/superpowers/specs/2026-12-28-vocal-separation-design.md` (契約の正本)、`docs/adr/0058-onnxruntime-webgpu.md` (`### f224 と f248 が守ること`)

## Global Constraints

- 引数、標準出力、終了コード、出力の WAV、使える GPU の定義は design doc の「契約」を正本とする
- vox-separator の通常の依存のうち、ワークスペースのものは vox-model、vox-dsp、vox-io だけ。 vox-core は ort に依存しない。 vox-app は vox-core だけを通す
- ort は `=2.0.0-rc.15`、`default-features = false`、feature は `std`、`load-dynamic`、`api-31`、`webgpu`
- 普段のビルド、テスト、CI では、DLL もモデルも要らず、取りにも行かない。 テストは `target/debug` に DLL が置いてあっても結果が変わらない
- 1 GB = 1,000,000,000 バイト。 下限ちょうどは使える
- 今の `vox_dsp::Stft` と `vox_dsp::hann`、`export_wav` の出力は変えない
- GPU をソフトウェアの旗だけで選ばない。 専用メモリの下限の判定を必ず通す
- WebGPU の登録に `error_on_failure` を必ず付ける。 `done` の行を flush した後は自分を `TerminateProcess` で終える
- vox-separator は通信しない
- `scripts/build-package.ps1` と配布物の中身は変えない (f248 の範囲)。 `docs/superpowers/specs/` は変えない
- 期待値は literal か、独立に書いた計算で作る。 境界は両側を確かめる。 識別子は英語、コメントと文書は日本語
- 公開リポジトリなので、個人のパス、音源、曲名、モデル、DLL を書かない・入れない
- 並走するセッションがあるので、ビルドは対象のクレートに絞る。 ワークスペース全体のテストはコミットの前に 1 回だけ

## 決めたこと (`## 実装計画で決めること` への答え)

- **ort と DLL**: feature は上のとおり。 DLL は実行ファイルと同じフォルダの `onnxruntime.dll` と `dxcompiler.dll` を絶対パスで読む。 `probe` でも `separate` でも、引数を読んだ直後に、2 つがあることと `LoadLibraryExW` で読めることを確かめ、だめなら `runtime`。 CPU で動かすときも 2 つとも要る
- **GPU の調べ方と指定**: `windows` クレートの DXGI。 `EnumAdapters1` の一覧から選び、LUID を覚え、`EnumAdapterByGpuPreference(HIGH_PERFORMANCE)` のうち D3D12 のデバイスを作れるものを 0 から数えた番号を `adapterIndex` に渡す (ADR 0058)。 番号が見つからなければ `gpu`
- **ソフトウェアの GPU**: 旗が立っているもの、または vendor `0x1414` かつ device `0x008c` (Microsoft Basic Render Driver)
- **専用メモリが同じ 2 つ**: `EnumAdapters1` の順で先のもの。 `probe` と `separate` は同じ関数で選ぶ
- **下限の調べ直し**: `separate --device gpu` でも調べ直し、満たさなければ `gpu`。 アプリが調べた後に GPU が変わることがあるため
- **本家版の `--device cpu`**: design doc の表が「使えない」としているので `usage`
- **丸め**: 進み = 区間の長さ × 10 ÷ 11 の切り捨て (440,599 と 320,727)。 重みの傾きは区間の長さ ÷ 10 の切り捨て (48,465 と 35,280) で、`i ÷ (傾き − 1)`。 f247 の試作と同じ
- **独自のチャンク**: 名前は `utsp`、`fmt ` の後で `data` の前。 中身は UTF-8 の JSON `{"from":"<ハッシュ>","model":"<識別子>"}` (この鍵の順、空白なし)。 vox-io に `write_wav` を足して書く
- **出力の書き方**: 渡されたパスに直接書く。 一時ファイルとリネームは使わない。 途中で止められたときに、呼び出す側が知らない名前のファイルを残さないため
- **計算の精度**: f32。 16 bit への丸めと引き算は f64。 区間は 1 つずつ処理する
- **大きすぎる入力**: 有限でも ±65536 を超える値は、モデルに渡す音だけ ±65536 に収める (リサンプラーの上限と同じ)
- **進み具合**: `total` = 区間の数 + 2。 入力を読み終えると 0、モデルを読み終えると 1、区間ごとに 1 ずつ、2 つの WAV を書き終えると `total`
- **モデルの出力が有限でない**: `other`
- **子のプロセスの終わらせ方**: 起動ごとにジョブ オブジェクト (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) を作って子を入れる。 アプリが異常終了しても OS がハンドルを閉じて子を止める。 ジョブを作れないときは警告をログに残して続ける。 起動から入れるまでのごく短い間にアプリが落ちた場合だけは残りうる
- **`done` の後**: 10 秒待って終わらなければ止め、成功とする (書き終えているため)。 `probe` は 60 秒で打ち切り `Other`
- **優先度**: 子は `BELOW_NORMAL_PRIORITY_CLASS` で動かす。 分離の間も再生が途切れないようにするため
- **偽物の渡し方**: `vox_separator::run` が `&dyn Backend` を受け取る。 プロセスの側は、`harness = false` のテストの実行ファイルを `vox-separator.exe` の名前で写し、`probe`・`separate` で呼ばれたら偽物の `Backend` で `run` を動かす。 動きは `--model-dir` のフォルダの `scenario.txt` で選ぶ
- **許す誤差**: T1 は 44.1 kHz で f32 の差の絶対値が 1e-4 以下、16 bit で 1 段以下。 リサンプルの入る位置の確かめは、1 kHz の正弦波で、両端 0.1 秒を除く差の RMS が原曲の RMS より 40 dB 以上小さいこと。 T2 の和は 1/32768 以下
- **T16 でそろえるもの**: 入力は f247 と同じ 44.1 kHz の曲なので、レート、位置、端の切り方はそろっている。 `vox-separator` の 16 bit の出力を 32768 で割って、Python 版の 32 bit float とそのまま比べる。 Python 版には丸めを掛けない (丸めの差は −98 dBFS 前後で、40 dB の判定に響かない)。 満たさないときに、丸めと ±1 の切り詰めを Python 版にも掛けて原因を分ける
- **T10**: 通常とビルド用の依存 (`cargo tree -e normal,build`) を見る。 開発用は実行ファイルに入らず、vox-core に後で通信のクレートが入る (f225) ので見ない。 通信用とみなす名前はテストに literal で持つ

## Review Focus

1. 有限だが極端に大きい値 (1e30) の入った曲: panic せず、有限な出力で終わる → Task 4
2. 子が JSON でない行や知らない `type` の行を出す: 読み飛ばして続ける → Task 7
3. 子が標準エラーに大量に書く: 詰まらず、ログの量に上限がある → Task 7
4. モデルのファイルが片方だけある、大きさが違う: `gpu` でなく `model` になる → Task 6
5. 出力先のフォルダがない、書けない: `output` になり、panic しない → Task 5

---

### Task 1: モデルの一覧と、使える GPU の判定

**Files:**
- Create: `crates/vox-model/src/separation.rs`
- Modify: `crates/vox-model/src/lib.rs`

**Interfaces:**
- Produces:

```rust
pub struct SeparationModelFile { pub name: &'static str, pub bytes: u64, pub sha256: &'static str }
pub struct SeparationModel {
    pub id: &'static str, pub setting_name: &'static str, pub display_name: &'static str,
    pub size_label: &'static str, pub author: &'static str, pub license: &'static str,
    pub source: &'static str,   // `huggingface.co/<配布元>`
    pub revision: &'static str, pub min_gpu_bytes: u64, pub runs_on_cpu: bool,
    pub files: &'static [SeparationModelFile],
}
impl SeparationModel { pub fn gpu_is_sufficient(&self, dedicated_bytes: u64) -> bool }
pub const SEPARATION_MODELS: &[SeparationModel];   // 先頭が既定 (蒸留版)
pub fn separation_model(id: &str) -> Option<&'static SeparationModel>;
```

- [ ] **Step 1:** テストを書く。 `the_list_matches_the_design_doc` (design doc の 2 つの表の全項目を literal で比べる。 2 行で、蒸留版が先)、`the_gpu_limit_is_inclusive` (蒸留版 2,999,999,999 は偽・3,000,000,000 は真、本家版 5,999,999,999 は偽・6,000,000,000 は真、0 は両方偽)、`an_unknown_id_is_not_found`
- [ ] **Step 2:** スタブで RED (`cargo test -p vox-model separation`)
- [ ] **Step 3:** 実装する。 値は design doc の `### 契約: モデルの一覧` から写す
- [ ] **Step 4:** GREEN と `cargo clippy -p vox-model --all-targets -- -D warnings`
- [ ] **Step 5:** コミット `feat: 分離モデルの一覧と使える GPU の判定を加える (#466)`

### Task 2: 複素数の STFT と逆変換

**Files:**
- Create: `crates/vox-dsp/src/complex_stft.rs`
- Modify: `crates/vox-dsp/src/window.rs` (`hann_periodic`)、`crates/vox-dsp/src/lib.rs`

**Interfaces:**
- Produces:

```rust
pub fn hann_periodic(len: usize) -> Vec<f64>;            // 0.5 − 0.5 cos(2πn / len)
pub use realfft::num_complex::Complex32;
pub struct ComplexStft { /* 窓と FFT の計画 */ }
impl ComplexStft {
    pub fn new(frame_len: usize, hop: usize) -> ComplexStft;   // frame_len は 2 以上の偶数、hop は 1 以上。 違えば panic
    pub fn bin_count(&self) -> usize;                          // frame_len / 2 + 1
    /// 枠 t は signal の t × hop から始まる。 信号の外は 0。 正規化なし。 並びは [枠][周波数]
    pub fn analyze(&self, signal: &[f32], frames: usize) -> Vec<Complex32>;
    /// 逆変換 (1/N) に同じ窓を掛けて重ね足し、窓の 2 乗の和 (下限 1e-8) で割り、先頭から len サンプルを返す。 直流とナイキストの虚部は捨てる
    pub fn synthesize(&self, spectrum: &mut [Complex32], len: usize) -> Vec<f32>;
}
/// 端を繰り返さない反射で前後に pad サンプルを足す。 はみ出しが長ければ反射を繰り返す。 1 サンプルの音は無音で埋める。 空なら 2 × pad の無音
pub fn reflect_pad(signal: &[f32], pad: usize) -> Vec<f32>;
```

- [ ] **Step 1:** テストを書く
  - `periodic_hann_has_known_values`: 長さ 4 が `[0.0, 0.5, 1.0, 0.5]` (1e-12)
  - `analyze_of_a_unit_impulse_at_the_window_peak_is_flat`: 長さ 8・hop 8、`signal[4] = 1.0` の枠 0 の全 5 ビンの大きさが 1.0 で、符号が `(-1)^k` (1e-6)
  - `the_bin_of_a_cosine_has_half_the_window_sum`: 長さ 16、`cos(2π × 3n/16)` のビン 3 の実部が 4.0 (窓の和 8 の半分)、虚部 0 (1e-5)
  - `synthesize_restores_the_signal`: (2048, 441) と (4096, 1024) で、乱数でない決まった波形 (2 つの正弦波の和) を反射で足して往復し、両端を含め差が 1e-5 以下
  - `imaginary_dc_and_nyquist_are_ignored`: 直流とナイキストに虚部を入れても panic せず、入れないときと同じ結果
  - `reflect_pad_*`: `[1,2,3]`・pad 2 → `[3,2,1,2,3,2,1]`、`[1,2]`・pad 3 → `[2,1,2,1,2,1,2,1]`、`[5]`・pad 2 → `[0,0,5,0,0]`、空・pad 2 → 4 つの 0
- [ ] **Step 2:** スタブで RED (`cargo test -p vox-dsp complex_stft`、`periodic`)
- [ ] **Step 3:** 実装する (realfft の f32)。 今の `Stft` と `hann` は変えない
- [ ] **Step 4:** GREEN、`cargo test -p vox-dsp`、clippy
- [ ] **Step 5:** コミット `feat: 複素数の STFT と逆変換、反射の足し方を加える (#466)`

### Task 3: 独自のチャンクを持つ WAV を直接書く

**Files:**
- Modify: `crates/vox-io/src/wav_write.rs`、`crates/vox-io/src/wav_export.rs`、`crates/vox-io/src/lib.rs`
- Test: `crates/vox-io/src/wav_write_tests.rs`

**Interfaces:**
- Produces:

```rust
pub struct WavChunk<'a> { pub id: [u8; 4], pub body: &'a [u8] }
/// path に直接書く (あれば上書き)。 chunk は `data` の前に置き、奇数の長さには詰め物を足す。 最後に同期する。
/// 失敗したときに途中のファイルが残る。 消すのは呼ぶ側。 `WavExportError::Replace` は返さない
pub fn write_wav<E>(path: &Path, spec: &WavSpec, chunk: Option<&WavChunk<'_>>,
    body: impl FnOnce(&mut WavWriter<'_>) -> Result<(), WavBodyError<E>>) -> Result<(), WavExportError<E>>;
```

- [ ] **Step 1:** テストを書く
  - `write_wav_puts_the_chunk_before_data`: 16 bit モノラル 2 フレーム、id `utsp`、中身 3 バイト `abc` のファイル全体のバイト列を literal で比べる (`RIFF` の大きさは詰め物を含む)
  - `write_wav_without_a_chunk_equals_export_wav`: 同じ内容で `export_wav` とバイト単位で同じ (16 bit と 32 bit float)
  - `a_file_with_a_chunk_is_read_by_the_decoder`: `DefaultDecoder` で読め、サンプルが一致する
  - `write_wav_reports_a_missing_folder`: ない フォルダで `Write`
  - `write_wav_counts_the_chunk_in_the_size_limit`: チャンクなしならちょうど上限に収まる frames に、2 バイトのチャンクを足すと `TooLarge` で、ファイルを作らない
  - `write_wav_reports_a_frame_count_mismatch` と `write_wav_returns_the_stop_reason`
- [ ] **Step 2:** スタブで RED
- [ ] **Step 3:** 実装する。 見出しと本体の書き込みは `export_wav` と同じ部品を使い、重複させない
- [ ] **Step 4:** GREEN、`cargo test -p vox-io`、clippy
- [ ] **Step 5:** コミット `feat: 独自のチャンクを持つ WAV を書けるようにする (#466)`

### Task 4: vox-separator の音の計算

**Files:**
- Create: `crates/vox-separator/Cargo.toml` (この時点の依存は vox-model、vox-dsp、vox-io。 `publish = false`)、`src/lib.rs`、`src/layout.rs`、`src/pipeline.rs`、`src/convert.rs`
- Test: `crates/vox-separator/tests/sound.rs`

**Interfaces:**
- Consumes: Task 1 の `SEPARATION_MODELS`、Task 2 の `ComplexStft`・`reflect_pad`・`Complex32`、`vox_dsp::{StreamResampler, INPUT_BUFFER_FRAMES, RESAMPLER_INPUT_LIMIT}`
- Produces:

```rust
// layout.rs
pub enum TensorOrder { BinChannelFrame, ChannelPartBinFrame }   // [1, 2×周波数+チャンネル, 時刻, 実虚] と [1, 左実・左虚・右実・右虚, 周波数, 時刻]
pub enum OutputMeaning { Mask, Spectrum }
pub struct ModelLayout { pub id: &'static str, pub input_name: &'static str, pub output_name: &'static str,
    pub segment: usize, pub order: TensorOrder, pub output: OutputMeaning }
impl ModelLayout { pub fn step(&self) -> usize; pub fn fade(&self) -> usize; pub fn frames(&self) -> usize;
    pub fn shape(&self) -> [i64; 4]; pub fn tensor_index(&self, channel: usize, bin: usize, frame: usize) -> (usize, usize); }
pub fn layout_for(id: &str) -> Option<&'static ModelLayout>;
// pipeline.rs
pub enum SeparateError<E> { Model(E), BadOutput(String) }       // BadOutput は長さの違いと有限でない値
pub fn segment_count(layout: &ModelLayout, frames: usize) -> usize;
pub fn separate_stereo<E>(mix: &[Vec<f32>; 2], layout: &ModelLayout,
    run: &mut dyn FnMut(Vec<f32>) -> Result<Vec<f32>, E>, after_segment: &mut dyn FnMut()) -> Result<[Vec<f32>; 2], SeparateError<E>>;
// convert.rs
pub fn sanitize(interleaved: &mut [f32]);                       // 有限でない値を 0 にする
pub fn to_model_input(interleaved: &[f32], sample_rate: u32, channels: u16) -> [Vec<f32>; 2];   // 44.1 kHz のステレオ、±65536
pub fn from_model_output(vocals: &[Vec<f32>; 2], sample_rate: u32, channels: u16, frames: usize) -> Vec<f32>; // 交互に並べた原曲の形
pub struct Stems { pub vocals: Vec<i16>, pub instrumental: Vec<i16> }
pub fn make_stems(mix: &[f32], vocals: &[f32]) -> Stems;        // 16 bit。 最も近い整数 (真ん中は偶数)、端に収める
```

- 計算は feature doc の `### 音の計算` の 1〜7 と端の扱いのとおり。 44.1 kHz ではリサンプラーを通さない
- 参考の試作は f247 の作業フォルダ (手元だけにある) の `proto/src/pipeline.rs` (読むだけ。 書き換えない)

- [ ] **Step 1:** テストを書く (T1〜T5、T13)
  - 配置: 2 つの識別子の入出力名、`shape` (`[1, 2050, 1100, 2]`、`[1, 4, 1025, 801]`)、区間、進み、傾きを literal で。 `tensor_index` は蒸留版 (右, ビン 1, 時刻 2) → `(6604, 6605)`、本家版 (右, ビン 1, 時刻 2) → `(1642853, 2463878)` を literal で。 `SEPARATION_MODELS` のすべての識別子に `layout_for` がある
  - T1: 何も変えない出力 (マスクなら 1+0i、スペクトルなら入力) で、2 つのモデルとも長さ 1,000,000 の左右で違う音の差の絶対値が全サンプルで 1e-4 以下。 頭、終わり、継ぎ目 (進みの倍数 − 足した長さ の前後) を名指しでも確かめる
  - T3: 長さ 1、2、1023、1024、1025、区間 − 1、区間、区間 + 1 で、長さが同じで、差が 1e-4 以下。 無音は無音のまま。 `segment_count` を区間 1 つと 2 つの境の両側で literal で確かめる
  - T5: マスク 0.5 で音が半分になる (蒸留版)。 本家版は出力が 0 なら入力によらず無音。 マスク `0+1i` を掛けた結果が 90 度進む (複素の掛け算を実部と虚部の別々の掛け算と取り違えない)。 左だけに音がある入力で右が無音のまま
  - T4: NaN・±∞ を含む入力で出力が有限。 1e30 を含む入力で panic せず有限。 モデルの出力に NaN が 1 つあると `BadOutput`、長さが違うと `BadOutput`
  - T2: `make_stems` の和が、±1 を超えない所で原曲 (f64) と 1/32768 以下の差。 原曲 1.5 とボーカル 0 はカラオケ 32767、−1.5 は −32768。 8000、44100、48000、384000 Hz のモノラルとステレオで長さとチャンネル数が同じ。 8000 と 384000 Hz の 1 kHz の正弦波が、何も変えないモデルで位置を保つ (`決めたこと` の 40 dB)。 モノラルは左右の平均
- [ ] **Step 2:** スタブで RED
- [ ] **Step 3:** 実装する。 元の音の写しを何枚も持たない (反射は添字で読む)
- [ ] **Step 4:** GREEN、clippy。 `cargo test -p vox-separator` が 1 分以内
- [ ] **Step 5:** コミット `feat: ボーカル分離の音の計算を加える (#466)`

### Task 5: 引数、標準出力、終了コードと分離の流れ

**Files:**
- Create: `crates/vox-separator/src/cli.rs`、`src/protocol.rs`、`src/adapter.rs`、`src/backend.rs`、`src/run.rs`、`tests/common/mod.rs` (偽物の `Backend`)、`tests/run.rs`
- Modify: `crates/vox-separator/Cargo.toml` (serde_json)、`src/lib.rs`

**Interfaces:**
- Consumes: Task 1、3、4 のもの
- Produces:

```rust
// protocol.rs
pub enum FailureKind { Other, Usage, Model, Gpu, Input, Output, Runtime }  // exit_code() は 1〜7、name() は契約の名前
pub struct Failure { pub kind: FailureKind, pub message: String }
// adapter.rs
pub struct Luid { pub high: i32, pub low: u32 }
pub struct Adapter { pub name: String, pub vendor_id: u32, pub device_id: u32, pub luid: Luid, pub dedicated_bytes: u64, pub software_flag: bool }
pub fn select_adapter(adapters: &[Adapter]) -> Option<&Adapter>;
// backend.rs
pub enum Device { Cpu, Gpu(Luid) }
pub trait Backend {
    fn check_runtime(&self) -> Result<(), String>;                 // 失敗は runtime
    fn adapters(&self) -> Result<Vec<Adapter>, String>;            // EnumAdapters1 の順
    fn open(&self, model: &'static SeparationModel, layout: &'static ModelLayout, model_dir: &Path, device: Device) -> Result<Box<dyn ModelRunner>, Failure>;
}
pub trait ModelRunner { fn run(&mut self, input: Vec<f32>) -> Result<Vec<f32>, Failure>; }
// run.rs
/// args はプログラムの名前を除いたもの。 戻り値は終了コード。 行ごとに flush する
pub fn run(args: impl Iterator<Item = OsString>, backend: &dyn Backend, stdout: &mut dyn Write) -> u8;
```

- 行の鍵と値は design doc の `### 契約: vox-separator`。 引数の順は問わない。 足りない、知らない、2 回ある引数、知らないモデル、64 桁の小文字の 16 進でない `--origin`、本家版の `--device cpu` は `usage`
- 順は、引数 → `check_runtime` → 入力を読む → GPU を選び下限を確かめる → モデルを読む → 計算 → 書く → `done`
- 入力は `vox_io::DefaultDecoder` と `check_format` で読む。 開けない、読めない、形式が範囲外、長さ 0 は `input`
- `probe` で `adapters` が失敗したら標準エラーに書き、`adapter` は `null` で成功

- [ ] **Step 1:** テストを書く
  - T7: 0 個 → `{"type":"gpu","adapter":null}`、1 個、2 個 (大きい方)、同じ大きさ 2 個 (先の方)、ソフトウェアの旗、旗のない Basic Render Driver (`0x1414`・`0x008c`)、`adapters` の失敗。 どれも終了コード 0
  - T8: 2 つのモデルで下限の 1 バイト下は `gpu`、ちょうどは `open` に選んだ LUID が渡る。 GPU なしは `gpu`。 `open` と `run` が返す `gpu` はそのまま `gpu`
  - T9: 7 種類の終了コード (1〜7) と `error` の行。 日本語と空白を含むフォルダ。 出力先のフォルダがないと `output`。 `check_runtime` の失敗は `probe` でも `runtime`
  - T6: `progress` の `done` が減らず、最後が `total` で、その後に `done` の行。 1 区間の曲の行の並びを literal で
  - T14: 同じ入力で `--origin` か `--model` だけ違うと、無音でも 2 つの出力の blake3 が違い、同じなら同じ。 ボーカルとカラオケは 16 bit、原曲と同じレート・チャンネル・フレーム数で `DefaultDecoder` で読める (T2 をファイルで)。 チャンクの中身を literal で
  - T4: 入力の WAV の NaN → 成功。 モデルの出力の NaN → `other`
- [ ] **Step 2:** スタブで RED
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** GREEN、clippy
- [ ] **Step 5:** コミット `feat: vox-separator の引数と出力、分離の流れを加える (#466)`

### Task 6: 本物の GPU の一覧、DLL、推論と、実行ファイル

**Files:**
- Create: `crates/vox-separator/src/main.rs`、`src/windows_backend.rs` (まとめ役)、`src/dxgi.rs`、`src/runtime_files.rs`、`src/onnx.rs`、`src/model_files.rs`、`tests/executable.rs`、`tests/dependencies.rs`、`docs/adr/0061-separator-windows.md`
- Modify: `crates/vox-separator/Cargo.toml` (ort、windows)、`Cargo.lock`、`docs/tech-stack.md` (要れば主要ライブラリの表)

**Interfaces:**
- Consumes: Task 5 の `Backend`・`ModelRunner`・`run`
- Produces: `vox-separator.exe`。 `pub struct WindowsBackend`、`WindowsBackend::new(dll_dir: PathBuf)`

- セッションの設定は ADR 0058 の `#### セッションの設定 (f224)` のとおり。 参考の試作は f247 の作業フォルダ (手元だけにある) の `proto/src/{gpu,session,main}.rs` (読むだけ)
- `open` は、始めに一覧のファイルがすべてあり大きさが合うことを確かめ、だめなら `model`。 セッションの作成の失敗は、GPU のとき、ort のエラーの種類がモデルの中身のもの (`NoSuchFile`・`NoModel`・`InvalidProtobuf`・`InvalidGraph`) なら `model`、ほかは `gpu`。 CPU のときは `model`。 推論の失敗は GPU なら `gpu`、CPU なら `other`
- `main` は `run` の後に標準出力を flush し、どの終了コードでも `TerminateProcess` で終える
- ADR は `windows` (対象クレート) と、vox-separator が serde_json (ADR 0012) を使うこと、vox-core が windows-sys (ADR 0016) をジョブ オブジェクトに使うことを書く。 ADR 0016 の改訂の行も足す

- [ ] **Step 1:** テストを書く
  - `model_files`: 小さな偽の一覧で、そろうと成功、1 つない・1 バイト短い・1 バイト長いは失敗し、名前がメッセージに入る
  - `runtime_files`: 2 つのどちらがなくても失敗し、名前が入る。 中身が DLL でないファイルでも失敗
  - `executable.rs`: `CARGO_BIN_EXE_vox-separator` を、日本語と空白を含む一時フォルダに写し、DLL のない所で `probe` と `separate` が終了コード 7 と `runtime` の行。 `onnxruntime.dll` だけ、`dxcompiler.dll` だけ (中身は偽) でも同じ。 引数なしは 2 と `usage`
  - `dependencies.rs` (T10、T15): `cargo tree --locked -p vox-separator -e normal,build --target x86_64-pc-windows-msvc --prefix none` に、通信のクレート (`ureq`、`reqwest`、`hyper`、`curl`、`curl-sys`、`isahc`、`attohttpc`、`minreq`、`tungstenite`、`quinn`、`h2`、`socket2`、`mio`、`tokio`、`native-tls`、`openssl`、`openssl-sys`、`schannel`、`rustls`) がない。 ワークスペースの依存が vox-dsp、vox-io、vox-model だけ。 `ort` の feature に `download-binaries` がない (`-f "{p} {f}"`)
  - `dxgi`: GPU の有無によらず、一覧の取得が panic せず、選んだものの番号がその LUID を指す (GPU がなければ何もしない)
- [ ] **Step 2:** RED (スタブ) を確かめる
- [ ] **Step 3:** 実装する
- [ ] **Step 4:** GREEN、clippy、`cargo deny check licenses`、`pwsh scripts/check-adr.ps1` が `True`、`pwsh scripts/update-license-notices.ps1 -Check`
- [ ] **Step 5:** コミット `feat: vox-separator の実行ファイルを加える (#466)`

### Task 7: アプリの側から起動する口

**Files:**
- Create: `crates/vox-core/src/vocal_separator.rs` (トレイトと型)、`crates/vox-core/src/process_separator.rs`、`crates/vox-core/src/child_job.rs`、`crates/vox-core/src/process_separator_tests.rs`、`crates/vox-separator/tests/process.rs` (`harness = false`)
- Modify: `crates/vox-core/Cargo.toml` (windows-sys)、`crates/vox-core/src/{lib,session,test_support}.rs`、`crates/vox-separator/Cargo.toml` (`[[test]]`、開発用に vox-core)

**Interfaces:**
- Produces (vox-core から公開。 `SeparationModel`・`SEPARATION_MODELS`・`separation_model` も再公開する):

```rust
pub struct GpuAdapter { pub name: String, pub dedicated_bytes: u64 }
pub enum SeparationDevice { Gpu, Cpu }
pub struct SeparationRequest<'a> { pub samples: &'a [f32], pub sample_rate: u32, pub channels: u16, pub origin: SourceHash,
    pub model: &'static SeparationModel, pub model_dir: &'a Path, pub device: SeparationDevice,
    pub input: &'a Path, pub vocals: &'a Path, pub instrumental: &'a Path }
pub enum SeparationError { Cancelled, ProgramMissing, Usage, Model, Gpu, Input, Output, Other }
pub trait VocalSeparator: Send + Sync {
    fn probe(&self, progress: &dyn AnalysisProgress) -> Result<Option<GpuAdapter>, SeparationError>;   // 進み具合は報告しない。 キャンセルだけを見る
    fn separate(&self, request: &SeparationRequest<'_>, progress: &dyn AnalysisProgress) -> Result<(), SeparationError>;
}
pub struct ProcessSeparator; // new(program: PathBuf)、beside_current_exe()
// SessionConfig に `pub vocal_separator: Arc<dyn VocalSeparator>` (既定は ProcessSeparator::beside_current_exe())
// Session に `pub fn vocal_separator(&self) -> Arc<dyn VocalSeparator>`
```

- 失敗の見分け: `vox-separator.exe` がない、終了コード 7、`0xC0000135`・`0xC0000139`・`0xC000007B` は `ProgramMissing`。 2〜6 は表のとおり。 ほかと、0 で `done` の行がないときは `Other`。 入力の一時 WAV を書けないときは `Output`、4 GB を超えるときは `Input`
- 標準入力は空、標準出力と標準エラーはそれぞれ別のスレッドで読む。 `CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS`。 キャンセルは 50 ms ごとに見る。 止めた後は 5 秒を上限に終わりを待ってから戻る (呼び出す側がファイルを消せるように)
- `message` と標準エラーは tracing に残す。 標準エラーは 1 回の起動で 200 行、1 行 1,000 文字まで。 超えた分は行数だけを残す。 UTF-8 でないバイトは置き換える

- [ ] **Step 1:** テストを書く
  - vox-core (`process_separator_tests.rs`): 行の読み取り (知らない `type`、JSON でない行、`adapter` の `null` と値、負や `total` 0 の進み具合を捨てる)、終了コードと `done` の有無から結果を決める表、ないプログラムで `ProgramMissing`、`SessionConfig` に渡した偽物が `Session::vocal_separator` から出る
  - `tests/process.rs`: 自分の実行ファイルを「日本語 と 空白」のフォルダに `vox-separator.exe` として写し、`ProcessSeparator` から動かす。 成功 (進み具合が減らず 1.0 で終わり、2 つの WAV がある)、`probe` の値と `null`、種類ごとの失敗 (`model`・`gpu`・`input`・`output`・`other`・`runtime`)、異常終了 (`std::process::abort`) は `Other`、`done` の後に終わらない子でも成功して子が残らない、キャンセルで子が終わる、標準エラー 1 万行で詰まらず成功しログの行に上限がある、`message` と標準エラーがログに残る。 アプリ役のプロセスを `kill` すると子も終わる。 本物の `vox-separator.exe` (DLL なし) が `ProgramMissing`
  - 子が終わったことは、子が排他のロックを持つファイルを、テストが 30 秒以内にロックできることで確かめる
  - `harness = false` の実行ファイルは、1 件ごとに `test <名前> ... ok` か `FAILED`、最後に `test result:` の行を出し、失敗があれば終了コード 101。 引数の名前で絞り込め、`--list` でも失敗しない
- [ ] **Step 2:** スタブで RED
- [ ] **Step 3:** 実装する。 unsafe は `child_job.rs` だけに置き、理由を `SAFETY:` で書く
- [ ] **Step 4:** GREEN、`cargo test --workspace`、clippy、`pwsh scripts/check-adr.ps1`、`pwsh scripts/update-license-notices.ps1 -Check` (差があれば作り直してコミットに入れる)
- [ ] **Step 5:** コミット `feat: アプリから vox-separator を起動する口を加える (#466)`

### Task 8: 文書

**Files:**
- Modify: `docs/tech-spec.md`

- [ ] **Step 1:** design doc の `### 文書の更新` の f224 の欄 (クレート構成と分離。 今の 13、22、24、30、39、606、667、677 行の付近) を実装に合わせる。 「未作成」を消し、vox-separator の依存、vox-core の口、失敗の見分け、終わらせ方、GPU の選び方、WAV のチャンクを書く。 契約は design doc へのリンクで指し、写さない
- [ ] **Step 2:** 分離の節に「開発のときに分離を動かす手順」を書く。 `cargo build -p vox-separator` (アプリと同じプロファイル)、2 つの DLL の入手 (ADR 0058 のビルドの指定、NuGet の版と SHA-256) と置き場所 (`target/<プロファイル>/`)、モデルのファイルの入手元 (一覧の版の URL) と置き方 (モデルごとのフォルダ)、直接呼ぶ例 (`probe` と `separate`)
- [ ] **Step 3:** コミット `docs: ボーカル分離のプロセスと、開発のときの動かし方を書く (#466)`

### Task 9: 本物のモデルでの確かめ (オーケストレーターが行う。 コードは変えない)

- [ ] **Step 1:** release でビルドし、文書の手順のとおりに DLL とモデルを使って動かす (T15)。 DLL を 1 つずつ外して `runtime` (7) になることを見る
- [ ] **Step 2:** f247 と同じ 3 つの組 (蒸留版の CPU と GPU、本家版の GPU) で曲 1 を分離し、Python 版との差を測る。 40 dB 以上で合格 (T16)
- [ ] **Step 3:** 大きさが同じで中身の壊れたモデルが `model` になることを見る
- [ ] **Step 4:** 数値と所見を `docs/thoughts/2026-12-30-separator-python-difference.md` に書いてコミットする
