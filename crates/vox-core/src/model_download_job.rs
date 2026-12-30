//! 分離のモデルのダウンロードのジョブ (f225)。 通信は応答が止まったままになることがあるので、切り離した補助スレッドで
//! 行い、ジョブのスレッドはキャンセルを見ながら受け取る。

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use vox_io::{FileState, Flow, ModelFiles, ReceiveError};
use vox_model::{SeparationModel, SeparationModelFile};

use crate::job::{
    JobContext, JobDefinition, JobId, JobKind, JobOutcome, StageProgress, default_percent,
};
use crate::logging;
use crate::model_transport::{ModelTransport, TransportError};
use crate::session::{Session, SessionEvent};

/// 一度に受け取る大きさ。
const RECEIVE_CHUNK_BYTES: usize = 64 * 1024;
/// 補助スレッドからの区切りを、書き込みの前にためる数。
const CHANNEL_CAPACITY: usize = 16;
/// 受け取りを待つ間に、キャンセルを見る間隔。
const CANCEL_POLL: Duration = Duration::from_millis(50);

/// ダウンロードの失敗の種類。 画面の文が種類ごとに違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelDownloadFailure {
    Connection,
    NotFound,
    BadResponse,
    Write,
    Corrupted,
}

/// ダウンロードの終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelDownloadResult {
    Completed,
    Failed(ModelDownloadFailure),
    Cancelled,
}

/// 動いているダウンロード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelDownload {
    pub job: JobId,
    pub model: &'static SeparationModel,
    pub percent: u8,
}

pub(crate) fn file_url(model: &SeparationModel, file: &SeparationModelFile) -> String {
    format!(
        "https://{}/resolve/{}/{}",
        model.source, model.revision, file.name
    )
}

/// 補助スレッドが順に送るもの。
enum Received {
    /// 応答の始まり。 中身は名乗った大きさ。
    Response(Option<u64>),
    /// 本文の区切り。 空なら終わり。
    Body(Vec<u8>),
}

type Message = Result<Received, TransportError>;

/// 補助スレッドの本体。 受け手がなくなれば終わる。
fn fetch(transport: &dyn ModelTransport, url: &str, sender: &Sender<Message>) {
    let response = match transport.get(url) {
        Ok(response) => response,
        Err(error) => {
            let _ = sender.send(Err(error));
            return;
        }
    };
    if sender
        .send(Ok(Received::Response(response.content_length)))
        .is_err()
    {
        return;
    }
    let mut body = response.body;
    let mut buffer = vec![0; RECEIVE_CHUNK_BYTES];
    loop {
        let message = match body.read(&mut buffer) {
            Ok(length) => Ok(Received::Body(buffer[..length].to_vec())),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => Err(TransportError::Connection),
        };
        let last = !matches!(&message, Ok(Received::Body(bytes)) if !bytes.is_empty());
        if sender.send(message).is_err() || last {
            return;
        }
    }
}

/// ダウンロードを途中でやめる理由。
enum Stop {
    Cancelled,
    Failed(ModelDownloadFailure),
}

impl From<TransportError> for Stop {
    fn from(error: TransportError) -> Stop {
        Stop::Failed(match error {
            TransportError::Connection => ModelDownloadFailure::Connection,
            TransportError::NotFound => ModelDownloadFailure::NotFound,
            TransportError::BadResponse => ModelDownloadFailure::BadResponse,
        })
    }
}

impl From<ReceiveError> for Stop {
    fn from(error: ReceiveError) -> Stop {
        match error {
            ReceiveError::Cancelled => Stop::Cancelled,
            ReceiveError::Write(error) => {
                tracing::warn!(error = %error, "model file not written");
                Stop::Failed(ModelDownloadFailure::Write)
            }
            ReceiveError::Corrupted => Stop::Failed(ModelDownloadFailure::Corrupted),
        }
    }
}

/// 次の知らせを待つ。 キャンセルされたら、待つのをやめる。
fn next(ctx: &JobContext, receiver: &Receiver<Message>) -> Result<Received, Stop> {
    loop {
        if ctx.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        match receiver.recv_timeout(CANCEL_POLL) {
            Ok(message) => return message.map_err(Stop::from),
            Err(RecvTimeoutError::Timeout) => {}
            // 最後まで送らずに終わるのは、補助スレッドの panic だけ
            Err(RecvTimeoutError::Disconnected) => {
                tracing::warn!("model download fetch thread ended without a result");
                return Err(bad_response());
            }
        }
    }
}

fn bad_response() -> Stop {
    Stop::Failed(ModelDownloadFailure::BadResponse)
}

