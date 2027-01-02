//! プロジェクトの保存・開く・新規・ドキュメントの差し替え・未保存の変更のテスト
//! (feature doc f006 の `## テスト` の S・U のうち vox-core の部分)。
//! 期待値は feature doc の表の literal。 止められる偽のファイル操作は `test_doubles::project_fs::ScriptFs`。
//! 同期は、チャンネルと条件変数 (`StopHandle`) と、状態の変化を待つ `poll` で取り、時間では待たない。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use proptest::prelude::*;
use serde_json::Value;
use vox_engine::{DeviceInfo, FakeOutput, fake_device};
use vox_io::{
    AudioFormat, DecodeError, DecodeSink, Decoder, FileOps, Flow, LoadObserver, ReadSeek,
    RealFileOps, Stage,
};

use crate::cache_job_tests::NoTouchFs;
use crate::job::StageProgress;
use crate::project_session::open_percent;
use crate::project_test_support::stop_job_hook;
use crate::source_cleanup_tests::wait_cleanups;
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_doubles::stop::{StopHandle, StopSignal};
use crate::test_support::{
    Capture, L1_SAMPLES, TempDir, WAIT_LIMIT, base_note, config, l1_wav, load_and_wait, long_wav,
    panicking_hook, stopping_hook,
};
use crate::{
    Command, FrameCount, JobId, JobKind, Migrations, MissingKind, NoteMatchTarget, ObserverHook,
    PanelVisibility, ProjectOpenFailure, RateChoice, SaveError, Seconds, Session, SessionEvent,
    TrackId, TrackRole, ViewSettings,
};
use vox_model::{
    Document, FrameOffset, GeneratedFrom, NoteId, Phrase, SongAlignmentFound, SongAlignmentRecord,
    SongMap, SongMapPoint, SourceHash, Track, VocalAnalysis,
};
use vox_testkit::{wav_f32, wav_pcm16};

// ---- 治具 ----

#[derive(Default)]
pub(crate) struct RigOptions {
    pub(crate) fs: Option<Arc<dyn FileOps>>,
    pub(crate) decoder: Option<Arc<dyn Decoder>>,
    pub(crate) hook: Option<ObserverHook>,
    pub(crate) migrations: Option<Migrations>,
    pub(crate) devices: Option<Vec<DeviceInfo>>,
    /// 歌ってみたボーカルを自動で解析する (既定は「しない」。 解析を扱わない既存のテストの手順を変えない)。
    pub(crate) auto_analyze: bool,
    /// 解析に使う推定器 (`None` は `Pyin`)。
    pub(crate) analysis_estimator: Option<Arc<dyn vox_analysis::F0Estimator + Send + Sync>>,
    /// カラオケの判定の計算 (`None` は本物の計算)。
    pub(crate) karaoke_analyzer: Option<Arc<dyn crate::KaraokeAnalyzer + Send + Sync>>,
    /// 設定フォルダのファイル操作 (`None` は実ファイル)。
    pub(crate) settings_fs: Option<Arc<dyn crate::settings_store::SettingsFs>>,
}

/// 偽のデバイス 1 台 (`rates` に対応)。
pub(crate) fn device(rates: &[u32]) -> DeviceInfo {
    DeviceInfo {
        sample_rates: rates.to_vec(),
        ..fake_device("Speakers (Test)", true)
    }
}

/// デコードで常に失敗するデコーダー。
pub(crate) struct FailingDecoder;

impl Decoder for FailingDecoder {
    fn decode(
        &self,
        _src: &mut dyn ReadSeek,
        _len: u64,
        _sink: &mut dyn DecodeSink,
    ) -> Result<AudioFormat, DecodeError> {
        Err(DecodeError::Corrupt)
    }
}

/// 偽のデバイスと一時フォルダでセッションを作り、テストが読む・待つ操作をまとめた治具。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
pub(crate) struct Rig {
    pub(crate) session: Session,
    pub(crate) fake: FakeOutput,
    pub(crate) files: usize,
    pub(crate) tmp: TempDir,
}

impl Drop for Rig {
    /// 止めたままの開く操作があっても、セッションを捨てるときにワーカーが戻れるようにする。
    fn drop(&mut self) {
        self.fake.release_opens();
    }
}

impl Rig {
    pub(crate) fn new() -> Rig {
        Rig::with(RigOptions::default())
    }

    pub(crate) fn with(options: RigOptions) -> Rig {
        let tmp = TempDir::new("project");
        let devices = options
            .devices
            .unwrap_or_else(|| vec![device(&[44100, 48000])]);
        let fake = FakeOutput::new(devices);
        let mut session_config = config(tmp.cache_dir());
        session_config.output = Arc::new(fake.clone());
        if let Some(fs) = options.fs {
            session_config.fs = fs;
        }
        if let Some(decoder) = options.decoder {
            session_config.decoder = decoder;
        }
        session_config.observer_hook = options.hook;
        session_config.auto_analyze = options.auto_analyze;
        session_config.analysis_estimator = options.analysis_estimator;
        session_config.karaoke_analyzer = options.karaoke_analyzer;
        if let Some(migrations) = options.migrations {
            session_config.migrations = migrations;
        }
        if let Some(settings_fs) = options.settings_fs {
            session_config.settings_fs = settings_fs;
        }
        let mut rig = Rig {
            session: Session::new(session_config),
            fake,
            files: 0,
            tmp,
        };
        rig.session.wait_audio_idle();
        rig
    }

    pub(crate) fn dir(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    /// 一時フォルダの下に `bytes` の WAV を書いて読み込み、できたトラックの識別子を返す。
    pub(crate) fn add_file(&mut self, name: &str, bytes: &[u8]) -> (PathBuf, TrackId) {
        let path = self.tmp.write(name, bytes);
        let (_, events) = load_and_wait(&mut self.session, TrackRole::CoverVocal, &path);
        let id = events
            .iter()
            .find_map(|event| match event {
                SessionEvent::TrackAdded(id) => Some(*id),
                _ => None,
            })
            .expect("トラックが加わる");
        (path, id)
    }

    /// 48000 Hz、モノラルで `samples` のトラックを加える (ファイル名は連番)。
    pub(crate) fn add_track(&mut self, samples: &[f32]) -> TrackId {
        self.files += 1;
        let name = format!("t{}.wav", self.files);
        self.add_file(&name, &wav_f32(1, 48000, samples)).1
    }

    /// 「P0」: トラックを 1 つ (音量 0.0) 持つドキュメントを最初の版とする編集履歴 (履歴の件数 0) を
    /// `<一時フォルダ>\p0` に保存した直後の状態。 保存先のフォルダ (`p0.voxproj`) を返す。
    pub(crate) fn p0(&mut self) -> PathBuf {
        self.add_track(&[0.25; 4]);
        let document = (**self.session.document()).clone();
        self.session.reset_for_test(document);
        let saved = self.save(&self.dir("p0"));
        assert_eq!(
            saved,
            vec![SessionEvent::ProjectSaved {
                path: self.dir("p0.voxproj")
            }]
        );
        self.dir("p0.voxproj")
    }

    pub(crate) fn save(&mut self, dir: &Path) -> Vec<SessionEvent> {
        self.save_with(dir, false)
    }

    pub(crate) fn save_with(&mut self, dir: &Path, confirm_overwrite: bool) -> Vec<SessionEvent> {
        self.start_save(dir, confirm_overwrite);
        self.wait_save()
    }

    pub(crate) fn start_save(&mut self, dir: &Path, confirm_overwrite: bool) {
        let started = self.session.save_project(
            dir.to_path_buf(),
            ViewSettings::default(),
            self.tmp.path().to_path_buf(),
            confirm_overwrite,
        );
        assert!(started, "保存を始められる");
    }

    /// 保存が終わるまで `poll` を繰り返し、その間の出来事を返す。
    pub(crate) fn wait_save(&mut self) -> Vec<SessionEvent> {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut events = Vec::new();
        while self.session.is_saving() {
            events.extend(self.session.poll());
            assert!(Instant::now() < deadline, "保存が終わらない");
            std::thread::yield_now();
        }
        events.extend(wait_cleanups(&mut self.session));
        events
    }

    /// 音量を変えるコマンドを適用する (トラックの識別子は 1)。
    pub(crate) fn set_volume(&mut self, db: f64) {
        assert!(self.session.apply(Command::SetVolume {
            track: TrackId(1),
            db
        }));
    }

    pub(crate) fn volume(&self) -> f64 {
        self.session.document().tracks()[0].volume_db
    }

    pub(crate) fn track_count(&self) -> usize {
        self.session.document().tracks().len()
    }

    /// 表示設定 `view` を添えて保存する。
    pub(crate) fn save_view(&mut self, dir: &Path, view: ViewSettings) -> Vec<SessionEvent> {
        let started = self.session.save_project(
            dir.to_path_buf(),
            view,
            self.tmp.path().to_path_buf(),
            false,
        );
        assert!(started, "保存を始められる");
        self.wait_save()
    }

    /// 開くジョブを始める。
    pub(crate) fn start_open(&mut self, dir: &Path) -> JobId {
        self.session
            .open_project(dir.to_path_buf())
            .expect("開くジョブを始められる")
    }

    /// 開くジョブ (完了後の差し替えを含む) が終わるまで `poll` を繰り返し、その間の出来事を返す。
    pub(crate) fn wait_open(&mut self) -> Vec<SessionEvent> {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut events = Vec::new();
        while self.session.is_opening() {
            events.extend(self.session.poll());
            assert!(Instant::now() < deadline, "開くジョブが終わらない");
            std::thread::yield_now();
        }
        events.extend(self.session.poll());
        self.session.wait_audio_idle();
        events
    }

    pub(crate) fn open(&mut self, dir: &Path) -> Vec<SessionEvent> {
        self.start_open(dir);
        self.wait_open()
    }

    /// 読み込みのジョブがなくなるまで `poll` を繰り返す (開くジョブは待たない)。
    pub(crate) fn wait_loads(&mut self) -> Vec<SessionEvent> {
        let deadline = Instant::now() + WAIT_LIMIT;
        let mut events = Vec::new();
        while self
            .session
            .jobs()
            .iter()
            .any(|job| job.kind == JobKind::Load)
        {
            events.extend(self.session.poll());
            assert!(Instant::now() < deadline, "読み込みが終わらない");
            std::thread::yield_now();
        }
        events.extend(self.session.poll());
        events
    }

    /// コールバックを `frames` フレーム呼び、(左, 右) を返す。
    pub(crate) fn read(&self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let before = crate::test_support::alloc_violation_count();
        let out = self.fake.callback(frames).expect("ストリームを開いている");
        assert_eq!(
            crate::test_support::alloc_violation_count(),
            before,
            "コールバックが確保・解放した"
        );
        assert_eq!(out.len(), frames * 2);
        (
            out.iter().step_by(2).copied().collect(),
            out.iter().skip(1).step_by(2).copied().collect(),
        )
    }

    /// 「S4 の 1 つ目のプロジェクト」: トラックを 1 つ (音量 0.0) 持つドキュメントを最初の版とする履歴で、
    /// 音量を 1.0、2.0、3.0 と変えて `<一時フォルダ>\s4` に保存する。 保存先のフォルダを返す。
    /// 音源のファイル名は `s4src.wav` (止める偽のファイル操作が見分けるため)。
    pub(crate) fn s4_project(&mut self) -> PathBuf {
        self.add_file("s4src.wav", &wav_f32(1, 48000, &[0.25; 4]));
        let document = (**self.session.document()).clone();
        self.session.reset_for_test(document);
        for db in [1.0, 2.0, 3.0] {
            self.set_volume(db);
        }
        let events = self.save(&self.dir("s4"));
        assert_eq!(events, vec![saved(&self.dir("s4.voxproj"))]);
        self.dir("s4.voxproj")
    }
}

/// `project.json` や `history.bin` の JSON を読み、`edit` で書き換えて書き戻す (`history.bin` は先頭 12 バイトを残す)。
pub(crate) fn rewrite_json(dir: &Path, name: &str, edit: impl FnOnce(&mut Value)) {
    let bytes = std::fs::read(dir.join(name)).unwrap();
    let header_len = if name == "history.bin" { 12 } else { 0 };
    let mut value: Value = serde_json::from_slice(&bytes[header_len..]).unwrap();
    edit(&mut value);
    let mut out = bytes[..header_len].to_vec();
    out.extend_from_slice(&serde_json::to_vec(&value).unwrap());
    std::fs::write(dir.join(name), out).unwrap();
}

/// `events` のうち、プロジェクトに関する出来事だけ。
pub(crate) fn project_events(events: &[SessionEvent]) -> Vec<SessionEvent> {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                SessionEvent::ProjectSaved { .. }
                    | SessionEvent::ProjectSaveFailed { .. }
                    | SessionEvent::ProjectOverwriteConfirmNeeded { .. }
                    | SessionEvent::ProjectOpened { .. }
                    | SessionEvent::ProjectOpenFailed { .. }
                    | SessionEvent::ProjectOpenedWithoutHistory
            )
        })
        .cloned()
        .collect()
}

pub(crate) fn opened(path: &Path) -> SessionEvent {
    SessionEvent::ProjectOpened {
        path: path.to_path_buf(),
        view: ViewSettings::default(),
    }
}

pub(crate) fn open_failed(path: &Path, failure: ProjectOpenFailure) -> SessionEvent {
    SessionEvent::ProjectOpenFailed {
        path: path.to_path_buf(),
        failure,
    }
}

pub(crate) fn read_json(dir: &Path, name: &str) -> Value {
    let bytes = std::fs::read(dir.join(name)).expect("ファイルを読める");
    serde_json::from_slice(&bytes).expect("JSON として読める")
}

pub(crate) fn read_bytes(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).expect("ファイルを読める")
}

/// フォルダの直下のファイル名 (並べ替え済み)。
pub(crate) fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("フォルダを読める")
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

pub(crate) fn saved(path: &Path) -> SessionEvent {
    SessionEvent::ProjectSaved {
        path: path.to_path_buf(),
    }
}

pub(crate) fn save_failed(path: &Path, error: SaveError) -> SessionEvent {
    SessionEvent::ProjectSaveFailed {
        path: path.to_path_buf(),
        error,
    }
}

// ---- T11: 組の開始位置、連動、曲の時間の対応、試した結果の保存 ----

/// 原曲 2 曲 (T1、T3)、別に用意したボーカル (T2)、カラオケ (T4) の 4 本を読み込んだ音源で持つ 2 つの版
/// (開始位置と曲 1 の対応が違う。 後の版は連動がオフ) と、試した結果 (曲 1 は合った、曲 3 の原曲は合わない、
/// 3 つ目はどの版にもない曲)。
pub(crate) fn song_project(rig: &mut Rig) -> (Document, Document, [SongAlignmentRecord; 3]) {
    for (index, name) in ["mix.wav", "vocal.wav", "mix2.wav", "karaoke.wav"]
        .into_iter()
        .enumerate()
    {
        let value = 0.125 * (index + 1) as f32;
        rig.add_file(name, &wav_f32(1, 48000, &[value; 480]));
    }
    let loaded = (**rig.session.document()).clone();
    let sources: Vec<SourceHash> = loaded.tracks().iter().map(|track| track.source).collect();
    let version = |offsets: [i64; 4], follows: bool, shift: f64| {
        let roles = [
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalMix,
            TrackRole::Karaoke,
        ];
        let tracks = loaded
            .tracks()
            .iter()
            .zip(roles)
            .zip(offsets)
            .map(|((track, role), offset)| {
                Arc::new(Track {
                    role,
                    offset: FrameOffset(offset),
                    follows_original: role != TrackRole::OriginalVocal || follows,
                    ..(**track).clone()
                })
            })
            .collect();
        let points = [(0.0, 0.0), (1.0, 1.0 + shift)]
            .map(|(source, mapped)| SongMapPoint {
                source: Seconds(source),
                mapped: Seconds(mapped),
            })
            .to_vec();
        let map = SongMap::new(sources[0], sources[3], points).expect("対応");
        Document::from_parts(tracks, loaded.next_track_id()).with_song_map(map)
    };
    let before = version([10, 20, 30, 40], true, 0.25);
    let after = version([480, 960, -240, 24000], false, 0.5);
    let record = |song, original, found| SongAlignmentRecord {
        song,
        karaoke: sources[3],
        original: Seconds(original),
        found,
    };
    let records = [
        record(
            sources[0],
            -1.25,
            Some(SongAlignmentFound {
                position: Seconds(0.1),
                partial: true,
                tempo_differs: false,
            }),
        ),
        record(sources[2], 0.5, None),
        record(SourceHash([0xee; 32]), 1.0, None),
    ];
    (before, after, records)
}

/// 曲 `records` の結果。
pub(crate) fn song_results(
    session: &Session,
    records: &[SongAlignmentRecord; 3],
) -> [Option<SongAlignmentRecord>; 3] {
    records
        .each_ref()
        .map(|record| session.song_alignment(&record.song).cloned())
}

#[test]
fn t11_song_results_are_saved_for_the_songs_of_the_history_and_do_not_make_it_unsaved() {
    let mut rig = Rig::new();
    let (before, after, records) = song_project(&mut rig);
    rig.session.reset_for_test(before.clone());
    rig.session.push_version_for_test(after.clone());
    let dir = rig.dir("song.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);
    assert!(!rig.session.is_dirty());

    for record in &records {
        rig.session.set_song_alignment(record.clone());
    }
    assert!(
        !rig.session.is_dirty(),
        "結果を入れただけでは未保存にならない"
    );
    let all = records.clone().map(Some);
    assert_eq!(song_results(&rig.session, &records), all);
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);
    let written = read_json(&dir, "project.json");
    assert_eq!(written["song_alignments"].as_array().map(Vec::len), Some(2));

    assert!(rig.session.new_project());
    assert_eq!(song_results(&rig.session, &records), [None, None, None]);

    assert_eq!(project_events(&rig.open(&dir)), vec![opened(&dir)]);
    let stored = [Some(records[0].clone()), Some(records[1].clone()), None];
    assert_eq!(**rig.session.document(), after);
    assert_eq!(song_results(&rig.session, &records), stored);
    assert!(rig.session.undo());
    assert_eq!(**rig.session.document(), before);
    assert_eq!(song_results(&rig.session, &records), stored);
}

// ---- 手の対応の保存 (#502) ----

/// 手の対応の表の行。 (音符, お手本のトラック, 相手)。
pub(crate) type MatchRow = (u64, u64, Vec<u64>);

/// 歌ってみたボーカル (1 つ目のトラック) の手の対応の行。
pub(crate) fn match_rows(session: &Session) -> Vec<MatchRow> {
    let rows = session.document().tracks()[0].note_matches.rows();
    rows.iter()
        .map(|row| {
            let partners = row.partners.iter().map(|id| id.0).collect();
            (row.note.0, row.reference.0, partners)
        })
        .collect()
}

