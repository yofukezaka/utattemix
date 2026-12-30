//! 中に置く音源 (f223) の、保存と開くのテスト。 読む場所の付け替えと、写せなかった音源の出来事を含む。
//! ファイルの写し方そのものは vox-io のテスト。 同期は `StopHandle` と `poll` で取り、時間では待たない。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use vox_model::{Document, SourceHash};
use vox_testkit::wav_f32;

use crate::project_tests::{
    Rig, RigOptions, generated_mark, generated_mark_json, opened, project_events, read_json,
    registered_generated_mark, rewrite_json, save_failed, saved, saved_generated_mark,
    write_generated_mark,
};
use crate::test_doubles::project_fs::{Op, ScriptFs};
use crate::test_support::{L1_SAMPLES, WAIT_LIMIT, blake3_hex, l1_wav, load_and_wait};
use crate::{Command, JobKind, MissingKind, SaveError, Seconds, SessionEvent, TrackId, TrackRole};

// ---- 治具 ----

/// `bytes` の内容の、中に置く音源のファイルの名前。
pub(crate) fn file_name(bytes: &[u8]) -> String {
    format!("{}.wav", blake3_hex(bytes))
}

/// `dir` の中に置く、`bytes` の内容の音源の場所。
pub(crate) fn source_in(dir: &Path, bytes: &[u8]) -> PathBuf {
    dir.join("sources").join(file_name(bytes))
}

pub(crate) fn put_source(dir: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(dir.join("sources")).unwrap();
    std::fs::write(source_in(dir, bytes), bytes).unwrap();
}

/// `l1_wav` と大きさが同じで、最後の 1 バイトだけが違う内容。
pub(crate) fn corrupted() -> Vec<u8> {
    let mut bytes = l1_wav();
    *bytes.last_mut().unwrap() ^= 1;
    bytes
}

/// `l1_wav` の音源に印があり、そのファイルが `sources\` だけにあるプロジェクト。
pub(crate) struct Generated {
    pub(crate) writer: Rig,
    pub(crate) project: PathBuf,
    pub(crate) hash: SourceHash,
}

/// `l1_wav` のトラック 1 本のプロジェクトを作る。
pub(crate) fn generated_project() -> Generated {
    generated_project_with(false)
}

/// `second` が真なら、印のない別の音源 (0.25 の 1 サンプル) のトラックが続く。
pub(crate) fn generated_project_with(second: bool) -> Generated {
    let mut writer = Rig::new();
    let (original, _) = writer.add_file("a.wav", &l1_wav());
    let hash = writer.session.document().tracks()[0].source;
    if second {
        writer.add_track(&[0.25]);
    }
    writer.save(&writer.dir("m"));
    let project = writer.dir("m.voxproj");
    write_generated_mark(&project, &hash);
    std::fs::create_dir_all(project.join("sources")).unwrap();
    std::fs::copy(&original, source_in(&project, &l1_wav())).unwrap();
    std::fs::remove_file(&original).unwrap();
    Generated {
        writer,
        project,
        hash,
    }
}

/// `fs` を使うセッション。
pub(crate) fn rig_with(fs: &Arc<ScriptFs>) -> Rig {
    Rig::with(RigOptions {
        fs: Some(fs.clone()),
        ..RigOptions::default()
    })
}

/// `project` を新しいセッションで開いたもの。
fn open_new(project: &Path) -> Rig {
    let mut rig = Rig::new();
    let events = rig.open(project);
    assert_eq!(project_events(&events), vec![opened(project)]);
    rig
}

/// 登録簿の `hash` の読む場所。
pub(crate) fn place_of(rig: &Rig, hash: &SourceHash) -> PathBuf {
    rig.session
        .registry()
        .get(hash)
        .expect("登録簿にある")
        .path
        .clone()
}

