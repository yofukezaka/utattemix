# 音声の読み込みと波形・タイムライン 実装計画 (Issue #5 / f003)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 役割を選んで音声ファイルを読み込み、トラックとして追加し、波形をタイムラインに表示する。 画面の骨組み、パネルの表示切替・サイズ変更、エラー表示の仕組みを作る。

**Architecture:** vox-model にデータ型 (ソース・トラック・ドキュメント)、vox-io にデコード (自前の WAV パーサー + symphonia) とソースキャッシュ (blake3 ハッシュ、`.pcm` の書き込み・検証・メモリマップ) と型付きのエラー、vox-core にセッション (ドキュメント、コマンド、ソースの登録簿、バックグラウンドのジョブ、波形ピーク)、vox-app に `Viewport`・時間ルーラー・画面・エラーの文を置く。 ジョブの「止まる偽の処理」は、進捗の通知 (`LoadObserver`) をテストが差し替えて止める作りで全段階に共通にする。

**Tech Stack:** Rust 1.100.1、eframe/egui/egui_kittest 0.38、symphonia 0.6.1 (MPL-2.0、ユーザー承認済み)、blake3 1.8.9、memmap2 0.9.12、rfd 0.18.0、crossbeam-channel 0.5.17、thiserror

**Spec:** [docs/superpowers/specs/2026-12-09-f003-audio-load-timeline.md](../specs/2026-12-09-f003-audio-load-timeline.md) (以下 feature doc)。 Issue: https://github.com/yofukezaka/utattemix/issues/5

## Global Constraints

- 期待値の literal な値・入力データは feature doc の `## テスト` の各 ID の行が正本。 テスト関数名は ID を小文字にした接頭辞で始める (例: `l1_`、`v14_`、`u17_`、`et1_`)。 期待値を本番コードの関数で計算しない (ハッシュの期待値はテストの中で blake3 を直接呼ぶ)。 境界を持つ振る舞いは feature doc のとおり両側で確かめる
- ワークスペース内の依存の向き: vox-model ← vox-io ← vox-core ← vox-app。 vox-app は vox-core にだけ依存し、vox-io の型は vox-core の `pub use` 経由で使う
- エラーの種類の名前は `NotFound`、`DecodeFailed`、`UnsupportedChannels`、`UnsupportedSampleRate`、`ReadFailed`、`CacheWriteFailed`。 ユーザー向けの文は vox-app の純粋な関数だけが組み立てる (vox-io / vox-core のテストは種類と値で確かめる)
- キャッシュフォルダの既定は `%LOCALAPPDATA%\Utattemix\cache\`、`.pcm` は `pcm\<64 桁の小文字 16 進のハッシュ>.pcm`、一時ファイルは `pcm\<ハッシュ>.<プロセス ID>-<ジョブ ID>.pcm.tmp`。 `.pcm` の形式は feature doc の表 (`VOXPCM01`、リトルエンディアン、ヘッダー 32 バイト)
- ジョブの進捗 = floor((ハッシュの割合 + デコードの割合 + ピークの割合) ÷ 3 × 100)。 100 は最後の処理が終わったときだけ。 0 で割らない
- 拡大率 0.5〜65536 (既定 100)、トラック一覧の幅 120〜480 px (既定 200)、レーンの高さ 80 px、時間ルーラーの高さ 24 px、横スクロールバーの高さ 16 px、ホイール 1 段 = 縦 40 px
- UI の文言は feature doc のとおり (メニュー「ファイル」「表示」「音声を読み込む」と 4 つの役割の項目、ツールバー「拡大」「縮小」「全体を表示」、`読み込み中: <ファイル名> <進捗>%`、「キャンセル」、「エラー」ウィンドウと「閉じる」、役割の表示 `カラオケ音源` など)
- ジョブが 1 つ以上なら次の描画を 100 ms 以下の間隔で要求し、ジョブが 0 個なら要求しない
- 依存を足したら ADR (`docs/adr/README.md` のテンプレート)。 symphonia の ADR には MPL-2.0 の配布形態と義務 (改変しない、ソースの入手先とライセンス文を配布物に示す) を書き、`- 許可に加えるライセンス: MPL-2.0` を書いてから deny.toml の `allow` に加える
- 音声ファイルをリポジトリに追加しない。 テストの WAV はテストコードの中で作る。 ファイルを書くテストは一時フォルダを使い、テストの最後に消す
- コミットメッセージは `<種別>: <要約>` (要約は日本語)

## Review Focus

1. 同じアプリで同じファイルを並行に読み込む・別のアプリが同じ `.pcm` をメモリマップしている: リネームの失敗を「既存を使う」に倒す (L17、L18 (a)) — Task 4 と Task 6 で確かめる
2. 読み込み中に元ファイルが書き換わる: 長さと最終更新時刻の比較で「読み取れない」にする (L35) — Task 4
3. 0 バイト・フレーム数 0・チャンネル数 0 のファイル: どれもパニックせず「デコードできない」にする (L19、L30、L31 (a)) — Task 2 と Task 4
4. 非常に長い音源 (10 分) を最大まで拡大・縮小: 読むブロックとサンプルの数が表示幅で決まり音源の長さで増えない (W4〜W6) — Task 5
5. キャンセル直後にジョブが完了しかけている: キャンセルを要求したジョブはトラックを追加せず一時ファイルを残さない (L15、L36、U16) — Task 6

## 実装計画で決めること (feature doc に節はない)

feature doc は `## 実装計画で決めること` 節を持たない (規約 design-depth.md の導入前に書かれた)。 本計画で決めた主な細部: WAV は自前のパーサーで読み symphonia は FLAC・MP3・OGG Vorbis に使う、止まる偽の処理は `LoadObserver` で共通化する、ピークは vox-core のジョブの 3 段目で作る、テスト関数名は ID の接頭辞で始める。

