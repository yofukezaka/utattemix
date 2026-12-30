//! 分離の結果の受け口 (f223 の `f226 との契約`) と、同じ内容のふつうの読み込みで読む場所を替えることのテスト。
//! `place` は、f226 と同じようにジョブの本体から呼ぶ。 同期は `StopHandle` と `poll` で取り、時間では待たない。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vox_io::source_files::is_separation_file_name;
use vox_model::{GeneratedFrom, SourceHash};

use crate::autosave_tests::{AutosaveRig, s};
use crate::generated_intake::{AcceptedSource, GeneratedIntake, PlaceError, PlacedSource};
use crate::job::{JobContext, JobDefinition, JobId, JobKind, JobOutcome};
use crate::project_session::is_folder_locked;
use crate::project_sources_tests::{
    Generated, corrupted, file_name, generated_project, place_of, relink, rig_with, sound,
    source_in, tree,
};
use crate::project_tests::{
    FailingDecoder, Rig, RigOptions, file_names, generated_mark, generated_mark_json, opened,
    project_events, registered_generated_mark, saved, saved_generated_mark,
};
use crate::source_holds::RegisteredPlace;
use crate::test_doubles::autosave_fs::{Op as AutosaveOp, ScriptAutosaveFs};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_support::{L1_SAMPLES, blake3_hex, l1_wav, load_and_wait, wait_idle};
use crate::{Command, Session, SessionEvent, TrackRole};

// ---- 治具 ----

type PlaceResult = Result<PlacedSource, PlaceError>;
type Slot = Arc<Mutex<Option<PlaceResult>>>;

/// f226 の分離のジョブの代わり。 本体で `place` を呼び、結果を `slot` に置く。
struct PlaceJob {
    intake: GeneratedIntake,
    wav: PathBuf,
    mark: GeneratedFrom,
    /// `place` の前にキャンセルを要求した状態にする。
    cancel_first: bool,
    slot: Slot,
}

impl JobDefinition for PlaceJob {
    type Output = ();

    fn kind(&self) -> JobKind {
        JobKind::Load
    }

    fn row_name(&self) -> String {
        "place".to_string()
    }

    fn log_path(&self) -> &Path {
        &self.wav
    }

    fn thread_prefix(&self) -> &'static str {
        "place-job"
    }

    fn stages(&self) -> Vec<f64> {
        vec![1.0, 1.0, 1.0]
    }

    fn run(&self, ctx: &JobContext) {
        if self.cancel_first {
            ctx.cancel_flag()
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let result = self.intake.place(ctx, 0, &self.wav, self.mark.clone());
        *self.slot.lock().unwrap() = Some(result);
    }

    fn on_panic(&self) {}

    fn on_spawn_failed(&self) {}

    fn outcome(&self, _output: &()) -> JobOutcome {
        JobOutcome::Completed
    }

    fn apply(&self, _id: JobId, _output: (), _session: &mut Session, _: &mut Vec<SessionEvent>) {}
}

fn start_place(session: &mut Session, job: PlaceJob) -> Slot {
    let slot = Arc::clone(&job.slot);
    session.start_job(job);
    slot
}

fn finish_place(session: &mut Session, slot: &Slot) -> PlaceResult {
    wait_idle(session);
    let result = slot.lock().unwrap().take();
    assert!(result.is_some(), "place が戻る");
    result.unwrap()
}

fn job(intake: &GeneratedIntake, wav: &Path) -> PlaceJob {
    PlaceJob {
        intake: intake.clone(),
        wav: wav.to_path_buf(),
        mark: generated_mark(),
        cancel_first: false,
        slot: Slot::default(),
    }
}

/// `wav` を、印 `generated_mark` で置く。
pub(crate) fn place(session: &mut Session, intake: &GeneratedIntake, wav: &Path) -> PlaceResult {
    place_marked(session, intake, wav, generated_mark())
}

