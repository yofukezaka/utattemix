//! 「詳細」の「オリジナルと一緒に動かす」と、オリジナルの組を画面から動かすテスト (feature doc
//! `docs/superpowers/specs/2026-12-29-f233-original-group-offset.md` の検証項目 T1・T4・T5・T7 の画面の分)。
//!
//! 分離は `vocal_separation` の偽物を使う。 期待値は literal。 拡大率 100 px/秒では、48000 Hz の 480 サンプルが 1 px。

use egui::accesskit::{Role, Toggled};
use vox_core::{Command, FrameOffset, SourceHash, TrackRole};

use super::lane_drag_text::lane_texts;
use super::vocal_separation::{Scene, Setup};
use super::*;

const CHECK: &str = "オリジナルと一緒に動かす";
const HINT: &str =
    "オンにすると、オリジナル音源と一緒に動きます。 外すと、このトラックだけを動かせます";
const SAMPLES: &str = "サンプル数";
const MILLIS: &str = "開始位置";

impl Fixture {
    /// 「詳細」の連動のチェックの状態。 出ていなければ `None`。
    fn follow_check(&self) -> Option<Toggled> {
        self.harness
            .query_by_role_and_label(Role::CheckBox, CHECK)
            .and_then(|node| node.accesskit_node().toggled())
    }

    /// 「詳細」の連動のチェックの中心をクリックする。
    #[track_caller]
    fn press_follow_check(&mut self) {
        let pos = self.field(CHECK).rect().center();
        self.click_at(pos);
    }

    /// 48000 Hz で 0.1 秒の `name` を、`item` の役割で読み込む。 `level` が違えば音源が違う。
    fn load_48k(&mut self, item: &str, name: &str, level: i16) {
        let path = self
            .tmp
            .write(&format!("{name}.wav"), &wav_pcm16(1, 48000, &[level; 4800]));
        self.start_load(item, &path);
        self.wait_jobs_and_reopen();
    }

    fn group_offsets(&self) -> Vec<i64> {
        let tracks = self.session().document().tracks();
        tracks.iter().map(|track| track.offset.0).collect()
    }

    fn hand_marks(&self) -> Vec<bool> {
        let tracks = self.session().document().tracks();
        tracks.iter().map(|track| track.offset_by_hand).collect()
    }

    /// トラック一覧の `index` 番目の行を選び、そのトラックが選ばれたことを確かめる。
    #[track_caller]
    fn select_listed_row(&mut self, index: usize) {
        self.click_row(index);
        assert_eq!(self.app().selected_track(), Some(self.track_id(index)));
    }

    /// `index` 番目のトラックの開始位置を、そのトラックだけ動かして置く。
    fn place_alone(&mut self, index: usize, samples: i64) {
        let track = self.track_id(index);
        for command in [
            Command::SetFollowsOriginal { track, on: false },
            Command::SetOffset {
                track,
                samples: FrameOffset(samples),
            },
            Command::SetFollowsOriginal { track, on: true },
        ] {
            assert!(self.session_mut().apply(command));
        }
        self.harness.run();
    }

    /// レーン `index` の x `from` で押して、`to` へ順に動かす (離さない)。
    fn hold_lane(&mut self, index: usize, from: f32, to: &[f32]) {
        let pos = self.lane_pos(from, index);
        self.press_with(pos, NONE);
        for &x in to {
            let pos = self.lane_pos(x, index);
            self.move_to(pos);
        }
    }

    fn release_lane_at(&mut self, index: usize, x: f32) {
        let pos = self.lane_pos(x, index);
        self.release_with(pos, NONE);
        self.harness.run();
        assert!(!self.session().in_transaction(), "ドラッグが終わった");
    }
}

/// 原曲と別に用意したボーカルを、分離せずに読み込んだ場面。
fn original_and_vocal(label: &str) -> Scene {
    let mut scene = Setup::new().manual_only().launch(label);
    scene.load_48k("オリジナル音源", "song", 1000);
    scene.load_48k("オリジナルボーカル", "prepared", 2000);
    assert_eq!(scene.track_count(), 2);
    scene.calibrate_default(Some(1000.0));
    assert_eq!(scene.app().viewport().pixels_per_second, 100.0);
    scene.show_detail_with_room();
    scene
}

// ---- T5: 「オリジナルと一緒に動かす」 ----

#[test]
fn t5_the_check_is_shown_for_a_prepared_vocal_without_an_original_mix() {
    let mut fixture = Fixture::new("f233-t5-roles");
    fixture.load_48k("カラオケ音源", "karaoke", 1000);
    fixture.load_48k("歌ってみたボーカル", "cover", 2000);
    fixture.load_48k("オリジナルボーカル", "prepared", 3000);
    fixture.show_detail_with_room();
    for (index, role, expected) in [
        (0, TrackRole::Karaoke, None),
        (1, TrackRole::CoverVocal, None),
        (2, TrackRole::OriginalVocal, Some(Toggled::True)),
    ] {
        assert_eq!(fixture.track_at(index).role, role);
        fixture.select_listed_row(index);
        assert!(
            fixture.inspector_has(SAMPLES),
            "{role:?} の設定を出している"
        );
        assert_eq!(fixture.follow_check(), expected, "{role:?}");
    }
}