---

### Task 1: データモデル (vox-model)

**Files:**
- Create: `crates/vox-model/src/source.rs`、`crates/vox-model/src/track.rs`、`crates/vox-model/src/document.rs`
- Modify: `crates/vox-model/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub struct SourceHash(pub [u8; 32])` — `impl Display` は 64 桁の小文字 16 進。 `Copy`、`Eq`、`Hash`、`Ord`
  - `pub struct Source { pub hash: SourceHash, pub path: PathBuf, pub sample_rate: u32, pub channels: u16, pub frames: u64 }`
  - `pub enum TrackRole { Karaoke, OriginalMix, OriginalVocal, CoverVocal }`
  - `pub struct TrackId(pub u64)` (`Copy`、`Eq`、`Ord`、`Hash`)
  - `pub struct Track { pub id: TrackId, pub role: TrackRole, pub source: SourceHash, pub name: String }`
  - `pub struct Document` (不変): `pub fn new() -> Self` (トラックなし、次の識別子 1)、`pub fn tracks(&self) -> &[Arc<Track>]`、`pub fn next_track_id(&self) -> TrackId`、`pub fn with_track_added(&self, role: TrackRole, source: SourceHash, name: String) -> Document` (末尾に追加し次の識別子を 1 増やす。 既存のトラックの `Arc` は共有する)
  - `pub fn track_name_from_file_name(file_name: &str) -> String` (feature doc `### トラックの追加` の名前の規則)