/// `wav` を、印 `mark` で置く。
pub(crate) fn place_marked(
    session: &mut Session,
    intake: &GeneratedIntake,
    wav: &Path,
    mark: GeneratedFrom,
) -> PlaceResult {
    let job = PlaceJob {
        mark,
        ..job(intake, wav)
    };
    let slot = start_place(session, job);
    finish_place(session, &slot)
}

pub(crate) fn accept(session: &mut Session, result: PlaceResult) -> AcceptedSource {
    assert_eq!(result.as_ref().err(), None, "置ける");
    let Ok(placed) = result else { unreachable!() };
    let accepted = session.accept_placed(placed);
    assert!(accepted.is_some(), "登録できる");
    accepted.unwrap()
}

pub(crate) fn intake_of(session: &Session) -> GeneratedIntake {
    let intake = session.generated_intake();
    assert!(intake.is_some(), "受け口を作れる");
    intake.unwrap()
}

/// `l1_wav` を渡して置き、登録する。
fn place_l1(rig: &mut Rig) -> AcceptedSource {
    let intake = intake_of(&rig.session);
    let wav = rig.tmp.write("sep.wav", &l1_wav());
    let result = place(&mut rig.session, &intake, &wav);
    accept(&mut rig.session, result)
}

fn addition(hash: SourceHash) -> Command {
    Command::AddTrack {
        role: TrackRole::CoverVocal,
        source: hash,
        name: "sep".to_string(),
    }
}

/// 追加して、追加の出来事を受け取っておく。
pub(crate) fn add_track(session: &mut Session, hash: SourceHash) {
    assert!(session.apply(addition(hash)));
    session.poll();
}

fn l1_hash(rig: &Rig) -> SourceHash {
    let hash = rig.session.document().tracks()[0].source;
    assert_eq!(hash.to_string(), blake3_hex(&l1_wav()));
    hash
}

/// `fs` を使う、自動保存つきのセッション。
fn autosaving_with(fs: &Arc<ScriptFs>) -> AutosaveRig {
    AutosaveRig::start(rig_with(fs), ScriptAutosaveFs::new(), 0, "autosave")
}

/// 保存済みのプロジェクトの音源を開いた、自動保存つきのセッション。
fn opened_generated() -> (Generated, AutosaveRig) {
    let g = generated_project();
    let mut rig = AutosaveRig::new();
    rig.rig.open(&g.project);
    (g, rig)
}

pub(crate) fn assert_reopens_with_the_sound(project: &Path, hash: &SourceHash) {
    let mut rig = Rig::new();
    let events = rig.open(project);
    assert_eq!(project_events(&events), vec![opened(project)]);
    assert_eq!(rig.session.registry().missing(hash), None);
    assert_eq!(
        registered_generated_mark(&rig, hash),
        Some(generated_mark())
    );
    assert_eq!(sound(&mut rig), L1_SAMPLES);
}

fn other_mark() -> GeneratedFrom {
    GeneratedFrom {
        from: SourceHash([0xcc; 32]),
        model: "another-model".to_string(),
    }
}

// ---- 使えるか ----

#[test]
fn f223_the_intake_needs_an_autosave_folder_with_its_lock() {
    assert!(
        Rig::new().session.generated_intake().is_none(),
        "自動保存なし"
    );
    for op in [AutosaveOp::CreateDir, AutosaveOp::CreateLock] {
        let fs = ScriptAutosaveFs::new();
        fs.fail(op, "");
        let rig = AutosaveRig::with_fs(fs);
        assert!(rig.rig.session.generated_intake().is_none(), "{op:?}");
    }
    assert!(AutosaveRig::new().rig.session.generated_intake().is_some());
}

// ---- 置く ----

