//! 歌い出しの自動補正の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-22-f135-vocal-alignment.md` の検証項目 R7・R8・R10・R12・R13・R15・R17 と、
//! 実装計画の Review Focus)。
//!
//! 判定と探索は止められる計算に差し替えて、決めた結果を返す。 期待値は design doc の `### 文言` の literal。

use egui::accesskit::{Role, Toggled};
use vox_core::test_estimator::{GatedEstimator, GatedKaraokeAnalyzer, GatedVocalAligner};
use vox_core::{
    AlignmentPeak, AlignmentSearch, Command, FrameOffset, KeyAnalysis, KeyCandidate, KeyMode,
    MusicalKey, NoAlignment, Pyin, TempoAnalysis, TempoSection, TempoSections, TrackId,
};

use super::autosave::aligned_recovery_scene;
use super::guide::{must_part, two_note_wav};
use super::project::CONFIRM;
use super::*;
use crate::app::AnalysisAction;
use crate::test_shapes::text_styles;

const COVER_TITLE: &str = "歌ってみたボーカルを読み込む";
const CORRECT_TITLE: &str = "ボーカルを自動補正";

/// 候補と同じ行の左端に置く名前。
const NAME: &str = "歌い出し";
const NOT_FOUND: &str =
    "自動で合わせられませんでした。ボーカルを大まかな位置へ動かしてから、もう一度試してください";
const IN_PLACE: &str = "位置は合っています";
const UNREADABLE: &str = "カラオケ音源を読み込めないため、歌い出しを合わせられません";

const ALIGN: &str = "歌い出しを合わせる";
const RETRY: &str = "もう一度試す";
const ORIGINAL: &str = "元の位置";
const EARLIER: &str = "120 ms 前";
const LATER: &str = "90 ms 後ろ";
const MENU_ITEM: &str = "歌い出しの位置を解析し直す";

// ---- 決めた結果 ----

/// 最良が `best` 秒、ほかの候補が `others` 秒の探索の結果。
fn found(best: f64, others: &[f64]) -> AlignmentSearch {
    let peak = |shift| AlignmentPeak {
        shift: Seconds(shift),
        fit: 10.0,
    };
    AlignmentSearch::Found {
        best: peak(best),
        others: others.iter().copied().map(peak).collect(),
    }
}

pub(super) fn not_found() -> AlignmentSearch {
    AlignmentSearch::NotFound(NoAlignment::TooFewNotes)
}

fn detected() -> (TempoAnalysis, KeyAnalysis) {
    let sections = TempoSections::new(vec![TempoSection {
        start: None,
        bpm: 114.0,
        bar_start: Seconds(0.0),
        on_detected_beats: false,
    }]);
    let candidate = |tonic| KeyCandidate {
        key: MusicalKey::new(tonic, KeyMode::Major).expect("主音の番号は 0 以上 11 以下"),
        correlation: 0.9,
    };
    (
        TempoAnalysis::Detected(sections.expect("区切りの条件を満たす")),
        KeyAnalysis::Detected([candidate(4), candidate(11), candidate(9)]),
    )
}

// ---- 治具 ----

/// 止められる判定と探索。 判定は最初から放してあり、探索は止めている。
pub(super) struct Gates {
    pub(super) judge: Arc<GatedKaraokeAnalyzer>,
    pub(super) aligner: Arc<GatedVocalAligner>,
}

/// 歌い出しの行の、ボタン 1 つ。 `selected` は、候補のボタンなら今の位置かどうか、ほかのボタンなら `None`。
#[derive(Debug)]
struct RowButton {
    label: String,
    enabled: bool,
    selected: Option<bool>,
    rect: egui::Rect,
}

impl Fixture {
    /// 判定と探索を差し替えたセッションで起動する。 探索の結果は、最良が 120 ms 前、ほかが 90 ms 後ろ。
    pub(super) fn with_alignment(label: &str, auto_analyze: bool) -> (Fixture, Gates) {
        Self::with_alignment_estimator(label, auto_analyze, None)
    }

    /// `with_alignment` に加え、解析の推定器を差し替える。
    pub(super) fn with_alignment_estimator(
        label: &str,
        auto_analyze: bool,
        estimator: Option<Arc<GatedEstimator>>,
    ) -> (Fixture, Gates) {
        let (tempo, key) = detected();
        let judge = GatedKaraokeAnalyzer::new(tempo, key);
        judge.release();
        let aligner = GatedVocalAligner::new(found(-0.12, &[0.09]));
        let gates = Gates {
            judge: Arc::clone(&judge),
            aligner: Arc::clone(&aligner),
        };
        let fixture = Fixture::with_config(label, move |config, _| {
            config.karaoke_analyzer = Some(judge);
            config.vocal_aligner = Some(aligner);
            config.auto_analyze = auto_analyze;
            if let Some(estimator) = estimator {
                config.analysis_estimator = Some(estimator);
            }
        });
        (fixture, gates)
    }

    /// `item` の役割で `path` を読み込み、加わったトラックを返す。 解析・判定・探索は待たない。
    #[track_caller]
    fn add_track_for_alignment(&mut self, item: &str, path: &Path) -> TrackId {
        let count = self.track_count() + 1;
        self.start_load(item, path);
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.track_count() < count {
            self.harness.step();
            assert!(Instant::now() < deadline, "読み込みが終わらない");
            std::thread::yield_now();
        }
        self.settle();
        self.harness.run();
        let tracks = self.session().document().tracks();
        tracks
            .iter()
            .map(|track| track.id)
            .max_by_key(|id| id.0)
            .expect("加わる")
    }

    /// 0.1 秒のカラオケ (`level` が違えば音源が違う) を読み込む。 判定は待たない。
    #[track_caller]
    pub(super) fn add_backing(&mut self, level: i16) -> TrackId {
        let path = self.tmp.write(
            &format!("karaoke{level}.wav"),
            &wav_pcm16(1, 48000, &[level; 4800]),
        );
        self.add_track_for_alignment("カラオケ音源", &path)
    }

    /// `add_backing` の後、判定が終わるまで待つ。
    #[track_caller]
    pub(super) fn add_judged_backing(&mut self, level: i16) -> TrackId {
        let id = self.add_backing(level);
        self.wait_judged();
        id
    }

