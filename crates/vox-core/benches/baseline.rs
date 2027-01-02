//! 性能の基準値を測るベンチマーク (読み込み、波形ピークの作成、プロジェクトの保存)。
//!
//! 手元で `cargo bench -p vox-core --bench baseline` として実行する。 CI では実行しない (ADR 0025)。
//! 入力は測る範囲の外で 1 回だけ作り、`std::env::temp_dir()` の下の一時フォルダに置く。
//! 公開の API だけを使い、本番のコードは変えない。
//!
//! フィルターで一部のベンチマークだけを指定しても、M1・M2 の入力の準備 (約 115 MB の WAV の作成と
//! 約 230 MB の確保) は先に走る。

use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use vox_core::WaveformPeaks;
use vox_io::project::{HistoryData, Migrations, ProjectData, write_project};
use vox_io::{
    DefaultDecoder, Flow, LoadEnv, LoadObserver, LoadOutcome, LoadRequest, PcmPins, RealFileOps,
    Stage, load_source,
};
use vox_model::{
    Document, FrameCount, FrameOffset, Source, SourceHash, Track, TrackId, TrackKey, TrackRole,
    ViewSettings,
};
use vox_testkit::{TempDir, noise, wav_pcm16};

/// 48 kHz で 10 分のフレーム数。
const TEN_MINUTES_FRAMES: usize = 48_000 * 60 * 10;

/// 入力を作るときに 1 度に生成するフレーム数 (メモリの一時的な増加を抑える)。
const CHUNK_FRAMES: usize = 288_000;

/// 進捗を無視して続ける通知の受け手。
struct Silent;

impl LoadObserver for Silent {
    fn progress(&self, _stage: Stage, _fraction: f64) -> Flow {
        Flow::Continue
    }
}

/// M1: 読み込み (ハッシュの計算、デコード、キャッシュファイルの書き込み)。
/// 毎回、空のキャッシュフォルダから始める (同じハッシュのキャッシュがあるとデコードしないため)。
fn bench_load(c: &mut Criterion) {
    let work = TempDir::new("bench-load");
    let wav_path = work.path().join("stereo_48k_10min.wav");
    let cache_dir = work.path().join("cache");
    write_noise_wav(&wav_path);

    let env = LoadEnv {
        fs: Arc::new(RealFileOps),
        decoder: Arc::new(DefaultDecoder),
        pins: Arc::new(PcmPins::new()),
    };
    let request = LoadRequest {
        path: wav_path,
        cache_dir: cache_dir.clone(),
        job_id: 1,
        pcm_created: Arc::new(AtomicBool::new(false)),
    };

    // 測る前に 1 回だけ、空のキャッシュから毎回デコードまで通ることを確かめる
    remove_dir_if_present(&cache_dir.join("pcm"));
    match load_source(&request, &env, &Silent).expect("読み込める") {
        LoadOutcome::Loaded { info, decoded, .. } => {
            assert!(decoded, "空のキャッシュではデコードする");
            assert_eq!(info.frames, FrameCount(TEN_MINUTES_FRAMES as u64));
        }
        other => panic!("読み込めなかった: {other:?}"),
    }

    let mut group = c.benchmark_group("load");
    group.sample_size(10);
    group.bench_function("wav_pcm16_stereo_48k_10min", |b| {
        b.iter_batched(
            || remove_dir_if_present(&cache_dir.join("pcm")),
            // 結果 (メモリマップ) は計測のあとに捨てられる。 PerIteration は次の setup より前に捨てる
            |()| load_source(black_box(&request), &env, &Silent).expect("読み込める"),
            BatchSize::PerIteration,
        );
    });
    group.finish();
    // `work` は、メモリマップをすべて捨てたあとにここで消える
}

/// M2: 波形ピークの作成。
fn bench_peaks(c: &mut Criterion) {
    let samples = noise_samples(TEN_MINUTES_FRAMES * 2);

    let mut group = c.benchmark_group("peaks");
    group.sample_size(10);
    group.bench_function("stereo_48k_10min", |b| {
        b.iter(|| WaveformPeaks::build(black_box(&samples), 2, &Silent).expect("作れる"));
    });
    group.finish();
}

