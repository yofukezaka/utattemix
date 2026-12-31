//! ジョブの共通の部品 (f016)。 ジョブの種類ごとの定義 (`JobDefinition`)、本体に渡す口 (`JobContext`)、ジョブの
//! 一覧と結果の 1 本のチャンネルを持つ `JobHost` を置く。 進捗・キャンセル・panic の捕捉・結果の受け渡しは、
//! ここだけが行う。 読み込み・プロジェクトを開く・再リンクの 3 種の定義は、それぞれ `load_job.rs`・
//! `project_session.rs`・`relink.rs` にある。

use std::any::Any;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};

use vox_io::{Flow, LoadObserver, Stage};

use crate::logging;
use crate::session::{Session, SessionEvent};

/// ステータス表示の行に出す、拡張子を含むファイル名 (パスの最後の要素。 なければパス全体)。
pub(crate) fn file_name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// ジョブの識別子 (アプリの実行中で一意)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

/// ジョブの種類。 ステータス表示の行の文が種類ごとに違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// 音声ファイルの読み込み。 `file_name` は拡張子を含むファイル名。
    Load,
    /// プロジェクトを開く。 `file_name` は開くフォルダの名前。
    OpenProject,
    /// 参照切れのソースの再リンク。 `file_name` は選んだファイルの、拡張子を含むファイル名。
    Relink,
    /// ボーカルの解析。 `file_name` はトラックの名前 (ジョブを始めた時点の名前)。
    Analyze,
    /// カラオケのテンポとキーの判定。 `file_name` はカラオケのトラックの名前 (ジョブを始めた時点の名前)。
    AnalyzeKaraoke,
    /// ピッチマークだけを求める (f046)。 ステータス表示に行を出さず (`Session::jobs` が除く)、失敗はログだけ。
    /// `file_name` は音源のファイル名。
    PitchMarks,
    /// 歌い出しの合う位置の探索 (f135)。 `file_name` はボーカルのトラックの名前 (ジョブを始めた時点の名前)。
    AlignVocal,
    /// WAV の書き出し (f146)。 `file_name` は書き出し先の、拡張子を含むファイル名。 プロジェクトを差し替えても続ける。
    Export,
    /// GPU の調べ (f225)。 ステータス表示に行を出さず、失敗はログだけ。 `file_name` は空。
    ProbeGpu,
    /// 分離のモデルのダウンロード (f225)。 `file_name` はモデルの名前。 プロジェクトを差し替えても続ける。
    DownloadModel,
    /// ボーカルの分離 (f226)。 `file_name` はオリジナル音源のトラックの名前 (ジョブを始めた時点の名前)。
    SeparateVocals,
}

/// ステータス表示の 1 行に出すジョブの状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobStatus {
    pub id: JobId,
    pub kind: JobKind,
    /// 何の名前かは種類ごとに違う (`JobKind` の各種類の説明)。
    pub file_name: String,
    /// 進捗 (0 以上 100 以下の整数。 減らない)。
    pub percent: u8,
}

/// 段階の宣言と、処理済みの割合。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StageProgress {
    /// 段階の重み。
    pub(crate) weight: f64,
    /// 処理済みの割合 (0 以上 1 以下。 減らさない)。
    pub(crate) fraction: f64,
}

/// 本体が返した結果の見立て。 ログと、結果を反映するかどうかを決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JobOutcome {
    /// 完了した。
    Completed,
    /// 失敗した。 文字列はログの `error`。
    Failed(String),
    /// 本体が自分でキャンセルを返した。
    Cancelled,
    /// 完了でも失敗でもなく終わった (結果は反映する)。 文字列はログの `reason`。
    Stopped(String),
}

