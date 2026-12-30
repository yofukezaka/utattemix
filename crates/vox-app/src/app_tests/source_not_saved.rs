//! 中に置く音源をプロジェクトに入れられなかったときの、文と続きの操作の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-28-f223-project-sources.md` の検証項目 T8)。
//!
//! 中に置く音源は画面の操作では作れないので、別のセッションで保存したプロジェクトの `project.json` に印を書き、
//! `sources\` に WAV を置いてから開く。 開いた後にそのファイルを消すと、次の保存で写せない。 期待値は literal で書く。

use vox_core::test_doubles::project_fs::ScriptFs;
use vox_core::{Command, SourceHash, TrackId, ViewSettings};

use super::edit_during_save::{Entrance, SAVE, stayed};
use super::project::{CONFIRM, poll_until};
use super::*;

pub(super) const LEAD_MESSAGE: &str = "「lead」の音声をプロジェクトに入れられませんでした。 音声のファイルが見つからないか、読み込めないか、内容が変わっています。 ほかの内容は保存しました。";
const CHORUS_MESSAGE: &str = "「chorus」の音声をプロジェクトに入れられませんでした。 音声のファイルが見つからないか、読み込めないか、内容が変わっています。 ほかの内容は保存しました。";
const INST_MESSAGE: &str = "「inst」の音声をプロジェクトに入れられませんでした。 音声のファイルが見つからないか、読み込めないか、内容が変わっています。 ほかの内容は保存しました。";

/// 続きの操作の入口のすべて。
const ENTRANCES: [Entrance; 5] = [
    Entrance::New,
    Entrance::Open,
    Entrance::Recent,
    Entrance::MenuQuit,
    Entrance::WindowClose,
];

fn lead_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &[0, 8192, -8192, 0])
}

fn chorus_wav() -> Vec<u8> {
    wav_pcm16(1, 44100, &[0, 4096, -4096, 0])
}

/// 画面を通さず、別のセッションで `tracks` の (役割, ファイル名, 中身) を順に読み込んで `<root>\p.voxproj` に保存し、
/// すべての音源を中に置く音源にする。 保存先と、`sources\` に置いたファイル (初めて使う順) を返す。
pub(super) fn generated_project(
    root: &Path,
    tracks: &[(TrackRole, &str, Vec<u8>)],
) -> (PathBuf, Vec<(SourceHash, PathBuf)>) {
    let config = SessionConfig {
        cache_dir: root.join("helper-cache"),
        output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
        settings_dir: root.join("helper-settings"),
        models_dir: root.join("helper-models"),
        model_transport: vox_core::test_doubles::model_transport::FakeTransport::new(),
        auto_analyze: false,
        ..SessionConfig::default()
    };
    let mut session = Session::new(config);
    let mut sources: Vec<(SourceHash, Vec<u8>)> = Vec::new();
    for (role, name, bytes) in tracks {
        let file = root.join(name);
        std::fs::write(&file, bytes).unwrap();
        session.start_load(*role, file);
        poll_until(&mut session, |session| !session.has_running_jobs());
        let hash = session.document().tracks().last().unwrap().source;
        if !sources.iter().any(|(known, _)| *known == hash) {
            sources.push((hash, bytes.clone()));
        }
    }
    assert!(session.save_project(
        root.join("p"),
        ViewSettings::default(),
        root.to_path_buf(),
        false
    ));
    poll_until(&mut session, |session| !session.is_saving());
    session.cancel_all_and_wait();

    let dir = root.join("p.voxproj");
    let mut json = std::fs::read_to_string(dir.join("project.json")).unwrap();
    std::fs::create_dir_all(dir.join("sources")).unwrap();
    let mark = format!(
        "\"generated\": {{\"from\": \"{}\", \"model\": \"unknown-model-v99\"}}",
        "bb".repeat(32)
    );
    let placed = sources
        .into_iter()
        .map(|(hash, bytes)| {
            let entry = json.find(&format!("\"hash\": \"{hash}\"")).unwrap();
            let at = entry + json[entry..].find("\"generated\": null").unwrap();
            json.replace_range(at..at + "\"generated\": null".len(), &mark);
            let file = dir.join("sources").join(format!("{hash}.wav"));
            std::fs::write(&file, bytes).unwrap();
            (hash, file)
        })
        .collect();
    std::fs::write(dir.join("project.json"), json).unwrap();
    (dir, placed)
}