/// `match_by_hand` の版ごとの行。 最初の版は行がなく、相手が 1 つ、2 つ (1 つ目と同じ相手を含む)、0 個
/// (「対応させない」) の行を 1 つずつ足す。
pub(crate) fn hand_match_versions() -> [Vec<MatchRow>; 4] {
    let one = (1, 2, vec![1]);
    let two = (2, 2, vec![1, 2]);
    let unmatched = (3, 2, vec![]);
    [
        vec![],
        vec![one.clone()],
        vec![one.clone(), two.clone()],
        vec![one, two, unmatched],
    ]
}

/// `rig` に歌ってみたボーカルとお手本のボーカル (どちらも解析結果の音符 1〜4) を読み込み、その状態を最初の版にして、
/// 手の対応を 3 回決める (`hand_match_versions`)。
pub(crate) fn match_by_hand(rig: &mut Rig) {
    let (_, own) = rig.add_file("own.wav", &wav_f32(1, 48000, &[0.25; 48000]));
    let path = rig
        .tmp
        .write("reference.wav", &wav_f32(1, 48000, &[0.5; 48000]));
    load_and_wait(&mut rig.session, TrackRole::OriginalVocal, &path);
    rig.session.insert_analysis_frames(f030::frames_of(f030::F));
    let phrases: Vec<Arc<Phrase>> = [[1, 2], [3, 4]]
        .into_iter()
        .map(|ids| {
            let notes = ids
                .into_iter()
                .map(|id| base_note(id, id * 1000, id * 1000 + 500))
                .collect();
            Arc::new(Phrase::new(notes).expect("フレーズ"))
        })
        .collect();
    let mut document = (**rig.session.document()).clone();
    let reference = document.tracks()[1].id;
    for track in [own, reference] {
        let analysis = VocalAnalysis {
            frames: f030::hash_of(f030::F),
            phrases: phrases.clone(),
            next_note_id: NoteId(5),
        };
        document = document
            .with_track_analysis(track, Some(analysis))
            .expect("トラックがある");
    }
    rig.session.reset_for_test(document);
    for (note, partners) in [(1, &[1][..]), (2, &[1, 2]), (3, &[])] {
        let target = if partners.is_empty() {
            NoteMatchTarget::Unmatched
        } else {
            NoteMatchTarget::Partners(partners.iter().copied().map(NoteId).collect())
        };
        assert!(rig.session.apply(Command::SetNoteMatches {
            track: own,
            notes: vec![NoteId(note)],
            target,
        }));
    }
    assert_eq!(match_rows(&rig.session), hand_match_versions()[3]);
}

#[test]
fn t11_hand_matches_are_the_same_after_save_and_open_and_undo() {
    let mut writer = Rig::new();
    match_by_hand(&mut writer);
    let dir = writer.dir("matches.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    let stored = Arc::clone(writer.session.document());

    let mut rig = Rig::new();
    assert_eq!(project_events(&rig.open(&dir)), vec![opened(&dir)]);

    let versions = hand_match_versions();
    assert_eq!(match_rows(&rig.session), versions[3]);
    assert_eq!(*rig.session.document(), stored);
    for expected in versions[..3].iter().rev() {
        assert!(rig.session.undo());
        assert_eq!(&match_rows(&rig.session), expected);
    }
}

#[test]
fn t11_changing_only_the_hand_matches_makes_the_project_unsaved() {
    let mut rig = Rig::new();
    match_by_hand(&mut rig);
    let dir = rig.dir("matches.voxproj");
    assert_eq!(rig.save(&dir), vec![saved(&dir)]);
    assert!(!rig.session.is_dirty());

    let track = TrackId(1);
    for command in [
        Command::SetNoteMatches {
            track,
            notes: vec![NoteId(4)],
            target: NoteMatchTarget::Partners(vec![NoteId(3)]),
        },
        Command::SetNoteMatches {
            track,
            notes: vec![NoteId(1)],
            target: NoteMatchTarget::Unmatched,
        },
        Command::ResetNoteMatches {
            track,
            notes: vec![NoteId(2)],
        },
    ] {
        let label = format!("{command:?}");
        assert!(rig.session.apply(command), "{label}");
        assert!(rig.session.is_dirty(), "{label}");
        assert!(rig.session.undo(), "{label}");
        assert!(!rig.session.is_dirty(), "{label}: undo");
    }
}

// ---- 保存: S1、S10、S5、S44、S24、S39 ----

#[test]
fn s1_save_as_creates_the_voxproj_folder_with_only_the_two_files() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());

    let events = rig.save(&rig.dir("song"));

    assert_eq!(events, vec![saved(&rig.dir("song.voxproj"))]);
    assert_eq!(
        file_names(&rig.dir("song.voxproj")),
        ["history.bin", "project.json"]
    );
    assert_eq!(
        rig.session.project_path(),
        Some(rig.dir("song.voxproj").as_path())
    );
    assert!(!rig.session.is_dirty());
}

#[test]
fn s10_a_name_ending_in_voxproj_is_kept_in_any_letter_case_and_otherwise_gets_the_suffix() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    let other = TempDir::new("project-other");

    rig.save(&rig.dir("song"));
    assert!(rig.dir("song.voxproj").join("project.json").exists());
    rig.save(&rig.dir("song.voxproj"));
    // `song.voxproj.voxproj` は作らない
    assert!(!rig.dir("song.voxproj.voxproj").exists());
    assert!(!file_names(rig.tmp.path()).contains(&"song".to_string()));

    let upper = other.path().join("Song.VOXPROJ");
    let events = rig.save(&upper);
    assert_eq!(events, vec![saved(&upper)]);
    assert!(upper.join("project.json").exists());
    assert_eq!(file_names(other.path()), ["Song.VOXPROJ"]);
}

#[test]
fn s5_history_bin_stores_a_track_that_appears_in_several_versions_once() {
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 4]);
    rig.add_track(&[0.5; 4]);
    let document = (**rig.session.document()).clone();
    rig.session.reset_for_test(document);
    for db in [1.0, 2.0, 3.0] {
        rig.set_volume(db);
    }

    rig.save(&rig.dir("song"));

    let bytes = read_bytes(&rig.dir("song.voxproj"), "history.bin");
    let json: Value = serde_json::from_slice(&bytes[12..]).unwrap();
    assert_eq!(json["tracks"].as_object().unwrap().len(), 5);
    assert_eq!(json["versions"].as_array().unwrap().len(), 4);
    assert_eq!(json["current"], 3);
}

#[test]
fn s44_saving_twice_leaves_only_the_two_files_and_the_latest_content() {
    let mut rig = Rig::new();
    let dir = rig.p0();

    rig.set_volume(2.0);
    rig.save(&dir);
    rig.set_volume(3.0);
    rig.save(&dir);

    assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
    assert_eq!(
        read_json(&dir, "project.json")["document"]["tracks"][0]["volume_db"],
        3.0
    );
}

#[test]
fn s24_sources_path_is_the_absolute_path_of_the_loaded_file() {
    let mut rig = Rig::new();
    let (path, _) = rig.add_file("a.wav", &l1_wav());

    rig.save(&rig.dir("song"));

    let json = read_json(&rig.dir("song.voxproj"), "project.json");
    let written = json["sources"][0]["path"].as_str().unwrap();
    assert_eq!(PathBuf::from(written), path);
    assert!(path.is_absolute());
    let bytes = written.as_bytes();
    assert!(bytes[0].is_ascii_alphabetic(), "{written}");
    assert_eq!(&bytes[1..3], b":\\", "{written}");
}

#[test]
fn s39_a_relative_source_path_is_made_absolute_with_the_base_folder() {
    let tmp_for_base = TempDir::new("project-base");
    std::fs::create_dir_all(tmp_for_base.path().join("sub")).unwrap();
    std::fs::write(tmp_for_base.path().join("sub").join("a.wav"), l1_wav()).unwrap();
    // 相対パスのファイルを、基準のフォルダの下のファイルとして読む偽のファイル操作
    let fs = ScriptFs::with_base(tmp_for_base.path().to_path_buf());
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs),
        ..RigOptions::default()
    });
    load_and_wait(
        &mut rig.session,
        TrackRole::CoverVocal,
        Path::new("sub\\a.wav"),
    );
    assert_eq!(
        rig.session
            .registry()
            .get(&rig.session.document().tracks()[0].source)
            .unwrap()
            .path,
        PathBuf::from("sub\\a.wav")
    );

    assert!(rig.session.save_project(
        rig.dir("song"),
        ViewSettings::default(),
        tmp_for_base.path().to_path_buf(),
        false,
    ));
    rig.wait_save();

    let json = read_json(&rig.dir("song.voxproj"), "project.json");
    assert_eq!(
        PathBuf::from(json["sources"][0]["path"].as_str().unwrap()),
        tmp_for_base.path().join("sub").join("a.wav")
    );
}

// ---- 保存の最中: S23、S34、S36 ----

#[test]
fn s23_a_save_writes_the_version_and_view_at_its_start_and_blocks_other_saves() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let dir = rig.p0();
    rig.set_volume(2.0);
    let saves_before = fs.count(Op::CreateNew, "project.json.tmp");
    let stop = fs.stop(Op::CreateNew, "project.json.tmp");
    let view = ViewSettings {
        pixels_per_second: 123.5,
        ..ViewSettings::default()
    };

    assert!(
        rig.session
            .save_project(dir.clone(), view, rig.tmp.path().to_path_buf(), false)
    );
    stop.wait_arrived();

    // 止まっている間: 保存の最中。 元のドキュメントは編集でき、2 つ目の保存は始まらない
    assert!(rig.session.is_saving());
    assert_eq!(rig.session.saving_path(), Some(dir.as_path()));
    rig.set_volume(4.0);
    assert!(!rig.session.save_project(
        dir.clone(),
        ViewSettings::default(),
        rig.tmp.path().to_path_buf(),
        false
    ));
    // 保存の開始の回数は 1 (2 つ目の保存は書き込みを始めない)
    assert_eq!(
        fs.count(Op::CreateNew, "project.json.tmp"),
        saves_before + 1
    );
    stop.release();
    let events = rig.wait_save();

    assert_eq!(events, vec![saved(&dir)]);
    let json = read_json(&dir, "project.json");
    assert_eq!(json["document"]["tracks"][0]["volume_db"], 2.0);
    assert_eq!(json["view"]["pixels_per_second"], 123.5);
    assert!(!rig.session.is_saving());
    assert_eq!(rig.session.saving_path(), None);
    // 保存の最中の編集は、保存の後は未保存の変更ありになる
    assert!(rig.session.is_dirty());
    assert_eq!(rig.volume(), 4.0);
}

#[test]
fn s34_a_transaction_in_progress_is_not_saved_only_the_last_committed_version() {
    let mut rig = Rig::new();
    let dir = rig.p0();
    rig.set_volume(2.0);
    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(Command::SetVolume {
        track: TrackId(1),
        db: -6.0,
    });

    let events = rig.save(&dir);

    assert_eq!(events, vec![saved(&dir)]);
    let opened = vox_io::project::read_project(&dir, &RealFileOps, &Migrations::default()).unwrap();
    assert_eq!(opened.project.document.tracks()[0].volume_db, 2.0);
    let history = opened.history.expect("編集履歴を読める");
    assert_eq!(history.versions[history.current], opened.project.document);
    // ドラッグは続き、離すと -6.0 の版が積まれて未保存の変更になる
    assert_eq!(rig.volume(), -6.0);
    assert!(rig.session.commit_transaction());
    assert_eq!(rig.volume(), -6.0);
    assert!(rig.session.is_dirty());
}

#[test]
fn s36_save_as_changes_the_project_path_only_after_the_save_succeeds() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.add_file("a.wav", &l1_wav());
    let stop = fs.stop(Op::CreateNew, "project.json.tmp");

    rig.start_save(&rig.dir("song"), false);
    stop.wait_arrived();

    assert_eq!(
        rig.session.saving_path(),
        Some(rig.dir("song.voxproj").as_path())
    );
    assert_eq!(rig.session.project_path(), None);
    assert!(rig.session.is_dirty());
    stop.release();
    rig.wait_save();
    assert_eq!(
        rig.session.project_path(),
        Some(rig.dir("song.voxproj").as_path())
    );
    assert!(!rig.session.is_dirty());
}

// ---- 保存の失敗: S6、S11、S11b、S37、S45、S54 ----

#[test]
fn s6_a_failed_rename_restores_the_previous_files_and_keeps_the_changes_unsaved() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.add_file("a.wav", &l1_wav());
    rig.set_volume(1.0);
    let dir = rig.dir("song.voxproj");
    rig.save(&dir);
    let project_before = read_bytes(&dir, "project.json");
    let history_before = read_bytes(&dir, "history.bin");
    rig.set_volume(2.0);
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    let events = rig.save(&dir);

    assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
    assert_eq!(read_bytes(&dir, "project.json"), project_before);
    assert_eq!(read_bytes(&dir, "history.bin"), history_before);
    assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
    assert!(rig.session.is_dirty());
    assert_eq!(rig.session.project_path(), Some(dir.as_path()));
}

#[test]
fn p11_a_failed_sync_fails_the_save_like_a_failed_write() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.add_file("a.wav", &l1_wav());
    rig.set_volume(1.0);
    let dir = rig.dir("song.voxproj");
    rig.save(&dir);
    let project_before = read_bytes(&dir, "project.json");
    let history_before = read_bytes(&dir, "history.bin");
    rig.set_volume(2.0);
    fs.fail(
        Op::SyncAll,
        "history.bin.tmp",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    let events = rig.save(&dir);

    assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
    assert_eq!(fs.count(Op::SyncAll, "history.bin.tmp"), 2);
    assert_eq!(fs.count(Op::Rename, "history.bin.tmp"), 1);
    assert_eq!(read_bytes(&dir, "project.json"), project_before);
    assert_eq!(read_bytes(&dir, "history.bin"), history_before);
    assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
    assert!(rig.session.is_dirty());
    assert_eq!(rig.session.project_path(), Some(dir.as_path()));
}

#[test]
fn s11_a_non_empty_folder_without_project_json_is_not_saved_into() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    let other = rig.dir("other.voxproj");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("a.txt"), b"x").unwrap();

    let events = rig.save(&other);

    assert_eq!(
        events,
        vec![save_failed(&other, SaveError::NotAProjectFolder)]
    );
    assert_eq!(file_names(&other), ["a.txt"]);
    assert_eq!(rig.session.project_path(), None);
    assert!(rig.session.is_dirty());
}

#[test]
fn s11b_an_existing_empty_folder_is_saved_into() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    let target = rig.dir("new.voxproj");
    std::fs::create_dir_all(&target).unwrap();

    let events = rig.save(&target);

    assert_eq!(events, vec![saved(&target)]);
    assert_eq!(file_names(&target), ["history.bin", "project.json"]);
}

#[test]
fn s37_a_failed_save_as_keeps_the_project_path_and_a_later_save_goes_to_the_old_folder() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    rig.set_volume(2.0);
    fs.fail(
        Op::Rename,
        &format!("other.voxproj{}project.json.tmp", std::path::MAIN_SEPARATOR),
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    let other = rig.dir("other.voxproj");
    let events = rig.save(&rig.dir("other"));

    assert_eq!(events, vec![save_failed(&other, SaveError::WriteFailed)]);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(rig.session.is_dirty());
    // 続けて「プロジェクトを保存」(元のフォルダ) すると、元のフォルダに保存される
    let events = rig.save(&p0);
    assert_eq!(events, vec![saved(&p0)]);
    assert_eq!(
        read_json(&p0, "project.json")["document"]["tracks"][0]["volume_db"],
        2.0
    );
    assert!(!other.join("project.json").exists());
    assert!(!rig.session.is_dirty());
}

#[test]
fn s45_failing_to_remove_a_bak_after_the_swap_still_counts_as_saved() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let dir = rig.p0();
    rig.set_volume(2.0);
    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        1,
    );

    let events = rig.save(&dir);

    assert_eq!(events, vec![saved(&dir)]);
    assert_eq!(
        read_json(&dir, "project.json")["document"]["tracks"][0]["volume_db"],
        2.0
    );
    assert!(!rig.session.is_dirty());
    assert!(file_names(&dir).contains(&"project.json.bak".to_string()));
    // 次の保存の初めに、残った .bak を消す
    rig.set_volume(3.0);
    let events = rig.save(&dir);
    assert_eq!(events, vec![saved(&dir)]);
    assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
}

#[test]
fn s54_failing_to_remove_a_leftover_bak_fails_the_save_and_changes_nothing() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let dir = rig.p0();
    rig.set_volume(2.0);
    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        1,
    );
    rig.save(&dir);
    let project_after_first = read_bytes(&dir, "project.json");
    let history_after_first = read_bytes(&dir, "history.bin");
    rig.set_volume(3.0);
    fs.fail(
        Op::RemoveFile,
        "project.json.bak",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    let events = rig.save(&dir);

    assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
    assert_eq!(read_bytes(&dir, "project.json"), project_after_first);
    assert_eq!(read_bytes(&dir, "history.bin"), history_after_first);
    assert!(
        !file_names(&dir).iter().any(|name| name.ends_with(".tmp")),
        "{:?}",
        file_names(&dir)
    );
    assert!(rig.session.is_dirty());
}

// ---- 上書きの確認 (U18 の vox-core の部分) ----

#[test]
fn u18_saving_as_over_another_project_asks_first_and_writes_nothing() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.set_volume(2.0);
    let song = rig.dir("song.voxproj");
    std::fs::create_dir_all(&song).unwrap();
    std::fs::write(song.join("project.json"), b"{\"other\":true}").unwrap();

    let events = rig.save(&rig.dir("song"));

    assert_eq!(
        events,
        vec![SessionEvent::ProjectOverwriteConfirmNeeded { path: song.clone() }]
    );
    assert_eq!(read_bytes(&song, "project.json"), b"{\"other\":true}");
    assert_eq!(file_names(&song), ["project.json"]);
    assert!(!rig.session.is_saving());
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(rig.session.is_dirty());

    // 「上書きする」: 同じ保存先への保存を、確認なしで始め直す
    let events = rig.save_with(&rig.dir("song"), true);
    assert_eq!(events, vec![saved(&song)]);
    assert_eq!(
        read_json(&song, "project.json")["document"]["tracks"][0]["volume_db"],
        2.0
    );
    assert_eq!(rig.session.project_path(), Some(song.as_path()));
}