/// 1 本目のトラックだけを先頭から再生して、左の 4 フレームを読む。
pub(crate) fn sound(rig: &mut Rig) -> Vec<f32> {
    rig.session.stop();
    rig.session.seek(Seconds(0.0));
    if rig.track_count() > 1 {
        assert!(rig.session.apply(Command::SetSolo {
            track: TrackId(1),
            on: true,
        }));
    }
    rig.session.play();
    rig.session.wait_audio_idle();
    rig.read(4).0
}

/// 再リンクして、ジョブが終わるのを待つ。
pub(crate) fn relink(rig: &mut Rig, hash: SourceHash, path: &Path) {
    let started = rig.session.start_relink(hash, path.to_path_buf());
    assert!(started.is_some(), "再リンクのジョブを始められる");
    let deadline = Instant::now() + WAIT_LIMIT;
    while rig
        .session
        .jobs()
        .iter()
        .any(|job| job.kind == JobKind::Relink)
    {
        rig.session.poll();
        assert!(Instant::now() < deadline, "再リンクが終わらない");
        std::thread::yield_now();
    }
    assert_eq!(rig.session.missing_source(&hash), None);
}

fn not_saved(source: SourceHash, document: &Arc<Document>) -> SessionEvent {
    SessionEvent::ProjectSourceNotSaved {
        source,
        document: Arc::clone(document),
    }
}

/// `dir` の下のすべてのファイルの (相対パス, 中身)。 並べ替え済み。
pub(crate) fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn collect(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).unwrap().to_path_buf();
                out.push((relative, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    collect(dir, dir, &mut out);
    out.sort();
    out
}

/// 保存した `project.json` の、`hash` の音源の `path`。
fn saved_path(dir: &Path, hash: &SourceHash) -> Value {
    read_json(dir, "project.json")["sources"]
        .as_array()
        .expect("sources は配列")
        .iter()
        .find(|source| source["hash"] == hash.to_string())
        .expect("ソースがある")["path"]
        .clone()
}

// ---- 開く ----

#[test]
fn f223_t2_a_generated_source_is_opened_from_the_sources_folder() {
    let g = generated_project();

    let mut rig = open_new(&g.project);

    assert_eq!(rig.session.registry().missing(&g.hash), None);
    assert_eq!(place_of(&rig, &g.hash), source_in(&g.project, &l1_wav()));
    assert_eq!(
        registered_generated_mark(&rig, &g.hash),
        Some(generated_mark())
    );
    assert_eq!(sound(&mut rig), L1_SAMPLES);
    rig.save(&rig.dir("out"));
    assert_eq!(
        saved_path(&rig.dir("out.voxproj"), &g.hash),
        json!(format!("sources\\{}.wav", blake3_hex(&l1_wav())))
    );
}

#[test]
fn f223_t3_a_moved_and_renamed_project_opens_with_the_same_sound() {
    let g = generated_project();
    let moved = g.writer.dir("elsewhere").join("renamed.voxproj");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&g.project, &moved).unwrap();

    let mut rig = open_new(&moved);

    assert_eq!(rig.session.registry().missing(&g.hash), None);
    assert_eq!(place_of(&rig, &g.hash), source_in(&moved, &l1_wav()));
    assert_eq!(sound(&mut rig), L1_SAMPLES);
}

#[test]
fn f223_the_folder_to_look_in_is_made_absolute() {
    let g = generated_project();
    let roundabout = g.writer.dir("nowhere").join("..").join("m.voxproj");
    let mut rig = Rig::new();

    rig.open(&roundabout);

    assert_eq!(rig.session.registry().missing(&g.hash), None);
    assert_eq!(place_of(&rig, &g.hash), source_in(&g.project, &l1_wav()));
}

/// 候補のフォルダの音源のファイルの状態。
#[derive(Debug, Clone, Copy)]
enum Candidate {
    Absent,
    Correct,
    Corrupt,
    Unreadable,
}

/// 開いた後の、中に置く音源の状態。 数は候補の番号。
#[derive(Debug, Clone, Copy)]
enum Opened {
    Ready(usize),
    NotFound(usize),
    HashMismatch(usize),
    Unreadable(usize),
}

