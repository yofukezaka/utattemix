//! 再生の制御。 セッションが持つ、トランスポート・再生用スナップショット・オーディオ設定・出力の状態。
//!
//! - 再生位置などの状態は、出力のサンプルレートでの整数のフレーム番号で持つ。 ストリームを開いている間の
//!   正本はエンジンで、UI はエンジンが原子変数で返す値を読む。 ただし、送った操作をエンジンがまだ取り込んで
//!   いない間は、UI 側の写し (`shadow`) を読む。 ストリームを開いていない間は、写しが正本になる。
//! - ストリームを開く・閉じる操作は、UI スレッドで行わずワーカー (`output_worker.rs`) に頼む。 開き直しの
//!   最中に受けたトランスポートの操作は、開き直しの結果を反映した後に、受けた順に処理する。
//! - UI からエンジンへのキューが満杯のときは、送るものを手元に残して次の機会に送り直す (`resend_pending`)。

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use vox_engine::{
    CompareRoute, DeviceInfo, Engine, EngineHandle, EngineMessage, OpenError, PlaybackSegment,
    PlaybackSnapshot, PrefetchWorker, ResamplerDelivery, ResamplerReuse, StreamLayer, TrackMix,
    TrackPlayback, Transport, TransportCommand, TransportState,
};
use vox_model::{Document, Seconds, SourceHash, Track, TrackId};
use vox_render::RenderedSegment;

use crate::audible::audible_in;
use crate::audio_settings::{
    AudioSettings, BufferChoice, DeviceChoice, RateChoice, RateFallback, cover_vocal_rate,
    missing_device_name, resolve_output,
};
use crate::compare::{CompareTarget, compare_route};
use crate::output_worker::{
    DeliveryKey, FALLBACK_CLOSED_RATE, OpenFailed, Opened, Outcome, OutputController,
    ReopenRequest, Request, TrackToResample, build_resampler, closed_rate_of, convert_state,
    loop_range_frames, needs_resampler,
};
use crate::registry::SourceRegistry;
use crate::render_work::{ElementKey, Renderers};
use crate::segment_planner::{RenderInputs, SegmentPlanner};
use crate::separation_choice::saved_model;
use crate::session::{SessionConfig, SessionEvent};
use crate::settings_store::{
    SettingsLoad, SettingsWriteKind, SettingsWriter, StoredSettings, read_stored_settings,
};
use crate::worker_pool::WorkerPool;
#[cfg(test)]
use vox_model::TimeMap;

/// ループ範囲の長さの下限 (秒)。 これより短い範囲は受け付けない。
pub const MIN_LOOP_RANGE_SECONDS: f64 = 0.1;

/// 待ちの上限。 止まったテストを失敗させるためだけの値。
const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// ステータス表示に出す知らせ。 種類と値だけを返し、文は vox-app が組み立てる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// `settings.json` を読めなかったため、既定の設定を使う。
    SettingsUnreadable,
    /// 保存されていた出力デバイスが見つからないため、システムの既定のデバイスを使う。
    SavedDeviceMissing { name: String },
    /// サンプルレートが、出力デバイスの既定のサンプルレートにフォールバックした。
    RateFallback(RateFallback),
    /// 選んだバッファサイズ `requested` に出力デバイスが対応せず、デバイスの既定値にした。
    BufferFallback { requested: u32 },
    /// `settings.json` を書けなかった。 `dir` は設定フォルダの絶対パス (末尾に `\` を付けてある)。
    SettingsNotSaved { dir: PathBuf },
    /// キャッシュの上限を `settings.json` に書けなかった。 `dir` は設定フォルダの絶対パス (末尾に `\` を付けてある)。
    CacheLimitNotSaved { dir: PathBuf },
    /// 選んだ分離のモデルを `settings.json` に書けなかった。
    SeparationModelNotSaved,
}

/// 開き直しの最中に受けて、結果を反映した後に処理する操作。
#[derive(Debug, Clone, Copy, PartialEq)]
enum HeldOp {
    /// 「再生」を押した時点の範囲選択 (秒) を添える。
    Play(Option<(Seconds, Seconds)>),
    Pause,
    Stop,
    Seek(Seconds),
    SetLoop(bool),
    /// ループ範囲を決める (秒。 `None` で消す)。 秒の正本は受けた時点で変えてあり、これはエンジンへ送る分。
    SetLoopRange(Option<(Seconds, Seconds)>),
    /// 「選択範囲をループ範囲にする」の最後の段。 再生中なら、選択範囲の再生をやめて今の位置から続け、
    /// そうでなければ、再生位置を `start` (範囲の始め) へ移す。
    FollowLoopSelection {
        start: Seconds,
    },
    /// 停止して、再生位置と再生の開始位置を 0 にし、範囲をなくす (ループは変えない)。 ドキュメントの差し替え。
    ResetToStart,
}

/// ログに書くバッファサイズ。 デバイスの既定値 (`None`) は `default`。
fn buffer_text(buffer: Option<u32>) -> String {
    buffer.map_or_else(|| "default".to_string(), |frames| frames.to_string())
}

/// 使うリサンプラーを作り直す受け渡し (`active` を持つ) か。
fn is_active_delivery(message: &EngineMessage) -> bool {
    matches!(message, EngineMessage::Resamplers(delivery) if delivery.active.is_some())
}

/// ドキュメントの変化のうち、入力の版番号が変わった流れのリサンプラーの渡し方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResamplerPolicy {
    /// 新しいリサンプラーと予備を作って渡す (既定)。
    Build,
    /// 開始位置のドラッグの更新。 エンジンが今持っている、同じトラック・流れ・レートのリサンプラーを使い回すよう、
    /// 明示して指示する (`EngineMessage::ReuseResamplers`)。 受け渡し済みの流れがなければ `Build` と同じ。
    ReuseOffsetDrag,
}

/// 秒をフレーム番号にする (出力のサンプルレートを掛けて四捨五入。 0.5 は 0 から遠い方)。
pub(crate) fn seconds_to_frames(seconds: Seconds, rate: u32) -> u64 {
    let frames = seconds.0 * f64::from(rate);
    if frames.is_nan() || frames <= 0.0 {
        0
    } else {
        frames.round() as u64
    }
}

/// ループ範囲 [`from`, `to`) の長さが下限 ([`MIN_LOOP_RANGE_SECONDS`]) 以上か。 ちょうど下限の長さを、浮動小数点数の
/// 誤差で落とさないよう、1e-9 秒の余裕を見る (始めが終わり以降の範囲も、長さが 0 以下なので落ちる)。
pub(crate) fn is_valid_loop_range(from: Seconds, to: Seconds) -> bool {
    to.0 - from.0 >= MIN_LOOP_RANGE_SECONDS - 1e-9
}

pub(crate) struct Playback {
    // ---- オーディオ設定 ----
    settings: AudioSettings,
    /// キャッシュの上限 (GB)。 `settings.json` に一緒に保存する。
    cache_limit_gb: u32,
    /// 選んだ分離のモデルの `setting_name`。 `settings.json` に一緒に保存する。
    separation_model: String,
    writer: SettingsWriter,
    devices: Vec<DeviceInfo>,
    unreadable: bool,
    saved_device_missing: Option<String>,
    rate_fallback: Option<RateFallback>,
    buffer_fallback: Option<u32>,
    not_saved: Option<PathBuf>,
    limit_not_saved: Option<PathBuf>,
    model_not_saved: bool,
    cover_rate: Option<u32>,

    // ---- ワーカーとエンジン ----
    handle: Arc<EngineHandle>,
    _prefetch: PrefetchWorker,
    requests: Option<Sender<Request>>,
    outcomes: Receiver<Outcome>,
    worker: Option<JoinHandle<()>>,
    /// 立てると、ワーカーは、まだ取り出していない要求を実行せずに終わる (捨てるとき)。
    stop: Arc<AtomicBool>,
    attempts: Arc<AtomicUsize>,
    error_flag: Arc<AtomicU64>,
    /// 結果をまだ受け取っていない要求の数と、そのうち開き直しの数。
    in_flight: usize,
    reopen_in_flight: usize,
    held: Vec<HeldOp>,