#[test]
fn u18_saving_into_the_current_project_or_a_folder_without_project_json_needs_no_confirmation() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.set_volume(3.0);

    // 今のプロジェクトのパス自身 (英字の大文字・小文字を区別せずに比べる)
    let events = rig.save(&rig.dir("P0.VOXPROJ"));
    assert_eq!(events, vec![saved(&rig.dir("P0.VOXPROJ"))]);
    assert_eq!(
        read_json(&p0, "project.json")["document"]["tracks"][0]["volume_db"],
        3.0
    );

    // project.json を持たないフォルダ (まだない・空) は、別のプロジェクトではない
    let events = rig.save(&rig.dir("fresh"));
    assert_eq!(events, vec![saved(&rig.dir("fresh.voxproj"))]);
}

// ---- 未保存の変更: U2、U3、U9 ----

#[test]
fn u2_u3_the_dirty_flag_follows_the_version_identity() {
    let mut rig = Rig::new();
    assert!(!rig.session.is_dirty());
    rig.add_file("a.wav", &l1_wav());
    assert!(rig.session.is_dirty());

    rig.save(&rig.dir("song"));
    assert!(!rig.session.is_dirty());
    rig.set_volume(-3.0);
    assert!(rig.session.is_dirty());
    assert!(rig.session.undo());
    assert!(!rig.session.is_dirty());
    assert!(rig.session.redo());
    assert!(rig.session.is_dirty());
}

#[test]
fn u9_setting_a_value_back_by_a_new_command_is_still_unsaved_but_undo_to_the_saved_version_is_not()
{
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    rig.set_volume(0.5);
    rig.save(&rig.dir("song"));
    let saved_version = rig.session.current_version_id();

    rig.set_volume(3.0);
    rig.set_volume(0.5);

    // 内容は保存時と同じでも、別の版
    assert_eq!(rig.volume(), 0.5);
    assert_ne!(rig.session.current_version_id(), saved_version);
    assert!(rig.session.is_dirty());
    assert!(rig.session.undo());
    assert!(rig.session.undo());
    assert_eq!(rig.session.current_version_id(), saved_version);
    assert!(!rig.session.is_dirty());
}

#[test]
fn version_ids_are_unique_per_pushed_version_and_equal_after_undo_and_redo() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());
    let first = rig.session.current_version_id();

    rig.set_volume(1.0);
    let second = rig.session.current_version_id();
    assert_ne!(first, second);
    assert!(rig.session.undo());
    assert_eq!(rig.session.current_version_id(), first);
    assert!(rig.session.redo());
    assert_eq!(rig.session.current_version_id(), second);
    // Undo の後の新しいコマンドは、Redo で戻れる版とも違う識別子になる
    assert!(rig.session.undo());
    rig.set_volume(1.0);
    assert_ne!(rig.session.current_version_id(), second);
    assert_ne!(rig.session.current_version_id(), first);
}

// ---- 開く: S4、S4b、S9、S12、S13、S19、S20、S21、S32、S33、S53 ----

#[test]
fn s4_after_opening_undo_goes_back_three_versions_and_redo_forward() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::new();

    let events = rig.open(&s4);

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    // 開いた直後は未保存の変更なし
    assert!(!rig.session.is_dirty());
    assert_eq!(rig.volume(), 3.0);
    for expected in [2.0, 1.0, 0.0] {
        assert!(rig.session.undo());
        assert_eq!(rig.volume(), expected);
    }
    assert!(!rig.session.undo());
    assert!(rig.session.redo());
    assert_eq!(rig.volume(), 1.0);
    assert!(rig.session.is_dirty());
}

#[test]
fn s4_a_project_saved_after_an_undo_opens_at_that_version_and_redoes_forward() {
    let mut writer = Rig::new();
    writer.add_file("s4src.wav", &wav_f32(1, 48000, &[0.25; 4]));
    let document = (**writer.session.document()).clone();
    writer.session.reset_for_test(document);
    for db in [1.0, 2.0, 3.0] {
        writer.set_volume(db);
    }
    assert!(writer.session.undo());
    writer.save(&writer.dir("s4b"));
    let mut rig = Rig::new();

    rig.open(&writer.dir("s4b.voxproj"));

    assert_eq!(rig.volume(), 2.0);
    assert!(rig.session.redo());
    assert_eq!(rig.volume(), 3.0);
}

#[test]
fn s4b_a_track_undone_before_saving_is_still_loaded_so_redo_plays_it() {
    let mut writer = Rig::new();
    let (_, id) = writer.add_file("a.wav", &l1_wav());
    assert_eq!(id, TrackId(1));
    assert!(writer.session.undo());
    assert_eq!(writer.track_count(), 0);
    writer.save(&writer.dir("r"));
    let json = read_json(&writer.dir("r.voxproj"), "project.json");
    assert_eq!(json["sources"].as_array().unwrap().len(), 1);
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[44100])]),
        ..RigOptions::default()
    });

    rig.open(&writer.dir("r.voxproj"));
    assert_eq!(rig.track_count(), 0);
    assert!(rig.session.redo());
    rig.session.play();
    rig.session.wait_audio_idle();
    let (left, _) = rig.read(2);

    assert_eq!(rig.track_count(), 1);
    let source = rig.session.document().tracks()[0].source;
    assert_eq!(rig.session.registry().missing(&source), None);
    assert_eq!(left, vec![0.0, 0.5]);
}

#[test]
fn s9_a_folder_that_does_not_exist_is_reported_as_not_found_and_changes_nothing() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let before = rig.session.current_version_id();
    let missing = rig.dir("missing.voxproj");
    assert!(!missing.exists());

    let events = rig.open(&missing);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&missing, ProjectOpenFailure::FolderNotFound)]
    );
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.session.current_version_id(), before);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(rig.session.jobs().is_empty());
}

#[test]
fn s9_a_folder_without_project_json_cannot_be_opened_and_changes_nothing() {
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let before = rig.session.current_version_id();
    let empty = rig.dir("empty.voxproj");
    std::fs::create_dir_all(&empty).unwrap();

    let events = rig.open(&empty);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&empty, ProjectOpenFailure::CannotOpen)]
    );
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.session.current_version_id(), before);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(rig.session.jobs().is_empty());
}

#[test]
fn s12_the_view_settings_come_back_with_the_opened_project() {
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 4]);
    let view = ViewSettings {
        pixels_per_second: 200.0,
        view_start: Seconds(12.5),
        panels: PanelVisibility {
            inspector: false,
            ..PanelVisibility::default()
        },
        track_list_width: 300.0,
        ..ViewSettings::default()
    };
    rig.save_view(&rig.dir("v"), view);
    assert!(rig.session.new_project());

    let events = rig.open(&rig.dir("v.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![SessionEvent::ProjectOpened {
            path: rig.dir("v.voxproj"),
            view
        }]
    );
}

#[test]
fn s13_a_broken_history_bin_opens_the_current_document_without_history() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    std::fs::write(s4.join("history.bin"), b"broken").unwrap();
    let mut rig = Rig::new();

    let events = rig.open(&s4);

    assert_eq!(
        project_events(&events),
        vec![opened(&s4), SessionEvent::ProjectOpenedWithoutHistory]
    );
    assert_eq!(rig.volume(), 3.0);
    assert!(!rig.session.undo());
    assert!(rig.session.opened_without_history());
    assert!(!rig.session.is_dirty());
}

#[test]
fn s19_while_opening_the_old_document_stays_editable_and_replacement_drops_the_edit() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");

    let id = rig.start_open(&s4);
    stop.wait_arrived();

    // 止まっている間: ジョブの行がある。 進捗は (1 + 0) ÷ 2 = 50
    let jobs = rig.session.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, id);
    assert_eq!(jobs[0].kind, JobKind::OpenProject);
    assert_eq!(jobs[0].file_name, "s4.voxproj");
    assert_eq!(jobs[0].percent, 50);
    // 元のドキュメントは編集できる。 新規とプロジェクトを開くは始まらない
    assert!(rig.session.open_project(s4.clone()).is_none());
    assert!(!rig.session.new_project());
    rig.set_volume(5.0);
    assert_eq!(rig.volume(), 5.0);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    stop.release();
    let events = rig.wait_open();

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
    for expected in [2.0, 1.0, 0.0] {
        assert!(rig.session.undo());
        assert_eq!(rig.volume(), expected);
    }
    assert!(!rig.session.undo());
    assert!(rig.session.redo() && rig.session.redo() && rig.session.redo());
    assert!(!rig.session.is_dirty());
    assert!(rig.session.jobs().is_empty());
    assert_eq!(rig.session.project_path(), Some(s4.as_path()));
}

#[test]
fn s20_cancelling_the_open_job_leaves_everything_as_it_was() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    rig.set_volume(5.0);
    let version = rig.session.current_version_id();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");

    let id = rig.start_open(&s4);
    stop.wait_arrived();
    rig.session.cancel_job(id);
    stop.release();
    let events = rig.wait_open();

    assert_eq!(project_events(&events), vec![]);
    assert_eq!(rig.volume(), 5.0);
    assert_eq!(rig.session.current_version_id(), version);
    assert!(rig.session.is_dirty());
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(rig.session.jobs().is_empty());
    assert!(rig.session.undo());
    assert_eq!(rig.volume(), 0.0);
}

#[test]
fn s21_a_newer_schema_version_fails_the_job_and_changes_nothing() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    rewrite_json(&s4, "project.json", |json| {
        json["schema_version"] = 15.into()
    });
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let version = rig.session.current_version_id();

    let events = rig.open(&s4);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&s4, ProjectOpenFailure::NewerVersion)]
    );
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.volume(), 0.0);
    assert_eq!(rig.session.current_version_id(), version);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(!rig.session.is_dirty());
}

#[test]
fn s53_an_io_error_reading_project_json_cannot_be_opened() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.p0();
    let version = rig.session.current_version_id();
    fs.fail(
        Op::OpenRead,
        "project.json",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );

    let events = rig.open(&s4);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&s4, ProjectOpenFailure::CannotOpen)]
    );
    assert_eq!(rig.volume(), 0.0);
    assert_eq!(rig.session.current_version_id(), version);
}

#[test]
fn s33_a_track_whose_source_is_missing_from_the_sources_list_cannot_be_opened() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    rewrite_json(&s4, "project.json", |json| {
        json["sources"] = Value::Array(vec![])
    });
    let mut rig = Rig::new();
    rig.p0();
    let version = rig.session.current_version_id();

    let events = rig.open(&s4);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&s4, ProjectOpenFailure::CannotOpen)]
    );
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.session.current_version_id(), version);
}

#[test]
fn s32_a_folder_name_without_voxproj_is_refused_without_starting_a_job() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let plain = writer.dir("plain");
    std::fs::create_dir_all(&plain).unwrap();
    for name in ["project.json", "history.bin"] {
        std::fs::copy(s4.join(name), plain.join(name)).unwrap();
    }
    let upper = writer.dir("Upper.VOXPROJ");
    std::fs::create_dir_all(&upper).unwrap();
    for name in ["project.json", "history.bin"] {
        std::fs::copy(s4.join(name), upper.join(name)).unwrap();
    }
    let mut rig = Rig::new();
    let p0 = rig.p0();
    let version = rig.session.current_version_id();

    // (a) 名前が .voxproj で終わらない: ジョブを始めない
    assert_eq!(rig.session.open_project(plain.clone()), None);
    assert!(rig.session.jobs().is_empty());
    let events = rig.session.poll();
    assert_eq!(
        project_events(&events),
        vec![open_failed(
            &plain,
            ProjectOpenFailure::NotProjectFolderName
        )]
    );
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.volume(), 0.0);
    assert_eq!(rig.session.current_version_id(), version);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));

    // (b) 大文字・小文字を区別せずに .voxproj で終わるなら開ける
    let events = rig.open(&upper);
    assert_eq!(project_events(&events), vec![opened(&upper)]);
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.volume(), 3.0);
}

// ---- 参照切れ: S14、S16、S22、S49、S52 ----

/// 「S14 のプロジェクト」: `a.wav` (L1) のトラックと、サンプル `[0.25]` が続く別のトラック (48000 Hz、
/// モノラル) を `<一時フォルダ>\m` に保存する。 `(a.wav のパス, a.wav のソースのハッシュ)` を返す。
pub(crate) fn missing_project(writer: &mut Rig) -> (PathBuf, vox_model::SourceHash) {
    let (a_path, a_id) = writer.add_file("a.wav", &l1_wav());
    let hash = writer.session.document().tracks()[usize::try_from(a_id.0 - 1).unwrap()].source;
    writer.add_track(&[0.25]);
    writer.save(&writer.dir("m"));
    (a_path, hash)
}

#[test]
fn s14_a_deleted_source_is_missing_and_plays_silence_while_the_other_track_plays() {
    let mut writer = Rig::new();
    let (a_path, hash) = missing_project(&mut writer);
    std::fs::remove_file(&a_path).unwrap();
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[48000])]),
        ..RigOptions::default()
    });

    let events = rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("m.voxproj"))]
    );
    assert_eq!(rig.track_count(), 2);
    assert_eq!(
        rig.session.registry().missing(&hash),
        Some(&MissingKind::NotFound { path: a_path })
    );
    rig.session.play();
    rig.session.wait_audio_idle();
    let (left, right) = rig.read(1);
    assert_eq!(left, vec![0.25]);
    assert_eq!(right, vec![0.25]);
    // 参照切れのトラックの設定も Undo/Redo も、ほかのトラックと同じくできる
    assert!(rig.session.apply(Command::SetVolume {
        track: TrackId(1),
        db: -6.0
    }));
    assert!(rig.session.undo());
    assert_eq!(rig.session.document().tracks()[0].volume_db, 0.0);
}

#[test]
fn s16_a_source_whose_content_changed_is_missing_with_a_mismatch() {
    let mut writer = Rig::new();
    let (a_path, hash) = missing_project(&mut writer);
    // `b.wav`: `a.wav` の最後のサンプルを 32766 に変えた WAV
    std::fs::write(&a_path, wav_pcm16(1, 44100, &[0, 16384, -32768, 32766])).unwrap();
    let mut rig = Rig::new();

    rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        rig.session.registry().missing(&hash),
        Some(&MissingKind::HashMismatch { path: a_path })
    );
}

#[test]
fn s22_a_read_error_on_one_source_makes_only_that_source_missing() {
    let mut writer = Rig::new();
    let (a_path, hash) = missing_project(&mut writer);
    let fs = ScriptFs::new();
    fs.fail(
        Op::OpenRead,
        "a.wav",
        io::ErrorKind::PermissionDenied,
        u64::MAX,
    );
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs),
        devices: Some(vec![device(&[48000])]),
        ..RigOptions::default()
    });

    let events = rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("m.voxproj"))]
    );
    assert_eq!(
        rig.session.registry().missing(&hash),
        Some(&MissingKind::Unreadable { path: a_path })
    );
    let other = rig.session.document().tracks()[1].source;
    assert_eq!(rig.session.registry().missing(&other), None);
    rig.session.play();
    rig.session.wait_audio_idle();
    let (left, right) = rig.read(1);
    assert_eq!((left, right), (vec![0.25], vec![0.25]));
}

#[test]
fn s49_a_source_that_cannot_be_decoded_is_missing_but_the_project_opens() {
    let mut writer = Rig::new();
    let (a_path, hash) = missing_project(&mut writer);
    let mut rig = Rig::with(RigOptions {
        decoder: Some(Arc::new(FailingDecoder)),
        ..RigOptions::default()
    });

    let events = rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("m.voxproj"))]
    );
    assert_eq!(
        rig.session.registry().missing(&hash),
        Some(&MissingKind::Unreadable { path: a_path })
    );
    assert_eq!(rig.track_count(), 2);
}

#[test]
fn s52_a_relative_source_path_is_missing_without_looking_for_the_file() {
    let mut writer = Rig::new();
    let (_, hash) = missing_project(&mut writer);
    rewrite_json(&writer.dir("m.voxproj"), "project.json", |json| {
        json["sources"][0]["path"] = "a.wav".into();
    });
    let mut rig = Rig::new();

    let events = rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("m.voxproj"))]
    );
    assert_eq!(
        rig.session.registry().missing(&hash),
        Some(&MissingKind::NotFound {
            path: PathBuf::from("a.wav")
        })
    );
}

// ---- 開く途中のキャンセルと警告、参照切れの後の音源 (f195 の R5、R6) ----

/// 波形ピークの作成の途中 (割合が 0 より大きく 1 より小さい通知) で 1 回だけ止まる偽の処理。 短い音源の波形ピークは
/// 割合 0 と 1 だけを通知するので、長い音源でだけ止まる。
struct StopMidPeaks {
    signal: Arc<StopSignal>,
}

impl LoadObserver for StopMidPeaks {
    fn progress(&self, stage: Stage, fraction: f64) -> Flow {
        if stage == Stage::Peaks && fraction > 0.0 && fraction < 1.0 {
            self.signal.fire();
        }
        Flow::Continue
    }
}

fn stop_mid_peaks_hook() -> (ObserverHook, Arc<StopHandle>) {
    let (signal, handle) = StopSignal::new();
    let hook: ObserverHook = Arc::new(move |_id: JobId| {
        Arc::new(StopMidPeaks {
            signal: Arc::clone(&signal),
        }) as Arc<dyn LoadObserver>
    });
    (hook, handle)
}

#[test]
fn cancelling_an_open_during_the_peaks_of_the_second_source_changes_nothing() {
    let mut writer = Rig::new();
    writer.add_file("a.wav", &l1_wav());
    writer.add_file("long.wav", &long_wav());
    writer.save(&writer.dir("two"));
    let (hook, stop) = stop_mid_peaks_hook();
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    rig.set_volume(5.0);
    let version = rig.session.current_version_id();

    let id = rig.start_open(&writer.dir("two.voxproj"));
    stop.wait_arrived();
    // 読み取りと 1 つ目の音源が終わり、2 つ目の音源は波形ピークの半分まで: (1 + 1 + 2.5 / 3) / 3 = 0.944
    assert_eq!(rig.session.jobs()[0].percent, 94);
    rig.session.cancel_job(id);
    stop.release();
    let events = rig.wait_open();

    assert_eq!(project_events(&events), vec![]);
    assert_eq!(rig.session.current_version_id(), version);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert_eq!(rig.volume(), 5.0);
    assert!(rig.session.jobs().is_empty());
}

#[test]
fn a_failed_time_update_is_logged_and_the_project_still_opens() {
    let capture = Capture::start();
    let mut writer = Rig::new();
    let (_, a_hash) = missing_project(&mut writer);
    let t1_hash = writer.session.document().tracks()[1].source;
    let mut rig = Rig::with(RigOptions {
        fs: Some(Arc::new(NoTouchFs)),
        ..RigOptions::default()
    });

    let events = rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("m.voxproj"))]
    );
    assert_eq!(rig.session.missing_source(&a_hash), None);
    assert_eq!(rig.session.missing_source(&t1_hash), None);
    // 音源 1 つに 1 行
    assert_eq!(capture.lines("cache file time not updated").len(), 2);
}