#[test]
fn t5_the_check_is_not_shown_for_the_original_mix_and_the_separated_tracks() {
    let mut scene = Setup::new().launch("f233-t5-separated");
    scene.load_original("song");
    scene.load_48k("オリジナルボーカル", "prepared", 3000);
    scene.show_detail_with_room();
    for (index, role, expected) in [
        (0, TrackRole::OriginalMix, None),
        (1, TrackRole::OriginalVocal, None),
        (2, TrackRole::OriginalKaraoke, None),
        (3, TrackRole::OriginalVocal, Some(Toggled::True)),
    ] {
        assert_eq!(scene.track_at(index).role, role);
        scene.select_listed_row(index);
        assert!(scene.inspector_has(SAMPLES), "{index} の設定を出している");
        assert_eq!(scene.follow_check(), expected, "{index}: {role:?}");
    }
}

#[test]
fn t5_the_check_is_below_the_samples_field_and_has_the_hint() {
    let mut fixture = Fixture::new("f233-t5-place");
    fixture.load_48k("オリジナルボーカル", "prepared", 1000);
    fixture.show_detail_with_room();
    fixture.select_listed_row(0);

    let panel = fixture.inspector_rect();
    let samples = fixture.field(SAMPLES).rect();
    let check = fixture.field(CHECK).rect();
    assert!(
        check.top() >= samples.bottom(),
        "{check:?} は {samples:?} より下"
    );
    assert!(panel.contains_rect(check), "{check:?} は {panel:?} の中");
    assert_eq!(fixture.tooltip_of(Role::CheckBox, CHECK), [HINT]);
}

#[test]
fn t5_one_press_turns_it_off_without_moving_and_ctrl_z_takes_it_back() {
    let mut scene = original_and_vocal("f233-t5-press");
    let original = scene.track_id(0);
    assert!(scene.session_mut().apply(Command::SetOffset {
        track: original,
        samples: FrameOffset(480),
    }));
    scene.save_as("p");
    scene.select_listed_row(1);
    assert_eq!(scene.follow_check(), Some(Toggled::True));
    assert!(!scene.session().is_dirty(), "前提: 保存した直後");
    let history = scene.history();

    scene.press_follow_check();
    assert_eq!(scene.follow_check(), Some(Toggled::False));
    assert!(!scene.track_at(1).follows_original);
    assert_eq!(scene.group_offsets(), [480, 480]);
    assert_eq!(scene.history(), history + 1);
    assert!(scene.session().is_dirty());

    scene.ctrl_z();
    assert_eq!(scene.follow_check(), Some(Toggled::True));
    assert!(scene.track_at(1).follows_original);
    assert_eq!(scene.group_offsets(), [480, 480]);
    assert_eq!(scene.history(), history);
    assert!(!scene.session().is_dirty());
}

#[test]
fn t5_the_position_being_typed_is_committed_before_the_switch() {
    let mut fixture = Fixture::new("f233-t5-typing");
    fixture.load_48k("オリジナルボーカル", "prepared", 1000);
    fixture.show_detail_with_room();
    fixture.select_listed_row(0);
    let history = fixture.history();

    fixture.replace_text(SAMPLES, "480");
    assert_eq!(fixture.group_offsets(), [0], "前提: まだ確定していない");
    fixture.press_follow_check();
    assert_eq!(fixture.history(), history + 2);
    assert_eq!(fixture.group_offsets(), [480]);
    assert!(!fixture.track_at(0).follows_original);

    // 後の操作が切り替えで、先の操作が位置
    fixture.ctrl_z();
    assert!(fixture.track_at(0).follows_original);
    assert_eq!(fixture.group_offsets(), [480]);
    fixture.ctrl_z();
    assert_eq!(fixture.group_offsets(), [0]);
}