#[test]
fn f223_the_candidates_are_tried_in_order_and_the_first_usable_one_is_read() {
    use Candidate::{Absent, Correct, Corrupt, Unreadable};

    let cases = [
        ([Absent, Correct], Opened::Ready(1)),
        ([Corrupt, Correct], Opened::Ready(1)),
        ([Unreadable, Correct], Opened::Ready(1)),
        ([Correct, Correct], Opened::Ready(0)),
        ([Absent, Absent], Opened::NotFound(0)),
        ([Absent, Corrupt], Opened::HashMismatch(1)),
        ([Corrupt, Absent], Opened::HashMismatch(0)),
        ([Unreadable, Corrupt], Opened::Unreadable(0)),
        ([Corrupt, Unreadable], Opened::HashMismatch(0)),
    ];
    let g = generated_project();
    for (number, (states, expected)) in cases.into_iter().enumerate() {
        let fs = ScriptFs::new();
        let dirs: Vec<PathBuf> = (0..2)
            .map(|index| g.writer.dir(&format!("case{number}-{index}")))
            .collect();
        for (dir, state) in dirs.iter().zip(states) {
            match state {
                Absent => {}
                Correct => put_source(dir, &l1_wav()),
                Corrupt => {
                    put_source(dir, &l1_wav());
                    std::fs::write(source_in(dir, &l1_wav()), corrupted()).unwrap();
                }
                Unreadable => {
                    put_source(dir, &l1_wav());
                    let place = source_in(dir, &l1_wav());
                    fs.fail(
                        Op::OpenRead,
                        place.to_str().unwrap(),
                        io::ErrorKind::PermissionDenied,
                        u64::MAX,
                    );
                }
            }
        }
        let places: Vec<PathBuf> = dirs.iter().map(|dir| source_in(dir, &l1_wav())).collect();
        let mut rig = rig_with(&fs);

        rig.session
            .open_project_with_source_dirs_for_test(g.project.clone(), dirs);
        rig.wait_open();

        let (place, missing) = match expected {
            Opened::Ready(index) => (&places[index], None),
            Opened::NotFound(index) => (
                &places[0],
                Some(MissingKind::NotFound {
                    path: places[index].clone(),
                }),
            ),
            Opened::HashMismatch(index) => (
                &places[0],
                Some(MissingKind::HashMismatch {
                    path: places[index].clone(),
                }),
            ),
            Opened::Unreadable(index) => (
                &places[0],
                Some(MissingKind::Unreadable {
                    path: places[index].clone(),
                }),
            ),
        };
        let label = format!("{states:?}");
        assert_eq!(&place_of(&rig, &g.hash), place, "{label}");
        assert_eq!(
            rig.session.registry().missing(&g.hash),
            missing.as_ref(),
            "{label}"
        );
        assert_eq!(
            registered_generated_mark(&rig, &g.hash),
            Some(generated_mark()),
            "{label}"
        );
    }
}

#[test]
fn f223_every_candidate_is_in_use_while_the_project_is_being_opened() {
    let g = generated_project();
    let dirs = vec![g.writer.dir("first"), g.writer.dir("second")];
    put_source(&dirs[0], &l1_wav());
    let places: Vec<PathBuf> = dirs.iter().map(|dir| source_in(dir, &l1_wav())).collect();
    let fs = ScriptFs::new();
    let stop = fs.stop(Op::OpenRead, places[0].to_str().unwrap());
    let mut rig = rig_with(&fs);

    rig.session
        .open_project_with_source_dirs_for_test(g.project.clone(), dirs);
    stop.wait_arrived();
    let in_use: Vec<bool> = places
        .iter()
        .map(|place| rig.session.files_in_use().is_same_place(place, &[]))
        .collect();
    stop.release();
    rig.wait_open();

    assert_eq!(in_use, vec![true, true]);
}

// ---- 保存と読む場所 ----

