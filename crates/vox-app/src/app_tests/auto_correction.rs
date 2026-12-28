//! ガイドの ①-3 (キー・補正の強さ・補正する・補正を取り消す・結果の行・知らせ) の画面のテスト
//! (feature doc f062 の `### ①-3 ボーカルを自動補正`・`### ①-3 の知らせと結果の行`・`### 強さとスライダーの値`、検証項目
//! GC3〜GC8・GC11 の強さの部分と、実装計画の Review Focus 1〜3)。 知らせがトラックのキーに従うことは、f129 の
//! 検証項目 A7・A8。
//!
//! 期待値は feature doc の literal。 補正の値は、キーなしのとき最も近い半音 (100 セントの倍数) になる。 音符の
//! 中心音高 (基準値) は、種類ごとに 6040 (→6000)、6060 (→6100)、6070 (→6100) セントなど、半音の中間 (6050) を避けて選ぶ。

use std::sync::Arc;
use vox_core::PitchStrength;

use egui::Key;
use egui::accesskit::{Role, Toggled};
use vox_core::{
    AutoPitchRecord, Cents, Command, KeyChoice, KeyMode, MusicalKey, Note, NoteId, Pyin,
    SourceFrame, TrackCorrection, TrackId, TrackKey, pitch_correction_counts,
};

use super::guide::{STAGES, must_part, two_note_wav};
use super::pitch_move::{RecordingStorage, contains_ignore_case, files_under};
use super::vocal_editor::{RATE, note};
use super::*;
use crate::auto_correction::{
    CorrectionRequest, CorrectionStrength, KEY_CHANGED_NOTICE, REANALYZED_NOTICE,
};
use crate::theme;

const KEY: &str = "キー";
const STRENGTH: &str = "補正の強さ";
const TIMING_STRENGTH: &str = "タイミングの強さ";
/// テンポがないときの、結果の行の 2 行目。 このファイルの場面はテンポがない。
const NO_TEMPO_ROW: &str = "テンポがないため、タイミングは補正していません。ツールバーの BPM を押して入力してから、かけ直してください";
pub(super) const APPLY: &str = "補正する";
pub(super) const CLEAR: &str = "補正を取り消す";
/// 手順 3 (① の 3 番目) の番号 (0 から)。
const STEP: usize = 2;

/// 音符の種類。 手で直した音符かどうかは種類で決まり、補正の値 (`center.auto`) の有無は `Spec` で決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// 手の値なし (手で直していない音符)。 基準 6040 セント。
    Plain,
    /// 手で音高を直した (手で直した音符。 `center.manual`)。 基準 6030、手の値 6200。
    HandPitch,
    /// 無音 (手で直した音符)。 基準 6050。
    Muted,
    /// 描いたカーブ (手で直した音符)。 基準 6020。
    Curve,
    /// 揺れの倍率だけを直した (手で直した音符)。 基準 6060。
    ModulationOnly,
    /// 境界の印だけ (手で直した音符でない)。 基準 6070。
    BoundariesOnly,
    /// 開始位置・長さの手動値だけ (手で直した音符でない)。 基準 6080。
    TimingOnly,
}

/// (種類, 補正の値を持つか)。
pub(super) type Spec = (Kind, bool);

/// 補正の値を持たない音符の並び。
pub(super) fn plain(kinds: &[Kind]) -> Vec<Spec> {
    kinds.iter().map(|kind| (*kind, false)).collect()
}

/// すべて補正の値を持つ音符の並び。
pub(super) fn with_auto(kinds: &[Kind]) -> Vec<Spec> {
    kinds.iter().map(|kind| (*kind, true)).collect()
}

/// 識別子 `id` (1 から。 元音源時刻の順) の音符。
fn kind_note(id: u64, (kind, has_auto): Spec) -> Note {
    let base = match kind {
        Kind::Plain => 6040.0,
        Kind::HandPitch => 6030.0,
        Kind::Muted => 6050.0,
        Kind::Curve => 6020.0,
        Kind::ModulationOnly => 6060.0,
        Kind::BoundariesOnly => 6070.0,
        Kind::TimingOnly => 6080.0,
    };
    let mut made = note(id, id as i64 * 48000, 24000, base, 1.0);
    match kind {
        Kind::HandPitch => made.center.manual = Some(Cents(6200.0)),
        Kind::Muted => made.muted = true,
        Kind::ModulationOnly => made.modulation_scale.manual = Some(1.5),
        Kind::BoundariesOnly => made.boundaries_edited = true,
        Kind::TimingOnly => {
            let mut span = made.timing.base;
            span.len = vox_core::FrameCount(span.len.0 / 2);
            made.timing.manual = Some(span);
        }
        Kind::Plain | Kind::Curve => {}
    }
    if has_auto {
        made.center.auto = Some(Cents(base + 5.0));
    }
    made
}

impl Fixture {
    /// 歌ってみたボーカルを `tracks.len()` 個読み込み (表示幅 1000 px)、トラックごとに音符を置く。 音符の識別子は
    /// トラックの中で 1 から。 `Kind::Curve` の音符には、描いたカーブを付ける。
    pub(super) fn correction_fixture(label: &str, tracks: &[Vec<Spec>]) -> Fixture {
        let mut fixture = Fixture::new(label);
        for index in 0..tracks.len() {
            fixture.load_wav(&format!("cover{index}.wav"), RATE, RATE as usize * 10);
        }
        fixture.calibrate_default(Some(1000.0));
        for (index, specs) in tracks.iter().enumerate() {
            let notes = specs
                .iter()
                .enumerate()
                .map(|(position, spec)| kind_note(position as u64 + 1, *spec))
                .collect();
            fixture.install_analysis_on(index, notes, None);
            let track = fixture.track_id(index);
            for (position, (kind, _)) in specs.iter().enumerate() {
                if *kind != Kind::Curve {
                    continue;
                }
                let id = position as u64 + 1;
                let start = id * 48000;
                let applied = fixture.session_mut().apply(Command::DrawNoteCurve {
                    track,
                    note: NoteId(id),
                    points: vec![
                        (SourceFrame(start + 1000), Cents(6020.0)),
                        (SourceFrame(start + 2000), Cents(6030.0)),
                    ],
                });
                assert!(applied, "描いたカーブを付けられる");
            }
        }
        fixture.harness.run();
        fixture
    }

    /// 最後に commit した版の補正の数。
    pub(super) fn counts(&self) -> vox_core::PitchCorrectionCounts {
        pitch_correction_counts(self.session().committed_document())
    }

    /// トラック `index` の音符の (識別子, 補正の値)。 識別子の順。
    pub(super) fn autos(&self, index: usize) -> Vec<(u64, Option<f64>)> {
        let track = self.track_at(index);
        let mut found: Vec<(u64, Option<f64>)> = track
            .analysis
            .iter()
            .flat_map(|analysis| analysis.phrases.iter())
            .flat_map(|phrase| phrase.notes().iter())
            .map(|note| (note.id.0, note.center.auto.map(|cents| cents.0)))
            .collect();
        found.sort_by_key(|(id, _)| *id);
        found
    }

    /// ガイドの ①-3 の中の、役割が `role` で文言が `label` のノードの (位置、無効か)。
    fn step_part(&self, role: Role, label: &str) -> Option<(egui::Rect, bool)> {
        self.guide_step_part(STEP, role, label)
    }

    /// ①-3 のボタン `label` が有効か。 ボタンがなければ失敗する。
    pub(super) fn step_button_enabled(&self, label: &str) -> bool {
        !must_part(self.step_part(Role::Button, label)).1
    }

    /// ①-3 のボタン `label` を押す。
    pub(super) fn press_step(&mut self, label: &str) {
        let (rect, _) = must_part(self.step_part(Role::Button, label));
        self.click_at(rect.center());
        self.harness.run_steps(3);
    }

    /// ①-3 の題の下の、ラベル (役割が `Label`) の文言を、`キー`・`補正の強さ`・`タイミングの強さ` を除いて上から順に。
    /// 結果の行と知らせ。
    pub(super) fn step_sentences(&self) -> Vec<String> {
        let mut found: Vec<(f32, String)> = self
            .guide_step_nodes(STEP)
            .into_iter()
            .filter(|(role, text, _, _)| {
                *role == Role::Label
                    && ![KEY, STRENGTH, TIMING_STRENGTH, STAGES[0].1[STEP]].contains(&text.as_str())
            })
            .map(|(_, text, _, rect)| (rect.top(), text))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, text)| text).collect()
    }

    /// ①-3 の中の、文言が `label` のノードのうち、ガイドの領域の中にあるもの。
    fn step_node_by_label(&self, label: &str) -> Option<egui_kittest::Node<'_>> {
        let area = self.guide_area();
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() != Role::Label)
            .filter(|node| node.accesskit_node().label().as_deref() == Some(label))
            .find(|node| area.contains(node.rect().center()))
    }

    /// 強さの 4 つの部品の、`selected` の状態 (しない・弱い・ふつう・強いの順)。
    fn strength_toggles(&self) -> Vec<Option<Toggled>> {
        ["しない", "弱い", "ふつう", "強い"]
            .into_iter()
            .map(|label| {
                let node = self.step_node_by_label(label);
                assert!(node.is_some(), "強さ「{label}」の部品がある");
                node.and_then(|node| node.accesskit_node().toggled())
            })
            .collect()
    }

    /// ガイドの ①-3 のキーの選択のノード。 ガイドを描いていなければ `None`。
    pub(super) fn guide_key_node(&self) -> Option<egui_kittest::Node<'_>> {
        let area = self.app().layout().guide?;
        self.harness
            .root()
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::ComboBox)
            .filter(|node| node.accesskit_node().label().as_deref() == Some(KEY))
            .find(|node| area.contains(node.rect().center()))
    }

    /// ガイドの ①-3 のキーの選択の、選んでいる文言。
    fn guide_key_text(&self) -> Option<String> {
        self.guide_key_node()
            .and_then(|node| node.accesskit_node().value())
    }

    /// ガイドの ①-3 のキーの選択を開き、項目 `name` を押す。 項目は一覧の見える範囲にある (上の方のキーだけを選ぶ)。
    pub(super) fn choose_key_in_guide(&mut self, name: &str) {
        let node = self.guide_key_node();
        assert!(node.is_some(), "ガイドに「{KEY}」の選択がある");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run_steps(3);
        let item = self
            .popup_choices()
            .into_iter()
            .find(|node| node.accesskit_node().label().as_deref() == Some(name))
            .map(|node| node.rect());
        assert!(item.is_some(), "一覧に「{name}」がある");
        self.click_at(item.map_or(egui::Pos2::ZERO, |rect| rect.center()));
        self.harness.run_steps(3);
    }

    /// 補正の記録を `record` にした版を置く (履歴に積む)。
    pub(super) fn set_record(&mut self, record: Option<AutoPitchRecord>) {
        let document = self.session().document().with_auto_pitch(record);
        self.session_mut().push_version_for_test(document);
        self.harness.run();
    }

    /// トラック `index` のキーを `key` にする (履歴に積む)。
    fn set_track_key(&mut self, index: usize, key: TrackKey) {
        let track = self.track_id(index);
        assert!(
            self.session_mut()
                .apply(Command::SetTrackKey { track, key }),
            "トラックのキーが変わる"
        );
        self.harness.run();
    }

    /// 右ペインを 100 px 広げる。
    pub(super) fn widen_side_pane(&mut self) {
        let width = self.app().side_pane_width();
        let handle = must(self.app().layout().side_pane_handle, "side_pane_handle").center();
        self.drag(handle, handle - vec2(100.0, 0.0));
        assert_close(self.app().side_pane_width(), width + 100.0, "広げた幅");
    }

    /// 右ペインを最小の幅 (200 px) にする。
    pub(super) fn narrow_side_pane(&mut self) {
        let handle = must(self.app().layout().side_pane_handle, "side_pane_handle").center();
        self.drag(handle, handle + vec2(100.0, 0.0));
        assert_close(self.app().side_pane_width(), 200.0, "最小の幅");
    }
}