/// 段階の列から進捗の整数を求める既定の式。 `Σ(重み × 割合) × 100 ÷ Σ重み` の小数部を切り捨てる。 全段階の割合が
/// 1.0 以上のときだけ 100、それ以外は 99 以下。 段階がなければ 0。
pub(crate) fn default_percent(stages: &[StageProgress]) -> u8 {
    if stages.is_empty() {
        return 0;
    }
    if stages.iter().all(|stage| stage.fraction >= 1.0) {
        return 100;
    }
    let total: f64 = stages.iter().map(|stage| stage.weight).sum();
    if total.is_nan() || total <= 0.0 {
        return 0;
    }
    let done: f64 = stages
        .iter()
        .map(|stage| stage.weight * stage.fraction)
        .sum();
    // 浮動小数点の丸めで 100 にならないよう、すべて終わっていなければ 99 で止める
    ((done * 100.0 / total).floor() as u8).min(99)
}

/// ジョブの種類ごとの定義。 結果の型を持ち、結果を UI スレッドで反映する処理までを 1 か所に集める。
pub(crate) trait JobDefinition: Send + Sync + 'static {
    /// 本体が返す結果。
    type Output: Send + 'static;
    fn kind(&self) -> JobKind;
    /// ステータス表示の行の名前 (`JobStatus::file_name`)。
    fn row_name(&self) -> String;
    /// ログの `path`。
    fn log_path(&self) -> &Path;
    /// ワーカースレッドの名前の接頭辞。 名前は `{prefix}-{id}`。
    fn thread_prefix(&self) -> &'static str;
    /// 始めの段階の重み。 本体が `JobContext::add_stages` で足してもよい。
    fn stages(&self) -> Vec<f64>;
    /// 進捗の整数。 既定は `default_percent`。
    fn percent(&self, stages: &[StageProgress]) -> u8 {
        default_percent(stages)
    }
    /// 本体 (ワーカースレッドで動く)。
    fn run(&self, ctx: &JobContext) -> Self::Output;
    /// 本体が panic したときの結果。
    fn on_panic(&self) -> Self::Output;
    /// スレッドを作れなかったときの結果。
    fn on_spawn_failed(&self) -> Self::Output;
    /// 結果の見立て (ログ用)。
    fn outcome(&self, output: &Self::Output) -> JobOutcome;
    /// キャンセルの旗が立っていても、この結果を捨てないか。 真の結果は、旗がないときと同じように扱う。
    /// 取り消せないところまで進んだジョブ (書き出し先を置き換えた後の書き出し) が使う。
    /// アプリの終了 (`cancel_all_and_wait`) では、この口によらず、結果を捨てる。
    fn keeps_result_when_cancelled(&self, _output: &Self::Output) -> bool {
        false
    }
    /// 結果を反映する (UI スレッドで動く)。 `Cancelled` の結果と、旗を立てたジョブの結果
    /// (`keeps_result_when_cancelled` が真のものを除く) には呼ばない。
    fn apply(
        &self,
        id: JobId,
        output: Self::Output,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    );
    /// 旗を立てたジョブの結果を捨てたときに呼ぶ。
    fn discarded(&self, _id: JobId, _session: &mut Session) {}
}

/// 型を消した `JobDefinition`。 結果は `Box<dyn Any + Send>` で受け渡す。
trait ErasedJob: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn kind(&self) -> JobKind;
    fn row_name(&self) -> String;
    fn log_path(&self) -> &Path;
    fn thread_prefix(&self) -> &'static str;
    fn stages(&self) -> Vec<f64>;
    fn percent(&self, stages: &[StageProgress]) -> u8;
    fn spawn_failed_output(&self) -> Box<dyn Any + Send>;
    fn outcome(&self, output: &(dyn Any + Send)) -> JobOutcome;
    fn keeps_result_when_cancelled(&self, output: &(dyn Any + Send)) -> bool;
    fn apply(
        &self,
        id: JobId,
        output: Box<dyn Any + Send>,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    );
    fn discarded(&self, id: JobId, session: &mut Session);
}

impl<D: JobDefinition> ErasedJob for D {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn kind(&self) -> JobKind {
        JobDefinition::kind(self)
    }

    fn row_name(&self) -> String {
        JobDefinition::row_name(self)
    }

    fn log_path(&self) -> &Path {
        JobDefinition::log_path(self)
    }

