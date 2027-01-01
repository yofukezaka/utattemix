//! 再生の制御のテスト (feature doc f004 の T・D・E・S・RT・RD 系)。 偽のデバイスのコールバックを直接呼んで、
//! 決まった順に駆動する (時間に頼って待たない)。 「番号付きの信号」は 48000 Hz、モノラル、48000 フレームで、
//! フレーム i のサンプルが (i + 1) ÷ 65536。
// 期待値はサンプルの値を正確に書いた小数 (仕様の値そのまま) で、f32 で正確に表せる。
#![allow(clippy::excessive_precision)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use vox_engine::{
    CompareRoute, DeviceInfo, EngineConfig, EngineError, FakeOutput, SegmentContent, fake_device,
};

use crate::CompareTarget;
use crate::audio_settings::{BufferChoice, DeviceChoice, RateChoice, RateFallback};
use crate::playback::Notice;
use crate::session::{Session, SessionEvent};
use crate::settings_store::SettingsFs;
use crate::test_support::{
    FakeSettingsFs, TempDir, config, load_and_wait, mark_hash_from, settings_dir_beside,
};
use crate::{Command, FrameOffset, ObserverHook, Seconds, TrackId, TrackRole};
use vox_testkit::wav_f32;

const SPEAKERS: &str = "Speakers (Test)";

/// 番号付きの信号 (フレーム i が (i + 1) ÷ 65536) の `frames` フレーム。
fn numbered(frames: usize) -> Vec<f32> {
    (0..frames).map(|i| (i + 1) as f32 / 65536.0).collect()
}

/// 偽のデバイス 1 台 (`rates` に対応。 既定のサンプルレートは 48000)。
fn device(name: &str, is_default: bool, rates: &[u32]) -> DeviceInfo {
    DeviceInfo {
        sample_rates: rates.to_vec(),
        ..fake_device(name, is_default)
    }
}

/// 2 チャンネルのコールバックの出力から左を取り出す。
fn left(out: &[f32]) -> Vec<f32> {
    out.iter().step_by(2).copied().collect()
}

struct RigOptions {
    devices: Vec<DeviceInfo>,
    settings_json: Option<&'static str>,
    settings_fs: Option<Arc<dyn SettingsFs>>,
    engine_config: EngineConfig,
    open_fails: bool,
    observer_hook: Option<ObserverHook>,
}

impl Default for RigOptions {
    fn default() -> Self {
        RigOptions {
            devices: vec![device(SPEAKERS, true, &[44100, 48000])],
            settings_json: None,
            settings_fs: None,
            engine_config: EngineConfig::default(),
            open_fails: false,
            observer_hook: None,
        }
    }
}

/// 偽のデバイスと一時フォルダでセッションを作り、テストが読む・待つ操作をまとめた治具。
///
/// フィールドは、セッションが一時フォルダより先に捨てられる順に並べる (Windows では、開いているファイルが
/// あると一時フォルダを消せない)。
struct Rig {
    session: Session,
    fake: FakeOutput,
    events: Vec<SessionEvent>,
    files: usize,
    tmp: TempDir,
}

impl Drop for Rig {
    /// 止めたままの開く操作があっても、セッションを捨てるときにワーカーが戻れるようにする。
    fn drop(&mut self) {
        self.fake.release_opens();
    }
}

impl Rig {
    fn new() -> Rig {
        Rig::start(RigOptions::default())
    }

    fn start(options: RigOptions) -> Rig {
        let tmp = TempDir::new("playback");
        let fake = FakeOutput::new(options.devices);
        fake.set_open_fails(options.open_fails);
        let mut session_config = config(tmp.cache_dir());
        session_config.output = Arc::new(fake.clone());
        session_config.engine_config = options.engine_config;
        session_config.observer_hook = options.observer_hook;
        if let Some(fs) = options.settings_fs {
            session_config.settings_fs = fs;
        }
        if let Some(json) = options.settings_json {
            std::fs::create_dir_all(&session_config.settings_dir).unwrap();
            std::fs::write(session_config.settings_dir.join("settings.json"), json).unwrap();
        }
        let session = Session::new(session_config);
        let mut rig = Rig {
            session,
            fake,
            events: Vec::new(),
            files: 0,
            tmp,
        };
        rig.pump();
        rig
    }

    fn settings_json_path(&self) -> PathBuf {
        settings_dir_beside(&self.tmp.cache_dir()).join("settings.json")
    }

    /// ワーカーの結果と設定の書き込みを待ち、セッションの出来事を集める。
    ///
    /// 先に 1 回 `poll` するのは、`poll` が始める開き直し (再生が終端で止まったときなど) も待つため。
    fn pump(&mut self) {
        self.events.extend(self.session.poll());
        self.session.wait_audio_idle();
        self.events.extend(self.session.poll());
    }

    /// 32-bit float の WAV を読み込み、トラックを加える。
    fn load(&mut self, role: TrackRole, rate: u32, samples: &[f32]) -> TrackId {
        self.files += 1;
        let path = self
            .tmp
            .write(&format!("t{}.wav", self.files), &wav_f32(1, rate, samples));
        let (_, events) = load_and_wait(&mut self.session, role, &path);
        let id = events
            .iter()
            .find_map(|event| match event {
                SessionEvent::TrackAdded(id) => Some(*id),
                _ => None,
            })
            .expect("トラックが加わる");
        self.events.extend(events);
        self.pump();
        id
    }

    fn numbered_track(&mut self, role: TrackRole) -> TrackId {
        self.load(role, 48000, &numbered(48000))
    }

    /// コールバックを `frames` フレーム呼び、左を返す。 コールバックの中の確保・解放があれば失敗する。
    fn read(&self, frames: usize) -> Vec<f32> {
        let before = crate::test_support::alloc_violation_count();
        let out = self.fake.callback(frames).expect("ストリームを開いている");
        assert_eq!(
            crate::test_support::alloc_violation_count(),
            before,
            "コールバックが確保・解放した"
        );
        left(&out)
    }

    /// コールバックを `frames` フレーム呼び、(左, 右) を返す。 コールバックの中の確保・解放があれば失敗する。
    fn read_stereo(&self, frames: usize) -> (Vec<f32>, Vec<f32>) {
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

    /// 秒でシークし、コールバックを呼んでエンジンに取り込ませる。
    fn seek_and_apply(&mut self, seconds: f64) {
        self.session.seek(Seconds(seconds));
        self.fake.callback(0);
    }

    /// 偽のデバイスのストリームが開くまで待つ (開いた結果を UI が処理する前の状態を作る)。
    fn wait_until_the_fake_stream_is_open(&self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.fake.is_open() {
            assert!(Instant::now() < deadline, "ストリームが開かない");
            std::thread::yield_now();
        }
    }

    fn error_sentences(&self) -> Vec<&SessionEvent> {
        self.events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    SessionEvent::OutputUnusable { .. } | SessionEvent::NoOutputDevice
                )
            })
            .collect()
    }

    fn unusable(name: &str) -> SessionEvent {
        SessionEvent::OutputUnusable {
            name: name.to_string(),
        }
    }

    fn read_json(&self) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(self.settings_json_path()).unwrap()).unwrap()
    }
}

// ---- トランスポート (T) ----

#[test]
fn t7_seeking_while_playing_continues_from_the_clicked_position() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(1024);

    rig.session.seek(Seconds(0.5));
    let after = rig.read(256);

    assert_eq!(after[0], 0.3662261962890625);
    assert!(rig.session.is_playing());
}

#[test]
fn t8_playing_at_the_end_starts_from_zero() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.seek(Seconds(1.0));
    rig.fake.callback(0);
    assert_eq!(rig.session.playhead_frames(), 48000);

    rig.session.play();
    let out = rig.read(4);

    assert_eq!(out[0], 0.0000152587890625);
    assert!(rig.session.is_playing());
}

#[test]
fn t8_playing_one_frame_before_the_end_starts_from_that_frame() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.seek(Seconds(47999.0 / 48000.0));
    rig.fake.callback(0);
    assert_eq!(rig.session.playhead_frames(), 47999);

    rig.session.play();
    let out = rig.read(4);

    assert_eq!(out[0], 0.732421875);
    assert_eq!(out[1], 0.0);
}

#[test]
fn t10_playing_without_tracks_does_not_start() {
    let mut rig = Rig::new();
    rig.session.play();
    rig.pump();

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.output_open_attempts(), 1);
}

#[test]
fn t12_a_selection_past_the_end_is_cut_at_the_end_without_loop() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(0.75), Seconds(2.0))));
    rig.session.play();

    let out = rig.read(12256);

    assert_eq!(out[0], 0.5493316650390625);
    assert_eq!(out[11999], 0.732421875);
    assert!(out[12000..].iter().all(|sample| *sample == 0.0));
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 36000);
}

#[test]
fn t12_a_selection_past_the_end_loops_back_to_its_start() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(0.75), Seconds(2.0))));
    rig.session.set_loop(true);
    rig.session.play();

    let out = rig.read(12256);

    assert_eq!(out[11999], 0.732421875);
    assert_eq!(out[12000], 0.5493316650390625);
    assert!(rig.session.is_playing());
}

#[test]
fn t13_a_selection_starting_at_the_end_does_not_play() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(1.0), Seconds(2.0))));
    rig.session.play();
    rig.pump();

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn t13_a_selection_starting_one_frame_before_the_end_plays_that_frame() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(47999.0 / 48000.0), Seconds(2.0))));
    rig.session.play();

    let out = rig.read(256);

    assert_eq!(out[0], 0.732421875);
    assert!(out[1..].iter().all(|sample| *sample == 0.0));
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 47999);
}

#[test]
fn t15_seeking_to_exactly_the_end_stops_playback_without_loop() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(1024);

    rig.session.seek(Seconds(1.0));
    let after = rig.read(256);

    assert!(after.iter().all(|sample| *sample == 0.0));
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 48000);
}

#[test]
fn t16_a_loop_range_that_rounds_to_zero_frames_does_not_play() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.set_loop(true);
    rig.session
        .set_selection(Some((Seconds(0.5), Seconds(0.50001))));
    rig.session.play();
    rig.pump();

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn t16_a_loop_range_that_rounds_to_one_frame_repeats_that_frame() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.set_loop(true);
    rig.session
        .set_selection(Some((Seconds(0.5), Seconds(0.50002))));
    rig.session.play();

    let out = rig.read(3);

    assert_eq!(out, vec![0.3662261962890625; 3]);
}

#[test]
fn t19_changing_the_selection_while_playing_keeps_the_original_range() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(0.5), Seconds(0.75))));
    rig.session.play();
    let mut out = rig.read(1024);

    rig.session
        .set_selection(Some((Seconds(0.0), Seconds(0.25))));
    out.extend(rig.read(11232));

    assert_eq!(out[11999], 0.54931640625);
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 24000);
}

// ---- サンプルレートが変わるときの変換 (D) ----

#[test]
fn d9_changing_the_rate_right_after_play_keeps_playing_from_the_converted_position() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.seek(Seconds(0.5));
    rig.session.play();
    assert_eq!(rig.session.output_open_attempts(), 1);

    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 22050);
}

#[test]
fn d10_adding_the_cover_vocal_while_stopped_reopens_at_its_rate() {
    let mut rig = Rig::new();
    assert_eq!(rig.session.output_rate(), 48000);

    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.output_rate(), 44100);
    assert!(!rig.session.is_playing());
}

#[test]
fn d11_switching_to_a_device_that_supports_the_rate_clears_the_fallback_notice() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![
            device(SPEAKERS, true, &[48000]),
            device("Speakers B", false, &[44100, 48000]),
        ],
        ..RigOptions::default()
    });
    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    assert_eq!(
        rig.session.status_notices(),
        vec![Notice::RateFallback(RateFallback::Unsupported {
            requested: 44100,
            default: 48000,
        })]
    );

    rig.session
        .set_output_device(DeviceChoice::Named("Speakers B".to_string()));
    rig.pump();

    assert_eq!(rig.session.output_rate(), 44100);
    assert_eq!(rig.session.status_notices(), vec![]);
}

#[test]
fn d12_changing_the_rate_while_stopped_converts_the_position() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(0.5);
    assert_eq!(rig.session.playhead_frames(), 24000);

    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 22050);
}

#[test]
fn d13_changing_the_rate_while_playing_a_range_converts_the_range() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(0.5), Seconds(0.75))));
    rig.session.play();
    for _ in 0..24 {
        rig.read(250);
    }
    assert_eq!(rig.session.playhead_frames(), 30000);

    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();
    assert_eq!(rig.session.playhead_frames(), 27563);

    rig.read(5512);
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 22050);
}

#[test]
fn d13_the_converted_range_ends_at_the_converted_end_not_before() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session
        .set_selection(Some((Seconds(0.5), Seconds(0.75))));
    rig.session.play();
    for _ in 0..24 {
        rig.read(250);
    }
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();

    // 27563 から 5511 フレーム読んでも、範囲の終点 33075 の 1 フレーム手前なので再生中
    rig.read(5511);
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 33074);
}

#[test]
fn d14_stopping_after_a_rate_change_returns_to_the_converted_play_start() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(1024.0 / 48000.0);
    rig.session.play();
    rig.read(256);

    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();
    rig.session.stop();
    rig.fake.callback(0);

    assert_eq!(rig.session.playhead_frames(), 941);
}

#[test]
fn d15_a_converted_position_rounds_to_the_nearest_frame_on_both_sides() {
    for (position, expected) in [(1004_u32, 922_u64), (1003, 922)] {
        let mut rig = Rig::new();
        rig.numbered_track(TrackRole::CoverVocal);
        rig.seek_and_apply(f64::from(position) / 48000.0);
        assert_eq!(rig.session.playhead_frames(), u64::from(position));

        rig.session.set_sample_rate(RateChoice::Fixed(44100));
        rig.pump();

        assert_eq!(rig.session.playhead_frames(), expected, "{position}");
    }
}

#[test]
fn d16_changing_the_buffer_size_keeps_playing_from_the_same_position() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(0.5);
    rig.session.play();
    rig.read(256);

    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();
    let out = rig.read(256);

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert!(rig.session.is_playing());
    assert_eq!(out[0], 0.3701324462890625);
}

#[test]
fn d16_changing_the_device_keeps_playing_from_the_same_position() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![
            device(SPEAKERS, true, &[44100, 48000]),
            device("Speakers B", false, &[48000]),
        ],
        ..RigOptions::default()
    });
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(0.5);
    rig.session.play();
    rig.read(256);

    rig.session
        .set_output_device(DeviceChoice::Named("Speakers B".to_string()));
    rig.pump();
    let out = rig.read(256);

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert!(rig.session.is_playing());
    assert_eq!(out[0], 0.3701324462890625);
    assert_eq!(
        rig.fake.open_requests().last().unwrap().device.as_deref(),
        Some("Speakers B")
    );
}