/// テンポがない場面で補正した後の結果の行 (1 行目が `first`)。
fn applied_rows(first: &str) -> Vec<String> {
    vec![first.to_string(), NO_TEMPO_ROW.to_string()]
}

/// 結果の行 `rows` の下に、知らせ `notices` が並ぶ文の列。
fn followed_by(rows: &[String], notices: &[&str]) -> Vec<String> {
    rows.iter()
        .cloned()
        .chain(notices.iter().map(|notice| notice.to_string()))
        .collect()
}

fn key_of(tonic: u8, mode: KeyMode) -> Option<MusicalKey> {
    MusicalKey::new(tonic, mode)
}

fn d_major() -> Option<MusicalKey> {
    key_of(2, KeyMode::Major)
}

fn c_major() -> Option<MusicalKey> {
    key_of(0, KeyMode::Major)
}

/// 2 つのトラックの場面。 補正の値を書く音符は 7 つすべてで、手で直した音符は 4 つ (トラック 0 の識別子 2・3・4、トラック 1 の識別子 2)、
/// 手で直していない音符は 3 つ (トラック 0 の識別子 1、トラック 1 の識別子 1 と 3)。
fn two_track_fixture(label: &str) -> Fixture {
    Fixture::correction_fixture(
        label,
        &[
            plain(&[
                Kind::Plain,
                Kind::HandPitch,
                Kind::Muted,
                Kind::ModulationOnly,
            ]),
            plain(&[Kind::Plain, Kind::Curve, Kind::BoundariesOnly]),
        ],
    )
}

// ---- GC3: ①-3 の並び ----

/// 手順の番号の丸 (`ガイドの領域の中`) の線の色を上から順に。
fn circle_colors(fixture: &Fixture) -> Vec<egui::Color32> {
    fixture
        .guide_circles()
        .into_iter()
        .map(|(_, color)| color)
        .collect()
}

/// 行ごとに分けた (役割, 文言)。 中心の y が 6 px 以内のノードを同じ行とし、行の中は左から順。
pub(super) fn rows_of(nodes: Vec<(Role, String, bool, egui::Rect)>) -> Vec<Vec<(Role, String)>> {
    let mut nodes = nodes;
    nodes.sort_by(|a, b| a.3.center().y.total_cmp(&b.3.center().y));
    // (行の中心の y, 行の中の (左端の x, 役割, 文言))
    type Row = (f32, Vec<(f32, Role, String)>);
    let mut rows: Vec<Row> = Vec::new();
    for (role, text, _, rect) in nodes {
        match rows.last_mut() {
            Some((y, row)) if (rect.center().y - *y).abs() <= 6.0 => {
                row.push((rect.left(), role, text));
            }
            _ => rows.push((rect.center().y, vec![(rect.left(), role, text)])),
        }
    }
    rows.into_iter()
        .map(|(_, mut row)| {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            row.into_iter()
                .map(|(_, role, text)| (role, text))
                .collect()
        })
        .collect()
}

#[test]
fn gc3_step_3_lists_key_strength_and_buttons_in_order() {
    let mut fixture = Fixture::new("gc3");
    // 4 つの項目が 1 行に入るかは書体の幅で変わるので、右ペインを広げて確かめる (折り返しは f203 の J15 が確かめる)
    fixture.widen_side_pane();
    // 題は有効の表示で、丸は有効の色
    assert_eq!(
        fixture
            .guide_step_titles()
            .into_iter()
            .find(|(text, _)| text == STAGES[0].1[STEP]),
        Some((STAGES[0].1[STEP].to_string(), false)),
        "手順 3 の題は有効"
    );
    assert_eq!(circle_colors(&fixture)[STEP], theme::TEXT);

    // 題の下に、キー → 補正の強さ → タイミングの強さの名前 → その 4 つの項目 → 2 つのボタンの順。 結果の行も
    // 知らせもない
    let nodes: Vec<_> = fixture
        .guide_step_nodes(STEP)
        .into_iter()
        .filter(|(role, text, _, _)| !(*role == Role::Label && text == STAGES[0].1[STEP]))
        .collect();
    assert_eq!(
        rows_of(nodes),
        vec![
            vec![
                (Role::Label, KEY.to_string()),
                (Role::ComboBox, KEY.to_string())
            ],
            vec![
                (Role::Label, STRENGTH.to_string()),
                (Role::Button, "しない".to_string()),
                (Role::Button, "弱い".to_string()),
                (Role::Button, "ふつう".to_string()),
                (Role::Button, "強い".to_string()),
            ],
            vec![(Role::Label, TIMING_STRENGTH.to_string())],
            vec![
                (Role::Button, "タイミングの強さ: しない".to_string()),
                (Role::Button, "タイミングの強さ: 弱い".to_string()),
                (Role::Button, "タイミングの強さ: ふつう".to_string()),
                (Role::Button, "タイミングの強さ: 強い".to_string()),
            ],
            vec![
                (Role::Button, APPLY.to_string()),
                (Role::Button, CLEAR.to_string()),
            ],
        ]
    );
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    assert_eq!(fixture.guide_key_text().as_deref(), Some("キーなし"));

    // 起動直後は `ふつう` だけが選ばれている
    assert_eq!(
        fixture.strength_toggles(),
        vec![
            Some(Toggled::False),
            Some(Toggled::False),
            Some(Toggled::True),
            Some(Toggled::False)
        ]
    );
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Normal
    );

    // 並びは、手順 4 の題より上
    let step_4 = must_part(fixture.guide_part(Role::Label, STAGES[0].1[3])).0;
    let clear = must_part(fixture.step_part(Role::Button, CLEAR)).0;
    assert!(clear.bottom() <= step_4.top(), "{clear:?} {step_4:?}");
}

#[test]
fn gc3_choosing_a_strength_selects_only_it() {
    let mut fixture = Fixture::new("gc3-strength");
    for (label, expected, toggles) in [
        (
            "しない",
            CorrectionStrength::Off,
            [true, false, false, false],
        ),
        (
            "弱い",
            CorrectionStrength::Weak,
            [false, true, false, false],
        ),
        (
            "強い",
            CorrectionStrength::Strong,
            [false, false, false, true],
        ),
        (
            "ふつう",
            CorrectionStrength::Normal,
            [false, false, true, false],
        ),
    ] {
        let (rect, _) = must_part(fixture.step_part(Role::Button, label));
        fixture.click_at(rect.center());
        assert_eq!(fixture.app().correction_strength(), expected, "{label}");
        assert_eq!(
            fixture.strength_toggles(),
            toggles.map(|on| Some(Toggled::from(on))).to_vec(),
            "{label} を選んだ後"
        );
    }
}

// ---- GC4: キーの選択はツールバーと同じ ----

#[test]
fn gc4_step_3_key_select_and_toolbar_show_the_same_key() {
    let mut fixture = Fixture::new("gc4");
    let history = fixture.history();
    assert_eq!(fixture.key_text().as_deref(), Some("キーなし"));
    assert_eq!(fixture.guide_key_text().as_deref(), Some("キーなし"));

    // ガイドで選ぶ: ツールバーも変わり、履歴が 1 段増える
    fixture.choose_key_in_guide("D major");
    assert_eq!(fixture.session().document().key(), d_major());
    assert_eq!(fixture.guide_key_text().as_deref(), Some("D major"));
    assert_eq!(fixture.key_text().as_deref(), Some("D major"));
    assert_eq!(fixture.history(), history + 1);

    // すでに選んでいるキーを選んでも、履歴は増えない
    fixture.choose_key_in_guide("D major");
    assert_eq!(fixture.history(), history + 1);

    // ツールバーで「キーなし」を選ぶ: ガイドも変わる
    fixture.choose_key(NO_KEY_NAME);
    assert_eq!(fixture.session().document().key(), None);
    assert_eq!(fixture.key_text().as_deref(), Some("キーなし"));
    assert_eq!(fixture.guide_key_text().as_deref(), Some("キーなし"));
    assert_eq!(fixture.history(), history + 2);

    // ガイドで「キーなし」でないキーから「キーなし」へ
    fixture.choose_key_in_guide("C major");
    assert_eq!(fixture.guide_key_text().as_deref(), Some("C major"));
    fixture.choose_key_in_guide(NO_KEY_NAME);
    assert_eq!(fixture.session().document().key(), None);
    assert_eq!(fixture.key_text().as_deref(), Some("キーなし"));
    assert_eq!(fixture.guide_key_text().as_deref(), Some("キーなし"));
}

const NO_KEY_NAME: &str = "キーなし";

// ---- GC5: 補正する ----

#[test]
fn gc5_apply_counts_and_replaces_with_the_new_strength() {
    let mut fixture = two_track_fixture("gc5");
    let history = fixture.history();
    let counts = fixture.counts();
    // N は範囲のすべての音符 (7)、M はそのうち手で直した音符 (HandPitch、Muted、ModulationOnly、Curve の 4)
    assert_eq!((counts.notes, counts.hand_edited), (7, 4));

    // 強い (補正率 1.0)。 手で直した音符にも補正の値が書かれる (基準 6030 → 6000、6050 → 6100、6060 → 6100、6020 → 6000)
    fixture.press_step("強い");
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.autos(0),
        vec![
            (1, Some(6000.0)),
            (2, Some(6000.0)),
            (3, Some(6100.0)),
            (4, Some(6100.0))
        ]
    );
    assert_eq!(
        fixture.autos(1),
        vec![(1, Some(6000.0)), (2, Some(6000.0)), (3, Some(6100.0))]
    );
    let expected = "音の高さ 7 個を補正しました";
    assert_eq!(fixture.step_sentences(), applied_rows(expected));
    assert_eq!(
        fixture.app().correction_result_text().as_deref(),
        Some(applied_rows(expected).join("\n").as_str())
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
    assert_eq!(fixture.history(), history + 1);

    // 弱い (補正率 0.5) に変えて押すと、置き換わる。 かけ直しでは、前の補正の後に手を入れた音符はないので、M は 4 のまま
    fixture.press_step("弱い");
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.autos(0),
        vec![
            (1, Some(6020.0)),
            (2, Some(6015.0)),
            (3, Some(6075.0)),
            (4, Some(6080.0))
        ]
    );
    assert_eq!(
        fixture.autos(1),
        vec![(1, Some(6020.0)), (2, Some(6010.0)), (3, Some(6085.0))]
    );
    assert_eq!(fixture.step_sentences(), applied_rows(expected));
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn gc5_apply_has_no_second_sentence_without_hand_edited_notes() {
    // 境界の印だけの音符は手で直した音符でなく、補正した数 (N) にだけ入る。 M は 0 なのでホバーはない
    let mut fixture = Fixture::correction_fixture(
        "gc5-none",
        &[plain(&[
            Kind::Plain,
            Kind::BoundariesOnly,
            Kind::BoundariesOnly,
        ])],
    );
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 3 個を補正しました")
    );
    assert_eq!(fixture.app().correction_result_hint().as_deref(), None);

    // 揺れの倍率だけを直した音符は手で直した音符 (M に入る)。 手で直した音符が 1 つ: ホバーは `1 個`
    let mut fixture =
        Fixture::correction_fixture("gc5-one", &[plain(&[Kind::Plain, Kind::ModulationOnly])]);
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 2 個を補正しました")
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );

    // 手で音高を直した音符だけでも、N は 1、M は 1
    let mut fixture =
        Fixture::correction_fixture("gc5-pitch", &[plain(&[Kind::Plain, Kind::HandPitch])]);
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 2 個を補正しました")
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );
}

