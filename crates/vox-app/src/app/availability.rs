//! 操作ごとの、押せるかどうかと理由 (feature doc f199 の `### 理由の表` と `### 分割と結合の理由`)。
//!
//! メニュー、音符のメニュー、ガイド、「詳細」は、同じ操作の部品にここの関数の値を渡す。 押せる条件は各操作の今の条件を
//! そのまま呼び、押せないときだけ、理由を表に書いた順に見る (`Availability::when`)。 理由を出さない条件 (閉じる処理、
//! ドラッグ中) は `and_quiet` で重ねる。 `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読む。

use vox_core::{
    Document, NoteId, SourceFrame, SourceHash, Track, TrackId, TrackRole, overwritable_note_count,
    used_reference_vocal,
};

use super::{VoxApp, has_notes};
use crate::availability::{
    ANALYSIS_NOT_LOADED, ANALYZING, Availability, BOTH_STRENGTHS_OFF, KARAOKE_SOURCE_MISSING,
    NO_KARAOKE, NO_NOTES, NO_ORIGINAL, NO_ORIGINAL_OR_VOCAL, NO_ORIGINAL_VOCAL, NO_SELECTION,
    NO_SEPARATED_VOCAL, NO_VOCAL, NOT_ANALYZED, SEPARATED_SOURCE_MISSING, SEPARATING,
    SOURCE_MISSING,
};
use crate::separation_support::UNSUPPORTED_WINDOWS;
use crate::vocal_editor::vocal_editor_target;

/// まとめられる列がないときの、結合の理由。
const MERGE_NO_RUN: &str = "すき間なくつながった音符を 2 つ以上選ぶと結合できます";
/// ほかの原因で結合できないときの理由。
const MERGE_OTHER: &str = "この音符は結合できません";
/// メニューを開いた位置で分割できないときの理由。
const SPLIT_HERE: &str = "この位置では分割できません";
const ALREADY_MUTED: &str = "選んだ音符は、もう無音です";
const NOTHING_MUTED: &str = "選んだ音符に、無音のものがありません";
const NOTHING_TO_RESET: &str = "選んだ音符に、解析した値へ戻せるものがありません";
const NOTHING_CONNECTED: &str = "後ろに、まだ選んでいない、すき間なくつながった音符がありません";
const NOTHING_PITCH: &str = "選んだ音符の音の高さは、手で変えていません";
const NOTHING_TIMING: &str = "選んだ音符の開始位置と長さは、手で変えていません";
const NOTHING_CURVE: &str = "選んだ音符に、描いたカーブがありません";
const JUDGING: &str = "テンポとキーの判定が終わると使えます";
const SEARCHING: &str = "歌い出しの位置を探し終わると使えます";
const NOTHING_MANUAL: &str = "消して補正できる、手で直した値がありません";
const NOTHING_TO_CLEAR: &str = "取り消せる補正がありません";
const NOTHING_TO_CLEAR_SELECTED: &str = "選んだ音符に、消せる補正がありません";
const NOTHING_TO_UNDO: &str = "元に戻せる操作がありません";
const NOTHING_TO_REDO: &str = "やり直せる操作がありません";
const NOTHING_RECENT: &str = "消せる項目がありません";
const NO_TRACK: &str = "トラックを選ぶと使えます";
const NO_RANGE: &str = "タイムラインをドラッグして範囲を選ぶと使えます";
const SHORT_RANGE: &str = "曲の中で 0.1 秒以上選んでください";
const NO_LOOP_RANGE: &str = "ループ範囲がありません";

/// 識別子 `id` のトラック。
fn track_of(document: &Document, id: TrackId) -> Option<&Track> {
    document
        .tracks()
        .iter()
        .find(|track| track.id == id)
        .map(|track| track.as_ref())
}

impl VoxApp {
    // ---- 履歴、ファイル、トラック、再生 ----

    /// 「元に戻す」 (ツールバーと「編集」)。 ドラッグの間は理由を出さない (戻せる操作があるかは、ドラッグを終えるまで
    /// 決まらない)。
    pub(super) fn undo_availability(&self) -> Availability {
        Availability::when(self.session.can_undo(), || {
            (!self.session.in_transaction()).then_some(NOTHING_TO_UNDO)
        })
    }