/// M3: プロジェクトの保存 (`project.json` と `history.bin`)。 同じフォルダに繰り返し書く。
fn bench_save(c: &mut Criterion) {
    let mut group = c.benchmark_group("save");
    group.sample_size(10);
    for (versions, tracks) in [(10, 4), (100, 4), (1000, 4), (100, 16)] {
        let (data, history) = project_of(versions, tracks);
        let work = TempDir::new("bench-save");
        let dir = work.path().join("bench.voxproj");
        let schema_version = Migrations::default().current_version();
        group.bench_function(format!("versions_{versions}_tracks_{tracks}"), |b| {
            b.iter(|| {
                write_project(
                    black_box(&dir),
                    black_box(&data),
                    black_box(&history),
                    &RealFileOps,
                    schema_version,
                )
                .expect("保存できる");
            });
        });
    }
    group.finish();
}

/// 16 bit・ステレオ・48 kHz・10 分の乱数波形の WAV を `path` に書く。
fn write_noise_wav(path: &Path) {
    let mut samples: Vec<i16> = Vec::with_capacity(TEN_MINUTES_FRAMES * 2);
    for chunk in 0..TEN_MINUTES_FRAMES / CHUNK_FRAMES {
        let seed = chunk as u64 + 1;
        samples.extend(
            noise(seed, 0.5, CHUNK_FRAMES * 2)
                .into_iter()
                .map(|value| (value * 65536.0) as i16),
        );
    }
    assert_eq!(samples.len(), TEN_MINUTES_FRAMES * 2);
    std::fs::write(path, wav_pcm16(2, 48_000, &samples)).expect("WAV を書ける");
}

/// `len` 個の乱数波形 (チャンクごとに種を変える。 `len` はチャンクの長さの整数倍)。
fn noise_samples(len: usize) -> Vec<f32> {
    let chunk_len = CHUNK_FRAMES * 2;
    assert_eq!(len % chunk_len, 0);
    let mut samples = Vec::with_capacity(len);
    for chunk in 0..len / chunk_len {
        samples.extend(noise(chunk as u64 + 1, 0.5, chunk_len));
    }
    samples
}

fn remove_dir_if_present(path: &Path) {
    match std::fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("キャッシュを消せない: {error}"),
    }
}

/// トラックが `tracks` 個で、版が `versions` 個の編集履歴を持つプロジェクト。
/// 版 `i` (0 始まり) は、1 つ前の版から、トラック `i % tracks` の音量だけを変えた版で、すべての版の内容が違う。
fn project_of(versions: usize, tracks: usize) -> (ProjectData, HistoryData) {
    let sources: Vec<Source> = (0..tracks)
        .map(|index| Source {
            hash: SourceHash([index as u8 + 1; 32]),
            path: std::path::PathBuf::from(format!("track{index}.wav")),
            sample_rate: 48_000,
            channels: 2,
            frames: FrameCount(TEN_MINUTES_FRAMES as u64),
            generated: None,
        })
        .collect();
    let first_tracks = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            Arc::new(Track {
                id: TrackId(index as u64 + 1),
                role: TrackRole::CoverVocal,
                source: source.hash,
                name: format!("track{index}"),
                volume_db: 0.0,
                pan: 0.0,
                fade_in: FrameCount(0),
                fade_out: FrameCount(0),
                mute: false,
                solo: false,
                visible: true,
                offset: FrameOffset(0),
                offset_by_hand: false,
                follows_original: true,
                key: TrackKey::default(),
                note_matches: Default::default(),
                analysis: None,
            })
        })
        .collect();
    let mut document = Document::from_parts(first_tracks, TrackId(tracks as u64 + 1));
    let mut history_versions = Vec::with_capacity(versions);
    for index in 0..versions {
        let mut track = (*document.tracks()[index % tracks]).clone();
        track.volume_db = -0.01 * (index as f64 + 1.0);
        document = document.with_track_replaced(track).expect("トラックがある");
        history_versions.push(document.clone());
    }
    let data = ProjectData {
        sources,
        document,
        view: ViewSettings::default(),
        pitch_marks: Vec::new(),
        vocal_alignments: Vec::new(),
        song_alignments: Vec::new(),
    };
    let history = HistoryData {
        versions: history_versions,
        current: versions - 1,
    };
    (data, history)
}

criterion_group!(benches, bench_load, bench_peaks, bench_save);
criterion_main!(benches);