#[test]
fn gc5_apply_is_disabled_without_notes() {
    // 歌ってみたボーカルがない
    let fixture = Fixture::new("gc5-novocal");
    assert!(!fixture.step_button_enabled(APPLY));

    // 解析結果を持たない
    let fixture = Fixture::vocal_fixture_without_analysis("gc5-noanalysis");
    assert!(!fixture.step_button_enabled(APPLY));

    // 解析結果はあるが音符が 0 個
    let fixture = Fixture::correction_fixture("gc5-zero", &[plain(&[])]);
    assert_eq!(fixture.counts().notes, 0);
    assert!(!fixture.step_button_enabled(APPLY));

    // 音符が 1 個: 有効
    let fixture = Fixture::correction_fixture("gc5-one-note", &[plain(&[Kind::Plain])]);
    assert!(fixture.step_button_enabled(APPLY));

    // 手で直した音符が 1 個だけでも有効 (手で直していない音符は 0 個)
    let fixture = Fixture::correction_fixture("gc5-hand-only", &[plain(&[Kind::HandPitch])]);
    assert_eq!(fixture.counts().notes - fixture.counts().hand_edited, 0);
    assert!(fixture.step_button_enabled(APPLY));
}

// ---- GC6: 補正を取り消す ----

#[test]
fn gc6_clear_enabled_conditions_and_text() {
    // (名前, トラックの音符, 消せる補正の値の数, 記録を置くか, 有効か)
    #[allow(clippy::type_complexity)]
    let cases: Vec<(&str, Vec<Spec>, usize, bool, bool)> = vec![
        (
            "消せる値 0 個・記録なし",
            plain(&[Kind::Plain]),
            0,
            false,
            false,
        ),
        ("消せる値 1 個", with_auto(&[Kind::Plain]), 1, false, true),
        (
            "手で音高を直した音符だけが値を持つ",
            with_auto(&[Kind::HandPitch]),
            1,
            false,
            true,
        ),
        (
            "無音の音符だけが値を持つ",
            with_auto(&[Kind::Muted]),
            1,
            false,
            true,
        ),
        (
            "描いたカーブの音符だけが値を持つ",
            with_auto(&[Kind::Curve]),
            1,
            false,
            true,
        ),
        (
            "値は 0 個で記録がある",
            plain(&[Kind::Muted]),
            0,
            true,
            true,
        ),
    ];
    for (name, specs, clearable, with_record, expected) in cases {
        let mut fixture = Fixture::correction_fixture("gc6-cond", &[specs]);
        if with_record {
            let applied = fixture.session_mut().apply(Command::ApplyPitchCorrection {
                pitch: PitchStrength::Amount(1.0),
                timings: Vec::new(),
            });
            assert!(applied, "{name}: 補正の記録を置く");
            // 補正はすべての音符に値を書くので、音符の補正を消して、値が 0 個で記録だけが残る状態にする
            let track = fixture.track_id(0);
            let cleared = fixture
                .session_mut()
                .apply(Command::ClearPitchCorrectionOfNotes {
                    track,
                    notes: [NoteId(1)].into_iter().collect(),
                    quantizes: Vec::new(),
                });
            assert!(cleared, "{name}: 音符の補正の値を消す");
            fixture.harness.run();
        }
        assert_eq!(
            fixture.counts().clearable,
            clearable,
            "{name}: 消せる値の数"
        );
        assert_eq!(
            fixture.session().document().auto_pitch().is_some(),
            with_record,
            "{name}: 記録の有無"
        );
        assert_eq!(fixture.step_button_enabled(CLEAR), expected, "{name}");
    }
}

#[test]
fn gc6_clear_removes_values_and_shows_the_count() {
    let mut fixture = two_track_fixture("gc6-press");
    fixture.press_step(APPLY);
    let history = fixture.history();
    assert!(fixture.step_button_enabled(CLEAR));
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        vec!["7 個の補正を取り消しました".to_string()]
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.autos(0),
        vec![(1, None), (2, None), (3, None), (4, None)]
    );
    assert_eq!(
        fixture.autos(1),
        vec![(1, None), (2, None), (3, None)],
        "描いたカーブの音符の値も消える"
    );
    assert_eq!(fixture.session().document().auto_pitch(), None);
    // 取り消した後は、消せる値も記録もないため無効
    assert!(!fixture.step_button_enabled(CLEAR));
}

#[test]
fn gc6_clear_counts_only_the_notes_that_keep_their_pitch_as_kept() {
    // 補正の値を持つ 3 つの音符。 手で音高を直した音符 (`center.manual`) は取り消しの後も手で直した音高のままなので M に入る。
    // 手で直していない音符と、補正の後に手を入れた音符 (無音。 印も `center.manual` もない) は補正後の高さから解析値に戻るので、
    // M に入らない。 取り消しの前の版で数えるので、N は 3、M は 1
    let mut fixture = Fixture::correction_fixture(
        "gc6-hand-values",
        &[vec![
            (Kind::Plain, true),
            (Kind::HandPitch, true),
            (Kind::Muted, true),
        ]],
    );
    assert_eq!(fixture.counts().clearable, 3);
    assert_eq!(fixture.counts().clearable_kept, 1);
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        vec!["3 個の補正を取り消しました".to_string()]
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );
    assert_eq!(
        fixture.autos(0),
        vec![(1, None), (2, None), (3, None)],
        "手で音高を直した音符と無音の音符の値も消える"
    );
}

#[test]
fn gc6_clear_with_only_a_record_removes_it_and_says_zero() {
    // 補正の記録だけを持ち、補正の値を持つ音符が 0 個の状態 (補正した後に、全音符の補正の値を音符ごとの取り消しで消す)
    let mut fixture = Fixture::correction_fixture("gc6-record", &[plain(&[Kind::Muted])]);
    assert!(fixture.session_mut().apply(Command::ApplyPitchCorrection {
        pitch: PitchStrength::Amount(1.0),
        timings: Vec::new()
    }));
    let track = fixture.track_id(0);
    assert!(
        fixture
            .session_mut()
            .apply(Command::ClearPitchCorrectionOfNotes {
                track,
                notes: [NoteId(1)].into_iter().collect(),
                quantizes: Vec::new()
            })
    );
    fixture.harness.run();
    assert_eq!(fixture.counts().clearable, 0);
    assert!(fixture.session().document().auto_pitch().is_some());
    let history = fixture.history();
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        vec!["0 個の補正を取り消しました".to_string()]
    );
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.session().document().auto_pitch(), None);
}

#[test]
fn gc6_clear_after_zero_percent_selected_notes_counts_two() {
    let mut fixture = Fixture::correction_fixture(
        "gc6-zero",
        &[plain(&[Kind::Plain, Kind::Plain, Kind::Plain])],
    );
    // 「詳細」で 2 つの音符を選び、補正率を 0% にして押す (画面の経路)
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2]);
    fixture.set_percent(0.0);
    assert_eq!(fixture.app().correction_percent(), 0);
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(
        fixture.autos(0),
        vec![(1, Some(6040.0)), (2, Some(6040.0)), (3, None)],
        "補正率 0% でも補正の値を書く"
    );
    fixture.show_guide();
    assert!(fixture.step_button_enabled(CLEAR));
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        vec!["2 個の補正を取り消しました".to_string()]
    );
}

// ---- GC7: 知らせ ----

#[test]
fn gc7_notices_appear_and_disappear() {
    let mut fixture = Fixture::correction_fixture("gc7", &[plain(&[Kind::Plain, Kind::HandPitch])]);
    let row = applied_rows("音の高さ 2 個を補正しました");
    let cleared = "2 個の補正を取り消しました".to_string();

    // 記録がなければ、キーを変えても出ない
    fixture.set_key(d_major());
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());

    // 補正すると、結果の行だけ。 キーを変えると、キーの知らせが結果の行の下に出る
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), row.clone());
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );
    fixture.set_key(c_major());
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );

    // キーを元に戻すと消える (結果の行は残る)
    fixture.set_key(d_major());
    assert_eq!(fixture.step_sentences(), row.clone());

    // 補正する で消える
    fixture.set_key(c_major());
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), row.clone());

    // 補正を取り消す で消える
    fixture.set_key(d_major());
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    fixture.press_step(CLEAR);
    assert_eq!(fixture.step_sentences(), vec![cleared]);
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );

    // キーの変更の Undo で消える (Undo は結果の行も消す)
    fixture.press_step(APPLY);
    fixture.set_key(c_major());
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    fixture.press("元に戻す");
    assert_eq!(fixture.session().document().key(), d_major());
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
}

#[test]
fn gc7_reanalyzing_shows_the_notice_until_applied_cleared_or_undone() {
    let mut fixture = Fixture::with_estimator("gc7-reanalyze", Arc::new(Pyin::new()));
    let path = fixture.tmp.write("voice.wav", &two_note_wav());
    fixture.load(&path);
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(
        fixture.counts().notes - fixture.counts().hand_edited,
        2,
        "2 つの音符に分けた"
    );

    // 補正してから解析し直すと、補正の値が消えて、知らせが出る。 結果の行は残る
    fixture.press_step(APPLY);
    let row = fixture.step_sentences();
    assert_eq!(row, applied_rows("音の高さ 2 個を補正しました"));
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[REANALYZED_NOTICE])
    );

    // 補正する で消える
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), row);

    // 補正を取り消す で消える
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.step_sentences().len(), 3);
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        // 再解析で補正の値は消えているため、取り消した数は 0 (記録があるので、ボタンは有効)
        vec!["0 個の補正を取り消しました".to_string()]
    );

    // 再解析の Undo で消える
    fixture.press_step(APPLY);
    fixture.choose_notes();
    fixture.wait_jobs();
    assert_eq!(fixture.step_sentences().len(), 3);
    fixture.press("元に戻す");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
}

#[test]
fn gc7_all_three_sentences_are_listed_in_order() {
    let mut fixture = Fixture::correction_fixture("gc7-order", &[plain(&[Kind::Plain])]);
    fixture.press_step(APPLY);
    // 記録を {キーなし, 解析し直した} にし、キーを変える
    fixture.set_record(Some(AutoPitchRecord {
        tracks: [(
            TrackId(1),
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
        reanalyzed: true,
    }));
    assert_eq!(
        fixture.step_sentences(),
        followed_by(
            &applied_rows("音の高さ 1 個を補正しました"),
            &[REANALYZED_NOTICE]
        )
    );
    fixture.set_key(d_major());
    assert_eq!(
        fixture.step_sentences(),
        followed_by(
            &applied_rows("音の高さ 1 個を補正しました"),
            &[KEY_CHANGED_NOTICE, REANALYZED_NOTICE]
        )
    );
    // 上から順 (y の昇順)
    let tops: Vec<f32> = [
        "音の高さ 1 個を補正しました",
        NO_TEMPO_ROW,
        KEY_CHANGED_NOTICE,
        REANALYZED_NOTICE,
    ]
    .iter()
    .map(|text| must_part(fixture.guide_part(Role::Label, text)).0.top())
    .collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
}

// ---- f129: トラックごとのキーの知らせ ----

#[test]
fn f129_the_key_notice_follows_the_track_key_and_the_recorded_tracks() {
    let mut fixture = Fixture::correction_fixture(
        "f129-notice",
        &[plain(&[Kind::Plain]), plain(&[Kind::Plain])],
    );
    let row = applied_rows("音の高さ 2 個を補正しました");
    let cleared = "2 個の補正を取り消しました".to_string();
    let key_notice = KEY_CHANGED_NOTICE.to_string();
    let own_d = TrackKey::Own(KeyChoice::from(d_major()));

    // 補正の後にトラックのキーを変えると、知らせが出る。 補正の値は変わらない
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), row.clone());
    let autos = [fixture.autos(0), fixture.autos(1)];
    fixture.set_track_key(0, own_d);
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    assert_eq!([fixture.autos(0), fixture.autos(1)], autos);

    // 元のキーに戻すと消える
    fixture.set_track_key(0, TrackKey::SameAsSong);
    assert_eq!(fixture.step_sentences(), row.clone());

    // 補正する で消える
    fixture.set_track_key(0, own_d);
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), row.clone());

    // 補正を取り消す で消える
    fixture.set_track_key(0, TrackKey::SameAsSong);
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    fixture.press_step(CLEAR);
    assert_eq!(fixture.step_sentences(), vec![cleared]);

    // 記録のあるトラックを削除すると消え、Undo で戻る (Undo は結果の行を消す)
    fixture.press_step(APPLY);
    fixture.set_track_key(0, own_d);
    assert_eq!(
        fixture.step_sentences(),
        followed_by(&row, &[KEY_CHANGED_NOTICE])
    );
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
    fixture.harness.run();
    assert_eq!(fixture.step_sentences(), row);
    fixture.press("元に戻す");
    assert_eq!(fixture.step_sentences(), vec![key_notice]);
}

