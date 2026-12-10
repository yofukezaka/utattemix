# 全トラックの同時再生とオーディオ設定 実装計画 (Issue #6 / f004)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 読み込んだ全トラックをレンダリングキャッシュ経由で同時に再生し、トランスポート (再生・一時停止・停止・シーク・ループ・範囲指定再生) とオーディオ設定 (出力デバイス・サンプルレート・バッファサイズ) を作る。

**Architecture:** vox-render は「未編集はそのまま返す」セグメントとレンダリングキャッシュ (ソースのサンプルは vox-render が定めるトレイトで読む)。 vox-engine は、再生用スナップショット (arc-swap)、UI→エンジンのコマンド (rtrb)、ミキサー、トランスポートの状態機械、トラックごとのリサンプラー (rubato、遅延補償、予備)、回収スレッド、エラーのキュー、先読みのワーカー、`AudioOutput` トレイトと cpal の実装・偽のデバイスを持つ。 vox-engine と vox-render は互いに依存しない。 vox-core が両者をつなぎ (セグメントをエンジンのトレイトで包む)、オーディオ設定・`settings.json`・フォールバック・ストリームの開き直しのワーカー・入力の版番号・送り直しを持つ。 vox-app はトランスポートのパネルとオーディオ設定のウィンドウを描く。

**Tech Stack:** Rust 1.100.1、cpal 0.18.2 (Apache-2.0)、rtrb 0.4.1、arc-swap 1.9.5、rubato 5.1.0、assert_no_alloc 1.1.2 (BSD-1-Clause)、serde 1.0.230、serde_json 1.0.157、eframe/egui/egui_kittest 0.38

**Spec:** [docs/superpowers/specs/2026-12-09-f004-playback-audio-settings.md](../specs/2026-12-09-f004-playback-audio-settings.md) (以下 feature doc)。 Issue: https://github.com/yofukezaka/utattemix/issues/6

## Global Constraints

- 期待値の literal な値・入力は feature doc の `## テスト` の各 ID の行が正本。 テスト関数名は ID を小文字にした接頭辞で始める (`rd1_`、`m1_`、`rs6_`、`t14_`、`rt8_`、`d13_`、`s5_`、`u4_`、`e1_`)。 期待値を本番コードの関数で計算しない。 境界は両側で確かめる。 「番号付きの信号」「N フレームを読む」(256 フレームずつ)、無音の `0.0` と `-0.0` を等しく扱う規則、開き直しと書き込みの完了を待ってから確かめる規則は feature doc の `## テスト` の前文のとおり
- ワークスペース内の依存: vox-render → vox-model、vox-engine → vox-model (vox-engine と vox-render は互いに依存しない)、vox-core → vox-model・vox-io・vox-render・vox-engine、vox-app → vox-core だけ
- 時刻はすべて出力のサンプルレートの整数フレーム番号。 秒やレートの変換は「整数 (64 bit) で掛けてから割り、商を四捨五入 (0.5 は 0 から遠い方)」
- オーディオコールバックはメモリの確保・解放、ロック、ファイル I/O、ログ出力をしない。 1 回のコールバックの上限 16384 フレーム (ちょうどは正常)。 リサンプラーの入力バッファは 1 チャンネルあたり 790528 フレームを事前確保。 足し合わせの初期値 -0.0。 FTZ/DAZ を有効にしない。 1.0 を超えても切り詰めない
- 出力は 2 チャンネル 32-bit float。 出力のサンプルレートは 8000〜384000 Hz。 開いていない間のレートの規則と、開き直しをワーカーで受けた順に処理する規則は feature doc `### オーディオ出力` のとおり
- UI の文言・ステータス表示とエラーの文・選択肢の表記は feature doc のとおり (「再生」「一時停止」「停止」「ループ」「表示」>「トランスポート」、「設定」>「オーディオ設定」、`m:ss.mmm`、フォールバックの 3 つの文、`(見つかりません)`、`(対応していません)`、`使えません`・`見つかりません` の文、`settings.json` の読み書きの文)。 文は vox-app の純粋な関数が組み立て、下位のクレートは種類と値を返す
- `settings.json` の形式とキー・値の規則、一時ファイル名 `settings.json.<プロセス ID>.tmp`、設定フォルダの既定 `%LOCALAPPDATA%\Utattemix\`
- 依存を足したら ADR。 リサンプルの置き場所の ADR は `docs/adr/NNNN-resampler-location.md` (`- 対象クレート: なし`)。 assert_no_alloc の BSD-1-Clause は f002 の手順で ADR に `- 許可に加えるライセンス: BSD-1-Clause` を書いてから deny.toml の `allow` に加える (オーケストレーターの判断。 寛容なライセンスで、外すとコールバック内の確保の検出 (合意要件 15) を失う)。 ADR に個人の絶対パスを書かない (`%CARGO_HOME%\registry\src\index.crates.io-<hash>\...`)
- 音声ファイルをリポジトリに追加しない。 実デバイスを使うテストは `#[ignore]`
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## Review Focus