#[test]
fn d18_the_cover_vocal_rate_applies_after_pause_not_during_playback() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::Karaoke);
    rig.session.play();
    rig.read(1024);

    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    let after_load = rig.read(256);

    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.session.output_rate(), 48000);
    assert!(rig.session.is_playing());
    assert_eq!(after_load[0], 0.0156402587890625);
    assert_eq!(
        after_load,
        numbered(48000)[1024..1280].to_vec(),
        "途切れずに続く"
    );

    rig.session.pause();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.output_rate(), 44100);
    assert_eq!(rig.session.playhead_frames(), 1176);

    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 2);
    assert!(rig.session.is_playing());
}

#[test]
fn d16_the_system_default_device_is_opened_without_a_name_so_a_same_named_device_cannot_be_taken() {
    // 同じ名前のデバイスが 2 台あり、2 台目が既定のデバイス。 名前を渡すと、1 台目を開きかねない
    let rig = Rig::start(RigOptions {
        devices: vec![
            device(SPEAKERS, false, &[44100, 48000]),
            device(SPEAKERS, true, &[44100, 48000]),
        ],
        ..RigOptions::default()
    });

    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.fake.open_requests().last().unwrap().device, None);
}

#[test]
fn d16_a_named_device_is_opened_by_its_name_and_a_missing_named_device_without_one() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![
            device(SPEAKERS, true, &[44100, 48000]),
            device("Speakers B", false, &[48000]),
        ],
        ..RigOptions::default()
    });

    rig.session
        .set_output_device(DeviceChoice::Named("Speakers B".to_string()));
    rig.pump();
    assert_eq!(
        rig.fake.open_requests().last().unwrap().device.as_deref(),
        Some("Speakers B")
    );

    // 一覧にない名前は、システムの既定のデバイスで開く (名前では渡さない)
    rig.session
        .set_output_device(DeviceChoice::Named("Speakers C".to_string()));
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 3);
    assert_eq!(rig.fake.open_requests().last().unwrap().device, None);
}

#[test]
fn d18_a_resampled_track_sounds_from_the_first_callback_after_a_reopen_that_changes_the_rate() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);

    // 48000 Hz のトラックは、44100 Hz の出力ではリサンプルされる。 開いた結果を UI が処理する前の、最初の
    // コールバックから鳴る
    rig.fake.block_opens();
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.fake.wait_until_open_blocked();
    rig.fake.release_opens();
    rig.wait_until_the_fake_stream_is_open();
    let first = left(&rig.fake.callback(1024).unwrap());

    assert!(
        first.iter().any(|sample| sample.abs() > 0.003),
        "{:?}",
        &first[..8]
    );
}

#[test]
fn d18_the_resamplers_the_worker_delivered_are_not_sent_again_after_the_reopen() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);

    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();

    // 送った累計は、再生の操作 1 件と、ワーカーが渡したリサンプラーの受け渡し 1 件 (使うリサンプラーと予備)。
    // UI は重ねて送らない
    assert_eq!(rig.session.playback().queue_counts(), (2, 0));
    rig.read(256);
    for _ in 0..3 {
        rig.events.extend(rig.session.poll());
    }
    assert_eq!(rig.session.playback().queue_counts(), (2, 0));
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    assert_eq!(rig.session.engine_handle().spare_count(), 1);
}

#[test]
fn d19_a_failing_reopen_stops_playback_and_keeps_the_position() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    rig.events.clear();

    rig.fake.set_open_fails(true);
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();

    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.is_playing());
    assert!(!rig.session.output_open());
    assert_eq!(rig.session.playhead_frames(), 256);
}

#[test]
fn the_session_says_whether_the_output_is_reopening() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    assert!(!rig.session.is_output_reopening());

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    let during = rig.session.is_output_reopening();
    rig.fake.release_opens();
    rig.pump();

    assert!(during);
    assert!(!rig.session.is_output_reopening());
}

#[test]
fn d20_stopping_during_a_reopen_applies_after_the_reopen() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(1024.0 / 48000.0);
    rig.session.play();
    rig.read(256);

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    rig.session.stop();
    rig.fake.release_opens();
    rig.pump();

    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 1024);
    assert_eq!(rig.session.output_open_attempts(), 2);
}

#[test]
fn d20_seeking_during_a_reopen_applies_after_the_reopen() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(1024.0 / 48000.0);
    rig.session.play();
    rig.read(256);

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    rig.session.seek(Seconds(0.5));
    rig.fake.release_opens();
    rig.pump();
    let out = rig.read(4);

    assert!(rig.session.is_playing());
    assert_eq!(out[0], 0.3662261962890625);
    assert_eq!(rig.session.output_open_attempts(), 2);
}

#[test]
fn operations_the_ui_kept_because_the_queue_was_full_are_applied_on_reopen_and_later_ones_show_at_once()
 {
    let mut rig = Rig::start(RigOptions {
        engine_config: EngineConfig {
            command_capacity: 1,
            ..EngineConfig::default()
        },
        ..RigOptions::default()
    });
    rig.numbered_track(TrackRole::CoverVocal);
    // 「再生」でキューが満杯になり、続くシークは手元に残る
    rig.session.play();
    rig.session.seek(Seconds(0.5));
    assert_eq!(rig.session.playback().queue_counts(), (1, 1));

    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 24000);

    // 開き直しの後に押した「停止」は、コールバックを待たずに画面に出る
    rig.session.stop();
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 24000);
}

#[test]
fn d21_a_missing_saved_device_is_looked_up_again_and_the_saved_name_is_kept() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![
            device(SPEAKERS, true, &[44100, 48000]),
            device("Speakers B", false, &[48000]),
        ],
        ..RigOptions::default()
    });
    rig.session
        .set_output_device(DeviceChoice::Named("Speakers B".to_string()));
    rig.pump();
    rig.fake
        .set_devices(vec![device(SPEAKERS, true, &[44100, 48000])]);

    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();

    // 選んだデバイスが一覧にないので、名前を渡さず、システムの既定のデバイス (SPEAKERS) で開く
    assert_eq!(rig.fake.open_requests().last().unwrap().device, None);
    assert_eq!(rig.read_json()["output_device"], json!("Speakers B"));
}

#[test]
fn d24_the_missing_cover_vocal_notice_disappears_when_a_same_rate_cover_vocal_is_added() {
    let mut rig = Rig::new();
    rig.load(TrackRole::Karaoke, 44100, &vec![0.0; 44100]);
    let notice = Notice::RateFallback(RateFallback::NoCoverVocal { default: 48000 });
    assert_eq!(rig.session.status_notices(), vec![notice]);

    rig.numbered_track(TrackRole::CoverVocal);

    assert_eq!(rig.session.output_rate(), 48000);
    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.session.status_notices(), vec![]);
}

#[test]
fn d24_during_playback_the_notice_stays_until_pause() {
    let mut rig = Rig::new();
    rig.load(TrackRole::Karaoke, 44100, &vec![0.0; 44100]);
    let notice = Notice::RateFallback(RateFallback::NoCoverVocal { default: 48000 });
    rig.session.play();
    rig.read(256);

    rig.numbered_track(TrackRole::CoverVocal);
    rig.read(256);
    assert_eq!(rig.session.status_notices(), vec![notice]);

    rig.session.pause();
    rig.pump();
    assert_eq!(rig.session.status_notices(), vec![]);
    assert_eq!(rig.session.output_open_attempts(), 1);
}

#[test]
fn d25_the_notice_changes_from_missing_cover_vocal_to_unsupported_rate_without_reopening() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device(SPEAKERS, true, &[48000])],
        ..RigOptions::default()
    });
    rig.load(TrackRole::Karaoke, 44100, &vec![0.0; 44100]);
    assert_eq!(
        rig.session.status_notices(),
        vec![Notice::RateFallback(RateFallback::NoCoverVocal {
            default: 48000
        })]
    );

    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);

    assert_eq!(rig.session.output_rate(), 48000);
    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(
        rig.session.status_notices(),
        vec![Notice::RateFallback(RateFallback::Unsupported {
            requested: 44100,
            default: 48000,
        })]
    );
}

#[test]
fn d26_choosing_match_cover_vocal_keeps_an_unsupported_saved_buffer_size() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![DeviceInfo {
            buffer_range: Some((128, 2048)),
            default_buffer: 480,
            ..device(SPEAKERS, true, &[48000])
        }],
        settings_json: Some(
            r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 4096}"#,
        ),
        ..RigOptions::default()
    });

    rig.session.set_sample_rate(RateChoice::MatchCoverVocal);
    rig.pump();

    assert_eq!(rig.read_json()["buffer_size"], json!(4096));
}

#[test]
fn d27_stopping_after_a_deferred_rate_change_returns_to_zero() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::Karaoke);
    rig.session.play();
    rig.read(1024);
    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    rig.read(256);

    rig.session.stop();
    rig.pump();

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.output_rate(), 44100);
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn d27_reaching_the_end_applies_the_deferred_rate_change_and_converts_the_end() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::Karaoke);
    rig.session.play();
    rig.read(1024);
    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    // 1 回のコールバックは 16384 フレームまでなので、256 フレームずつ読む
    for _ in 0..(48256 - 1024) / 256 {
        rig.read(256);
    }

    rig.pump();

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.output_rate(), 44100);
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 44100);
}

// ---- エラーと、開いていない間 (E) ----

#[test]
fn e2_a_device_error_while_playing_stops_playback_and_replay_reopens() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    rig.events.clear();

    assert!(rig.fake.report_error());
    rig.pump();
    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.is_playing());
    assert!(!rig.session.output_open());

    rig.numbered_track(TrackRole::Karaoke);
    assert_eq!(rig.session.document().tracks().len(), 2);

    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 2);
    assert!(rig.session.is_playing());
}

#[test]
fn e4_the_rate_follows_the_cover_vocal_while_the_stream_is_not_open_without_a_new_attempt() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device("Broken Device", true, &[44100, 48000])],
        open_fails: true,
        ..RigOptions::default()
    });
    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.session.output_rate(), 48000);

    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    assert_eq!(rig.session.output_rate(), 44100);
    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.error_sentences().len(), 1);
    assert_eq!(rig.session.status_notices(), vec![]);

    rig.load(TrackRole::CoverVocal, 48000, &numbered(48000));
    assert_eq!(rig.session.output_rate(), 44100);
    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.error_sentences().len(), 1);
    assert_eq!(rig.session.status_notices(), vec![]);
}

#[test]
fn e7_a_device_error_while_stopped_keeps_the_position_and_replay_reopens() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.seek_and_apply(1024.0 / 48000.0);
    rig.events.clear();

    assert!(rig.fake.report_error());
    rig.pump();
    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.output_open());
    assert_eq!(rig.session.playhead_frames(), 1024);

    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 2);
    assert!(rig.session.is_playing());
    assert_eq!(rig.read(1)[0], 0.0156402587890625);
}

#[test]
fn e8_play_requests_that_cannot_start_do_not_try_to_open_the_stream() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device("Broken Device", true, &[48000])],
        open_fails: true,
        ..RigOptions::default()
    });
    assert_eq!(rig.session.output_open_attempts(), 1);

    // (a) トラックがない
    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 1);

    rig.numbered_track(TrackRole::CoverVocal);
    // (b) 範囲の始点が終端と等しい
    rig.session
        .set_selection(Some((Seconds(1.0), Seconds(2.0))));
    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 1);
    // (c) 範囲が 0 フレーム
    rig.session
        .set_selection(Some((Seconds(0.5), Seconds(0.50001))));
    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 1);
    assert_eq!(rig.error_sentences().len(), 1);

    // (d) 範囲を消すと開き直しを試みる
    rig.session.set_selection(None);
    rig.session.play();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 2);
}

// ---- 開き直しの競合・エラーの通知・取っておいた操作 (修正ラウンド 1) ----

#[test]
fn a_device_error_reported_before_the_ui_handles_the_open_result_is_not_lost() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    rig.events.clear();

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    rig.fake.release_opens();
    // 新しいストリームが開いた後、開いた結果を UI が処理する前に、デバイスがエラーを報告する
    rig.wait_until_the_fake_stream_is_open();
    assert!(rig.fake.report_error());
    rig.pump();

    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.output_open());
    assert!(!rig.session.is_playing());
}

#[test]
fn an_error_from_a_stream_that_was_replaced_does_not_close_the_new_stream() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.events.clear();

    // 最初のストリームのエラーを UI が処理する前に、開き直す
    assert!(rig.fake.report_error());
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();

    assert_eq!(rig.events, vec![]);
    assert!(rig.session.output_open());
    assert_eq!(rig.session.output_open_attempts(), 2);
}

#[test]
fn a_callback_anomaly_of_a_stream_that_was_replaced_does_not_close_the_new_stream() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    rig.events.clear();

    // 古いストリームのコールバックの異常 (出力が 1 チャンネル) が、UI が見る前にエンジンのキューに残る
    let out = rig.fake.callback_with_channels(256, 1).unwrap();
    assert!(out.iter().all(|sample| *sample == 0.0));
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();

    // 開き直した新しいストリームの異常と見なして閉じたりせず、再生を続ける
    assert_eq!(rig.events, vec![]);
    assert!(rig.session.output_open());
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.engine_handle().try_recv_error(), None);
}

#[test]
fn dropping_the_session_skips_the_queued_reopen_requests_the_worker_has_not_started() {
    let tmp = TempDir::new("playback");
    let fake = FakeOutput::new(vec![device(SPEAKERS, true, &[44100, 48000])]);
    let mut session_config = config(tmp.cache_dir());
    session_config.output = Arc::new(fake.clone());
    let mut session = Session::new(session_config);
    session.wait_audio_idle();
    assert_eq!(fake.open_attempts(), 1);

    // 開き直しを 3 件出す。 1 件目は、開く操作が止まっている間に始まり、残りの 2 件は待っている
    fake.block_opens();
    session.set_buffer_size(BufferChoice::Fixed(512));
    fake.wait_until_open_blocked();
    session.set_buffer_size(BufferChoice::Fixed(256));
    session.set_buffer_size(BufferChoice::Fixed(128));
    let stop = session.playback().stop_flag();

    // 別のスレッドでセッションを捨てる (ワーカーが止まっているので、捨てる側は待つ)
    let dropper = std::thread::spawn(move || drop(session));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !stop.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::yield_now();
    }
    let stop_was_requested = stop.load(Ordering::SeqCst);
    fake.release_opens();
    dropper.join().unwrap();

    assert!(
        stop_was_requested,
        "捨てるときにワーカーを止める旗が立たない"
    );
    assert_eq!(fake.open_attempts(), 2, "待っていた要求を実行した");
}

#[test]
fn a_play_held_during_a_reopen_that_fails_does_not_request_another_reopen() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device("Broken Device", true, &[48000])],
        open_fails: true,
        ..RigOptions::default()
    });
    rig.numbered_track(TrackRole::CoverVocal);
    assert_eq!(rig.session.output_open_attempts(), 1);
    rig.events.clear();

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    rig.session.play();
    rig.fake.release_opens();
    rig.pump();

    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.events, vec![Rig::unusable("Broken Device")]);
    assert!(!rig.session.is_playing());
}

#[test]
fn pause_and_loop_toggle_during_a_reopen_apply_in_order_after_it() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    rig.session.pause();
    rig.session.set_loop(true);
    rig.fake.release_opens();
    rig.pump();

    assert!(!rig.session.is_playing());
    assert!(rig.session.is_looping());
    assert_eq!(rig.session.playhead_frames(), 256);
    assert_eq!(rig.session.output_open_attempts(), 2);
}