// ---- GC8: 結果の行の寿命と折り返し ----

#[test]
fn gc8_result_row_lifetime() {
    let mut fixture = Fixture::correction_fixture("gc8", &[plain(&[Kind::Plain, Kind::Plain])]);
    let track = fixture.track_id(0);
    let row = applied_rows("音の高さ 2 個を補正しました");
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences(), row.clone());

    // 履歴が動かなかった Redo (Redo の列は空) では消えない
    let history = fixture.history();
    fixture.harness.key_press_modifiers(CTRL_SHIFT, Key::Z);
    fixture.harness.run();
    assert_eq!(fixture.history(), history, "Redo の列は空");
    assert_eq!(fixture.step_sentences(), row.clone());

    // 選んだ音符への操作 (無音にする) の後も残る
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    let history = fixture.history();
    fixture.edit_menu("音符を無音化");
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.step_sentences(), row.clone());
    // 手の編集 (音量) の後も残る
    fixture.set_volume(-3.0);
    assert_eq!(fixture.step_sentences(), row.clone());

    // Undo で消える。 補正の値は残る
    fixture.press("元に戻す");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    assert_eq!(fixture.autos(0).len(), 2);
    assert!(fixture.autos(0).iter().all(|(_, auto)| auto.is_some()));

    // もう一度押す。 無音にした音符 1 つは、前の補正の後に手を入れた音符なので、直前の高さが `center.manual` に固定され、
    // ドキュメントが変わる (履歴が 1 つ増え、Redo の列は消える)。 N は 2、M は 1 で、行は出る。 Undo で消える
    let history = fixture.history();
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 2 個を補正しました")
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 1 個の高さは、そのままです")
    );
    fixture.press("元に戻す");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
}

#[test]
fn gc8_a_redo_that_moves_the_history_clears_the_result_row() {
    let mut fixture =
        Fixture::correction_fixture("gc8-redo", &[plain(&[Kind::Plain, Kind::Plain])]);
    let track = fixture.track_id(0);
    fixture.press_step(APPLY);
    // 音符 1 を無音にして Undo する。 補正の後の版に戻り、Redo の列に無音化が残る (Undo で行は消える)
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    fixture.edit_menu("音符を無音化");
    fixture.press("元に戻す");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    // もう一度押す。 手で直した音符がなく、同じ値なのでドキュメントは変わらず、Redo の列は残る。 行は出る
    let history = fixture.history();
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history, "ドキュメントは変わらない");
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 2 個を補正しました")
    );
    // 履歴が実際に動く Redo で、行が消える
    fixture.press("やり直す");
    assert_eq!(fixture.history(), history + 1, "Redo で履歴が動いた");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
}

#[test]
fn gc8_result_row_is_cleared_by_open() {
    let mut fixture = Fixture::correction_fixture("gc8-open", &[plain(&[Kind::Plain])]);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences().len(), 2);
    let song = fixture.save_as("song");
    assert_eq!(fixture.step_sentences().len(), 2, "保存では消えない");

    fixture.open_dir(&song);
    assert_eq!(fixture.track_count(), 1, "開けた");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    assert_eq!(fixture.app().correction_result_text(), None);
}

#[test]
fn gc8_result_row_is_cleared_by_new() {
    let mut fixture = Fixture::correction_fixture("gc8-new", &[plain(&[Kind::Plain])]);
    fixture.press_step(APPLY);
    assert_eq!(fixture.step_sentences().len(), 2);
    fixture.save_as("song");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0, "新規プロジェクトになった");
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    assert_eq!(fixture.app().correction_result_text(), None);
}

#[test]
fn gc8_result_row_and_notices_wrap_in_the_narrowest_side_pane() {
    let mut fixture =
        Fixture::correction_fixture("gc8-wrap", &[plain(&[Kind::Plain, Kind::HandPitch])]);
    fixture.press_step(APPLY);
    fixture.set_record(Some(AutoPitchRecord {
        tracks: [(
            TrackId(1),
            TrackCorrection {
                key: None,
                timing: None,
            },
        )]
        .into(),
        reanalyzed: true,
    }));
    fixture.set_key(d_major());
    fixture.narrow_side_pane();
    // ガイドの部品が 32 px になり (#417)、最小の幅で折り返す分、①-4 の題まで見える高さにする
    fixture.raise_window(100.0);
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let sentences = [
        "音の高さ 2 個を補正しました",
        NO_TEMPO_ROW,
        KEY_CHANGED_NOTICE,
        REANALYZED_NOTICE,
    ];
    assert_eq!(
        fixture.step_sentences(),
        sentences.map(String::from).to_vec(),
        "読み上げの文言は全文"
    );
    let painted: Vec<_> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        })
        .collect();
    for sentence in sentences {
        let found: Vec<_> = painted
            .iter()
            .filter(|text| text.galley.text() == sentence)
            .collect();
        assert_eq!(found.len(), 1, "「{sentence}」を描いた文字が 1 つ");
        let galley = &found[0].galley;
        assert!(!galley.elided, "「{sentence}」は省略しない");
        let drawn: String = galley.rows.iter().map(|row| row.text()).collect();
        assert!(
            !drawn.contains('…'),
            "「{sentence}」の描いた文字に省略記号がない"
        );
        assert!(
            drawn.contains(sentence),
            "「{sentence}」の全文を描く: {drawn}"
        );
        // 短い結果の文と知らせは、書体によっては 1 行に入る (長い結果の折り返しは f203 の画面のテストが確かめる)
        if sentence == NO_TEMPO_ROW {
            assert!(galley.rows.len() >= 2, "最小の幅では折り返す: {sentence}");
        }
        assert!(
            found[0].visual_bounding_rect().right() <= side.right() + 1e-3,
            "「{sentence}」は右ペインの内側"
        );
    }
}

// ---- GC11: 強さと補正率は差し替えで変わらず、保存されず、起動し直すと戻る ----

/// 強さ (`弱い`) と補正率 (30%) の値が書かれる形跡の語。 大文字と小文字は区別しない。
const PERSISTED_NEEDLES: [&str; 4] = ["weak", "弱い", "strength", "percent"];

impl Fixture {
    /// 保存したプロジェクト `saved` のどのファイルにも、アプリの設定のフォルダのどのファイルにも、`eframe::App::save` の
    /// 書き込みにも、強さと補正率の値が書かれていないことを確かめる。
    pub(super) fn assert_correction_values_not_persisted(&mut self, saved: &Path) {
        self.assert_words_not_persisted(saved, &PERSISTED_NEEDLES);
    }

    /// `assert_correction_values_not_persisted` と同じ場所のどれにも、`needles` の語が書かれていないことを確かめる。
    pub(super) fn assert_words_not_persisted(&mut self, saved: &Path, needles: &[&str]) {
        let project_files = files_under(saved);
        assert!(
            project_files.iter().any(|(name, _)| name == "project.json"),
            "保存で project.json が書かれている: {:?}",
            project_files
                .iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
        );
        let settings_files = files_under(&self.tmp.path().join("settings"));
        for (name, bytes) in project_files.iter().chain(&settings_files) {
            for needle in needles {
                assert!(
                    !contains_ignore_case(bytes, needle),
                    "{name} に {needle} がない"
                );
            }
        }
        // eframe の永続化の保存先にも書かれない
        let mut storage = RecordingStorage::default();
        eframe::App::save(self.harness.state_mut(), &mut storage);
        for (key, value) in &storage.writes {
            for needle in needles {
                assert!(
                    !contains_ignore_case(key.as_bytes(), needle)
                        && !contains_ignore_case(value.as_bytes(), needle),
                    "永続化の保存先に書いたキー {key} と値に {needle} がない"
                );
            }
        }
    }

    /// 同じ設定のフォルダで、新しいアプリを起動し直す。
    pub(super) fn restart_with_same_settings(&self, label: &str) -> Fixture {
        let settings_dir = self.tmp.path().join("settings");
        Fixture::with_config(label, move |config, _| {
            config.settings_dir = settings_dir;
        })
    }
}

#[test]
fn gc11_strength_survives_new_and_open_but_not_restart() {
    let mut fixture = Fixture::correction_fixture("gc11", &[plain(&[Kind::Plain])]);
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Normal
    );
    assert_eq!(fixture.app().correction_percent(), 50);
    fixture.press_step("弱い");
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Weak
    );
    assert_eq!(
        fixture.app().correction_percent(),
        50,
        "強さを変えても補正率は変わらない"
    );
    fixture.show_detail();
    fixture.set_percent(30.0);
    fixture.show_guide();

    let song = fixture.save_as("song");
    fixture.assert_correction_values_not_persisted(&song);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Weak
    );
    assert_eq!(
        fixture.strength_toggles(),
        vec![
            Some(Toggled::False),
            Some(Toggled::True),
            Some(Toggled::False),
            Some(Toggled::False)
        ]
    );
    fixture.open_dir(&song);
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Weak
    );

    // 同じ設定のフォルダで起動し直すと、強さは `ふつう`、補正率は 50
    let restarted = fixture.restart_with_same_settings("gc11-restart");
    assert_eq!(
        restarted.app().correction_strength(),
        CorrectionStrength::Normal
    );
    assert_eq!(restarted.app().correction_percent(), 50);
}

// ---- Review Focus 1〜3 ----

#[test]
fn same_strength_twice_keeps_history_and_shows_the_row() {
    let mut fixture = two_track_fixture("rf1");
    let history = fixture.history();
    fixture.press_step(APPLY);
    let first = applied_rows("音の高さ 7 個を補正しました");
    assert_eq!(fixture.step_sentences(), first.clone());
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
    assert_eq!(fixture.history(), history + 1);

    // 同じ強さでもう一度: 履歴は増えず、同じ文が出る
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.step_sentences(), first);

    // 押す前の結果の行が別の文なら、新しい文に替わる。 印のある無音の音符 (トラック 0 の音符 3) の無音を解除すると、手で直した
    // 音符でなくなって印が外れ (有効な中心音高は補正後の高さに切り替わる)、表の 1 行目の音符になる。 同じ強さで押すと、
    // 同じ値が書かれるのでドキュメントは変わらず (履歴は増えない)、ホバーの M だけが 4 から 3 に変わる
    let track = fixture.track_id(0);
    assert!(fixture.session_mut().apply(Command::SetNotesMuted {
        track,
        notes: vec![NoteId(3)],
        muted: false,
    }));
    fixture.harness.run();
    assert!(!fixture.correction_note(0, 3).pitch_correction_held);
    let history = fixture.history();
    fixture.press_step(APPLY);
    assert_eq!(fixture.history(), history, "ドキュメントは変わらない");
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 7 個を補正しました")
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 3 個の高さは、そのままです")
    );
}

