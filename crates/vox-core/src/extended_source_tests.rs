//! 延びた音源の保存済みのプロジェクトのテスト (feature doc f093 の `### 延びた音源のプロジェクト`、検証項目 P1〜P4)。
//!
//! 修正の前に保存したプロジェクトを、修正の後に開く流れを、本当の版の上げ下げと同じ手順で作る。
//! (1) 元の WAV の内容のハッシュの名前で、先頭 `SAVED_FRAMES` フレームだけの正しい `.pcm` を先に置く。 `.pcm` は、短い WAV を
//! 読み込んだ実際のキャッシュのファイルを写したもので、版の印などの形式は書かない。
//! (2) その状態で歌ってみたボーカルとして読み込み (音源は `SAVED_FRAMES` フレーム)、解析し、最後の音符を補正して保存する。
//! (3) キャッシュの空の別のセッションで開く。 元の WAV からデコードし直されるので、音源は `LOADED_FRAMES` フレームになる。
//! `project.json` のフレーム数だけを書き換える作り方では、解析が元の長さ全体を覆ったままになり、延びた部分が生まれない。
//! 期待値は literal。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use vox_engine::{PlaybackSegment, SegmentContent};
use vox_model::{AnalysisHash, Cents, FrameCount, SourceHash, VocalAnalysis};
use vox_testkit::{sine, wav_f32};

use crate::project_tests::{Rig, RigOptions, opened, project_events, saved};
use crate::test_support::{
    TempDir, WAIT_LIMIT, blake3_hex, config, load_and_wait, place_pcm, wait_idle,
};
use crate::{Command, Seconds, Session, SessionEvent, TrackId, TrackRole};

const RATE: u32 = 48_000;
const HOP: usize = 240;
/// 修正の前に保存した音源のフレーム数。 hop の倍数でなく、末尾まで有声。
const SAVED_FRAMES: usize = 48_017;
/// 修正の後に読み込む音源のフレーム数。
const LOADED_FRAMES: usize = 96_000;

/// 延びた音源の WAV の内容 (220 Hz の正弦波)。 先頭 `SAVED_FRAMES` フレームが、修正の前に読み込めた部分。
fn long_samples() -> Vec<f32> {
    sine(RATE, 220.0, 0.5, LOADED_FRAMES)
}

/// 先頭 `SAVED_FRAMES` フレームだけの WAV を、空のキャッシュで実際に読み込んで作った `.pcm` のバイト列。
fn short_pcm_bytes() -> Vec<u8> {
    let scratch = TempDir::new("extended-short");
    let mut session = Session::new(config(scratch.cache_dir()));
    session.wait_audio_idle();
    let path = scratch.write(
        "short.wav",
        &wav_f32(1, RATE, &long_samples()[..SAVED_FRAMES]),
    );
    load_and_wait(&mut session, TrackRole::CoverVocal, &path);
    session.wait_audio_idle();
    let names = scratch.pcm_files();
    assert_eq!(names.len(), 1, "短い WAV の .pcm が 1 つできる");
    let bytes = std::fs::read(scratch.pcm_dir().join(&names[0])).expect("できた .pcm を読む");
    // セッション (メモリマップを持つ) を一時フォルダより先に捨てる
    drop(session);
    bytes
}

/// 保存した `project.json` の、音源のフレーム数。
fn saved_source_frames(project_dir: &Path) -> u64 {
    let bytes = std::fs::read(project_dir.join("project.json")).expect("project.json を読む");
    let json: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    json["sources"][0]["frames"]
        .as_u64()
        .expect("音源のフレーム数")
}

/// トラックの解析結果の最後の音符の中心音高を 100 セント上げて (補正)、その後の解析結果を返す。
fn correct_last_note(session: &mut Session, track: TrackId) -> VocalAnalysis {
    let analysis = session.document().tracks()[0]
        .analysis
        .clone()
        .expect("読み込みの後に自動で解析する");
    let last = analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes().iter())
        .last()
        .expect("音符がある")
        .clone();
    assert!(session.apply(Command::SetNoteCenters {
        track,
        centers: vec![(last.id, Cents(last.center.base.0 + 100.0))],
    }));
    session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析結果がある")
}