#[test]
fn two_reopen_requests_in_a_row_both_run_and_the_last_settings_win() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);

    rig.fake.block_opens();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    rig.session.set_buffer_size(BufferChoice::Fixed(256));
    rig.fake.release_opens();
    rig.pump();

    assert_eq!(rig.session.output_open_attempts(), 3);
    assert_eq!(rig.fake.open_requests().last().unwrap().buffer, Some(256));
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 256);
    assert_eq!(rig.read(1)[0], 0.0039215087890625);
}

#[test]
fn a_second_reopen_after_a_failed_first_does_not_resume_playback() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    rig.events.clear();

    rig.fake.block_opens();
    rig.fake.fail_next_opens(1);
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.fake.wait_until_open_blocked();
    // 1 回目が止まっている間に、続けて開き直しを求める (UI の写しは「再生中」のまま)
    rig.session.set_buffer_size(BufferChoice::Fixed(256));
    rig.fake.release_opens();
    rig.pump();

    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert_eq!(rig.session.output_open_attempts(), 3);
    assert!(rig.session.output_open());
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 256);
}

#[test]
fn a_device_error_converts_the_position_to_the_rate_used_while_the_stream_is_closed() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::Karaoke);
    rig.session.play();
    rig.read(1024);
    rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    rig.read(256);
    assert_eq!(rig.session.output_rate(), 48000);
    rig.events.clear();

    assert!(rig.fake.report_error());
    rig.pump();

    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.output_open());
    assert_eq!(rig.session.output_rate(), 44100);
    assert_eq!(rig.session.playhead_frames(), 1176);
    assert_eq!(rig.session.output_open_attempts(), 1);
}

// ---- 起動時の設定と知らせ (S) ----

fn speakers_settings() -> &'static str {
    r#"{"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512}"#
}

fn no_cover_vocal_notice() -> Notice {
    Notice::RateFallback(RateFallback::NoCoverVocal { default: 48000 })
}

#[test]
fn s2_a_missing_saved_device_is_reported_and_kept_in_the_settings_when_another_value_changes() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device("Other", true, &[48000])],
        settings_json: Some(speakers_settings()),
        ..RigOptions::default()
    });
    assert_eq!(
        rig.session.status_notices(),
        vec![Notice::SavedDeviceMissing {
            name: SPEAKERS.to_string()
        }]
    );

    rig.session.set_buffer_size(BufferChoice::Fixed(256));
    rig.pump();

    assert_eq!(rig.session.status_notices(), vec![]);
    assert_eq!(
        rig.read_json(),
        json!({"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 256, "cache_limit_gb": 10, "separation_model": "distilled"})
    );
}

#[test]
fn s3_without_settings_json_the_defaults_are_used_and_only_the_rate_notice_shows() {
    let rig = Rig::new();

    assert_eq!(rig.session.audio_settings(), &Default::default());
    assert_eq!(rig.session.status_notices(), vec![no_cover_vocal_notice()]);
}

#[test]
fn s4_an_unparseable_settings_json_uses_the_defaults_and_reports_it_until_a_setting_is_chosen() {
    let mut rig = Rig::start(RigOptions {
        settings_json: Some("{"),
        ..RigOptions::default()
    });
    assert_eq!(rig.session.audio_settings(), &Default::default());
    assert_eq!(
        rig.session.status_notices(),
        vec![Notice::SettingsUnreadable, no_cover_vocal_notice()]
    );

    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();

    assert_eq!(rig.session.status_notices(), vec![no_cover_vocal_notice()]);
}

#[test]
fn s7_values_outside_the_choices_are_unreadable() {
    for json in [
        r#"{"output_device": null, "sample_rate": 22050, "buffer_size": "device_default"}"#,
        r#"{"output_device": null, "sample_rate": "match_cover_vocal", "buffer_size": 100}"#,
    ] {
        let rig = Rig::start(RigOptions {
            settings_json: Some(json),
            ..RigOptions::default()
        });
        assert_eq!(rig.session.audio_settings(), &Default::default(), "{json}");
        assert!(
            rig.session
                .status_notices()
                .contains(&Notice::SettingsUnreadable),
            "{json}"
        );
    }
}

#[test]
fn s9_a_missing_key_is_unreadable_and_an_extra_key_is_ignored() {
    let missing = Rig::start(RigOptions {
        settings_json: Some(r#"{"output_device": null, "sample_rate": 48000}"#),
        ..RigOptions::default()
    });
    assert_eq!(missing.session.audio_settings(), &Default::default());
    assert!(
        missing
            .session
            .status_notices()
            .contains(&Notice::SettingsUnreadable)
    );

    let extra = Rig::start(RigOptions {
        settings_json: Some(
            r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512, "extra": 1}"#,
        ),
        ..RigOptions::default()
    });
    assert_eq!(
        extra.session.audio_settings().rate,
        RateChoice::Fixed(48000)
    );
    assert_eq!(
        extra.session.audio_settings().buffer,
        BufferChoice::Fixed(512)
    );
    assert!(
        !extra
            .session
            .status_notices()
            .contains(&Notice::SettingsUnreadable)
    );
}

#[test]
fn s5_a_write_failure_is_reported_and_clears_after_the_next_successful_write() {
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let mut rig = Rig::start(RigOptions {
        settings_fs: Some(Arc::clone(&fs) as Arc<dyn SettingsFs>),
        ..RigOptions::default()
    });
    let dir = settings_dir_beside(&rig.tmp.cache_dir());
    let expected_dir = PathBuf::from(format!("{}\\", dir.display()));

    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();
    assert_eq!(rig.fake.open_requests().last().unwrap().buffer, Some(512));
    assert!(
        rig.session
            .status_notices()
            .contains(&Notice::SettingsNotSaved {
                dir: expected_dir.clone()
            })
    );

    fs.set_fail_create_dir_all(false);
    rig.session.set_buffer_size(BufferChoice::Fixed(256));
    rig.pump();

    assert_eq!(rig.read_json()["buffer_size"], json!(256));
    assert!(
        !rig.session
            .status_notices()
            .contains(&Notice::SettingsNotSaved { dir: expected_dir })
    );
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

// ---- キャッシュの上限の保存 (C) ----

/// 設定の書き込みに失敗する `Rig` (設定フォルダを作れない)。 失敗させる偽の操作と、知らせに入る設定フォルダを返す。
fn rig_with_unwritable_settings() -> (Rig, Arc<FakeSettingsFs>, PathBuf) {
    let fs = FakeSettingsFs::new();
    fs.set_fail_create_dir_all(true);
    let rig = Rig::start(RigOptions {
        settings_fs: Some(Arc::clone(&fs) as Arc<dyn SettingsFs>),
        ..RigOptions::default()
    });
    let dir = settings_dir_beside(&rig.tmp.cache_dir());
    let expected_dir = PathBuf::from(format!("{}\\", dir.display()));
    (rig, fs, expected_dir)
}

/// 書き込みの知らせ (オーディオ設定と上限) だけを取り出す。
fn save_notices(rig: &Rig) -> Vec<Notice> {
    rig.session
        .status_notices()
        .into_iter()
        .filter(|notice| {
            matches!(
                notice,
                Notice::SettingsNotSaved { .. } | Notice::CacheLimitNotSaved { .. }
            )
        })
        .collect()
}

#[test]
fn c1_the_limit_is_read_at_startup_and_a_bad_limit_does_not_make_the_audio_settings_unreadable() {
    assert_eq!(Rig::new().session.cache_limit_gb(), 10);

    let stored = Rig::start(RigOptions {
        settings_json: Some(
            r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 37}"#,
        ),
        ..RigOptions::default()
    });
    assert_eq!(stored.session.cache_limit_gb(), 37);

    let bad = Rig::start(RigOptions {
        settings_json: Some(
            r#"{"output_device": null, "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 0}"#,
        ),
        ..RigOptions::default()
    });
    assert_eq!(bad.session.cache_limit_gb(), 10);
    assert_eq!(bad.session.audio_settings().rate, RateChoice::Fixed(48000));
    assert!(
        !bad.session
            .status_notices()
            .contains(&Notice::SettingsUnreadable)
    );
}

#[test]
fn c12_a_failed_limit_write_shows_its_notice_and_the_next_success_clears_both() {
    // 上限を変えて成功した書き込みが、両方の知らせを消す
    let (mut rig, fs, expected_dir) = rig_with_unwritable_settings();
    rig.session.store_cache_limit_gb(20);
    rig.pump();
    assert_eq!(rig.session.cache_limit_gb(), 20);
    assert_eq!(
        save_notices(&rig),
        vec![Notice::CacheLimitNotSaved {
            dir: expected_dir.clone()
        }]
    );

    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();
    assert_eq!(
        save_notices(&rig),
        vec![
            Notice::SettingsNotSaved {
                dir: expected_dir.clone()
            },
            Notice::CacheLimitNotSaved {
                dir: expected_dir.clone()
            },
        ]
    );

    fs.set_fail_create_dir_all(false);
    rig.session.store_cache_limit_gb(30);
    rig.pump();
    assert_eq!(save_notices(&rig), vec![]);
    assert_eq!(rig.session.cache_limit_gb(), 30);
    assert_eq!(rig.read_json()["cache_limit_gb"], json!(30));

    // オーディオ設定を変えて成功した書き込みも、両方の知らせを消す
    let (mut rig, fs, expected_dir) = rig_with_unwritable_settings();
    rig.session.store_cache_limit_gb(20);
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();
    assert_eq!(
        save_notices(&rig),
        vec![
            Notice::SettingsNotSaved {
                dir: expected_dir.clone()
            },
            Notice::CacheLimitNotSaved { dir: expected_dir },
        ]
    );

    fs.set_fail_create_dir_all(false);
    rig.session.set_buffer_size(BufferChoice::Fixed(256));
    rig.pump();
    assert_eq!(save_notices(&rig), vec![]);
    assert_eq!(rig.read_json()["buffer_size"], json!(256));
    assert_eq!(rig.read_json()["cache_limit_gb"], json!(20));
}

#[test]
fn c12_a_failed_audio_write_shows_only_the_audio_notice() {
    let (mut rig, _fs, expected_dir) = rig_with_unwritable_settings();
    rig.session.set_buffer_size(BufferChoice::Fixed(512));
    rig.pump();
    assert_eq!(
        save_notices(&rig),
        vec![Notice::SettingsNotSaved { dir: expected_dir }]
    );
}

#[test]
fn c16_a_limit_change_after_an_unreadable_file_writes_the_defaults_and_keeps_the_notice() {
    let mut rig = Rig::start(RigOptions {
        settings_json: Some("{"),
        ..RigOptions::default()
    });
    let attempts = rig.session.output_open_attempts();

    rig.session.store_cache_limit_gb(20);
    rig.pump();

    // 起動時のファイルは JSON ではないので、書き換えられていなければ読めない
    let written: Option<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(rig.settings_json_path()).unwrap()).ok();
    assert_eq!(
        written,
        Some(
            json!({"output_device": null, "sample_rate": "match_cover_vocal", "buffer_size": "device_default", "cache_limit_gb": 20, "separation_model": "distilled"})
        )
    );
    assert!(
        rig.session
            .status_notices()
            .contains(&Notice::SettingsUnreadable)
    );
    // ストリームを開き直さない
    assert_eq!(rig.session.output_open_attempts(), attempts);
}