#[test]
fn a_missing_last_source_leaves_the_first_one_registered() {
    let mut writer = Rig::new();
    let (_, a_hash) = missing_project(&mut writer);
    let t1_hash = writer.session.document().tracks()[1].source;
    let t1_path = writer.tmp.path().join("t1.wav");
    std::fs::remove_file(&t1_path).unwrap();
    let mut rig = Rig::new();

    let events = rig.open(&writer.dir("m.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("m.voxproj"))]
    );
    assert_eq!(
        rig.session.missing_source(&t1_hash),
        Some(MissingKind::NotFound { path: t1_path })
    );
    assert_eq!(rig.session.missing_source(&a_hash), None);
    assert_eq!(rig.session.source_samples(&a_hash), Some(&L1_SAMPLES[..]));
}

// ---- 開く最中の割り込み: S27、S29、S31、S40、S41、S46 ----

#[test]
fn s27_replacing_the_document_cancels_running_load_jobs() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    // 2 つ目のジョブ (p0 の読み込みの次の、止める読み込み) だけ、デコードの最初の通知で止める
    let (hook, load_handle) = stop_job_hook(1, Stage::Decode);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    rig.p0();
    let extra = rig.tmp.write("extra.wav", &wav_f32(1, 48000, &[0.5; 4]));
    rig.session.start_load(TrackRole::Karaoke, extra);
    load_handle.wait_arrived();

    let events = rig.open(&s4);
    assert_eq!(project_events(&events), vec![opened(&s4)]);
    load_handle.release();
    let events = rig.wait_loads();

    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SessionEvent::TrackAdded(_)))
    );
    assert_eq!(rig.track_count(), 1);
    assert!(rig.session.jobs().is_empty());
}

#[test]
fn s27_new_project_cancels_running_load_jobs() {
    let (hook, load_handle) = stop_job_hook(1, Stage::Decode);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    rig.p0();
    let extra = rig.tmp.write("extra.wav", &wav_f32(1, 48000, &[0.5; 4]));
    rig.session.start_load(TrackRole::Karaoke, extra);
    load_handle.wait_arrived();

    assert!(rig.session.new_project());
    load_handle.release();
    let events = rig.wait_loads();

    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SessionEvent::TrackAdded(_)))
    );
    assert_eq!(rig.track_count(), 0);
    assert!(rig.session.jobs().is_empty());
}
#[test]
fn s27_a_pending_load_add_and_the_transaction_are_dropped_by_the_replacement() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.p0();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");
    rig.start_open(&s4);
    stop.wait_arrived();
    // ドラッグの最中に、読み込みが完了する (トラックの追加は保留される)
    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(Command::SetVolume {
        track: TrackId(1),
        db: -6.0,
    });
    let extra = rig.tmp.write("extra.wav", &wav_f32(1, 48000, &[0.5; 4]));
    rig.session.start_load(TrackRole::Karaoke, extra);
    rig.wait_loads();
    assert_eq!(rig.track_count(), 1);
    stop.release();

    let events = rig.wait_open();

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert!(!rig.session.in_transaction());
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.volume(), 3.0);
    for _ in 0..3 {
        assert!(rig.session.undo());
    }
    assert!(!rig.session.undo());
}

/// 再生中のドキュメントの差し替えで、再生が止まり、再生位置と再生の開始位置が 0 に戻る。
fn playing_rig(options: RigOptions) -> Rig {
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[44100, 48000])]),
        ..options
    });
    let numbered: Vec<f32> = (0..48000).map(|i| (i + 1) as f32 / 65536.0).collect();
    rig.add_file("p1.wav", &wav_f32(1, 48000, &numbered));
    let document = (**rig.session.document()).clone();
    rig.session.reset_for_test(document);
    rig.save(&rig.dir("p1"));
    rig.session.seek(Seconds(0.5));
    rig.session.play();
    rig.session.wait_audio_idle();
    let (left, _) = rig.read(1024);
    assert_eq!(left.len(), 1024);
    assert!(rig.session.is_playing());
    rig
}

#[test]
fn s29_opening_a_project_stops_playback_and_resets_the_position_and_play_start() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = playing_rig(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop(Op::OpenRead, "s4src.wav");

    rig.start_open(&s4);
    stop.wait_arrived();
    let _ = rig.read(256);
    // 止まっている間は、再生中のまま
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 25280);
    stop.release();
    rig.wait_open();
    // 差し替えで送った操作を、エンジンが取り込む
    let _ = rig.read(64);

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 0);
    rig.session.stop();
    rig.session.wait_audio_idle();
    let _ = rig.read(64);
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn s29_a_new_project_stops_playback_and_resets_the_position() {
    let mut rig = playing_rig(RigOptions::default());

    assert!(rig.session.new_project());
    let _ = rig.read(64);

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 0);
    assert_eq!(rig.track_count(), 0);
    rig.session.stop();
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn s31_replacing_the_document_gives_every_track_a_new_resampler() {
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[44100, 48000])]),
        ..RigOptions::default()
    });
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.session.wait_audio_idle();
    rig.add_file("q.wav", &wav_f32(1, 44100, &vec![0.25; 44100]));
    rig.save(&rig.dir("q"));
    assert!(rig.session.new_project());
    rig.add_file("r.wav", &wav_f32(1, 44100, &vec![0.5; 44100]));
    // エンジンのコールバックが、送ったメッセージを取り込む
    let _ = rig.read(64);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    let before = rig.session.playback().rebuilds_sent();

    rig.open(&rig.dir("q.voxproj"));
    let _ = rig.read(64);

    // 識別子 1 のトラックは同じ識別子のまま別のソースになる。 f004 の RS5 と同じく、使うリサンプラーの
    // 作り直しの受け渡しだけを数える (トランスポートの操作は数えない)
    assert_eq!(rig.session.playback().rebuilds_sent() - before, 1);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

#[test]
fn replacing_the_document_sends_the_transport_reset_as_one_message() {
    let mut rig = playing_rig(RigOptions::default());
    let before = rig.session.playback().queue_counts().0;

    assert!(rig.session.new_project());

    // 停止・再生位置 0・再生の開始位置 0 は、途中の状態を作らない 1 件のメッセージ
    assert_eq!(rig.session.playback().queue_counts().0 - before, 1);
    assert_eq!(rig.session.playback().queue_counts().1, 0);
    // 差し替えの直後の最初のコールバックは、旧ドキュメントの音を出さない (確保の検査も通す)
    let (left, right) = rig.read(64);
    assert_eq!(left, vec![0.0; 64]);
    assert_eq!(right, vec![0.0; 64]);
    assert!(!rig.session.is_playing());
}

#[test]
fn s40_an_open_job_that_finishes_during_a_save_replaces_after_the_save() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    let open_stop = fs.stop(Op::OpenRead, "s4src.wav");
    rig.start_open(&s4);
    open_stop.wait_arrived();
    rig.set_volume(5.0);
    let save_stop = fs.stop(Op::CreateNew, "project.json.tmp");
    rig.start_save(&p0, false);
    save_stop.wait_arrived();

    open_stop.release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while !rig.session.has_pending_replacement() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }

    // 開くジョブが終わっても、保存が終わるまでは差し替えない
    assert_eq!(rig.volume(), 5.0);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    save_stop.release();
    let events = rig.wait_save();
    rig.wait_open();

    assert_eq!(project_events(&events), vec![saved(&p0), opened(&s4)]);
    assert_eq!(
        read_json(&p0, "project.json")["document"]["tracks"][0]["volume_db"],
        5.0
    );
    assert_eq!(rig.volume(), 3.0);
    assert_eq!(rig.session.project_path(), Some(s4.as_path()));
    assert!(!rig.session.is_dirty());
}

#[test]
fn s41_a_replacement_that_changes_the_cover_vocal_rate_reopens_the_stream() {
    let mut writer = Rig::new();
    writer.add_file("a.wav", &l1_wav());
    writer.save(&writer.dir("w"));
    let mut rig = Rig::with(RigOptions {
        devices: Some(vec![device(&[44100, 48000])]),
        ..RigOptions::default()
    });
    rig.add_track(&[0.25; 4]);
    rig.session.wait_audio_idle();
    assert_eq!(rig.session.output_rate(), 48000);
    assert_eq!(rig.session.output_open_attempts(), 1);

    rig.open(&writer.dir("w.voxproj"));

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.output_rate(), 44100);
    assert!(!rig.session.is_playing());
}

#[test]
fn hold_replacement_defers_the_replacement_until_released() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::new();
    rig.p0();
    rig.session.hold_replacement(true);
    rig.start_open(&s4);
    let deadline = Instant::now() + WAIT_LIMIT;
    while !rig.session.has_pending_replacement() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }

    // 保留している間は差し替えない。 ジョブの行は消えている
    assert_eq!(rig.volume(), 0.0);
    assert!(rig.session.jobs().is_empty());
    assert!(rig.session.is_opening());
    assert!(!rig.session.new_project());
    rig.session.hold_replacement(false);
    let events = rig.wait_open();

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
}

#[test]
fn discarding_the_pending_replacement_keeps_the_old_document() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.session.hold_replacement(true);
    rig.start_open(&s4);
    let deadline = Instant::now() + WAIT_LIMIT;
    while !rig.session.has_pending_replacement() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }

    rig.session.discard_pending_replacement();
    rig.session.hold_replacement(false);
    let events = rig.session.poll();

    assert_eq!(project_events(&events), vec![]);
    assert_eq!(rig.volume(), 0.0);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(!rig.session.is_opening());
}

// ---- その場で切り替える: can_replace_now、replace_now、edit_state ----

/// 「P0」を開いていて差し替えを保留し、「S4 の 1 つ目のプロジェクト」を読み終えて待っている場面。
fn p0_with_s4_waiting(fs: Arc<ScriptFs>) -> (Rig, Rig, PathBuf) {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs),
        ..RigOptions::default()
    });
    rig.p0();
    rig.session.hold_replacement(true);
    assert!(
        !rig.session.can_replace_now(),
        "開く前は切り替えるものがない"
    );
    rig.start_open(&s4);
    let deadline = Instant::now() + WAIT_LIMIT;
    while !rig.session.has_pending_replacement() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }
    (writer, rig, s4)
}

#[test]
fn replace_now_replaces_a_held_document() {
    let (_writer, mut rig, s4) = p0_with_s4_waiting(ScriptFs::new());
    assert!(rig.session.can_replace_now());

    let events = rig.session.replace_now();

    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
    assert_eq!(rig.session.project_path(), Some(s4.as_path()));
    assert!(!rig.session.can_replace_now());
    assert!(!rig.session.is_opening());
}

#[test]
fn replace_now_does_nothing_while_saving() {
    let fs = ScriptFs::new();
    let (_writer, mut rig, s4) = p0_with_s4_waiting(Arc::clone(&fs));
    let stop = fs.stop(Op::CreateNew, "project.json.tmp");
    // 開いている途中のものと違う場所への保存 (読み直さない)
    rig.start_save(&rig.dir("copy"), false);
    stop.wait_arrived();

    assert!(!rig.session.can_replace_now());
    assert_eq!(rig.session.replace_now(), vec![]);
    assert!(rig.session.has_pending_replacement(), "中身は残す");
    assert_eq!(rig.volume(), 0.0);

    stop.release();
    rig.wait_save();
    assert!(rig.session.can_replace_now());
    let events = rig.session.replace_now();
    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
}

#[test]
fn edit_state_changes_with_an_edit_and_returns_with_undo() {
    let mut rig = Rig::new();
    rig.p0();
    let saved = rig.session.edit_state();

    rig.set_volume(-6.0);
    let edited = rig.session.edit_state();
    assert_ne!(edited, saved);

    assert!(rig.session.undo());
    assert_eq!(rig.session.edit_state(), saved);
    assert!(rig.session.redo());
    assert_eq!(rig.session.edit_state(), edited);
    // 値を手で元の値に戻すと、別の版になる
    rig.set_volume(0.0);
    assert_ne!(rig.session.edit_state(), saved);
}

#[test]
fn edit_state_changes_with_a_relink() {
    let mut rig = Rig::new();
    let bytes = wav_f32(1, 48000, &[0.25; 4]);
    let (path, _) = rig.add_file("relinked.wav", &bytes);
    let dir = rig.dir("relink.voxproj");
    rig.save(&dir);
    std::fs::remove_file(&path).unwrap();
    rig.open(&dir);
    let hash = rig.session.document().tracks()[0].source;
    let before = rig.session.edit_state();
    let version = rig.session.current_version_id();

    let copy = rig.tmp.write("copy.wav", &bytes);
    assert!(rig.session.start_relink(hash, copy).is_some());
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig.session.has_running_jobs() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }

    assert_eq!(rig.session.current_version_id(), version, "版は変わらない");
    assert_ne!(rig.session.edit_state(), before);
}

// ---- 開くのをやめる: abandon_opening ----

#[test]
fn abandon_opening_cancels_the_running_open_job() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    rig.set_volume(5.0);
    let version = rig.session.current_version_id();
    let stop = fs.stop(Op::OpenRead, "s4src.wav");
    rig.start_open(&s4);
    stop.wait_arrived();

    rig.session.abandon_opening();
    stop.release();
    let events = rig.wait_open();

    assert_eq!(events, vec![]);
    assert_eq!(rig.volume(), 5.0);
    assert_eq!(rig.session.current_version_id(), version);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(!rig.session.is_opening());
    // 開くのをやめた後でも、同じプロジェクトを開ける
    let events = rig.open(&s4);
    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
}

#[test]
fn abandon_opening_discards_the_waiting_replacement() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let mut rig = Rig::new();
    let p0 = rig.p0();
    rig.session.hold_replacement(true);
    rig.start_open(&s4);
    let deadline = Instant::now() + WAIT_LIMIT;
    while !rig.session.has_pending_replacement() {
        rig.session.poll();
        assert!(Instant::now() < deadline, "開くジョブが終わらない");
        std::thread::yield_now();
    }

    rig.session.abandon_opening();
    rig.session.hold_replacement(false);
    let events = rig.session.poll();

    assert_eq!(events, vec![]);
    assert_eq!(rig.volume(), 0.0);
    assert_eq!(rig.session.project_path(), Some(p0.as_path()));
    assert!(!rig.session.is_opening());
}

#[test]
fn abandon_opening_ignores_a_failure_of_the_open_job() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    std::fs::write(s4.join("project.json"), b"broken").unwrap();
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    rig.p0();
    let stop = fs.stop(Op::OpenRead, r"s4.voxproj\project.json");
    rig.start_open(&s4);
    stop.wait_arrived();

    rig.session.abandon_opening();
    stop.release();
    let events = rig.wait_open();

    assert_eq!(events, vec![]);
    assert!(!rig.session.is_opening());
}

#[test]
fn abandon_opening_does_nothing_when_nothing_is_opening() {
    let (hook, load_handle) = stop_job_hook(1, Stage::Decode);
    let mut rig = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    rig.p0();
    let extra = rig.tmp.write("extra.wav", &wav_f32(1, 48000, &[0.5; 4]));
    rig.session.start_load(TrackRole::Karaoke, extra);
    load_handle.wait_arrived();

    rig.session.abandon_opening();
    load_handle.release();
    let events = rig.wait_loads();

    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::TrackAdded(_))),
        "読み込みはキャンセルされない: {events:?}"
    );
    assert_eq!(rig.track_count(), 2);
}

#[test]
fn s46_a_save_waits_for_an_open_job_reading_the_same_folder_and_is_read_again() {
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let p0 = rig.p0();
    rig.set_volume(5.0);
    let stop = fs.stop(Op::OpenRead, "history.bin");

    rig.start_open(&p0);
    stop.wait_arrived();
    rig.start_save(&p0, false);
    // 保存のワーカーは、開くジョブの読み取りが終わるまで書き込みを始めない。 書き込みを始めてしまう誤りを見つけるため、
    // 始める時間を上限つきで与える
    let until = Instant::now() + std::time::Duration::from_millis(200);
    while Instant::now() < until {
        rig.session.poll();
        std::thread::yield_now();
    }
    assert_eq!(fs.count(Op::CreateNew, "project.json.tmp"), 1);
    assert!(
        !file_names(&p0)
            .iter()
            .any(|name| name.ends_with(".tmp") || name.ends_with(".bak")),
        "{:?}",
        file_names(&p0)
    );
    stop.release();
    let mut events = rig.wait_save();
    events.extend(rig.wait_open());

    // 開くジョブが読んだ保存前の内容 (音量 0.0) は捨て、保存が終わった後に読み直して差し替える
    assert_eq!(project_events(&events), vec![saved(&p0), opened(&p0)]);
    assert_eq!(rig.volume(), 5.0);
    assert!(!rig.session.is_dirty());
    assert_eq!(file_names(&p0), ["history.bin", "project.json"]);
    // 最後に開くと、保存した音量 5.0 で、編集履歴も読める
    let events = rig.open(&p0);
    assert_eq!(project_events(&events), vec![opened(&p0)]);
    assert_eq!(rig.volume(), 5.0);
    assert!(!rig.session.opened_without_history());
}

// ---- 開くジョブの進捗: S43、S47 ----

#[test]
fn s47_progress_is_one_third_when_only_the_files_are_read_with_two_sources() {
    let mut writer = Rig::new();
    writer.add_file("a.wav", &l1_wav());
    writer.add_file("b.wav", &wav_f32(1, 48000, &[0.25; 4]));
    writer.save(&writer.dir("two"));
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop(Op::OpenRead, "a.wav");

    let id = rig.start_open(&writer.dir("two.voxproj"));
    stop.wait_arrived();

    // (1 + 0 + 0) ÷ 3 × 100 = 33.3…
    assert_eq!(rig.session.jobs()[0].percent, 33);
    stop.release();
    rig.wait_open();
    let _ = id;
}

#[test]
fn s47_progress_is_72_with_one_source_done_and_half_of_the_second_hash() {
    let mut writer = Rig::new();
    writer.add_file("a.wav", &l1_wav());
    // 2 つ目のソースは、ハッシュの読み取りの区切り (256 KiB) を 2 つ持つ大きさ
    writer.add_file("b.wav", &wav_f32(1, 48000, &vec![0.25; 131072]));
    writer.save(&writer.dir("two"));
    let fs = ScriptFs::new();
    let mut rig = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop_read_after("b.wav", 262144);

    rig.start_open(&writer.dir("two.voxproj"));
    stop.wait_arrived();

    // (1 + 1 + 0.5 ÷ 3) ÷ 3 × 100 = 72.2…
    assert_eq!(rig.session.jobs()[0].percent, 72);
    stop.release();
    rig.wait_open();
}