#[test]
fn f223_t4_save_as_makes_a_folder_that_opens_alone_and_leaves_the_old_one_unchanged() {
    let g = generated_project();
    let mut rig = open_new(&g.project);
    let before = tree(&g.project);
    let out = rig.dir("out.voxproj");

    assert_eq!(rig.save(&out), vec![saved(&out)]);

    assert_eq!(tree(&g.project), before);
    assert_eq!(place_of(&rig, &g.hash), source_in(&out, &l1_wav()));
    std::fs::remove_dir_all(&g.project).unwrap();
    assert_eq!(sound(&mut rig), L1_SAMPLES);
    assert_eq!(rig.save(&out), vec![saved(&out)]);
    let mut reader = open_new(&out);
    assert_eq!(reader.session.registry().missing(&g.hash), None);
    assert_eq!(sound(&mut reader), L1_SAMPLES);
}

#[test]
fn f223_t5_a_source_already_in_the_destination_is_not_copied_again() {
    let g = generated_project();
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.open(&g.project);
    let tmp_name = format!("{}.tmp", file_name(&l1_wav()));
    let copies = || {
        (
            fs.count(Op::CreateNew, &tmp_name),
            fs.count(Op::Rename, &tmp_name),
        )
    };
    let out = rig.dir("out.voxproj");

    assert_eq!(rig.save(&g.project), vec![saved(&g.project)]);
    assert_eq!(copies(), (0, 0));
    assert_eq!(rig.save(&out), vec![saved(&out)]);
    assert_eq!(copies(), (1, 1));
    assert_eq!(place_of(&rig, &g.hash), source_in(&out, &l1_wav()));
    assert!(!rig.session.is_dirty());
    assert_eq!(rig.save(&out), vec![saved(&out)]);

    assert_eq!(copies(), (1, 1));
}

#[test]
fn f223_a_place_that_changed_during_the_save_is_not_replaced() {
    let g = generated_project();
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.open(&g.project);
    let stop = fs.stop(Op::Rename, "project.json.tmp");
    let out = rig.dir("out.voxproj");
    let other = rig.dir("other.wav");

    rig.start_save(&out, false);
    stop.wait_arrived();
    let from = place_of(&rig, &g.hash);
    let replaced = rig
        .session
        .registry_mut_for_test()
        .set_place(&g.hash, &from, other.clone());
    stop.release();
    let events = rig.wait_save();

    assert!(replaced, "読む場所を替えられる");
    assert_eq!(events, vec![saved(&out)]);
    assert_eq!(place_of(&rig, &g.hash), other);
}

#[test]
fn f223_t6_a_failed_save_keeps_the_place_and_the_next_save_succeeds() {
    let g = generated_project();
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.open(&g.project);
    fs.fail(
        Op::Rename,
        "project.json.tmp",
        io::ErrorKind::PermissionDenied,
        1,
    );
    let out = rig.dir("out.voxproj");

    assert_eq!(
        rig.save(&out),
        vec![save_failed(&out, SaveError::WriteFailed)]
    );
    assert_eq!(place_of(&rig, &g.hash), source_in(&g.project, &l1_wav()));
    assert_eq!(rig.save(&out), vec![saved(&out)]);

    assert_eq!(place_of(&rig, &g.hash), source_in(&out, &l1_wav()));
}

// ---- 参照切れと再リンク ----