#[test]
fn closing_disables_correction_buttons() {
    let mut fixture = two_track_fixture("rf2");
    assert!(fixture.step_button_enabled(APPLY));
    fixture.press_step(APPLY);
    assert!(fixture.step_button_enabled(CLEAR));
    // 未保存の変更がなければ、閉じる要求はそのまま通り、閉じる処理の最中になる
    fixture.save_as("song");
    let history = fixture.history();
    let row = fixture.app().correction_result_text();
    assert!(row.is_some());

    fixture.push_close();
    fixture.harness.step();
    assert!(!fixture.step_button_enabled(APPLY), "閉じる途中は無効");
    assert!(!fixture.step_button_enabled(CLEAR), "閉じる途中は無効");
    let (clear, _) = must_part(fixture.step_part(Role::Button, CLEAR));
    fixture.click_at(clear.center());
    let (apply, _) = must_part(fixture.step_part(Role::Button, APPLY));
    fixture.click_at(apply.center());
    assert_eq!(
        fixture.history(),
        history,
        "押してもドキュメントは変わらない"
    );
    assert_eq!(fixture.app().correction_result_text(), row);
}

#[test]
fn undo_of_another_edit_clears_the_result_row() {
    let mut fixture = Fixture::correction_fixture("rf3", &[plain(&[Kind::Plain, Kind::Plain])]);
    let track = fixture.track_id(0);
    fixture.press_step(APPLY);
    let autos = fixture.autos(0);
    assert!(fixture.app().correction_result_text().is_some());

    // 別の編集 (音符を無音にする) をして Undo する
    fixture.set_note_selection(|notes| notes.select_only(track, NoteId(1)));
    fixture.edit_menu("音符を無音化");
    assert!(
        fixture.app().correction_result_text().is_some(),
        "別の編集では消えない"
    );
    fixture.press("元に戻す");
    assert_eq!(fixture.app().correction_result_text(), None);
    assert_eq!(fixture.step_sentences(), Vec::<String>::new());
    assert_eq!(fixture.autos(0), autos, "補正の値は残る");
}

#[test]
fn run_correction_does_nothing_during_a_transaction() {
    let mut fixture = Fixture::correction_fixture("rf4", &[plain(&[Kind::Plain, Kind::Plain])]);

    // 補正がないとき: 全体を補正しても、ドキュメントも結果の行も変わらない
    let before = Arc::clone(fixture.session().document());
    let history = fixture.history();
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .harness
        .state_mut()
        .run_correction(CorrectionRequest::Apply);
    assert!(fixture.session().in_transaction(), "トランザクションは続く");
    assert!(
        **fixture.session().document() == *before,
        "最中の補正でドキュメントは変わらない"
    );
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.app().correction_result_text(), None);
    fixture.session_mut().discard_transaction();

    // 補正があるとき: 取り消しも、ドキュメントも結果の行も変わらない
    fixture.press_step(APPLY);
    let applied = Arc::clone(fixture.session().document());
    let history = fixture.history();
    let row = fixture.app().correction_result_text();
    assert!(row.is_some());
    assert!(fixture.session_mut().begin_transaction());
    fixture
        .harness
        .state_mut()
        .run_correction(CorrectionRequest::Clear);
    assert!(
        **fixture.session().document() == *applied,
        "最中の取り消しでドキュメントは変わらない"
    );
    assert_eq!(fixture.history(), history);
    assert_eq!(fixture.app().correction_result_text(), row);
    fixture.session_mut().discard_transaction();
}

// ---- GC9・GC11: 「詳細」の `自動補正` の欄 ----

const SECTION: &str = "自動補正";
const RATE_LABEL: &str = "補正率";
const APPLY_SELECTED: &str = "選択を補正";
pub(super) const CLEAR_SELECTED: &str = "選択の補正を消す";

impl Fixture {
    /// 右ペインの中の、役割が `role` で文言が `label` のノード。
    pub(super) fn side_node(&self, role: Role, label: &str) -> Option<egui_kittest::Node<'_>> {
        let side = self.app().layout().side_pane?;
        self.harness
            .root()
            .children_recursive()
            .filter(|node| {
                node.accesskit_node().bounding_box().is_some()
                    && side.contains(node.rect().center())
            })
            .find(|node| {
                node.accesskit_node().role() == role && node_text(node).as_deref() == Some(label)
            })
    }

    /// 右ペインの中の、役割が `role` で文言が `label` のノードの (位置、無効か)。
    pub(super) fn side_part(&self, role: Role, label: &str) -> Option<(egui::Rect, bool)> {
        self.side_node(role, label)
            .map(|node| (node.rect(), node.accesskit_node().is_disabled()))
    }

    /// 「詳細」の `label` のボタンが有効か。 ボタンがなければ失敗する。
    pub(super) fn detail_button_enabled(&self, label: &str) -> bool {
        !must_part(self.side_part(Role::Button, label)).1
    }

    /// 「詳細」の `label` のボタンを押す。
    pub(super) fn press_detail(&mut self, label: &str) {
        let (rect, _) = must_part(self.side_part(Role::Button, label));
        self.click_at(rect.center());
        self.harness.run_steps(3);
    }

    /// 補正率のスライダーを、読み上げの経路で `percent` にする。
    pub(super) fn set_percent(&mut self, percent: f64) {
        let node = self.side_node(Role::Slider, RATE_LABEL);
        assert!(node.is_some(), "補正率のスライダーがある");
        if let Some(node) = node {
            node.set_value_accesskit(percent);
        }
        self.harness.run();
    }

    /// 補正率のスライダーにフォーカスして、キー `key` を `times` 回押す。
    pub(super) fn press_key_on_rate_slider(&mut self, key: Key, times: usize) {
        let node = self.side_node(Role::Slider, RATE_LABEL);
        assert!(node.is_some(), "補正率のスライダーがある");
        if let Some(node) = node {
            node.focus();
        }
        self.harness.run();
        for _ in 0..times {
            self.harness.key_press(key);
            self.harness.run();
        }
    }

    /// 補正率のスライダーの読み上げの値。
    pub(super) fn rate_slider_value(&self) -> Option<f64> {
        self.side_node(Role::Slider, RATE_LABEL)
            .and_then(|node| node.accesskit_node().numeric_value())
    }

    /// 表示対象のトラック `index` の `ids` の音符を選ぶ (起点は先頭)。
    pub(super) fn select_notes_of(&mut self, index: usize, ids: &[u64]) {
        let track = self.track_id(index);
        let notes: Vec<NoteId> = ids.iter().copied().map(NoteId).collect();
        let anchor = notes.first().copied();
        self.set_note_selection(|selection| {
            selection.clear();
            if let Some(anchor) = anchor {
                selection.select_notes(track, notes, anchor);
            }
        });
    }
}

/// 補正の値の期待値 (`expected`) と実際の値が、1e-9 以内で一致するか。
#[track_caller]
fn assert_autos_close(
    actual: Vec<(u64, Option<f64>)>,
    expected: &[(u64, Option<f64>)],
    what: &str,
) {
    assert_eq!(actual.len(), expected.len(), "{what}: 音符の数");
    for ((id, actual), (expected_id, expected)) in actual.iter().zip(expected) {
        assert_eq!(id, expected_id, "{what}: 識別子");
        match (actual, expected) {
            (Some(actual), Some(expected)) => assert!(
                (actual - expected).abs() < 1e-9,
                "{what}: 音符 {id} は {expected} のはず ({actual})"
            ),
            _ => assert_eq!(actual, expected, "{what}: 音符 {id}"),
        }
    }
}