1. 再生中にトラックを加えた直後のコールバック: リサンプラーがそろうまで新しいスナップショットを使わず、出力が途切れない (RT8、RT11) — Task 4 と Task 7
2. デバイスを抜く・既定のデバイスが変わる: エラー後は「開いていない状態」になり、次の「再生」で開き直す (E2、E7) — Task 5 と Task 7
3. 長時間の再生でスナップショットを何度も差し替える: 古いスナップショットはすべて回収スレッドで解放され、コールバックで解放しない (RT2、RT7) — Task 4
4. サンプルレートの変更をまたいだ再生位置・範囲・開始位置の変換の丸め (D13〜D15) — Task 7
5. `settings.json` が壊れている・書けない・同時に書く (S4、S5、S7〜S11) — Task 6

## 実装計画で決めること (feature doc の `### キューが満杯のとき` が委ねた手順)

- スナップショットとリサンプラーの受け渡し: UI→エンジンのキューの 1 件は `EngineMessage` (トランスポートの操作、スナップショットの差し替え、トラックのリサンプラーの束 `ResamplerDelivery { track: TrackId, input_version: u64, track_rate: u32, output_rate: u32, active: Option<Box<Resampler>>, spare: Option<Box<Resampler>> }`)。 エンジンは届いた `ResamplerDelivery` を、事前に確保したトラック数上限 (256) のスロットに置き、採用候補のスナップショット (arc-swap の最新) が要るものが 4 つの値で全部そろったら採用する。 合わないものとスロットからあふれたものは回収スレッドへ返す。 予備の補充も `ResamplerDelivery { active: None, spare: Some(..) }` で送り、採用済みのスナップショットと 4 つの値が合えばすぐ予備にする
- 先読みはワーカー 1 本で、エンジンが原子変数に置いた「先読みのきっかけの位置と範囲」を読み、各トラックのセグメントのページを 4096 バイトごとに 1 回読む。 テストからは「1 回動かす」操作で同期的に動かせる
- テストの偽のデバイスは、テストが `callback(&mut [f32], channels, frames)` を直接呼ぶ
- 再生用スナップショットはトラック数の上限 256 を前提に作業バッファを確保する (超える分は鳴らさず、ログでなくキューで知らせない。 Phase 1 では起きない数)

---

### Task 1: レンダリングキャッシュとセグメント (vox-render)

**Files:**
- Create: `crates/vox-render/src/segment.rs`、`crates/vox-render/src/cache.rs`
- Modify: `crates/vox-render/src/lib.rs`、`crates/vox-render/Cargo.toml` (vox-model)