    #[track_caller]
    fn wait_judged(&mut self) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().karaoke_analysis_percent().is_some() {
            self.harness.step();
            assert!(Instant::now() < deadline, "判定が終わらない");
            std::thread::yield_now();
        }
        self.harness.run();
    }

    /// 2 音の歌声を `name` で読み込む。 解析は待たない。
    #[track_caller]
    pub(super) fn add_voice_unwaited(&mut self, name: &str) -> TrackId {
        let path = self.tmp.write(name, &two_note_wav());
        self.add_track_for_alignment("歌ってみたボーカル", &path)
    }

    /// 2 音の歌声を読み込み、解析が済むまで待つ (自動の解析が有効なとき)。
    #[track_caller]
    pub(super) fn add_voice(&mut self, name: &str) -> TrackId {
        let id = self.add_voice_unwaited(name);
        self.wait_analysis(id);
        id
    }

    #[track_caller]
    pub(super) fn wait_analysis(&mut self, id: TrackId) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while self.session().analysis_running(id) {
            self.harness.step();
            assert!(Instant::now() < deadline, "解析が終わらない");
            std::thread::yield_now();
        }
        self.harness.run();
    }

    /// 自動の解析がない治具で、歌声を読み込んで解析する。
    #[track_caller]
    fn add_analyzed_voice(&mut self, name: &str) -> TrackId {
        let id = self.add_voice_unwaited(name);
        assert!(self.session_mut().start_analysis(id).is_some());
        self.wait_analysis(id);
        self.wait_jobs();
        id
    }

    /// 入った順で `index` 番目の探索を放して、終わりを反映する。
    #[track_caller]
    pub(super) fn finish_search(&mut self, gates: &Gates, index: usize) {
        gates.aligner.wait_entered(index + 1);
        gates.aligner.release_call(index);
        self.wait_jobs();
    }

    #[track_caller]
    fn edit(&mut self, command: Command) {
        assert!(self.session_mut().apply(command), "操作が効く");
        self.harness.run();
    }

    #[track_caller]
    fn move_vocal(&mut self, id: TrackId, samples: i64) {
        self.edit(Command::SetOffset {
            track: id,
            samples: FrameOffset(samples),
        });
    }

    #[track_caller]
    fn undo_once(&mut self) {
        assert!(self.session_mut().undo(), "元に戻せる");
        self.harness.run();
    }

    fn vocal_offset_of(&self, id: TrackId) -> i64 {
        let tracks = self.session().document().tracks();
        let found = tracks.iter().find(|track| track.id == id);
        found.expect("トラックがある").offset.0
    }

    fn history_count(&self) -> usize {
        self.session().history_len()
    }

    /// ①-2 の歌い出しの行の範囲 (y)。 読み込みのボタンの行、`音符に分ける`、音符の行の文 (`音符数`・進み具合) のうち
    /// 最も下のものより下。
    #[track_caller]
    fn alignment_band(&self) -> (f32, f32) {
        let nodes = self.guide_step_nodes(1);
        let add = nodes.iter().find(|(role, text, _, _)| {
            *role == Role::Button && (text == "＋ 追加" || text == "読み込む…")
        });
        let add_bottom = add.expect("読み込みのボタンがある").3.bottom();
        let top = nodes
            .iter()
            .filter(|(role, text, _, _)| match role {
                Role::Button => text == "音符に分ける",
                Role::Label => {
                    text.starts_with("音符数 ") || text.starts_with("音符に分けています")
                }
                _ => false,
            })
            .fold(add_bottom, |top, (_, _, _, rect)| top.max(rect.bottom()));
        let next = must_part(self.guide_part(Role::Label, CORRECT_TITLE)).0;
        (top, next.center().y - 14.0)
    }

    /// ①-2 の歌い出しの行の文 (上から順)。
    #[track_caller]
    fn alignment_texts(&self) -> Vec<String> {
        let (top, bottom) = self.alignment_band();
        self.guide_nodes()
            .into_iter()
            .filter(|(role, _, _, rect)| {
                *role == Role::Label && rect.center().y > top && rect.center().y < bottom
            })
            .map(|(_, text, _, _)| text)
            .collect()
    }

    /// ①-2 の歌い出しの行のボタン (上から、同じ高さなら左から)。
    #[track_caller]
    fn alignment_buttons(&self) -> Vec<RowButton> {
        let (top, bottom) = self.alignment_band();
        let area = self.guide_area();
        let mut buttons: Vec<RowButton> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                access.role() != Role::Label
                    && access.bounding_box().is_some()
                    && node_text(node).is_some()
                    && area.contains(node.rect().center())
                    && node.rect().center().y > top
                    && node.rect().center().y < bottom
            })
            .map(|node| {
                let access = node.accesskit_node();
                RowButton {
                    label: node_text(&node).unwrap_or_default(),
                    enabled: !access.is_disabled(),
                    selected: access.toggled().map(|toggled| toggled == Toggled::True),
                    rect: node.rect(),
                }
            })
            .collect();
        buttons.sort_by(|a, b| {
            (a.rect.top(), a.rect.left())
                .partial_cmp(&(b.rect.top(), b.rect.left()))
                .expect("座標は有限")
        });
        buttons
    }

    /// 歌い出しの行が、文か名前 `text`、ボタン `action` (名前と、押せるか)、候補 `positions` (名前と、今の位置か) で
    /// あることを確かめる。 並びは、文か名前、候補、ボタンの順。 名前 (`歌い出し`) は、最初の候補と同じ行の左に置く。
    /// 名前は 14 px の `#E6E8EE`、直し方の文を含むそのほかの文は 12 px の `#9AA1B2` で描く。
    #[track_caller]
    fn assert_row(
        &self,
        text: Option<&str>,
        action: Option<(&str, bool)>,
        positions: &[(&str, bool)],
        what: &str,
    ) {
        let expected: Vec<&str> = text.into_iter().collect();
        assert_eq!(self.alignment_texts(), expected, "{what}: 文");
        let buttons = self.alignment_buttons();
        let found_action: Vec<(&str, bool)> = buttons
            .iter()
            .filter(|button| button.selected.is_none())
            .map(|button| (button.label.as_str(), button.enabled))
            .collect();
        assert_eq!(
            found_action,
            action.into_iter().collect::<Vec<_>>(),
            "{what}: ボタン"
        );
        let found_positions: Vec<(&str, bool)> = buttons
            .iter()
            .filter_map(|button| Some((button.label.as_str(), button.selected?)))
            .collect();
        assert_eq!(found_positions, positions, "{what}: 候補");
        let candidates: Vec<&RowButton> = buttons
            .iter()
            .filter(|button| button.selected.is_some())
            .collect();
        let actions: Vec<&RowButton> = buttons
            .iter()
            .filter(|button| button.selected.is_none())
            .collect();
        for action in &actions {
            for candidate in &candidates {
                assert!(
                    candidate.rect.bottom() <= action.rect.top() + 1e-3,
                    "{what}: ボタン {action:?} は候補 {candidate:?} の下"
                );
            }
        }
        if let Some(text) = text {
            let painted = self.painted_texts_in(self.guide_area());
            assert!(
                painted.iter().any(|found| found == text),
                "{what}: 「{text}」が描かれている: {painted:?}"
            );
            let style = if text == NAME {
                (14.0, Color32::from_rgb(0xE6, 0xE8, 0xEE))
            } else {
                (12.0, Color32::from_rgb(0x9A, 0xA1, 0xB2))
            };
            assert_eq!(
                text_styles(&self.harness, text),
                [style],
                "{what}: 「{text}」の大きさと色"
            );
            let label = must_part(self.guide_part(Role::Label, text)).0;
            if text == NAME {
                let first = candidates.first().expect("名前の右に候補がある");
                assert!(
                    (label.center().y - first.rect.center().y).abs() < 1.0,
                    "{what}: 名前 {label:?} は候補 {first:?} と同じ行"
                );
                assert!(
                    label.right() <= first.rect.left(),
                    "{what}: 名前 {label:?} は候補 {first:?} の左"
                );
            } else {
                for button in &buttons {
                    assert!(
                        label.bottom() <= button.rect.top() + 1e-3,
                        "{what}: 文 {label:?} は {button:?} の上"
                    );
                }
            }
        }
    }

    /// 歌い出しの行のボタン `label` の位置。
    #[track_caller]
    fn row_button_center(&self, label: &str) -> Pos2 {
        let buttons = self.alignment_buttons();
        let found = buttons.iter().find(|button| button.label == label);
        assert!(found.is_some(), "「{label}」がある: {buttons:?}");
        found.map_or(Pos2::ZERO, |button| button.rect.center())
    }

    /// 歌い出しの行のボタン `label` をクリックする。
    #[track_caller]
    fn press_row(&mut self, label: &str) {
        let pos = self.row_button_center(label);
        self.click_at(pos);
    }

    /// ①-2 が済みの印か。
    #[track_caller]
    fn assert_cover_marker(&self, done: bool, what: &str) {
        let title = must_part(self.guide_part(Role::Label, COVER_TITLE)).0;
        let marked = self
            .done_marks()
            .iter()
            .any(|mark| (mark.y - title.center().y).abs() < 14.0);
        assert_eq!(marked, done, "{what}: 済みの印");
        assert_eq!(
            self.number_text_count(2),
            usize::from(!done),
            "{what}: 番号 2"
        );
    }

    /// ステータス表示の結果の行 (`「` で始まる行) を、上から順に。
    fn report_rows(&self) -> Vec<(String, egui::Rect)> {
        let area = must(self.app().layout().status, "status");
        let mut rows: Vec<(String, egui::Rect)> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                node.accesskit_node().bounding_box().is_some()
                    && area.contains(node.rect().center())
            })
            .filter_map(|node| Some((node_text(&node)?, node.rect())))
            .filter(|(text, _)| text.starts_with('「'))
            .collect();
        rows.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        rows
    }

    fn report_texts(&self) -> Vec<String> {
        self.report_rows()
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    }

    /// 「解析」>「歌い出しの位置を解析し直す」が無効かを読んで、メニューを閉じる。
    #[track_caller]
    fn position_item_disabled(&mut self) -> bool {
        self.open_analysis_menu();
        let disabled = self.item_disabled(MENU_ITEM);
        self.click_menu("解析");
        disabled
    }

    /// 「解析」>「歌い出しの位置を解析し直す」を選ぶ。
    #[track_caller]
    fn choose_reanalyze_position(&mut self) {
        self.open_analysis_menu();
        self.press_open_menu_item(MENU_ITEM);
    }
}