#[test]
fn gc9_section_layout_and_slider_range() {
    let mut fixture = Fixture::correction_fixture("gc9-layout", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    let history = fixture.history();
    let side = must(fixture.app().layout().side_pane, "side_pane");
    // 起動時の値は 50%
    assert_eq!(fixture.app().correction_percent(), 50);
    assert_eq!(fixture.rate_slider_value(), Some(50.0));
    // `50%` はタイミングの強さの行にもあるので、80% にして補正率の行の値の文字を確かめる
    fixture.set_percent(80.0);

    // 「音符」の欄の下に、見出し → 補正率の行 (文字・スライダー・値) → 2 つのボタンの行が上から順に並ぶ
    let note_heading = must_part(fixture.side_part(Role::Label, "音符")).0;
    let draw_curve = must_part(fixture.side_part(Role::CheckBox, "カーブを描く")).0;
    let heading = must_part(fixture.side_part(Role::Label, SECTION)).0;
    let rate_text = must_part(fixture.side_part(Role::Label, RATE_LABEL)).0;
    let slider = must_part(fixture.side_part(Role::Slider, RATE_LABEL)).0;
    let value = must_part(fixture.side_part(Role::Label, "80%")).0;
    let apply = must_part(fixture.side_part(Role::Button, APPLY_SELECTED)).0;
    let clear = must_part(fixture.side_part(Role::Button, CLEAR_SELECTED)).0;
    assert!(note_heading.bottom() <= draw_curve.top());
    assert!(draw_curve.bottom() <= heading.top(), "「音符」の欄の下");
    assert!(heading.bottom() <= rate_text.top());
    for part in [slider, value] {
        assert!(
            (part.center().y - rate_text.center().y).abs() <= 6.0,
            "同じ行"
        );
    }
    assert!(rate_text.right() <= slider.left() && slider.right() <= value.left());
    assert!(rate_text.bottom() <= apply.top());
    assert!(
        (apply.top() - clear.top()).abs() <= 0.5 && apply.right() <= clear.left(),
        "ボタンは左から 1 行に並ぶ: {apply:?} {clear:?}"
    );
    assert!(
        clear.bottom() <= side.bottom() - 8.0,
        "欄の余白 8 px を含めて、右ペインの下端に収まる"
    );

    // 右ペインを最小の幅にしても、行の右端とボタンの右端は内側。 ボタンは 1 行に入らないので、上下に置く
    fixture.narrow_side_pane();
    let side = must(fixture.app().layout().side_pane, "side_pane");
    let apply = must_part(fixture.side_part(Role::Button, APPLY_SELECTED)).0;
    let clear = must_part(fixture.side_part(Role::Button, CLEAR_SELECTED)).0;
    assert!(apply.bottom() <= clear.top(), "ボタンは上から下に 1 つずつ");
    for (role, label) in [
        (Role::Label, "80%"),
        (Role::Slider, RATE_LABEL),
        (Role::Button, APPLY_SELECTED),
        (Role::Button, CLEAR_SELECTED),
    ] {
        let rect = must_part(fixture.side_part(role, label)).0;
        assert!(
            rect.right() <= side.right(),
            "「{label}」の右端は右ペインの内側: {rect:?} {side:?}"
        );
    }

    // 0% で左へ動かしても 0%
    fixture.set_percent(0.0);
    assert_eq!(fixture.app().correction_percent(), 0);
    fixture.press_key_on_rate_slider(Key::ArrowLeft, 1);
    assert_eq!(fixture.app().correction_percent(), 0);
    assert!(fixture.side_part(Role::Label, "0%").is_some());
    // 100% で右へ動かしても 100%
    fixture.set_percent(100.0);
    assert_eq!(fixture.app().correction_percent(), 100);
    fixture.press_key_on_rate_slider(Key::ArrowRight, 1);
    assert_eq!(fixture.app().correction_percent(), 100);
    assert!(fixture.side_part(Role::Label, "100%").is_some());
    // 1 回で 1% (80% → 81% → 80%)
    fixture.set_percent(80.0);
    fixture.press_key_on_rate_slider(Key::ArrowRight, 1);
    assert_eq!(fixture.app().correction_percent(), 81);
    assert!(fixture.side_part(Role::Label, "81%").is_some());
    fixture.press_key_on_rate_slider(Key::ArrowLeft, 1);
    assert_eq!(fixture.app().correction_percent(), 80);

    assert_eq!(
        fixture.history(),
        history,
        "スライダーを動かしても履歴は増えない"
    );
}

// ---- f189 R5・R6・R9: 補正率とタイミングの強さの行 ----

const TIMING_NAME: &str = "タイミングの強さ";

#[test]
fn r5_the_percent_rows_are_24_px_and_center_the_name_and_the_value() {
    let mut fixture = Fixture::correction_fixture("r5-rows", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    // 2 つの行の値の文字を区別できるように、補正率を起動時の 50% から変える
    fixture.set_percent(80.0);
    for (name, value) in [(RATE_LABEL, "80%"), (TIMING_NAME, "50%")] {
        let slider = must_part(fixture.side_part(Role::Slider, name)).0;
        assert!((slider.height() - 24.0).abs() < 0.05, "{name}: {slider:?}");
        for label in [name, value] {
            let rect = must_part(fixture.side_part(Role::Label, label)).0;
            assert!(
                (rect.center().y - slider.center().y).abs() <= 0.5,
                "「{label}」は {name} の行の縦の中央: {rect:?} {slider:?}"
            );
        }
    }
}

#[test]
fn r6_r9_the_percent_rows_move_by_one_with_arrows_and_are_framed_only_when_focused() {
    let mut fixture = Fixture::correction_fixture("r6-keys", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    for name in [RATE_LABEL, TIMING_NAME] {
        let rect = must_part(fixture.side_part(Role::Slider, name)).0;
        let framed = |fixture: &Fixture| {
            fixture.rect_shapes().iter().any(|shape| {
                crate::test_shapes::near(shape.rect, rect)
                    && shape.stroke == egui::Stroke::new(1.0, Color32::WHITE)
            })
        };
        assert!(!framed(&fixture), "{name}: フォーカスを得る前は枠がない");
        let node = fixture.side_node(Role::Slider, name);
        assert!(node.is_some(), "{name}");
        if let Some(node) = node {
            node.focus();
        }
        fixture.harness.run();
        assert!(framed(&fixture), "{name}: フォーカスがある間は枠がある");

        for (start, key, expected) in [
            (0.0, Key::ArrowLeft, 0),
            (0.0, Key::ArrowRight, 1),
            (100.0, Key::ArrowRight, 100),
            (100.0, Key::ArrowLeft, 99),
        ] {
            if let Some(node) = fixture.side_node(Role::Slider, name) {
                node.set_value_accesskit(start);
            }
            fixture.harness.run();
            fixture.harness.key_press(key);
            fixture.harness.run();
            let percent = if name == RATE_LABEL {
                fixture.app().correction_percent()
            } else {
                fixture.app().timing_percent()
            };
            let spoken = fixture
                .side_node(Role::Slider, name)
                .and_then(|node| node.accesskit_node().numeric_value());
            assert_eq!(
                (percent, spoken),
                (expected, Some(f64::from(expected))),
                "{name}: {start} で {key:?}"
            );
        }
    }
}

// ---- f207: 補正率とタイミングの強さの吸い付き ----

impl Fixture {
    /// 「詳細」の補正率とタイミングの強さを 30% にしてから、スライダー `name` の、つまみが動く範囲の中央 (50%) の
    /// 3 px 右をクリックする。 Alt なしは 50 になって同じ行に `50%` が出て、Alt を押すと 50 より大きい値のまま。
    /// どちらも履歴は増えない。 `percent` は `name` の値を読む。
    #[track_caller]
    pub(super) fn assert_a_click_near_the_middle_snaps_to_50(
        &mut self,
        name: &str,
        percent: fn(&Fixture) -> u8,
    ) {
        let history = self.history();
        for (mods, snapped) in [(NONE, true), (ALT, false)] {
            for slider_name in [RATE_LABEL, TIMING_NAME] {
                let node = self.side_node(Role::Slider, slider_name);
                assert!(node.is_some(), "{slider_name}");
                if let Some(node) = node {
                    node.set_value_accesskit(30.0);
                }
                self.harness.run();
            }
            let slider = must_part(self.side_part(Role::Slider, name)).0;
            self.hold(mods);
            self.click_with(slider.center() + vec2(3.0, 0.0), mods);
            self.hold(NONE);
            self.harness.run();
            if snapped {
                assert_eq!(percent(self), 50, "{name}");
                let shown = must_part(self.side_part(Role::Label, "50%")).0;
                assert!(
                    (shown.center().y - slider.center().y).abs() <= 0.5,
                    "{name} の行の `50%`: {shown:?} {slider:?}"
                );
            } else {
                assert!(percent(self) > 50, "{name}: Alt、{}", percent(self));
            }
        }
        assert_eq!(self.history(), history, "{name}: 履歴は増えない");
    }
}

#[test]
fn s1_a_click_near_the_middle_of_the_correction_rate_gives_50() {
    let mut fixture = Fixture::correction_fixture("s1-rate", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    fixture.assert_a_click_near_the_middle_snaps_to_50(RATE_LABEL, |fixture| {
        fixture.app().correction_percent()
    });
}

// ---- f207: 補正率の既定値 (S8) ----

#[test]
fn s8_the_untouched_rate_corrects_the_selected_notes_at_50_percent() {
    let mut fixture = Fixture::correction_fixture("s8-selected", &[plain(&[Kind::Plain])]);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.press_detail(APPLY_SELECTED);
    // 起動時の 50% で、6040 は 6000 との差の半分だけ寄る
    assert_autos_close(
        fixture.autos(0),
        &[(1, Some(6020.0))],
        "選んだ音符の補正の後",
    );
}

#[test]
fn s8_the_guide_strength_still_starts_at_normal_80_percent() {
    let mut fixture = Fixture::correction_fixture("s8-guide", &[plain(&[Kind::Plain])]);
    assert_eq!(
        fixture.strength_toggles(),
        vec![
            Some(Toggled::False),
            Some(Toggled::False),
            Some(Toggled::True),
            Some(Toggled::False)
        ]
    );
    fixture.press_step(APPLY);
    // ふつう (80%) のまま。 6040 は 6000 との差の 8 割だけ寄る
    assert_autos_close(fixture.autos(0), &[(1, Some(6008.0))], "全体の補正の後");
}

#[test]
fn gc9_selected_notes_get_their_own_amount_then_the_global_apply_replaces_it() {
    let mut fixture = Fixture::correction_fixture("gc9-own", &[plain(&[Kind::Plain; 4])]);
    // ふつう (0.8) で全体を補正する。 基準 6040 セントの音符は、6000 との差の 8 割だけ寄る
    fixture.press_step(APPLY);
    let all_normal: Vec<(u64, Option<f64>)> = (1..=4).map(|id| (id, Some(6008.0))).collect();
    assert_autos_close(fixture.autos(0), &all_normal, "全体の補正の後");
    let row = fixture.app().correction_result_text();
    assert!(row.is_some());

    // 2 つの音符を選び、30% にして押す: その 2 つだけが 0.3 の値になる
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2]);
    fixture.set_percent(30.0);
    let history = fixture.history();
    fixture.press_detail(APPLY_SELECTED);
    assert_autos_close(
        fixture.autos(0),
        &[
            (1, Some(6028.0)),
            (2, Some(6028.0)),
            (3, Some(6008.0)),
            (4, Some(6008.0)),
        ],
        "選んだ 2 つの音符の補正の後",
    );
    assert_eq!(fixture.history(), history + 1);

    // 全体の補正を押すと、2 つも 0.8 の値になる
    fixture.show_guide();
    fixture.press_step(APPLY);
    assert_autos_close(fixture.autos(0), &all_normal, "もう一度全体を補正した後");
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn closing_disables_detail_correction_buttons() {
    let mut fixture = Fixture::correction_fixture("gc9-closing", &[with_auto(&[Kind::Plain])]);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture.harness.run();
    assert!(fixture.detail_button_enabled(APPLY_SELECTED));
    assert!(fixture.detail_button_enabled(CLEAR_SELECTED));
    // 未保存の変更がなければ、閉じる要求はそのまま通り、閉じる処理の最中になる
    fixture.save_as("song");
    let history = fixture.history();
    let document = Arc::clone(fixture.session().document());

    fixture.push_close();
    fixture.harness.step();
    assert!(
        !fixture.detail_button_enabled(APPLY_SELECTED),
        "閉じる途中は無効"
    );
    assert!(
        !fixture.detail_button_enabled(CLEAR_SELECTED),
        "閉じる途中は無効"
    );
    for label in [APPLY_SELECTED, CLEAR_SELECTED] {
        let (rect, _) = must_part(fixture.side_part(Role::Button, label));
        fixture.click_at(rect.center());
    }
    assert_eq!(fixture.history(), history, "押しても履歴は変わらない");
    assert!(
        **fixture.session().document() == *document,
        "押してもドキュメントは変わらない"
    );
}

#[test]
fn gc9_button_enabled_conditions() {
    // (名前, トラック 0 の音符, 選ぶ識別子, 補正が有効か, 消すが有効か)
    #[allow(clippy::type_complexity)]
    let cases: Vec<(&str, Vec<Spec>, Vec<u64>, bool, bool)> = vec![
        (
            "選んだ音符 0 個",
            plain(&[Kind::Plain]),
            vec![],
            false,
            false,
        ),
        (
            "選んだ音符 1 個・補正の値なし",
            plain(&[Kind::Plain]),
            vec![1],
            true,
            false,
        ),
        (
            "選んだ音符 1 個・補正の値あり",
            with_auto(&[Kind::Plain]),
            vec![1],
            true,
            true,
        ),
        (
            "手で音高を直した音符だけ・補正の値あり",
            with_auto(&[Kind::HandPitch]),
            vec![1],
            true,
            true,
        ),
        (
            "無音の音符だけ・補正の値あり",
            with_auto(&[Kind::Muted]),
            vec![1],
            true,
            true,
        ),
        (
            "描いたカーブの音符だけ・補正の値あり",
            with_auto(&[Kind::Curve]),
            vec![1],
            true,
            true,
        ),
        (
            "補正の値のない音符だけ (手で直した音符)",
            plain(&[Kind::HandPitch, Kind::Muted]),
            vec![1, 2],
            true,
            false,
        ),
        (
            "補正の値のある音符と、ない音符",
            vec![(Kind::Plain, true), (Kind::Plain, false)],
            vec![1, 2],
            true,
            true,
        ),
        (
            "補正の値のある音符を選んでいない",
            vec![(Kind::Plain, true), (Kind::Plain, false)],
            vec![2],
            true,
            false,
        ),
    ];
    for (name, specs, selected, apply, clear) in cases {
        let mut fixture = Fixture::correction_fixture("gc9-enabled", &[specs]);
        fixture.click_row(0);
        fixture.show_detail();
        fixture.select_notes_of(0, &selected);
        assert_eq!(
            fixture.detail_button_enabled(APPLY_SELECTED),
            apply,
            "{name}: 補正"
        );
        assert_eq!(
            fixture.detail_button_enabled(CLEAR_SELECTED),
            clear,
            "{name}: 消す"
        );
    }

    // 選んだ音符が表示対象と違うトラックのものなら、どちらも無効
    let mut fixture = Fixture::correction_fixture(
        "gc9-other-track",
        &[
            with_auto(&[Kind::Plain]),
            with_auto(&[Kind::Plain, Kind::Plain]),
        ],
    );
    fixture.click_row(0);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    assert!(fixture.detail_button_enabled(APPLY_SELECTED));
    assert!(fixture.detail_button_enabled(CLEAR_SELECTED));
    fixture.select_notes_of(1, &[1]);
    assert!(
        !fixture.detail_button_enabled(APPLY_SELECTED),
        "別のトラックの音符"
    );
    assert!(
        !fixture.detail_button_enabled(CLEAR_SELECTED),
        "別のトラックの音符"
    );
}

#[test]
fn gc9_clear_of_selected_notes_keeps_the_result_row() {
    let mut fixture = Fixture::correction_fixture("gc9-row", &[plain(&[Kind::Plain; 3])]);
    fixture.press_step(APPLY);
    let row = fixture.app().correction_result_text();
    assert_eq!(
        row,
        Some(applied_rows("音の高さ 3 個を補正しました").join("\n"))
    );
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2]);

    // 選んだ音符の補正を消しても、結果の行は変わらない
    let history = fixture.history();
    fixture.press_detail(CLEAR_SELECTED);
    assert_eq!(
        fixture.autos(0),
        vec![(1, None), (2, None), (3, Some(6008.0))]
    );
    assert_eq!(fixture.history(), history + 1);
    assert_eq!(fixture.app().correction_result_text(), row);

    // 選んだ音符を補正しても、結果の行は変わらない
    fixture.press_detail(APPLY_SELECTED);
    assert_eq!(fixture.history(), history + 2);
    assert_eq!(fixture.app().correction_result_text(), row);
    fixture.show_guide();
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 3 個を補正しました")
    );
}