**Interfaces:**
- Produces:
  - `pub trait SourceSamples: Send + Sync { fn interleaved(&self) -> &[f32]; fn channels(&self) -> u16; fn sample_rate(&self) -> u32; fn frames(&self) -> u64; }` — vox-core が vox-io の `PcmMap` を包んで実装する
  - `pub struct ClipRange { pub start: u64, pub end: u64 }` (Phase 1 はソース全体)
  - `pub const ALGORITHM_VERSION: &str = "identity-1";`
  - `pub struct SegmentKey { pub source: SourceHash, pub range: ClipRange, pub algorithm: &'static str }`
  - `pub struct Segment` — `fn samples(&self) -> &[f32]` (ソースの範囲の参照。 ヒープにコピーしない)、`channels()`、`sample_rate()`、`frames()`
  - `pub struct RenderCache` — `new()`、`render(&mut self, source: SourceHash, data: Arc<dyn SourceSamples>, range: ClipRange) -> Arc<Segment>` (同じキーは 2 回目以降レンダリングしない)、`render_count(&self) -> u64`

- [ ] **Step 1: テストを書く** — RD1、RD2、RD3 (RD4 は Task 7)。 ソースはテストの中の `Vec<f32>` を包む `SourceSamples` の実装
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test -p vox-render`、clippy)
- [ ] **Step 5: Commit** — `feat: レンダリングキャッシュと未編集のセグメントを追加する`

### Task 2: ミキサーとトランスポートの状態機械 (vox-engine、リサンプルなし)

**Files:**
- Create: `crates/vox-engine/src/snapshot.rs`、`crates/vox-engine/src/mixer.rs`、`crates/vox-engine/src/transport.rs`、`crates/vox-engine/src/engine.rs`、`crates/vox-engine/src/test_support.rs` (`#[cfg(test)]`。 番号付きの信号など)
- Modify: `crates/vox-engine/src/lib.rs`、`crates/vox-engine/Cargo.toml` (vox-model)

**Interfaces:**
- Produces:
  - `pub trait SegmentSamples: Send + Sync { fn interleaved(&self) -> &[f32]; fn channels(&self) -> u16; fn sample_rate(&self) -> u32; fn frames(&self) -> u64; }` — vox-core が vox-render の `Segment` を包む
  - `pub struct TrackPlayback { pub track: TrackId, pub segment: Arc<dyn SegmentSamples>, pub input_version: u64 }`、`pub struct PlaybackSnapshot { pub tracks: Vec<TrackPlayback> }`
  - `pub enum TransportCommand { Play { range: Option<(u64, u64)> /* 押した時点で決めた [a,b) */, start: u64 }, Pause, Stop, Seek(u64), SetLoop(bool) }` — 再生しない判定 (トラックなし、始点が終端以降、a ≥ b) は vox-core 側で行い、エンジンには送らない
  - `pub struct Engine` — `new(output_rate: u32, config: EngineConfig) -> (Engine, EngineHandle)`。 `Engine::process(&mut self, out: &mut [f32], channels: usize)` がコールバックの本体 (偽のデバイスとテストが直接呼ぶ)。 `EngineHandle` (UI 側) は `send(cmd) -> Result<(), TransportCommand>` (満杯なら返す)、`swap_snapshot(Arc<PlaybackSnapshot>)`、`position() -> u64`、`play_start()`、`is_playing()`、`resampler_count()`
  - 終端・範囲の終点・ループ・シークの扱いは feature doc の `### トランスポート` の表と箇条 (範囲なしは各コールバックの最新の終端、範囲ありは押した時点の b を使い続ける、b の手前まで)
- [ ] **Step 1: テストを書く** — M1〜M4、T1〜T6、T8、T9、T11、T12 (エンジンに対するコマンドとして)、T13 (b)、T14 (スナップショットの差し替えで)、T15 (a)(b)(d)、T16 (b)、T17 (固定 44100 は Task 3 の後に回す: 本 Task ではリサンプルなしで成り立つ M・T だけ)、T18、T20 (シーク)。 「何もしない」系 (T10、T13 (a)、T16 (a)) は Task 7
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test -p vox-engine`、clippy)
- [ ] **Step 5: Commit** — `feat: ミキサーとトランスポートの状態機械を追加する`

### Task 3: トラックごとのリサンプル (vox-engine、rubato)

**Files:**
- Create: `crates/vox-engine/src/resample.rs`
- Modify: `crates/vox-engine/src/engine.rs`、`crates/vox-engine/src/mixer.rs`、`crates/vox-engine/Cargo.toml` (rubato)
- Create: `docs/adr/0008-engine-rubato.md`、`docs/adr/0009-resampler-location.md` (`- 対象クレート: なし`。 理由は design doc の `### tech-spec からの変更`)