#[test]
fn t5_the_check_disappears_when_the_separation_mark_is_attached() {
    // 同じ原曲を分離して、分離したボーカルの WAV を写しておく
    let bytes = {
        let mut source = Setup::new().launch("f233-t5-mark-source");
        source.load_original("song");
        let hash: SourceHash = source.track_at(1).source;
        let path = source
            .session()
            .registry()
            .get(&hash)
            .map(|s| s.path.clone());
        std::fs::read(path.expect("分離したボーカルの音源")).expect("読める")
    };
    // 分離する前に、その WAV を別に用意したボーカルとして読み込む (読み込みでは印が付かない)
    let mut scene = Setup::new().launch("f233-t5-mark");
    let path = scene.tmp.write("vocal.wav", &bytes);
    scene.start_load("オリジナルボーカル", &path);
    scene.wait_jobs_and_reopen();
    scene.show_detail_with_room();
    scene.select_listed_row(0);
    scene.press_follow_check();
    assert_eq!(scene.follow_check(), Some(Toggled::False));

    scene.load_original("song");
    scene.press_separate();
    scene.wait_jobs_and_reopen();

    let vocal = scene.track_at(0);
    let registry = scene.session().registry();
    assert!(
        registry
            .get(&vocal.source)
            .is_some_and(|source| source.generated.is_some()),
        "前提: 分離の印が付いた"
    );
    assert_eq!(scene.track_count(), 3, "ボーカルは増えない");
    assert_eq!(scene.app().selected_track(), Some(vocal.id));
    assert!(scene.inspector_has(SAMPLES), "設定を出している");
    assert_eq!(scene.follow_check(), None);
}

// ---- T1: 画面の 3 つの操作で、組の全部が同じ量だけ動く ----

#[test]
fn t1_the_lane_drag_and_both_position_fields_move_all_four_tracks() {
    let mut scene = Setup::new().launch("f233-t1");
    scene.load_48k("オリジナル音源", "song", 1000);
    scene.load_48k("オリジナルボーカル", "prepared", 2000);
    let roles: Vec<TrackRole> = scene.rows().into_iter().map(|row| row.1).collect();
    assert_eq!(
        roles,
        [
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
            TrackRole::OriginalVocal,
        ]
    );
    for index in 0..4 {
        let source = scene.track_at(index).source;
        let rate = scene.session().registry().get(&source);
        assert_eq!(rate.map(|s| s.sample_rate), Some(48000), "{index}");
    }
    scene.calibrate_default(Some(1000.0));
    assert_eq!(scene.app().viewport().pixels_per_second, 100.0);
    scene.show_detail_with_room();
    let history = scene.history();

    // 原曲のレーンのドラッグ (4 px 以上動かしてから、押した位置の 1 px 右へ)
    scene.hold_lane(0, 100.0, &[150.0, 101.0]);
    assert!(scene.session().in_transaction(), "前提: ドラッグ中");
    assert_eq!(scene.group_offsets(), [480; 4], "仮の版");
    scene.release_lane_at(0, 101.0);
    assert_eq!(scene.group_offsets(), [480; 4], "確定の後");
    assert_eq!(scene.history(), history + 1);
    scene.ctrl_z();
    assert_eq!(scene.group_offsets(), [0; 4]);

    scene.select_listed_row(3);
    for (field, text) in [(MILLIS, "10"), (SAMPLES, "480")] {
        scene.replace_text(field, text);
        scene.press_enter();
        assert_eq!(scene.group_offsets(), [480; 4], "{field}");
        assert_eq!(scene.history(), history + 1, "{field}");
        scene.ctrl_z();
        assert_eq!(scene.group_offsets(), [0; 4], "{field}");
    }
}

// ---- T4: 限度で止まった後の値を出す ----

#[test]
fn t4_the_drag_amount_and_the_samples_field_show_the_value_after_the_group_stops() {
    let mut scene = original_and_vocal("f233-t4");
    scene.place_alone(1, 172_799_990);
    assert_eq!(scene.group_offsets(), [0, 172_799_990]);

    scene.hold_lane(0, 100.0, &[200.0]);
    assert_eq!(lane_texts(&scene), ["0.000 秒"], "10 サンプルで止まる");
    assert_eq!(scene.group_offsets(), [10, 172_800_000]);
    scene.release_lane_at(0, 200.0);
    assert_eq!(scene.group_offsets(), [10, 172_800_000]);
    scene.ctrl_z();
    assert_eq!(scene.group_offsets(), [0, 172_799_990]);

    scene.select_listed_row(0);
    scene.replace_text(SAMPLES, "480");
    scene.press_enter();
    assert_eq!(scene.field_value(SAMPLES), "10");
    assert_eq!(scene.group_offsets(), [10, 172_800_000]);
}

// ---- T7: 位置が変わらないドラッグ ----

#[test]
fn t7_a_drag_back_to_the_pressed_position_changes_nothing() {
    let mut scene = original_and_vocal("f233-t7");
    let history = scene.history();

    scene.hold_lane(0, 100.0, &[150.0]);
    assert_eq!(scene.group_offsets(), [24_000, 24_000], "前提: 組が動いた");
    let back = scene.lane_pos(100.0, 0);
    scene.move_to(back);
    scene.release_lane_at(0, 100.0);
    assert_eq!(scene.group_offsets(), [0, 0]);
    assert_eq!(scene.hand_marks(), [false, false]);
    assert_eq!(scene.history(), history);
}
