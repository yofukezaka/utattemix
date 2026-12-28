//! ガイド、書き出しの画面、「詳細」に、残すと決めた文のほかが出ないことの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` の検証項目 J1)。
//!
//! ポインターを重ねていないときに描いた文字の全部を、描いた順の literal の列と比べる。 文は、折り返しの位置に
//! よらず全文で比べる (描いた文字の元の文を読む)。

use eframe::egui::Rect;

use super::auto_correction::APPLY;
use super::vocal_alignment::Gates;
use super::*;

/// ウィンドウの高さ (px)。 ガイドと「詳細」が、スクロールせずに全部出る高さ。
const TALL: f32 = 1800.0;

impl Fixture {
    /// 中心が `area` の中にあって、切り抜きで消えていない、描いた文字の全部 (描いた順)。
    fn texts_shown_in(&self, area: Rect) -> Vec<String> {
        self.clipped_shapes()
            .into_iter()
            .filter_map(|(clip, shape)| {
                let Shape::Text(text) = shape else {
                    return None;
                };
                let rect = text.visual_bounding_rect();
                (area.contains(rect.center()) && clip.intersect(rect).is_positive())
                    .then(|| text.galley.text().to_string())
            })
            .collect()
    }

    fn guide_texts(&mut self) -> Vec<String> {
        self.harness.remove_cursor();
        self.harness.run_steps(30);
        let area = self.guide_area();
        self.texts_shown_in(area)
    }

    fn detail_texts(&mut self) -> Vec<String> {
        self.harness.remove_cursor();
        self.harness.run_steps(30);
        let area = must(self.app().layout().inspector, "inspector");
        self.texts_shown_in(area)
    }
}

/// カラオケ (テンポ 114 BPM、キー E major) と 2 音の歌声を読み込み、歌い出しを合わせた後に `補正する` を押した状態。
#[track_caller]
fn corrected(label: &str) -> (Fixture, Gates) {
    let (mut fixture, gates) = Fixture::with_alignment(label, true);
    fixture.add_judged_backing(100);
    fixture.add_voice("vocal.wav");
    fixture.finish_search(&gates, 0);
    fixture.make_taller(TALL);
    fixture.press_step(APPLY);
    fixture.wait_jobs();
    (fixture, gates)
}

#[test]
fn j1_the_guide_before_loading_shows_only_these_texts() {
    let mut fixture = Fixture::new("rt-guide-empty");
    fixture.make_taller(TALL);
    assert_eq!(
        fixture.guide_texts(),
        [
            "▾ ① 基本補正",
            "1",
            "カラオケ音源を読み込む",
            "読み込む…",
            "2",
            "歌ってみたボーカルを読み込む",
            "読み込む…",
            "3",
            "ボーカルを自動補正",
            "キー",
            "キーなし",
            "補正の強さ",
            "しない",
            "弱い",
            "ふつう",
            "強い",
            "タイミングの強さ",
            "しない",
            "弱い",
            "ふつう",
            "強い",
            "補正する",
            "補正を取り消す",
            "4",
            "気になるところを手で直す",
            "音符をドラッグするか矢印キーで移動できます",
            "半音に合わせる",
            "拍に合わせる",
            "合わせる単位",
            "16分",
            "揺れ",
            "100%",
            "▸ ② もっと補正",
            "任意",
            "▸ ③ MIX",
            "▸ ④ 書き出し",
        ]
    );
}

#[test]
fn j1_the_guide_after_the_analysis_and_the_correction_shows_only_these_texts() {
    let (mut fixture, _gates) = corrected("rt-guide-corrected");
    assert_eq!(
        fixture.guide_texts(),
        [
            "▾ ① 基本補正",
            "カラオケ音源を読み込む",
            "読み込む…",
            "テンポ 114 BPM、キー E major",
            "歌ってみたボーカルを読み込む",
            "＋ 追加",
            "音符数 2",
            "歌い出し",
            "元の位置",
            "120 ms 前",
            "90 ms 後ろ",
            "ボーカルを自動補正",
            "キー",
            "E major 推定",
            "補正の強さ",
            "しない",
            "弱い",
            "ふつう",
            "強い",
            "タイミングの強さ",
            "しない",
            "弱い",
            "ふつう",
            "強い",
            "補正する",
            "補正を取り消す",
            "音の高さ 2 個を補正しました",
            "音符が少なく、どの拍に合わせるかを自動で決められないため、タイミングは補正していません。「詳細」の「細かさ」を選んでから、かけ直してください",
            "4",
            "気になるところを手で直す",
            "音符をドラッグするか矢印キーで移動できます",
            "半音に合わせる",
            "拍に合わせる",
            "合わせる単位",
            "16分",
            "揺れ",
            "100%",
            "▸ ② もっと補正",
            "任意",
            "▸ ③ MIX",
            "▸ ④ 書き出し",
        ]
    );
}