**Interfaces:**
- Consumes: Task 2 の `Engine`、`PlaybackSnapshot`
- Produces:
  - `pub struct Resampler` (rubato を包む。 遅延を報告する) — `pub fn new(track_rate: u32, output_rate: u32, channels: u16) -> Resampler` (UI かワーカーで作る。 内部で 790528 フレーム × チャンネル数の入力バッファを確保)、`latency_frames()`
  - エンジンはトラックごとに `active` と `spare` を持ち、feature doc の `### リサンプル` の作り直しの条件と、遅延の補償 (使い始めで遅延分を捨てる、読み始めのフレームの四捨五入、終端後の flush、終端の手前まで足す)、予備の入れ替え、予備がないときの使い続け、区間ごとの入力の上限の検査を実装する
  - 本 Task では UI 側からの受け渡しはテストが直接 `Engine` に渡す口 (`Engine::deliver(ResamplerDelivery)` を `#[cfg(test)]` でなく公開。 Task 4 でキュー経由にする)
- `rubato` の API (固定比のリサンプラーの型、処理単位、遅延の取得) は `Cargo.lock` の rubato 5.1.0 のソースで確かめ、ADR 0008 に版とファイルパスを書く。 16384 フレームの出力に要求する入力が 790528 以下になる設定を選び、その根拠も書く
- [ ] **Step 1: テストを書く** — RS1〜RS6、RT9、T17
- [ ] **Step 2: RED** → **Step 3: 実装、ADR** → **Step 4: GREEN** (`cargo test -p vox-engine`、clippy、deny、check-adr、K2 のコマンド `@(Get-ChildItem docs/adr/*-resampler-location.md | Where-Object { [string[]]@(Get-Content -LiteralPath $_.FullName -Encoding utf8) -ccontains '- 対象クレート: なし' }).Count` が `1`)
- [ ] **Step 5: Commit** — `feat: トラックごとのリサンプルと遅延の補償を追加する`

### Task 4: リアルタイム処理の受け渡しと回収・エラー・先読み (vox-engine)

**Files:**
- Create: `crates/vox-engine/src/queues.rs`、`crates/vox-engine/src/reclaim.rs`、`crates/vox-engine/src/prefetch.rs`
- Modify: `crates/vox-engine/src/engine.rs`、`crates/vox-engine/Cargo.toml` (rtrb、arc-swap、assert_no_alloc)、`deny.toml` (BSD-1-Clause)
- Create: `docs/adr/0010-engine-realtime.md` (rtrb、arc-swap、assert_no_alloc。 `- 許可に加えるライセンス: BSD-1-Clause`)

**Interfaces:**
- Consumes: Task 2・3
- Produces:
  - `pub struct EngineConfig { pub command_capacity: usize, pub reclaim_capacity: usize, pub error_capacity: usize }` (テストが小さい値を与える。 既定は 256 / 256 / 16)
  - UI→エンジンのキュー (rtrb) に `EngineMessage` (計画冒頭の `ResamplerDelivery` を含む) を流す。 `EngineHandle::send_message(msg) -> Result<(), EngineMessage>`
  - スナップショットは arc-swap。 採用は「実装計画で決めること」の手順と feature doc の不変条件 1〜5
  - 回収スレッド: 古いスナップショット・使い終えたリサンプラーを受け取って解放。 キューが満杯なら 64 件分の保留に置き、保留も満杯なら差し替えと受け取りを止める
  - エラーのキュー: `pub enum EngineError { WrongChannels, TooManyFrames, ResamplerInputOverflow }` を 1 回の異常につき 1 件、1 件分の保留
  - コールバックの異常 (チャンネル数が 2 でない、16385 フレーム以上、リサンプラーの入力超過) は出力をすべて 0.0 にしてエラーを送る
  - 先読み: `pub struct Prefetcher` — `run_once(&self) -> Option<Vec<Range<u64>>>` (テストが 1 回動かす。 範囲はトラックのフレーム番号。 2 秒分、ループの折り返し、1 秒ごとの規則)
  - デバッグビルドで `Engine::process` を assert_no_alloc で囲む