/// カラオケを判定し、ボーカルが 120 ms 前へ自動で動いた状態。
fn aligned(label: &str) -> (Fixture, Gates, TrackId, TrackId) {
    let (mut fixture, gates) = Fixture::with_alignment(label, true);
    let karaoke = fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    assert_eq!(fixture.vocal_offset_of(vocal), -5760, "120 ms 前へ動いた");
    (fixture, gates, karaoke, vocal)
}

/// 自動では動かない治具で、カラオケと解析済みのボーカルを読み込んだ状態。
fn manual(label: &str) -> (Fixture, Gates, TrackId, TrackId) {
    let (mut fixture, gates) = Fixture::with_alignment(label, false);
    let karaoke = fixture.add_backing(100);
    let vocal = fixture.add_analyzed_voice("vocal.wav");
    (fixture, gates, karaoke, vocal)
}

/// 候補 3 つ (元の位置・120 ms 前・90 ms 後ろ) のうち、`current` が今の位置。
fn candidates(current: Option<&str>) -> [(&'static str, bool); 3] {
    [ORIGINAL, EARLIER, LATER].map(|label| (label, current == Some(label)))
}

// ---- R12: 表の場面 ----

#[test]
fn r12_without_a_karaoke_the_step_has_no_row() {
    let (mut fixture, _gates) = Fixture::with_alignment("va-no-karaoke", false);
    fixture.assert_row(None, None, &[], "何もない");
    fixture.assert_cover_marker(false, "何もない");

    fixture.add_analyzed_voice("vocal.wav");

    fixture.assert_row(None, None, &[], "ボーカルだけ");
    fixture.assert_cover_marker(true, "ボーカルだけ");
}

#[test]
fn r12_without_a_vocal_the_step_has_no_row() {
    let (mut fixture, _gates) = Fixture::with_alignment("va-no-vocal", false);
    fixture.add_backing(100);

    fixture.assert_row(None, None, &[], "カラオケだけ");
    fixture.assert_cover_marker(false, "カラオケだけ");
}

#[test]
fn r12_an_unanalyzed_vocal_and_an_analysis_without_waiting_have_no_row() {
    let gate = GatedEstimator::new(Pyin::new());
    let (mut fixture, _gates) =
        Fixture::with_alignment_estimator("va-unanalyzed", false, Some(Arc::clone(&gate)));
    fixture.add_backing(100);
    let vocal = fixture.add_voice_unwaited("vocal.wav");
    fixture.assert_row(None, None, &[], "未解析で、解析も動いていない");

    assert!(fixture.session_mut().start_analysis(vocal).is_some());
    fixture.harness.run();
    fixture.assert_row(None, None, &[], "解析中で、待ちでない");

    gate.release();
    fixture.wait_analysis(vocal);
    fixture.assert_row(None, Some((ALIGN, true)), &[], "解析が済んだ");
}

#[test]
fn r12_the_search_shows_its_percent_and_the_step_number() {
    let (mut fixture, gates) = Fixture::with_alignment("va-searching", true);
    fixture.add_judged_backing(100);
    let _vocal = fixture.add_voice("vocal.wav");
    gates.aligner.wait_entered(1);
    fixture.harness.run();

    fixture.assert_row(
        Some("歌い出しの位置を探しています… 0%"),
        None,
        &[],
        "探索中",
    );
    fixture.assert_cover_marker(false, "探索中");

    gates.aligner.report(0.5);
    fixture.harness.run();
    fixture.assert_row(Some("歌い出しの位置を探しています… 50%"), None, &[], "半分");
    assert!(fixture.has_label("歌い出しの位置を探しています: vocal 50%"));

    fixture.finish_search(&gates, 0);
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "動かした");
    fixture.assert_cover_marker(true, "動かした");
}