#[test]
fn c16_a_limit_change_with_a_missing_device_keeps_its_name_and_the_notice() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device("Other", true, &[48000])],
        settings_json: Some(speakers_settings()),
        ..RigOptions::default()
    });
    let attempts = rig.session.output_open_attempts();

    rig.session.store_cache_limit_gb(20);
    rig.pump();

    assert_eq!(
        rig.read_json(),
        json!({"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 20, "separation_model": "distilled"})
    );
    assert!(
        rig.session
            .status_notices()
            .contains(&Notice::SavedDeviceMissing {
                name: SPEAKERS.to_string()
            })
    );
    assert_eq!(rig.session.output_open_attempts(), attempts);
}

#[test]
fn c16_an_audio_change_still_clears_both_notices() {
    let mut unreadable = Rig::start(RigOptions {
        settings_json: Some("{"),
        ..RigOptions::default()
    });
    unreadable.session.store_cache_limit_gb(20);
    unreadable.pump();
    unreadable.session.set_buffer_size(BufferChoice::Fixed(512));
    unreadable.pump();
    assert!(
        !unreadable
            .session
            .status_notices()
            .contains(&Notice::SettingsUnreadable)
    );
    assert_eq!(unreadable.read_json()["cache_limit_gb"], json!(20));

    let mut missing = Rig::start(RigOptions {
        devices: vec![device("Other", true, &[48000])],
        settings_json: Some(speakers_settings()),
        ..RigOptions::default()
    });
    missing.session.store_cache_limit_gb(20);
    missing.pump();
    missing.session.set_buffer_size(BufferChoice::Fixed(256));
    missing.pump();
    assert!(
        !missing
            .session
            .status_notices()
            .iter()
            .any(|notice| matches!(notice, Notice::SavedDeviceMissing { .. }))
    );
    assert_eq!(missing.read_json()["cache_limit_gb"], json!(20));
}

#[test]
fn c16_a_limit_change_without_notices_writes_the_current_settings_and_adds_none() {
    let mut rig = Rig::start(RigOptions {
        settings_json: Some(speakers_settings()),
        ..RigOptions::default()
    });
    assert_eq!(rig.session.status_notices(), vec![]);

    rig.session.store_cache_limit_gb(20);
    rig.pump();

    assert_eq!(
        rig.read_json(),
        json!({"output_device": "Speakers (Test)", "sample_rate": 48000, "buffer_size": 512, "cache_limit_gb": 20, "separation_model": "distilled"})
    );
    assert_eq!(rig.session.status_notices(), vec![]);
}

// ---- 描画と独立したコールバック (RT) ----

struct NoopObserver;

impl vox_io::LoadObserver for NoopObserver {
    fn progress(&self, _stage: vox_io::Stage, _fraction: f64) -> vox_io::Flow {
        vox_io::Flow::Continue
    }
}

#[test]
fn rt3_the_callback_is_not_blocked_while_the_ui_thread_is_inside_a_slow_session_call() {
    let slow = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    // セッションの操作 (読み込みの開始) の途中で 500 ms 眠る偽の処理
    let hook: ObserverHook = {
        let slow = Arc::clone(&slow);
        Arc::new(move |_| {
            if slow.load(Ordering::SeqCst) {
                let _ = entered_tx.send(());
                std::thread::sleep(Duration::from_millis(500));
            }
            Arc::new(NoopObserver)
        })
    };
    let mut rig = Rig::start(RigOptions {
        observer_hook: Some(hook),
        ..RigOptions::default()
    });
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    let path = rig
        .tmp
        .write("slow.wav", &wav_f32(1, 48000, &numbered(48000)));

    slow.store(true, Ordering::SeqCst);
    let fake = rig.fake.clone();
    let worker = std::thread::spawn(move || {
        entered_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("セッションの操作が始まる");
        let started = Instant::now();
        let out = fake.callback(256).expect("ストリームを開いている");
        (started.elapsed(), out)
    });
    let started = Instant::now();
    rig.session.start_load(TrackRole::Karaoke, path);
    let ui_elapsed = started.elapsed();
    let (elapsed, out) = worker.join().unwrap();

    assert!(ui_elapsed >= Duration::from_millis(500), "{ui_elapsed:?}");
    assert!(elapsed < Duration::from_millis(100), "{elapsed:?}");
    assert!(out.iter().any(|sample| *sample != 0.0));
}

/// RT8・RT11 の準備: キューの容量 1、番号付きの信号のトラック A を再生位置 0 から再生して 1024 フレーム読み、
/// キューをループの切替の操作で埋める。
fn queue_full_rig() -> Rig {
    let mut rig = Rig::start(RigOptions {
        engine_config: EngineConfig {
            command_capacity: 1,
            ..EngineConfig::default()
        },
        ..RigOptions::default()
    });
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    let first = rig.read(1024);
    assert_eq!(first, numbered(48000)[..1024].to_vec());
    rig.session.set_loop(true);
    rig
}

/// 44100 Hz、モノラル、44100 フレームで、フレーム 22050 だけが 1.0 のトラックの信号。
fn spike_44100() -> Vec<f32> {
    let mut samples = vec![0.0; 44100];
    samples[22050] = 1.0;
    samples
}

/// 通算 28000 フレームまで 256 フレームずつ読み、そのたびに送り直す。 通算のフレーム 20000 以上 28000 未満で、
/// 左と番号付きの信号の差の絶対値が最大になるフレーム番号を返す。
fn read_to_28000_and_find_the_peak(rig: &mut Rig, mut total: usize) -> usize {
    let signal = numbered(48000);
    let mut best = (0.0_f32, 0_usize);
    while total < 28000 {
        let frames = 256.min(28000 - total);
        rig.events.extend(rig.session.poll());
        let out = rig.read(frames);
        for (offset, sample) in out.iter().enumerate() {
            let frame = total + offset;
            if frame >= 20000 {
                let difference = (sample - signal[frame % 48000]).abs();
                if difference > best.0 {
                    best = (difference, frame);
                }
            }
        }
        total += frames;
    }
    best.1
}

#[test]
fn rt8_a_track_added_while_the_queue_is_full_is_sent_later_without_a_gap_or_shift() {
    let mut rig = queue_full_rig();
    rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    assert!(rig.session.playback().queue_counts().1 >= 1);

    let before_resend = rig.read(256);
    assert_eq!(before_resend, numbered(48000)[1024..1280].to_vec());

    let peak = read_to_28000_and_find_the_peak(&mut rig, 1280);
    assert!((23999..=24001).contains(&peak), "{peak}");
}

#[test]
fn rt11_two_tracks_added_while_the_queue_is_full_become_audible_together() {
    let mut rig = queue_full_rig();
    let b = rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    let c = rig.load(TrackRole::OriginalMix, 44100, &spike_44100());
    assert_ne!(b, c);
    // オリジナルはミュートで加わるので外す。 キューは満杯のままで、2 本とも受け渡し待ち。
    assert!(rig.session.apply(Command::SetMute {
        track: c,
        on: false
    }));
    assert_eq!(rig.session.engine_handle().resampler_count(), 0);

    let before_resend = rig.read(256);
    assert_eq!(before_resend, numbered(48000)[1024..1280].to_vec());
    assert_eq!(rig.session.engine_handle().resampler_count(), 0);

    let signal = numbered(48000);
    let mut total = 1280;
    let mut best = (0.0_f32, 0_usize);
    while total < 28000 {
        let frames = 256.min(28000 - total);
        rig.events.extend(rig.session.poll());
        let out = rig.read(frames);
        let count = rig.session.engine_handle().resampler_count();
        assert!(count == 0 || count == 2, "{count}");
        for (offset, sample) in out.iter().enumerate() {
            let frame = total + offset;
            if frame >= 20000 {
                let difference = (sample - signal[frame % 48000]).abs();
                if difference > best.0 {
                    best = (difference, frame);
                }
            }
        }
        total += frames;
    }

    assert!((23999..=24001).contains(&best.1), "{}", best.1);
    assert_eq!(rig.session.engine_handle().resampler_count(), 2);
}

#[test]
fn rt11_a_replacement_that_needs_no_new_resampler_is_sent_after_the_pending_delivery() {
    let mut rig = queue_full_rig();
    rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    rig.load(TrackRole::OriginalMix, 48000, &vec![0.0; 48000]);

    let before_resend = rig.read(256);
    assert_eq!(before_resend, numbered(48000)[1024..1280].to_vec());

    let peak = read_to_28000_and_find_the_peak(&mut rig, 1280);
    assert!((23999..=24001).contains(&peak), "{peak}");
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

// ---- 予備のリサンプラーの補充 (UI の生存性) ----

#[test]
fn a_spare_is_refilled_once_per_track_until_the_engine_takes_it_in() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    rig.session.play();
    rig.read(256);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    assert_eq!(rig.session.engine_handle().spare_count(), 1);

    // シークで予備が使われ、予備が足りなくなる
    rig.session.seek(Seconds(0.25));
    rig.read(256);
    assert_eq!(rig.session.engine_handle().tracks_wanting_spare().len(), 1);
    let pushed_before = rig.session.playback().queue_counts().0;

    rig.events.extend(rig.session.poll());
    let pushed_after_first = rig.session.playback().queue_counts().0;
    for _ in 0..5 {
        rig.events.extend(rig.session.poll());
    }
    let pushed_after_repeats = rig.session.playback().queue_counts().0;
    assert_eq!(pushed_after_first, pushed_before + 1);
    assert_eq!(pushed_after_repeats, pushed_after_first);

    // エンジンが取り込んだ後は、補充が要らなくなる
    rig.read(256);
    rig.events.extend(rig.session.poll());
    assert_eq!(rig.session.engine_handle().tracks_wanting_spare(), vec![]);
    assert_eq!(
        rig.session.playback().queue_counts().0,
        pushed_after_repeats
    );
}

#[test]
fn the_playhead_follows_the_engine_while_only_a_resampler_delivery_is_waiting_to_be_taken_in() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    rig.session.play();
    rig.read(256);
    // シークで予備が使われ、予備の補充が要る。 エンジンが位置を 12000 から 12256 へ進めた
    rig.session.seek(Seconds(0.25));
    rig.read(256);
    assert_eq!(rig.session.engine_handle().tracks_wanting_spare().len(), 1);
    let pushed_before = rig.session.playback().queue_counts().0;

    // 予備の補充を送った (エンジンはまだ取り込んでいない)。 操作はすべて取り込み済みなので、
    // 再生位置は、シーク時点の写し (12000) に戻らず、エンジンの値 (12256) を示す
    rig.events.extend(rig.session.poll());

    assert_eq!(rig.session.playback().queue_counts().0, pushed_before + 1);
    assert_eq!(rig.session.playhead_frames(), 12256);
    assert!(rig.session.is_playing());
}

#[test]
fn the_playhead_stays_on_the_copy_while_a_transport_operation_is_waiting_to_be_taken_in() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);

    // シークをエンジンが取り込む前は、写し (シーク先 12000) を示す。 取り込んだ後は、エンジンの値
    rig.session.seek(Seconds(0.25));
    assert_eq!(rig.session.playhead_frames(), 12000);
    rig.read(256);
    assert_eq!(rig.session.playhead_frames(), 12256);
}

#[test]
fn no_resampler_is_sent_for_a_track_that_needs_none_and_one_is_sent_once_for_a_track_that_does() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    assert_eq!(rig.session.playback().queue_counts(), (0, 0));
    assert_eq!(rig.session.engine_handle().tracks_wanting_spare(), vec![]);

    rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    assert_eq!(rig.session.playback().queue_counts(), (1, 0));
    for _ in 0..3 {
        rig.events.extend(rig.session.poll());
    }
    assert_eq!(rig.session.playback().queue_counts(), (1, 0));
}

// ---- 出力デバイスのコールバックの異常 (RT6) ----

#[test]
fn rt6_a_one_channel_callback_stops_playback_and_reports_the_device_as_unusable() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    rig.read(256);
    rig.events.clear();

    let out = rig.fake.callback_with_channels(256, 1).unwrap();
    assert!(out.iter().all(|sample| *sample == 0.0));
    rig.events.extend(rig.session.poll());
    rig.pump();

    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.is_playing());
    assert!(!rig.session.output_open());
    assert_eq!(rig.session.engine_handle().try_recv_error(), None);
}

#[test]
fn rt6_a_callback_over_the_frame_limit_stops_playback_and_one_at_the_limit_does_not() {
    let mut over = Rig::new();
    over.numbered_track(TrackRole::CoverVocal);
    over.session.play();
    over.events.clear();
    let out = over.fake.callback(16385).unwrap();
    assert!(out.iter().all(|sample| *sample == 0.0));
    assert_eq!(
        over.session.engine_handle().try_recv_error(),
        Some(EngineError::TooManyFrames)
    );
    // 取り出した後でも、UI がコールバックの異常として処理できるよう、もう一度起こす
    let mut over = Rig::new();
    over.numbered_track(TrackRole::CoverVocal);
    over.session.play();
    over.events.clear();
    let out = over.fake.callback(16385).unwrap();
    assert!(out.iter().all(|sample| *sample == 0.0));
    over.pump();
    assert_eq!(over.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!over.session.is_playing());
    assert!(!over.session.output_open());

    let mut at_limit = Rig::new();
    at_limit.numbered_track(TrackRole::CoverVocal);
    at_limit.session.play();
    at_limit.events.clear();
    let out = at_limit.read(16384);
    assert_eq!(at_limit.session.engine_handle().try_recv_error(), None);
    at_limit.pump();
    assert_eq!(out[0], 0.0000152587890625);
    assert_eq!(out[16383], 0.25);
    assert_eq!(at_limit.events, vec![]);
    assert!(at_limit.session.is_playing());
}

#[test]
fn rt6_a_one_channel_callback_while_stopped_reports_and_keeps_the_position() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.events.clear();

    let out = rig.fake.callback_with_channels(256, 1).unwrap();
    assert!(out.iter().all(|sample| *sample == 0.0));
    rig.pump();

    assert_eq!(rig.events, vec![Rig::unusable(SPEAKERS)]);
    assert!(!rig.session.output_open());
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn rt6_the_longest_resampler_input_fits_the_input_buffer() {
    let mut rig = Rig::start(RigOptions {
        devices: vec![device(SPEAKERS, true, &[8000, 48000])],
        ..RigOptions::default()
    });
    rig.load(TrackRole::CoverVocal, 8000, &vec![0.0; 40000]);
    rig.load(TrackRole::Karaoke, 384000, &vec![0.0; 800000]);
    assert_eq!(rig.session.output_rate(), 8000);
    rig.session.play();
    rig.events.clear();

    let out = rig.fake.callback(16384).unwrap();
    rig.pump();

    assert_eq!(out.len(), 32768);
    assert_eq!(rig.events, vec![]);
    assert!(rig.session.is_playing());
}

// ---- 再生中の編集の反映 (P)、ミキサーの設定 (G7)、プロジェクトの長さ (O6) ----
//
// 前文: 出力 48000 Hz の偽のデバイスで、すべてのサンプルが同じ値のモノラルのトラック (48000 Hz、48000 フレーム) を
// 再生し、コールバックの間でコマンドを適用する。

/// すべてのサンプルが `value` の、48000 Hz、モノラル、48000 フレームの信号。
fn constant(value: f32) -> Vec<f32> {
    vec![value; 48000]
}

/// コールバックを 4096 フレームずつ呼び、合計 `frames` フレームの左を集める。
fn read_many(rig: &Rig, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let mut remaining = frames;
    while remaining > 0 {
        let chunk = remaining.min(4096);
        out.extend(rig.read(chunk));
        remaining -= chunk;
    }
    out
}

/// 再生用スナップショットの (トラックの識別子, 入力の版番号) の並び。
fn input_versions(rig: &Rig) -> Vec<(u64, u64)> {
    rig.session
        .playback()
        .snapshot()
        .tracks
        .iter()
        .map(|track| (track.track.0, track.input_version))
        .collect()
}

/// キューに送れたメッセージの累計 (リサンプラーの受け渡しと、トランスポートの操作)。
fn pushed(rig: &Rig) -> u64 {
    rig.session.playback().queue_counts().0
}

/// 5120 フレームの左を 64 フレームずつの窓 80 個に分けたとき、どの窓も絶対値の最大が 0.45 以上。
fn assert_every_window_sounds(left: &[f32]) {
    assert_eq!(left.len(), 5120);
    for (index, window) in left.chunks(64).enumerate() {
        let peak = window.iter().fold(0.0_f32, |best, s| best.max(s.abs()));
        assert!(peak >= 0.45, "窓 {index}: {peak}");
    }
}

#[test]
fn p1_mute_and_pan_applied_between_callbacks_sound_from_the_next_callback() {
    let mut rig = Rig::new();
    let track = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    rig.session.play();

    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.5; 256]);
    assert_eq!(right, vec![0.5; 256]);

    // 係数の変更は、再生中の切り替えの 10 ms (480 フレーム) をかけて鳴る。 その後の 256 フレームで確かめる。
    assert!(rig.session.apply(Command::SetMute { track, on: true }));
    rig.read_stereo(480);
    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.0; 256]);
    assert_eq!(right, vec![0.0; 256]);

    assert!(rig.session.apply(Command::SetMute { track, on: false }));
    assert!(rig.session.apply(Command::SetPan { track, pan: -1.0 }));
    rig.read_stereo(480);
    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.5; 256]);
    assert_eq!(right, vec![0.0; 256]);
}

#[test]
fn p1_volume_applies_to_the_next_callback_and_undo_restores_it() {
    let mut rig = Rig::new();
    let track = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    rig.session.play();
    rig.read_stereo(256);

    // 係数の変更は、再生中の切り替えの 10 ms (480 フレーム) をかけて鳴る。 その後の 256 フレームで確かめる。
    assert!(rig.session.apply(Command::SetVolume { track, db: -60.0 }));
    rig.read_stereo(480);
    let (left, _) = rig.read_stereo(256);
    assert!(left.iter().all(|s| (s - 0.0005).abs() <= 1e-9), "{left:?}");

    assert!(rig.session.undo());
    rig.read_stereo(480);
    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.5; 256]);
    assert_eq!(right, vec![0.5; 256]);
}