- [ ] **Step 1: テストを書く** — `with_track_added` を 3 回で識別子 1、2、3 と末尾への追加順、2 回目の版が 1 回目の版の `Arc<Track>` を `Arc::ptr_eq` で共有すること、`SourceHash([0xab; 32])` の表示が `ab` の 32 回繰り返し、名前の規則 (`sine.wav`→`sine`、`a.b.wav`→`a.b`、`noext`→`noext`、`.wav`→`.wav`)
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-model` がコンパイルエラー
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** — `cargo test -p vox-model` 成功、`cargo clippy -p vox-model --all-targets -- -D warnings` 成功
- [ ] **Step 5: Commit** — `feat: ソース・トラック・ドキュメントのデータ型を追加する`

### Task 2: WAV のデコードと読み込みのエラー型 (vox-io)

**Files:**
- Create: `crates/vox-io/src/error.rs`、`crates/vox-io/src/wav.rs`、`crates/vox-io/src/decode.rs`
- Modify: `crates/vox-io/src/lib.rs`、`crates/vox-io/Cargo.toml` (thiserror、vox-model)
- Create: `docs/adr/0002-io-thiserror.md` (thiserror の ADR。 tech-stack.md の採用技術)

**Interfaces:**
- Consumes: Task 1 の型
- Produces:
  - `pub enum LoadError` (thiserror): `NotFound { path: PathBuf }`、`DecodeFailed { file_name: String }`、`UnsupportedChannels { file_name: String, channels: u16 }`、`UnsupportedSampleRate { file_name: String, sample_rate: u32 }`、`ReadFailed { path: PathBuf }`、`CacheWriteFailed { file_name: String, pcm_dir: PathBuf }` (`pcm_dir` は末尾に `\` を付けた絶対パスを `PathBuf` で持つ。 文字列化したときに末尾が `\`)
  - `pub struct AudioFormat { pub sample_rate: u32, pub channels: u16 }`
  - `pub trait Decoder: Send + Sync { fn decode(&self, src: &mut dyn ReadSeek, len: u64, sink: &mut dyn DecodeSink) -> Result<AudioFormat, DecodeError>; }` — `DecodeSink` は `fn format(&mut self, f: AudioFormat) -> Result<(), SinkError>` (形式が分かった時点で 1 回。 ここでチャンネル数・サンプルレートの検査を行える) と `fn samples(&mut self, interleaved: &[f32], bytes_read: u64) -> Result<(), SinkError>`。 `DecodeError` は `Unsupported`、`Corrupt`、`Io(io::Error)`、`Sink(SinkError)`
  - `pub struct DefaultDecoder;` — 先頭 12 バイトが `RIFF`….`WAVE` なら自前の WAV パーサー、そうでなければ Task 3 の symphonia (本 Task では `Unsupported` を返すスタブ)
  - `pub fn check_format(file_name: &str, f: &AudioFormat) -> Result<(), LoadError>` — feature doc の優先順位 2〜4 (チャンネル数 0 は DecodeFailed、3 以上は UnsupportedChannels、8000〜384000 の外は UnsupportedSampleRate)
- WAV パーサーは feature doc `### 読み込み` の受け付ける形式・`WAVE_FORMAT_EXTENSIBLE` の (C, V) の組み合わせ・左詰めの右シフト・2^(V−1) で割る換算・チャンネル数 0 の扱いどおり。 チャンクを順に読み、`fmt ` の後の `data` を読む。 データの後のチャンクは無視する

- [ ] **Step 1: テストを書く** — vox-io の `#[cfg(test)]` で、メモリ上の WAV バイト列を作る補助関数を書き、L1〜L9、L20、L24、L29、L31 の各期待値 (feature doc) を `DefaultDecoder` + `check_format` で確かめる (L9 と L31 はエラーの種類と値。 ファイル名はテストが与える)。 チャンネル数 0 の WAV が `DecodeFailed` になること、フレーム数 0 の WAV が形式の検査を通った後にフレーム数 0 として返ること (`DecodeFailed` への変換は Task 4)
- [ ] **Step 2: RED** — `cargo test -p vox-io` が失敗
- [ ] **Step 3: 実装する**
- [ ] **Step 4: GREEN** — `cargo test -p vox-io`、clippy 成功、`pwsh scripts/check-adr.ps1` が `True`
- [ ] **Step 5: Commit** — `feat: WAV のデコードと読み込みのエラー型を追加する`

### Task 3: FLAC・MP3・OGG Vorbis のデコード (vox-io、symphonia)

**Files:**
- Create: `crates/vox-io/src/symphonia_decoder.rs`、`crates/vox-io/tests/ffmpeg_inputs.rs` (X1〜X4、`#[ignore]`)
- Modify: `crates/vox-io/src/decode.rs`、`crates/vox-io/Cargo.toml`、`deny.toml`
- Create: `docs/adr/0003-decoder-symphonia.md`

**Interfaces:**
- Consumes: Task 2 の `Decoder`、`DecodeSink`、`DefaultDecoder`
- Produces: `DefaultDecoder` が WAV 以外を symphonia (features: flac、mp3、vorbis、ogg のみ) で読む。 形式は内容で判定する (拡張子のヒントを与えない)。 デコーダーがエラーを返したパケットが 1 つでもあれば `Corrupt`。 MP3 は LAME/Xing の遅延とパディングを除く (symphonia の gapless を有効にする。 使える API は Cargo.lock の symphonia のソースで確かめ、ADR に版とファイルパスを書く)