- [ ] **Step 1: テストを書く** — RT1、RT2、RT4、RT5、RT6 (エンジンの出力とエラーの送信まで。 UI の処理は Task 7)、RT7、RT10。 あわせて、終端・範囲の終点・折り返しの判定を、そのコールバックの最後のフレームで達した場合も同じコールバックの中で行う (次のコールバックまで再生中のまま b を公開しない) ように Task 2 の遅延判定を改め、テストを足す
- [ ] **Step 2: RED** → **Step 3: 実装、ADR、deny.toml** → **Step 4: GREEN** (`cargo test -p vox-engine`、clippy、deny、check-adr)
- [ ] **Step 5: Commit** — `feat: エンジンの受け渡し・回収・エラー・先読みを追加する`

### Task 5: オーディオ出力 (vox-engine、cpal と偽のデバイス)

**Files:**
- Create: `crates/vox-engine/src/output.rs`、`crates/vox-engine/src/cpal_output.rs`、`crates/vox-engine/src/fake_output.rs` (テストと vox-core・vox-app のテストが使うため `pub`、feature `fake` か常時公開のどちらかを選び報告)、`crates/vox-engine/tests/real_device.rs` (X1、`#[ignore]`)
- Modify: `crates/vox-engine/Cargo.toml` (cpal)
- Create: `docs/adr/0011-engine-cpal.md`

**Interfaces:**
- Produces:
  - `pub struct DeviceInfo { pub name: String, pub is_default: bool, pub sample_rates: Vec<u32>, pub buffer_range: Option<(u32, u32)>, pub default_sample_rate: u32, pub default_buffer: u32 }`
  - `pub enum OpenError { NoDevice, Unusable { name: String } }`
  - `pub trait AudioOutput: Send + Sync { fn devices(&self) -> Vec<DeviceInfo>; fn open(&self, device: &str, rate: u32, buffer: Option<u32>, engine: Engine) -> Result<Box<dyn OutputStream>, (OpenError, Engine)>; }` と `pub trait OutputStream: Send { fn close(self: Box<Self>) -> Engine; }` (エンジンを渡して開き、閉じると返す。 正確な形は実装の都合で調整してよいが、偽のデバイスでテストがコールバックを直接呼べること)
  - 偽のデバイス `FakeOutput`: デバイスの一覧 (名前・対応レート・範囲・既定値) を設定でき、開くのを失敗させる・止める (テストが解放するまで)・エラーを報告させる・2 チャンネルに対応しない、を切り替えられる。 開く試みの回数を数える。 テストはコールバックを `FakeOutput::callback(frames)` などで直接呼ぶ
  - cpal の実装は WASAPI、2 チャンネル f32、選んだバッファサイズ。 2 チャンネル f32 で開けなければ `Unusable`
- [ ] **Step 1: テストを書く** — 偽のデバイスの単体テスト (一覧、開く試みの回数、開く失敗・止める・エラーの報告・1 チャンネルだけ)、X1 (`#[ignore]`)
- [ ] **Step 2: RED** → **Step 3: 実装、ADR** → **Step 4: GREEN** (`cargo test -p vox-engine`、`cargo test -p vox-engine -- --ignored` (手元に出力デバイスがあれば)、clippy、deny、check-adr)
- [ ] **Step 5: Commit** — `feat: オーディオ出力のトレイトと cpal・偽のデバイスを追加する`

### Task 6: オーディオ設定と settings.json (vox-core)

**Files:**
- Create: `crates/vox-core/src/audio_settings.rs`、`crates/vox-core/src/settings_store.rs`
- Modify: `crates/vox-core/src/lib.rs`、`crates/vox-core/Cargo.toml` (serde、serde_json)
- Create: `docs/adr/0012-core-serde.md`