#[test]
fn p3_editing_while_playing_never_allocates_in_the_callback() {
    let mut rig = Rig::new();
    let a = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    let b = rig.load(TrackRole::Karaoke, 44100, &vec![0.5; 44100]);
    let setup = [
        Command::SetVolume { track: a, db: -3.0 },
        Command::SetPan {
            track: a,
            pan: 0.25,
        },
        Command::SetFadeIn {
            track: a,
            samples: 100,
        },
        Command::SetFadeOut {
            track: a,
            samples: 100,
        },
        Command::SetOffset {
            track: a,
            samples: FrameOffset(10),
        },
        Command::SetMute { track: a, on: true },
        Command::SetVolume { track: b, db: -6.0 },
        Command::SetPan {
            track: b,
            pan: -0.25,
        },
        Command::SetFadeIn {
            track: b,
            samples: 200,
        },
        Command::SetFadeOut {
            track: b,
            samples: 200,
        },
        Command::SetOffset {
            track: b,
            samples: FrameOffset(20),
        },
        Command::SetSolo { track: b, on: true },
    ];
    for command in setup {
        assert!(rig.session.apply(command.clone()), "{command:?}");
    }
    rig.session.play();
    rig.read(256);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);

    // 係数の変更は再生中の切り替えの 10 ms (480 フレーム) をかけて鳴り、その間は次の版を採用しない。
    // 各操作の後は、切り替えが終わって次の版が採用されるまで (256 フレームを 3 回) 読む。
    let settle = |rig: &Rig| {
        for _ in 0..3 {
            rig.read(256);
        }
    };
    let steps = [
        Command::SetVolume { track: a, db: -9.0 },
        Command::SetOffset {
            track: b,
            samples: FrameOffset(441),
        },
        Command::SetFadeIn {
            track: b,
            samples: 300,
        },
        Command::SetPan { track: a, pan: 0.5 },
        Command::SetMute {
            track: a,
            on: false,
        },
        Command::SetSolo {
            track: b,
            on: false,
        },
        Command::RemoveTrack { track: b },
    ];
    for command in steps {
        assert!(rig.session.apply(command.clone()), "{command:?}");
        settle(&rig);
    }
    assert_eq!(rig.session.engine_handle().resampler_count(), 0);

    // 削除の Undo (戻るトラックにリサンプラーと予備を添えて差し替える)、Redo、もう一度 Undo
    assert!(rig.session.undo());
    settle(&rig);
    assert!(rig.session.redo());
    settle(&rig);
    assert!(rig.session.undo());
    settle(&rig);
    // ここまでの各コマンドの Undo と Redo を合わせて 10 回
    for _ in 0..5 {
        assert!(rig.session.undo());
        settle(&rig);
    }
    for _ in 0..5 {
        assert!(rig.session.redo());
        settle(&rig);
    }
    settle(&rig);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

#[test]
fn p3_a_resampled_track_returning_by_undo_gets_a_new_resampler_and_sounds_at_its_own_time() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    let spike = rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    rig.session.play();
    rig.read(1024);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    let before = pushed(&rig);

    assert!(rig.session.apply(Command::RemoveTrack { track: spike }));
    assert_eq!(pushed(&rig), before);
    rig.read(1024);
    assert_eq!(rig.session.engine_handle().resampler_count(), 0);

    assert!(rig.session.undo());
    assert_eq!(pushed(&rig), before + 1);
    let peak = read_to_28000_and_find_the_peak(&mut rig, 2048);
    assert!((23999..=24001).contains(&peak), "{peak}");
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

#[test]
fn p4_removing_a_track_while_playing_drops_it_from_the_next_callback() {
    let mut rig = Rig::new();
    rig.load(TrackRole::CoverVocal, 48000, &constant(0.25));
    let loud = rig.load(TrackRole::Karaoke, 48000, &constant(0.5));
    rig.session.play();

    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.75; 256]);
    assert_eq!(right, vec![0.75; 256]);

    assert!(rig.session.apply(Command::RemoveTrack { track: loud }));
    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.25; 256]);
    assert_eq!(right, vec![0.25; 256]);
}

/// P5・P6・P7 の準備: 出力 48000 Hz で、44100 Hz の正弦波のトラックを 0 から再生し、4 回コールバックを呼ぶ。
fn resampled_sine_rig() -> (Rig, TrackId) {
    let mut rig = Rig::new();
    let track = rig.load(
        TrackRole::Karaoke,
        44100,
        &vox_testkit::sine(44100, 1000.0, 0.5, 88200),
    );
    assert_eq!(rig.session.output_rate(), 48000);
    rig.session.play();
    for _ in 0..4 {
        assert_eq!(rig.read(256).len(), 256);
    }
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    (rig, track)
}

#[test]
fn p5_renaming_while_playing_keeps_the_resampler_and_the_sound() {
    let (mut rig, track) = resampled_sine_rig();
    let before = pushed(&rig);
    let mut left = Vec::new();

    for n in 1..=20 {
        let name = format!("n{n}");
        assert!(rig.session.apply(Command::SetName { track, name }));
        let out = rig.read(256);
        assert_eq!(out.len(), 256);
        left.extend(out);
    }

    assert_every_window_sounds(&left);
    // リサンプラーを作り直していない (新しいリサンプラーを送っていない)
    assert_eq!(pushed(&rig), before);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

#[test]
fn p6_a_volume_drag_transaction_keeps_the_resampler_and_the_sound() {
    let (mut rig, track) = resampled_sine_rig();
    let before = pushed(&rig);
    let mut left = Vec::new();

    assert!(rig.session.begin_transaction());
    for n in 0..20 {
        let db = if n % 2 == 0 { 0.0 } else { -0.5 };
        rig.session
            .update_transaction(Command::SetVolume { track, db });
        let out = rig.read(256);
        assert_eq!(out.len(), 256);
        left.extend(out);
    }

    assert_every_window_sounds(&left);
    assert_eq!(pushed(&rig), before);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    assert!(rig.session.commit_transaction());
}

#[test]
fn p6_a_transaction_update_applies_from_the_next_callback() {
    let mut rig = Rig::new();
    let track = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    rig.session.play();
    rig.read(256);

    assert!(rig.session.begin_transaction());
    rig.session
        .update_transaction(Command::SetMute { track, on: true });
    // 係数の変更は再生中の切り替えの 10 ms (480 フレーム) をかけて鳴る。 切り替えの 10 ms の後に確かめる。
    rig.read_stereo(480);
    let (left, _) = rig.read_stereo(256);
    assert_eq!(left, vec![0.0; 256]);
    // commit は見える版を変えないため、音も変わらない
    assert!(rig.session.commit_transaction());
    let (left, _) = rig.read_stereo(256);
    assert_eq!(left, vec![0.0; 256]);

    // 破棄すると、仮の版の前の音に戻る
    assert!(rig.session.undo());
    assert!(rig.session.begin_transaction());
    rig.session
        .update_transaction(Command::SetMute { track, on: true });
    assert_eq!(rig.read(256), vec![0.0; 256]);
    rig.session.discard_transaction();
    // 切り替えの 10 ms の後に確かめる。
    rig.read(480);
    assert_eq!(rig.read(256), vec![0.5; 256]);
}

#[test]
fn p6_reverting_the_transaction_draft_returns_the_sound_to_the_base() {
    let mut rig = Rig::new();
    let track = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    rig.session.play();
    rig.read(256);

    assert!(rig.session.begin_transaction());
    rig.session
        .update_transaction(Command::SetMute { track, on: true });
    rig.read_stereo(480);
    assert_eq!(rig.read(256), vec![0.0; 256], "仮の版は消音");

    // 仮の版を基の版に戻すと、再生にも知らせが届き、基の版の音に戻る (切り替えの 10 ms の後に確かめる)
    rig.session.revert_transaction_draft();
    assert!(rig.session.in_transaction());
    rig.read(480);
    assert_eq!(rig.read(256), vec![0.5; 256]);
    assert!(!rig.session.commit_transaction());
}

#[test]
fn p7_an_offset_change_rebuilds_the_resampler_once_and_a_pan_change_does_not() {
    let (mut rig, track) = resampled_sine_rig();
    let before = pushed(&rig);
    assert_eq!(rig.session.playback().queue_counts().1, 0);

    assert!(rig.session.apply(Command::SetOffset {
        track,
        samples: FrameOffset(441)
    }));
    assert_eq!(rig.read(256).len(), 256);
    assert_eq!(pushed(&rig), before + 1);

    assert!(rig.session.apply(Command::SetPan { track, pan: 0.5 }));
    assert_eq!(rig.read(256).len(), 256);
    assert_eq!(pushed(&rig), before + 1);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

#[test]
fn p7_a_fade_change_rebuilds_the_resampler_once() {
    let (mut rig, track) = resampled_sine_rig();
    let before = pushed(&rig);

    assert!(rig.session.apply(Command::SetFadeOut {
        track,
        samples: 100
    }));
    assert_eq!(rig.read(256).len(), 256);
    assert_eq!(pushed(&rig), before + 1);

    assert!(rig.session.apply(Command::SetVolume { track, db: -6.0 }));
    assert_eq!(rig.read(256).len(), 256);
    assert_eq!(pushed(&rig), before + 1);
}

#[test]
fn p8_removing_the_longest_track_while_playing_shortens_the_end_to_the_latest_one() {
    let mut rig = Rig::new();
    let long = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    rig.load(TrackRole::Karaoke, 48000, &vec![0.25; 24000]);
    rig.session.play();
    assert_eq!(rig.read(1024), vec![0.75; 1024]);

    assert!(rig.session.apply(Command::RemoveTrack { track: long }));
    // 通算フレーム 23999 の手前まで (22975 フレーム): まだ再生中
    assert_eq!(read_many(&rig, 22975), vec![0.25; 22975]);
    assert!(rig.session.is_playing());
    // 通算フレーム 23999 の左が 0.25。 24000 フレームで再生が止まる
    assert_eq!(rig.read(1), vec![0.25]);
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 24000);
    assert_eq!(rig.read(256), vec![0.0; 256]);
    assert_eq!(rig.session.playhead_frames(), 24000);
}

#[test]
fn p9_a_selection_plays_to_its_end_after_the_longest_track_is_removed() {
    let mut rig = Rig::new();
    let long = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    rig.load(TrackRole::Karaoke, 48000, &vec![0.25; 24000]);
    rig.session
        .set_selection(Some((Seconds(0.0), Seconds(1.0))));
    rig.session.play();
    assert_eq!(rig.read(1024), vec![0.75; 1024]);

    assert!(rig.session.apply(Command::RemoveTrack { track: long }));
    // 通算フレーム 23999 まで 0.25、24000 以降は 0.0
    let first = read_many(&rig, 22976);
    assert_eq!(first, vec![0.25; 22976]);
    let silence = read_many(&rig, 23999);
    assert_eq!(silence, vec![0.0; 23999]);
    // 通算 47999 フレームを読んだ時点では、まだ終点に達していない
    assert!(rig.session.is_playing());
    // 通算 48000 フレームで終点に達し、止まって、範囲選択の始点に戻る
    assert_eq!(rig.read(1), vec![0.0]);
    assert!(!rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 0);
}

#[test]
fn p10_removing_and_restoring_the_cover_vocal_follows_the_rate_rules() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::Karaoke);
    let cover = rig.load(TrackRole::CoverVocal, 44100, &vec![0.0; 44100]);
    assert_eq!(rig.session.output_open_attempts(), 2);
    assert_eq!(rig.session.output_rate(), 44100);

    // (a) 停止中に削除する: 歌ってみたボーカルがなく、既定の 48000 にする
    assert!(rig.session.apply(Command::RemoveTrack { track: cover }));
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 3);
    assert_eq!(rig.session.output_rate(), 48000);

    // (b) 続けて Undo する
    assert!(rig.session.undo());
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 4);
    assert_eq!(rig.session.output_rate(), 44100);

    // (c) 再生中の削除 (Redo) は開き直さない
    rig.session.play();
    rig.read(1024);
    assert!(rig.session.redo());
    assert_eq!(rig.read(256).len(), 256);
    assert_eq!(rig.session.output_open_attempts(), 4);
    assert_eq!(rig.session.output_rate(), 44100);
    assert!(rig.session.is_playing());

    // (d) 一時停止すると開き直す
    rig.session.pause();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 5);
    assert_eq!(rig.session.output_rate(), 48000);

    // (e) 再生中に Undo で戻しても開き直さない
    rig.session.play();
    rig.read(256);
    assert!(rig.session.undo());
    assert_eq!(rig.read(256).len(), 256);
    assert_eq!(rig.session.output_open_attempts(), 5);
    assert_eq!(rig.session.output_rate(), 48000);
    assert!(rig.session.is_playing());

    // (f) 停止すると開き直す
    rig.session.stop();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 6);
    assert_eq!(rig.session.output_rate(), 44100);

    // (g) 再生中に削除して戻し、元のレートに戻った場合は、一時停止しても開き直さない
    rig.session.play();
    rig.read(256);
    assert!(rig.session.apply(Command::RemoveTrack { track: cover }));
    rig.read(256);
    assert!(rig.session.undo());
    rig.read(256);
    rig.session.pause();
    rig.pump();
    assert_eq!(rig.session.output_open_attempts(), 6);
    assert_eq!(rig.session.output_rate(), 44100);
}

#[test]
fn an_original_track_is_silent_until_its_mute_is_removed() {
    for role in [TrackRole::OriginalMix, TrackRole::OriginalVocal] {
        let mut rig = Rig::new();
        let track = rig.load(role, 48000, &constant(0.5));
        rig.session.play();

        let (left, right) = rig.read_stereo(256);
        assert_eq!(left, vec![0.0; 256], "{role:?}");
        assert_eq!(right, vec![0.0; 256], "{role:?}");

        // 係数の変更は、再生中の切り替えの 10 ms (480 フレーム) をかけて鳴る。
        assert!(rig.session.apply(Command::SetMute { track, on: false }));
        rig.read_stereo(480);
        let (left, right) = rig.read_stereo(256);
        assert_eq!(left, vec![0.5; 256], "{role:?}");
        assert_eq!(right, vec![0.5; 256], "{role:?}");
    }
}

#[test]
fn soloing_a_muted_original_track_silences_everything() {
    let mut rig = Rig::new();
    rig.load(TrackRole::Karaoke, 48000, &constant(0.25));
    let original = rig.load(TrackRole::OriginalMix, 48000, &constant(0.5));
    assert!(rig.session.apply(Command::SetSolo {
        track: original,
        on: true
    }));
    rig.session.play();

    let (left, right) = rig.read_stereo(256);
    assert_eq!(left, vec![0.0; 256]);
    assert_eq!(right, vec![0.0; 256]);
}

/// G7: 0.125、0.25、0.5 のトラック A、B、C を鳴らし、`edit` を適用した後の最初のフレームの (左, 右)。
/// C はオリジナルでミュートして加わるので、`edit` の前にミュートを外す。
fn g7_first_frame(edit: impl FnOnce(&mut Session, [TrackId; 3])) -> (f32, f32) {
    let mut rig = Rig::new();
    let a = rig.load(TrackRole::CoverVocal, 48000, &constant(0.125));
    let b = rig.load(TrackRole::Karaoke, 48000, &constant(0.25));
    let c = rig.load(TrackRole::OriginalMix, 48000, &constant(0.5));
    assert!(rig.session.apply(Command::SetMute {
        track: c,
        on: false
    }));
    edit(&mut rig.session, [a, b, c]);
    rig.session.play();
    let (left, right) = rig.read_stereo(256);
    (left[0], right[0])
}

#[test]
fn g7_a_without_settings_all_tracks_sound() {
    assert_eq!(g7_first_frame(|_, _| {}), (0.875, 0.875));
}