    // ---- 出力とトランスポートの状態 ----
    stream_open: bool,
    stream_serial: u64,
    device_name: String,
    /// 開いているストリームのバッファサイズ (開いたときの値。 `None` はデバイスの既定値)。 ログに書く。
    output_buffer: Option<u32>,
    /// 出力のサンプルレート (フレーム番号で持つ値のレート)。 ストリームを開いていない間は、設定とデバイスの
    /// 一覧から決めたレート。
    rate: u32,
    /// UI 側のトランスポートの写し。
    shadow: TransportState,
    /// エンジンのキューに送れずに手元に残しているメッセージ (送る順)。
    pending: VecDeque<EngineMessage>,
    /// キューに送れたメッセージの累計。
    pushed: u64,
    /// キューに送れた、使うリサンプラーを作り直す受け渡し (`active` を持つもの) の累計 (予備だけの補充は数えない)。
    rebuilds_sent: u64,
    /// 最後に送れたトランスポートの操作の番号 (そのときの `pushed`)。 エンジンの取り込み済みの件数がこれ以上なら、
    /// 送った操作はすべて反映済み。 リサンプラーの受け渡しは数えない。
    last_transport_pushed: u64,
    selection: Option<(Seconds, Seconds)>,
    /// ループ範囲 (秒)。 正本。 フレーム番号は、出力のサンプルレートごとにここから作る。 プロジェクト・履歴・
    /// アプリの設定に入れず、保存しない。
    loop_range: Option<(Seconds, Seconds)>,
    /// 「比較して聴く」の比較対象。 UI の状態で、保存せず、Undo の履歴に入れない (ループと同じ置き方)。
    compare_target: CompareTarget,
    /// 「左右で比較」のオン・オフ。 `compare_target` が比較なしのときも切り替えられる。
    split_compare: bool,
    /// 再生中にサンプルレートの状況が変わった。 再生が止まった時点で見直す。
    rate_check_pending: bool,

    // ---- 再生用スナップショット ----
    /// トラックごとの列の計画と、レンダリングのジョブ・結果の置き場。
    planner: SegmentPlanner,
    tracks: HashMap<TrackId, TrackPlayback>,
    /// `tracks` の各入力が作られたソース (前の入力を引き継ぐときに、同じソースかを確かめる)。
    track_sources: HashMap<TrackId, SourceHash>,
    snapshot: Arc<PlaybackSnapshot>,
    /// 入力の版番号のカウンター。 増やすだけで、同じ値を 2 回振らない。
    version_counter: u64,
    /// 再生の版番号。 ドキュメントの変化を受ける (`document_changed`) たびに 1 増える。 レンダリング待ちの要素の
    /// 新しさ (どの版の結果をどの単位に使うか) を比べるのに使う。 入力の版番号とは別。
    playback_version: u64,
    /// リサンプラーを渡した流れ (トラックと、補正後か補正前か) と、そのときの値。
    delivered: HashMap<(TrackId, StreamLayer), DeliveryKey>,
    spare_sent: HashMap<(TrackId, StreamLayer), (DeliveryKey, u64)>,
    /// 作ったリサンプラーの累計の数え口 (`build_resampler`。 出力のワーカーとも共有する)。
    resamplers_built: Arc<AtomicU64>,
    /// 偽なら、使い回しを指定されても毎回作る (テストが、使い回さない場合と音を比べる)。
    reuse_resamplers: bool,

    events: Vec<SessionEvent>,
}

impl Playback {
    /// 設定を読み、最初のストリームを開く (ウィンドウを出す前の起動処理として、UI スレッドで行う)。
    pub(crate) fn new(config: &SessionConfig, pool: Arc<WorkerPool>) -> Playback {
        let stored = read_stored_settings(&config.settings_dir, config.settings_fs.as_ref());
        let cache_limit_gb = stored.cache_limit_gb;
        let separation_model = saved_model(
            config.separation_models,
            stored.separation_model.as_deref().unwrap_or_default(),
        )
        .setting_name
        .to_string();
        let (settings, unreadable) = match stored.audio {
            SettingsLoad::Missing => (AudioSettings::default(), false),
            SettingsLoad::Loaded(settings) => (settings, false),
            SettingsLoad::Invalid => {
                tracing::warn!(
                    path = %config.settings_dir.display(), error = %"Invalid", "settings unreadable"
                );
                (AudioSettings::default(), true)
            }
        };

        let (engine, handle) = Engine::new(FALLBACK_CLOSED_RATE, config.engine_config);
        let handle = Arc::new(handle);
        let attempts = Arc::new(AtomicUsize::new(0));
        let error_flag = Arc::new(AtomicU64::new(0));
        let resamplers_built = Arc::new(AtomicU64::new(0));
        let mut controller = OutputController::new(
            Arc::clone(&config.output),
            engine,
            Arc::clone(&handle),
            FALLBACK_CLOSED_RATE,
            Arc::clone(&attempts),
            Arc::clone(&error_flag),
            Arc::clone(&resamplers_built),
        );
        let first = controller.handle(Request::Reopen(ReopenRequest {
            settings: settings.clone(),
            cover_rate: None,
            state: TransportState::default(),
            loop_range: None,
            frame_rate: FALLBACK_CLOSED_RATE,
            pending_transport: Vec::new(),
            chained: false,
            tracks: Vec::new(),
        }));

        let (request_tx, request_rx) = crossbeam_channel::unbounded::<Request>();
        let (outcome_tx, outcome_rx) = crossbeam_channel::unbounded::<Outcome>();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = std::thread::Builder::new()
            .name("vox-output".to_string())
            .spawn(move || {
                for request in request_rx {
                    // 捨てるときは、まだ取り出していない要求を実行しない (実デバイスを何度も開き直さない)
                    if worker_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let outcome = controller.handle(request);
                    if outcome_tx.send(outcome).is_err() {
                        break;
                    }
                }
            })
            .ok();

        let snapshot = Arc::new(PlaybackSnapshot::default());
        let mut playback = Playback {
            settings,
            cache_limit_gb,
            separation_model,
            writer: SettingsWriter::new(
                config.settings_dir.clone(),
                Arc::clone(&config.settings_fs),
            ),
            devices: Vec::new(),
            unreadable,
            saved_device_missing: None,
            rate_fallback: None,
            buffer_fallback: None,
            not_saved: None,
            limit_not_saved: None,
            model_not_saved: false,
            cover_rate: None,
            _prefetch: handle.prefetcher().spawn_worker(),
            handle,
            requests: worker.as_ref().map(|_| request_tx),
            outcomes: outcome_rx,
            worker,
            stop,
            attempts,
            error_flag,
            in_flight: 0,
            reopen_in_flight: 0,
            held: Vec::new(),
            stream_open: false,
            stream_serial: 0,
            device_name: String::new(),
            output_buffer: None,
            rate: FALLBACK_CLOSED_RATE,
            shadow: TransportState::default(),
            pending: VecDeque::new(),
            pushed: 0,
            rebuilds_sent: 0,
            last_transport_pushed: 0,
            selection: None,
            loop_range: None,
            compare_target: CompareTarget::default(),
            split_compare: false,
            rate_check_pending: false,
            planner: SegmentPlanner::new(pool),
            tracks: HashMap::new(),
            track_sources: HashMap::new(),
            snapshot,
            version_counter: 0,
            playback_version: 0,
            delivered: HashMap::new(),
            spare_sent: HashMap::new(),
            resamplers_built,
            reuse_resamplers: true,
            events: Vec::new(),
        };
        playback.apply_outcome(first);
        // 保存されていた出力デバイスが見つからない知らせは、起動時の 1 回だけ作る
        playback.saved_device_missing = missing_device_name(&playback.settings, &playback.devices);
        playback
    }