**Interfaces:**
- Consumes: Task 5 の `DeviceInfo`
- Produces:
  - `pub enum DeviceChoice { SystemDefault, Named(String) }`、`pub enum RateChoice { MatchCoverVocal, Fixed(u32) }`、`pub enum BufferChoice { DeviceDefault, Fixed(u32) }`、`pub struct AudioSettings { pub device: DeviceChoice, pub rate: RateChoice, pub buffer: BufferChoice }` (`Default` は既定値)
  - `pub enum SettingsLoad { Missing, Loaded(AudioSettings), Invalid }` と `pub fn read_settings(dir: &Path, fs: &dyn SettingsFs) -> SettingsLoad` (形式・キー・選択肢の値の規則)
  - `pub trait SettingsFs: Send + Sync` (作成・書き込み・リネーム・削除・フォルダ作成を差し替えられる。 既定は実ファイル)
  - `pub struct SettingsWriter` — ワーカーで選んだ順に書く。 `write(settings)`、`wait_idle()` (テスト用)、結果 `Result<(), SettingsWriteError { dir: PathBuf /* 末尾 \ */ }>` をキューで UI に返す
  - `pub struct ResolvedOutput { pub device: String, pub rate: u32, pub buffer: Option<u32>, pub rate_fallback: Option<RateFallback>, pub buffer_fallback: Option<u32> }`、`pub enum RateFallback { NoCoverVocal { default: u32 }, Unsupported { requested: u32, default: u32 } }`、`pub fn resolve_output(settings: &AudioSettings, devices: &[DeviceInfo], cover_vocal_rate: Option<u32>) -> Result<ResolvedOutput, OpenError>` (feature doc の選択とフォールバックの表。 範囲外のレートは `Unusable`)
  - 選択肢の列挙: `pub fn rate_options(..)`、`pub fn buffer_options(..)` (`(見つかりません)`・`(対応していません)` の項目を含む。 表記の文は vox-app が作るので、ここでは種類と値を返す)
- [ ] **Step 1: テストを書く** — D1〜D8、D17、D22 (レートの決定まで)、D23、S1〜S11 (ステータス表示の文を確かめる部分は種類で確かめ、文は Task 8)
- [ ] **Step 2: RED** → **Step 3: 実装、ADR** → **Step 4: GREEN**
- [ ] **Step 5: Commit** — `feat: オーディオ設定と settings.json の読み書きを追加する`

### Task 7: 再生の制御 (vox-core のセッションとオーディオ出力の制御ワーカー)

**Files:**
- Create: `crates/vox-core/src/playback.rs`、`crates/vox-core/src/output_worker.rs`、`crates/vox-core/src/source_adapter.rs` (vox-io の `PcmMap` を vox-render の `SourceSamples` に、vox-render の `Segment` を vox-engine の `SegmentSamples` に包む)
- Modify: `crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs`