#[test]
fn g7_b_a_muted_track_is_silent() {
    let result = g7_first_frame(|session, [a, _, _]| {
        assert!(session.apply(Command::SetMute { track: a, on: true }));
    });
    assert_eq!(result, (0.75, 0.75));
}

#[test]
fn g7_c_only_the_solo_track_sounds() {
    let result = g7_first_frame(|session, [_, b, _]| {
        assert!(session.apply(Command::SetSolo { track: b, on: true }));
    });
    assert_eq!(result, (0.25, 0.25));
}

#[test]
fn g7_d_a_muted_solo_track_makes_everything_silent() {
    let result = g7_first_frame(|session, [_, b, _]| {
        assert!(session.apply(Command::SetSolo { track: b, on: true }));
        assert!(session.apply(Command::SetMute { track: b, on: true }));
    });
    assert_eq!(result, (0.0, 0.0));
}

#[test]
fn g7_e_two_solo_tracks_sound_together() {
    let result = g7_first_frame(|session, [a, b, _]| {
        assert!(session.apply(Command::SetSolo { track: a, on: true }));
        assert!(session.apply(Command::SetSolo { track: b, on: true }));
    });
    assert_eq!(result, (0.375, 0.375));
}

#[test]
fn g7_f_hiding_a_track_does_not_silence_it() {
    let result = g7_first_frame(|session, [a, _, _]| {
        assert!(session.apply(Command::SetVisible {
            track: a,
            visible: false
        }));
    });
    assert_eq!(result, (0.875, 0.875));
}

#[test]
fn g7_solo_is_released_when_the_solo_track_is_removed() {
    let result = g7_first_frame(|session, [a, b, _]| {
        assert!(session.apply(Command::SetSolo { track: b, on: true }));
        assert!(session.apply(Command::RemoveTrack { track: b }));
        assert!(session.apply(Command::SetMute { track: a, on: true }));
    });
    // ソロのトラックが消えたので、ミュートでないトラック (C) だけが鳴る
    assert_eq!(result, (0.5, 0.5));
}

#[test]
fn o6_the_project_length_is_the_latest_track_end_and_never_below_zero() {
    let mut rig = Rig::new();
    assert_eq!(rig.session.project_seconds(), Seconds(0.0));
    let a = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    assert_eq!(rig.session.project_seconds(), Seconds(1.0));

    let offset = |track, samples| Command::SetOffset {
        track,
        samples: FrameOffset(samples),
    };
    assert!(rig.session.apply(offset(a, 48000)));
    assert_eq!(rig.session.project_seconds(), Seconds(2.0));
    assert!(rig.session.apply(offset(a, -96000)));
    assert_eq!(rig.session.project_seconds(), Seconds(0.0));
    // ちょうど 0 になる境目と、その 1 サンプル手前
    assert!(rig.session.apply(offset(a, -48000)));
    assert_eq!(rig.session.project_seconds(), Seconds(0.0));
    assert!(rig.session.apply(offset(a, -47999)));
    let length = rig.session.project_seconds().0;
    assert!((length - 2.0833333333333333e-5).abs() < 1e-12, "{length}");
}

#[test]
fn o6_the_project_length_is_the_maximum_over_tracks_of_their_own_rates() {
    let mut rig = Rig::new();
    let a = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));
    let b = rig.load(TrackRole::Karaoke, 44100, &vec![0.5; 44100]);
    assert!(rig.session.apply(Command::SetOffset {
        track: a,
        samples: FrameOffset(24000)
    }));
    assert!(rig.session.apply(Command::SetOffset {
        track: b,
        samples: FrameOffset(88200)
    }));
    assert_eq!(rig.session.project_seconds(), Seconds(3.0));

    // 一方の終端が 0 未満でも、もう一方の終端が長さになる
    assert!(rig.session.apply(Command::SetOffset {
        track: b,
        samples: FrameOffset(-88200)
    }));
    assert_eq!(rig.session.project_seconds(), Seconds(1.5));
}

#[test]
fn o6_the_project_length_follows_the_draft_of_a_transaction() {
    let mut rig = Rig::new();
    let a = rig.load(TrackRole::CoverVocal, 48000, &constant(0.5));

    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(Command::SetOffset {
        track: a,
        samples: FrameOffset(48000),
    });
    assert_eq!(rig.session.project_seconds(), Seconds(2.0));
    rig.session.discard_transaction();
    assert_eq!(rig.session.project_seconds(), Seconds(1.0));
}

// ---- 入力の版番号 ----

#[test]
fn input_versions_change_only_for_new_tracks_and_offset_or_fade_changes() {
    let mut rig = Rig::new();
    let a = rig.numbered_track(TrackRole::CoverVocal);
    assert_eq!(input_versions(&rig), vec![(1, 1)]);
    let b = rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    assert_eq!(input_versions(&rig), vec![(1, 1), (2, 2)]);
    let unchanged = vec![(1, 1), (2, 2)];

    // 名前・音量・パン・ミュート・ソロ・表示の変更では変わらない
    let settings = [
        Command::SetName {
            track: a,
            name: "x".to_string(),
        },
        Command::SetVolume { track: a, db: -6.0 },
        Command::SetPan { track: a, pan: 0.5 },
        Command::SetMute { track: a, on: true },
        Command::SetSolo { track: a, on: true },
        Command::SetVisible {
            track: a,
            visible: false,
        },
    ];
    for command in settings {
        assert!(rig.session.apply(command.clone()), "{command:?}");
        assert_eq!(input_versions(&rig), unchanged, "{command:?}");
    }

    // ほかのトラックの削除では変わらない
    assert!(rig.session.apply(Command::RemoveTrack { track: b }));
    assert_eq!(input_versions(&rig), vec![(1, 1)]);

    // 開始位置補正とフェードの変更ではカウンターを 1 増やした値になる
    assert!(rig.session.apply(Command::SetOffset {
        track: a,
        samples: FrameOffset(441)
    }));
    assert_eq!(input_versions(&rig), vec![(1, 3)]);
    assert!(rig.session.apply(Command::SetFadeIn {
        track: a,
        samples: 100
    }));
    assert_eq!(input_versions(&rig), vec![(1, 4)]);
    assert!(rig.session.apply(Command::SetFadeOut {
        track: a,
        samples: 100
    }));
    assert_eq!(input_versions(&rig), vec![(1, 5)]);
    // 同じ値の設定は版を変えず、番号も変えない
    assert!(!rig.session.apply(Command::SetFadeOut {
        track: a,
        samples: 100
    }));
    assert_eq!(input_versions(&rig), vec![(1, 5)]);

    // Undo と Redo でも、フェードが変われば新しい番号になる
    assert!(rig.session.undo());
    assert_eq!(input_versions(&rig), vec![(1, 6)]);
    assert!(rig.session.redo());
    assert_eq!(input_versions(&rig), vec![(1, 7)]);

    // フェードアウト・フェードイン・開始位置補正を戻す (8、9、10)。 続けて、削除の Undo で戻るトラックは新しい番号
    for expected in [8, 9, 10] {
        assert!(rig.session.undo());
        assert_eq!(input_versions(&rig), vec![(1, expected)]);
    }
    assert!(rig.session.undo());
    assert_eq!(input_versions(&rig), vec![(1, 10), (2, 11)]);

    // 設定だけの Undo と Redo では、どの番号も変わらない
    assert!(rig.session.undo());
    assert_eq!(input_versions(&rig), vec![(1, 10), (2, 11)]);
    assert!(rig.session.redo());
    assert_eq!(input_versions(&rig), vec![(1, 10), (2, 11)]);
}

#[test]
fn input_versions_are_new_for_every_update_of_an_offset_transaction() {
    let mut rig = Rig::new();
    let a = rig.numbered_track(TrackRole::CoverVocal);
    assert_eq!(input_versions(&rig), vec![(1, 1)]);
    let offset = |samples| Command::SetOffset {
        track: a,
        samples: FrameOffset(samples),
    };

    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(offset(10));
    assert_eq!(input_versions(&rig), vec![(1, 2)]);
    rig.session.update_transaction(offset(20));
    assert_eq!(input_versions(&rig), vec![(1, 3)]);
    // 開始位置補正とフェードでない更新と、値が変わらない更新では変わらない
    rig.session
        .update_transaction(Command::SetVolume { track: a, db: -6.0 });
    assert_eq!(input_versions(&rig), vec![(1, 3)]);
    rig.session.update_transaction(offset(20));
    assert_eq!(input_versions(&rig), vec![(1, 3)]);
    // commit は見える版を変えないので、番号も変えない
    assert!(rig.session.commit_transaction());
    assert_eq!(input_versions(&rig), vec![(1, 3)]);

    // 破棄で見える版が戻れば、戻った開始位置補正に新しい番号を振る
    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(offset(30));
    assert_eq!(input_versions(&rig), vec![(1, 4)]);
    rig.session.discard_transaction();
    assert_eq!(input_versions(&rig), vec![(1, 5)]);
}

#[test]
fn a_reused_track_id_after_undo_gets_a_new_input_version() {
    let mut rig = Rig::new();
    let first = rig.numbered_track(TrackRole::CoverVocal);
    assert_eq!(first, TrackId(1));
    assert_eq!(input_versions(&rig), vec![(1, 1)]);

    assert!(rig.session.undo());
    assert_eq!(input_versions(&rig), vec![]);
    // 識別子は Undo で戻り、別のソースのトラックが同じ識別子を受け取る
    let second = rig.load(TrackRole::Karaoke, 44100, &spike_44100());
    assert_eq!(second, TrackId(1));
    assert_eq!(input_versions(&rig), vec![(1, 2)]);
}

// ---- トラックの追加の経路 ----

#[test]
fn applying_an_add_track_command_directly_updates_playback_and_reports_the_addition() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    let source = rig.session.document().tracks()[0].source;
    let renders = rig.session.render_count();
    rig.events.clear();

    assert!(rig.session.apply(Command::AddTrack {
        role: TrackRole::Karaoke,
        source,
        name: "copy".to_string(),
    }));

    assert_eq!(input_versions(&rig), vec![(1, 1), (2, 2)]);
    // 同じソースのセグメントは、キャッシュから使う
    assert_eq!(rig.session.render_count(), renders);
    assert_eq!(
        rig.session.poll(),
        vec![SessionEvent::TrackAdded(TrackId(2))]
    );
    assert_eq!(rig.session.poll(), vec![]);
    rig.session.play();
    let doubled: Vec<f32> = numbered(48000)[..256].iter().map(|s| s * 2.0).collect();
    assert_eq!(rig.read(256), doubled);
}

// ---- f078: 比較して聴く (補正前を重ねる) ----

/// 再生用スナップショットのトラックの (入力の版番号, 出力の形)。
fn routes(rig: &Rig) -> Vec<(u64, CompareRoute)> {
    rig.session
        .playback()
        .snapshot()
        .tracks
        .iter()
        .map(|track| (track.input_version, track.compare))
        .collect()
}

#[test]
fn a2_the_uncorrected_target_overlays_the_whole_source_on_the_cover_vocal_only() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.numbered_track(TrackRole::Karaoke);

    rig.session.set_compare_target(CompareTarget::Uncorrected);

    let snapshot = Arc::clone(rig.session.playback().snapshot());
    let vocal = &snapshot.tracks[0];
    assert_eq!(vocal.compare, CompareRoute::Overlay);
    let unc = vocal.uncorrected.as_ref().expect("補正前の列");
    assert_eq!(unc.len(), 1);
    assert_eq!(unc[0].output_start(), 0);
    assert_eq!(unc[0].output_end(), 48000);
    assert!(matches!(unc[0].content, SegmentContent::Source { .. }));
    let karaoke = &snapshot.tracks[1];
    assert_eq!(karaoke.compare, CompareRoute::Off);
    assert!(karaoke.uncorrected.is_none());

    // 比較なしに戻すと、補正前の列は載らない
    rig.session.set_compare_target(CompareTarget::None);
    for track in &rig.session.playback().snapshot().tracks {
        assert_eq!(track.compare, CompareRoute::Off);
        assert!(track.uncorrected.is_none());
    }
}

#[test]
fn a2_the_original_target_is_not_played_as_a_comparison() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);

    rig.session.set_compare_target(CompareTarget::Original);

    assert_eq!(routes(&rig), vec![(1, CompareRoute::Off)]);
    assert!(
        rig.session.playback().snapshot().tracks[0]
            .uncorrected
            .is_none()
    );
}

#[test]
fn a2_changing_only_the_compare_target_keeps_every_input_version() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.numbered_track(TrackRole::Karaoke);
    let versions = |rig: &Rig| -> Vec<u64> { routes(rig).into_iter().map(|(v, _)| v).collect() };
    let before = versions(&rig);

    rig.session.set_compare_target(CompareTarget::Uncorrected);
    assert_eq!(versions(&rig), before);
    rig.session.set_compare_target(CompareTarget::None);
    assert_eq!(versions(&rig), before);
}

#[test]
fn a1_the_split_toggle_alone_leaves_every_track_without_a_comparison() {
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.numbered_track(TrackRole::Karaoke);
    let before = routes(&rig);

    rig.session.set_split_compare(true);
    assert_eq!(routes(&rig), before);
    rig.session.set_split_compare(false);
    assert_eq!(routes(&rig), before);
    for track in &rig.session.playback().snapshot().tracks {
        assert!(track.uncorrected.is_none());
    }
}

#[test]
fn a2_the_uncorrected_stream_is_played_over_the_same_source() {
    // 編集のない歌ってみたボーカルは、補正後も補正前も音源そのまま。 重ねると 2 倍になる。
    let mut rig = Rig::new();
    rig.numbered_track(TrackRole::CoverVocal);
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    rig.pump();
    rig.session.play();
    let doubled: Vec<f32> = numbered(48000)[..256].iter().map(|s| s * 2.0).collect();
    assert_eq!(rig.read(256), doubled);
}

/// 出力 48000 Hz 固定で、44100 Hz の正弦波の歌ってみたボーカルを読み込み、`target` を選んで、先頭から 4096 フレーム読む。
fn read_resampled_cover_vocal(target: CompareTarget) -> (Rig, Vec<f32>) {
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.pump();
    rig.load(
        TrackRole::CoverVocal,
        44100,
        &vox_testkit::sine(44100, 1000.0, 0.5, 44100),
    );
    assert_eq!(rig.session.output_rate(), 48000);
    rig.session.set_compare_target(target);
    rig.pump();
    rig.session.play();
    let mut out = Vec::new();
    for _ in 0..16 {
        out.extend(rig.read(256));
    }
    (rig, out)
}

#[test]
fn a2_a_resampled_cover_vocal_overlays_its_own_resampled_uncorrected_stream() {
    let (plain_rig, plain) = read_resampled_cover_vocal(CompareTarget::None);
    assert_eq!(plain_rig.session.engine_handle().resampler_count(), 1);
    let (rig, overlaid) = read_resampled_cover_vocal(CompareTarget::Uncorrected);

    // 補正後と補正前のそれぞれにリサンプラーがあり、同じ音源なので、重ねると補正後だけの 2 倍
    assert_eq!(rig.session.engine_handle().resampler_count(), 2);
    assert!(plain.iter().any(|value| value.abs() > 0.4));
    let doubled: Vec<u32> = plain.iter().map(|value| (value * 2.0).to_bits()).collect();
    let actual: Vec<u32> = overlaid.iter().map(|value| value.to_bits()).collect();
    assert_eq!(actual, doubled);
}