/// `dir` のプロジェクトを、ダイアログを通さずに開いて、終わるのを待つ。
fn open_generated(fixture: &mut Fixture, dir: PathBuf) {
    assert!(fixture.session_mut().open_project(dir).is_some());
    fixture.wait_jobs_and_reopen();
}

/// 中に置く音源の `tracks` のプロジェクトを開いた後に、音源のファイルをすべて消した場面。
fn removed_sources_scene(label: &str, tracks: &[(TrackRole, &str, Vec<u8>)]) -> Fixture {
    let mut fixture = Fixture::new(label);
    let (dir, sources) = generated_project(fixture.tmp.path(), tracks);
    open_generated(&mut fixture, dir);
    for (hash, file) in &sources {
        assert_eq!(fixture.session().missing_source(hash), None, "前提: 開けた");
        std::fs::remove_file(file).unwrap();
    }
    fixture
}

/// 「other」(音量 2 dB) を保存してから、中に置く音源の `lead` があるプロジェクトを開いて、音量を -3 dB にした場面。
/// 音源のファイルは `file_state` のとおりにする。
pub(super) fn lead_scene(label: &str, file_state: LeadFile) -> (Fixture, Arc<ScriptFs>) {
    let fs = ScriptFs::new();
    let mut fixture = Fixture::with_fs(label, Arc::clone(&fs));
    fixture.load_a();
    fixture.set_volume(2.0);
    fixture.save_as("other");
    let tracks = [(TrackRole::CoverVocal, "lead.wav", lead_wav())];
    let (dir, sources) = generated_project(fixture.tmp.path(), &tracks);
    let (hash, file) = sources[0].clone();
    if file_state == LeadFile::MissingBeforeOpening {
        std::fs::remove_file(&file).unwrap();
    }
    open_generated(&mut fixture, dir);
    let missing = fixture.session().missing_source(&hash).is_some();
    assert_eq!(
        missing,
        file_state == LeadFile::MissingBeforeOpening,
        "前提: 参照切れかどうか"
    );
    if file_state == LeadFile::RemovedAfterOpening {
        std::fs::remove_file(&file).unwrap();
    }
    fixture.set_volume(-3.0);
    (fixture, fs)
}

/// `lead` の音源のファイルの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeadFile {
    /// そのまま。 保存できる。
    Kept,
    /// 開いた後に消えた。 保存で写せない。
    RemovedAfterOpening,
    /// 初めから参照切れ。
    MissingBeforeOpening,
}

/// Ctrl+S で保存して、終わるのを待つ。
fn save(fixture: &mut Fixture) {
    fixture.ctrl_s();
    fixture.wait_saved();
    fixture.harness.run_steps(3);
}

/// 入口の操作を始め、確認で「保存する」を選んで、保存と続きの描画を済ませる。
#[track_caller]
fn save_before(fixture: &mut Fixture, entrance: Entrance) {
    fixture.choose_entrance(entrance);
    assert!(fixture.has_label(CONFIRM), "{entrance:?}: 始めの確認");
    fixture.click_button(SAVE);
    fixture.wait_saved();
    fixture.harness.run_steps(5);
}

// ---- 文 ----

#[test]
fn f223_t8_a_source_that_cannot_be_put_in_the_project_is_shown() {
    let (mut fixture, _fs) = lead_scene("sns-message", LeadFile::RemovedAfterOpening);

    save(&mut fixture);

    assert_eq!(fixture.error_messages(), [LEAD_MESSAGE]);
    assert!(fixture.has_label(LEAD_MESSAGE), "ウィンドウに出る");
    assert!(!fixture.session().is_dirty(), "保存はできた");
}

#[test]
fn f223_t8_a_shared_source_is_named_after_the_track_shown_at_the_top() {
    let mut fixture = removed_sources_scene(
        "sns-shared",
        &[
            (TrackRole::CoverVocal, "lead.wav", lead_wav()),
            (TrackRole::Karaoke, "inst.wav", lead_wav()),
        ],
    );
    let names: Vec<&str> = fixture
        .session()
        .document()
        .tracks()
        .iter()
        .map(|track| track.name.as_str())
        .collect();
    assert_eq!(names, ["lead", "inst"], "前提: ドキュメントの順");

    save(&mut fixture);

    assert_eq!(fixture.error_messages(), [INST_MESSAGE]);
}

#[test]
fn f223_t8_each_source_is_shown_once() {
    let mut fixture = removed_sources_scene(
        "sns-two",
        &[
            (TrackRole::CoverVocal, "lead.wav", lead_wav()),
            (TrackRole::CoverVocal, "chorus.wav", chorus_wav()),
        ],
    );

    save(&mut fixture);

    assert_eq!(fixture.error_messages(), [LEAD_MESSAGE, CHORUS_MESSAGE]);
}