fn flow(ctx: &JobContext) -> Flow {
    if ctx.is_cancelled() {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// 1 つのモデルのダウンロード。 段階はファイルごとで、重みは大きさ。
pub(crate) struct ModelDownloadJob {
    pub(crate) model: &'static SeparationModel,
    files: ModelFiles,
    dir: PathBuf,
    transport: Arc<dyn ModelTransport>,
}

impl ModelDownloadJob {
    pub(crate) fn new(
        model: &'static SeparationModel,
        files: ModelFiles,
        transport: Arc<dyn ModelTransport>,
    ) -> ModelDownloadJob {
        let dir = files.model_dir(model);
        ModelDownloadJob {
            model,
            files,
            dir,
            transport,
        }
    }

    fn download(&self, ctx: &JobContext) -> Result<(), Stop> {
        self.files.remove_leftovers(self.model);
        for (stage, file) in self.model.files.iter().enumerate() {
            match self.files.check_file(self.model, file, &mut || flow(ctx)) {
                Ok(FileState::Valid) => {}
                Ok(FileState::Cancelled) => return Err(Stop::Cancelled),
                // ないか、違うか、読めないものは、受け取る
                Ok(FileState::Invalid) | Err(_) => self.download_file(ctx, stage, file)?,
            }
            ctx.report(stage, 1.0);
        }
        Ok(())
    }

    fn download_file(
        &self,
        ctx: &JobContext,
        stage: usize,
        file: &'static SeparationModelFile,
    ) -> Result<(), Stop> {
        let (sender, receiver) = bounded(CHANNEL_CAPACITY);
        let transport = Arc::clone(&self.transport);
        let url = file_url(self.model, file);
        // 終わりを待たない。 読み込みが止まったままでも、キャンセルと終了はすぐに戻る
        std::thread::Builder::new()
            .name("model-download-fetch".to_string())
            .spawn(logging::inherit(move || {
                fetch(&*transport, &url, &sender);
            }))
            .map_err(|error| {
                tracing::warn!(error = %error, "model download fetch thread not started");
                bad_response()
            })?;

        let Received::Response(content_length) = next(ctx, &receiver)? else {
            return Err(bad_response());
        };
        let mut incoming = self.files.begin_file(self.model, file)?;
        let mut done = 0;
        loop {
            let Received::Body(bytes) = next(ctx, &receiver)? else {
                return Err(bad_response());
            };
            if bytes.is_empty() {
                break;
            }
            incoming.write(&bytes)?;
            done += bytes.len() as u64;
            ctx.report(stage, done as f64 / file.bytes as f64);
        }
        if content_length.is_some_and(|length| done < length) {
            return Err(TransportError::Connection.into());
        }
        // 大きさと中身の違いは、`finish` が確かめる
        incoming.finish(&mut || flow(ctx))?;
        Ok(())
    }
}

impl JobDefinition for ModelDownloadJob {
    type Output = ModelDownloadResult;

    fn kind(&self) -> JobKind {
        JobKind::DownloadModel
    }

    fn row_name(&self) -> String {
        self.model.display_name.to_string()
    }

    fn log_path(&self) -> &Path {
        &self.dir
    }

    fn thread_prefix(&self) -> &'static str {
        "model-download"
    }

    fn stages(&self) -> Vec<f64> {
        self.model
            .files
            .iter()
            .map(|file| file.bytes as f64)
            .collect()
    }

    fn percent(&self, stages: &[StageProgress]) -> u8 {
        // すべて受け取っても、検証が終わるまでは 99。 100 は `finish`
        default_percent(stages).min(99)
    }

    fn run(&self, ctx: &JobContext) -> ModelDownloadResult {
        match self.download(ctx) {
            Ok(()) => {
                ctx.finish();
                ModelDownloadResult::Completed
            }
            Err(Stop::Cancelled) => ModelDownloadResult::Cancelled,
            Err(Stop::Failed(failure)) => ModelDownloadResult::Failed(failure),
        }
    }

    fn on_panic(&self) -> ModelDownloadResult {
        ModelDownloadResult::Failed(ModelDownloadFailure::BadResponse)
    }

    fn on_spawn_failed(&self) -> ModelDownloadResult {
        ModelDownloadResult::Failed(ModelDownloadFailure::BadResponse)
    }

    fn outcome(&self, output: &ModelDownloadResult) -> JobOutcome {
        match output {
            ModelDownloadResult::Completed => JobOutcome::Completed,
            ModelDownloadResult::Failed(failure) => JobOutcome::Failed(format!("{failure:?}")),
            ModelDownloadResult::Cancelled => JobOutcome::Cancelled,
        }
    }

    fn keeps_result_when_cancelled(&self, output: &ModelDownloadResult) -> bool {
        // 正式な名前にした後は取り消せないので、完了として知らせる
        *output == ModelDownloadResult::Completed
    }

    fn apply(
        &self,
        _id: JobId,
        result: ModelDownloadResult,
        session: &mut Session,
        events: &mut Vec<SessionEvent>,
    ) {
        session.refresh_separation_models();
        events.push(SessionEvent::ModelDownloadFinished {
            model: self.model,
            result,
        });
    }

    fn discarded(&self, _id: JobId, session: &mut Session) {
        session
            .deferred_events
            .push(SessionEvent::ModelDownloadFinished {
                model: self.model,
                result: ModelDownloadResult::Cancelled,
            });
    }
}