- [ ] **Step 1: テストを書く** — X1〜X4 (feature doc の ffmpeg のコマンドと期待値。 ffmpeg が PATH にないときは `ffmpeg が PATH にありません` を含むメッセージで失敗)。 加えて `#[ignore]` なしで、WAV でも既知の形式でもない 9 バイト `not audio` が `Unsupported` になるテスト
- [ ] **Step 2: RED** — `cargo test -p vox-io -- --ignored` が X1〜X4 で失敗 (ffmpeg は手元にある前提。 なければ BLOCKED で報告)
- [ ] **Step 3: 実装する。 ADR 0003 を書き、deny.toml に MPL-2.0 を加える** (feature doc f002 の `### ライセンス検査` の手順)
- [ ] **Step 4: GREEN** — `cargo test -p vox-io -- --include-ignored` 成功、`cargo deny check licenses` 成功、check-adr が `True`
- [ ] **Step 5: Commit** — `feat: FLAC・MP3・OGG Vorbis を symphonia でデコードする`

### Task 4: ソースキャッシュと読み込みの処理 (vox-io)

**Files:**
- Create: `crates/vox-io/src/fs_ops.rs`、`crates/vox-io/src/cache.rs`、`crates/vox-io/src/load.rs`、`crates/vox-io/src/progress.rs`
- Modify: `crates/vox-io/src/lib.rs`、`crates/vox-io/Cargo.toml` (blake3、memmap2)
- Create: `docs/adr/0004-io-blake3-memmap2.md`、`docs/adr/0005-pcm-cache-location.md` (`- 対象クレート: なし`。 理由は design doc の `### tech-spec からの変更`)

**Interfaces:**
- Consumes: Task 2・3 の `Decoder`、`check_format`、`LoadError`
- Produces:
  - `pub trait FileOps: Send + Sync` — `open_read(&self, &Path) -> io::Result<Box<dyn ReadSeek + Send>>`、`metadata(&self, &Path) -> io::Result<FileStamp>` (`FileStamp { len: u64, modified: SystemTime }`)、`create_dir_all`、`create_new(&self, &Path) -> io::Result<Box<dyn Write + Send>>`、`rename`、`remove_file`、`exists`、`write_at(&self, &Path, offset: u64, &[u8])` (ヘッダーのフレーム数の書き直し用。 既存の `.pcm` の検証は `open_read` でヘッダーを読み seek で長さを得る)、`map(&self, &Path) -> io::Result<PcmMap>`。 `pub struct RealFileOps;`。 テストは個々の操作だけを差し替える包みを作れる (既定は `RealFileOps` に委ねる)
  - `pub enum Stage { Hash, Decode, Peaks }`、`pub enum Flow { Continue, Cancel }`、`pub trait LoadObserver: Send + Sync { fn progress(&self, stage: Stage, fraction: f64) -> Flow; }` — 各段階で処理の区切りごとに呼ぶ。 `Cancel` が返ったら止めて `LoadOutcome::Cancelled`
  - `pub fn percent(hash: f64, decode: f64, peaks: f64) -> u8` (floor((h + d + p) ÷ 3 × 100)) と `pub fn percent_of(done: u64, total: u64) -> u8` (L22)
  - `pub struct PcmMap` — メモリマップした `.pcm`。 `pub fn samples(&self) -> &[f32]` (位置 32 から)、`sample_rate`、`channels`、`frames`
  - `pub struct LoadRequest { pub path: PathBuf, pub cache_dir: PathBuf, pub job_id: u64 }`
  - `pub struct LoadEnv { pub fs: Arc<dyn FileOps>, pub decoder: Arc<dyn Decoder> }`
  - `pub enum LoadOutcome { Loaded { info: Source, pcm: PcmMap, decoded: bool }, Cancelled }`
  - `pub fn load_source(req: &LoadRequest, env: &LoadEnv, obs: &dyn LoadObserver) -> Result<LoadOutcome, LoadError>` — feature doc の `### 読み込み` と `### ソースキャッシュ` の手順 (stamp を読む → blake3 でハッシュ → 既存 `.pcm` の検証と利用 → `pcm` フォルダを作る → デコードして一時ファイルにヘッダー 1 回 + サンプルを書く → 長さ・最終更新時刻の比較 → リネーム (失敗時の既存の利用・壊れた既存の削除とやり直し 1 回) → メモリマップ)。 フレーム数 0 は `DecodeFailed`。 エラーの優先順位は feature doc の 1〜5。 成功以外で終わるときは自分の一時ファイルを必ず消す。 `decoded` はデコードしたか (L13・L23 のデコード回数の確認に使う)
  - `pub fn default_cache_dir() -> PathBuf`