    fn thread_prefix(&self) -> &'static str {
        JobDefinition::thread_prefix(self)
    }

    fn stages(&self) -> Vec<f64> {
        JobDefinition::stages(self)
    }

    fn percent(&self, stages: &[StageProgress]) -> u8 {
        JobDefinition::percent(self, stages)
    }

    fn spawn_failed_output(&self) -> Box<dyn Any + Send> {
        Box::new(JobDefinition::on_spawn_failed(self))
    }

    fn outcome(&self, output: &(dyn Any + Send)) -> JobOutcome {
        match output.downcast_ref::<D::Output>() {
            Some(output) => JobDefinition::outcome(self, output),
            // 自分が作った結果の型と違うことはない
            None => {
                debug_assert!(false, "結果の型が定義の型と違う");
                JobOutcome::Failed("unexpected job output type".to_string())
            }
        }
    }

    fn keeps_result_when_cancelled(&self, output: &(dyn Any + Send)) -> bool {
        output
            .downcast_ref::<D::Output>()
            .is_some_and(|output| JobDefinition::keeps_result_when_cancelled(self, output))
    }

    fn apply(
        &self,
        id: JobId,
        output: Box<dyn Any + Send>,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        match output.downcast::<D::Output>() {
            Ok(output) => JobDefinition::apply(self, id, *output, session, events),
            // 自分が作った結果の型と違うことはない
            Err(_) => debug_assert!(false, "結果の型が定義の型と違う"),
        }
    }

    fn discarded(&self, id: JobId, session: &mut Session) {
        JobDefinition::discarded(self, id, session);
    }
}

/// ログに書くジョブの種類の名前。
fn kind_name(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Load => "load",
        JobKind::OpenProject => "open_project",
        JobKind::Relink => "relink",
        JobKind::Analyze => "analyze",
        JobKind::AnalyzeKaraoke => "analyze_karaoke",
        JobKind::PitchMarks => "pitch_marks",
        JobKind::AlignVocal => "align_vocal",
        JobKind::Export => "export",
        JobKind::ProbeGpu => "probe_gpu",
        JobKind::DownloadModel => "download_model",
        JobKind::SeparateVocals => "separate_vocals",
    }
}

/// 本体に渡す口。 段階の処理済みの割合の報告、キャンセルの確認、段階の追加を行う。
pub(crate) struct JobContext {
    id: JobId,
    cancel: Arc<AtomicBool>,
    percent: Arc<AtomicU8>,
    stages: Mutex<Vec<StageProgress>>,
    definition: Arc<dyn ErasedJob>,
    /// `ObserverHook` が返した受け手。
    extra: Option<Arc<dyn LoadObserver>>,
    /// ジョブが `.pcm` を作った (一時ファイルをリネームできた) ときに、読み込みの関数が真にする旗。
    cache_grew: Arc<AtomicBool>,
}

impl JobContext {
    pub(crate) fn id(&self) -> JobId {
        self.id
    }