#[test]
fn gc11_percent_survives_new_and_open_and_is_independent() {
    let mut fixture = Fixture::correction_fixture("gc11-rate", &[plain(&[Kind::Plain])]);
    assert_eq!(fixture.app().correction_percent(), 50);

    // 強さを変えても、補正率は変わらない
    fixture.press_step("弱い");
    assert_eq!(fixture.app().correction_percent(), 50);
    // 補正率を変えても、強さは変わらない
    fixture.show_detail();
    fixture.set_percent(30.0);
    assert_eq!(fixture.app().correction_percent(), 30);
    assert_eq!(
        fixture.app().correction_strength(),
        CorrectionStrength::Weak
    );

    // 保存しても、プロジェクトにもアプリの設定にも書かれない。 新規・開くの後も 30%
    let song = fixture.save_as("song");
    fixture.assert_correction_values_not_persisted(&song);
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.app().correction_percent(), 30);
    assert!(fixture.side_part(Role::Label, "30%").is_some());
    fixture.open_dir(&song);
    assert_eq!(fixture.app().correction_percent(), 30);
    assert_eq!(fixture.rate_slider_value(), Some(30.0));

    // 同じ設定のフォルダで起動し直すと、補正率は 50、強さは `ふつう`
    let restarted = fixture.restart_with_same_settings("gc11-rate-restart");
    assert_eq!(restarted.app().correction_percent(), 50);
    assert_eq!(
        restarted.app().correction_strength(),
        CorrectionStrength::Normal
    );
}

// ---- GC10: 「補正」メニュー ----

pub(super) const APPLY_ITEM: &str = "ボーカルを自動補正";

impl Fixture {
    /// 「補正」メニューを開いて、項目 `item` が有効かを読み、閉じる。 項目がなければ失敗する。 探すのはメニューの
    /// ポップアップの中だけで、ガイドの ①-3 の同じ名前のボタンは取らない。
    #[track_caller]
    pub(super) fn correction_item_enabled(&mut self, item: &str) -> bool {
        self.click_menu("補正");
        let node = self.menu_item(item);
        assert!(node.is_some(), "「補正」に「{item}」の項目がある");
        let enabled = node.is_some_and(|node| !node.accesskit_node().is_disabled());
        self.click_menu("補正");
        enabled
    }

    /// 「補正」メニューの項目 `item` を押す。
    #[track_caller]
    pub(super) fn choose_correction_item(&mut self, item: &str) {
        self.choose_menu_item("補正", item);
    }
}

#[test]
fn gc10_menu_apply_and_clear_match_step_3() {
    // 補正がない状態 (音符 7 個、補正の値も記録もない): 「ボーカルを自動補正」だけが有効。 ①-3 の 2 つのボタンと同じ
    let mut fixture = two_track_fixture("gc10-enabled");
    assert_eq!(
        fixture.correction_item_enabled(APPLY_ITEM),
        fixture.step_button_enabled(APPLY)
    );
    assert!(fixture.step_button_enabled(APPLY));
    assert_eq!(
        fixture.correction_item_enabled(CLEAR),
        fixture.step_button_enabled(CLEAR)
    );
    assert!(!fixture.step_button_enabled(CLEAR));
    // 補正した後: どちらも有効
    fixture.press_step(APPLY);
    assert!(fixture.correction_item_enabled(APPLY_ITEM));
    assert!(fixture.correction_item_enabled(CLEAR));
    assert!(fixture.step_button_enabled(APPLY));
    assert!(fixture.step_button_enabled(CLEAR));

    // 音符がない状態: どちらも無効
    let mut fixture = Fixture::new("gc10-empty");
    assert!(!fixture.correction_item_enabled(APPLY_ITEM));
    assert!(!fixture.correction_item_enabled(CLEAR));
    assert!(!fixture.step_button_enabled(APPLY));
    assert!(!fixture.step_button_enabled(CLEAR));
}

#[test]
fn gc10_menu_apply_uses_the_strength_chosen_in_step_3() {
    // (①-3 の強さ, トラック 0 の補正の値, トラック 1 の補正の値)。 手で直した音符 (トラック 0 の 2・3・4、トラック 1 の 2) にも
    // 補正の値を書く
    let cases = [
        (
            "弱い",
            [
                (1, Some(6020.0)),
                (2, Some(6015.0)),
                (3, Some(6075.0)),
                (4, Some(6080.0)),
            ],
            [(1, Some(6020.0)), (2, Some(6010.0)), (3, Some(6085.0))],
        ),
        (
            "ふつう",
            [
                (1, Some(6008.0)),
                (2, Some(6006.0)),
                (3, Some(6090.0)),
                (4, Some(6092.0)),
            ],
            [(1, Some(6008.0)), (2, Some(6004.0)), (3, Some(6094.0))],
        ),
        (
            "強い",
            [
                (1, Some(6000.0)),
                (2, Some(6000.0)),
                (3, Some(6100.0)),
                (4, Some(6100.0)),
            ],
            [(1, Some(6000.0)), (2, Some(6000.0)), (3, Some(6100.0))],
        ),
    ];
    for (strength, track0, track1) in cases {
        let mut fixture = two_track_fixture("gc10-apply");
        let history = fixture.history();
        fixture.press_step(strength);
        fixture.choose_correction_item(APPLY_ITEM);
        assert_autos_close(fixture.autos(0), &track0, strength);
        assert_autos_close(fixture.autos(1), &track1, strength);
        assert_eq!(fixture.history(), history + 1, "{strength}: 履歴は 1 段");
        let expected = "音の高さ 7 個を補正しました";
        assert_eq!(
            fixture.app().correction_result_text().as_deref(),
            Some(applied_rows(expected).join("\n").as_str()),
            "{strength}"
        );
        assert_eq!(fixture.step_sentences(), applied_rows(expected));
        assert_eq!(
            fixture.app().correction_result_hint().as_deref(),
            Some("手で直した 4 個の高さは、そのままです")
        );
    }
}