#[test]
fn f223_t7_an_unusable_source_opens_as_missing_and_a_relink_and_save_repair_it() {
    #[derive(Debug, Clone, Copy)]
    enum Broken {
        Absent,
        Unreadable,
        Changed,
    }

    for broken in [Broken::Absent, Broken::Unreadable, Broken::Changed] {
        let g = generated_project_with(true);
        let place = source_in(&g.project, &l1_wav());
        let fs = ScriptFs::new();
        let expected = match broken {
            Broken::Absent => {
                std::fs::remove_file(&place).unwrap();
                MissingKind::NotFound {
                    path: place.clone(),
                }
            }
            Broken::Unreadable => {
                fs.fail(
                    Op::OpenRead,
                    &file_name(&l1_wav()),
                    io::ErrorKind::PermissionDenied,
                    u64::MAX,
                );
                MissingKind::Unreadable {
                    path: place.clone(),
                }
            }
            Broken::Changed => {
                std::fs::write(&place, corrupted()).unwrap();
                MissingKind::HashMismatch {
                    path: place.clone(),
                }
            }
        };
        let mut rig = rig_with(&fs);

        let events = rig.open(&g.project);

        assert_eq!(project_events(&events), vec![opened(&g.project)]);
        assert_eq!(rig.session.registry().missing(&g.hash), Some(&expected));
        assert_eq!(place_of(&rig, &g.hash), place, "{broken:?}");
        let other = rig.session.document().tracks()[1].source;
        assert_eq!(rig.session.registry().missing(&other), None, "{broken:?}");

        let copy = rig.tmp.write("other/a-copy.wav", &l1_wav());
        relink(&mut rig, g.hash, &copy);
        assert_eq!(rig.save(&g.project), vec![saved(&g.project)], "{broken:?}");

        assert_eq!(
            saved_generated_mark(&g.project, &g.hash),
            generated_mark_json(),
            "{broken:?}"
        );
        assert_eq!(std::fs::read(&place).ok(), Some(l1_wav()), "{broken:?}");
        let mut reader = open_new(&g.project);
        assert_eq!(reader.session.registry().missing(&g.hash), None);
        assert_eq!(sound(&mut reader), L1_SAMPLES, "{broken:?}");
    }
}

/// 再リンクしたファイルの壊し方。
#[derive(Debug, Clone, Copy)]
enum Damage {
    Removed,
    Unreadable,
    Changed,
}

/// 保存の前から保存先にある、同じ名前のファイル。
#[derive(Debug, Clone, Copy)]
enum Existing {
    None,
    Correct,
    Stale,
}

#[test]
fn f223_t8_an_unusable_relinked_file_is_reported_after_the_save_succeeds() {
    let damages = [Damage::Removed, Damage::Unreadable, Damage::Changed];
    let existings = [Existing::None, Existing::Correct, Existing::Stale];
    for (damage, existing) in damages
        .into_iter()
        .flat_map(|damage| existings.map(|existing| (damage, existing)))
    {
        let label = format!("{damage:?} {existing:?}");
        let g = generated_project();
        let place = source_in(&g.project, &l1_wav());
        std::fs::remove_file(&place).unwrap();
        let fs = ScriptFs::new();
        let mut rig = rig_with(&fs);
        rig.open(&g.project);
        let relinked = rig.tmp.write("other/d.wav", &l1_wav());
        relink(&mut rig, g.hash, &relinked);
        match damage {
            Damage::Removed => std::fs::remove_file(&relinked).unwrap(),
            Damage::Unreadable => fs.fail(
                Op::OpenRead,
                "d.wav",
                io::ErrorKind::PermissionDenied,
                u64::MAX,
            ),
            Damage::Changed => std::fs::write(&relinked, corrupted()).unwrap(),
        }
        let before = match existing {
            Existing::None => None,
            Existing::Correct => Some(l1_wav()),
            Existing::Stale => Some(corrupted()),
        };
        if let Some(bytes) = &before {
            std::fs::write(&place, bytes).unwrap();
        }
        rig.set_volume(-6.0);

        let events = rig.save(&g.project);

        assert_eq!(
            events,
            vec![
                saved(&g.project),
                not_saved(g.hash, rig.session.committed_document()),
            ],
            "{label}"
        );
        assert!(!rig.session.is_dirty(), "{label}");
        assert_eq!(place_of(&rig, &g.hash), relinked, "{label}");
        assert_eq!(std::fs::read(&place).ok(), before, "{label}");
        let mut reader = open_new(&g.project);
        assert_eq!(reader.volume(), -6.0, "{label}");
        let missing = match existing {
            Existing::None => Some(MissingKind::NotFound {
                path: place.clone(),
            }),
            Existing::Correct => None,
            Existing::Stale => Some(MissingKind::HashMismatch {
                path: place.clone(),
            }),
        };
        assert_eq!(
            reader.session.registry().missing(&g.hash),
            missing.as_ref(),
            "{label}"
        );
        assert_eq!(
            registered_generated_mark(&reader, &g.hash),
            Some(generated_mark()),
            "{label}"
        );
        if missing.is_none() {
            reader.set_volume(0.0);
            assert_eq!(sound(&mut reader), L1_SAMPLES, "{label}");
        }
    }
}