#[test]
fn r12_the_step_number_stays_while_searching_after_the_karaoke_is_removed() {
    let (mut fixture, gates) = Fixture::with_alignment("va-searching-removed", true);
    let karaoke = fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    gates.aligner.wait_entered(1);

    fixture.edit(Command::RemoveTrack { track: karaoke });

    assert!(fixture.session().vocal_alignment_percent(vocal).is_some());
    fixture.assert_row(None, None, &[], "カラオケを消した");
    fixture.assert_cover_marker(false, "探索は動いている");

    fixture.finish_search(&gates, 0);
    fixture.assert_cover_marker(true, "探索が終わった");
}

#[test]
fn r12_a_waiting_vocal_has_no_row_during_the_judgement() {
    let (mut fixture, gates) = Fixture::with_alignment("va-wait-judge", true);
    gates.judge.hold();
    fixture.add_backing(100);
    fixture.add_voice("vocal.wav");

    fixture.assert_row(None, None, &[], "判定中");
    fixture.assert_cover_marker(true, "判定中");

    gates.judge.release();
    fixture.wait_judged();
    gates.aligner.wait_entered(1);
    fixture.harness.run();
    fixture.assert_row(
        Some("歌い出しの位置を探しています… 0%"),
        None,
        &[],
        "判定の後",
    );
    fixture.finish_search(&gates, 0);
}

#[test]
fn r12_a_waiting_vocal_has_no_row_during_the_analysis() {
    let gate = GatedEstimator::new(Pyin::new());
    let (mut fixture, gates) =
        Fixture::with_alignment_estimator("va-wait-analysis", true, Some(Arc::clone(&gate)));
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice_unwaited("vocal.wav");

    fixture.assert_row(None, None, &[], "解析中");

    gate.release();
    fixture.wait_analysis(vocal);
    fixture.finish_search(&gates, 0);
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "後");
}

#[test]
fn r12_a_shift_under_30_ms_says_the_position_fits() {
    let (mut fixture, gates) = Fixture::with_alignment("va-in-place", true);
    gates.aligner.set_result(found(0.02, &[]));
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);

    fixture.assert_row(Some(IN_PLACE), None, &[(ORIGINAL, true)], "30 ms 未満");
    assert_eq!(fixture.vocal_offset_of(vocal), 0);

    // 最良が 30 ms 未満でも、30 ms 以上のほかの候補は並ぶ
    let (mut fixture, gates) = Fixture::with_alignment("va-in-place-other", true);
    gates.aligner.set_result(found(0.02, &[0.09]));
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);

    fixture.assert_row(
        Some(IN_PLACE),
        None,
        &[(ORIGINAL, true), (LATER, false)],
        "ほかの候補がある",
    );
    assert_eq!(fixture.vocal_offset_of(vocal), 0);
}

// ---- J6 (f203): 最良の位置とのずれと、今の位置と候補の差の境 ----

#[test]
fn j6_a_best_shift_of_29_ms_fits_and_30_ms_is_listed() {
    let (mut fixture, gates) = Fixture::with_alignment("va-j6-29", true);
    gates.aligner.set_result(found(0.029, &[]));
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.assert_row(Some(IN_PLACE), None, &[(ORIGINAL, true)], "29 ms");

    let (mut fixture, gates) = Fixture::with_alignment("va-j6-30", true);
    gates.aligner.set_result(found(0.03, &[]));
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.assert_row(
        Some(NAME),
        None,
        &[(ORIGINAL, false), ("30 ms 後ろ", true)],
        "30 ms で動かした",
    );
    fixture.undo_once();
    fixture.assert_row(
        Some(NAME),
        None,
        &[(ORIGINAL, true), ("30 ms 後ろ", false)],
        "30 ms の元の位置は、合っていますと出さない",
    );
}

#[test]
fn j6_a_position_within_1_ms_of_a_candidate_is_that_candidate() {
    let (mut fixture, _gates, _, vocal) = aligned("va-j6-1ms");
    // 120 ms 前は -5760 サンプル。 47 サンプル (0.98 ms) は同じ位置、49 サンプル (1.02 ms) は違う位置
    fixture.move_vocal(vocal, -5760 + 47);
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "0.98 ms");
    fixture.move_vocal(vocal, -5760 + 49);
    fixture.assert_row(
        Some(NAME),
        Some((ALIGN, true)),
        &candidates(None),
        "1.02 ms",
    );
}

#[test]
fn r12_a_position_taken_back_past_the_result_follows_the_hand_mark() {
    // 手の印がない場合: 自動で動いた後にもう一度探して、2 回戻す
    let (mut fixture, gates, _, vocal) = aligned("va-undo-unmarked");
    fixture.choose_reanalyze_position();
    assert_eq!(fixture.session().vocal_alignment_percent(vocal), Some(0));
    fixture.finish_search(&gates, 1);
    assert_eq!(fixture.vocal_offset_of(vocal), -11520);
    fixture.undo_once();
    fixture.assert_row(Some(NAME), None, &candidates(Some(ORIGINAL)), "1 回戻した");
    fixture.undo_once();
    assert_eq!(fixture.vocal_offset_of(vocal), 0);
    fixture.assert_row(
        Some(NAME),
        Some((ALIGN, true)),
        &candidates(None),
        "手の印がない",
    );

    // 手の印がある場合: 手で 2 回動かしてから探して、2 回戻す
    let (mut fixture, gates, _, vocal) = manual("va-undo-marked");
    fixture.move_vocal(vocal, 4800);
    fixture.move_vocal(vocal, 9600);
    fixture.press_row(ALIGN);
    fixture.finish_search(&gates, 0);
    assert_eq!(fixture.vocal_offset_of(vocal), 3840);
    fixture.undo_once();
    fixture.undo_once();
    assert_eq!(fixture.vocal_offset_of(vocal), 4800);
    fixture.assert_row(
        Some(NAME),
        Some((ALIGN, true)),
        &candidates(None),
        "手の印がある",
    );
}

#[test]
fn r12_a_missing_karaoke_says_it_cannot_be_read() {
    let (mut fixture, _gates, _, _) = manual("va-missing");
    let dir = fixture.save_as("missing");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);

    fixture.assert_row(Some(UNREADABLE), None, &[], "参照切れ");
}