#[test]
fn s47_progress_is_zero_before_the_files_are_read_even_without_sources() {
    let mut rig = Rig::new();
    assert!(rig.session.save_project(
        rig.dir("none"),
        ViewSettings::default(),
        rig.tmp.path().to_path_buf(),
        false
    ));
    rig.wait_save();
    let fs = ScriptFs::new();
    let mut opener = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop(Op::OpenRead, "project.json");

    opener.start_open(&rig.dir("none.voxproj"));
    stop.wait_arrived();

    assert_eq!(opener.session.jobs()[0].percent, 0);
    stop.release();
    opener.wait_open();
}

#[test]
fn s43_the_progress_never_decreases_starts_at_zero_or_more_and_ends_at_100() {
    let mut writer = Rig::new();
    missing_project(&mut writer);
    let mut rig = Rig::new();

    rig.start_open(&writer.dir("m.voxproj"));
    // `poll` しない間、終わったジョブの行は残る。 進捗の整数を、100 になるまで (上限つきで) 記録する
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut seen = Vec::new();
    loop {
        let percent = rig.session.jobs()[0].percent;
        // 値が変わったときだけ記録する (同じ値の繰り返しで列を長くしない)
        if seen.last() != Some(&percent) {
            seen.push(percent);
        }
        if percent == 100 {
            break;
        }
        assert!(Instant::now() < deadline, "進捗が 100 にならない: {seen:?}");
        std::thread::yield_now();
    }

    assert!(seen.windows(2).all(|pair| pair[0] <= pair[1]), "{seen:?}");
    assert_eq!(seen.last(), Some(&100));
    // 100 になるのは最後の処理が終わったときだけ: それより前の値はすべて 99 以下
    assert!(seen[..seen.len() - 1].iter().all(|percent| *percent <= 99));
    rig.wait_open();
    assert_eq!(rig.track_count(), 2);
}
// ---- 編集履歴なしの文の寿命: S18 の vox-core の部分 ----

#[test]
fn s18_the_without_history_flag_clears_on_save_new_and_a_good_open_but_not_on_failure() {
    let mut writer = Rig::new();
    let s4 = writer.s4_project();
    let broken = writer.dir("broken.voxproj");
    std::fs::create_dir_all(&broken).unwrap();
    for name in ["project.json", "history.bin"] {
        std::fs::copy(s4.join(name), broken.join(name)).unwrap();
    }
    std::fs::write(broken.join("history.bin"), b"broken").unwrap();
    let empty = writer.dir("empty.voxproj");
    std::fs::create_dir_all(&empty).unwrap();
    let mut rig = Rig::new();

    // (e) 開くジョブが失敗しても、文は消えない
    rig.open(&broken);
    assert!(rig.session.opened_without_history());
    rig.open(&empty);
    assert!(rig.session.opened_without_history());
    // (a) 保存に成功したら消える
    rig.set_volume(1.0);
    rig.save(&rig.dir("kept"));
    assert!(!rig.session.opened_without_history());
    // (f) 壊れた別のプロジェクトを開くと、消した後に改めて出る
    let events = rig.open(&broken);
    assert_eq!(
        project_events(&events),
        vec![opened(&broken), SessionEvent::ProjectOpenedWithoutHistory]
    );
    assert!(rig.session.opened_without_history());
    // (b) 新規プロジェクトで消える
    assert!(rig.session.new_project());
    assert!(!rig.session.opened_without_history());
    // (c) 履歴が正常な別のプロジェクトを開くと消える
    rig.open(&broken);
    rig.open(&s4);
    assert!(!rig.session.opened_without_history());
}

// ---- 保存して開くと同じ値に戻る: S3 (性質テスト) ----

fn view_strategy() -> impl Strategy<Value = ViewSettings> {
    (
        0.5f64..=65536.0,
        0.0f64..=36000.0,
        120.0f64..=480.0,
        200.0f64..=480.0,
        any::<[bool; 5]>(),
    )
        .prop_map(|(pps, start, list, inspector, panels)| ViewSettings {
            pixels_per_second: pps,
            view_start: Seconds(start),
            panels: PanelVisibility {
                toolbar: panels[0],
                track_list: panels[1],
                inspector: panels[2],
                transport: panels[3],
                status: panels[4],
            },
            track_list_width: list,
            inspector_width: inspector,
        })
}

/// 2 つのドキュメントが、64 bit 浮動小数点数の値もビット単位で等しいか。
fn same_bits(a: &vox_model::Document, b: &vox_model::Document) -> bool {
    a == b
        && a.tracks().iter().zip(b.tracks()).all(|(x, y)| {
            x.volume_db.to_bits() == y.volume_db.to_bits() && x.pan.to_bits() == y.pan.to_bits()
        })
}

/// トラックの数 (0〜4) と、f005 の H3 と同じ生成器 (RemoveTrack、SetName、フェード、SetVisible、開始位置補正を含む)
/// と、テンポ・キー・判定の反映の生成器のコマンド列 (0〜30 個)。 判定の反映の `source` は仮の値で、適用するときに
/// カラオケのソースに差し替える。
fn tracks_and_commands() -> impl Strategy<Value = (u64, Vec<Command>)> {
    (0u64..=4).prop_flat_map(|tracks| {
        let commands = if tracks == 0 {
            Just(Vec::new()).boxed()
        } else {
            let command = prop_oneof![
                2 => crate::history_tests::command_strategy(tracks),
                1 => crate::history_tests::tempo_command_strategy(
                    tracks,
                    vox_model::SourceHash([0; 32]),
                ),
            ];
            proptest::collection::vec(command, 0..=30).boxed()
        };
        (Just(tracks), commands)
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        // 失敗の記録のファイル (proptest-regressions) をリポジトリに作らない
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn s3_saving_and_opening_restores_the_document_history_position_and_view(
        (track_count, commands) in tracks_and_commands(),
        undos in 0usize..=6,
        view in view_strategy(),
    ) {
        let mut writer = Rig::new();
        for n in 0..track_count {
            // 48000 Hz、1000 フレーム (H3 の生成器の値の範囲に合わせる)
            writer.add_track(&vec![0.25 + n as f32 / 8.0; 1000]);
        }
        let mut document = (**writer.session.document()).clone();
        // トラックが 2 つ以上なら、1 つ目をカラオケにする (テンポの起点と判定の反映に使う)
        if track_count >= 2 {
            let mut tracks = document.tracks().to_vec();
            tracks[0] = Arc::new(vox_model::Track {
                role: TrackRole::Karaoke,
                ..(*tracks[0]).clone()
            });
            document = vox_model::Document::from_parts(tracks, document.next_track_id());
        }
        let karaoke_source = document.used_karaoke().map(|track| track.source);
        writer.session.reset_for_test(document);
        for mut command in commands {
            if let (Command::ApplyKaraokeAnalysis { source, .. }, Some(karaoke)) =
                (&mut command, karaoke_source)
            {
                *source = karaoke;
            }
            writer.session.apply(command);
        }
        for _ in 0..undos {
            writer.session.undo();
        }
        let events = writer.save_view(&writer.dir("prop"), view);
        prop_assert_eq!(events, vec![saved(&writer.dir("prop.voxproj"))]);
        let (versions, position) = writer.session.history_parts();

        let mut rig = Rig::new();
        let events = rig.open(&writer.dir("prop.voxproj"));
        let (opened_versions, opened_position) = rig.session.history_parts();

        prop_assert_eq!(
            project_events(&events),
            vec![SessionEvent::ProjectOpened { path: writer.dir("prop.voxproj"), view }]
        );
        prop_assert_eq!(opened_position, position);
        prop_assert_eq!(opened_versions.len(), versions.len());
        for (before, after) in versions.iter().zip(&opened_versions) {
            prop_assert!(same_bits(before, after), "{:?} != {:?}", before, after);
        }
        prop_assert!(same_bits(writer.session.document(), rig.session.document()));
        prop_assert!(!rig.session.is_dirty());
    }
}
// ---- S28d の最後の文: 登録簿の値は project.json ではなくファイルから用意する ----

#[test]
fn s28d_the_registry_values_come_from_the_file_not_from_project_json() {
    let mut writer = Rig::new();
    writer.add_track(&vec![0.25; 48000]);
    writer.save(&writer.dir("reg"));
    let hash = writer.session.document().tracks()[0].source;
    // 開ける範囲の別の値 (8000 Hz、2 チャンネル、1 フレーム) に書き換える
    rewrite_json(&writer.dir("reg.voxproj"), "project.json", |json| {
        json["sources"][0]["sample_rate"] = 8000.into();
        json["sources"][0]["channels"] = 2.into();
        json["sources"][0]["frames"] = 1.into();
    });
    let mut rig = Rig::new();

    let events = rig.open(&writer.dir("reg.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("reg.voxproj"))]
    );
    let source = rig.session.registry().get(&hash).expect("登録している");
    assert_eq!(source.sample_rate, 48000);
    assert_eq!(source.channels, 1);
    assert_eq!(source.frames, FrameCount(48000));
}

// ---- 差し替えで取り除くレンダリングキャッシュのエントリ: f010 の T6、T8、T9、T10 ----

/// `rig` のドキュメントの `index` 番目のトラックが参照するソースのハッシュ。
fn source_of(rig: &Rig, index: usize) -> vox_model::SourceHash {
    rig.session.document().tracks()[index].source
}

#[test]
fn t6_open_drops_sources_only_the_old_document_used() {
    // 保存するプロジェクト: A、B、B (同じ内容の別ファイル) のトラック
    let mut writer = Rig::new();
    writer.add_track(&[0.25; 4]);
    writer.add_track(&[0.5; 4]);
    writer.add_track(&[0.5; 4]);
    let a = source_of(&writer, 0);
    let b = source_of(&writer, 1);
    assert_eq!(source_of(&writer, 2), b);
    assert_ne!(a, b);
    writer.save(&writer.dir("t6"));

    // 開く側: B と C のトラックを持つ
    let mut rig = Rig::new();
    rig.add_track(&[0.5; 4]);
    rig.add_track(&[0.75; 4]);
    let c = source_of(&rig, 1);
    assert_eq!(source_of(&rig, 0), b);
    assert_eq!(
        rig.session.cached_render_sources(),
        std::collections::HashSet::from([b, c])
    );
    let rendered_before = rig.session.render_count();

    let events = rig.open(&writer.dir("t6.voxproj"));

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("t6.voxproj"))]
    );
    // C は取り除かれ、A は加わり、B は残る
    assert_eq!(
        rig.session.cached_render_sources(),
        std::collections::HashSet::from([a, b])
    );
    // 増えたレンダリングは A の分だけ (B は作り直さない)
    assert_eq!(rig.session.render_count(), rendered_before + 1);
}

#[test]
fn t8_new_project_empties_the_render_cache() {
    let mut rig = Rig::new();
    rig.add_track(&[0.25; 4]);
    rig.add_track(&[0.5; 4]);
    let a = source_of(&rig, 0);
    let b = source_of(&rig, 1);
    assert_eq!(
        rig.session.cached_render_sources(),
        std::collections::HashSet::from([a, b])
    );

    assert!(rig.session.new_project());

    assert!(rig.session.cached_render_sources().is_empty());
}

#[test]
fn t9_t10_removing_a_track_keeps_its_source_cached() {
    let mut rig = Rig::new();
    let track_a = rig.add_track(&[0.25; 4]);
    rig.add_track(&[0.5; 4]);
    let a = source_of(&rig, 0);
    let b = source_of(&rig, 1);
    let both = std::collections::HashSet::from([a, b]);

    // どのトラックも A を参照しなくなっても、通常の編集では取り除かない
    assert!(rig.session.apply(Command::RemoveTrack { track: track_a }));
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.session.cached_render_sources(), both);
    let rendered_before = rig.session.render_count();

    // Undo と Redo でも取り除かず、作り直さない
    assert!(rig.session.undo());
    assert_eq!(rig.track_count(), 2);
    assert_eq!(rig.session.cached_render_sources(), both);
    assert!(rig.session.redo());
    assert_eq!(rig.track_count(), 1);
    assert_eq!(rig.session.cached_render_sources(), both);
    assert_eq!(rig.session.render_count(), rendered_before);
}

// ---- スキーマバージョンの正本: P1、P2 (f014) ----

/// 何もしない移行関数。
fn identity_migration(value: Value) -> Value {
    value
}

/// 既定の移行より 1 つ新しい版 (版 15) を持つ移行関数 (`project.json` と `history.bin` に 14 個ずつ。 既定の現在の版は 14)。
pub(crate) fn newer_than_default_migrations() -> Migrations {
    Migrations {
        project: vec![identity_migration; 14],
        history: vec![identity_migration; 14],
    }
}

/// `history.bin` の先頭 12 バイト。
pub(crate) fn history_header(dir: &Path) -> Vec<u8> {
    read_bytes(dir, "history.bin")[..12].to_vec()
}

/// `dir` のプロジェクトを版 `version` のファイルにする (`project.json` の `schema_version` と
/// `history.bin` のヘッダーの版の両方を書き換える)。
fn rewrite_version(dir: &Path, version: u32) {
    rewrite_json(dir, "project.json", |json| {
        json["schema_version"] = version.into()
    });
    let mut bytes = read_bytes(dir, "history.bin");
    bytes[8..12].copy_from_slice(&version.to_le_bytes());
    std::fs::write(dir.join("history.bin"), bytes).unwrap();
}

#[test]
fn p1_the_default_session_saves_schema_version_14_in_both_files() {
    let mut rig = Rig::new();
    rig.add_file("a.wav", &l1_wav());

    let events = rig.save(&rig.dir("song"));

    assert_eq!(events, vec![saved(&rig.dir("song.voxproj"))]);
    let dir = rig.dir("song.voxproj");
    assert_eq!(read_json(&dir, "project.json")["schema_version"], 14);
    assert_eq!(
        history_header(&dir),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 14, 0, 0, 0]
    );
}

#[test]
fn p2_a_session_with_migrations_newer_than_the_default_saves_version_15_and_opens_it_again() {
    let options = || RigOptions {
        migrations: Some(newer_than_default_migrations()),
        ..RigOptions::default()
    };
    let mut writer = Rig::with(options());
    let s4 = writer.s4_project();

    assert_eq!(read_json(&s4, "project.json")["schema_version"], 15);
    assert_eq!(
        history_header(&s4),
        [0x56, 0x4F, 0x58, 0x48, 0x49, 0x53, 0x54, 0x31, 15, 0, 0, 0]
    );
    let mut rig = Rig::with(options());
    let events = rig.open(&s4);
    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
    // 編集履歴ごと開いている (「編集履歴を読み込めなかった」にならない)
    assert!(rig.session.undo());
    assert_eq!(rig.volume(), 2.0);
}

#[test]
fn p2_version_14_is_migrated_and_version_16_is_newer() {
    let options = || RigOptions {
        migrations: Some(newer_than_default_migrations()),
        ..RigOptions::default()
    };
    let mut writer = Rig::with(options());
    let s4 = writer.s4_project();

    rewrite_version(&s4, 14);
    let mut rig = Rig::with(options());
    let events = rig.open(&s4);
    assert_eq!(project_events(&events), vec![opened(&s4)]);
    assert_eq!(rig.volume(), 3.0);
    assert!(rig.session.undo());
    assert_eq!(rig.volume(), 2.0);

    rewrite_version(&s4, 16);
    let mut rig = Rig::with(options());
    let events = rig.open(&s4);
    assert_eq!(
        project_events(&events),
        vec![open_failed(&s4, ProjectOpenFailure::NewerVersion)]
    );
}

// ---- 開くジョブの進捗と panic: 今の挙動の特性のテスト (f016 の J3、J4) ----

/// ソースを 1 つ (`a.wav`、内容は `bytes`) だけ持つプロジェクトを `<一時フォルダ>\one` に保存した治具。
fn one_source_project(bytes: &[u8]) -> Rig {
    let mut writer = Rig::new();
    writer.add_file("a.wav", bytes);
    writer.save(&writer.dir("one"));
    writer
}

/// ジョブを 1 つ始めて止めた直後の、開くジョブの進捗の整数を読み、止めた処理を再開させて開き終える。
fn open_percent_while_stopped(opener: &mut Rig, project: &Path, stop: &StopHandle) -> u8 {
    opener.start_open(project);
    stop.wait_arrived();
    let jobs = opener.session.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].kind, JobKind::OpenProject);
    let percent = jobs[0].percent;
    stop.release();
    opener.wait_open();
    percent
}

#[test]
fn j3_open_progress_with_one_source_is_50_when_only_the_file_is_read() {
    let writer = one_source_project(&l1_wav());
    let fs = ScriptFs::new();
    let mut opener = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop(Op::OpenRead, "a.wav");

    // (1 + 0) ÷ 2 × 100 = 50
    let percent = open_percent_while_stopped(&mut opener, &writer.dir("one.voxproj"), &stop);

    assert_eq!(percent, 50);
}

#[test]
fn j3_open_progress_with_one_source_is_58_when_the_hash_is_half_done() {
    let writer = one_source_project(&wav_f32(1, 48000, &vec![0.25; 131072]));
    let fs = ScriptFs::new();
    let mut opener = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    // ハッシュは 256 KiB ずつ読むため、1 回目の区切りで割合がほぼ 0.5 になる
    let stop = fs.stop_read_after("a.wav", 262144);

    // (1 + 0.5 ÷ 3) ÷ 2 × 100 = 58.3…
    let percent = open_percent_while_stopped(&mut opener, &writer.dir("one.voxproj"), &stop);

    assert_eq!(percent, 58);
}

#[test]
fn j3_open_progress_with_one_source_is_91_when_peaks_are_half_done() {
    let writer = one_source_project(&wav_pcm16(1, 44100, &vec![0i16; 131072]));
    let (hook, handles) = stopping_hook(Stage::Peaks, 0.5);
    let mut opener = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    opener.start_open(&writer.dir("one.voxproj"));
    let stop = handles.lock().unwrap()[0].clone();
    stop.wait_arrived();

    // (1 + (1 + 1 + 0.5) ÷ 3) ÷ 2 × 100 = 91.6…
    let jobs = opener.session.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].percent, 91);
    stop.release();
    opener.wait_open();
}