    /// 「やり直す」 (ツールバーと「編集」)。 ドラッグの間は理由を出さない。
    pub(super) fn redo_availability(&self) -> Availability {
        Availability::when(self.session.can_redo(), || {
            (!self.session.in_transaction()).then_some(NOTHING_TO_REDO)
        })
    }

    /// 「一覧をすべて消す」。
    pub(super) fn clear_recent_availability(&self) -> Availability {
        Availability::when(!self.session.recent_projects().is_empty(), || {
            Some(NOTHING_RECENT)
        })
    }

    /// 「トラックを削除」。
    pub(super) fn delete_track_availability(&self) -> Availability {
        Availability::when(self.selection.track.is_some(), || Some(NO_TRACK))
    }

    /// 「選択範囲をループ範囲にする」。
    pub(super) fn loop_selection_availability(&self) -> Availability {
        let selected = self.selection.time.is_some();
        Availability::when(selected && self.session.can_loop_selection(), || {
            Some(if selected { SHORT_RANGE } else { NO_RANGE })
        })
    }

    /// 「ループ範囲を消す」。
    pub(super) fn clear_loop_range_availability(&self) -> Availability {
        Availability::when(self.session.loop_range().is_some(), || Some(NO_LOOP_RANGE))
    }

    // ---- 参照切れ ----