    /// `LoadRequest::pcm_created` に渡す旗。 真なら、ジョブが `.pcm` を作ったので、終わったときに掃除を依頼する。
    pub(crate) fn cache_grew(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cache_grew)
    }

    /// キャンセルが要求されたか。
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// キャンセルの旗。 ジョブが作るスレッドと共有する。
    pub(crate) fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    fn lock_stages(&self) -> std::sync::MutexGuard<'_, Vec<StageProgress>> {
        self.stages.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 段階 `stage` の処理済みの割合を報告する。 割合は 0 以上 1 以下に収め、有限でない値と、ない段階への報告は
    /// 無視する。 段階の割合も進捗の整数も減らさない。 `extra` は呼ばない。
    pub(crate) fn report(&self, stage: usize, fraction: f64) {
        self.report_many(&[(stage, fraction)]);
    }

    /// 複数の段階 `(段階の番号, 処理済みの割合)` を、1 回のロックでまとめて報告し、進捗の整数を 1 回だけ更新する
    /// (途中の組み合わせの整数を出さない)。 各割合の扱いは `report` と同じ。
    pub(crate) fn report_many(&self, updates: &[(usize, f64)]) {
        let mut stages = self.lock_stages();
        for &(stage, fraction) in updates {
            if let Some(progress) = stages.get_mut(stage)
                && fraction.is_finite()
            {
                progress.fraction = progress.fraction.max(fraction.clamp(0.0, 1.0));
            }
        }
        let value = self.definition.percent(&stages);
        self.percent.fetch_max(value, Ordering::SeqCst);
    }

    /// 段階 `stage` の、これまでに届いた処理済みの割合。 ない段階は 0。
    pub(crate) fn fraction_of(&self, stage: usize) -> f64 {
        self.lock_stages()
            .get(stage)
            .map_or(0.0, |progress| progress.fraction)
    }

    /// 段階を足す。 足した最初の段階の番号を返す。
    pub(crate) fn add_stages(&self, weights: &[f64]) -> usize {
        let mut stages = self.lock_stages();
        let first = stages.len();
        stages.extend(weights.iter().map(|&weight| StageProgress {
            weight,
            fraction: 0.0,
        }));
        first
    }

    /// 今の進捗の整数 (テスト用)。
    #[cfg(test)]
    pub(crate) fn percent_now(&self) -> u8 {
        self.percent.load(Ordering::SeqCst)
    }

    /// 進捗の整数を 100 にする (最後の処理が終わった)。
    pub(crate) fn finish(&self) {
        self.percent.store(100, Ordering::SeqCst);
    }

    /// vox-io の `LoadObserver` として使う口。 `Stage::Hash`・`Decode`・`Peaks` を、段階 `base`・`base + 1`・
    /// `base + 2` に写す。 通知のたびに、進捗の整数を更新し、キャンセルの旗を見て、`extra` を呼び、もう一度旗を見る。
    pub(crate) fn observer(&self, base: usize) -> impl LoadObserver + '_ {
        StageObserver { ctx: self, base }
    }
}

struct StageObserver<'a> {
    ctx: &'a JobContext,
    base: usize,
}