/// f210 の G5: 右ペインが最小の幅で、読み込めないときの文が折り返し、①-3 の題に重ならない。
#[test]
fn g5_the_unreadable_sentence_wraps_above_the_next_step_in_the_narrowest_side_pane() {
    let (mut fixture, _gates, _, _) = manual("va-missing-narrow");
    let dir = fixture.save_as("missing");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);
    fixture.narrow_side_pane();

    let sentence = assert_sentence_wrapped(&fixture, UNREADABLE);
    let next = must_part(fixture.guide_part(Role::Label, CORRECT_TITLE)).0;
    assert!(
        sentence.bottom() <= next.top() + 1e-3,
        "文 {sentence:?} は ①-3 の題 {next:?} の上"
    );
}

#[test]
fn r12_a_vocal_never_searched_offers_the_button_with_or_without_the_hand_mark() {
    let (mut fixture, gates, _, vocal) = manual("va-no-result");
    fixture.assert_row(None, Some((ALIGN, true)), &[], "手の印がない");

    fixture.move_vocal(vocal, 4800);
    fixture.assert_row(None, Some((ALIGN, true)), &[], "手の印がある");

    fixture.press_row(ALIGN);
    gates.aligner.wait_entered(1);
    fixture.harness.run();
    fixture.assert_row(
        Some("歌い出しの位置を探しています… 0%"),
        None,
        &[],
        "押した",
    );
    fixture.finish_search(&gates, 0);
    assert_eq!(fixture.vocal_offset_of(vocal), -960);
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "結果");
}

#[test]
fn r12_a_hand_marked_vocal_never_waits() {
    let (mut fixture, gates) = Fixture::with_alignment("va-marked", true);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.move_vocal(vocal, 4800);
    gates.judge.hold();

    fixture.add_backing(100);
    fixture.assert_row(None, Some((ALIGN, true)), &[], "判定中");

    gates.judge.release();
    fixture.wait_judged();
    fixture.assert_row(None, Some((ALIGN, true)), &[], "判定の後");
    assert!(gates.aligner.calls().is_empty());
}

#[test]
fn r12_a_vocal_tried_with_another_karaoke_never_waits() {
    let (mut fixture, gates, karaoke, _) = aligned("va-tried");
    fixture.edit(Command::RemoveTrack { track: karaoke });
    fixture.assert_row(None, None, &[], "カラオケを消した");
    gates.judge.hold();

    fixture.add_backing(200);
    fixture.assert_row(None, Some((ALIGN, true)), &[], "判定中");

    gates.judge.release();
    fixture.wait_judged();
    fixture.assert_row(None, Some((ALIGN, true)), &[], "判定の後");
    assert_eq!(gates.aligner.calls().len(), 1);
}

// ---- R7: 合う位置がないとき ----

#[test]
fn r7_the_retry_button_searches_again_from_the_moved_position() {
    let (mut fixture, gates) = Fixture::with_alignment("va-retry", true);
    gates.aligner.set_result(not_found());
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.assert_row(Some(NOT_FOUND), Some((RETRY, true)), &[], "合う位置がない");
    fixture.assert_cover_marker(true, "合う位置がない");
    assert_eq!(fixture.vocal_offset_of(vocal), 0);

    fixture.move_vocal(vocal, 4800);
    fixture.assert_row(Some(NOT_FOUND), Some((RETRY, true)), &[], "手で動かした");
    gates.aligner.set_result(found(-0.12, &[0.09]));
    fixture.press_row(RETRY);
    fixture.finish_search(&gates, 1);

    assert_eq!(fixture.vocal_offset_of(vocal), -960);
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "動かした");
}

#[test]
fn r7_the_retry_button_is_disabled_while_the_karaoke_is_missing() {
    let (mut fixture, gates) = Fixture::with_alignment("va-retry-missing", true);
    gates.aligner.set_result(not_found());
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    let dir = fixture.save_as("retry");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);

    fixture.assert_row(Some(NOT_FOUND), Some((RETRY, false)), &[], "参照切れ");
    fixture.press_row(RETRY);
    assert!(fixture.session().jobs().is_empty());
}

// ---- R8: 候補 ----

#[test]
fn r8_pressing_a_candidate_moves_in_one_history_and_the_current_one_does_nothing() {
    let (mut fixture, _gates, _, vocal) = aligned("va-candidates");
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "動かした");
    let before = fixture.history_count();

    fixture.press_row(LATER);
    assert_eq!(fixture.vocal_offset_of(vocal), 4320);
    assert_eq!(fixture.history_count(), before + 1);
    assert!(fixture.session().document().tracks()[1].offset_by_hand);
    fixture.assert_row(Some(NAME), None, &candidates(Some(LATER)), "90 ms 後ろ");

    fixture.press_row(LATER);
    assert_eq!(fixture.history_count(), before + 1, "今の位置のボタン");

    fixture.press_row(ORIGINAL);
    assert_eq!(fixture.vocal_offset_of(vocal), 0);
    assert_eq!(fixture.history_count(), before + 2);
    fixture.assert_row(Some(NAME), None, &candidates(Some(ORIGINAL)), "元の位置");

    fixture.undo_once();
    assert_eq!(fixture.vocal_offset_of(vocal), 4320, "1 回で戻る");
}

#[test]
fn r8_a_position_within_1_ms_is_the_current_one() {
    let (mut fixture, _gates, _, vocal) = aligned("va-within");
    fixture.move_vocal(vocal, -5736);
    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "0.5 ms");
    let before = fixture.history_count();

    fixture.press_row(EARLIER);

    assert_eq!(fixture.history_count(), before);
    assert_eq!(fixture.vocal_offset_of(vocal), -5736);
}

#[test]
fn r8_two_other_candidates_are_listed_in_order() {
    let (mut fixture, gates) = Fixture::with_alignment("va-four", true);
    gates.aligner.set_result(found(-0.12, &[0.09, 0.2]));
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);

    fixture.assert_row(
        Some(NAME),
        None,
        &[
            (ORIGINAL, false),
            (EARLIER, true),
            (LATER, false),
            ("200 ms 後ろ", false),
        ],
        "候補 4 つ",
    );
}

#[test]
fn r8_a_candidate_beyond_the_offset_limit_is_disabled() {
    let (mut fixture, _gates, karaoke, vocal) = aligned("va-limit");
    // カラオケを限度 (-3600 秒) まで動かすと、120 ms 前の候補だけが限度を超える
    fixture.move_vocal(karaoke, -172_800_000);
    let buttons = fixture.alignment_buttons();
    let enabled: Vec<(&str, bool)> = buttons
        .iter()
        .filter(|button| button.selected.is_some())
        .map(|button| (button.label.as_str(), button.enabled))
        .collect();
    assert_eq!(enabled, [(ORIGINAL, true), (EARLIER, false), (LATER, true)]);
    let before = fixture.history_count();

    fixture.press_row(EARLIER);

    assert_eq!(fixture.history_count(), before);
    assert_eq!(fixture.vocal_offset_of(vocal), -5760);
}