    /// 参照切れの音源 `source` の、`参照切れ` の説明。 分離で作った音源は、作り直せるとき (分離に対応する Windows で、
    /// 分離元の音源を使うオリジナル音源のトラックが今の版にある) だけ、作り直し方の文にする。
    pub(super) fn missing_hint(&self, source: &SourceHash) -> &'static str {
        let origin = self
            .session
            .registry()
            .get(source)
            .and_then(|info| info.generated.as_ref())
            .map(|mark| mark.from);
        let can_remake =
            self.separation_supported()
                && self.session.document().tracks().iter().any(|track| {
                    track.role == TrackRole::OriginalMix && Some(track.source) == origin
                });
        if can_remake {
            SEPARATED_SOURCE_MISSING
        } else {
            SOURCE_MISSING
        }
    }

    // ---- 音符の操作の対象 ----

    /// 音源が参照切れか。
    fn is_missing(&self, track: &Track) -> bool {
        self.session.missing_source(&track.source).is_some()
    }

    /// 表示対象のトラックの状態の理由を、ボーカルなし、解析中、未解析、読み込めていない、音符なしの順に見る。
    /// `document` は、呼び出し側の操作の押せる条件が読む版。 読み込めていないは、`needs_frames` が真の操作だけで見る。
    fn target_reason(&self, document: &Document, needs_frames: bool) -> Option<&'static str> {
        let Some(track) = vocal_editor_target(self.selection.track, document)
            .and_then(|target| track_of(document, target))
        else {
            return Some(NO_VOCAL);
        };
        let has_notes = has_notes(track.analysis.as_ref());
        if !has_notes && self.session.analysis_running(track.id) {
            return Some(ANALYZING);
        }
        // 未解析と読み込めていないは、「音符を解析し直す」を案内する。 参照切れではそれが選べないので、参照切れの文にする
        let unless_missing = |reason| {
            if self.is_missing(track) {
                SOURCE_MISSING
            } else {
                reason
            }
        };
        let Some(analysis) = &track.analysis else {
            return Some(unless_missing(NOT_ANALYZED));
        };
        if needs_frames && self.session.analysis_frames(&analysis.frames).is_none() {
            return Some(unless_missing(ANALYSIS_NOT_LOADED));
        }
        (!has_notes).then_some(NO_NOTES)
    }

    /// 今の版の表示対象の状態の理由に、選択なしを足したもの。
    fn selection_reason(&self) -> Option<&'static str> {
        self.target_reason(self.session.document(), false)
            .or_else(|| {
                self.selected_notes_of_target()
                    .is_none()
                    .then_some(NO_SELECTION)
            })
    }

    /// 「すべての音符を選択」。
    pub(super) fn select_all_availability(&self) -> Availability {
        Availability::when(self.target_has_notes(), || {
            self.target_reason(self.session.document(), false)
        })
    }

    /// 「カーブを描く」。
    pub(super) fn draw_curve_availability(&self) -> Availability {
        Availability::when(self.target_has_notes(), || {
            self.target_reason(self.session.document(), false)
        })
    }

    /// 「発音位置を直す」。
    pub(super) fn edit_onsets_availability(&self) -> Availability {
        Availability::when(self.onset_edit_available(), || {
            self.target_reason(self.session.document(), true)
        })
    }

    /// 揺れとふらつきのスライダー。 `has_reference` は、値を出す基準の音符があるか (倍率を変える音符を選んでいるか)。
    pub(super) fn scale_availability(&self, has_reference: bool) -> Availability {
        Availability::when(has_reference, || self.selection_reason())
    }

    // ---- 分割と結合 ----

    /// 「音符を結合」と「結合」。
    pub(super) fn merge_availability(&self) -> Availability {
        Availability::when(self.can_merge_selected_notes(), || {
            let document = self.session.document();
            // 自動か手の値を持つ音符があるトラックは、解析のフレームの値がないと結合の計画を作れない
            let needs_frames = self.target_analysis().is_some_and(|analysis| {
                analysis
                    .phrases
                    .iter()
                    .flat_map(|phrase| phrase.notes())
                    .any(|note| note.timing.quantize.is_some() || note.timing.manual.is_some())
            });
            self.target_reason(document, needs_frames).or_else(|| {
                if self.selected_notes_of_target().is_none() {
                    Some(NO_SELECTION)
                } else if !self.selection.notes.has_connected_run(document) {
                    Some(MERGE_NO_RUN)
                } else {
                    Some(self.merge_refusal().unwrap_or(MERGE_OTHER))
                }
            })
        })
    }

    /// 音符のメニューの「ここで分割」。 `split` は、メニューを開いた位置の分割の計画の対象 (分割できない位置なら `None`)。
    pub(super) fn split_availability(
        &self,
        split: Option<(TrackId, NoteId, SourceFrame)>,
    ) -> Availability {
        let can_split = split.is_some_and(|(track, note, at)| self.can_split_note(track, note, at));
        Availability::when(can_split, || {
            // 音符のメニューは音符の上でだけ開くので、残るのは読み込めていない (か参照切れ) と、位置の理由だけ
            self.target_reason(self.session.document(), true)
                .or(Some(SPLIT_HERE))
        })
    }

    // ---- 選んだ音符の操作 ----

    /// 「音符を無音化」と「無音にする」。
    pub(super) fn mute_availability(&self) -> Availability {
        Availability::when(self.can_set_selected_notes_muted(true), || {
            self.selection_reason().or(Some(ALREADY_MUTED))
        })
    }

    /// 「無音を解除」 (音符のメニューだけ)。
    pub(super) fn unmute_availability(&self) -> Availability {
        Availability::when(self.can_set_selected_notes_muted(false), || {
            Some(NOTHING_MUTED)
        })
    }

    /// 「音符を解析値に戻す」。
    pub(super) fn reset_to_analysis_availability(&self) -> Availability {
        Availability::when(self.can_reset_selected_notes_to_analysis(), || {
            self.selection_reason().or(Some(NOTHING_TO_RESET))
        })
    }

    /// 「後ろのつながった音符も選ぶ」 (音符のメニューだけ)。
    pub(super) fn select_connected_availability(&self) -> Availability {
        let connected = self
            .selection
            .notes
            .connected_after(self.session.document());
        Availability::when(!connected.is_empty(), || Some(NOTHING_CONNECTED))
    }

    /// 「音高を元に戻す」 (音符のメニューだけ)。 `has_manual_center` は、選んだ音符のどれかが中心音高の手の値を持つか。
    pub(super) fn reset_pitch_availability(&self, has_manual_center: bool) -> Availability {
        Availability::when(has_manual_center, || Some(NOTHING_PITCH))
    }

    /// 「タイミングを元に戻す」 (音符のメニューだけ)。
    pub(super) fn reset_timing_availability(&self) -> Availability {
        Availability::when(self.can_reset_selected_timings(), || Some(NOTHING_TIMING))
    }

    /// 「描いたカーブを消す」 (音符のメニューだけ)。
    pub(super) fn clear_curves_availability(&self) -> Availability {
        Availability::when(self.can_clear_selected_curves(), || Some(NOTHING_CURVE))
    }

    /// 「選択を補正」。
    pub(super) fn apply_to_selection_availability(&self) -> Availability {
        Availability::when(self.can_apply_correction_to_selected_notes(), || {
            self.selection_reason()
        })
        .and_quiet(!self.flow.closing)
    }

    /// 「選択の補正を消す」。
    pub(super) fn clear_selection_correction_availability(&self) -> Availability {
        Availability::when(self.can_clear_correction_of_selected_notes(), || {
            self.selection_reason().or(Some(NOTHING_TO_CLEAR_SELECTED))
        })
        .and_quiet(!self.flow.closing)
    }

    // ---- 全体にかける補正 ----

    /// 全体にかける操作の理由。 最後に commit した版のすべての歌ってみたボーカルで、ボーカルなし、解析中、未解析、
    /// 音符なしの順に見る。 解析中から後は、どのボーカルにも音符がないときだけ当てはまる。
    fn all_vocals_reason(&self) -> Option<&'static str> {
        let vocals: Vec<&Track> = self
            .session
            .committed_document()
            .tracks()
            .iter()
            .map(|track| track.as_ref())
            .filter(|track| track.role == TrackRole::CoverVocal)
            .collect();
        if vocals.is_empty() {
            return Some(NO_VOCAL);
        }
        if vocals
            .iter()
            .any(|track| has_notes(track.analysis.as_ref()))
        {
            return None;
        }
        if vocals
            .iter()
            .any(|track| self.session.analysis_running(track.id))
        {
            return Some(ANALYZING);
        }
        let mut unanalyzed = vocals
            .iter()
            .filter(|track| track.analysis.is_none())
            .peekable();
        if unanalyzed.peek().is_some() {
            return Some(if unanalyzed.all(|track| self.is_missing(track)) {
                SOURCE_MISSING
            } else {
                NOT_ANALYZED
            });
        }
        Some(NO_NOTES)
    }

    /// 「ボーカルを自動補正」と ①-3 の `補正する`。 補正するものがないときの理由を、両方の強さが `しない` のときの理由より
    /// 先に出す。
    pub(super) fn apply_correction_availability(&self) -> Availability {
        let has_notes = self.correction_enabled().0;
        Availability::when(has_notes && !self.all_strengths_off(), || {
            if has_notes {
                Some(BOTH_STRENGTHS_OFF)
            } else {
                self.all_vocals_reason()
            }
        })
    }

    /// 「手で直した音符も補正する…」。 ドラッグの間は、理由を出さずに無効にする。
    pub(super) fn overwrite_manual_availability(&self) -> Availability {
        let has_manual = overwritable_note_count(self.session.committed_document()) >= 1;
        Availability::when(has_manual, || {
            self.all_vocals_reason().or(Some(NOTHING_MANUAL))
        })
        .and_quiet(!self.session.in_transaction())
    }

    /// 「補正を取り消す」と ①-3 の `補正を取り消す`。
    pub(super) fn clear_correction_availability(&self) -> Availability {
        Availability::when(self.correction_enabled().1, || Some(NOTHING_TO_CLEAR))
    }

    // ---- 解析 ----

    /// 「テンポとキーを解析し直す」と ①-1 の `テンポとキーを判定する`。
    pub(super) fn karaoke_analysis_availability(&self) -> Availability {
        Availability::when(self.session.can_start_karaoke_analysis(), || {
            let Some(karaoke) = self.session.committed_document().used_karaoke() else {
                return Some(NO_KARAOKE);
            };
            if self.is_missing(karaoke) {
                return Some(KARAOKE_SOURCE_MISSING);
            }
            self.session.karaoke_analysis_percent().map(|_| JUDGING)
        })
    }

    /// 「音符を解析し直す」と ①-2 の `音符に分ける`。 解析中は、音符の有無を問わない。
    pub(super) fn reanalyze_notes_availability(&self) -> Availability {
        let document = self.session.committed_document();
        let target = vocal_editor_target(self.selection.track, document);
        Availability::when(
            target.is_some_and(|track| self.session.can_start_analysis(track)),
            || {
                let Some(track) = target.and_then(|target| track_of(document, target)) else {
                    return Some(NO_VOCAL);
                };
                if self.is_missing(track) {
                    return Some(SOURCE_MISSING);
                }
                self.session.analysis_running(track.id).then_some(ANALYZING)
            },
        )
    }

    /// 「お手本の音符を解析し直す」の対象。 選んでいるトラックがオリジナルボーカルならそれ、そうでなければ使うお手本。
    /// 最後に commit した版で見る。
    pub(super) fn reference_target(&self) -> Option<&Track> {
        let document = self.session.committed_document();
        let selected = self.selection.track;
        document
            .tracks()
            .iter()
            .map(|track| track.as_ref())
            .find(|track| track.role == TrackRole::OriginalVocal && Some(track.id) == selected)
            .or_else(|| used_reference_vocal(document, self.session.registry()))
    }

    /// 「お手本の音符を解析し直す」。
    pub(super) fn reanalyze_reference_availability(&self) -> Availability {
        self.reference_availability(self.reference_target())
    }

    /// お手本 `target` の解析を始められるか。 「お手本の音符を解析し直す」と ②-1 の `音符に分ける` で使う。 理由は、対象なし、
    /// 参照切れ、解析中の順に見る (f228)。 参照切れの文は `missing_hint` で選ぶ (f229)。
    pub(super) fn reference_availability(&self, target: Option<&Track>) -> Availability {
        Availability::when(
            target.is_some_and(|track| self.session.can_start_analysis(track.id)),
            || {
                let Some(track) = target else {
                    return Some(self.no_reference_reason());
                };
                if self.is_missing(track) {
                    return Some(self.missing_hint(&track.source));
                }
                self.session.analysis_running(track.id).then_some(ANALYZING)
            },
        )
    }

    /// オリジナルボーカルがないときの理由。 分離に対応しない Windows では、オリジナル音源があっても分離できない。
    fn no_reference_reason(&self) -> &'static str {
        if !self.separation_supported() {
            NO_ORIGINAL_VOCAL
        } else if self.separation_target().is_some() {
            NO_SEPARATED_VOCAL
        } else {
            NO_ORIGINAL_OR_VOCAL
        }
    }

    /// 「ボーカルを分離し直す」と ②-1 の `ボーカルを分離する`。 理由は、対応しない Windows、対象なし、参照切れ、分離中の順に見る (f226)。
    pub(super) fn separation_availability(&self) -> Availability {
        let reason = if !self.separation_supported() {
            Some(UNSUPPORTED_WINDOWS)
        } else {
            match self.separation_target() {
                None => Some(NO_ORIGINAL),
                Some(track) if self.is_missing(track) => Some(SOURCE_MISSING),
                Some(_) => self.session.separation_status().map(|_| SEPARATING),
            }
        };
        Availability::when(reason.is_none(), || reason)
    }

    /// 「歌い出しの位置を解析し直す」と ①-2 の `歌い出しを合わせる`・`もう一度試す`。 `target` は、探索するボーカル。
    pub(super) fn vocal_alignment_availability(&self, target: Option<TrackId>) -> Availability {
        Availability::when(
            target.is_some_and(|track| self.session.can_start_vocal_alignment(track)),
            || {
                let document = self.session.committed_document();
                let Some(track) = target.and_then(|target| track_of(document, target)) else {
                    return Some(NO_VOCAL);
                };
                let Some(karaoke) = document.used_karaoke() else {
                    return Some(NO_KARAOKE);
                };
                if self.is_missing(karaoke) {
                    return Some(KARAOKE_SOURCE_MISSING);
                }
                if !has_notes(track.analysis.as_ref()) && self.session.analysis_running(track.id) {
                    return Some(ANALYZING);
                }
                if self.session.vocal_alignment_percent(track.id).is_some() {
                    return Some(SEARCHING);
                }
                track.analysis.is_none().then(|| {
                    if self.is_missing(track) {
                        SOURCE_MISSING
                    } else {
                        NOT_ANALYZED
                    }
                })
            },
        )
    }
}