/// 修正の前に保存した、延びた音源のプロジェクトと、修正の後にそれを開いたセッション。
///
/// フィールドは、セッション (メモリマップを持つ) が一時フォルダより先に捨てられる順に並べる。
struct Extended {
    /// 開いた側 (キャッシュは空だったので、音源は元の WAV から全体をデコードした)。
    reader: Rig,
    /// 保存した側。 元の WAV を持つ。
    writer: Rig,
    /// 保存したプロジェクトのフォルダ。
    dir: PathBuf,
    track: TrackId,
    source: SourceHash,
    /// 保存した解析結果 (最後の音符を補正済み)。
    saved_analysis: VocalAnalysis,
    /// 保存した解析のフレームの数。
    saved_analysis_frames: usize,
}

impl Extended {
    fn open() -> Extended {
        let mut writer = Rig::with(RigOptions {
            auto_analyze: true,
            ..RigOptions::default()
        });
        // 先に短い `.pcm` を置いてから、長い WAV を読み込む
        let wav = wav_f32(1, RATE, &long_samples());
        let path = writer.tmp.write("extended.wav", &wav);
        place_pcm(&writer.tmp, &blake3_hex(&wav), &short_pcm_bytes());
        let (_, events) = load_and_wait(&mut writer.session, TrackRole::CoverVocal, &path);
        let track = events
            .iter()
            .find_map(|event| match event {
                SessionEvent::TrackAdded(id) => Some(*id),
                _ => None,
            })
            .expect("トラックが加わる");
        writer.session.wait_audio_idle();
        let source = writer.session.document().tracks()[0].source;
        assert_eq!(
            writer.session.registry().get(&source).unwrap().frames,
            FrameCount(SAVED_FRAMES as u64),
            "先に置いた .pcm が使われ、音源は短いまま"
        );

        // 最後の音符の中心音高を 100 セント上げる (補正)
        let saved_analysis = correct_last_note(&mut writer.session, track);
        let saved_analysis_frames = writer
            .session
            .analysis_frames(&saved_analysis.frames)
            .expect("解析のフレームがある")
            .len();

        let dir = writer.dir("extended.voxproj");
        assert_eq!(writer.save(&dir), vec![saved(&dir)]);

        // 開く側: キャッシュが空なので、元の WAV から全体をデコードする
        let mut reader = Rig::new();
        let events = reader.open(&dir);
        assert_eq!(project_events(&events), vec![opened(&dir)]);

        Extended {
            reader,
            writer,
            dir,
            track,
            source,
            saved_analysis,
            saved_analysis_frames,
        }
    }

    /// 開いたセッションの音源の、読み込んだフレーム数。
    fn loaded_frames(&self) -> u64 {
        self.reader
            .session
            .registry()
            .get(&self.source)
            .expect("音源が登録簿にある")
            .frames
            .0
    }

    /// 解析のフレームが覆う範囲の終わり (フレームの数 × hop)。
    fn analysis_end(&self) -> usize {
        self.saved_analysis_frames * HOP
    }

    /// 各テストの前提: 保存したフレーム数 < 読み込んだ長さ、解析のフレームの数 × hop + 4 × hop < 読み込んだ長さ。
    fn assert_preconditions(&self) {
        let saved_frames = saved_source_frames(&self.dir);
        let loaded = self.loaded_frames();
        assert_eq!(saved_frames, SAVED_FRAMES as u64, "保存したフレーム数");
        assert_eq!(loaded, LOADED_FRAMES as u64, "読み込んだ長さ");
        assert!(saved_frames < loaded, "保存したフレーム数 < 読み込んだ長さ");
        assert!(
            ((self.analysis_end() + 4 * HOP) as u64) < loaded,
            "解析のフレームの数 × hop + 4 × hop < 読み込んだ長さ"
        );
    }
}

#[test]
fn p1_a_project_with_a_shorter_saved_source_opens() {
    let extended = Extended::open();
    extended.assert_preconditions();
    let session = &extended.reader.session;

    // 音符と解析の結果 (解析のハッシュ、フレームの列) が保存したとおり
    assert!(!session.opened_without_history());
    let analysis = session.document().tracks()[0]
        .analysis
        .clone()
        .expect("開いたトラックに解析結果がある");
    assert_eq!(analysis, extended.saved_analysis);
    let writer_frames = extended
        .writer
        .session
        .analysis_frames(&extended.saved_analysis.frames)
        .expect("保存した側のフレーム");
    let reader_frames = session
        .analysis_frames(&analysis.frames)
        .expect("開いた側のフレーム");
    assert_eq!(reader_frames, writer_frames);
    assert_eq!(reader_frames.len(), extended.saved_analysis_frames);
    assert!(session.jobs().is_empty(), "解析し直さない");

    // 登録簿の音源のフレーム数とタイムラインのトラックの長さが、読み込んだ値
    assert_eq!(
        session.registry().get(&extended.source).unwrap().frames,
        FrameCount(96_000)
    );
    let segments = &session.playback().snapshot().tracks[0].segments;
    assert_eq!(segments.last().expect("列がある").range.end.0, 96_000);
}