    // ---- 読み出し ----

    pub(crate) fn audio_settings(&self) -> &AudioSettings {
        &self.settings
    }

    pub(crate) fn cache_limit_gb(&self) -> u32 {
        self.cache_limit_gb
    }

    pub(crate) fn separation_model(&self) -> &str {
        &self.separation_model
    }

    pub(crate) fn device_list(&self) -> &[DeviceInfo] {
        &self.devices
    }

    pub(crate) fn status_notices(&self) -> Vec<Notice> {
        let mut notices = Vec::new();
        if self.unreadable {
            notices.push(Notice::SettingsUnreadable);
        }
        if let Some(name) = &self.saved_device_missing {
            notices.push(Notice::SavedDeviceMissing { name: name.clone() });
        }
        if let Some(fallback) = self.rate_fallback {
            notices.push(Notice::RateFallback(fallback));
        }
        if let Some(requested) = self.buffer_fallback {
            notices.push(Notice::BufferFallback { requested });
        }
        if let Some(dir) = &self.not_saved {
            notices.push(Notice::SettingsNotSaved { dir: dir.clone() });
        }
        if let Some(dir) = &self.limit_not_saved {
            notices.push(Notice::CacheLimitNotSaved { dir: dir.clone() });
        }
        if self.model_not_saved {
            notices.push(Notice::SeparationModelNotSaved);
        }
        notices
    }

    pub(crate) fn output_rate(&self) -> u32 {
        self.rate
    }

    pub(crate) fn stream_open(&self) -> bool {
        self.stream_open
    }

    pub(crate) fn open_attempts(&self) -> usize {
        self.attempts.load(Ordering::SeqCst)
    }

    pub(crate) fn playhead_frames(&self) -> u64 {
        self.view().position
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.view().playing
    }

    /// 出力のストリームの開き直しの最中か。
    pub(crate) fn is_reopening(&self) -> bool {
        self.reopen_in_flight > 0
    }

    pub(crate) fn is_looping(&self) -> bool {
        self.shadow.looping
    }

    /// 開き直しの最中に取っておいた最後のオン・オフの操作の値。 なければ写しの値。
    pub(crate) fn loop_requested(&self) -> bool {
        self.held
            .iter()
            .rev()
            .find_map(|op| match op {
                HeldOp::SetLoop(looping) => Some(*looping),
                _ => None,
            })
            .unwrap_or(self.shadow.looping)
    }

    pub(crate) fn compare_target(&self) -> CompareTarget {
        self.compare_target
    }

    pub(crate) fn split_compare(&self) -> bool {
        self.split_compare
    }

    pub(crate) fn render_count(&self) -> u64 {
        self.planner.render_count()
    }

    /// 音源 `sources` の、すでにあるレンダリングの結果 (書き出しが写し取る)。
    pub(crate) fn finished_renders(
        &self,
        sources: &HashSet<SourceHash>,
    ) -> HashMap<ElementKey, Arc<RenderedSegment>> {
        self.planner.finished_renders(sources)
    }

    /// 今使っているレンダラー (書き出しが同じものを使う)。
    pub(crate) fn renderers(&self) -> Renderers {
        self.planner.renderers()
    }

    /// 音源を参照するセグメントの台帳にセグメントがあるソースの集合 (テスト用)。
    #[cfg(test)]
    pub(crate) fn cached_render_sources(&self) -> HashSet<SourceHash> {
        self.planner.cached_sources()
    }