// ---- R13: 開き直しても同じ ----

#[test]
fn r13_the_same_row_is_shown_after_saving_and_opening_and_nothing_moves() {
    let (mut fixture, gates, _, vocal) = aligned("va-reopen");
    let dir = fixture.save_as("reopen");

    fixture.open_dir(&dir);

    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "開き直し");
    assert_eq!(fixture.vocal_offset_of(vocal), -5760);
    assert_eq!(gates.aligner.calls().len(), 1);
}

#[test]
fn r13_the_same_row_is_shown_after_recovering_the_autosave_and_nothing_moves() {
    let mut fixture = aligned_recovery_scene("va-recover");

    fixture.recover();
    fixture.wait_recovered_and_reopen();
    fixture.harness.run();

    fixture.assert_row(Some(NAME), None, &candidates(Some(EARLIER)), "復旧");
    let tracks = fixture.session().document().tracks();
    assert_eq!(tracks[1].offset.0, -5760);
    assert!(fixture.session().jobs().is_empty(), "探索は始まらない");
}

// ---- R10: 「解析」>「歌い出しの位置を解析し直す」 ----

#[test]
fn r10_the_menu_searches_only_the_displayed_vocal() {
    let (mut fixture, gates) = Fixture::with_alignment("va-menu", false);
    fixture.add_backing(100);
    let first = fixture.add_analyzed_voice("first.wav");
    let second = fixture.add_analyzed_voice("second.wav");
    fixture.move_vocal(second, 4800);
    fixture.harness.state_mut().select_track_for_test(second);
    fixture.harness.run();

    fixture.choose_reanalyze_position();

    assert_eq!(fixture.session().vocal_alignment_percent(second), Some(0));
    assert_eq!(fixture.session().vocal_alignment_percent(first), None);
    gates.aligner.wait_entered(1);
    fixture.harness.run();
    assert!(fixture.has_label("歌い出しの位置を探しています: second 0%"));
    fixture.finish_search(&gates, 0);
    assert_eq!(gates.aligner.calls().len(), 1);
    assert_eq!(
        fixture.vocal_offset_of(second),
        -960,
        "手の印があっても動かす"
    );
    assert_eq!(fixture.vocal_offset_of(first), 0);
}

#[test]
fn r10_the_menu_item_is_disabled_without_the_conditions() {
    let gate = GatedEstimator::new(Pyin::new());
    gate.release();
    let (mut fixture, gates) =
        Fixture::with_alignment_estimator("va-menu-disabled", false, Some(gate));
    assert!(fixture.position_item_disabled(), "ボーカルがない");

    let vocal = fixture.add_voice_unwaited("vocal.wav");
    assert!(fixture.position_item_disabled(), "未解析でカラオケがない");
    assert!(fixture.session_mut().start_analysis(vocal).is_some());
    fixture.wait_analysis(vocal);
    assert!(fixture.position_item_disabled(), "カラオケがない");

    let karaoke = fixture.add_backing(100);
    assert!(!fixture.position_item_disabled(), "そろっている");

    fixture.choose_reanalyze_position();
    gates.aligner.wait_entered(1);
    fixture.harness.run();
    assert!(fixture.position_item_disabled(), "探索中");
    fixture.finish_search(&gates, 0);
    assert!(!fixture.position_item_disabled(), "終わった");

    let dir = fixture.save_as("menu");
    std::fs::remove_file(fixture.tmp.path().join("karaoke100.wav")).unwrap();
    fixture.open_dir(&dir);
    assert_eq!(fixture.session().document().tracks()[1].id, karaoke);
    assert!(fixture.position_item_disabled(), "参照切れ");
}

#[test]
fn r10_the_menu_item_is_disabled_for_an_unanalyzed_vocal_with_a_karaoke() {
    let (mut fixture, _gates) = Fixture::with_alignment("va-menu-unanalyzed", false);
    fixture.add_backing(100);
    fixture.add_voice_unwaited("vocal.wav");

    assert!(fixture.position_item_disabled());
}

/// 解析し直す 3 つの操作がどれも始められる場面 (解析済みのボーカルと、判定済みのカラオケ)。 ジョブは動いていない。
#[track_caller]
fn ready_to_reanalyze(label: &str) -> (Fixture, Gates, TrackId) {
    let (mut fixture, gates) = Fixture::with_alignment(label, false);
    fixture.add_backing(100);
    assert!(fixture.session_mut().start_karaoke_analysis().is_some());
    fixture.wait_judged();
    let vocal = fixture.add_analyzed_voice("vocal.wav");
    fixture.wait_jobs();
    assert!(
        fixture
            .session()
            .document()
            .tempo()
            .layers
            .effective()
            .is_some(),
        "前提: 判定済み"
    );
    assert!(fixture.session().jobs().is_empty(), "前提: ジョブがない");
    assert!(fixture.session().can_start_karaoke_analysis(), "前提");
    assert!(fixture.session().can_start_vocal_alignment(vocal), "前提");
    assert!(fixture.session().can_start_analysis(vocal), "前提");
    (fixture, gates, vocal)
}

#[test]
fn a11_closing_does_not_start_a_reanalysis() {
    // 閉じる処理の最中は画面全体が無効になりメニューを開けないため、`run_menu_outcome` に選ばれた項目を直接渡して確かめる
    for (name, action_of) in [
        (
            "テンポとキー",
            (|_| AnalysisAction::ReanalyzeTempoAndKey) as fn(TrackId) -> AnalysisAction,
        ),
        ("歌い出しの位置", AnalysisAction::ReanalyzeVocalPosition),
        ("音符", AnalysisAction::ReanalyzeNotes),
    ] {
        let (mut fixture, _gates, vocal) = ready_to_reanalyze("a11-closing");
        let ctx = fixture.harness.ctx.clone();
        let action = action_of(vocal);

        fixture
            .harness
            .state_mut()
            .run_menu_analysis_for_test(&ctx, action, true);
        assert!(
            fixture.session().jobs().is_empty(),
            "{name}: 閉じる途中は始めない"
        );

        // 閉じる途中でなければ、その操作のジョブが動く (上の確認が空振りでないことの裏付け)
        fixture
            .harness
            .state_mut()
            .run_menu_analysis_for_test(&ctx, action, false);
        let session = fixture.session();
        let running = [
            session.karaoke_analysis_percent().is_some(),
            session.vocal_alignment_percent(vocal).is_some(),
            session.analysis_running(vocal),
        ];
        let expected = match action {
            AnalysisAction::ReanalyzeTempoAndKey => [true, false, false],
            AnalysisAction::ReanalyzeVocalPosition(_) => [false, true, false],
            AnalysisAction::ReanalyzeNotes(_) => [false, false, true],
            // 分離し直しは vocal_separation で、お手本は reference_analysis で確かめる
            AnalysisAction::SeparateVocals | AnalysisAction::ReanalyzeReference(_) => [false; 3],
        };
        assert_eq!(running, expected, "{name}: その操作のジョブだけが動く");
        assert_eq!(session.jobs().len(), 1, "{name}");
    }
}