#[test]
fn j3_open_progress_with_one_source_is_99_at_the_last_notification() {
    let writer = one_source_project(&l1_wav());
    let (hook, handles) = stopping_hook(Stage::Peaks, 1.0);
    let mut opener = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    opener.start_open(&writer.dir("one.voxproj"));
    let stop = handles.lock().unwrap()[0].clone();
    stop.wait_arrived();

    // すべての処理済みの割合が 1 でも、最後の処理が終わるまでは 99 で止まる
    let jobs = opener.session.jobs();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].percent, 99);
    stop.release();
    // 最後の処理が終わると 100 になる (結果を受け取るまで、ジョブの行は残る)
    let deadline = Instant::now() + WAIT_LIMIT;
    while opener.session.jobs()[0].percent != 100 {
        assert!(Instant::now() < deadline, "進捗が 100 にならない");
        std::thread::yield_now();
    }
    opener.wait_open();
    assert!(opener.session.jobs().is_empty());
}

/// ソースを持たないプロジェクトを `<一時フォルダ>\none` に保存した治具。
fn no_source_project() -> Rig {
    let mut writer = Rig::new();
    writer.save(&writer.dir("none"));
    writer
}

#[test]
fn j3_open_progress_with_no_source_is_0_before_the_project_is_read() {
    let writer = no_source_project();
    let fs = ScriptFs::new();
    let mut opener = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop(Op::OpenRead, "project.json");

    let percent = open_percent_while_stopped(&mut opener, &writer.dir("none.voxproj"), &stop);

    assert_eq!(percent, 0);
}

#[test]
fn j3_open_progress_with_no_source_reaches_100_and_the_job_leaves_on_the_result() {
    let writer = no_source_project();
    let fs = ScriptFs::new();
    let mut opener = Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    });
    let stop = fs.stop(Op::OpenRead, "project.json");
    opener.start_open(&writer.dir("none.voxproj"));
    stop.wait_arrived();
    // 読み取りの前は 0
    assert_eq!(opener.session.jobs()[0].percent, 0);
    stop.release();

    // `poll` しない間、終わったジョブの行は残る。 進捗の整数を、100 になるまで (上限つきで) 記録する。
    // ソース 0 個で最後の処理の前が 99 になること (N = 0、F = 1 → 99) は、`open_percent_at_the_literal_points` の
    // literal の点が確かめる。 ここは、0 から始まって 100 に届き、結果を受け取るとジョブがなくなることを確かめる
    let deadline = Instant::now() + WAIT_LIMIT;
    let mut seen = Vec::new();
    loop {
        let percent = opener.session.jobs()[0].percent;
        if seen.last() != Some(&percent) {
            seen.push(percent);
        }
        if percent == 100 {
            break;
        }
        assert!(Instant::now() < deadline, "進捗が 100 にならない: {seen:?}");
        std::thread::yield_now();
    }
    // 100 に届いた (ループを抜けた) ときの値の並びは、減らない
    assert!(seen.windows(2).all(|pair| pair[0] <= pair[1]), "{seen:?}");
    // 結果を受け取ると、行は消え、差し替わる
    let events = opener.wait_open();

    assert_eq!(
        project_events(&events),
        vec![opened(&writer.dir("none.voxproj"))]
    );
    assert!(opener.session.jobs().is_empty());
    assert!(!opener.session.is_opening());
}

#[test]
fn j4_a_panicking_open_reports_cannot_open() {
    let mut writer = Rig::new();
    let project = writer.p0();
    let (hook, armed) = panicking_hook(false);
    let mut opener = Rig::with(RigOptions {
        hook: Some(hook),
        ..RigOptions::default()
    });
    // 開く前のドキュメントにトラックが 1 つある (開くジョブが panic しても変わらない)
    opener.add_track(&[0.5; 4]);
    let before = Arc::clone(opener.session.document());
    armed.store(true, Ordering::SeqCst);

    let events = opener.open(&project);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&project, ProjectOpenFailure::CannotOpen)]
    );
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(Arc::ptr_eq(&before, opener.session.document()));
    assert_eq!(opener.track_count(), 1);
    assert_eq!(opener.session.project_path(), None);
    assert!(opener.session.jobs().is_empty());
    assert!(!opener.session.is_opening());
}

#[test]
fn j4_a_spawn_failure_of_open_reports_cannot_open() {
    let capture = Capture::start();
    let mut writer = Rig::new();
    let project = writer.p0();
    let mut opener = Rig::new();
    opener.add_track(&[0.5; 4]);
    let before = Arc::clone(opener.session.document());
    opener.session.job_host().fail_next_spawn();

    let events = opener.open(&project);

    assert_eq!(
        project_events(&events),
        vec![open_failed(&project, ProjectOpenFailure::CannotOpen)]
    );
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(Arc::ptr_eq(&before, opener.session.document()));
    assert_eq!(opener.track_count(), 1);
    assert_eq!(opener.session.project_path(), None);
    assert!(opener.session.jobs().is_empty());
    assert!(!opener.session.is_opening());
    assert_eq!(capture.lines("panic caught").len(), 0);
    assert_eq!(capture.lines("job failed").len(), 1);
}

// ---- 開くジョブの進捗の式 (f016 の J3) ----

/// 開くジョブの進捗の今の式 (F + Σ((h + d + p) ÷ 3)) ÷ (N + 1) × 100 の小数部を、ごく小さい値 1e-9 を足してから
/// 切り捨て、0〜99 に収める。 本番のコードを使わずに、テストの中に写したもの。
fn old_open_percent(file: f64, sources: &[[f64; 3]]) -> u8 {
    let count = sources.len() as f64;
    let done: f64 = sources
        .iter()
        .map(|fractions| fractions.iter().sum::<f64>() / 3.0)
        .sum();
    let ratio = (file + done) / (count + 1.0);
    ((ratio * 100.0 + 1e-9).floor().clamp(0.0, 99.0)) as u8
}

/// 開くジョブの段階の列: 読み取り (重み 1) と、ソースごとの 3 段階 (重み 1/3)。
fn open_stages(file: f64, sources: &[[f64; 3]]) -> Vec<StageProgress> {
    let mut stages = vec![StageProgress {
        weight: 1.0,
        fraction: file,
    }];
    for fractions in sources {
        for &fraction in fractions {
            stages.push(StageProgress {
                weight: 1.0 / 3.0,
                fraction,
            });
        }
    }
    stages
}

#[test]
fn open_percent_at_the_literal_points() {
    // (F, ソースごとの (ハッシュ, デコード, ピーク), 期待する整数)
    let cases: [(f64, Vec<[f64; 3]>, u8); 8] = [
        // 読み取りの前
        (0.0, vec![], 0),
        // ソース 0 個で読み取りが終わっても、最後の処理が終わるまでは 99 で止まる
        (1.0, vec![], 99),
        // N = 2 で F = 1 だけ: 1 ÷ 3 × 100 = 33.3
        (1.0, vec![[0.0; 3]; 2], 33),
        // N = 2 で F = 1、1 つ目が全部 1、2 つ目のハッシュ 0.5: (1 + 1 + 1/6) ÷ 3 × 100 = 72.2
        (1.0, vec![[1.0; 3], [0.5, 0.0, 0.0]], 72),
        // N = 1 で全部 1 でも 99
        (1.0, vec![[1.0; 3]], 99),
        // N = 1、F = 1、ピーク 0.5: (1 + 2.5 / 3) ÷ 2 × 100 = 91.6
        (1.0, vec![[1.0, 1.0, 0.5]], 91),
        // 1e-9 を足さないと 56 になる点: (1 + 0.42 ÷ 3) ÷ 2 × 100 は 56.99999999999999
        (1.0, vec![[0.0, 0.0, 0.42]], 57),
        // 1e-9 を足さないと 13 になる点: 0.84 ÷ 3 ÷ 2 × 100 は 13.999999999999998
        (0.0, vec![[0.0, 0.0, 0.84]], 14),
    ];
    for (file, sources, expected) in cases {
        let actual = open_percent(&open_stages(file, &sources));
        assert_eq!(actual, expected, "F = {file}, ソース = {sources:?}");
    }
}

#[test]
fn open_percent_matches_the_old_formula() {
    let quarters = [0.0, 0.25, 0.5, 0.75, 1.0];
    let fine: Vec<f64> = (0..=100).map(|step| f64::from(step) / 100.0).collect();
    let coarse = [0.0, 0.25, 0.5, 1.0];
    // ソースごとの 3 つの割合の組み合わせ
    let triples = |values: &[f64]| -> Vec<[f64; 3]> {
        let mut all = Vec::new();
        for &hash in values {
            for &decode in values {
                for &peaks in values {
                    all.push([hash, decode, peaks]);
                }
            }
        }
        all
    };
    let check = |file: f64, sources: &[[f64; 3]]| {
        let actual = open_percent(&open_stages(file, sources));
        let expected = old_open_percent(file, sources);
        assert_eq!(actual, expected, "F = {file}, ソース = {sources:?}");
    };
    for file in [0.0, 1.0] {
        // N = 0
        check(file, &[]);
        // N = 1: 1/100 刻み
        for triple in triples(&fine) {
            check(file, &[triple]);
        }
        // N = 2: 1/4 刻み
        let quarter_triples = triples(&quarters);
        for first in &quarter_triples {
            for second in &quarter_triples {
                check(file, &[*first, *second]);
            }
        }
        // N = 3: 0、1/4、1/2、1 の組み合わせ
        let coarse_triples = triples(&coarse);
        for first in &coarse_triples {
            for second in &coarse_triples {
                for third in &coarse_triples {
                    check(file, &[*first, *second, *third]);
                }
            }
        }
    }
}

// ---- 解析結果のファイル (f030): セッションの保持の場所、保存、開く ----

pub(crate) mod f030 {
    use super::*;
    use crate::test_support::example_analysis;
    use crate::{AnalysisFrames, AnalysisHash, Cents, Document};
    use vox_model::{
        FrameClass, NoteId, OutputSpan, Phrase, SourceFrame, TrackFrame, VocalAnalysis,
    };

    /// 解析結果の違い (サンプルレートと、1 つ目のフレームの F0)。
    pub(crate) type Spec = (u32, f64);

    /// 版 0 が参照する解析結果 F。
    pub(crate) const F: Spec = (48000, 6900.0);
    /// 版 1 が参照する解析結果 G。
    pub(crate) const G: Spec = (48000, 7000.0);
    /// どの版も参照しない解析結果 H。
    pub(crate) const H: Spec = (48000, 7100.0);