#[test]
fn j1_the_export_step_shows_only_these_texts() {
    let (mut fixture, _gates) = corrected("rt-guide-export");
    fixture.click_button("▸ ④ 書き出し");
    assert_eq!(
        fixture.guide_texts(),
        [
            "▸ ① 基本補正",
            "▸ ② もっと補正",
            "任意",
            "▸ ③ MIX",
            "▾ ④ 書き出し",
            "1",
            "MIX 音源を書き出す",
            "MIX 音源を書き出す…",
        ]
    );
}

#[test]
fn j1_the_export_window_shows_only_these_texts() {
    let (mut fixture, _gates) = corrected("rt-export-window");
    fixture.harness.remove_cursor();
    fixture.harness.run_steps(30);
    let behind = fixture.painted_texts();

    fixture.open_export();
    fixture.harness.remove_cursor();
    fixture.harness.run_steps(30);
    // ウィンドウを開いて増えた文。 後ろの画面の文は変わらない
    let mut added = fixture.painted_texts();
    for text in behind {
        let index = added.iter().position(|found| *found == text);
        assert!(index.is_some(), "後ろの画面の「{text}」は残る");
        if let Some(index) = index {
            added.remove(index);
        }
    }
    assert_eq!(
        added,
        [
            "MIX 音源を書き出す",
            "曲全体",
            "範囲",
            "ボーカル音源に合わせる（48 kHz）",
            "サンプルレート",
            "24 bit",
            "ビット深度",
            "ステレオ",
            "チャンネル",
            "小さな音のざらつきを抑える（ディザ）",
            "書き出す…",
            "閉じる",
        ]
    );
}

#[test]
fn j1_the_detail_pane_without_a_track_shows_only_these_texts() {
    let mut fixture = Fixture::new("rt-detail-empty");
    fixture.make_taller(TALL);
    fixture.show_detail();
    assert_eq!(
        fixture.detail_texts(),
        [
            "トラックを選んでください",
            "音符",
            "半音に合わせる",
            "拍に合わせる",
            "合わせる単位",
            "16分",
            "揺れ",
            "100%",
            "ふらつき",
            "100%",
            "カーブを描く",
            "発音位置を直す",
            "自動補正",
            "補正率",
            "50%",
            "細かさ",
            "自動",
            "タイミングの強さ",
            "50%",
            "選択を補正",
            "選択の補正を消す",
        ]
    );
}

#[test]
fn j1_the_detail_pane_of_the_corrected_vocal_shows_only_these_texts() {
    let (mut fixture, _gates) = corrected("rt-detail-corrected");
    fixture.show_detail();
    fixture.click_row(1);
    assert_eq!(
        fixture.detail_texts(),
        [
            "名前",
            "vocal",
            "音量",
            "0.0",
            "dB",
            "パン",
            "C",
            "フェードイン",
            "0.000",
            "ms",
            "フェードアウト",
            "0.000",
            "ms",
            "ミュート",
            "ソロ",
            "表示",
            "キー",
            "曲のキーと同じ",
            "開始位置",
            "-120.000",
            "ms",
            "サンプル数",
            "-5760",
            "音符",
            "半音に合わせる",
            "拍に合わせる",
            "合わせる単位",
            "16分",
            "揺れ",
            "100%",
            "ふらつき",
            "100%",
            "カーブを描く",
            "発音位置を直す",
            "自動補正",
            "補正率",
            "50%",
            "細かさ",
            "自動",
            "タイミングの強さ",
            "50%",
            "選択を補正",
            "選択の補正を消す",
        ]
    );
}