#[test]
fn f223_t1_t12_a_placed_source_goes_into_the_session_and_reaches_the_project_only_by_a_save() {
    for saved_before in [false, true] {
        let mut rig = AutosaveRig::new();
        let project = rig.rig.dir("m.voxproj");
        if saved_before {
            assert_eq!(rig.rig.save(&project), vec![saved(&project)]);
        }
        let before = saved_before.then(|| tree(&project));
        let intake = intake_of(&rig.rig.session);
        let wav = rig.rig.tmp.write("sep.wav", &l1_wav());

        let result = place(&mut rig.rig.session, &intake, &wav);
        let own = source_in(&rig.folder(), &l1_wav());
        assert!(!rig.rig.session.files_in_use().is_same_place(&own, &[]));
        let accepted = accept(&mut rig.rig.session, result);

        let hash = accepted.source.hash;
        assert_eq!(hash.to_string(), blake3_hex(&l1_wav()));
        assert_eq!(accepted.source.path, own);
        assert_eq!(accepted.source.generated, Some(generated_mark()));
        assert_eq!(std::fs::read(&own).ok(), Some(l1_wav()));
        assert_eq!(
            std::fs::read(&wav).ok(),
            Some(l1_wav()),
            "渡した WAV は残る"
        );
        assert!(rig.rig.session.files_in_use().is_same_place(&own, &[]));
        add_track(&mut rig.rig.session, hash);
        assert_eq!(sound(&mut rig.rig), L1_SAMPLES);
        match &before {
            Some(before) => assert_eq!(&tree(&project), before),
            None => assert!(!project.exists()),
        }

        assert_eq!(rig.rig.save(&project), vec![saved(&project)]);

        assert_eq!(place_of(&rig.rig, &hash), source_in(&project, &l1_wav()));
        assert_reopens_with_the_sound(&project, &hash);
    }
}

#[test]
fn f223_t13_a_result_repairs_a_missing_source_without_adding_to_the_history() {
    for corrupt in [false, true] {
        let g = generated_project();
        let project_file = source_in(&g.project, &l1_wav());
        if corrupt {
            std::fs::write(&project_file, corrupted()).unwrap();
        } else {
            std::fs::remove_file(&project_file).unwrap();
        }
        let mut rig = AutosaveRig::new();
        rig.rig.open(&g.project);
        assert!(rig.rig.session.registry().missing(&g.hash).is_some());
        assert!(!rig.rig.session.is_dirty());
        let history = rig.rig.session.history_len();

        let accepted = place_l1(&mut rig.rig);

        let own = source_in(&rig.folder(), &l1_wav());
        assert_eq!(accepted.source.path, own, "{corrupt}");
        assert_eq!(rig.rig.session.registry().missing(&g.hash), None);
        assert_eq!(rig.rig.session.history_len(), history, "{corrupt}");
        assert!(rig.rig.session.is_dirty(), "{corrupt}");
        assert_eq!(sound(&mut rig.rig), L1_SAMPLES, "{corrupt}");

        rig.rig.save(&g.project);

        assert_reopens_with_the_sound(&g.project, &g.hash);
    }
}

#[test]
fn f223_t14_a_result_is_placed_again_when_the_file_of_a_marked_source_is_gone() {
    let (g, mut rig) = opened_generated();
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    let relinks = rig.rig.session.relink_count_for_test();
    assert!(!rig.rig.session.is_dirty());

    let accepted = place_l1(&mut rig.rig);

    let own = source_in(&rig.folder(), &l1_wav());
    assert_eq!(accepted.source.path, own);
    assert_eq!(place_of(&rig.rig, &g.hash), own);
    assert_eq!(std::fs::read(&own).ok(), Some(l1_wav()));
    assert!(rig.rig.session.is_dirty());
    assert_eq!(rig.rig.session.relink_count_for_test(), relinks + 1);

    rig.rig.save(&g.project);

    assert_reopens_with_the_sound(&g.project, &g.hash);
}