    /// 2 フレームのファイルの全バイトを、feature doc の表の順に literal の値から組み立てる。
    pub(crate) fn bytes_of(spec: Spec) -> Vec<u8> {
        let (sample_rate, center) = spec;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"VOXANLS1");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&480u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        for f0 in [center, f64::NAN] {
            bytes.extend_from_slice(&f0.to_le_bytes());
        }
        for drift in [1.5, f64::NAN] {
            bytes.extend_from_slice(&drift.to_le_bytes());
        }
        for probability in [0.9f32, 0.1] {
            bytes.extend_from_slice(&probability.to_le_bytes());
        }
        for loudness in [-20.0f32, -30.0] {
            bytes.extend_from_slice(&loudness.to_le_bytes());
        }
        bytes.extend_from_slice(&[2u8, 1]);
        bytes
    }

    /// `bytes_of(spec)` と同じ値の `AnalysisFrames`。
    pub(crate) fn frames_of(spec: Spec) -> AnalysisFrames {
        let (sample_rate, center) = spec;
        let frames = AnalysisFrames::new(
            sample_rate,
            480,
            1,
            vec![Some(Cents(center)), None],
            vec![Some(Cents(1.5)), None],
            vec![0.9, 0.1],
            vec![-20.0, -30.0],
            vec![FrameClass::Voiced, FrameClass::Unvoiced],
        );
        assert!(frames.is_some(), "正しい列");
        frames.unwrap()
    }

    pub(crate) fn hash_of(spec: Spec) -> AnalysisHash {
        AnalysisHash(*blake3::hash(&bytes_of(spec)).as_bytes())
    }

    /// 解析結果のファイルの名前 (`<64 桁の小文字の 16 進>.bin`)。
    pub(crate) fn name_of(spec: Spec) -> String {
        format!("{}.bin", blake3::hash(&bytes_of(spec)).to_hex())
    }

    /// `spec` の解析結果を参照するドキュメント (`base` のトラック `id` の解析結果を置き換える)。
    pub(crate) fn document_with(base: &Document, id: TrackId, spec: Spec) -> Document {
        let analysis = VocalAnalysis {
            frames: hash_of(spec),
            ..example_analysis()
        };
        let document = base.with_track_analysis(id, Some(analysis));
        assert!(document.is_some(), "トラックがある");
        document.unwrap()
    }

    pub(crate) fn referenced_by_current(rig: &Rig) -> Option<AnalysisHash> {
        rig.session.document().tracks()[0]
            .analysis
            .as_ref()
            .map(|analysis| analysis.frames)
    }

    /// `analysis\` の中のファイル名 (並べ替え済み)。 `analysis\` がなければ空。
    pub(crate) fn analysis_names(dir: &Path) -> Vec<String> {
        let folder = dir.join("analysis");
        if folder.exists() {
            file_names(&folder)
        } else {
            Vec::new()
        }
    }

    pub(crate) fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    /// 1 トラック (48000 Hz、48000 フレーム) のセッション。 `F`・`G` を保持の場所に入れ、版 0 が F、版 1 が G を
    /// 参照する編集履歴にする。 まだ保存しない。
    pub(crate) fn rig_with_f_and_g(options: RigOptions) -> (Rig, TrackId) {
        let mut rig = Rig::with(options);
        let id = load_f_and_g(&mut rig);
        (rig, id)
    }

    /// `rig` に 1 トラック (48000 Hz、48000 フレーム) を加え、`rig_with_f_and_g` と同じ編集履歴にする。
    /// 自動保存を組み込んだ後に呼ぶと、自動保存から見て変更がある状態になる。
    pub(crate) fn load_f_and_g(rig: &mut Rig) -> TrackId {
        let (_, id) = rig.add_file("f030.wav", &wav_f32(1, 48000, &[0.25; 48000]));
        let base = (**rig.session.document()).clone();
        rig.session.insert_analysis_frames(frames_of(F));
        rig.session.insert_analysis_frames(frames_of(G));
        rig.session.reset_for_test(document_with(&base, id, F));
        rig.session
            .push_version_for_test(document_with(&base, id, G));
        id
    }

    /// `rig_with_f_and_g` を `song.voxproj` に保存したもの。
    pub(crate) fn saved_f_and_g() -> (Rig, PathBuf) {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        let dir = rig.dir("song.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        (rig, dir)
    }

    /// 別のセッションで `dir` を開く。
    pub(crate) fn opened_in_new_session(dir: &Path) -> Rig {
        let mut reader = Rig::new();
        let events = reader.open(dir);
        assert!(
            events.contains(&opened(dir)),
            "プロジェクトを開ける: {events:?}"
        );
        reader
    }

    // ---- f119: 開始位置と長さの保存 (P14) ----

    #[test]
    fn p14_set_note_timings_values_are_the_same_after_save_and_open() {
        let (mut rig, id) = rig_with_f_and_g(RigOptions::default());
        let spans = |rig: &Rig| -> Vec<Option<(i64, u64)>> {
            let analysis = rig.session.document().tracks()[0].analysis.as_ref();
            analysis
                .expect("解析結果")
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .map(|note| {
                    note.timing
                        .manual
                        .map(|manual| (manual.start.0, manual.len.0))
                })
                .collect()
        };
        let span = |start, len| OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        };
        // 曲の頭より前の値と、音源 (48000 フレーム) の外の値もそのまま保存する
        assert!(rig.session.apply(Command::SetNoteTimings {
            track: id,
            timings: vec![(NoteId(1), span(-300, 6000)), (NoteId(2), span(90_000, 1))],
        }));
        let written = vec![Some((-300, 6000)), Some((90_000, 1))];
        assert_eq!(spans(&rig), written);
        let dir = rig.dir("timing.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        assert_eq!(read_json(&dir, "project.json")["schema_version"], 14);
        assert_eq!(history_header(&dir)[8..], [14, 0, 0, 0]);
        let reader = opened_in_new_session(&dir);
        assert_eq!(spans(&reader), written);
    }

    // ---- f123: 直した発音位置の保存 (O13) ----

    #[test]
    fn o13_a_moved_note_onset_is_the_same_after_save_and_open() {
        let (mut rig, id) = rig_with_f_and_g(RigOptions::default());
        // 音符 2 (別のフレーズ) の始まりを、音符 1 の終わり (9600) に接する版にする
        let base = (**rig.session.document()).clone();
        let mut analysis = base.tracks()[0].analysis.clone().expect("解析結果");
        let mut second = analysis.phrases[1].notes()[0].clone();
        second.src.start = SourceFrame(9600);
        second.timing.base = OutputSpan {
            start: TrackFrame(9600),
            len: FrameCount(9600),
        };
        second.timing.manual = None;
        analysis.phrases[1] = Arc::new(Phrase::new(vec![second]).expect("フレーズ"));
        let joined = base.with_track_analysis(id, Some(analysis));
        rig.session
            .push_version_for_test(joined.expect("トラックがある"));

        let bounds = |rig: &Rig| -> Vec<(u64, u64, i64, u64, bool)> {
            let analysis = rig.session.document().tracks()[0].analysis.as_ref();
            analysis
                .expect("解析結果")
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .map(|note| {
                    (
                        note.src.start.0,
                        note.src.end.0,
                        note.timing.base.start.0,
                        note.timing.base.len.0,
                        note.boundaries_edited,
                    )
                })
                .collect()
        };
        assert!(rig.session.apply(Command::MoveNoteOnset {
            track: id,
            note: NoteId(2),
            at: SourceFrame(12000),
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        }));
        let moved = vec![
            (4800, 12000, 4800, 7200, true),
            (12000, 19200, 12000, 7200, true),
        ];
        assert_eq!(bounds(&rig), moved);
        let dir = rig.dir("onset.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        let reader = opened_in_new_session(&dir);
        assert_eq!(bounds(&reader), moved);
    }

    // ---- 保持の場所 ----

    #[test]
    fn insert_returns_the_blake3_hash_of_the_file_bytes_and_lookup_finds_it() {
        let mut rig = Rig::new();
        assert!(rig.session.analysis_frames(&hash_of(F)).is_none());

        let hash = rig.session.insert_analysis_frames(frames_of(F));

        assert_eq!(hash, hash_of(F));
        let found = rig.session.analysis_frames(&hash_of(F));
        assert!(found.is_some());
        assert_eq!(*found.unwrap(), frames_of(F));
        // 別の値は別のハッシュで、入れていないものは引けない
        assert!(rig.session.analysis_frames(&hash_of(G)).is_none());
        assert!(
            rig.session
                .analysis_frames(&AnalysisHash([0; 32]))
                .is_none()
        );
    }

    #[test]
    fn inserting_the_same_frames_again_returns_the_same_hash_and_keeps_the_stored_value() {
        let mut rig = Rig::new();
        let first = rig.session.insert_analysis_frames(frames_of(F));
        let stored = rig.session.analysis_frames(&first);
        assert!(stored.is_some());
        let stored = stored.unwrap();

        let second = rig.session.insert_analysis_frames(frames_of(F));

        assert_eq!(first, hash_of(F));
        assert_eq!(second, hash_of(F));
        let after = rig.session.analysis_frames(&second);
        assert!(after.is_some());
        assert!(Arc::ptr_eq(&stored, &after.unwrap()), "加え直さない");
    }

    #[test]
    fn two_different_frames_are_both_found() {
        let mut rig = Rig::new();
        let first = rig.session.insert_analysis_frames(frames_of(F));
        let second = rig.session.insert_analysis_frames(frames_of(G));

        assert_eq!((first, second), (hash_of(F), hash_of(G)));
        assert_eq!(
            rig.session.analysis_frames(&first).as_deref(),
            Some(&frames_of(F))
        );
        assert_eq!(
            rig.session.analysis_frames(&second).as_deref(),
            Some(&frames_of(G))
        );
    }

    #[test]
    fn undo_and_redo_do_not_change_what_can_be_looked_up() {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        assert_eq!(referenced_by_current(&rig), Some(hash_of(G)));

        assert!(rig.session.undo());
        assert_eq!(referenced_by_current(&rig), Some(hash_of(F)));
        assert!(rig.session.analysis_frames(&hash_of(F)).is_some());
        assert!(rig.session.analysis_frames(&hash_of(G)).is_some());

        assert!(rig.session.redo());
        assert_eq!(referenced_by_current(&rig), Some(hash_of(G)));
        assert!(rig.session.analysis_frames(&hash_of(F)).is_some());
        assert!(rig.session.analysis_frames(&hash_of(G)).is_some());
    }

    #[test]
    fn making_a_version_does_not_release_frames_that_no_version_references() {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        // H はどの版も参照しない (f032 が加えてから、参照する版を作る間の状態)
        rig.session.insert_analysis_frames(frames_of(H));
        // Redo の先を捨てる版を作っても、手放さない
        assert!(rig.session.undo());
        rig.set_volume(1.0);

        assert!(rig.session.analysis_frames(&hash_of(F)).is_some());
        assert!(rig.session.analysis_frames(&hash_of(G)).is_some());
        assert!(rig.session.analysis_frames(&hash_of(H)).is_some());
    }

    // ---- 保存 (A3 の経路、A7 の経路) ----

    #[test]
    fn save_writes_only_the_frames_that_a_version_references() {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        // H は保持の場所にあるが、どの版も参照しないので書かない
        rig.session.insert_analysis_frames(frames_of(H));
        let dir = rig.dir("song.voxproj");

        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        assert_eq!(read_bytes(&dir.join("analysis"), &name_of(F)), bytes_of(F));
        assert_eq!(read_bytes(&dir.join("analysis"), &name_of(G)), bytes_of(G));
    }

    #[test]
    fn save_does_not_fail_for_a_referenced_hash_that_the_session_does_not_hold() {
        let mut rig = Rig::new();
        let (_, id) = rig.add_file("f030.wav", &wav_f32(1, 48000, &[0.25; 48000]));
        let base = (**rig.session.document()).clone();
        // 保持の場所に入れていない解析結果を参照する
        rig.session.reset_for_test(document_with(&base, id, F));
        let dir = rig.dir("song.voxproj");

        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
    }

    #[test]
    fn save_without_analysis_does_not_create_the_analysis_folder() {
        let mut rig = Rig::new();
        rig.add_file("a.wav", &l1_wav());
        let dir = rig.dir("song.voxproj");
        // 参照されない解析結果を持っていても作らない
        rig.session.insert_analysis_frames(frames_of(F));

        assert_eq!(rig.save(&dir), vec![saved(&dir)]);

        assert_eq!(file_names(&dir), ["history.bin", "project.json"]);
    }

    // ---- 開く (A8、A9 のセッションの段) ----

    #[test]
    fn a8_opening_the_saved_project_restores_both_frames_the_document_and_the_history() {
        let (writer, dir) = saved_f_and_g();
        let (versions, position) = writer.session.history_parts();

        let reader = opened_in_new_session(&dir);

        assert_eq!(
            reader.session.analysis_frames(&hash_of(F)).as_deref(),
            Some(&frames_of(F))
        );
        assert_eq!(
            reader.session.analysis_frames(&hash_of(G)).as_deref(),
            Some(&frames_of(G))
        );
        let (opened_versions, opened_position) = reader.session.history_parts();
        assert_eq!(opened_versions, versions);
        assert_eq!(opened_position, position);
        assert_eq!(reader.session.document(), writer.session.document());
        assert!(!reader.session.opened_without_history());
        assert!(reader.session.can_undo());
    }

    #[test]
    fn a9_a_missing_file_of_the_current_version_opens_without_analysis_and_without_history() {
        let (_writer, dir) = saved_f_and_g();
        std::fs::remove_file(dir.join("analysis").join(name_of(G))).unwrap();
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(
            project_events(&events),
            vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
        );
        assert_eq!(referenced_by_current(&reader), None);
        assert!(reader.session.document().tracks()[0].analysis.is_none());
        assert!(!reader.session.can_undo());
        assert!(reader.session.opened_without_history());
        // 差し替えた後のドキュメントが参照しないので、F も保持しない
        assert!(reader.session.analysis_frames(&hash_of(F)).is_none());
        assert!(reader.session.analysis_frames(&hash_of(G)).is_none());
    }

    #[test]
    fn a9_a_missing_file_of_an_old_version_only_opens_without_history_and_keeps_the_current_analysis()
     {
        let (_writer, dir) = saved_f_and_g();
        std::fs::remove_file(dir.join("analysis").join(name_of(F))).unwrap();
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(
            project_events(&events),
            vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
        );
        assert_eq!(referenced_by_current(&reader), Some(hash_of(G)));
        assert!(!reader.session.can_undo());
        assert!(reader.session.opened_without_history());
        assert_eq!(
            reader.session.analysis_frames(&hash_of(G)).as_deref(),
            Some(&frames_of(G))
        );
        assert!(reader.session.analysis_frames(&hash_of(F)).is_none());
    }

    #[test]
    fn a9_a_corrupt_file_of_the_current_version_opens_without_analysis_and_without_history() {
        let (_writer, dir) = saved_f_and_g();
        let path = dir.join("analysis").join(name_of(G));
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        std::fs::write(&path, bytes).unwrap();
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(
            project_events(&events),
            vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
        );
        assert_eq!(referenced_by_current(&reader), None);
        assert!(!reader.session.can_undo());
        assert!(reader.session.opened_without_history());
    }

    #[test]
    fn an_unreadable_history_file_loads_only_the_frames_that_the_current_document_references() {
        let (_writer, dir) = saved_f_and_g();
        std::fs::remove_file(dir.join("history.bin")).unwrap();
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(
            project_events(&events),
            vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
        );
        assert_eq!(referenced_by_current(&reader), Some(hash_of(G)));
        assert_eq!(
            reader.session.analysis_frames(&hash_of(G)).as_deref(),
            Some(&frames_of(G))
        );
        // 編集履歴がないので、古い版だけが参照する F は読まない
        assert!(reader.session.analysis_frames(&hash_of(F)).is_none());
    }

    #[test]
    fn an_unreadable_history_file_and_a_missing_current_file_open_without_analysis() {
        let (_writer, dir) = saved_f_and_g();
        std::fs::remove_file(dir.join("history.bin")).unwrap();
        std::fs::remove_file(dir.join("analysis").join(name_of(G))).unwrap();
        let mut reader = Rig::new();

        let events = reader.open(&dir);

        assert_eq!(
            project_events(&events),
            vec![opened(&dir), SessionEvent::ProjectOpenedWithoutHistory]
        );
        assert_eq!(referenced_by_current(&reader), None);
        assert!(!reader.session.can_undo());
        assert!(reader.session.analysis_frames(&hash_of(G)).is_none());
    }

    // ---- 保存の失敗 (A5 のセッションの経路) ----

    #[test]
    fn a5_a_failed_analysis_write_fails_the_save_and_leaves_the_previous_files() {
        let fs = ScriptFs::new();
        let (mut rig, id) = rig_with_f_and_g(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        // 版 0 だけを保存した状態にする
        let base = (**rig.session.document()).clone();
        rig.session.reset_for_test(document_with(&base, id, F));
        let dir = rig.dir("song.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        let project_before = read_bytes(&dir, "project.json");
        let history_before = read_bytes(&dir, "history.bin");
        // G を参照する版を積む。 G のファイルを書けない
        rig.session
            .push_version_for_test(document_with(&base, id, G));
        let g_tmp = format!("{}.tmp", name_of(G));
        fs.fail(
            Op::CreateNew,
            &g_tmp,
            io::ErrorKind::PermissionDenied,
            u64::MAX,
        );

        let events = rig.save(&dir);

        assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
        assert_eq!(fs.count(Op::CreateNew, &g_tmp), 1);
        assert_eq!(read_bytes(&dir, "project.json"), project_before);
        assert_eq!(read_bytes(&dir, "history.bin"), history_before);
        assert_eq!(
            file_names(&dir),
            ["analysis", "history.bin", "project.json"]
        );
        assert_eq!(analysis_names(&dir), vec![name_of(F)]);
        assert!(rig.session.is_dirty());
    }

    #[test]
    fn a5_a_failed_first_save_to_a_new_folder_leaves_it_empty_and_the_next_save_succeeds() {
        let fs = ScriptFs::new();
        let (mut rig, _) = rig_with_f_and_g(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        let dir = rig.dir("song.voxproj");
        // G の書き込みで 1 回だけ失敗する (F のファイルは書いた後で消す)
        fs.fail(
            Op::CreateNew,
            &format!("{}.tmp", name_of(G)),
            io::ErrorKind::PermissionDenied,
            1,
        );

        let events = rig.save(&dir);

        assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
        assert_eq!(file_names(&dir), Vec::<String>::new());

        // 失敗を差し込まない次の保存は、f006 の確認で拒まれずに成功する
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        assert_eq!(
            file_names(&dir),
            ["analysis", "history.bin", "project.json"]
        );
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }

    #[test]
    fn a5_a_failed_project_json_rename_after_the_analysis_files_leaves_the_folder_as_before() {
        let fs = ScriptFs::new();
        let (mut rig, _) = rig_with_f_and_g(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        let dir = rig.dir("song.voxproj");
        fs.fail(
            Op::Rename,
            "project.json.tmp",
            io::ErrorKind::PermissionDenied,
            1,
        );

        let events = rig.save(&dir);

        assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
        assert_eq!(file_names(&dir), Vec::<String>::new());
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
    }

    // ---- 差し替え (A12) ----

    #[test]
    fn a12_a_new_project_releases_the_frames_of_the_previous_project() {
        let (mut rig, _) = rig_with_f_and_g(RigOptions::default());
        assert!(rig.session.analysis_frames(&hash_of(F)).is_some());

        assert!(rig.session.new_project());

        assert!(rig.session.analysis_frames(&hash_of(F)).is_none());
        assert!(rig.session.analysis_frames(&hash_of(G)).is_none());
    }

    #[test]
    fn a12_opening_another_project_replaces_the_held_frames_with_that_projects() {
        // F だけを持つプロジェクトと、G だけを持つプロジェクト
        let mut writer = Rig::new();
        let (_, id) = writer.add_file("f030.wav", &wav_f32(1, 48000, &[0.25; 48000]));
        let base = (**writer.session.document()).clone();
        writer.session.insert_analysis_frames(frames_of(F));
        writer.session.insert_analysis_frames(frames_of(G));
        writer.session.reset_for_test(document_with(&base, id, F));
        let only_f = writer.dir("only-f.voxproj");
        assert_eq!(writer.save(&only_f), vec![saved(&only_f)]);
        writer.session.reset_for_test(document_with(&base, id, G));
        let only_g = writer.dir("only-g.voxproj");
        assert_eq!(writer.save(&only_g), vec![saved(&only_g)]);

        let mut reader = opened_in_new_session(&only_f);
        assert!(reader.session.analysis_frames(&hash_of(F)).is_some());
        assert!(reader.session.analysis_frames(&hash_of(G)).is_none());

        let events = reader.open(&only_g);

        assert_eq!(project_events(&events), vec![opened(&only_g)]);
        assert!(reader.session.analysis_frames(&hash_of(F)).is_none());
        assert_eq!(
            reader.session.analysis_frames(&hash_of(G)).as_deref(),
            Some(&frames_of(G))
        );
    }
}

// ---- 名前と中身の合わない解析結果のファイルの書き直し (f033): 保存の失敗と、開く ----

pub(crate) mod f033 {
    use super::f030::{
        F, G, H, Spec, analysis_names, bytes_of, document_with, frames_of, hash_of, name_of,
        referenced_by_current, rig_with_f_and_g, saved_f_and_g, sorted,
    };
    use super::*;

    /// 最後の 1 バイトの下位 1 ビットを反転して、名前と中身の合わないファイルにする。
    pub(crate) fn corrupt_last_byte(path: &Path) {
        let mut bytes = std::fs::read(path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        std::fs::write(path, bytes).unwrap();
    }

    /// `dir` の `analysis\` の `spec` のファイルのパス。
    pub(crate) fn path_of(dir: &Path, spec: Spec) -> PathBuf {
        dir.join("analysis").join(name_of(spec))
    }

    /// `dir` の `analysis\` の `spec` のファイルの全バイト。
    fn bytes_in(dir: &Path, spec: Spec) -> Vec<u8> {
        std::fs::read(path_of(dir, spec)).unwrap()
    }

    /// `dir` を別のセッションで開いて、開く出来事が `opened` だけ (編集履歴なしの出来事がない) であることを確かめ、
    /// 開いた治具を返す。
    fn opened_with_history(dir: &Path) -> Rig {
        let mut reader = Rig::new();
        let events = reader.open(dir);
        assert_eq!(project_events(&events), vec![opened(dir)]);
        assert!(!reader.session.opened_without_history());
        reader
    }

    /// `reader` が F・G の両方を引け、`writer` と同じドキュメント・編集履歴を持ち、Undo で F を参照する版に戻れる。
    fn assert_restored_like(reader: &mut Rig, writer: &Rig) {
        assert_eq!(
            reader.session.analysis_frames(&hash_of(F)).as_deref(),
            Some(&frames_of(F))
        );
        assert_eq!(
            reader.session.analysis_frames(&hash_of(G)).as_deref(),
            Some(&frames_of(G))
        );
        assert_eq!(reader.session.document(), writer.session.document());
        assert_eq!(
            reader.session.history_parts(),
            writer.session.history_parts()
        );
        assert_eq!(referenced_by_current(reader), Some(hash_of(G)));
        assert!(reader.session.undo());
        assert_eq!(referenced_by_current(reader), Some(hash_of(F)));
    }

    // ---- B6: 置き換えた後の段階で失敗する保存 ----

    #[test]
    fn b6_a_save_failing_at_another_analysis_file_keeps_the_replaced_file_and_the_next_open_restores_everything()
     {
        let fs = ScriptFs::new();
        let (mut rig, id) = rig_with_f_and_g(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        let dir = rig.dir("song.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        let project_before = read_bytes(&dir, "project.json");
        let history_before = read_bytes(&dir, "history.bin");
        // G のファイルを、名前と中身の合わないものにする
        corrupt_last_byte(&path_of(&dir, G));
        assert_ne!(bytes_in(&dir, G), bytes_of(G));
        // H を保持の場所に入れ、H を参照する版を積む。 H の `.tmp` を作れない
        let base = (**rig.session.document()).clone();
        rig.session.insert_analysis_frames(frames_of(H));
        rig.session
            .push_version_for_test(document_with(&base, id, H));
        let h_tmp = format!("{}.tmp", name_of(H));
        fs.fail(
            Op::CreateNew,
            &h_tmp,
            io::ErrorKind::PermissionDenied,
            u64::MAX,
        );

        let events = rig.save(&dir);

        assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
        assert_eq!(fs.count(Op::CreateNew, &h_tmp), 1);
        // 置き換えた G は正しいバイト列のまま残り、H のファイルも `.tmp` も残らない
        assert_eq!(bytes_in(&dir, G), bytes_of(G));
        assert_eq!(bytes_in(&dir, F), bytes_of(F));
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        assert_eq!(read_bytes(&dir, "project.json"), project_before);
        assert_eq!(read_bytes(&dir, "history.bin"), history_before);

        // 変わらずに残った project.json を開くと、G の解析結果と編集履歴が戻る
        let mut reader = opened_with_history(&dir);
        assert_eq!(
            reader.session.analysis_frames(&hash_of(G)).as_deref(),
            Some(&frames_of(G))
        );
        assert!(reader.session.can_undo());
        assert!(reader.session.undo());
        assert_eq!(
            reader.session.analysis_frames(&hash_of(F)).as_deref(),
            Some(&frames_of(F))
        );
    }

    #[test]
    fn b6_a_failed_project_json_rename_after_replacing_a_broken_file_keeps_the_replaced_file() {
        let fs = ScriptFs::new();
        let (mut rig, _) = rig_with_f_and_g(RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        });
        let dir = rig.dir("song.voxproj");
        assert_eq!(rig.save(&dir), vec![saved(&dir)]);
        let project_before = read_bytes(&dir, "project.json");
        let history_before = read_bytes(&dir, "history.bin");
        corrupt_last_byte(&path_of(&dir, G));
        assert_ne!(bytes_in(&dir, G), bytes_of(G));
        fs.fail(
            Op::Rename,
            "project.json.tmp",
            io::ErrorKind::PermissionDenied,
            1,
        );

        let events = rig.save(&dir);

        assert_eq!(events, vec![save_failed(&dir, SaveError::WriteFailed)]);
        assert_eq!(bytes_in(&dir, G), bytes_of(G));
        assert_eq!(analysis_names(&dir), sorted(vec![name_of(F), name_of(G)]));
        assert_eq!(read_bytes(&dir, "project.json"), project_before);
        assert_eq!(read_bytes(&dir, "history.bin"), history_before);

        let mut reader = opened_with_history(&dir);
        assert_restored_like(&mut reader, &rig);
    }

    // ---- B7: 壊れたファイルを置き換えて保存し直すと、開いたときに解析結果と編集履歴が戻る ----

    /// `spec` のファイルを 1 バイト化けさせ、同じ編集履歴を持ったままのセッションで保存し直して、別のセッションで開く。
    /// `(書き手, 開いたセッション, フォルダ)`。
    fn rewritten_and_opened(spec: Spec) -> (Rig, Rig, PathBuf) {
        let (mut writer, dir) = saved_f_and_g();
        corrupt_last_byte(&path_of(&dir, spec));
        assert_ne!(bytes_in(&dir, spec), bytes_of(spec));
        assert_eq!(writer.save(&dir), vec![saved(&dir)]);
        let reader = opened_with_history(&dir);
        (writer, reader, dir)
    }

    #[test]
    fn b7_a_broken_file_of_the_current_version_is_replaced_by_a_save_and_the_open_restores_everything()
     {
        let (writer, mut reader, dir) = rewritten_and_opened(G);

        assert_eq!(bytes_in(&dir, G), bytes_of(G));
        assert_eq!(bytes_in(&dir, F), bytes_of(F));
        assert_restored_like(&mut reader, &writer);
    }

    #[test]
    fn b7_a_broken_file_that_only_an_old_version_references_is_replaced_by_a_save_and_the_open_restores_everything()
     {
        let (writer, mut reader, dir) = rewritten_and_opened(F);

        assert_eq!(bytes_in(&dir, F), bytes_of(F));
        assert_eq!(bytes_in(&dir, G), bytes_of(G));
        assert_restored_like(&mut reader, &writer);
    }
}

// ---- f067: 揺れとドリフトの倍率の解析値 (`base`) を読み込みで 1.0 にそろえる ----
// 期待値は feature doc (f067) の B6・B8 の literal。 `project.json` と `history.bin` の音符の倍率の `base` を
// JSON で 1.0 以外に書き換えたプロジェクトを、開く・復旧する。

pub(crate) mod f067 {
    use super::f030::{F, G, hash_of, saved_f_and_g};
    use super::*;
    use crate::autosave_tests::{AutosaveRig, s};
    use serde_json::json;
    use vox_io::project::read_project;
    use vox_model::{AnalysisFrames, Cents, Document, FrameClass};
    use vox_render::pitch_shift_curve;

    /// `dir` の `project.json` と `history.bin` のすべての音符の `modulation_scale.base` を 0.5、
    /// `drift_scale.base` を 1.5 に書き換える。
    pub(crate) fn set_non_unit_scale_bases(dir: &Path) {
        let edit = |note: &mut Value| {
            note["modulation_scale"]["base"] = json!(0.5);
            note["drift_scale"]["base"] = json!(1.5);
        };
        rewrite_json(dir, "project.json", |project| {
            let phrases = project["document"]["tracks"][0]["analysis"]["phrases"]
                .as_array_mut()
                .expect("phrases は配列");
            for phrase in phrases {
                phrase["notes"]
                    .as_array_mut()
                    .expect("notes は配列")
                    .iter_mut()
                    .for_each(edit);
            }
        });
        rewrite_json(dir, "history.bin", |history| {
            let phrases = history["phrases"].as_object_mut().expect("phrases");
            assert!(!phrases.is_empty(), "フレーズがある");
            for phrase in phrases.values_mut() {
                phrase["notes"]
                    .as_array_mut()
                    .expect("notes は配列")
                    .iter_mut()
                    .for_each(edit);
            }
        });
        // 前提: 書き換えた値が入っている
        let project = read_json(dir, "project.json");
        let note = &project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0];
        assert_eq!(note["modulation_scale"]["base"], json!(0.5));
        assert_eq!(note["drift_scale"]["base"], json!(1.5));
    }

    /// `document` の最初のトラックのすべての音符で、2 つの倍率の `base` が 1.0。
    pub(crate) fn assert_unit_bases(document: &Document, label: &str) {
        let analysis = document.tracks()[0].analysis.as_ref();
        assert!(analysis.is_some(), "{label}: 解析結果がある");
        let notes: Vec<_> = analysis
            .unwrap()
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .collect();
        assert_eq!(notes.len(), 2, "{label}: 音符が 2 つ");
        for note in notes {
            assert_eq!(note.modulation_scale.base, 1.0, "{label}");
            assert_eq!(note.drift_scale.base, 1.0, "{label}");
        }
    }

    /// 開いた直後に 60 秒の時刻を 1 回進めて自動保存の判定を通した、自動保存つきのセッション。
    fn opened_with_one_tick(dir: &Path) -> (AutosaveRig, Vec<SessionEvent>) {
        let mut reader = AutosaveRig::new();
        let events = reader.rig.open(dir);
        reader.tick_at(s(60));
        (reader, events)
    }

    #[test]
    fn b6_opening_does_not_write_dirty_or_add_undo_steps() {
        // 比べる側: `base` が 1.0 の同じ内容のプロジェクト
        let (_control_writer, control_dir) = saved_f_and_g();
        let (mut control, _) = opened_with_one_tick(&control_dir);

        let (_writer, dir) = saved_f_and_g();
        set_non_unit_scale_bases(&dir);
        let names_before = file_names(&dir);
        let project_before = read_bytes(&dir, "project.json");
        let history_before = read_bytes(&dir, "history.bin");
        let mut reader = AutosaveRig::new();

        let events = reader.rig.open(&dir);

        assert_eq!(project_events(&events), vec![opened(&dir)]);
        assert!(!reader.session().opened_without_history());
        assert!(!reader.session().is_dirty());
        assert_eq!(reader.session().history_len(), 1);
        assert_eq!(
            reader.session().history_len(),
            control.session().history_len()
        );
        assert_unit_bases(reader.session().document(), "開いた直後");
        // 開いただけでは、ファイルのバイト列も構成も変わらない
        assert_eq!(file_names(&dir), names_before);
        assert_eq!(read_bytes(&dir, "project.json"), project_before);
        assert_eq!(read_bytes(&dir, "history.bin"), history_before);

        // 自動保存の契機: `base` が 1.0 の同じ内容のプロジェクトと同じ回数だけ書き (開いた版を 1 回)、
        // 時刻を進めても、そろえたことによる新しい版や変更はなく、それ以上は書かない
        reader.tick_at(s(60));
        assert_eq!(control.count(), 1);
        assert_eq!(reader.count(), 1);
        // 自動保存が書く 2 つのファイルも、すべての版で 1.0
        let autosaved = reader.folder();
        let project = read_json(&autosaved, "project.json");
        let history = {
            let bytes = read_bytes(&autosaved, "history.bin");
            serde_json::from_slice::<Value>(&bytes[12..]).expect("JSON として読める")
        };
        let phrases_of_project = project["document"]["tracks"][0]["analysis"]["phrases"]
            .as_array()
            .expect("phrases は配列")
            .clone();
        let phrases_of_history: Vec<Value> = history["phrases"]
            .as_object()
            .expect("phrases")
            .values()
            .cloned()
            .collect();
        assert_eq!(phrases_of_project.len(), 2);
        assert_eq!(phrases_of_history.len(), 2);
        for phrase in phrases_of_project.iter().chain(&phrases_of_history) {
            for note in phrase["notes"].as_array().expect("notes は配列") {
                assert_eq!(note["modulation_scale"]["base"], json!(1.0));
                assert_eq!(note["drift_scale"]["base"], json!(1.0));
            }
        }
        reader.tick_at(s(120));
        assert_eq!(reader.count(), 1);
        // 比べる側: 編集すると、同じ時刻の進め方で自動保存が書く
        reader.set_volume(-3.0);
        reader.tick_at(s(180));
        assert_eq!(reader.count(), 2);

        // Undo で戻る版 (F) も、Redo で進んだ版 (G) も 1.0
        assert!(reader.session().undo());
        assert_unit_bases(reader.session().document(), "Undo で戻った版 (G)");
        assert!(reader.session().undo());
        assert_eq!(
            reader.session().document().tracks()[0]
                .analysis
                .as_ref()
                .map(|analysis| analysis.frames),
            Some(hash_of(F))
        );
        assert_unit_bases(reader.session().document(), "さらに Undo で戻った版 (F)");
        assert!(reader.session().redo());
        assert!(reader.session().redo());
        assert_eq!(
            reader.session().document().tracks()[0]
                .analysis
                .as_ref()
                .map(|analysis| analysis.frames),
            Some(hash_of(G))
        );
        assert_unit_bases(reader.session().document(), "Redo で進んだ版 (G)");
    }

    /// 有声で、F0 が 7000 セント、ドリフトが 25 セントのフレーム (48000 Hz、ホップ 480、40 フレーム)。
    /// 音符 1 (`src` 4800..9600、`center.base` 6900) の揺れの量は 7000 - 6900 - 25 = 75 セント。
    fn voiced_frames() -> AnalysisFrames {
        let frames = AnalysisFrames::new(
            48000,
            480,
            1,
            vec![Some(Cents(7000.0)); 40],
            vec![Some(Cents(25.0)); 40],
            vec![0.9; 40],
            vec![-20.0; 40],
            vec![FrameClass::Voiced; 40],
        );
        assert!(frames.is_some(), "正しい列");
        frames.unwrap()
    }

    #[test]
    fn b8_loaded_non_unit_bases_agree_between_has_render_edit_and_pitch_shift_curve() {
        let frames = voiced_frames();
        // (手動値, 音を作り直す編集があるか)
        let manuals = [(None, false), (Some(1.0), false), (Some(2.0), true)];
        for base in [0.5, 1.5] {
            for (manual, has_edit) in manuals {
                let label = format!("base {base}、manual {manual:?}");
                let (_writer, dir) = saved_f_and_g();
                rewrite_json(&dir, "project.json", |project| {
                    let note =
                        &mut project["document"]["tracks"][0]["analysis"]["phrases"][0]["notes"][0];
                    assert!(note["center"]["manual"].is_null(), "中心音高の手動値がない");
                    assert_eq!(note["muted"], json!(false));
                    for layer in ["modulation_scale", "drift_scale"] {
                        note[layer]["base"] = json!(base);
                        note[layer]["manual"] = json!(manual);
                    }
                });

                let opened = read_project(&dir, &RealFileOps, &Migrations::default());
                assert!(opened.is_ok(), "{label}: 開ける");
                let opened = opened.unwrap();
                let analysis = opened.project.document.tracks()[0].analysis.clone();
                let phrase = analysis.expect("解析結果がある").phrases[0].clone();
                let note = &phrase.notes()[0];
                assert_eq!(note.src.start.0, 4800, "{label}: 音符 1");

                assert_eq!(note.has_render_edit(), has_edit, "{label}");
                let curve = pitch_shift_curve(&phrase, &frames);
                assert_eq!(curve.len(), 40, "{label}");
                if has_edit {
                    assert!(
                        curve.iter().any(|shift| *shift != 0.0),
                        "{label}: 変化量が 0 でないフレームがある"
                    );
                } else {
                    assert!(
                        curve.iter().all(|shift| *shift == 0.0),
                        "{label}: 変化量がすべて 0: {curve:?}"
                    );
                }
            }
        }
    }
}

// ---- f124: 版 7 のプロジェクトを開いた後の Undo・Redo ----

#[test]
fn m11_a_v7_project_opens_with_hand_marks_and_can_undo_and_redo() {
    use vox_model::{FrameOffset, KeyChoice, KeyMode, MusicalKey, SongKey, Track};
    let c_major = MusicalKey::new(0, KeyMode::Major).expect("C major");
    let mut writer = Rig::new();
    writer.add_track(&[0.25; 4]);
    let document = (**writer.session.document()).clone();
    let with_offset = |offset: i64| {
        let track = Track {
            offset: FrameOffset(offset),
            ..(*document.tracks()[0]).clone()
        };
        document
            .with_track_replaced(track)
            .expect("トラックがある")
            .with_key(Some(c_major))
    };
    writer.session.reset_for_test(with_offset(0));
    writer.session.push_version_for_test(with_offset(1));
    let dir = writer.dir("v7.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    crate::recovery_tests::reshape_to_v7(&dir);
    rewrite_version(&dir, 7);
    // 前提: 版 7 の形で、手の印がない
    let project = read_json(&dir, "project.json");
    assert_eq!(project["schema_version"], 7);
    assert!(
        project["document"]["tracks"][0]
            .get("offset_by_hand")
            .is_none()
    );
    let mut reader = Rig::new();

    let events = reader.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    assert!(!reader.session.opened_without_history());
    let state = |rig: &Rig| {
        let document = rig.session.document();
        let track = &document.tracks()[0];
        (
            track.offset.0,
            track.offset_by_hand,
            document.song_key().manual,
        )
    };
    let manual = Some(KeyChoice::Key(c_major));
    assert_eq!(state(&reader), (1, true, manual));
    assert_eq!(
        reader.session.document().song_key(),
        &SongKey {
            detected: None,
            manual
        }
    );
    assert!(reader.session.undo());
    assert_eq!(state(&reader), (0, false, manual));
    assert!(reader.session.redo());
    assert_eq!(state(&reader), (1, true, manual));
}

// ---- f137: 版 8 のプロジェクトを開いた後の Undo・Redo ----

#[test]
fn n11_a_v8_project_with_mixed_records_can_undo_and_redo_through_every_version() {
    use vox_model::{AutoPitchRecord, KeyMode, MusicalKey, Track, TrackCorrection};
    let c_major = MusicalKey::new(0, KeyMode::Major).expect("C major");
    let mut writer = Rig::new();
    writer.add_track(&[0.25; 4]);
    let document = (**writer.session.document()).clone();
    let id = document.tracks()[0].id;
    let record = |reanalyzed: bool| AutoPitchRecord {
        tracks: [(
            id,
            TrackCorrection {
                key: Some(c_major),
                timing: None,
            },
        )]
        .into(),
        reanalyzed,
    };
    // 版ごとの (音量、補正の記録)。 記録のない版と、ある版が交互に並ぶ
    let expected = [
        (0.0, None),
        (1.0, Some(record(false))),
        (2.0, None),
        (3.0, Some(record(true))),
    ];
    let versions = expected.clone().map(|(volume_db, record)| {
        let track = Track {
            volume_db,
            ..(*document.tracks()[0]).clone()
        };
        document
            .with_track_replaced(track)
            .expect("トラックがある")
            .with_auto_pitch(record)
    });
    let [first, rest @ ..] = versions;
    writer.session.reset_for_test(first);
    for version in rest {
        writer.session.push_version_for_test(version);
    }
    // 現在の版を途中にして保存し、Undo と Redo の両方の向きを残す
    assert!(writer.session.undo());
    assert!(writer.session.undo());
    let dir = writer.dir("v8.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);

    // 版 8 の形にする (記録の項目の `timing` を除き、版の番号を 8 にする)
    let strip = |version: &mut Value| {
        if let Some(entries) = version
            .pointer_mut("/auto_pitch/keys")
            .and_then(Value::as_array_mut)
        {
            for entry in entries {
                let removed = entry.as_object_mut().expect("項目").remove("timing");
                assert_eq!(removed, Some(Value::Null));
            }
        }
    };
    rewrite_json(&dir, "project.json", |project| {
        strip(&mut project["document"]);
    });
    rewrite_json(&dir, "history.bin", |history| {
        let versions = history["versions"].as_array_mut().expect("versions");
        assert_eq!(versions.len(), 4);
        versions.iter_mut().for_each(strip);
    });
    rewrite_version(&dir, 8);
    let mut reader = Rig::new();

    let events = reader.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    assert!(!reader.session.opened_without_history());
    let state = |rig: &Rig| {
        let document = rig.session.document();
        (
            document.tracks()[0].volume_db,
            document.auto_pitch().cloned(),
        )
    };
    assert_eq!(state(&reader), expected[1]);
    assert!(reader.session.undo());
    assert_eq!(state(&reader), expected[0]);
    assert!(!reader.session.can_undo());
    for version in &expected[1..] {
        assert!(reader.session.redo());
        assert_eq!(state(&reader), *version);
    }
    assert!(!reader.session.can_redo());
    for version in expected[..3].iter().rev() {
        assert!(reader.session.undo());
        assert_eq!(state(&reader), *version);
    }
}

// ---- f222: 分離した音源の印 ----
// 印のある音源は画面の操作では作れないので、保存した `project.json` に書き込む。

/// `project.json` の `generated` の値。 分離元は `bb`×32、識別子はモデルの一覧にないもの。
pub(crate) fn generated_mark_json() -> Value {
    serde_json::json!({
        "from": "bb".repeat(32),
        "model": "unknown-model-v99"
    })
}

/// `generated_mark_json` を開いた後の値。
pub(crate) fn generated_mark() -> GeneratedFrom {
    GeneratedFrom {
        from: SourceHash([0xbb; 32]),
        model: "unknown-model-v99".to_string(),
    }
}

/// `dir` の `project.json` の、`hash` の音源に印を書く。
pub(crate) fn write_generated_mark(dir: &Path, hash: &SourceHash) {
    rewrite_json(dir, "project.json", |json| {
        let entry = json["sources"]
            .as_array_mut()
            .expect("sources は配列")
            .iter_mut()
            .find(|source| source["hash"] == hash.to_string())
            .expect("ソースがある");
        entry["generated"] = generated_mark_json();
    });
}

/// `dir` の `project.json` の、`hash` の音源の `generated` の値。
pub(crate) fn saved_generated_mark(dir: &Path, hash: &SourceHash) -> Value {
    let json = read_json(dir, "project.json");
    json["sources"]
        .as_array()
        .expect("sources は配列")
        .iter()
        .find(|source| source["hash"] == hash.to_string())
        .expect("ソースがある")["generated"]
        .clone()
}

/// 登録簿の `hash` の音源の印。
pub(crate) fn registered_generated_mark(rig: &Rig, hash: &SourceHash) -> Option<GeneratedFrom> {
    rig.session
        .registry()
        .get(hash)
        .expect("登録簿にある")
        .generated
        .clone()
}

#[test]
fn a_generated_mark_of_a_found_source_is_kept_by_save_as() {
    let mut writer = Rig::new();
    let path = writer.tmp.write("a.wav", &l1_wav());
    load_and_wait(&mut writer.session, TrackRole::OriginalVocal, &path);
    let hash = writer.session.document().tracks()[0].source;
    writer.save(&writer.dir("m"));
    write_generated_mark(&writer.dir("m.voxproj"), &hash);
    // 印のある音源は `sources\` から読む
    let sources = writer.dir("m.voxproj").join("sources");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::copy(&path, sources.join(format!("{hash}.wav"))).unwrap();
    let mut rig = Rig::new();

    rig.open(&writer.dir("m.voxproj"));

    assert_eq!(rig.session.registry().missing(&hash), None);
    assert_eq!(
        registered_generated_mark(&rig, &hash),
        Some(generated_mark())
    );
    rig.save(&rig.dir("out"));
    assert_eq!(
        saved_generated_mark(&rig.dir("out.voxproj"), &hash),
        generated_mark_json()
    );
}