#[test]
fn gc10_menu_clear_matches_the_step_3_button() {
    // メニューで取り消す場面と、①-3 のボタンで取り消す場面を並べ、結果が同じことを確かめる
    let mut by_menu = two_track_fixture("gc10-clear-menu");
    let mut by_button = two_track_fixture("gc10-clear-button");
    for fixture in [&mut by_menu, &mut by_button] {
        fixture.press_step(APPLY);
    }
    let history = by_menu.history();
    by_menu.choose_correction_item(CLEAR);
    by_button.press_step(CLEAR);

    let expected = "7 個の補正を取り消しました";
    assert_eq!(by_menu.step_sentences(), vec![expected.to_string()]);
    assert_eq!(by_button.step_sentences(), vec![expected.to_string()]);
    assert_eq!(
        by_menu.autos(0),
        vec![(1, None), (2, None), (3, None), (4, None)]
    );
    assert_eq!(by_menu.autos(0), by_button.autos(0));
    assert_eq!(by_menu.autos(1), by_button.autos(1));
    assert_eq!(by_menu.session().document().auto_pitch(), None);
    assert_eq!(by_menu.history(), history + 1, "履歴は 1 段");
    assert_eq!(by_menu.history(), by_button.history());
    assert_eq!(
        by_menu.app().correction_result_text().as_deref(),
        Some(expected)
    );
    assert_eq!(
        by_menu.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
    assert_eq!(
        by_button.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
}

#[test]
fn gc10_menu_clear_is_enabled_only_with_a_value_or_record() {
    // 補正の値も記録もない: 無効
    let mut fixture = two_track_fixture("gc10-undo");
    assert!(!fixture.correction_item_enabled(CLEAR));
    assert!(!fixture.step_button_enabled(CLEAR));

    // 補正した後: ①-3 の `補正を取り消す` と同じ条件で有効
    fixture.press_step(APPLY);
    assert!(fixture.correction_item_enabled(CLEAR));
    assert!(fixture.step_button_enabled(CLEAR));
    // まだない機能の取り消しの項目はない
    fixture.click_menu("補正");
    let labels = fixture.popup_labels();
    for absent in ["もっと補正", "声の大きさ", "バランスと音圧"] {
        assert!(
            !labels.iter().any(|label| label.contains(absent)),
            "「{absent}」の項目がある: {labels:?}"
        );
    }
    fixture.click_menu("補正");

    // 取り消した後は無効 (取り消しの結果は `gc10_menu_clear_matches_the_step_3_button` が確かめる)
    fixture.choose_correction_item(CLEAR);
    assert!(!fixture.correction_item_enabled(CLEAR));
}

#[test]
fn a8_menu_apply_matches_step_3_with_zero_and_one_note() {
    // 音符が 0 個: メニューの項目も ①-3 のボタンも無効
    let mut fixture = Fixture::correction_fixture("a8-zero", &[plain(&[])]);
    assert_eq!(fixture.counts().notes, 0);
    assert!(!fixture.correction_item_enabled(APPLY_ITEM));
    assert!(!fixture.step_button_enabled(APPLY));

    // 音符が 1 個: どちらも有効で、メニューで補正した結果は ①-3 のボタンと同じ。 強さは ①-3 で選んでいる `弱い`
    let mut by_menu = Fixture::correction_fixture("a8-menu", &[plain(&[Kind::Plain])]);
    let mut by_button = Fixture::correction_fixture("a8-button", &[plain(&[Kind::Plain])]);
    for fixture in [&mut by_menu, &mut by_button] {
        fixture.press_step("弱い");
    }
    assert!(by_menu.correction_item_enabled(APPLY_ITEM));
    assert!(by_menu.step_button_enabled(APPLY));
    let history = by_menu.history();
    by_menu.choose_correction_item(APPLY_ITEM);
    by_button.press_step(APPLY);

    assert_autos_close(by_menu.autos(0), &[(1, Some(6020.0))], "メニュー");
    assert_eq!(by_menu.autos(0), by_button.autos(0));
    assert_eq!(by_menu.history(), history + 1, "履歴は 1 段");
    assert_eq!(by_menu.history(), by_button.history());
    let expected = applied_rows("音の高さ 1 個を補正しました");
    assert_eq!(
        by_menu.app().correction_result_text().as_deref(),
        Some(expected.join("\n").as_str())
    );
    assert_eq!(by_menu.step_sentences(), expected);
    assert_eq!(by_button.step_sentences(), expected);
}

#[test]
fn a9_menu_clear_matches_step_3_with_zero_and_one_value_with_and_without_a_record() {
    // (名前, 消せる補正の値の数, 記録を置くか, 有効か)。 値が 1 個で記録がある場面は、1 個の音符を補正して作る
    for (name, clearable, with_record, enabled) in [
        ("値 0 個・記録なし", 0, false, false),
        ("値 1 個・記録なし", 1, false, true),
        ("値 0 個・記録あり", 0, true, true),
        ("値 1 個・記録あり", 1, true, true),
    ] {
        let scene = |label: &str| {
            let spec = (Kind::Plain, clearable == 1 && !with_record);
            let mut fixture = Fixture::correction_fixture(label, &[vec![spec]]);
            if with_record {
                let applied = fixture.session_mut().apply(Command::ApplyPitchCorrection {
                    pitch: PitchStrength::Amount(1.0),
                    timings: Vec::new(),
                });
                assert!(applied, "{name}: 補正の記録を置く");
                if clearable == 0 {
                    let track = fixture.track_id(0);
                    let cleared =
                        fixture
                            .session_mut()
                            .apply(Command::ClearPitchCorrectionOfNotes {
                                track,
                                notes: [NoteId(1)].into_iter().collect(),
                                quantizes: Vec::new(),
                            });
                    assert!(cleared, "{name}: 音符の補正の値を消す");
                }
                fixture.harness.run();
            }
            assert_eq!(fixture.counts().clearable, clearable, "{name}: 前提");
            assert_eq!(
                fixture.session().document().auto_pitch().is_some(),
                with_record,
                "{name}: 前提"
            );
            fixture
        };
        let mut by_menu = scene("a9-menu");
        let mut by_button = scene("a9-button");
        assert_eq!(by_menu.correction_item_enabled(CLEAR), enabled, "{name}");
        assert_eq!(by_menu.step_button_enabled(CLEAR), enabled, "{name}");
        if !enabled {
            continue;
        }

        let history = by_menu.history();
        by_menu.choose_correction_item(CLEAR);
        by_button.press_step(CLEAR);

        assert_eq!(by_menu.autos(0), vec![(1, None)], "{name}");
        assert_eq!(by_menu.autos(0), by_button.autos(0), "{name}");
        assert_eq!(by_menu.session().document().auto_pitch(), None, "{name}");
        assert_eq!(by_menu.history(), history + 1, "{name}: 履歴は 1 段");
        assert_eq!(by_menu.history(), by_button.history(), "{name}");
        assert_eq!(
            by_menu.step_sentences(),
            vec![format!("{clearable} 個の補正を取り消しました")],
            "{name}"
        );
        assert_eq!(
            by_menu.step_sentences(),
            by_button.step_sentences(),
            "{name}"
        );
    }
}

#[test]
fn gc10_closing_does_not_run_menu_corrections() {
    // 閉じる処理の最中は画面全体が無効になりメニューを開けないため、`run_menu_outcome` に選ばれた項目を直接渡して確かめる
    let mut fixture = two_track_fixture("gc10-closing");
    fixture.press_step(APPLY);
    fixture.press_step("弱い");
    let history = fixture.history();
    let row = fixture.app().correction_result_text();
    assert!(row.is_some());
    let autos = fixture.autos(0);
    let ctx = fixture.harness.ctx.clone();

    for request in [CorrectionRequest::Apply, CorrectionRequest::Clear] {
        fixture
            .harness
            .state_mut()
            .run_menu_correction_for_test(&ctx, request, true);
        assert_eq!(
            fixture.history(),
            history,
            "{request:?}: 閉じる途中はドキュメントが変わらない"
        );
        assert_eq!(fixture.autos(0), autos, "{request:?}");
        assert_eq!(fixture.app().correction_result_text(), row, "{request:?}");
    }

    // 閉じる途中でなければ、同じ入力で実行される (上の確認が空振りでないことの裏付け)
    fixture
        .harness
        .state_mut()
        .run_menu_correction_for_test(&ctx, CorrectionRequest::Apply, false);
    assert_eq!(fixture.history(), history + 1);
    assert_ne!(fixture.autos(0), autos);
}

// ---- f080: 手で直した音符にも補正の値を書く ----

impl Fixture {
    /// トラック `index` の音符 `id`。
    fn correction_note(&self, index: usize, id: u64) -> Note {
        let found = self.track_at(index).analysis.as_ref().and_then(|analysis| {
            analysis
                .phrases
                .iter()
                .flat_map(|phrase| phrase.notes())
                .find(|note| note.id == NoteId(id))
                .cloned()
        });
        assert!(found.is_some(), "トラック {index} に音符 {id} がある");
        found.unwrap_or_else(|| kind_note(id, (Kind::Plain, false)))
    }

    /// トラック `index` の音符 `ids` を無音にする (補正の後に手を入れる)。
    fn mute_notes_of(&mut self, index: usize, ids: &[u64]) {
        let track = self.track_id(index);
        assert!(self.session_mut().apply(Command::SetNotesMuted {
            track,
            notes: ids.iter().copied().map(NoteId).collect(),
            muted: true,
        }));
        self.harness.run();
    }
}

/// L1・L2 の場面。 音符 1 は手で直していない音符、2 は開始位置・長さだけを変えた音符 (手で直した音符でない)、3 は境界の印だけの
/// 音符 (同じ)、4 は手で音高を直した音符 (`center.manual`)、5 は無音の音符、6 は揺れの倍率を直した音符。
fn l_scene(label: &str) -> Fixture {
    Fixture::correction_fixture(
        label,
        &[plain(&[
            Kind::Plain,
            Kind::TimingOnly,
            Kind::BoundariesOnly,
            Kind::HandPitch,
            Kind::Muted,
            Kind::ModulationOnly,
        ])],
    )
}

#[test]
fn l1_the_apply_row_counts_each_row_of_the_table() {
    let mut fixture = l_scene("l1");
    // 初めての補正: N は 6 (すべての音符)。 M は、手で直した音符 3 つ (4 は `center.manual` = 表の 2 行目、5 と 6 は
    // 印を付ける = 4 行目)。 手で直していない 1・2・3 (開始位置・長さを変えた音符と境界の印だけの音符を含む) は N だけ
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 6 個を補正しました")
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 3 個の高さは、そのままです")
    );
    let held: Vec<bool> = (1..=6)
        .map(|id| fixture.correction_note(0, id).pitch_correction_held)
        .collect();
    assert_eq!(held, [false, false, false, false, true, true]);

    // 音符 1 に補正の後で手を入れ (無音)、もう一度補正する。 音符 1 は表の 5 行目 (直前の高さを `center.manual` に固定。
    // N と M の両方に入る)。 4 は 2 行目、5 と 6 は 3 行目 (印のまま)。 M は 4
    fixture.mute_notes_of(0, &[1]);
    fixture.press_step(APPLY);
    assert_eq!(
        fixture.step_sentences(),
        applied_rows("音の高さ 6 個を補正しました")
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 4 個の高さは、そのままです")
    );
    let first = fixture.correction_note(0, 1);
    assert!(first.center.manual.is_some(), "音符 1 の高さを固定した");
    assert!(!first.pitch_correction_held);
}

#[test]
fn l2_the_clear_row_counts_the_notes_that_keep_their_pitch() {
    let mut fixture = l_scene("l2");
    fixture.press_step(APPLY);
    // 音符 1 に補正の後で手を入れる (無音)。 印も `center.manual` もないので、取り消しで補正後の高さから解析値に戻り、M に入らない
    fixture.mute_notes_of(0, &[1]);
    // N は `center.auto` を持つ 6 つ。 M は印を持つ 5・6 と `center.manual` を持つ 4 の 3 つ
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        vec!["6 個の補正を取り消しました".to_string()]
    );
    assert_eq!(
        fixture.app().correction_result_hint().as_deref(),
        Some("手で直した 3 個の高さは、そのままです")
    );

    // M が 0 のときはホバーがない (手で直していない音符だけが補正の値を持つ)
    let mut fixture = l_scene("l2-zero");
    fixture.show_detail();
    fixture.select_notes_of(0, &[1, 2, 3]);
    fixture.press_detail(APPLY_SELECTED);
    fixture.show_guide();
    fixture.press_step(CLEAR);
    assert_eq!(
        fixture.step_sentences(),
        vec!["3 個の補正を取り消しました".to_string()]
    );
    assert_eq!(fixture.app().correction_result_hint().as_deref(), None);
}

#[test]
fn c2_selecting_only_held_notes_enables_clear_selected() {
    let mut fixture = l_scene("c2-held");
    fixture.show_detail();
    // 補正の前は、補正の値を持つ音符がないので押せない
    fixture.select_notes_of(0, &[5, 6]);
    assert!(!fixture.detail_button_enabled(CLEAR_SELECTED));
    fixture.show_guide();
    fixture.press_step(APPLY);
    fixture.show_detail();
    // 補正の後、印のある音符 (5、6。 `center.manual` を持たず、補正の値の `center.auto` を持つ) だけを選んで押せる
    fixture.select_notes_of(0, &[5, 6]);
    assert!(fixture.correction_note(0, 5).pitch_correction_held);
    assert!(fixture.correction_note(0, 6).pitch_correction_held);
    assert!(fixture.detail_button_enabled(CLEAR_SELECTED));
    // 押すと、選んだ音符の補正の値と印が消え、ほかの音符は変わらない
    fixture.press_detail(CLEAR_SELECTED);
    for id in [5, 6] {
        let cleared = fixture.correction_note(0, id);
        assert_eq!(cleared.center.auto, None, "音符 {id} の補正の値");
        assert!(!cleared.pitch_correction_held, "音符 {id} の印");
    }
    assert!(fixture.correction_note(0, 1).center.auto.is_some());
    // 選んだ音符に補正の値が残っていなければ、また押せない
    assert!(!fixture.detail_button_enabled(CLEAR_SELECTED));
}

#[test]
fn c2_undo_of_clear_selected_restores_the_values_and_the_holds() {
    let mut fixture = l_scene("c2-undo");
    fixture.press_step(APPLY);
    let applied = Arc::clone(fixture.session().document());
    fixture.show_detail();
    // 手で音高を直した音符 (4)、印のある音符 (5、6)、手で直していない音符 (1) を選ぶ
    fixture.select_notes_of(0, &[1, 4, 5, 6]);
    let history = fixture.history();
    fixture.press_detail(CLEAR_SELECTED);
    assert_eq!(fixture.history(), history + 1);
    assert!(
        **fixture.session().document() != *applied,
        "取り消しでドキュメントが変わる"
    );
    assert_eq!(
        fixture.correction_note(0, 4).center.manual,
        Some(Cents(6200.0))
    );
    // 1 回の Undo で、補正の値も印も戻る
    fixture.press("元に戻す");
    assert!(
        **fixture.session().document() == *applied,
        "1 回の Undo で補正の後に戻る"
    );
    assert!(fixture.correction_note(0, 5).pitch_correction_held);
    assert!(fixture.correction_note(0, 6).pitch_correction_held);
    assert!(fixture.correction_note(0, 5).center.auto.is_some());
    // Redo で、また消える
    fixture.press("やり直す");
    assert_eq!(fixture.correction_note(0, 5).center.auto, None);
    assert!(!fixture.correction_note(0, 5).pitch_correction_held);
}