#[test]
fn f223_t14_nothing_changes_when_the_file_of_a_marked_source_exists_in_the_project() {
    let (g, mut rig) = opened_generated();
    // 開いた版を自動保存して、以後の契機がないことを確かめられるようにする
    rig.tick_at(s(60));
    assert_eq!(rig.rig.session.autosave_attempts(), 1);
    let relinks = rig.rig.session.relink_count_for_test();

    let accepted = place_l1(&mut rig.rig);

    assert_eq!(accepted.source.path, source_in(&g.project, &l1_wav()));
    assert!(!rig.folder().join("sources").exists());
    assert!(!rig.rig.session.is_dirty());
    assert_eq!(rig.rig.session.relink_count_for_test(), relinks);
    rig.tick_at(s(120));
    assert_eq!(rig.rig.session.autosave_attempts(), 1);
}

#[test]
fn f223_t14_nothing_changes_when_the_file_of_a_marked_source_exists_in_the_session() {
    let fs = ScriptFs::new();
    let mut rig = autosaving_with(&fs);
    let first = place_l1(&mut rig.rig);
    add_track(&mut rig.rig.session, first.source.hash);
    rig.tick_at(s(60));
    let sources = rig.folder().join("sources");
    let files = file_names(&sources);
    let relinks = rig.rig.session.relink_count_for_test();
    let tmp = format!("{}.tmp", file_name(&l1_wav()));
    assert_eq!(fs.count(Op::CreateNew, &tmp), 1);

    let second = place_l1(&mut rig.rig);
    rig.tick_at(s(120));

    assert_eq!(second.source, first.source);
    assert_eq!(file_names(&sources), files);
    assert_eq!(fs.count(Op::CreateNew, &tmp), 1);
    assert_eq!(rig.rig.session.relink_count_for_test(), relinks);
    assert_eq!(rig.rig.session.autosave_attempts(), 1);
}

#[test]
fn f223_t15_a_source_loaded_without_a_mark_gets_the_mark_and_goes_into_the_project() {
    let mut rig = AutosaveRig::new();
    let user = rig.rig.tmp.write("u.wav", &l1_wav());
    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &user);
    let hash = l1_hash(&rig.rig);
    let project = rig.rig.dir("m.voxproj");
    rig.rig.save(&project);
    assert!(!rig.rig.session.is_dirty());

    let accepted = place_l1(&mut rig.rig);

    let own = source_in(&rig.folder(), &l1_wav());
    assert_eq!(accepted.source.path, own);
    assert_eq!(accepted.source.generated, Some(generated_mark()));
    assert_eq!(
        registered_generated_mark(&rig.rig, &hash),
        Some(generated_mark())
    );
    assert!(rig.rig.session.is_dirty());
    assert_eq!(
        std::fs::read(&user).ok(),
        Some(l1_wav()),
        "元のファイルは変えない"
    );

    std::fs::remove_file(&user).unwrap();
    assert_eq!(rig.rig.save(&project), vec![saved(&project)]);

    assert_eq!(saved_generated_mark(&project, &hash), generated_mark_json());
    assert_eq!(
        std::fs::read(source_in(&project, &l1_wav())).ok(),
        Some(l1_wav())
    );
    assert_reopens_with_the_sound(&project, &hash);
}

#[test]
fn f223_a_mark_already_registered_is_not_replaced() {
    for gone_before_open in [false, true] {
        let g = generated_project();
        let project_file = source_in(&g.project, &l1_wav());
        if gone_before_open {
            std::fs::remove_file(&project_file).unwrap();
        }
        let mut rig = AutosaveRig::new();
        rig.rig.open(&g.project);
        if !gone_before_open {
            std::fs::remove_file(&project_file).unwrap();
        }
        let intake = intake_of(&rig.rig.session);
        let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
        let slot = start_place(
            &mut rig.rig.session,
            PlaceJob {
                mark: other_mark(),
                ..job(&intake, &wav)
            },
        );
        let result = finish_place(&mut rig.rig.session, &slot);

        let accepted = accept(&mut rig.rig.session, result);

        assert_eq!(
            accepted.source.generated,
            Some(generated_mark()),
            "{gone_before_open}"
        );
        assert_eq!(
            accepted.source.path,
            source_in(&rig.folder(), &l1_wav()),
            "{gone_before_open}"
        );
    }
}