#[test]
fn a2_the_uncorrected_resampler_is_sent_once_and_again_after_a_comparison_ends() {
    let (mut rig, _) = read_resampled_cover_vocal(CompareTarget::None);
    let before = rig.session.playback().rebuilds_sent();

    rig.session.set_compare_target(CompareTarget::Uncorrected);
    assert_eq!(rig.session.playback().rebuilds_sent(), before + 1);
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    assert_eq!(rig.session.playback().rebuilds_sent(), before + 1);
    // 比較をやめると、エンジンは補正前のリサンプラーを手放す。 もう一度選ぶと、新しいものを送る
    rig.session.set_compare_target(CompareTarget::None);
    rig.read(256);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    assert_eq!(rig.session.playback().rebuilds_sent(), before + 2);
    rig.read(256);
    assert_eq!(rig.session.engine_handle().resampler_count(), 2);
}

#[test]
fn a2_a_spare_is_refilled_for_each_stream_after_a_seek() {
    let (mut rig, _) = read_resampled_cover_vocal(CompareTarget::Uncorrected);
    assert_eq!(rig.session.engine_handle().spare_count(), 2);

    // シークで、補正後と補正前の予備が使われる
    rig.session.seek(Seconds(0.25));
    rig.read(256);
    let wanting = rig.session.engine_handle().streams_wanting_spare();
    assert_eq!(wanting.len(), 2, "{wanting:?}");
    let pushed_before = pushed(&rig);

    rig.events.extend(rig.session.poll());
    assert_eq!(pushed(&rig), pushed_before + 2);
    // 取り込み済みなら、補充は要らない
    rig.read(256);
    rig.events.extend(rig.session.poll());
    assert_eq!(rig.session.engine_handle().streams_wanting_spare(), vec![]);
    assert_eq!(rig.session.engine_handle().spare_count(), 2);
}

// ---- f078: 左右で比較 (補正前を左、補正後を右) ----

/// 再生用スナップショットのトラック `index` の (左の係数, 右の係数)。
fn gains(rig: &Rig, index: usize) -> (f32, f32) {
    let mix = rig.session.playback().snapshot().tracks[index].mix;
    (mix.left_gain, mix.right_gain)
}

fn expected_gains(volume_db: f64, pan: f64) -> (f32, f32) {
    let mix = vox_engine::TrackMix::new(
        volume_db,
        pan,
        true,
        vox_model::FrameCount(0),
        vox_model::FrameCount(0),
        FrameOffset(0),
    );
    (mix.left_gain, mix.right_gain)
}

#[test]
fn a3_split_routes_the_cover_vocal_only_and_ignores_its_pan() {
    let mut rig = Rig::new();
    let vocal = rig.numbered_track(TrackRole::CoverVocal);
    let karaoke = rig.numbered_track(TrackRole::Karaoke);
    for track in [vocal, karaoke] {
        assert!(rig.session.apply(Command::SetPan { track, pan: 0.7 }));
        assert!(rig.session.apply(Command::SetVolume { track, db: -6.0 }));
    }
    let panned = expected_gains(-6.0, 0.7);
    assert_ne!(panned.0, panned.1);
    assert_eq!(gains(&rig, 0), panned);

    rig.session.set_compare_target(CompareTarget::Uncorrected);
    rig.session.set_split_compare(true);

    let snapshot = Arc::clone(rig.session.playback().snapshot());
    assert_eq!(snapshot.tracks[0].compare, CompareRoute::Split);
    assert!(snapshot.tracks[0].uncorrected.is_some());
    // 歌ってみたボーカルの係数は、パンを使わない (左右とも音量だけ)
    let unpanned = expected_gains(-6.0, 0.0);
    assert_eq!(unpanned.0, unpanned.1);
    assert_eq!(gains(&rig, 0), unpanned);
    // ほかの役割のトラックは、比較なしで、パンを使ったまま
    assert_eq!(snapshot.tracks[1].compare, CompareRoute::Off);
    assert!(snapshot.tracks[1].uncorrected.is_none());
    assert_eq!(gains(&rig, 1), panned);
}

#[test]
fn a3_the_split_toggle_switches_between_the_overlay_and_the_split_without_new_input_versions() {
    let mut rig = Rig::new();
    let vocal = rig.numbered_track(TrackRole::CoverVocal);
    rig.numbered_track(TrackRole::Karaoke);
    assert!(rig.session.apply(Command::SetPan {
        track: vocal,
        pan: 0.7
    }));
    let versions = |rig: &Rig| -> Vec<u64> { routes(rig).into_iter().map(|(v, _)| v).collect() };
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    let before = versions(&rig);
    assert_eq!(routes(&rig)[0].1, CompareRoute::Overlay);
    assert_eq!(gains(&rig, 0), expected_gains(0.0, 0.7));

    rig.session.set_split_compare(true);
    assert_eq!(routes(&rig)[0].1, CompareRoute::Split);
    assert_eq!(versions(&rig), before);
    assert_eq!(gains(&rig, 0), expected_gains(0.0, 0.0));

    // オフにすると、重ねる形に戻り、パンも戻る
    rig.session.set_split_compare(false);
    assert_eq!(routes(&rig)[0].1, CompareRoute::Overlay);
    assert_eq!(versions(&rig), before);
    assert_eq!(gains(&rig, 0), expected_gains(0.0, 0.7));
}

#[test]
fn a3_the_split_alone_does_not_change_the_pan_or_the_route_when_nothing_is_compared() {
    let mut rig = Rig::new();
    let vocal = rig.numbered_track(TrackRole::CoverVocal);
    assert!(rig.session.apply(Command::SetPan {
        track: vocal,
        pan: 0.7
    }));
    let before = routes(&rig);

    rig.session.set_split_compare(true);

    assert_eq!(routes(&rig), before);
    assert_eq!(gains(&rig, 0), expected_gains(0.0, 0.7));
}

#[test]
fn a3_the_split_plays_the_uncorrected_stream_to_the_left_and_the_corrected_one_to_the_right() {
    // 補正後も補正前も音源そのままなので、パンを使わない左右は同じ値 (補正前を重ねた 2 倍にはならない)
    let mut rig = Rig::new();
    let vocal = rig.numbered_track(TrackRole::CoverVocal);
    assert!(rig.session.apply(Command::SetPan {
        track: vocal,
        pan: 0.7
    }));
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    rig.session.set_split_compare(true);
    rig.pump();
    rig.session.play();
    let (left, right) = rig.read_stereo(256);
    let expected: Vec<f32> = numbered(48000)[..256].to_vec();
    assert_eq!(left, expected);
    assert_eq!(right, expected);
}

#[test]
fn a3_a_resampled_cover_vocal_in_the_split_reads_both_streams_from_the_same_position() {
    let (_, plain) = read_resampled_cover_vocal(CompareTarget::None);
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.pump();
    rig.load(
        TrackRole::CoverVocal,
        44100,
        &vox_testkit::sine(44100, 1000.0, 0.5, 44100),
    );
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    rig.session.set_split_compare(true);
    rig.pump();
    rig.session.play();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for _ in 0..16 {
        let (l, r) = rig.read_stereo(256);
        left.extend(l);
        right.extend(r);
    }
    assert_eq!(rig.session.engine_handle().resampler_count(), 2);
    assert!(plain.iter().any(|value| value.abs() > 0.4));
    // 同じ音源を別々のリサンプラーで読むので、左右とも補正前だけのときの値 (比較なしの出力) と同じ
    let bits = |values: &[f32]| -> Vec<u32> { values.iter().map(|v| v.to_bits()).collect() };
    assert_eq!(bits(&left), bits(&plain));
    assert_eq!(bits(&right), bits(&plain));
}

#[test]
fn a3_toggling_only_the_split_while_nothing_is_compared_keeps_the_output_bit_for_bit() {
    let (_, plain) = read_resampled_cover_vocal(CompareTarget::None);
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.pump();
    rig.load(
        TrackRole::CoverVocal,
        44100,
        &vox_testkit::sine(44100, 1000.0, 0.5, 44100),
    );
    rig.session.play();
    let mut out = Vec::new();
    for step in 0..16 {
        if step % 4 == 2 {
            rig.session.set_split_compare(step % 8 == 2);
        }
        out.extend(rig.read(256));
    }
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    let bits = |values: &[f32]| -> Vec<u32> { values.iter().map(|v| v.to_bits()).collect() };
    assert_eq!(bits(&out), bits(&plain));
}

#[test]
fn a4_switching_the_compare_target_while_playing_fades_without_a_step_and_keeps_playing() {
    // 比較なしのまま 6144 フレーム読んだ出力 (補正後だけ)。 同じ音源を補正前の流れでも読むので、重ねると 2 倍になる。
    let plain = {
        let mut rig = Rig::new();
        rig.session.set_sample_rate(RateChoice::Fixed(48000));
        rig.pump();
        rig.load(
            TrackRole::CoverVocal,
            44100,
            &vox_testkit::sine(44100, 1000.0, 0.5, 44100),
        );
        rig.session.play();
        (0..24).flat_map(|_| rig.read(256)).collect::<Vec<f32>>()
    };
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.pump();
    rig.load(
        TrackRole::CoverVocal,
        44100,
        &vox_testkit::sine(44100, 1000.0, 0.5, 44100),
    );
    rig.session.play();
    let mut out: Vec<f32> = (0..8).flat_map(|_| rig.read(256)).collect();
    // 再生中に、補正前を重ねる。
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    rig.pump();
    out.extend((0..8).flat_map(|_| rig.read(256)));
    assert!(rig.session.is_playing());
    // 再生中に、補正前をやめる。
    rig.session.set_compare_target(CompareTarget::None);
    rig.pump();
    out.extend((0..8).flat_map(|_| rig.read(256)));
    assert!(rig.session.is_playing());
    assert_eq!(rig.session.playhead_frames(), 6144);

    // 比較の前は、補正後だけの出力とビット単位で同じ。
    let bits = |values: &[f32]| -> Vec<u32> { values.iter().map(|v| v.to_bits()).collect() };
    assert_eq!(bits(&out[..2048]), bits(&plain[..2048]));
    // 振幅 0.5 の 1 kHz の正弦波は、隣り合うフレームの差が最大でも 0.5 × 2π × 1000 ÷ 48000 ≒ 0.0654。 2 倍になる
    // 間も、段差なく (差が 2 倍の 0.131 を超えずに) 変わる。
    for (index, pair) in out.windows(2).enumerate() {
        assert!(
            (pair[1] - pair[0]).abs() < 0.14,
            "step at {index}: {} -> {}",
            pair[0],
            pair[1]
        );
    }
    // 切り替えが終わった後は、重ねている間は 2 倍、やめた後は補正後だけの出力に戻る。 補正前の流れのリサンプラーは、
    // 切り替えの位置から読み始める (ソースのフレームに丸めるので、続きのリサンプラーとの位置の差は 0.5 ソースフレーム
    // 以下。 1 kHz・振幅 0.5 では 0.036 以下の差)。
    for index in 2048 + 600..4096 {
        assert!(
            (out[index] - plain[index] * 2.0).abs() < 0.04,
            "overlay {index}: {} vs {}",
            out[index],
            plain[index] * 2.0
        );
    }
    for index in 4096 + 600..6144 {
        assert!(
            (out[index] - plain[index]).abs() < 2e-3,
            "off {index}: {} vs {}",
            out[index],
            plain[index]
        );
    }
}

// ---- f087: 開始位置のドラッグの更新でリサンプラーを作り直さない ----
//
// 前文: 出力のレートを固定し、リサンプルが要る歌ってみたボーカルを再生しながら、開始位置の補正のトランザクション
// (ドラッグ) を更新する。 UI の毎フレームの処理 (`poll`) の後に、コールバックを 256 フレームずつ呼ぶ。

fn set_offset(track: TrackId, samples: i64) -> Command {
    Command::SetOffset {
        track,
        samples: FrameOffset(samples),
    }
}

/// この `Playback` が作ったリサンプラーの累計。
fn built(rig: &Rig) -> u64 {
    rig.session.playback().resamplers_built()
}

/// UI の毎フレームの処理の後に、コールバックを 256 フレーム呼び、左を返す。
fn frame(rig: &mut Rig) -> Vec<f32> {
    rig.events.extend(rig.session.poll());
    rig.read(256)
}

/// `frame` を `count` 回呼び、左をつなげて返す。
fn frames(rig: &mut Rig, count: usize) -> Vec<f32> {
    (0..count).flat_map(|_| frame(rig)).collect()
}