#[test]
fn f223_t8_a_source_of_a_removed_track_is_named_after_the_track_that_used_it() {
    let (mut fixture, _fs) = lead_scene("sns-removed", LeadFile::RemovedAfterOpening);
    assert!(
        fixture
            .session_mut()
            .apply(Command::RemoveTrack { track: TrackId(1) })
    );
    fixture.harness.run();

    save(&mut fixture);

    assert_eq!(fixture.error_messages(), [LEAD_MESSAGE]);
}

// ---- 続きの操作 ----

#[test]
fn f223_t8_the_operation_after_the_save_stops_and_goes_on_the_second_time() {
    for entrance in ENTRANCES {
        let (mut fixture, _fs) = lead_scene("sns-stop", LeadFile::RemovedAfterOpening);

        save_before(&mut fixture, entrance);

        assert!(!fixture.session().is_dirty(), "{entrance:?}: 保存はできた");
        assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{entrance:?}");
        assert!(!fixture.has_label(CONFIRM), "{entrance:?}");
        assert_eq!(fixture.progress(), stayed(-3.0), "{entrance:?}: 進まない");

        fixture.choose_entrance(entrance);

        assert!(!fixture.has_label(CONFIRM), "{entrance:?}: 確認なし");
        fixture.assert_went_on(entrance);
        assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{entrance:?}");
    }
}

#[test]
fn f223_t8_closing_during_the_save_stays_open_and_closes_the_second_time() {
    for entrance in [Entrance::WindowClose, Entrance::MenuQuit] {
        // 続きの操作のない保存と、「新規」の確認の「保存する」で始めた保存
        for after_confirm in [false, true] {
            let what = format!("{entrance:?} {after_confirm}");
            let (mut fixture, fs) = lead_scene("sns-closing", LeadFile::RemovedAfterOpening);
            let stop = if after_confirm {
                fixture.save_then(&fs, Entrance::New)
            } else {
                fixture.start_plain_save(&fs)
            };
            fixture.choose_entrance(entrance);
            assert_eq!(fixture.progress(), stayed(-3.0), "{what}: 保存の最中");

            fixture.finish_save(&stop);
            fixture.harness.run_steps(5);

            assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{what}");
            assert!(!fixture.has_label(CONFIRM), "{what}");
            assert_eq!(fixture.progress(), stayed(-3.0), "{what}: 閉じない");

            fixture.choose_entrance(entrance);

            fixture.assert_went_on(entrance);
        }
    }
}

#[test]
fn f223_t8_an_edit_during_the_save_is_asked_only_when_the_operation_is_chosen_again() {
    for entrance in ENTRANCES {
        let (mut fixture, fs) = lead_scene("sns-edit", LeadFile::RemovedAfterOpening);
        let stop = fixture.save_then(&fs, entrance);
        fixture.set_volume(-6.0);

        fixture.finish_save(&stop);
        fixture.harness.run_steps(5);

        assert_eq!(fixture.error_messages(), [LEAD_MESSAGE], "{entrance:?}");
        assert!(!fixture.has_label(CONFIRM), "{entrance:?}: 確認は出ない");
        assert_eq!(fixture.progress(), stayed(-6.0), "{entrance:?}: 進まない");

        fixture.choose_entrance(entrance);

        assert!(fixture.has_label(CONFIRM), "{entrance:?}: 確認が出る");
        assert_eq!(fixture.progress(), stayed(-6.0), "{entrance:?}");
    }
}

#[test]
fn f223_t8_a_source_missing_from_the_start_is_not_shown_and_the_operation_goes_on() {
    for entrance in ENTRANCES {
        let (mut fixture, _fs) = lead_scene("sns-missing", LeadFile::MissingBeforeOpening);

        save_before(&mut fixture, entrance);

        assert_eq!(
            fixture.error_messages(),
            Vec::<String>::new(),
            "{entrance:?}"
        );
        fixture.assert_went_on(entrance);
    }
}

#[test]
fn f223_t8_the_operation_goes_on_when_every_source_is_put_in_the_project() {
    for entrance in ENTRANCES {
        let (mut fixture, _fs) = lead_scene("sns-kept", LeadFile::Kept);

        save_before(&mut fixture, entrance);

        assert_eq!(
            fixture.error_messages(),
            Vec::<String>::new(),
            "{entrance:?}"
        );
        fixture.assert_went_on(entrance);
    }
}