**Interfaces:**
- Consumes: Tasks 1〜6、f003 の `Session`
- Produces (`Session` に加える。 名前は実装で調整してよいが vox-app から使う公開 API はこの集合):
  - 入力の版番号のカウンター (トラックの追加・差し替えで振る)。 スナップショットの作成とエンジンへの送信、満杯時の手元への保持と `resend_pending()`
  - トランスポート: `play()`、`pause()`、`stop()`、`seek_seconds(f64)`、`set_loop(bool)`、`set_selection(Option<(f64, f64)>)` (UI の範囲選択の写し)、`playhead_frames()`、`output_rate()`、`is_playing()`、`stream_open()`、`open_attempts()` (テスト用)
  - オーディオ設定: `audio_settings()`、`set_device(..)`、`set_rate(..)`、`set_buffer(..)`、`device_list()` (`refresh_devices()` でワーカーに取り直させる)、`status_notices() -> Vec<Notice>` (フォールバック・設定の読み書きの知らせ。 種類と値)、`poll()` の `SessionEvent` に出力デバイスのエラー (`OutputUnusable { name }`、`NoOutputDevice`) を加える
  - 開き直しのワーカー: 要求を受けた順に処理、開き直しの最中のトランスポート操作の保留、レート変更時のフレーム番号の変換 (再生位置・開始位置・範囲・終端)、「ボーカル音源に合わせる」の再生中の例外、開いていない間の規則
  - `SessionConfig` に `output: Arc<dyn AudioOutput>`、`settings_dir`、`settings_fs`、`engine_config` を加える (既定は cpal、`%LOCALAPPDATA%\Utattemix\`)
  - Task 4 の組み込み: `Prefetcher::spawn_worker` を起動する。 描画のたびに `tracks_wanting_spare()` を読み、予備を補充する (同じトラックへの重複送信を抑える)。 描画のたびに `try_recv_error()` を取り出し、出力デバイスのエラーと同じに扱う。 RT8・RT11 のテストバイナリで assert_no_alloc の `AllocDisabler` を global allocator に指定する
  - RT6 (e) の入力は、トラックの長さを 8000 Hz で 40000 フレーム・384000 Hz で 800000 フレームにする (feature doc の 1 秒では 16384 フレームのコールバックの途中で終端に達するため。 docs/thoughts/2026-12-10-f004-plan-calls.md の 4)
- [ ] **Step 1: テストを書く** — RD4、T7、T8、T10、T12 (a)(b) (b の終端での切り詰め)、T13 (a)、T15 (c)、T16 (a)(b) (秒からフレーム番号への丸め)、T19、D9〜D16、D18〜D21、D24〜D27、RT3、RT8、RT11 (vox-core のテストとして偽のデバイスで駆動)、E2・E4・E7・E8 の状態の部分 (開く試みの回数、開いていない状態、再生位置)、S2〜S4・S6・S7・S9 (a) の知らせの種類と消える時点、S6 (a) の保存された `output_device` の保持、S5 の Session 経由の開き直し (Task 6 のレビューで割り当ての抜けを補った)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test --workspace` を複数回、clippy)
- [ ] **Step 5: Commit** — `feat: セッションに再生の制御とオーディオ出力の制御を加える`

### Task 8: トランスポートのパネル・オーディオ設定のウィンドウ・文 (vox-app) と用語集

**Files:**
- Create: `crates/vox-app/src/transport_panel.rs`、`crates/vox-app/src/audio_settings_window.rs`
- Modify: `crates/vox-app/src/app.rs`、`crates/vox-app/src/messages.rs` (フォールバック・設定・出力デバイスの文)、`crates/vox-app/src/status.rs`、`crates/vox-app/src/main.rs` (起動時の設定の読み込みとストリームを開く処理をウィンドウを出す前に)、`crates/vox-app/src/app_tests.rs`
- Modify: `docs/glossary.md` (feature doc の `### 用語` の 12 行)

**Interfaces:**
- Consumes: Task 7 の `Session` の公開 API
- `main.rs` で `#[cfg(debug_assertions)]` 付きで assert_no_alloc の `AllocDisabler` を global allocator に指定する (Task 4 の組み込み)
- パネルの表示切替は f003 の `panels.rs` の共用コード。 再生中は描画のたびに間隔 0 で次の描画を要求。 描画のたびに `resend_pending()` を呼ぶ。 時間ルーラー・レーンのクリックは `seek_seconds`、範囲選択は `set_selection` に写す
- [ ] **Step 1: テストを書く** — U1〜U9、E1〜E9、D19 (エラーウィンドウの文)、S2〜S6 の文、RT6 (a)(b)(d) の UI 側の処理 (再生が止まり「使えません」の文、開いていない状態)、f003 の U10 の再実行 (受け入れ条件 6)
- [ ] **Step 2: RED** → **Step 3: 実装、用語集** → **Step 4: GREEN** (`cargo test --workspace` 複数回、fmt、clippy、deny、check-adr、K2 が `1`)
- [ ] **Step 5: 実機で確かめる** — `cargo run -p vox-app` で起動し、エラーなく起動すること・トランスポートのパネルとオーディオ設定のウィンドウが開くことを確かめ、報告に書く (音が出るかはユーザーが確かめる)
- [ ] **Step 6: Commit** — `feat: トランスポートのパネルとオーディオ設定のウィンドウを追加する`