fn bit_patterns(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// 出力を `output_rate` に固定し、`track_rate` の正弦波 (2 秒) の歌ってみたボーカルを読み込んで、比較の対象 `target` を
/// 選び、再生を始めて数回コールバックを呼ぶ。
fn drag_rig_with(
    options: RigOptions,
    output_rate: u32,
    track_rate: u32,
    target: CompareTarget,
) -> (Rig, TrackId) {
    let mut rig = Rig::start(options);
    rig.session.set_sample_rate(RateChoice::Fixed(output_rate));
    rig.pump();
    let samples = vox_testkit::sine(track_rate, 1000.0, 0.5, track_rate as usize * 2);
    let track = rig.load(TrackRole::CoverVocal, track_rate, &samples);
    assert_eq!(rig.session.output_rate(), output_rate);
    rig.session.set_compare_target(target);
    rig.pump();
    rig.session.play();
    frames(&mut rig, 4);
    (rig, track)
}

/// 44100 Hz のトラックを 48000 Hz の出力で再生する (`Fft`)。
fn drag_rig(target: CompareTarget) -> (Rig, TrackId) {
    drag_rig_with(RigOptions::default(), 48000, 44100, target)
}

/// 開始位置のドラッグ: 始めて、`offsets` を順に更新し (更新のたびに `frames_per_update` 回コールバックを呼び)、確定する。
/// 読んだ音を返す。
fn drag_offsets(
    rig: &mut Rig,
    track: TrackId,
    offsets: &[i64],
    frames_per_update: usize,
) -> Vec<f32> {
    let mut out = Vec::new();
    assert!(rig.session.begin_transaction());
    for samples in offsets {
        rig.session
            .update_transaction_from_base(set_offset(track, *samples));
        out.extend(frames(rig, frames_per_update));
    }
    assert!(rig.session.commit_transaction());
    out.extend(frames(rig, frames_per_update));
    out
}

#[test]
fn r1_dragging_an_offset_builds_no_resampler_until_release() {
    for target in [CompareTarget::None, CompareTarget::Uncorrected] {
        let (mut rig, track) = drag_rig(target);
        // ドラッグしない 2 本目のトラック (リサンプルが要る)。 読み込みで作る分は、始める前に数える
        let other = rig.load(TrackRole::Karaoke, 44100, &spike_44100());
        frames(&mut rig, 4);
        let baseline = built(&rig);

        assert!(rig.session.begin_transaction());
        for samples in [441, 882, 1323] {
            rig.session.update_transaction(set_offset(track, samples));
            for _ in 0..3 {
                frame(&mut rig);
                assert_eq!(built(&rig), baseline, "{target:?} {samples}");
            }
        }
        assert!(rig.session.commit_transaction());
        frames(&mut rig, 3);
        assert_eq!(built(&rig), baseline, "{target:?} 確定");

        // 確定の後の、開始位置の補正でない変更は、受け渡し済みの鍵がドラッグの最後の版に合っているので、作らない
        assert!(rig.session.apply(Command::SetPan { track, pan: 0.5 }));
        assert!(rig.session.apply(Command::SetPan {
            track: other,
            pan: -0.5
        }));
        frames(&mut rig, 3);
        assert_eq!(built(&rig), baseline, "{target:?} SetPan");
    }
}

#[test]
fn r1_dragging_an_offset_from_the_base_builds_no_resampler() {
    for target in [
        CompareTarget::None,
        CompareTarget::Uncorrected,
        CompareTarget::Original,
    ] {
        let (mut rig, track) = drag_rig(target);
        let baseline = built(&rig);

        assert!(rig.session.begin_transaction());
        for samples in [441, 882, 1323] {
            rig.session
                .update_transaction_from_base(set_offset(track, samples));
            for _ in 0..3 {
                frame(&mut rig);
                assert_eq!(built(&rig), baseline, "{target:?} {samples}");
            }
        }
        assert!(rig.session.commit_transaction());
        frames(&mut rig, 3);
        assert_eq!(built(&rig), baseline, "{target:?} 確定");
    }
}

#[test]
fn m10_returning_to_the_base_offset_in_a_drag_from_the_base_builds_no_resampler() {
    let (mut rig, track) = drag_rig(CompareTarget::None);
    let baseline = built(&rig);

    assert!(rig.session.begin_transaction());
    // 0 は始めたときの版の値で、仮の版は始めたときの版に戻る
    for samples in [441, 0, 882] {
        rig.session
            .update_transaction_from_base(set_offset(track, samples));
        for _ in 0..3 {
            frame(&mut rig);
            assert_eq!(built(&rig), baseline, "{samples}");
        }
    }
    assert!(rig.session.commit_transaction());
    frames(&mut rig, 3);
    assert_eq!(built(&rig), baseline, "確定");
}

#[test]
fn r2_offset_changes_build_as_before_for_numeric_input_and_same_rate_tracks() {
    // (a) 出力と同じレートのトラックは、リサンプラーが要らない。 ドラッグでも作らず、何も送らない
    let (mut rig, track) = drag_rig_with(RigOptions::default(), 48000, 48000, CompareTarget::None);
    let baseline = built(&rig);
    let sent = pushed(&rig);
    drag_offsets(&mut rig, track, &[441, 882], 3);
    assert_eq!(built(&rig), baseline);
    assert_eq!(pushed(&rig), sent);

    // (b) 数値の入力 (`apply`) は、1 回の変更につき、使うものと予備の組を 1 回送る
    let (mut rig, track) = drag_rig(CompareTarget::None);
    let baseline = built(&rig);
    let rebuilds = rig.session.playback().rebuilds_sent();
    assert!(rig.session.apply(set_offset(track, 441)));
    assert_eq!(rig.session.playback().rebuilds_sent(), rebuilds + 1);
    assert_eq!(built(&rig), baseline + 2);
    assert!(rig.session.apply(set_offset(track, 882)));
    assert_eq!(rig.session.playback().rebuilds_sent(), rebuilds + 2);
    assert_eq!(built(&rig), baseline + 4);
}

#[test]
fn r2_the_first_update_after_a_rate_change_reopen_reuses_the_resampler_the_worker_delivered() {
    let mut rig = Rig::new();
    let track = rig.numbered_track(TrackRole::CoverVocal);
    rig.session.play();
    frames(&mut rig, 2);

    // 48000 Hz のトラックは、44100 Hz の出力ではリサンプルされる。 ワーカーが渡したリサンプラーで、開き直しの後から鳴る
    let before_reopen = built(&rig);
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();
    assert_eq!(rig.session.output_rate(), 44100);
    frames(&mut rig, 2);
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
    // 開き直しそのものが作る分 (ワーカーが渡す、使うものと予備) は、ここまでで数え終える。 UI は重ねて作らない
    let baseline = built(&rig);
    assert_eq!(baseline, before_reopen + 2);

    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(set_offset(track, 441));
    for _ in 0..3 {
        frame(&mut rig);
        assert_eq!(built(&rig), baseline);
    }
    rig.session.update_transaction(set_offset(track, 882));
    frames(&mut rig, 3);
    assert_eq!(built(&rig), baseline);
    assert!(rig.session.commit_transaction());
    assert_eq!(rig.session.engine_handle().resampler_count(), 1);
}

/// `drag_offsets` を、使い回す rig と使い回さない rig (`set_resampler_reuse_for_test(false)`) で行い、(使い回す側の音と
/// 作った数、使い回さない側の音と作った数) を返す。
fn drag_with_and_without_reuse(
    make: impl Fn() -> (Rig, TrackId),
    offsets: &[i64],
) -> ((Vec<f32>, u64), (Vec<f32>, u64)) {
    let run = |reuse: bool| {
        let (mut rig, track) = make();
        rig.session.set_resampler_reuse_for_test(reuse);
        let baseline = built(&rig);
        let out = drag_offsets(&mut rig, track, offsets, 3);
        (out, built(&rig) - baseline)
    };
    (run(true), run(false))
}

fn assert_reuse_sounds_like_building(
    make: impl Fn() -> (Rig, TrackId),
    offsets: &[i64],
    streams: u64,
) {
    let ((reused, reused_built), (fresh, fresh_built)) = drag_with_and_without_reuse(make, offsets);
    assert_eq!(reused_built, 0);
    // 使い回さない側は、更新のたびに、流れごとに使うものと予備を作る (確定では作らない)
    assert_eq!(fresh_built, 2 * streams * offsets.len() as u64);
    assert!(reused.iter().any(|value| value.abs() > 0.1));
    assert_eq!(bit_patterns(&reused), bit_patterns(&fresh));
}

#[test]
fn r3_dragging_while_playing_sounds_as_a_fresh_resampler_with_fft() {
    assert_reuse_sounds_like_building(|| drag_rig(CompareTarget::None), &[441, 882, 1323], 1);
}

#[test]
fn r3_dragging_while_playing_sounds_as_a_fresh_resampler_with_async() {
    // 383999 Hz → 8000 Hz は `Async` (出力のブロックは 32 フレーム)
    let make = || {
        let options = RigOptions {
            devices: vec![device(SPEAKERS, true, &[8000, 44100, 48000])],
            ..RigOptions::default()
        };
        drag_rig_with(options, 8000, 383_999, CompareTarget::None)
    };
    assert_reuse_sounds_like_building(make, &[3840, 7680, 11520], 1);
}

#[test]
fn r3_dragging_with_a_comparison_sounds_as_fresh_resamplers() {
    assert_reuse_sounds_like_building(
        || drag_rig(CompareTarget::Uncorrected),
        &[441, 882, 1323],
        2,
    );
}

#[test]
fn r4_a_failed_reuse_falls_back_to_building() {
    // 定数 0.5 (1 秒) の歌ってみたボーカル。 開始位置が 2 秒先に動けば、再生位置の付近は無音になる
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.pump();
    let track = rig.load(TrackRole::CoverVocal, 44100, &vec![0.5; 44100]);
    rig.session.play();
    frames(&mut rig, 4);
    assert!(
        frames(&mut rig, 2).iter().any(|value| value.abs() > 0.4),
        "動かす前は鳴っている"
    );

    // UI の記録だけが、補正前の流れを渡し済みとする (エンジンはその元を持たない) 状態で、比較を始める
    rig.session
        .claim_delivered_for_test(track, vox_engine::StreamLayer::Uncorrected);
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    frames(&mut rig, 2);
    let baseline = built(&rig);

    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(set_offset(track, 88200));
    // 補正後の流れは使い回せる。 補正前の流れは元がなく、エンジンが失敗を知らせ、UI が次の処理の回で本物を送り直す
    let after = frames(&mut rig, 8);
    assert_eq!(built(&rig), baseline + 2, "使うものと予備の 2");
    assert!(after.iter().rev().take(512).all(|value| value.abs() < 1e-3));
    assert_eq!(rig.session.engine_handle().resampler_count(), 2);
    assert!(rig.session.commit_transaction());
}

#[test]
fn r5_a_failure_published_before_a_reopen_is_not_acted_on_after_it() {
    // 32000 Hz のトラックは、44100 Hz と 48000 Hz のどちらの出力でもリサンプルされる
    let options = RigOptions {
        devices: vec![device(SPEAKERS, true, &[32000, 44100, 48000])],
        ..RigOptions::default()
    };
    let mut rig = Rig::start(options);
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();
    let track = rig.load(TrackRole::CoverVocal, 32000, &vec![0.5; 32000]);
    rig.session.play();
    frames(&mut rig, 4);
    rig.session
        .claim_delivered_for_test(track, vox_engine::StreamLayer::Uncorrected);
    rig.session.set_compare_target(CompareTarget::Uncorrected);
    frames(&mut rig, 2);

    // 使い回しの失敗をエンジンが公開した後、UI が読む前に、出力のレートを変えて開き直す
    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(set_offset(track, 64000));
    rig.fake.callback(256);
    assert!(rig.session.commit_transaction());
    let before = built(&rig);
    rig.session.set_sample_rate(RateChoice::Fixed(48000));
    rig.pump();
    assert_eq!(rig.session.output_rate(), 48000);
    frames(&mut rig, 4);

    // 開き直しが作った分 (ワーカーが補正後の流れの使うものと予備、UI が補正前の流れの使うものと予備) だけで、古い失敗で
    // もう一度作らない
    assert_eq!(built(&rig), before + 4);
}

#[test]
fn a1_an_offset_drag_commits_one_undoable_version() {
    let (mut rig, track) = drag_rig(CompareTarget::None);
    let (mut control, control_track) = drag_rig(CompareTarget::None);
    let before = Arc::clone(rig.session.document());
    let length = rig.session.history_len();

    drag_offsets(&mut rig, track, &[441, 882, 1323], 2);
    assert_eq!(rig.session.history_len(), length + 1);
    // 離したときの版は、始めたときの版に、離した時点の値の `SetOffset` を当てた版と値で等しい
    assert!(control.session.apply(set_offset(control_track, 1323)));
    assert!(
        rig.session
            .document()
            .same_content(control.session.document())
    );
    let committed = Arc::clone(rig.session.document());

    assert!(rig.session.undo());
    assert!(rig.session.document().same_content(&before));
    assert!(rig.session.redo());
    assert!(rig.session.document().same_content(&committed));

    // 動かした量が 0 に戻って離したときは、履歴を積まない
    let length = rig.session.history_len();
    assert!(rig.session.begin_transaction());
    rig.session.update_transaction(set_offset(track, 441));
    frames(&mut rig, 2);
    rig.session.update_transaction(set_offset(track, 1323));
    frames(&mut rig, 2);
    assert!(!rig.session.commit_transaction());
    assert_eq!(rig.session.history_len(), length);
}

#[test]
fn a2_playback_after_release_matches_always_building() {
    // ドラッグするトラック: リサンプルが要る歌ってみたボーカル (補正前の流れも鳴らす)、リサンプルが要るカラオケ、
    // リサンプルが要らないカラオケ
    for dragged in 0..3 {
        let run = |reuse: bool| {
            let mut rig = Rig::new();
            rig.session.set_sample_rate(RateChoice::Fixed(48000));
            rig.pump();
            let sine = vox_testkit::sine(44100, 1000.0, 0.5, 88200);
            let tracks = [
                rig.load(TrackRole::CoverVocal, 44100, &sine),
                rig.load(TrackRole::Karaoke, 44100, &spike_44100()),
                rig.load(TrackRole::Karaoke, 48000, &numbered(96000)),
            ];
            rig.session.set_compare_target(CompareTarget::Uncorrected);
            rig.pump();
            rig.session.set_resampler_reuse_for_test(reuse);
            rig.session.play();
            frames(&mut rig, 4);
            let track = tracks[dragged];
            let mut out = drag_offsets(&mut rig, track, &[441, 882, 1323], 2);
            // 離した後に、開始位置の補正でない変更を挟む
            assert!(rig.session.apply(Command::SetPan { track, pan: 0.5 }));
            out.extend(frames(&mut rig, 6));
            // シークしても、同じ音が鳴る
            rig.session.seek(Seconds(0.1));
            out.extend(frames(&mut rig, 6));
            out
        };
        let reused = run(true);
        let fresh = run(false);
        assert!(reused.iter().any(|value| value.abs() > 0.1), "{dragged}");
        assert_eq!(bit_patterns(&reused), bit_patterns(&fresh), "{dragged}");
    }
}

// ---- オリジナルの組のドラッグ (#497) ----

#[test]
fn t8_dragging_a_group_while_playing_reuses_every_resampler() {
    let mut rig = Rig::new();
    rig.session.set_sample_rate(RateChoice::Fixed(44100));
    rig.pump();
    // 長さを変えて別の音源にする (重なる所の値は同じ)
    let mix = rig.load(TrackRole::OriginalMix, 48000, &numbered(48000));
    let vocal = rig.load(TrackRole::OriginalVocal, 48000, &numbered(48001));
    let instrumental = rig.load(TrackRole::OriginalKaraoke, 48000, &numbered(48002));
    let tracks = [mix, vocal, instrumental];
    let sources: Vec<_> = rig
        .session
        .document()
        .tracks()
        .iter()
        .map(|track| track.source)
        .collect();
    for separated in &sources[1..] {
        mark_hash_from(rig.session.registry_mut_for_test(), *separated, sources[0]);
    }
    for track in tracks {
        assert!(rig.session.apply(Command::SetMute { track, on: false }));
    }
    rig.session.play();
    frames(&mut rig, 4);
    assert_eq!(rig.session.engine_handle().resampler_count(), 3);
    let baseline = built(&rig);

    assert!(rig.session.begin_transaction());
    for samples in [441, 882, 1323] {
        let sent = pushed(&rig);
        rig.session
            .update_transaction_from_base(set_offset(mix, samples));
        // 更新が送るのは、1 本につき使い回しの指示 1 つ。 予備の補充は、この後の毎フレームの処理が送る
        assert_eq!(pushed(&rig), sent + 3, "{samples}");
        frames(&mut rig, 3);
        assert_eq!(built(&rig), baseline, "{samples}");
    }
    assert!(rig.session.commit_transaction());
    frames(&mut rig, 3);
    assert_eq!(built(&rig), baseline);

    // 出力の 0.25 秒 (フレーム 11025) から 768 フレーム後は、48000 Hz の時刻で 12835.92。 1323 サンプル後ろへ
    // 動いた 3 本は、どれも元音源の 11512.92 フレーム目 (値は 11513.92 / 65536) を鳴らし、和は 0.52706。
    // 1 本でも動いていなければ、和は 0.02 大きい
    rig.session.seek(Seconds(0.25));
    let out = frames(&mut rig, 4);
    assert!((out[768] - 0.52706).abs() < 0.002, "{}", out[768]);
}