    /// 前の計画のレンダリングのキーを使い回すかを切り替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_key_reuse(&mut self, reuse: bool) {
        self.planner.set_key_reuse(reuse);
    }

    /// トラック `track` の、前の計画のレンダリングのキー (テスト用)。
    #[cfg(test)]
    pub(crate) fn planned_keys(&self, track: vox_model::TrackId) -> Vec<vox_render::RenderKey> {
        self.planner.planned_keys(track)
    }

    /// トラック `track` の、再生の計画のすべてのレンダリングの要素のキー (テスト用)。
    #[cfg(test)]
    pub(crate) fn planned_element_keys(&self, track: vox_model::TrackId) -> Vec<ElementKey> {
        self.planner.planned_element_keys(track)
    }

    /// トラック `track` の、再生の計画の時間を変える要素が持つ時間マップ (テスト用)。
    #[cfg(test)]
    pub(crate) fn time_element_map(&self, track: vox_model::TrackId) -> Option<Arc<TimeMap>> {
        self.planner.time_element_map(track)
    }

    /// トラック `track` の、鳴らしている列の要素の出力の位置と元音源の範囲 (テスト用)。
    #[cfg(test)]
    pub(crate) fn playing_sources(
        &self,
        track: vox_model::TrackId,
    ) -> Vec<(vox_model::OutputSpan, Option<vox_model::SourceRange>)> {
        self.planner.playing_sources(track)
    }

    /// 3 種のレンダラーを差し替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_renderers(&mut self, renderers: Renderers) {
        self.planner.set_renderers(renderers);
    }

    /// これまでに出したレンダリングのジョブの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn render_jobs_started(&self) -> u64 {
        self.planner.jobs_started()
    }

    /// レンダリングのジョブの結果を受けた回数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn render_results_received(&self) -> u64 {
        self.planner.jobs_received()
    }

    /// 今のドキュメントの版で失敗したレンダリングの数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn render_failures(&self) -> usize {
        self.planner.failed_count()
    }

    /// レンダリングの手法を差し替える (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_voice_renderer(&mut self, renderer: Arc<dyn vox_render::VoiceRenderer>) {
        self.planner.set_renderer(renderer);
    }

    /// レンダリングのジョブを動かすワーカープールを替える (テスト用)。
    #[cfg(test)]
    pub(crate) fn set_worker_pool(&mut self, pool: Arc<crate::worker_pool::WorkerPool>) {
        self.planner.set_pool(pool);
    }

    /// レンダリング結果のキャッシュの容量を替える (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_render_cache_capacity(&mut self, bytes: usize) {
        self.planner.set_cache_capacity(bytes);
    }

    #[cfg(test)]
    pub(crate) fn engine_handle(&self) -> &EngineHandle {
        &self.handle
    }

    /// 再生用スナップショット (テスト用)。
    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> &Arc<PlaybackSnapshot> {
        &self.snapshot
    }

    /// ワーカーを止める旗 (テスト用)。
    #[cfg(test)]
    pub(crate) fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// 送れたメッセージの累計と、手元に残しているメッセージの数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn queue_counts(&self) -> (u64, usize) {
        (self.pushed, self.pending.len())
    }

    /// キューに送れた、使うリサンプラーを作り直す受け渡しの累計 (f004 の RS5 と同じく、予備だけの補充と
    /// トランスポートの操作は数えない)。
    #[cfg(test)]
    pub(crate) fn rebuilds_sent(&self) -> u64 {
        self.rebuilds_sent
    }

    /// この `Playback` が作ったリサンプラーの累計 (使うものと予備。 `sync_resamplers`・`refill_spares`・
    /// 出力のワーカーのすべて。 テスト用)。
    #[cfg(test)]
    pub(crate) fn resamplers_built(&self) -> u64 {
        self.resamplers_built.load(Ordering::Relaxed)
    }

    /// 偽にすると、使い回しを指定されても今までどおり毎回作る (テスト用。 使い回した音の比べる相手)。
    #[cfg(test)]
    pub(crate) fn set_resampler_reuse(&mut self, enabled: bool) {
        self.reuse_resamplers = enabled;
    }

    /// 流れ `layer` のリサンプラーを、今のスナップショットの値で渡し済みと記録する (テスト用。 エンジンに送らない。
    /// エンジンが持たない元に使い回しを指示する、UI の記録とエンジンの食い違いを作る)。
    #[cfg(test)]
    pub(crate) fn claim_delivered(&mut self, track: TrackId, layer: StreamLayer) {
        let found = self
            .snapshot
            .tracks
            .iter()
            .find(|candidate| candidate.track == track)
            .map(|found| (found.input_version, found.sample_rate()));
        if let Some((version, track_rate)) = found {
            self.delivered
                .insert((track, layer), (version, track_rate, self.rate));
        }
    }

    /// UI が読むトランスポートの状態。 ストリームを開いていて、送った操作をエンジンがすべて取り込んだ後なら
    /// エンジンの値、そうでなければ UI 側の写し。
    fn view(&self) -> TransportState {
        if self.engine_state_is_current() {
            TransportState {
                playing: self.handle.is_playing(),
                position: self.handle.position(),
                play_start: self.handle.play_start(),
                ..self.shadow
            }
        } else {
            self.shadow
        }
    }

    /// エンジンの原子変数の値が、送ったトランスポートの操作を反映済みか。 リサンプラーの受け渡しは、再生位置などを
    /// 変えないので、取り込み待ちでも反映済みと見なす (補充のたびに表示が写しへ戻らないように)。
    fn engine_state_is_current(&self) -> bool {
        self.stream_open
            && self.reopen_in_flight == 0
            && !self
                .pending
                .iter()
                .any(|message| matches!(message, EngineMessage::Transport(_)))
            && self.handle.processed_messages() >= self.last_transport_pushed
    }

    fn refresh_shadow(&mut self) {
        self.shadow = self.view();
    }

    // ---- ドキュメントの変化 ----

    /// 表示と再生に使うドキュメントの版が `old` から `new` に変わったときに、再生用スナップショットを
    /// 作り直して差し替える (コマンドの適用、Undo、Redo、トランザクションの update と破棄、読み込みの完了)。
    ///
    /// - 各トラックの `TrackMix` は、新しい版の設定から求める。 ミュート・ソロから決める `audible` は、
    ///   ソロのトラック (ミュートしているものを含む) が 1 つ以上あれば「ソロでミュートでない」、なければ
    ///   「ミュートでない」。
    /// - 入力の版番号は、`old` にないトラック (追加と、Undo/Redo で戻るトラック。 ソースが違うトラックも含む)
    ///   と、開始位置補正・フェードインアウトのどれかが変わったトラックに、セッションのカウンターを 1 増やした
    ///   値を振る。 それ以外のトラックは前の値のままで、エンジンはリサンプラーを作り直さない。
    /// - 歌ってみたボーカルのレートと、トラックの増減による「ボーカル音源に合わせる」の見直しも、この経路で行う。
    /// - 列の中身 (音源を参照する要素とレンダリング結果の要素) は、入力の版番号を変えずに作り直す。 版が変わったので、
    ///   失敗したレンダリングのキーは忘れる。
    /// - 再生の版番号を 1 増やす。 レンダリング待ちの要素の新しさは、この番号で比べる (`VersionId` や履歴の位置では
    ///   比べない。 Undo で前の内容に戻ったドキュメントも、新しい番号の版になる)。
    pub(crate) fn document_changed(
        &mut self,
        old: &Document,
        new: &Document,
        registry: &SourceRegistry,
        inputs: &RenderInputs,
    ) {
        self.document_changed_with(old, new, registry, inputs, ResamplerPolicy::Build);
    }

    /// `document_changed` と同じ。 入力の版番号が変わった流れのリサンプラーを、`policy` で渡す
    /// (開始位置のドラッグの更新は、新しく作らず、エンジンが持つものの使い回しを指示する)。
    pub(crate) fn document_changed_with(
        &mut self,
        old: &Document,
        new: &Document,
        registry: &SourceRegistry,
        inputs: &RenderInputs,
        policy: ResamplerPolicy,
    ) {
        self.playback_version += 1;
        self.planner.begin_version(self.playback_version);
        self.rebuild(old, new, registry, inputs, policy);
    }

    /// 版を変えずに、列を作り直して差し替える (ピッチマークが加わったとき、レンダリングの結果を受けたとき、再リンクが
    /// 完了したとき)。 失敗した
    /// レンダリングのキーは忘れない。 入力の版番号は変えない。
    pub(crate) fn refresh(
        &mut self,
        document: &Document,
        registry: &SourceRegistry,
        inputs: &RenderInputs,
    ) {
        self.rebuild(document, document, registry, inputs, ResamplerPolicy::Build);
    }

    /// 終わったレンダリングのジョブの結果を受ける。 1 つでも受けたら真 (呼び出し側が `refresh` を呼ぶ)。
    pub(crate) fn poll_renders(&mut self) -> bool {
        self.planner.poll_renders()
    }

    fn rebuild(
        &mut self,
        old: &Document,
        new: &Document,
        registry: &SourceRegistry,
        inputs: &RenderInputs,
        policy: ResamplerPolicy,
    ) {
        self.planner.begin_plan();
        let audible_in_new = audible_in(new.tracks());
        let mut kept = HashMap::with_capacity(new.tracks().len());
        let mut ordered = Vec::with_capacity(new.tracks().len());
        for track in new.tracks() {
            let audible = audible_in_new(track);
            let mix_with_pan = |pan: f64| {
                TrackMix::new(
                    track.volume_db,
                    pan,
                    audible,
                    track.fade_in,
                    track.fade_out,
                    track.offset,
                )
            };
            let mix = mix_with_pan(track.pan);
            // 前の版に同じソースのトラックがあり、引き継ぐ入力もそのソースのものであるときだけ、前の入力を引き継げる
            // (ドキュメントの差し替えの前後で同じ `TrackId` が別のソースを指しても、前の入力を使わない)
            let previous = old
                .tracks()
                .iter()
                .find(|before| before.id == track.id && before.source == track.source);
            let existing = self
                .tracks
                .get(&track.id)
                .filter(|_| self.track_sources.get(&track.id) == Some(&track.source))
                .cloned();
            // 列は、直前の列 (同じソースで残っているもの) を踏まえて計画する。 計画できなければ (登録簿にない)、
            // 直前の列があればそのまま使う
            let prior = existing
                .as_ref()
                .map(|existing| Arc::clone(&existing.segments));
            let prior_uncorrected = existing
                .as_ref()
                .and_then(|existing| existing.uncorrected.clone());
            let segments = self
                .planner
                .plan_track(track, registry, inputs, prior.as_ref())
                .or(prior);
            let mut playback = match (previous, existing, segments) {
                (Some(before), Some(existing), Some(segments))
                    if before.offset == track.offset
                        && before.fade_in == track.fade_in
                        && before.fade_out == track.fade_out =>
                {
                    TrackPlayback {
                        mix,
                        segments,
                        ..existing
                    }
                }
                (Some(_), Some(existing), Some(segments)) => TrackPlayback {
                    input_version: self.next_input_version(),
                    mix,
                    segments,
                    ..existing
                },
                (_, _, Some(segments)) => TrackPlayback {
                    track: track.id,
                    segments,
                    input_version: self.next_input_version(),
                    mix,
                    uncorrected: None,
                    compare: CompareRoute::Off,
                },
                (_, _, None) => continue,
            };
            // 比較の設定だけが変わっても、入力の版番号は変えない (比較の切り替えは、組になるトラックの切り替えに乗る)
            (playback.uncorrected, playback.compare) =
                self.compare_streams(track, registry, prior_uncorrected);
            // 左右で比較では、補正前を左・補正後を右だけに流すので、パンは使わない (音量とミュート・ソロだけの係数)
            if playback.compare == CompareRoute::Split {
                playback.mix = mix_with_pan(0.0);
            }
            kept.insert(track.id, playback.clone());
            ordered.push(playback);
        }
        // ドキュメントから消えたトラックの受け渡しの記録は捨てる (戻ってくるトラックには新しい版番号を振る)
        // 補正前の流れは、比較をやめると渡した記録も捨てる (エンジンは使い終えたリサンプラーを手放すので、また比較するときに送る)
        let in_use = |id: &TrackId, layer: StreamLayer| {
            kept.get(id).is_some_and(|track| track.has_layer(layer))
        };
        self.delivered.retain(|(id, layer), _| in_use(id, *layer));
        self.spare_sent.retain(|(id, layer), _| in_use(id, *layer));
        self.track_sources = new
            .tracks()
            .iter()
            .filter(|track| kept.contains_key(&track.id))
            .map(|track| (track.id, track.source))
            .collect();
        self.tracks = kept;
        self.planner
            .finish_plan(ordered.iter().map(|track| (track.track, &track.segments)));
        inputs.time_maps.retain(new.tracks());
        self.snapshot = Arc::new(PlaybackSnapshot { tracks: ordered });
        self.handle.swap_snapshot(Arc::clone(&self.snapshot));

        let cover_rate = cover_vocal_rate(new.tracks().iter().filter_map(|track| {
            registry
                .get(&track.source)
                .map(|source| (track.role, source.sample_rate))
        }));
        let rate_may_change = cover_rate != self.cover_rate
            || old.tracks().len() != new.tracks().len()
            || old
                .tracks()
                .iter()
                .zip(new.tracks())
                .any(|(before, after)| before.id != after.id);
        self.cover_rate = cover_rate;
        self.sync_resamplers(policy);
        if rate_may_change {
            self.reevaluate_rate();
        }
    }

    /// ドキュメントを丸ごと `new` に差し替えるとき (開く、新規プロジェクト、自動保存からの復旧) の再生側の処理。 再生を止め、
    /// 再生位置と再生の開始位置を 0 にし、範囲選択を外し、全トラックに新しい入力の版番号を振る
    /// (差し替えの前後で同じ `TrackId` が別のトラックを指しうるため、前の入力を引き継がない)。
    /// 新しいドキュメントのどのトラックも参照しないソースのセグメントは、レンダリングキャッシュから取り除く
    /// (`document_changed` で新しいセグメントを得る前に行う。 音源を参照するセグメントの台帳と、レンダリング結果の LRU の両方)。
    pub(crate) fn document_replaced(
        &mut self,
        new: &Document,
        registry: &SourceRegistry,
        inputs: &RenderInputs,
    ) {
        let keep: HashSet<SourceHash> = new.tracks().iter().map(|track| track.source).collect();
        self.planner.replace_document(&keep);
        self.selection = None;
        // ループ範囲は、ドキュメントとともに消える (ループ再生のオン・オフは変えない)。 エンジンに範囲が残らないよう、
        // 消す操作を、再生位置を 0 にする `Reset` の前に送る。 正本が `None` なら、エンジンにも範囲はない (範囲は正本からしか
        // 作らない) ので送らない。 差し替えで送るメッセージを `Reset` の 1 件に保つため
        if self.loop_range.is_some() {
            self.set_loop_range(None);
        }
        self.operate(HeldOp::ResetToStart);
        self.tracks.clear();
        self.track_sources.clear();
        self.delivered.clear();
        self.spare_sent.clear();
        self.document_changed(&Document::new(), new, registry, inputs);
    }

    /// 次の入力の版番号 (セッションに 1 つのカウンターを 1 増やした値)。
    fn next_input_version(&mut self) -> u64 {
        self.version_counter += 1;
        self.version_counter
    }

    /// 「ボーカル音源に合わせる」のレートや、そのフォールバックの状況を見直す。
    fn reevaluate_rate(&mut self) {
        if self.reopen_in_flight > 0 {
            return;
        }
        let resolved = resolve_output(&self.settings, &self.devices, self.cover_rate);
        if !self.stream_open {
            // 開いていない間は、開き直しを試みず、使うレートだけを決め直す (文は出さない)
            self.set_frame_rate(closed_rate_of(&resolved));
            return;
        }
        self.refresh_shadow();
        if self.shadow.playing {
            // 再生中は開き直さず、今の文もそのままにする。 再生が止まった時点で見直す
            self.rate_check_pending = true;
            return;
        }
        if let Ok(resolved) = resolved {
            if resolved.rate == self.rate {
                self.rate_fallback = resolved.rate_fallback;
            } else {
                self.request_reopen();
            }
        }
    }

    /// 再生が止まったときの後始末 (再生中に変わったサンプルレートの状況を見直す)。
    fn after_stop(&mut self) {
        if self.rate_check_pending {
            self.rate_check_pending = false;
            self.reevaluate_rate();
        }
    }

    /// 出力のサンプルレートを変え、フレーム番号で持つ値を変換する。
    fn set_frame_rate(&mut self, rate: u32) {
        if rate != self.rate {
            self.shadow = convert_state(self.shadow, self.rate, rate);
            // ループ範囲のフレーム番号は、古いレートの値を換算せず、秒の正本から作り直す
            self.shadow.loop_range = loop_range_frames(self.loop_range, rate);
            self.rate = rate;
        }
    }

    // ---- リサンプラーとキュー ----

    /// トラック `track` の、比較のための補正前の列と出力の形。 比較しない (`Off`) か、補正前の列を作れない (登録簿に
    /// ソースがない) ときは `(None, Off)`。 `prior` は、前の再生用スナップショットの同じソースの補正前の列 (使い回す)。
    fn compare_streams(
        &mut self,
        track: &Track,
        registry: &SourceRegistry,
        prior: Option<Arc<[PlaybackSegment]>>,
    ) -> (Option<Arc<[PlaybackSegment]>>, CompareRoute) {
        let route = compare_route(track.role, self.compare_target, self.split_compare);
        if route == CompareRoute::Off {
            return (None, CompareRoute::Off);
        }
        match self
            .planner
            .whole_source(track.source, registry, prior.as_ref())
        {
            Some(uncorrected) => (Some(uncorrected), route),
            None => (None, CompareRoute::Off),
        }
    }

    /// 再生用スナップショットのリサンプルするトラックのうち、まだ渡していないものに、新しいリサンプラーと予備を渡す。
    /// 補正後の流れと、比較のための補正前の流れ (`StreamLayer`) に、それぞれ渡す。
    ///
    /// `policy` が `ReuseOffsetDrag` で、その流れの渡し済みの鍵が、トラックのレートと出力のレートは同じで入力の版番号
    /// だけが違うときは、新しく作らず、エンジンが持つリサンプラーの使い回しの指示 (`ReuseResamplers`) を送る。
    /// 指示は、使うリサンプラーを作り直す受け渡しとして数えない (`rebuilds_sent`)。 エンジンが満たせなかった指示は、
    /// `recover_reuse_failures` が本物の受け渡しに替える。
    fn sync_resamplers(&mut self, policy: ResamplerPolicy) {
        if !self.stream_open || self.reopen_in_flight > 0 {
            return;
        }
        let output_rate = self.rate;
        let tracks = self.snapshot.tracks.clone();
        for track in tracks {
            let track_rate = track.sample_rate();
            let channels = track.channels();
            if !needs_resampler(track_rate, channels, output_rate) {
                continue;
            }
            let key = (track.input_version, track_rate, output_rate);
            for layer in [StreamLayer::Corrected, StreamLayer::Uncorrected] {
                if !track.has_layer(layer)
                    || self.delivered.get(&(track.track, layer)) == Some(&key)
                {
                    continue;
                }
                let previous = self.delivered.insert((track.track, layer), key);
                let reusable = policy == ResamplerPolicy::ReuseOffsetDrag
                    && self.reuse_resamplers
                    && previous.is_some_and(|(_, previous_rate, previous_output)| {
                        previous_rate == track_rate && previous_output == output_rate
                    });
                if reusable {
                    self.push_message(EngineMessage::ReuseResamplers(ResamplerReuse {
                        track: track.track,
                        layer,
                        input_version: track.input_version,
                        track_rate,
                        output_rate,
                    }));
                    continue;
                }
                self.push_message(EngineMessage::Resamplers(ResamplerDelivery {
                    track: track.track,
                    layer,
                    input_version: track.input_version,
                    track_rate,
                    output_rate,
                    active: Some(build_resampler(
                        &self.resamplers_built,
                        track_rate,
                        output_rate,
                        channels,
                    )),
                    spare: Some(build_resampler(
                        &self.resamplers_built,
                        track_rate,
                        output_rate,
                        channels,
                    )),
                }));
            }
        }
    }

    /// エンジンが満たせなかった使い回しの指示の流れ (元がない、チャンネル数が違う、元が手放された) を、本物の
    /// 受け渡し (今のスナップショットの使うリサンプラーと予備) に替える。 UI は受け渡し済みの記録を進めているので、
    /// その流れの記録を消して、使い回しを指定せずに渡し直す。 そうしないと、そのスナップショットは、リサンプラーが
    /// そろわず採用されない。 ストリームを開いていない間と開き直しの間は読まない (開いた結果の処理が捨てる)。
    fn recover_reuse_failures(&mut self) {
        if !self.stream_open || self.reopen_in_flight > 0 {
            return;
        }
        let failures = self.handle.take_reuse_failures();
        if failures.is_empty() {
            return;
        }
        for stream in failures {
            self.delivered.remove(&stream);
        }
        self.sync_resamplers(ResamplerPolicy::Build);
    }

    /// 使うリサンプラーがあり予備がないトラックに、予備を補充する。 同じトラックには、エンジンが前に送った
    /// 補充を取り込むまで、重ねて送らない。
    fn refill_spares(&mut self) {
        if !self.stream_open || self.reopen_in_flight > 0 {
            return;
        }
        // 取り込み済みの件数を先に読む (その後に読むトラックの一覧は、その件数と同じかより新しい)
        let processed = self.handle.processed_messages();
        let output_rate = self.rate;
        for (id, layer) in self.handle.streams_wanting_spare() {
            // スナップショットにないトラック (まだ公開していない、または外れた) には送らない
            let Some(track) = self
                .snapshot
                .tracks
                .iter()
                .find(|track| track.track == id)
                .cloned()
            else {
                continue;
            };
            let track_rate = track.sample_rate();
            let channels = track.channels();
            if !track.has_layer(layer) {
                continue;
            }
            let key = (track.input_version, track_rate, output_rate);
            if let Some((sent_key, at)) = self.spare_sent.get(&(id, layer))
                && *sent_key == key
                && processed < *at
            {
                continue;
            }
            self.push_message(EngineMessage::Resamplers(ResamplerDelivery {
                track: id,
                layer,
                input_version: track.input_version,
                track_rate,
                output_rate,
                active: None,
                spare: Some(build_resampler(
                    &self.resamplers_built,
                    track_rate,
                    output_rate,
                    channels,
                )),
            }));
            let at = self.pushed + self.pending.len() as u64;
            self.spare_sent.insert((id, layer), (key, at));
        }
    }

    /// メッセージを順番を保ってキューに送る。 満杯なら手元に残す。
    fn push_message(&mut self, message: EngineMessage) {
        if !self.pending.is_empty() {
            self.pending.push_back(message);
            return;
        }
        let is_transport = matches!(message, EngineMessage::Transport(_));
        let is_rebuild = is_active_delivery(&message);
        match self.handle.send_message(message) {
            Ok(()) => self.record_sent(is_transport, is_rebuild),
            Err(message) => self.pending.push_back(message),
        }
    }

    /// メッセージを 1 件キューに送れたことを数える。
    fn record_sent(&mut self, is_transport: bool, is_rebuild: bool) {
        self.pushed += 1;
        if is_rebuild {
            self.rebuilds_sent += 1;
        }
        if is_transport {
            self.last_transport_pushed = self.pushed;
        }
    }

    /// 手元に残しているメッセージを、順番を保って送り直す。
    fn flush_pending(&mut self) {
        while let Some(message) = self.pending.pop_front() {
            let is_transport = matches!(message, EngineMessage::Transport(_));
            let is_rebuild = is_active_delivery(&message);
            match self.handle.send_message(message) {
                Ok(()) => self.record_sent(is_transport, is_rebuild),
                Err(message) => {
                    self.pending.push_front(message);
                    break;
                }
            }
        }
    }

    /// 送り直しと、予備の補充。 描画のたびに呼ぶ。
    pub(crate) fn resend_pending(&mut self) {
        self.flush_pending();
        self.recover_reuse_failures();
        self.refill_spares();
    }

    // ---- トランスポート ----

    pub(crate) fn play(&mut self) {
        let selection = self.selection;
        self.operate(HeldOp::Play(selection));
    }

    pub(crate) fn pause(&mut self) {
        self.operate(HeldOp::Pause);
    }

    pub(crate) fn stop(&mut self) {
        self.operate(HeldOp::Stop);
    }

    pub(crate) fn seek_seconds(&mut self, seconds: Seconds) {
        self.operate(HeldOp::Seek(seconds));
    }

    pub(crate) fn set_loop(&mut self, looping: bool) {
        self.operate(HeldOp::SetLoop(looping));
    }

    /// 比較対象を変える。 再生用スナップショットへは、呼び出し側が `refresh` で反映する (入力の版番号は変わらない)。
    pub(crate) fn set_compare_target(&mut self, target: CompareTarget) {
        self.compare_target = target;
    }

    /// 「左右で比較」のオン・オフを変える。 再生用スナップショットへは、呼び出し側が `refresh` で反映する (入力の版番号は変わらない)。
    pub(crate) fn set_split_compare(&mut self, split: bool) {
        self.split_compare = split;
    }

    pub(crate) fn set_selection(&mut self, selection: Option<(Seconds, Seconds)>) {
        self.selection = selection;
    }

    pub(crate) fn loop_range(&self) -> Option<(Seconds, Seconds)> {
        self.loop_range
    }

    /// ループ範囲 (秒) を決める。 `None` で消す。 長さの確かめは呼び出し側が行う。 秒の正本はすぐ変え、エンジンへは、
    /// 出力のレートでフレームにして送る (開き直しの間は、結果を反映した後に送る)。
    pub(crate) fn set_loop_range(&mut self, range: Option<(Seconds, Seconds)>) {
        self.loop_range = range;
        self.operate(HeldOp::SetLoopRange(range));
    }

    /// 選択範囲を曲の終わりで切った、ループ範囲にできる範囲。 選択範囲がない、切った後が下限より短い、
    /// トラックがないときは `None`。 曲の終わりの秒は、出力のレートでの曲の終わりのフレームから求める。
    pub(crate) fn loop_selection_range(&self) -> Option<(Seconds, Seconds)> {
        let (from, to) = self.selection?;
        let rate = self.rate;
        let end = self.snapshot.project_end(rate) as f64 / f64::from(rate);
        let to = Seconds(to.0.min(end));
        is_valid_loop_range(from, to).then_some((from, to))
    }

    /// 選択範囲から決めた `range` (`loop_selection_range` の値) をループ範囲にして、ループ再生をオンにし、再生中なら
    /// 選択範囲の再生をやめて今の位置から続け、そうでなければ範囲の始めへ移る。 すべて 1 回の呼び出しで行う。
    pub(crate) fn loop_selection(&mut self, range: (Seconds, Seconds)) {
        self.set_loop_range(Some(range));
        self.set_loop(true);
        self.operate(HeldOp::FollowLoopSelection { start: range.0 });
    }

    /// 開き直しの最中なら受けた順に取っておき、そうでなければすぐ処理する。
    fn operate(&mut self, op: HeldOp) {
        if self.reopen_in_flight > 0 {
            self.held.push(op);
            return;
        }
        match op {
            HeldOp::Play(selection) => self.do_play(selection),
            HeldOp::Pause => self.do_pause(),
            HeldOp::Stop => self.do_stop(),
            HeldOp::Seek(seconds) => self.do_seek(seconds),
            HeldOp::SetLoop(looping) => self.do_set_loop(looping),
            HeldOp::SetLoopRange(range) => self.do_set_loop_range(range),
            HeldOp::FollowLoopSelection { start } => self.do_follow_loop_selection(start),
            HeldOp::ResetToStart => self.do_reset_to_start(),
        }
    }

    /// 操作を UI 側の写しに適用し、ストリームが開いていればエンジンに送る。
    fn issue(&mut self, command: TransportCommand) {
        let mut transport = Transport::default();
        transport.restore(self.shadow);
        transport.apply(command);
        self.shadow = transport.state();
        if self.stream_open {
            self.push_message(EngineMessage::Transport(command));
        }
    }

    fn do_play(&mut self, selection: Option<(Seconds, Seconds)>) {
        self.refresh_shadow();
        if self.shadow.playing {
            return;
        }
        let rate = self.rate;
        let end = self.snapshot.project_end(rate);
        // トラックがなければ何もしない
        if self.snapshot.tracks.is_empty() || end == 0 {
            return;
        }
        let (range, start) = match selection {
            Some((from, to)) => {
                let from = seconds_to_frames(from, rate);
                let to = seconds_to_frames(to, rate).min(end);
                if from >= end || from >= to {
                    return;
                }
                (Some((from, to)), from)
            }
            None => {
                let position = self.shadow.position;
                if position < end {
                    (None, position)
                } else {
                    // 曲の終わりから。 ループ再生がオンで有効なループ範囲があれば範囲の始めから、なければ曲の頭から
                    // (再生を始めた位置も同じ)
                    let start = loop_range_frames(self.loop_range, rate)
                        .filter(|&(from, _)| self.shadow.looping && from < end)
                        .map_or(0, |(from, _)| from);
                    (None, start)
                }
            }
        };
        if self.stream_open {
            self.issue(TransportCommand::Play { range, start });
        } else {
            // ストリームを開き直し、開けたらそのまま再生を始める
            self.shadow = TransportState {
                playing: true,
                position: start,
                play_start: start,
                range,
                ..self.shadow
            };
            self.request_reopen();
        }
    }

    fn do_pause(&mut self) {
        self.refresh_shadow();
        if !self.shadow.playing {
            return;
        }
        self.issue(TransportCommand::Pause);
        self.after_stop();
    }

    fn do_stop(&mut self) {
        self.refresh_shadow();
        self.issue(TransportCommand::Stop);
        self.after_stop();
    }

    fn do_seek(&mut self, seconds: Seconds) {
        self.refresh_shadow();
        let frame = seconds_to_frames(seconds, self.rate);
        self.issue(TransportCommand::Seek(frame));
    }

    /// 1 件の `Reset` で、停止し、再生位置と再生の開始位置を 0 にし、範囲をなくす (ループは変えない)。
    /// 途中の状態を作らないため、コールバックが間に入っても旧ドキュメントの音は出ない。
    fn do_reset_to_start(&mut self) {
        self.refresh_shadow();
        self.issue(TransportCommand::Reset);
        self.after_stop();
    }

    fn do_set_loop(&mut self, looping: bool) {
        self.refresh_shadow();
        self.issue(TransportCommand::SetLoop(looping));
    }

    /// 秒のループ範囲を、今の出力のレートのフレームにして送る。 丸めた後に始めが終わり以降になれば、範囲なしとして送る
    /// (秒の正本は変えない)。
    fn do_set_loop_range(&mut self, range: Option<(Seconds, Seconds)>) {
        self.refresh_shadow();
        let frames = loop_range_frames(range, self.rate);
        self.issue(TransportCommand::SetLoopRange(frames));
    }

    /// 再生中なら、範囲選択の再生だけをやめる (再生位置と再生の開始位置は変えない)。 そうでなければ、再生位置を
    /// `start` (秒) へ移す。
    fn do_follow_loop_selection(&mut self, start: Seconds) {
        self.refresh_shadow();
        if !self.shadow.playing {
            self.do_seek(start);
        } else if self.shadow.range.is_some() {
            self.issue(TransportCommand::ClearPlayRange);
        }
    }

    // ---- オーディオ設定 ----

    pub(crate) fn set_device(&mut self, device: DeviceChoice) {
        self.change_settings(|settings| settings.device = device);
    }

    pub(crate) fn set_rate(&mut self, rate: RateChoice) {
        self.change_settings(|settings| settings.rate = rate);
    }

    pub(crate) fn set_buffer(&mut self, buffer: BufferChoice) {
        self.change_settings(|settings| settings.buffer = buffer);
    }

    /// 設定を選んだとき: 起動時の設定の読み込みの知らせを消し、`settings.json` に書き (ワーカー)、
    /// 再生中かどうかによらず、新しい設定でストリームを開き直す。
    fn change_settings(&mut self, change: impl FnOnce(&mut AudioSettings)) {
        change(&mut self.settings);
        self.unreadable = false;
        self.saved_device_missing = None;
        self.writer
            .write(SettingsWriteKind::Audio, self.stored_settings());
        self.request_reopen();
    }

    /// 書き込む値 (今のオーディオ設定、キャッシュの上限、分離のモデル)。
    fn stored_settings(&self) -> StoredSettings {
        StoredSettings {
            audio: self.settings.clone(),
            cache_limit_gb: self.cache_limit_gb,
            separation_model: self.separation_model.clone(),
        }
    }

    /// キャッシュの上限を変え、`settings.json` に書く (ワーカー)。 起動時の設定の読み込みの知らせには触れず、
    /// ストリームを開き直さない。 同じ値かどうかの判定と範囲へのそろえは呼び出し側が行う。
    pub(crate) fn set_cache_limit_gb(&mut self, gb: u32) {
        self.cache_limit_gb = gb;
        self.writer
            .write(SettingsWriteKind::CacheLimit, self.stored_settings());
    }

    /// 選んだ分離のモデルを変え、`settings.json` に書く (ワーカー)。 上限の変更と同じく、ほかには触れない。
    pub(crate) fn set_separation_model(&mut self, setting_name: &str) {
        self.separation_model = setting_name.to_string();
        self.writer
            .write(SettingsWriteKind::SeparationModel, self.stored_settings());
    }

    pub(crate) fn refresh_devices(&mut self) {
        self.send_request(Request::RefreshDevices, false);
    }

    /// ストリームを開き直す要求を出す。
    fn request_reopen(&mut self) {
        self.refresh_shadow();
        // 送れずに残していた操作は、閉じた後のエンジンに続けて取り込ませる。 リサンプラーの受け渡しは、
        // 開き直したレートで作り直す
        let pending_transport = self
            .pending
            .drain(..)
            .filter_map(|message| match message {
                EngineMessage::Transport(command) => Some(command),
                EngineMessage::Resamplers(_) | EngineMessage::ReuseResamplers(_) => None,
            })
            .collect();
        self.delivered.clear();
        self.spare_sent.clear();
        let request = Request::Reopen(ReopenRequest {
            settings: self.settings.clone(),
            cover_rate: self.cover_rate,
            state: self.shadow,
            loop_range: self.loop_range,
            frame_rate: self.rate,
            pending_transport,
            chained: self.reopen_in_flight > 0,
            tracks: self
                .snapshot
                .tracks
                .iter()
                .map(|track| TrackToResample {
                    track: track.track,
                    input_version: track.input_version,
                    track_rate: track.sample_rate(),
                    channels: track.channels(),
                })
                .collect(),
        });
        self.send_request(request, true);
    }

    fn send_request(&mut self, request: Request, reopen: bool) {
        let Some(requests) = &self.requests else {
            return;
        };
        if requests.send(request).is_ok() {
            self.in_flight += 1;
            if reopen {
                self.reopen_in_flight += 1;
            }
        }
    }

    // ---- ワーカーの結果 ----

    fn apply_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Opened(opened) => self.opened(opened),
            Outcome::OpenFailed(failed) => self.open_failed(failed),
            Outcome::Closed => self.in_flight = self.in_flight.saturating_sub(1),
            Outcome::Devices(devices) => {
                self.in_flight = self.in_flight.saturating_sub(1);
                self.devices = devices;
                if self.stream_open {
                    return;
                }
                self.reevaluate_rate();
            }
        }
    }

    fn finish_reopen(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
        self.reopen_in_flight = self.reopen_in_flight.saturating_sub(1);
    }

    fn opened(&mut self, opened: Opened) {
        let Opened {
            resolved,
            device_name,
            rate,
            serial,
            state,
            devices,
            delivered,
            pushed,
            transport_pushed,
        } = opened;
        tracing::info!(
            device = %device_name,
            rate,
            buffer = %buffer_text(resolved.buffer),
            "output stream opened"
        );
        // 古いストリームのエラーの通知は、通し番号が合わないので `check_output_errors` が除く。 ここで消すと、
        // この結果を処理する前に新しいストリームが出したエラーまで消えてしまう
        self.finish_reopen();
        // 開き直す前の使い回しの指示の失敗は、すでに捨てた指示のもの (開き直しはエンジンの置き場を作り直し、
        // 受け渡し済みの記録もここで渡し直したものに替わる)。 読んで捨てないと、渡し直したばかりの流れを、もう一度作る
        self.handle.take_reuse_failures();
        self.devices = devices;
        self.stream_open = true;
        self.stream_serial = serial;
        self.device_name = device_name;
        self.output_buffer = resolved.buffer;
        self.rate = rate;
        self.shadow = state;
        self.rate_fallback = resolved.rate_fallback;
        self.buffer_fallback = resolved.buffer_fallback;
        self.pending.clear();
        // ワーカーは、閉じるときにエンジンへ 1 回だけメッセージを取り込ませ (エンジンが断ったものはキューに残り
        // うる。 その分は最初のコールバックが取り込む)、使うリサンプラーを渡した。 渡した分は重ねて送らない。
        // 送った累計は、ワーカーが閉じた時点の取り込み済みの件数に、渡した件数を足した値にそろえる
        self.delivered = delivered
            .into_iter()
            .map(|(id, key)| ((id, StreamLayer::Corrected), key))
            .collect();
        self.spare_sent.clear();
        self.pushed = pushed;
        self.last_transport_pushed = transport_pushed;
        self.settle();
    }

    fn open_failed(&mut self, failed: OpenFailed) {
        let OpenFailed {
            error,
            tried_rate,
            tried_buffer,
            closed_rate,
            state,
            devices,
        } = failed;
        tracing::warn!(
            error = ?error,
            rate = ?tried_rate,
            buffer = ?tried_buffer,
            "output stream open failed"
        );
        self.finish_reopen();
        self.devices = devices;
        self.stream_open = false;
        self.rate = closed_rate;
        self.shadow = state;
        self.rate_fallback = None;
        self.buffer_fallback = None;
        self.pending.clear();
        self.delivered.clear();
        self.spare_sent.clear();
        self.pushed = self.handle.processed_messages();
        self.last_transport_pushed = self.pushed;
        self.events.push(match error {
            OpenError::NoDevice => SessionEvent::NoOutputDevice,
            OpenError::Unusable { name } => SessionEvent::OutputUnusable { name },
        });
        self.settle();
    }

    /// 開き直しがすべて終わったら、リサンプラーを渡し、開き直しの最中に受けた操作を処理し、サンプルレートの
    /// 状況を見直す。
    fn settle(&mut self) {
        if self.reopen_in_flight > 0 {
            return;
        }
        self.sync_resamplers(ResamplerPolicy::Build);
        for op in std::mem::take(&mut self.held) {
            if let HeldOp::Play(_) = op
                && !self.stream_open
            {
                // 開き直しに失敗した後の「再生」は、開き直しを重ねて要求しない
                continue;
            }
            self.operate(op);
        }
        self.reevaluate_rate();
    }

    fn process_outcomes(&mut self) {
        while let Ok(outcome) = self.outcomes.try_recv() {
            self.apply_outcome(outcome);
        }
    }

    fn process_writer_results(&mut self) {
        while let Some(result) = self.writer.try_recv_result() {
            let (kind, result) = result;
            match result {
                // 成功した書き込みは、依頼の種類によらず、書けなかった知らせをすべて消す
                Ok(()) => {
                    self.not_saved = None;
                    self.limit_not_saved = None;
                    self.model_not_saved = false;
                }
                Err(error) => {
                    tracing::warn!(path = %error.dir.display(), "settings not saved");
                    match kind {
                        SettingsWriteKind::Audio => self.not_saved = Some(error.dir),
                        SettingsWriteKind::CacheLimit => self.limit_not_saved = Some(error.dir),
                        SettingsWriteKind::SeparationModel => self.model_not_saved = true,
                    }
                }
            }
        }
    }

    /// デバイスのエラーとコールバックの異常を見て、あればストリームを閉じる。
    ///
    /// 開き直しの最中は何も取り出さない (開き直した新しいストリームが、その結果を処理する前に出したエラーを、
    /// 結果を処理した後で見るため)。 エラーの通知は、通し番号が今のストリームと合うときだけ扱い、
    /// 合わないもの (開き直す前の古いストリームのもの) は捨てる。
    fn check_output_errors(&mut self) {
        if self.reopen_in_flight > 0 {
            return;
        }
        let flagged = self.error_flag.load(Ordering::SeqCst);
        if flagged != 0 {
            // 取り出す間に新しい通知が書かれていれば、消さずに残す
            let _ =
                self.error_flag
                    .compare_exchange(flagged, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
        let mut anomaly = false;
        while self.handle.try_recv_error().is_some() {
            anomaly = true;
        }
        if self.stream_open && (anomaly || (flagged != 0 && flagged == self.stream_serial)) {
            self.fail_output();
        }
    }

    /// 出力デバイスのエラー: 再生を止め、ストリームを閉じて、開いていない状態にする。 再生位置は
    /// エラーを受けた時点の位置に留める。
    fn fail_output(&mut self) {
        tracing::warn!(
            device = %self.device_name,
            rate = self.rate,
            buffer = %buffer_text(self.output_buffer),
            "output stream error"
        );
        self.refresh_shadow();
        self.shadow.playing = false;
        self.stream_open = false;
        self.pending.clear();
        self.delivered.clear();
        self.spare_sent.clear();
        self.rate_fallback = None;
        self.buffer_fallback = None;
        self.events.push(SessionEvent::OutputUnusable {
            name: self.device_name.clone(),
        });
        self.send_request(Request::Close, false);
        let resolved = resolve_output(&self.settings, &self.devices, self.cover_rate);
        self.set_frame_rate(closed_rate_of(&resolved));
    }

    /// 毎フレームの処理。 ワーカーの結果、設定の書き込みの結果、デバイスのエラー、送り直し、再生が止まった
    /// ことの検出。 出来事を返す。
    pub(crate) fn poll(&mut self) -> Vec<SessionEvent> {
        self.process_outcomes();
        self.process_writer_results();
        self.check_output_errors();
        self.resend_pending();
        // エンジンが終端や範囲の終点で再生を止めたら、サンプルレートの状況を見直す
        if self.stream_open && self.shadow.playing && self.engine_state_is_current() {
            self.refresh_shadow();
            if !self.shadow.playing {
                self.after_stop();
            }
        }
        std::mem::take(&mut self.events)
    }

    /// ワーカーに出した要求の結果と、設定の書き込みがすべて終わるまで待つ (テスト用)。
    ///
    /// 30 秒待っても終わらなければ、パニックする。
    pub(crate) fn wait_audio_idle(&mut self) {
        loop {
            self.process_outcomes();
            if self.in_flight == 0 {
                break;
            }
            match self.outcomes.recv_timeout(WAIT_LIMIT) {
                Ok(outcome) => self.apply_outcome(outcome),
                Err(error) => panic!("オーディオ出力のワーカーの結果が届かない: {error}"),
            }
        }
        assert!(self.writer.wait_idle(), "設定の書き込みが終わらない");
        self.process_writer_results();
    }
}

impl Drop for Playback {
    /// ワーカーを止めて、開いているストリームを閉じる。
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