#[test]
fn f223_a_result_is_thrown_away_when_the_document_was_replaced_after_it_was_found() {
    let (g, mut rig) = opened_generated();
    let holds = rig.rig.session.source_holds_for_test();
    let intake = intake_of(&rig.rig.session);
    let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
    let result = place(&mut rig.rig.session, &intake, &wav);
    assert_eq!(result.as_ref().err(), None);
    assert!(holds.holds_source(&g.hash), "結果を持つ間は守る");
    assert!(rig.rig.session.new_project());

    let accepted = result.map(|placed| rig.rig.session.accept_placed(placed).is_some());

    assert_eq!(accepted, Ok(false));
    assert!(rig.rig.session.registry().is_empty());
    assert!(!holds.holds_source(&g.hash), "捨てた後");
}

#[test]
fn f223_a_newly_placed_result_is_registered_and_held_until_it_is_dropped() {
    let mut rig = AutosaveRig::new();
    let holds = rig.rig.session.source_holds_for_test();

    let accepted = place_l1(&mut rig.rig);

    let hash = accepted.source.hash;
    assert!(holds.holds_source(&hash));
    assert_eq!(rig.rig.session.registry().len(), 1);
    assert!(!rig.rig.session.is_dirty(), "トラックの追加の前は変更なし");
    drop(accepted);
    assert!(!holds.holds_source(&hash));
}

// ---- 失敗とキャンセル ----

#[test]
fn f223_a_result_that_cannot_be_placed_is_not_registered() {
    let tmp_file = format!("{}.tmp", file_name(&l1_wav()));
    for case in ["no wav", "create", "decode", "cancel"] {
        let fs = ScriptFs::new();
        let mut options = RigOptions {
            fs: Some(fs.clone()),
            ..RigOptions::default()
        };
        if case == "decode" {
            options.decoder = Some(Arc::new(FailingDecoder));
        }
        let mut rig =
            AutosaveRig::start(Rig::with(options), ScriptAutosaveFs::new(), 0, "autosave");
        let holds = rig.rig.session.source_holds_for_test();
        let intake = intake_of(&rig.rig.session);
        let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
        if case == "no wav" {
            std::fs::remove_file(&wav).unwrap();
        }
        if case == "create" {
            fs.fail(
                Op::CreateNew,
                &tmp_file,
                io::ErrorKind::PermissionDenied,
                u64::MAX,
            );
        }
        let slot = start_place(
            &mut rig.rig.session,
            PlaceJob {
                cancel_first: case == "cancel",
                ..job(&intake, &wav)
            },
        );

        let error = finish_place(&mut rig.rig.session, &slot).err();

        let sources = rig.folder().join("sources");
        match case {
            "no wav" => assert_eq!(error, Some(PlaceError::Unreadable), "{case}"),
            "create" => {
                assert_eq!(error, Some(PlaceError::WriteFailed), "{case}");
                assert_eq!(fs.count(Op::CreateNew, &tmp_file), 1, "{case}");
                assert_eq!(file_names(&sources), Vec::<String>::new(), "{case}");
            }
            "decode" => assert!(
                matches!(error, Some(PlaceError::Prepare(_))),
                "{case}: {error:?}"
            ),
            _ => {
                assert_eq!(error, Some(PlaceError::Cancelled), "{case}");
                assert!(!sources.exists(), "{case}");
            }
        }
        assert!(rig.rig.session.registry().is_empty(), "{case}");
        assert!(!holds.holds_source(&SourceHash(*blake3::hash(&l1_wav()).as_bytes())));
    }
}