// ---- R15: ステータス表示 ----

#[test]
fn r15_every_result_is_a_row_above_the_job_rows_until_the_next_edit() {
    let (mut fixture, gates) = Fixture::with_alignment("va-rows", true);
    let first = fixture.add_voice("first.wav");
    fixture.add_voice("second.wav");
    // 判定の結果を画面が取り込むまで描画する (取り込んだときに 2 つの探索が始まる)
    fixture.add_judged_backing(100);
    gates.aligner.wait_entered(2);
    gates.aligner.release_call(0);
    gates.aligner.release_call(1);
    fixture.wait_jobs();

    let mut texts = fixture.report_texts();
    texts.sort();
    assert_eq!(
        texts,
        [
            "「first」の歌い出しを 120 ms 前へ動かしました",
            "「second」の歌い出しを 120 ms 前へ動かしました",
        ]
    );

    assert!(fixture.session_mut().start_vocal_alignment(first).is_some());
    gates.aligner.wait_entered(3);
    fixture.harness.run();
    let rows = fixture.report_rows();
    assert_eq!(rows.len(), 2, "探索を始めても残る");
    let job = fixture
        .harness
        .get_by_label("歌い出しの位置を探しています: first 0%")
        .rect();
    let gap = job.top() - rows[1].1.bottom();
    assert!(
        (0.0..12.0).contains(&gap),
        "ジョブの行のすぐ上: {rows:?} {job:?}"
    );
    fixture.finish_search(&gates, 2);

    fixture.set_volume(-3.0);
    fixture.harness.run();
    assert_eq!(fixture.report_texts(), Vec::<String>::new());
}

#[test]
fn r15_all_five_sentences_are_rows_just_above_the_job_rows() {
    let (mut fixture, gates) = Fixture::with_alignment("va-five-rows", true);
    // 手で決めた位置のボーカル: カラオケの読み込みで始めた判定が終わると、動かさなかった行が出る
    let kept = fixture.add_voice("kept.wav");
    fixture.move_vocal(kept, 4800);
    fixture.add_judged_backing(100);
    for (index, (name, result)) in [
        ("moved.wav", found(-0.12, &[])),
        ("fits.wav", found(0.02, &[])),
        ("unmatched.wav", not_found()),
    ]
    .into_iter()
    .enumerate()
    {
        gates.aligner.set_result(result);
        fixture.add_voice(name);
        fixture.finish_search(&gates, index);
    }
    gates.aligner.set_panic(true);
    fixture.add_voice("broken.wav");
    fixture.wait_jobs();
    gates.aligner.set_panic(false);
    // 止めた探索を 1 つ動かして、ジョブの行を出す
    assert!(fixture.session_mut().start_vocal_alignment(kept).is_some());
    gates.aligner.wait_entered(5);
    fixture.harness.run();

    assert_eq!(
        fixture.report_texts(),
        [
            "「kept」は、位置を手で決めているため、自動では動かしていません",
            "「moved」の歌い出しを 120 ms 前へ動かしました",
            "「fits」の歌い出しの位置は合っています",
            "「unmatched」の歌い出しを自動で合わせられませんでした。ボーカルを大まかな位置へ動かしてから、もう一度試してください",
            "「broken」の歌い出しの位置を探せませんでした",
        ]
    );
    let rows = fixture.report_rows();
    for pair in rows.windows(2) {
        let gap = pair[1].1.top() - pair[0].1.bottom();
        assert!((0.0..12.0).contains(&gap), "続けて並ぶ: {rows:?}");
    }
    let job = fixture
        .harness
        .get_by_label("歌い出しの位置を探しています: kept 0%")
        .rect();
    let gap = job.top() - rows[4].1.bottom();
    assert!(
        (0.0..12.0).contains(&gap),
        "ジョブの行のすぐ上: {rows:?} {job:?}"
    );
    fixture.finish_search(&gates, 4);
}

#[test]
fn r15_the_row_is_shown_while_the_guide_is_hidden() {
    let (mut fixture, gates) = Fixture::with_alignment("va-rows-hidden", true);
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.click_button("詳細");
    assert!(fixture.app().layout().guide.is_none());

    fixture.finish_search(&gates, 0);

    assert_eq!(
        fixture.report_texts(),
        ["「vocal」の歌い出しを 120 ms 前へ動かしました"]
    );
}

// ---- R17: 失敗 ----

#[test]
fn r17_a_failed_search_of_the_user_shows_the_error_window() {
    let (mut fixture, gates, _, vocal) = manual("va-fail-user");
    gates.aligner.set_panic(true);

    fixture.press_row(ALIGN);
    fixture.wait_jobs();

    assert_eq!(
        fixture.error_messages(),
        [
            "「vocal」の歌い出しの位置の探索に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「歌い出しの位置を解析し直す」でやり直してください。"
        ]
    );
    assert_eq!(fixture.vocal_offset_of(vocal), 0);
    assert_eq!(fixture.report_texts(), Vec::<String>::new());
}

#[test]
fn r17_a_failed_automatic_search_shows_only_the_row() {
    let (mut fixture, gates) = Fixture::with_alignment("va-fail-auto", true);
    gates.aligner.set_panic(true);
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.wait_jobs();

    assert_eq!(fixture.error_messages(), Vec::<String>::new());
    assert_eq!(
        fixture.report_texts(),
        ["「vocal」の歌い出しの位置を探せませんでした"]
    );
    assert_eq!(fixture.vocal_offset_of(vocal), 0);
}

// ---- 入力の途中 ----

#[test]
fn a_value_typed_in_the_tempo_window_is_committed_before_the_candidate() {
    let (mut fixture, _gates, _, vocal) = aligned("va-typing-tempo");
    fixture.open_tempo_window("114 BPM 推定");
    fixture.type_tempo("120");
    let before = fixture.history_count();

    fixture.press_row(LATER);

    assert_eq!(fixture.history_count(), before + 2, "別の履歴");
    assert_eq!(fixture.vocal_offset_of(vocal), 4320);
    fixture.undo_once();
    assert_eq!(fixture.vocal_offset_of(vocal), -5760, "後の履歴は候補");
    assert_eq!(fixture.bpms(), [120.0], "先の履歴は入力した値");
}