impl LoadObserver for StageObserver<'_> {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        let offset = match stage {
            Stage::Hash => 0,
            Stage::Decode => 1,
            Stage::Peaks => 2,
        };
        self.ctx.report(self.base + offset, fraction);
        if self.ctx.is_cancelled() {
            return Flow::Cancel;
        }
        if let Some(extra) = &self.ctx.extra
            && extra.progress(stage, fraction) == Flow::Cancel
        {
            return Flow::Cancel;
        }
        // 差し込んだ受け手が止まっている間に、キャンセルが要求されたかもしれない
        if self.ctx.is_cancelled() {
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

/// ワーカースレッドが、結果を送る知らせ。
pub(crate) struct JobDone {
    pub(crate) id: JobId,
    output: Box<dyn Any + Send>,
}

/// 実行中のジョブ。
pub(crate) struct HostEntry {
    id: JobId,
    definition: Arc<dyn ErasedJob>,
    cancel: Arc<AtomicBool>,
    percent: Arc<AtomicU8>,
    /// `JobContext::cache_grew` と同じ旗。
    cache_grew: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

/// 実行中のジョブの一覧と、結果を受け取る 1 本のチャンネル。 `Session` が 1 つ持つ。
pub(crate) struct JobHost {
    entries: Vec<HostEntry>,
    sender: Sender<JobDone>,
    receiver: Receiver<JobDone>,
    #[cfg(test)]
    fail_next_spawn: bool,
    /// これまでに始めたジョブの種類 (始めた順。 終わったジョブも残る)。
    #[cfg(test)]
    started_kinds: Vec<JobKind>,
}

impl JobHost {
    pub(crate) fn new() -> JobHost {
        let (sender, receiver) = crossbeam_channel::unbounded();
        JobHost {
            entries: Vec::new(),
            sender,
            receiver,
            #[cfg(test)]
            fail_next_spawn: false,
            #[cfg(test)]
            started_kinds: Vec::new(),
        }
    }

    /// ジョブを始める。 「job started」を書き、`make_extra` (`ObserverHook` を呼んで受け手を得る) を呼び、
    /// ワーカースレッドで本体を動かす (この順)。 スレッドを作れなければ、`on_spawn_failed` の結果を届ける
    /// (「panic caught」は書かない)。
    pub(crate) fn start<D: JobDefinition>(
        &mut self,
        id: JobId,
        definition: D,
        make_extra: impl FnOnce() -> Option<Arc<dyn LoadObserver>>,
    ) {
        let definition = Arc::new(definition);
        let erased: Arc<dyn ErasedJob> = definition.clone();
        let name = kind_name(erased.kind());
        #[cfg(test)]
        self.started_kinds.push(erased.kind());
        tracing::info!(
            kind = %name, job = id.0, path = %erased.log_path().display(), "job started"
        );
        let extra = make_extra();
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(AtomicU8::new(0));
        let cache_grew = Arc::new(AtomicBool::new(false));
        let stages = erased
            .stages()
            .into_iter()
            .map(|weight| StageProgress {
                weight,
                fraction: 0.0,
            })
            .collect();
        let ctx = JobContext {
            id,
            cancel: Arc::clone(&cancel),
            percent: Arc::clone(&percent),
            stages: Mutex::new(stages),
            definition: Arc::clone(&erased),
            extra,
            cache_grew: Arc::clone(&cache_grew),
        };
        let sender = self.sender.clone();
        let worker = logging::inherit(move || {
            // ワーカーの panic は、その種類の「panic したときの結果」として届ける (アプリは落とさない)
            let output = std::panic::catch_unwind(AssertUnwindSafe(|| {
                JobDefinition::run(&*definition, &ctx)
            }))
            .unwrap_or_else(|payload| {
                logging::log_panic(name, payload.as_ref());
                JobDefinition::on_panic(&*definition)
            });
            let _ = sender.send(JobDone {
                id,
                output: Box::new(output),
            });
        });
        let builder =
            std::thread::Builder::new().name(format!("{}-{}", erased.thread_prefix(), id.0));
        #[cfg(test)]
        let spawned = if std::mem::take(&mut self.fail_next_spawn) {
            drop(worker);
            Err(std::io::Error::other("スレッドの作成の失敗 (テスト)"))
        } else {
            builder.spawn(worker)
        };
        #[cfg(not(test))]
        let spawned = builder.spawn(worker);
        let handle = match spawned {
            Ok(handle) => Some(handle),
            Err(_) => {
                // スレッドを作れなかったジョブも、結果として `poll` に知らせる
                let _ = self.sender.send(JobDone {
                    id,
                    output: erased.spawn_failed_output(),
                });
                None
            }
        };
        self.entries.push(HostEntry {
            id,
            definition: erased,
            cancel,
            percent,
            cache_grew,
            handle,
        });
    }

    /// 届いた結果を 1 つ受け取る。 待たない。
    pub(crate) fn try_recv(&self) -> Option<JobDone> {
        self.receiver.try_recv().ok()
    }

    /// 結果を受け取ったジョブを一覧から外す。 一覧にないジョブ (捨てたもの) なら `None`。
    pub(crate) fn take(&mut self, id: JobId) -> Option<HostEntry> {
        let position = self.entries.iter().position(|entry| entry.id == id)?;
        Some(self.entries.remove(position))
    }

    /// 実行中のジョブの状態 (始めた順)。
    pub(crate) fn statuses(&self) -> Vec<JobStatus> {
        self.entries
            .iter()
            .map(|entry| JobStatus {
                id: entry.id,
                kind: entry.definition.kind(),
                file_name: entry.definition.row_name(),
                percent: entry.percent.load(Ordering::SeqCst),
            })
            .collect()
    }

    /// 種類 `kind` のジョブをこれまでに始めた回数 (テスト用。 終わったジョブも数える)。
    #[cfg(test)]
    pub(crate) fn started_count(&self, kind: JobKind) -> usize {
        self.started_kinds.iter().filter(|&&k| k == kind).count()
    }

    /// ジョブが 1 つ以上実行中か (終わったジョブも、結果を受け取るまでは実行中に数える)。
    pub(crate) fn has_running(&self) -> bool {
        !self.entries.is_empty()
    }

    /// 種類 `kind` のジョブがあるか。 キャンセルを要求したジョブも、結果を受け取るまでは数える。
    pub(crate) fn has_kind(&self, kind: JobKind) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.definition.kind() == kind)
    }

    /// ジョブ `id` にキャンセルを要求する。
    pub(crate) fn cancel(&self, id: JobId) {
        if let Some(entry) = self.entries.iter().find(|entry| entry.id == id) {
            entry.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// すべてのジョブにキャンセルを要求する (待たない)。
    pub(crate) fn cancel_all(&self) {
        for entry in &self.entries {
            entry.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// 種類が条件に合うジョブにキャンセルを要求する。
    pub(crate) fn cancel_matching(&self, matches: impl Fn(JobKind) -> bool) {
        for entry in &self.entries {
            if matches(entry.definition.kind()) {
                entry.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    /// 定義の型が `D` で、条件に合うジョブにキャンセルを要求する (待たない)。
    pub(crate) fn cancel_of<D: JobDefinition>(&self, matches: impl Fn(&D) -> bool) {
        for entry in &self.entries {
            if entry
                .definition
                .as_any()
                .downcast_ref::<D>()
                .is_some_and(&matches)
            {
                entry.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    /// 型が `D` で、キャンセルを要求していないジョブの識別子 (始めた順。 テスト用)。
    #[cfg(test)]
    pub(crate) fn active_ids_of<D: JobDefinition>(&self) -> Vec<JobId> {
        self.entries
            .iter()
            .filter(|entry| {
                !entry.cancel.load(Ordering::SeqCst) && entry.definition.as_any().is::<D>()
            })
            .map(|entry| entry.id)
            .collect()
    }

    /// 定義の型が `D` の最初のジョブの、識別子、定義、進捗。 キャンセルを要求したジョブも含む。
    pub(crate) fn first_of<D: JobDefinition>(&self) -> Option<(JobId, &D, u8)> {
        self.entries.iter().find_map(|entry| {
            let definition = entry.definition.as_any().downcast_ref::<D>()?;
            Some((entry.id, definition, entry.percent.load(Ordering::SeqCst)))
        })
    }

    /// 定義の型が `D` で、キャンセルを要求していないジョブのうち、`pick` が値を返す最初のもの (始めた順) の
    /// 識別子と、その値。
    pub(crate) fn pick_active_of<D: JobDefinition, T>(
        &self,
        pick: impl Fn(&D) -> Option<T>,
    ) -> Option<(JobId, T)> {
        self.entries
            .iter()
            .filter(|entry| !entry.cancel.load(Ordering::SeqCst))
            .find_map(|entry| {
                let definition = entry.definition.as_any().downcast_ref::<D>()?;
                pick(definition).map(|value| (entry.id, value))
            })
    }

    /// 定義の型が `D` で、条件に合うジョブがあるか。
    pub(crate) fn any_of<D: JobDefinition>(&self, matches: impl Fn(&D) -> bool) -> bool {
        self.entries.iter().any(|entry| {
            entry
                .definition
                .as_any()
                .downcast_ref::<D>()
                .is_some_and(&matches)
        })
    }

    /// 定義の型が `D` で、条件に合い、キャンセルを要求していないジョブがあるか。 キャンセルを要求したジョブは
    /// (結果を受け取るまで一覧に残っていても) 動いているものとして数えない。
    pub(crate) fn any_active_of<D: JobDefinition>(&self, matches: impl Fn(&D) -> bool) -> bool {
        self.entries.iter().any(|entry| {
            !entry.cancel.load(Ordering::SeqCst)
                && entry
                    .definition
                    .as_any()
                    .downcast_ref::<D>()
                    .is_some_and(&matches)
        })
    }

    /// `any_active_of` と同じ条件 (キャンセルを要求したジョブは除く) で、最初に合うジョブの進捗 (0〜100) を返す。
    /// 合うジョブがなければ `None`。 ステータス表示の行 (`statuses`) と同じ値を読む。
    pub(crate) fn active_percent_of<D: JobDefinition>(
        &self,
        matches: impl Fn(&D) -> bool,
    ) -> Option<u8> {
        self.entries
            .iter()
            .find(|entry| {
                !entry.cancel.load(Ordering::SeqCst)
                    && entry
                        .definition
                        .as_any()
                        .downcast_ref::<D>()
                        .is_some_and(&matches)
            })
            .map(|entry| entry.percent.load(Ordering::SeqCst))
    }

    /// すべてのジョブが終わるのを待ち、1 つにつき「job cancelled」を書き、届いていた結果を捨てる。 旗を立てるのは
    /// 呼び出す側が先に行う (`cancel_all`)。
    pub(crate) fn wait_all_and_discard(&mut self) {
        for mut entry in self.entries.drain(..) {
            if let Some(handle) = entry.handle.take() {
                let _ = handle.join();
            }
            // 結果は捨てるので、`poll` は書かない。 キャンセルして捨てたジョブとして、ここで 1 行ずつ書く
            tracing::info!(
                kind = %kind_name(entry.definition.kind()),
                job = entry.id.0,
                path = %entry.definition.log_path().display(),
                "job cancelled"
            );
        }
        while self.receiver.try_recv().is_ok() {}
    }

    /// ジョブ `id` の結果として `output` が届いたことにする (テスト用)。 一覧にないジョブの結果を捨てる経路を試す。
    #[cfg(test)]
    pub(crate) fn send_for_test(&self, id: JobId, output: Box<dyn Any + Send>) {
        let _ = self.sender.send(JobDone { id, output });
    }

    /// 届いて、まだ受け取っていない結果の数 (テスト用)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn delivered_count(&self) -> usize {
        self.receiver.len()
    }

    /// 次の 1 回だけ、スレッドの作成を失敗させる (テスト用)。
    #[cfg(test)]
    pub(crate) fn fail_next_spawn(&mut self) {
        self.fail_next_spawn = true;
    }
}

/// 届いた結果を 1 つ処理する (UI スレッドで動く)。 旗が立っていて、`keeps_result_when_cancelled` が偽の結果なら、
/// 「job cancelled」を書いて `discarded` を呼び、反映しない。 それ以外は `outcome` に従ってログを書き、`Cancelled`
/// 以外は `apply` を呼ぶ。 どの場合も、ジョブが `.pcm` を作っていれば、最後にキャッシュの掃除を依頼する。
pub(crate) fn handle_done(
    done: JobDone,
    mut entry: HostEntry,
    session: &mut Session,
    events: &mut Vec<SessionEvent>,
) {
    if let Some(handle) = entry.handle.take() {
        // 結果を送った後のスレッドは、すぐ終わる
        let _ = handle.join();
    }
    let id = entry.id;
    let kind = kind_name(entry.definition.kind());
    let job = id.0;
    let job_path = entry.definition.log_path().to_path_buf();
    // 結果が持つ `.pcm` の保護 (`PcmMap`) は、掃除を依頼する前に手放す
    let output = done.output;
    if entry.cancel.load(Ordering::SeqCst)
        && !entry.definition.keeps_result_when_cancelled(&*output)
    {
        tracing::info!(kind = %kind, job, path = %job_path.display(), "job cancelled");
        entry.definition.discarded(id, session);
        drop(output);
        request_cleanup_if_grew(&entry, session);
        return;
    }
    let outcome = entry.definition.outcome(&*output);
    match &outcome {
        JobOutcome::Completed => {
            tracing::info!(kind = %kind, job, path = %job_path.display(), "job completed");
        }
        JobOutcome::Failed(error) => {
            tracing::warn!(
                kind = %kind, job, path = %job_path.display(), error = %error, "job failed"
            );
        }
        JobOutcome::Cancelled => {
            tracing::info!(kind = %kind, job, path = %job_path.display(), "job cancelled");
        }
        JobOutcome::Stopped(reason) => {
            tracing::info!(
                kind = %kind, job, path = %job_path.display(), reason = %reason, "job stopped"
            );
        }
    }
    if outcome == JobOutcome::Cancelled {
        drop(output);
    } else {
        entry.definition.apply(id, output, session, events);
    }
    request_cleanup_if_grew(&entry, session);
}

/// ジョブが `.pcm` を作っていれば、キャッシュの掃除を依頼する。
fn request_cleanup_if_grew(entry: &HostEntry, session: &mut Session) {
    if entry.cache_grew.load(Ordering::SeqCst) {
        session.request_cache_cleanup();
    }
}