- [ ] **Step 1: テストを書く** — L10、L11、L14、L22、L25 (偽のデコーダー)、L26 (2 回目の書き込みの失敗)、L30、L35 を vox-io のテストで。 加えて vox-core に置く L12・L13・L18・L19・L23・L27・L28・L34 の土台として、`load_source` 単体で: 既存の正しい `.pcm` を使い `decoded == false`、L27 (a)〜(k) の検証、L18 (a)〜(d) のリネームの失敗の扱い、L23 (d) の削除の失敗。 一時ファイル名の形 `<ハッシュ>.<pid>-<job_id>.pcm.tmp` を記録して確かめる
- [ ] **Step 2: RED**
- [ ] **Step 3: 実装する。 ADR 0004・0005 を書く**
- [ ] **Step 4: GREEN** — `cargo test -p vox-io` 成功、clippy 成功、check-adr が `True`、`@(Get-ChildItem docs/adr/*-pcm-cache-location.md | Where-Object { [string[]]@(Get-Content -LiteralPath $_.FullName -Encoding utf8) -ccontains '- 対象クレート: なし' }).Count` が `1` (feature doc の K2)
- [ ] **Step 5: Commit** — `feat: ソースキャッシュと読み込みの処理を追加する`

### Task 5: 波形ピーク (vox-core)

**Files:**
- Create: `crates/vox-core/src/peaks.rs`
- Modify: `crates/vox-core/src/lib.rs`、`crates/vox-core/Cargo.toml` (vox-model、vox-io)

**Interfaces:**
- Consumes: Task 4 の `LoadObserver`、`Stage::Peaks`、`Flow`
- Produces:
  - `pub struct WaveformPeaks` — チャンネルごと・段 k (8 以上) ごとのブロックの (最小, 最大)。 `pub fn build(samples: &[f32], channels: u16, obs: &dyn LoadObserver) -> Option<WaveformPeaks>` (`Cancel` で `None`)、`pub fn levels(&self) -> RangeInclusive<u32>`、`pub fn block(&self, channel: u16, level: u32, index: u64) -> (f32, f32)`
  - `pub enum PeakSource { Samples, Level(u32) }`、`pub fn select_level(sample_rate: u32, pixels_per_second: f64, max_level: u32) -> PeakSource` (s = サンプルレート ÷ 拡大率。 s < 256 なら `Samples`、そうでなければ 2^k ≤ s の最大の k、上限は `max_level`)
  - `pub fn visible_range(start_sec: f64, width_px: f64, pixels_per_second: f64, sample_rate: u32, frames: u64, source: PeakSource) -> Range<u64>` — 半開区間 [表示開始時刻, 表示開始時刻 + 表示幅 ÷ 拡大率) のサンプルを 1 つ以上含むブロック (または サンプル) の添字の範囲
- `pub use` で vox-model の型と vox-io の `LoadError` を再エクスポートする (vox-app が使うもの)