#[test]
fn a_value_typed_in_the_offset_field_is_committed_before_the_candidate() {
    let (mut fixture, _gates, _, vocal) = aligned("va-typing-offset");
    fixture.harness.state_mut().select_track_for_test(vocal);
    fixture.show_detail_with_room();
    fixture.replace_text("開始位置", "10.000");
    let before = fixture.history_count();

    fixture.click_button("ガイド");
    fixture.press_row(LATER);

    assert_eq!(fixture.history_count(), before + 2, "別の履歴");
    assert_eq!(fixture.vocal_offset_of(vocal), 4320);
    fixture.undo_once();
    assert_eq!(fixture.vocal_offset_of(vocal), 480, "先に確定した入力の値");
}

// ---- 選べないとき ----

#[test]
fn the_row_buttons_do_nothing_while_a_confirmation_is_open() {
    let (mut fixture, gates, _, vocal) = aligned("va-confirm");
    let candidate = fixture.row_button_center(LATER);
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));
    let history = fixture.history_count();

    fixture.click_at(candidate);

    assert_eq!(fixture.history_count(), history);
    assert_eq!(fixture.vocal_offset_of(vocal), -5760);
    assert!(fixture.has_label(CONFIRM));
    assert_eq!(gates.aligner.calls().len(), 1);

    let (mut fixture, gates, _, _) = manual("va-confirm-align");
    let button = fixture.row_button_center(ALIGN);
    fixture.request_close();
    assert!(fixture.has_label(CONFIRM));

    fixture.click_at(button);

    assert!(fixture.session().jobs().is_empty());
    assert!(gates.aligner.calls().is_empty());
}

#[test]
fn the_row_buttons_do_nothing_in_the_frame_of_the_close_request() {
    let (mut fixture, _gates, _, vocal) = aligned("va-closing-candidate");
    // 未保存の変更があると確認のダイアログが出るので、保存してから閉じる
    fixture.save_as("closing");
    let pos = fixture.row_button_center(LATER);
    fixture.frame_with(vec![pointer_moved(pos)]);
    fixture.frame_with(vec![primary_button(pos, true)]);
    fixture.push_close();
    fixture.frame_with(vec![primary_button(pos, false)]);

    assert_eq!(fixture.vocal_offset_of(vocal), -5760);

    let (mut fixture, gates, _, _) = manual("va-closing-align");
    fixture.save_as("closing");
    let pos = fixture.row_button_center(ALIGN);
    fixture.frame_with(vec![pointer_moved(pos)]);
    fixture.frame_with(vec![primary_button(pos, true)]);
    fixture.push_close();
    fixture.frame_with(vec![primary_button(pos, false)]);

    assert!(fixture.session().jobs().is_empty());
    assert!(gates.aligner.calls().is_empty());
}

// ---- 幅 ----

/// ガイドの描いた文 `text` が、省略されずに折り返して、ガイドの内側にあることを確かめ、その矩形を返す。
#[track_caller]
fn assert_sentence_wrapped(fixture: &Fixture, text: &str) -> egui::Rect {
    let area = fixture.guide_area().expand(1e-3);
    let painted: Vec<(egui::Rect, usize, bool)> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(painted) if painted.galley.text() == text => Some((
                painted.visual_bounding_rect(),
                painted.galley.rows.len(),
                painted
                    .galley
                    .rows
                    .iter()
                    .any(|row| row.text().ends_with('…')),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(painted.len(), 1, "「{text}」を描いた文字が 1 つ");
    let (sentence, rows, truncated) = painted[0];
    assert!(rows >= 2, "折り返す: {rows} 行");
    assert!(!truncated, "省略しない");
    assert!(
        area.contains_rect(sentence),
        "{sentence:?} は {area:?} の内側"
    );
    sentence
}

/// 歌い出しの行のボタンと候補が、ガイドの内側で、`top` より下で重ならず、①-3 の題がその下にあることを確かめる。
/// ボタンと候補の行の数を返す。
#[track_caller]
fn assert_row_buttons_fit(fixture: &Fixture, top: f32) -> usize {
    let area = fixture.guide_area().expand(1e-3);
    let buttons = fixture.alignment_buttons();
    let mut tops: Vec<f32> = Vec::new();
    for (index, button) in buttons.iter().enumerate() {
        let rect = button.rect;
        assert!(area.contains_rect(rect), "{button:?} は {area:?} の内側");
        assert!(rect.top() >= top - 1e-3, "{button:?} は {top} より下");
        for other in &buttons[index + 1..] {
            assert!(
                !rect.shrink(0.5).intersects(other.rect.shrink(0.5)),
                "{button:?} と {other:?} は重ならない"
            );
        }
        if !tops.iter().any(|top| (top - rect.top()).abs() < 1.0) {
            tops.push(rect.top());
        }
    }
    let next = must_part(fixture.guide_part(Role::Label, CORRECT_TITLE)).0;
    let bottom = buttons
        .iter()
        .map(|button| button.rect.bottom())
        .fold(top, f32::max);
    assert!(
        next.top() >= bottom - 1e-3,
        "①-3 の題 {next:?} は下 ({bottom})"
    );
    tops.len()
}

#[test]
fn the_longest_row_and_four_candidates_wrap_inside_the_narrowest_side_pane() {
    let (mut fixture, gates) = Fixture::with_alignment("va-narrow", true);
    let handle = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
    fixture.drag(handle, handle + vec2(100.0, 0.0));
    assert_close(fixture.app().side_pane_width(), 200.0, "最小の幅");
    gates.aligner.set_result(not_found());
    fixture.add_judged_backing(100);
    let vocal = fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);

    let sentence = assert_sentence_wrapped(&fixture, NOT_FOUND);
    assert_eq!(fixture.alignment_buttons().len(), 1);
    assert_row_buttons_fit(&fixture, sentence.bottom());

    gates.aligner.set_result(found(-0.12, &[0.09, 0.2]));
    fixture.press_row(RETRY);
    fixture.finish_search(&gates, 1);
    fixture.move_vocal(vocal, 2400);

    fixture.assert_row(
        Some(NAME),
        Some((ALIGN, true)),
        &[
            (ORIGINAL, false),
            (EARLIER, false),
            (LATER, false),
            ("200 ms 後ろ", false),
        ],
        "候補 4 つ",
    );
    let (top, _) = fixture.alignment_band();
    let rows = assert_row_buttons_fit(&fixture, top);
    assert!(rows >= 3, "ボタンと候補は折り返す: {rows} 行");
}