#[test]
fn f223_t8_each_source_removed_from_the_destination_is_reported_once() {
    let g = generated_project_with(true);
    let second_wav = wav_f32(1, 48000, &[0.25]);
    let second = g.writer.session.document().tracks()[1].source;
    write_generated_mark(&g.project, &second);
    let mut rig = Rig::new();
    put_source(&g.project, &second_wav);
    rig.open(&g.project);
    assert_eq!(rig.session.registry().missing(&second), None);
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    std::fs::remove_file(source_in(&g.project, &second_wav)).unwrap();
    rig.set_volume(-6.0);

    let events = rig.save(&g.project);

    let document = rig.session.committed_document();
    assert_eq!(
        events,
        vec![
            saved(&g.project),
            not_saved(g.hash, document),
            not_saved(second, document),
        ]
    );
    assert!(!rig.session.is_dirty());
    let reader = open_new(&g.project);
    assert_eq!(reader.volume(), -6.0);
    for (hash, bytes) in [(g.hash, l1_wav()), (second, second_wav)] {
        assert_eq!(
            reader.session.registry().missing(&hash),
            Some(&MissingKind::NotFound {
                path: source_in(&g.project, &bytes)
            })
        );
        assert_eq!(
            registered_generated_mark(&reader, &hash),
            Some(generated_mark())
        );
    }
}

#[test]
fn f223_t8_a_source_that_was_missing_from_the_start_is_not_reported() {
    let g = generated_project();
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    let mut rig = open_new(&g.project);
    rig.set_volume(-6.0);

    let events = rig.save(&g.project);

    assert_eq!(events, vec![saved(&g.project)]);
    assert_eq!(
        saved_path(&g.project, &g.hash),
        json!(format!("sources\\{}.wav", blake3_hex(&l1_wav())))
    );
}

/// 保存の出来事のうち、写せなかった音源の出来事の、版の中の 1 本目のトラックの名前。
fn reported_name(events: &[SessionEvent]) -> Option<String> {
    events.iter().find_map(|event| match event {
        SessionEvent::ProjectSourceNotSaved { document, .. } => {
            Some(document.tracks()[0].name.clone())
        }
        _ => None,
    })
}

#[test]
fn f223_t8_the_reported_version_is_the_current_one_or_the_newest_that_uses_the_source() {
    let g = generated_project();
    let mut rig = open_new(&g.project);
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    let out = rig.dir("out.voxproj");
    let rename = |rig: &mut Rig, name: &str| {
        assert!(rig.session.apply(Command::SetName {
            track: TrackId(1),
            name: name.to_string(),
        }));
    };
    rename(&mut rig, "renamed");

    // 今の版が使っていれば、今の版 (後ろに別の名前の版があっても)
    assert!(rig.session.undo());
    assert_eq!(reported_name(&rig.save(&out)), Some("a".to_string()));

    // 今の版にトラックがなければ、使っている版のうち位置が最も後ろのもの
    assert!(rig.session.redo());
    assert!(
        rig.session
            .apply(Command::RemoveTrack { track: TrackId(1) })
    );
    assert_eq!(reported_name(&rig.save(&out)), Some("renamed".to_string()));
}