// ---- 守る印と排他 ----

#[test]
fn f223_the_file_is_looked_for_under_the_lock_of_its_folder_after_the_source_is_held() {
    for in_session in [false, true] {
        let g = generated_project();
        let fs = ScriptFs::new();
        let mut rig = autosaving_with(&fs);
        let place_now = if in_session {
            // 参照切れにして置き直し、読む場所をセッションにする
            std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
            rig.rig.open(&g.project);
            drop(place_l1(&mut rig.rig));
            source_in(&rig.folder(), &l1_wav())
        } else {
            rig.rig.open(&g.project);
            source_in(&g.project, &l1_wav())
        };
        assert_eq!(place_of(&rig.rig, &g.hash), place_now);
        let holds = rig.rig.session.source_holds_for_test();
        let sources = rig.folder().join("sources");
        let intake = intake_of(&rig.rig.session);
        let wav = rig.rig.tmp.write("sep2.wav", &l1_wav());
        let stop = fs.stop(Op::Exists, place_now.to_str().unwrap());

        let slot = start_place(&mut rig.rig.session, job(&intake, &wav));
        stop.wait_arrived();
        let locked = (is_folder_locked(&g.project), is_folder_locked(&sources));
        let held = holds.holds_source(&g.hash);
        stop.release();
        let result = finish_place(&mut rig.rig.session, &slot);

        assert_eq!(locked, (!in_session, in_session), "{in_session}");
        assert!(held, "{in_session}: 調べる前に守る");
        let accepted = accept(&mut rig.rig.session, result);
        assert_eq!(accepted.source.path, place_now, "{in_session}");
        assert_eq!(
            (is_folder_locked(&g.project), is_folder_locked(&sources)),
            (false, false)
        );
    }
}

#[test]
fn f223_the_copy_is_made_under_the_lock_of_the_session_sources_while_the_source_is_held() {
    let fs = ScriptFs::new();
    let mut rig = autosaving_with(&fs);
    let holds = rig.rig.session.source_holds_for_test();
    let intake = intake_of(&rig.rig.session);
    let wav = rig.rig.tmp.write("sep.wav", &l1_wav());
    let hash = SourceHash(*blake3::hash(&l1_wav()).as_bytes());
    let sources = rig.folder().join("sources");
    let stop = fs.stop(Op::CreateNew, &format!("{}.tmp", file_name(&l1_wav())));

    let slot = start_place(&mut rig.rig.session, job(&intake, &wav));
    stop.wait_arrived();
    let locked = is_folder_locked(&sources);
    let held = holds.holds_source(&hash);
    stop.release();
    let result = finish_place(&mut rig.rig.session, &slot);

    assert!(locked);
    assert!(held);
    assert!(!is_folder_locked(&sources));
    assert_eq!(result.err(), None);
    assert!(!holds.holds_source(&hash), "結果を捨てた後");
}

// ---- 分離の一時ファイル ----

#[test]
fn f223_separation_files_are_named_apart_in_the_session_and_held_until_returned() {
    let mut rig = AutosaveRig::new();
    let holds = rig.rig.session.source_holds_for_test();
    let intake = intake_of(&rig.rig.session);
    let sources = rig.folder().join("sources");

    let input = intake.separation_file();
    let output = intake.clone().separation_file();

    assert_ne!(input.path(), output.path());
    for file in [&input, &output] {
        assert_eq!(file.path().parent(), Some(sources.as_path()));
        let name = file.path().file_name().and_then(|name| name.to_str());
        assert!(name.is_some_and(is_separation_file_name), "{name:?}");
        assert!(holds.holds_file(file.path()));
        assert!(!file.path().exists(), "ファイルは作らない");
    }
    assert!(!sources.exists(), "フォルダも作らない");
    let path = input.path().to_path_buf();
    drop(input);
    assert!(!holds.holds_file(&path), "返した後");
    assert!(holds.holds_file(output.path()));

    assert_eq!(intake.create_folder().map_err(|error| error.kind()), Ok(()));
    assert!(sources.is_dir());
}