#[test]
fn p1_a_project_whose_saved_length_equals_the_loaded_length_still_opens() {
    // 延びていないプロジェクト: 先に短い .pcm を置かずに読み込み、解析と補正をして保存し、開く
    let mut writer = Rig::with(RigOptions {
        auto_analyze: true,
        ..RigOptions::default()
    });
    let wav = wav_f32(1, RATE, &long_samples());
    let (_, track) = writer.add_file("plain.wav", &wav);
    writer.session.wait_audio_idle();
    let saved_analysis = correct_last_note(&mut writer.session, track);
    let dir = writer.dir("plain.voxproj");
    assert_eq!(writer.save(&dir), vec![saved(&dir)]);
    assert_eq!(saved_source_frames(&dir), LOADED_FRAMES as u64);

    let mut reader = Rig::new();
    let events = reader.open(&dir);

    assert_eq!(project_events(&events), vec![opened(&dir)]);
    let source = reader.session.document().tracks()[0].source;
    assert_eq!(reader.session.document().tracks()[0].id, track);
    // 解析の結果と解析のフレームは、保存したとおり
    let analysis = reader.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("開いたトラックに解析結果がある");
    assert_eq!(analysis, saved_analysis);
    assert_eq!(
        reader.session.analysis_frames(&analysis.frames),
        writer.session.analysis_frames(&saved_analysis.frames)
    );
    assert!(reader.session.jobs().is_empty(), "解析し直さない");
    assert_eq!(
        reader.session.registry().get(&source).unwrap().frames,
        FrameCount(96_000)
    );
}

/// 再生の列で `Rendered` の要素の範囲。
fn rendered_ranges(segments: &[PlaybackSegment]) -> Vec<(u64, u64)> {
    segments
        .iter()
        .filter(|segment| matches!(segment.content, SegmentContent::Rendered(_)))
        .map(|segment| (segment.range.start.0, segment.range.end.0))
        .collect()
}

#[test]
fn p2_rendering_across_the_saved_length_keeps_the_original_after_the_analysis() {
    let mut extended = Extended::open();
    extended.assert_preconditions();

    // 開いた後、補正した最後の音符のレンダリングが終わるまで待つ (再生の列に `Rendered` が入る)
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        extended.reader.session.poll();
        let column = Arc::clone(&extended.reader.session.playback().snapshot().tracks[0].segments);
        if !rendered_ranges(&column).is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "レンダリングが終わらない");
        std::thread::sleep(Duration::from_millis(1));
    }
    extended.reader.session.wait_audio_idle();
    assert_eq!(extended.reader.session.render_failures_for_test(), 0);

    // 音源の終わりまでの範囲を、再生と同じ経路で集める
    let rendered =
        rendered_ranges(&extended.reader.session.playback().snapshot().tracks[0].segments);
    assert!(
        rendered
            .iter()
            .any(|(start, end)| *start < SAVED_FRAMES as u64 && *end > SAVED_FRAMES as u64),
        "レンダリングの範囲が保存したフレーム数をまたぐ: {rendered:?}"
    );
    let session = &mut extended.reader.session;
    assert_eq!(session.output_rate(), RATE, "出力のレート");
    session.seek(Seconds(0.0));
    extended
        .reader
        .fake
        .callback(0)
        .expect("ストリームを開いている");
    session.play();
    let mut left: Vec<f32> = Vec::with_capacity(LOADED_FRAMES);
    let mut right: Vec<f32> = Vec::with_capacity(LOADED_FRAMES);
    while left.len() < LOADED_FRAMES {
        let out = extended
            .reader
            .fake
            .callback(100)
            .expect("ストリームを開いている");
        left.extend(out.iter().step_by(2));
        right.extend(out.iter().skip(1).step_by(2));
    }
    left.truncate(LOADED_FRAMES);
    right.truncate(LOADED_FRAMES);

    let source = long_samples();
    let end = extended.analysis_end();
    // 前提: 補正した音符の範囲は元と違う (レンダリングされている)
    assert!(
        left[..end]
            .iter()
            .zip(&source[..end])
            .any(|(rendered, original)| rendered.to_bits() != original.to_bits()),
        "補正した音がレンダリングされている"
    );
    // 解析のフレームが覆う範囲より後ろは、元の音源のサンプルとビット単位で一致する
    for (channel, samples) in [("左", &left), ("右", &right)] {
        for (index, (rendered, original)) in samples[end..].iter().zip(&source[end..]).enumerate() {
            assert_eq!(
                rendered.to_bits(),
                original.to_bits(),
                "{channel}のフレーム {} が元の音源と違う",
                end + index
            );
        }
    }
}