- [ ] **Step 1: テストを書く** — W1〜W8 (feature doc の値)。 W4〜W7 は `select_level` と `visible_range` だけで確かめ 10 分の信号を作らない
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test -p vox-core`、clippy)
- [ ] **Step 5: Commit** — `feat: 波形ピークの多段ピラミッドと段の選択を追加する`

### Task 6: セッション、コマンド、ソースの登録簿、読み込みのジョブ (vox-core)

**Files:**
- Create: `crates/vox-core/src/session.rs`、`crates/vox-core/src/command.rs`、`crates/vox-core/src/registry.rs`、`crates/vox-core/src/job.rs`
- Modify: `crates/vox-core/src/lib.rs`、`crates/vox-core/Cargo.toml` (crossbeam-channel)
- Create: `docs/adr/0006-core-crossbeam-channel.md`

**Interfaces:**
- Consumes: Task 1・4・5
- Produces:
  - `pub enum Command { AddTrack { role: TrackRole, source: SourceHash, name: String } }`
  - `pub struct SourceRegistry` — `get(&SourceHash) -> Option<&Source>`、`len()`。 登録済みのハッシュは最初のパスのまま
  - `pub struct JobId(pub u64)`、`pub struct JobStatus { pub id: JobId, pub file_name: String, pub percent: u8 }`
  - `pub enum SessionEvent { TrackAdded(TrackId), LoadFailed(LoadError) }`
  - `pub struct SessionConfig { pub cache_dir: PathBuf, pub fs: Arc<dyn FileOps>, pub decoder: Arc<dyn Decoder>, pub observer_hook: Option<Arc<dyn Fn(JobId) -> Arc<dyn LoadObserver> + Send + Sync>> }` (テストが止まる偽の処理を差し込む口)、`impl Default` (既定のキャッシュフォルダ、実ファイル、`DefaultDecoder`)
  - `pub struct Session` — `new(config)`、`document(&self) -> &Arc<Document>`、`registry(&self) -> &SourceRegistry`、`apply(&mut self, cmd: Command)`、`start_load(&mut self, role: TrackRole, path: PathBuf) -> JobId` (ワーカースレッドで `load_source` → ピーク作成。 進捗は `percent` で計算)、`poll(&mut self) -> Vec<SessionEvent>` (UI スレッドから毎フレーム呼ぶ。 完了したジョブを完了した順に `AddTrack` で反映し、失敗をイベントで返す)、`jobs(&self) -> Vec<JobStatus>` (始めた順)、`has_running_jobs(&self) -> bool`、`cancel_job(&mut self, id)`、`cancel_all_and_wait(&mut self)` (ウィンドウを閉じるとき。 一時ファイルの削除まで待つ)、`source_samples(&self, &SourceHash) -> Option<&[f32]>`、`peaks(&self, &SourceHash) -> Option<&WaveformPeaks>`
  - トラックの名前は `track_name_from_file_name`。 キャンセルを要求したジョブはトラックを追加しない

- [ ] **Step 1: テストを書く** — feature doc の `### 読み込みのジョブとドキュメント (vox-core)` の L12、L13、L15〜L19、L21、L23、L27、L28、L32〜L34、L36 を `Session` で (止まる偽の処理は `observer_hook` で差し込む。 デコード回数は数える包みのデコーダーで数える)
- [ ] **Step 2: RED** → **Step 3: 実装、ADR 0006** → **Step 4: GREEN** (`cargo test -p vox-core`、clippy、check-adr `True`)
- [ ] **Step 5: Commit** — `feat: セッションと読み込みのジョブを追加する`

### Task 7: ビューポート・時間ルーラー・エラーの文 (vox-app の純粋なロジック)

**Files:**
- Create: `crates/vox-app/src/viewport.rs`、`crates/vox-app/src/ruler.rs`、`crates/vox-app/src/messages.rs`、`crates/vox-app/src/wheel.rs`、`crates/vox-app/src/interaction.rs`
- Modify: `crates/vox-app/src/main.rs` (mod 宣言のみ)

**Interfaces:**
- Consumes: Task 5・6 の `pub use` (vox-core 経由の `LoadError`)
- Produces:
  - `pub struct Viewport { pub start_sec: f64, pub pixels_per_second: f64, pub width_px: f64 }` — `time_to_x`、`x_to_time`、`zoom_in_at(x)`、`zoom_out_at(x)`、`zoom_in()` / `zoom_out()` (中央を固定)、`fit_all(project_len_sec)` (長さ 0 やトラックなしで何もしない)、`clamp(project_len_sec)` (表示開始時刻の不変条件)、`scroll_by(sec)`、スクロールバーの `thumb(project_len_sec) -> (left_x, length)` と `drag_thumb(start_at_press, delta_px, project_len)`、`click_groove(x, project_len)`
  - `pub fn tick_interval(pixels_per_second: f64) -> f64`、`pub fn tick_label(index: i64, interval: f64) -> String`、`pub fn visible_ticks(vp: &Viewport) -> Vec<(f64 /*x*/, String)>`
  - `pub fn load_error_message(err: &LoadError) -> String` (feature doc のエラーの表の文)
  - `pub struct WheelAccumulator` — 修飾キーの状態ごとの端数 (`None`、`Shift`、`Ctrl`)。 `feed(modifiers, delta: WheelDelta) -> i32` (段数)
  - `pub struct DragTracker` — 4 px の規則。 `press(x)`、`move_to(x)`、`release(x) -> Gesture { Click(x), Drag { from, to } }`
  - `pub fn vertical_scroll_clamp(offset: f64, lanes: usize, view_height: f64) -> f64`、`pub fn amplitude_to_y(amp: f32, top: f32, height: f32) -> f32`