// ---- 登録簿の写し ----

#[track_caller]
fn assert_place(rig: &Rig, hash: &SourceHash, path: &Path, generated: bool, missing: bool) {
    assert_eq!(
        rig.session.registered_place_for_test(hash),
        Some(RegisteredPlace {
            path: path.to_path_buf(),
            generated,
            missing,
        })
    );
}

#[test]
fn f223_the_copy_of_the_registry_follows_every_change_of_it() {
    let g = generated_project();
    let project_file = source_in(&g.project, &l1_wav());
    std::fs::remove_file(&project_file).unwrap();
    let mut rig = AutosaveRig::new();

    // 開いて差し替えた (`install`)
    rig.rig.open(&g.project);
    assert_place(&rig.rig, &g.hash, &project_file, true, true);

    // 再リンク
    let d = rig.rig.tmp.write("other/d.wav", &l1_wav());
    relink(&mut rig.rig, g.hash, &d);
    assert_place(&rig.rig, &g.hash, &d, true, false);

    // 保存で読む場所を替える (`move_sources`)
    rig.rig.save(&g.project);
    assert_place(&rig.rig, &g.hash, &project_file, true, false);

    // 新規
    assert!(rig.rig.session.new_project());
    assert_eq!(rig.rig.session.registered_place_for_test(&g.hash), None);

    // 読み込み
    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &d);
    assert_place(&rig.rig, &g.hash, &d, false, false);

    // 分離の結果の取り込み
    drop(place_l1(&mut rig.rig));
    let own = source_in(&rig.folder(), &l1_wav());
    assert_place(&rig.rig, &g.hash, &own, true, false);

    // 分離の結果の新しい登録
    assert!(rig.rig.session.new_project());
    drop(place_l1(&mut rig.rig));
    assert_place(&rig.rig, &g.hash, &own, true, false);
}

// ---- ふつうの読み込み ----

/// `generated_project` を開いたセッション。
fn reader() -> (Generated, Rig, PathBuf) {
    let g = generated_project();
    let mut rig = Rig::new();
    rig.open(&g.project);
    let user = rig.tmp.write("u.wav", &l1_wav());
    (g, rig, user)
}

#[test]
fn f223_loading_the_same_content_replaces_the_place_of_a_marked_source_whose_file_is_gone() {
    let (g, mut rig, user) = reader();
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &user);

    assert_eq!(place_of(&rig, &g.hash), user);
    assert_eq!(
        registered_generated_mark(&rig, &g.hash),
        Some(generated_mark())
    );
    // 追加を戻しても、読む場所を替えた変更は残る
    assert!(rig.session.undo());
    assert!(rig.session.is_dirty());
    assert!(rig.session.redo());

    rig.save(&g.project);

    assert_reopens_with_the_sound(&g.project, &g.hash);
}

#[test]
fn f223_loading_the_same_content_keeps_the_place_of_a_marked_source_in_use() {
    let (g, mut rig, user) = reader();

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &user);

    assert_eq!(rig.track_count(), 2);
    assert_eq!(place_of(&rig, &g.hash), source_in(&g.project, &l1_wav()));
    assert!(rig.session.undo());
    assert!(!rig.session.is_dirty());
}

#[test]
fn f223_a_source_referenced_only_by_a_version_to_redo_keeps_its_place() {
    let (g, mut rig, user) = reader();
    assert!(rig.session.undo());
    assert_eq!(rig.track_count(), 0);

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &user);

    assert_eq!(place_of(&rig, &g.hash), source_in(&g.project, &l1_wav()));
}