#[test]
fn p3_saving_updates_the_source_length_and_keeps_the_analysis_file() {
    let mut extended = Extended::open();
    extended.assert_preconditions();
    let analysis_dir = extended.dir.join("analysis");
    // 解析のフレームのファイルとピッチマークのファイルの 2 つ
    let names_before = analysis_names(&analysis_dir);
    assert_eq!(names_before.len(), 2, "解析の結果のファイルが 2 つ");
    let contents = |dir: &Path, names: &[String]| -> Vec<Vec<u8>> {
        names
            .iter()
            .map(|name| std::fs::read(dir.join(name)).expect("ファイルを読む"))
            .collect()
    };
    let bytes_before = contents(&analysis_dir, &names_before);

    let other = extended.reader.dir("resaved.voxproj");
    assert_eq!(extended.reader.save(&other), vec![saved(&other)]);

    assert_eq!(saved_source_frames(&other), LOADED_FRAMES as u64);
    let names_after = analysis_names(&other.join("analysis"));
    assert_eq!(names_after, names_before, "解析の結果のファイルの名前");
    assert_eq!(
        contents(&other.join("analysis"), &names_after),
        bytes_before,
        "解析の結果のファイルの中身"
    );
    // 元のフォルダは変わらない
    assert_eq!(saved_source_frames(&extended.dir), SAVED_FRAMES as u64);
}

#[test]
fn p3_saving_in_place_keeps_the_analysis_files_and_updates_the_source_length() {
    let mut extended = Extended::open();
    extended.assert_preconditions();
    let analysis_dir = extended.dir.join("analysis");
    let names_before = analysis_names(&analysis_dir);
    let bytes_before: Vec<Vec<u8>> = names_before
        .iter()
        .map(|name| std::fs::read(analysis_dir.join(name)).expect("ファイルを読む"))
        .collect();
    assert_eq!(saved_source_frames(&extended.dir), SAVED_FRAMES as u64);

    // 開いたプロジェクトと同じフォルダに上書きして保存する
    let dir = extended.dir.clone();
    assert_eq!(extended.reader.save_with(&dir, true), vec![saved(&dir)]);

    assert_eq!(saved_source_frames(&dir), 96_000);
    let names_after = analysis_names(&analysis_dir);
    assert_eq!(names_after, names_before, "解析の結果のファイルの名前");
    let bytes_after: Vec<Vec<u8>> = names_after
        .iter()
        .map(|name| std::fs::read(analysis_dir.join(name)).expect("ファイルを読む"))
        .collect();
    assert_eq!(bytes_after, bytes_before, "解析の結果のファイルの中身");
}

/// `analysis` フォルダのファイル名 (並べ替え済み)。
fn analysis_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("analysis フォルダがある")
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn p4_reanalysis_covers_the_extended_length() {
    let mut extended = Extended::open();
    extended.assert_preconditions();
    let before: AnalysisHash = extended.saved_analysis.frames;

    assert!(
        extended
            .reader
            .session
            .start_analysis(extended.track)
            .is_some()
    );
    wait_idle(&mut extended.reader.session);

    let analysis = extended.reader.session.document().tracks()[0]
        .analysis
        .clone()
        .expect("解析結果がある");
    assert_ne!(analysis.frames, before, "解析のフレームが新しくなる");
    let frames = extended
        .reader
        .session
        .analysis_frames(&analysis.frames)
        .expect("解析のフレームがある");
    assert!(
        frames.len() * frames.hop() as usize >= LOADED_FRAMES,
        "解析のフレームが読み込んだ長さを覆う: {} × {}",
        frames.len(),
        frames.hop()
    );
}