- [ ] **Step 1: テストを書く** — V1〜V7、V14〜V19 (ロジックとして)、V9〜V11、V13、V21 (`DragTracker` と範囲選択の計算)、R1〜R6、ET1、W9、U17 (a) のつまみの長さ、U5 の幅の制限 (120〜480 の clamp 関数)、ホイールの端数 (U18 の (b)〜(g) のロジック)
- [ ] **Step 2: RED** → **Step 3: 実装** → **Step 4: GREEN** (`cargo test -p vox-app`、clippy)
- [ ] **Step 5: Commit** — `feat: ビューポート・時間ルーラー・エラーの文を追加する`

### Task 8: 画面とエラー表示 (vox-app、egui_kittest)

**Files:**
- Create: `crates/vox-app/src/file_dialog.rs` (`trait FileDialog { fn pick_audio(&mut self) -> Option<PathBuf>; }`、rfd の実装)、`crates/vox-app/src/panels.rs` (表示切替とサイズ変更の共用コード)、`crates/vox-app/src/timeline.rs`、`crates/vox-app/src/track_list.rs`、`crates/vox-app/src/status.rs`、`crates/vox-app/src/error_window.rs`
- Modify: `crates/vox-app/src/app.rs`、`crates/vox-app/src/main.rs`、`crates/vox-app/Cargo.toml` (rfd)
- Create: `docs/adr/0007-app-rfd.md`

**Interfaces:**
- Consumes: Task 6 の `Session`、Task 7 の全関数
- Produces:
  - `VoxApp::with_parts(session: Session, dialog: Box<dyn FileDialog>) -> VoxApp` (テストが偽のダイアログ・偽の設定のセッションを渡す)。 `VoxApp::new(cc)` は既定の部品で作る
  - テストから読める値: `VoxApp::viewport(&self) -> &Viewport`、`vertical_scroll(&self) -> f64`、`timeline_width(&self) -> f64`、`lanes_view_height(&self) -> f64`、`track_list_width(&self) -> f64`、`requested_repaint_after(&self) -> Option<Duration>` (直近の描画で要求した間隔)、`playhead(&self) -> f64`、`selection(&self) -> Option<(f64, f64)>`、`session(&self) -> &Session`
  - ウィンドウを閉じる要求で `cancel_all_and_wait` を呼び、閉じる要求は取り消さない
- 画面の構成・文言・ウィジェットの配置は feature doc の `### 画面`、`### タイムライン`、`### 波形`、`### エラー表示` のとおり

- [ ] **Step 1: テストを書く** — U1〜U21、E1〜E7、V8、V12、V20、V22、V23 を egui_kittest で (feature doc `## テスト` の前文の表示幅・表示の高さの合わせ方に従う)
- [ ] **Step 2: RED** → **Step 3: 実装、ADR 0007** → **Step 4: GREEN** (`cargo test --workspace`、clippy、fmt、deny、check-adr)
- [ ] **Step 5: 日本語の表示を確かめる** — `cargo run -p vox-app` で起動し、メニューの「ファイル」「表示」とステータス表示の日本語が豆腐 (□) にならないことを画面で確かめ、報告に書く (スクリーンショットは添付しない)
- [ ] **Step 6: Commit** — `feat: 画面の骨組み・タイムライン・エラー表示を追加する`

### Task 9: 用語集の追記

**Files:**
- Modify: `docs/glossary.md`

- [ ] **Step 1:** feature doc の `### 用語` の表の 14 行を、glossary の適切な節に追記する (重複する既存の行は変えない)
- [ ] **Step 2: Commit** — `docs: f003 の用語を用語集に追記する`