#[test]
fn f223_loading_the_same_content_replaces_the_place_of_a_marked_source_no_version_uses() {
    let mut rig = AutosaveRig::new();
    let accepted = place_l1(&mut rig.rig);
    let hash = accepted.source.hash;
    drop(accepted);
    assert!(source_in(&rig.folder(), &l1_wav()).exists());
    let user = rig.rig.tmp.write("u.wav", &l1_wav());
    let relinks = rig.rig.session.relink_count_for_test();

    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &user);

    assert_eq!(place_of(&rig.rig, &hash), user);
    assert_eq!(rig.rig.session.relink_count_for_test(), relinks + 1);
    assert_eq!(
        registered_generated_mark(&rig.rig, &hash),
        Some(generated_mark())
    );
}

#[test]
fn f223_a_pending_addition_of_the_source_keeps_its_place() {
    let mut rig = AutosaveRig::new();
    rig.rig.add_track(&[0.25]);
    let accepted = place_l1(&mut rig.rig);
    let hash = accepted.source.hash;
    let user = rig.rig.tmp.write("u.wav", &l1_wav());
    assert!(rig.rig.session.begin_transaction());
    assert!(!rig.rig.session.apply(addition(hash)), "追加は保留する");

    load_and_wait(&mut rig.rig.session, TrackRole::CoverVocal, &user);

    assert_eq!(
        place_of(&rig.rig, &hash),
        source_in(&rig.folder(), &l1_wav())
    );
}

#[test]
fn f223_the_existence_is_checked_by_the_worker_and_holds_only_for_the_checked_place() {
    let g = generated_project();
    let project_file = source_in(&g.project, &l1_wav());
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.open(&g.project);
    std::fs::remove_file(&project_file).unwrap();
    let user = rig.tmp.write("u.wav", &l1_wav());
    let other = rig.tmp.write("other.wav", &l1_wav());
    let stop = fs.stop(Op::Exists, project_file.to_str().unwrap());

    rig.session
        .start_load(TrackRole::CoverVocal, user.to_path_buf());
    stop.wait_arrived();
    let replaced =
        rig.session
            .registry_mut_for_test()
            .set_place(&g.hash, &project_file, other.clone());
    stop.release();
    wait_idle(&mut rig.session);

    assert!(replaced);
    assert_eq!(place_of(&rig, &g.hash), other);
    assert!(
        !fs.called_from(Op::Exists, project_file.to_str().unwrap())
            .contains(&std::thread::current().id())
    );
}

#[test]
fn f223_loading_the_same_content_keeps_the_place_of_a_source_without_a_mark() {
    let mut rig = Rig::new();
    let (first, _) = rig.add_file("a.wav", &l1_wav());
    let hash = l1_hash(&rig);
    std::fs::remove_file(&first).unwrap();
    // どの版も使わない状態にする (印のない音源は、それでも読む場所を替えない)
    assert!(rig.session.undo());
    rig.add_track(&[0.25]);
    let user = rig.tmp.write("u.wav", &l1_wav());

    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &user);

    assert_eq!(place_of(&rig, &hash), first);
}

#[test]
fn f223_loading_the_file_already_read_changes_nothing() {
    let (g, mut rig, user) = reader();
    // どの版も使わない状態にして、読む場所を `user` にする
    assert!(rig.session.undo());
    rig.add_track(&[0.25]);
    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &user);
    assert_eq!(place_of(&rig, &g.hash), user);

    // 使わない状態に戻して、同じファイルを読み込む (大文字・小文字の違いは同じファイル)
    for again in [user.clone(), user.with_file_name("U.WAV")] {
        let label = again.display().to_string();
        assert!(rig.session.undo(), "{label}");
        rig.add_track(&[0.5]);
        let relinks = rig.session.relink_count_for_test();

        load_and_wait(&mut rig.session, TrackRole::CoverVocal, &again);

        assert_eq!(rig.session.relink_count_for_test(), relinks, "{label}");
        assert_eq!(place_of(&rig, &g.hash), user, "{label}");
    }
}