#[test]
fn f223_t8_a_source_dropped_from_the_history_during_the_save_is_still_reported() {
    let g = generated_project();
    let fs = ScriptFs::new();
    let mut rig = rig_with(&fs);
    rig.open(&g.project);
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    // 音源は「やり直し」で戻れる版にだけ残る
    assert!(rig.session.undo());
    assert_eq!(rig.track_count(), 0);
    let stop = fs.stop(Op::Rename, "project.json.tmp");
    let out = rig.dir("out.voxproj");

    rig.start_save(&out, false);
    stop.wait_arrived();
    // 別の音源を読み込むと、「やり直し」の版はなくなる
    let other = rig.tmp.write("b.wav", &wav_f32(1, 48000, &[0.5]));
    load_and_wait(&mut rig.session, TrackRole::CoverVocal, &other);
    stop.release();
    let events = rig.wait_save();

    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0], saved(&out));
    assert_eq!(reported_name(&events), Some("a".to_string()));
}

// ---- 書き出し先の保護と、印のない音源 ----

#[test]
fn f223_t12_the_place_in_the_destination_is_in_use_after_the_save() {
    let g = generated_project();
    let mut rig = open_new(&g.project);
    let old = source_in(&g.project, &l1_wav());
    let out = rig.dir("out.voxproj");

    rig.save(&out);

    let files = rig.session.files_in_use();
    assert!(files.is_same_place(&source_in(&out, &l1_wav()), &[]));
    // 開いただけの場所は、読み込みにも再リンクにも使っていないので、替えた後は使用中でない
    assert!(!files.is_same_place(&old, &[]));
}

#[test]
fn f223_t12_a_relinked_file_stays_in_use_after_the_place_moves() {
    let g = generated_project();
    std::fs::remove_file(source_in(&g.project, &l1_wav())).unwrap();
    let mut rig = open_new(&g.project);
    let relinked = rig.tmp.write("other/d.wav", &l1_wav());
    relink(&mut rig, g.hash, &relinked);
    let out = rig.dir("out.voxproj");

    rig.save(&out);

    assert_eq!(place_of(&rig, &g.hash), source_in(&out, &l1_wav()));
    let files = rig.session.files_in_use();
    assert!(files.is_same_place(&relinked, &[]));
    assert!(files.is_same_place(&source_in(&out, &l1_wav()), &[]));
}

#[test]
fn f223_t12_a_source_without_a_mark_is_not_copied() {
    let mut rig = Rig::new();
    let (path, _) = rig.add_file("a.wav", &l1_wav());
    let hash = rig.session.document().tracks()[0].source;
    let out = rig.dir("out.voxproj");

    assert_eq!(rig.save(&out), vec![saved(&out)]);

    assert!(!out.join("sources").exists());
    assert_eq!(place_of(&rig, &hash), path);
    assert_eq!(saved_path(&out, &hash), json!(path.to_str().unwrap()));
}

#[test]
fn f223_the_place_in_the_destination_is_made_absolute() {
    let g = generated_project();
    let mut rig = open_new(&g.project);
    let roundabout = rig.dir("nowhere").join("..").join("out.voxproj");

    rig.save(&roundabout);

    assert_eq!(
        place_of(&rig, &g.hash),
        source_in(&rig.dir("out.voxproj"), &l1_wav())
    );
}

#[test]
fn f223_the_path_in_project_json_is_not_used_for_a_generated_source() {
    for in_sources in [true, false] {
        let g = generated_project();
        let place = source_in(&g.project, &l1_wav());
        // `path` の場所には、正しい内容のファイルがある
        let original = g.writer.tmp.write("original.wav", &l1_wav());
        rewrite_json(&g.project, "project.json", |project| {
            project["sources"][0]["path"] = json!(original.to_str().unwrap());
        });
        if !in_sources {
            std::fs::remove_file(&place).unwrap();
        }

        let rig = open_new(&g.project);

        let missing = (!in_sources).then(|| MissingKind::NotFound {
            path: place.clone(),
        });
        assert_eq!(
            rig.session.registry().missing(&g.hash),
            missing.as_ref(),
            "{in_sources}"
        );
        assert_eq!(place_of(&rig, &g.hash), place, "{in_sources}");
    }
}
