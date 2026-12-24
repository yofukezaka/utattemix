//! トラックごとの時間マップの置き場。 再生の計画と画面 (`Session::time_map`) が同じものを引く。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use vox_model::{
    AnalysisFrames, AnalysisHash, FrameCount, NoteId, Phrase, SourceHash, SourceRange, TimeMap,
    TimeMapInput, TimeMapParams, TimingLayers, Track, TrackId, VocalAnalysis, resolve_time_map,
};

/// 時間マップを決める音符の値 (識別子、`src`、`timing`)。
type NoteTiming = (NoteId, SourceRange, TimingLayers);

/// 時間マップと、それを決めた入力。
struct TimeMapMemo {
    source: SourceHash,
    analysis: AnalysisHash,
    has_frames: bool,
    source_len: FrameCount,
    sample_rate: u32,
    /// 時間マップを決めた音符を持つフレーズ。 持っている間は中身が変わらないので、同じ `Arc` なら音符の値を比べずに済む。
    phrases: Vec<Arc<Phrase>>,
    map: Arc<TimeMap>,
}

/// トラックごとに、最後に求めた時間マップを 1 つ持つ。 再生の計画と画面が共有する。
///
/// 画面は `&self` のメソッドから入力の出来事ごとに引くので、内部可変にする。
#[derive(Default)]
pub(crate) struct TimeMapStore {
    memos: RefCell<HashMap<TrackId, TimeMapMemo>>,
}

impl TimeMapStore {
    /// トラック `track` の時間マップ。 前に引いたときと入力が同じなら、同じ `Arc` を返す (音高のドラッグの間などに
    /// 求め直さないように。 再生の計画がレンダリングのキーを使い回す条件でもある)。 `frames` は `analysis.frames` が
    /// 指す値で、`source_len` と `sample_rate` は音源 `source` のもの。
    pub(crate) fn get(
        &self,
        track: TrackId,
        source: SourceHash,
        analysis: &VocalAnalysis,
        frames: Option<&AnalysisFrames>,
        source_len: FrameCount,
        sample_rate: u32,
    ) -> Arc<TimeMap> {
        let has_frames = frames.is_some();
        // 借用は引き当てと置き換えの間だけにする (時間マップを求める間は持たない)
        if let Some(memo) = self.memos.borrow_mut().get_mut(&track)
            && memo.source == source
            && memo.analysis == analysis.frames
            && memo.has_frames == has_frames
            && memo.source_len == source_len
            && memo.sample_rate == sample_rate
            && memo.has_notes_of(&analysis.phrases)
        {
            return Arc::clone(&memo.map);
        }
        let map = Arc::new(resolve_time_map(&TimeMapInput {
            phrases: &analysis.phrases,
            frames,
            source_len,
            sample_rate,
            params: &TimeMapParams::default(),
        }));
        let memo = TimeMapMemo {
            source,
            analysis: analysis.frames,
            has_frames,
            source_len,
            sample_rate,
            phrases: analysis.phrases.clone(),
            map: Arc::clone(&map),
        };
        self.memos.borrow_mut().insert(track, memo);
        map
    }

    /// `tracks` にないトラックの結果を捨てる。
    pub(crate) fn retain(&self, tracks: &[Arc<Track>]) {
        self.memos
            .borrow_mut()
            .retain(|id, _| tracks.iter().any(|track| track.id == *id));
    }
}

impl TimeMapMemo {
    /// `phrases` の音符の値が、覚えているフレーズの音符の値と同じか。 フレーズの `Arc` がすべて同じなら値を比べない。
    /// `Arc` が違って値が同じなら、次に比べずに済むように `phrases` を覚え直す。
    fn has_notes_of(&mut self, phrases: &[Arc<Phrase>]) -> bool {
        let same_phrases = self.phrases.len() == phrases.len()
            && self
                .phrases
                .iter()
                .zip(phrases)
                .all(|(before, after)| Arc::ptr_eq(before, after));
        if same_phrases {
            return true;
        }
        if !note_timings(phrases).eq(note_timings(&self.phrases)) {
            return false;
        }
        self.phrases = phrases.to_vec();
        true
    }
}

fn note_timings(phrases: &[Arc<Phrase>]) -> impl Iterator<Item = NoteTiming> {
    phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .map(|note| (note.id, note.src, note.timing))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_model::{
        AnalysisHash, Document, FrameCount, FrameOffset, NoteId, Phrase, SourceFrame, SourceHash,
        TimeMap, TrackId, TrackRole, VocalAnalysis,
    };

    use super::TimeMapStore;
    use crate::render_playback_tests::{Rig, analysis_frames_with, phrases_with};
    use crate::test_support::TempDir;
    use crate::timed_playback_tests::{marked, moved, quantized};
    use crate::{Command, Session};

    /// 音符を動かさないときの、解決した後の音符の (開始, 長さ)。
    const AT_SOURCE: [(i64, u64); 6] = [
        (4_800, 4_800),
        (9_600, 4_800),
        (19_200, 4_800),
        (24_000, 4_800),
        (33_600, 4_800),
        (38_400, 4_800),
    ];

    /// 音符 4 の長さを +480 (10 ms) にしたときの (開始, 長さ)。 音符 4 の後ろの間 (28800..33600。 100 ms) が
    /// 480 縮むだけで、ほかの音符は動かない。
    const NOTE_4_EXTENDED: [(i64, u64); 6] = [
        (4_800, 4_800),
        (9_600, 4_800),
        (19_200, 4_800),
        (24_000, 5_280),
        (33_600, 4_800),
        (38_400, 4_800),
    ];

    fn note_4_extended() -> Vec<Arc<Phrase>> {
        phrases_with(moved(&[(4, 0, 480)]))
    }

    fn spans(session: &Session, track: TrackId) -> Option<Vec<(i64, u64)>> {
        session.time_map(track).map(|map| {
            map.notes()
                .iter()
                .map(|note| (note.span.start.0, note.span.len.0))
                .collect()
        })
    }

    fn has_time_edit(session: &Session, track: TrackId) -> Option<bool> {
        session.time_map(track).map(|map| map.has_time_edit())
    }

    /// 両方があって、同じ `Arc`。
    fn same(before: &Option<Arc<TimeMap>>, after: &Option<Arc<TimeMap>>) -> bool {
        matches!((before, after), (Some(before), Some(after)) if Arc::ptr_eq(before, after))
    }

    /// 両方があって、別の `Arc`。
    fn replaced(before: &Option<Arc<TimeMap>>, after: &Option<Arc<TimeMap>>) -> bool {
        matches!((before, after), (Some(before), Some(after)) if !Arc::ptr_eq(before, after))
    }

    /// 今の版の、`rig` のトラックの解析結果を、解析のフレームの値 `analysis` と `phrases` にした版。
    fn with_analysis(rig: &Rig, analysis: AnalysisHash, phrases: Vec<Arc<Phrase>>) -> Document {
        rig.loaded
            .session
            .document()
            .with_track_analysis(
                rig.loaded.track,
                Some(VocalAnalysis {
                    frames: analysis,
                    phrases,
                    next_note_id: NoteId(100),
                }),
            )
            .expect("トラックがある")
    }

    #[test]
    fn w8_the_session_map_is_identity_without_frames() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;

        // セッションにないハッシュ: フレームの値がない
        rig.show_analysis(AnalysisHash([9; 32]), note_4_extended());

        assert_eq!(has_time_edit(&rig.loaded.session, track), Some(false));
        assert_eq!(spans(&rig.loaded.session, track), Some(AT_SOURCE.to_vec()));

        // 同じ音符でも、フレームの値があれば時間の編集になる
        rig.show(note_4_extended());
        assert_eq!(has_time_edit(&rig.loaded.session, track), Some(true));
        assert_eq!(
            spans(&rig.loaded.session, track),
            Some(NOTE_4_EXTENDED.to_vec())
        );
    }

    #[test]
    fn w8_a_transaction_uses_the_draft_map() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;
        rig.show(phrases_with(|note| note));
        assert_eq!(spans(&rig.loaded.session, track), Some(AT_SOURCE.to_vec()));
        let draft = with_analysis(&rig, rig.analysis, note_4_extended());

        assert!(rig.loaded.session.begin_transaction());
        rig.loaded.session.set_transaction_draft_for_test(draft);

        assert_eq!(
            spans(&rig.loaded.session, track),
            Some(NOTE_4_EXTENDED.to_vec())
        );

        rig.loaded.session.discard_transaction();

        assert_eq!(spans(&rig.loaded.session, track), Some(AT_SOURCE.to_vec()));
    }

    #[test]
    fn w10_the_map_is_shared_until_notes_or_frames_change() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = marked(&tmp);
        let track = rig.loaded.track;
        let map = |rig: &Rig| rig.loaded.session.time_map(track);
        let planned = |rig: &Rig| rig.loaded.session.playback().time_element_map(track);

        // 再生の計画が先
        rig.show(note_4_extended());
        let first = map(&rig);
        assert!(same(&first, &map(&rig)), "続けて引く");
        assert!(same(&first, &planned(&rig)), "再生の計画と同じ");

        // 同じ値の音符を作り直した版 (フレーズの `Arc` は別)
        rig.show(note_4_extended());
        assert!(same(&first, &map(&rig)), "値が同じ音符");

        assert!(rig.set_center(5, 200.0));
        assert!(same(&first, &map(&rig)), "音高のコマンド");

        assert!(rig.loaded.session.apply(Command::SetOffset {
            track,
            samples: FrameOffset(2_400),
        }));
        assert!(same(&first, &map(&rig)), "開始位置補正のコマンド");

        assert!(rig.loaded.session.begin_transaction());
        rig.loaded.session.update_transaction(Command::SetOffset {
            track,
            samples: FrameOffset(4_800),
        });
        assert!(same(&first, &map(&rig)), "開始位置補正のドラッグ");
        assert!(rig.loaded.session.commit_transaction());
        assert!(same(&first, &map(&rig)), "開始位置補正のドラッグの確定");

        // 画面が先: 再生に知らせる前に引く
        let old = Arc::clone(rig.loaded.session.document());
        let new = with_analysis(&rig, rig.analysis, phrases_with(moved(&[(4, 0, 960)])));
        rig.loaded.session.push_version_for_test(new.clone());
        let timing = map(&rig);
        assert!(replaced(&first, &timing), "timing が変わる");
        rig.loaded.session.notify_playback_for_test(&old, &new);
        assert!(
            same(&timing, &planned(&rig)),
            "画面が先でも再生の計画と同じ"
        );
        assert!(same(&timing, &map(&rig)), "再生の計画の後");

        // 解析のフレームの値が変わる
        let other = rig
            .loaded
            .session
            .insert_analysis_frames(analysis_frames_with(0.25));
        rig.show_analysis(other, phrases_with(moved(&[(4, 0, 960)])));
        assert!(replaced(&timing, &map(&rig)), "解析のフレームの値が変わる");
    }

    #[test]
    fn w10_the_map_is_recomputed_when_the_frames_arrive() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;
        let frames = analysis_frames_with(0.25);
        let hash = vox_io::analysis_hash(&vox_io::encode_analysis_frames(&frames));
        rig.show_analysis(hash, note_4_extended());
        assert_eq!(has_time_edit(&rig.loaded.session, track), Some(false));

        assert_eq!(rig.loaded.session.insert_analysis_frames(frames), hash);

        assert_eq!(has_time_edit(&rig.loaded.session, track), Some(true));
    }

    #[test]
    fn the_map_is_recomputed_when_only_a_quantize_changes() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;
        rig.show(phrases_with(|note| note));
        let plain = rig.loaded.session.time_map(track);
        assert_eq!(spans(&rig.loaded.session, track), Some(AT_SOURCE.to_vec()));

        // `note_4_extended` と同じ値を、自動の値に持つ
        rig.show(phrases_with(quantized(&[(4, 0, 480)])));
        let extended = rig.loaded.session.time_map(track);

        assert!(replaced(&plain, &extended));
        assert_eq!(
            spans(&rig.loaded.session, track),
            Some(NOTE_4_EXTENDED.to_vec())
        );

        // 値を変えると、また作り直す
        rig.show(phrases_with(quantized(&[(4, 0, 960)])));
        assert!(replaced(&extended, &rig.loaded.session.time_map(track)));
        assert_eq!(
            spans(&rig.loaded.session, track).map(|spans| spans[3]),
            Some((24_000, 5_760))
        );
    }

    #[test]
    fn the_map_follows_split_and_undo() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;
        rig.show(note_4_extended());
        assert_eq!(
            spans(&rig.loaded.session, track),
            Some(NOTE_4_EXTENDED.to_vec())
        );

        assert!(rig.loaded.session.apply(Command::SplitNote {
            track,
            note: NoteId(3),
            at: SourceFrame(21_600),
            timings: None,
            quantizes: None,
            settled: Vec::new(),
        }));

        assert_eq!(
            spans(&rig.loaded.session, track),
            Some(vec![
                (4_800, 4_800),
                (9_600, 4_800),
                (19_200, 2_400),
                (21_600, 2_400),
                (24_000, 5_280),
                (33_600, 4_800),
                (38_400, 4_800),
            ])
        );

        assert!(rig.loaded.session.undo());

        assert_eq!(
            spans(&rig.loaded.session, track),
            Some(NOTE_4_EXTENDED.to_vec())
        );
    }

    #[test]
    fn a_removed_track_leaves_the_store() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;
        rig.show(note_4_extended());
        let before = rig.loaded.session.time_map(track);
        assert!(before.is_some());

        assert!(rig.loaded.session.apply(Command::RemoveTrack { track }));
        assert!(rig.loaded.session.time_map(track).is_none());
        assert!(rig.loaded.session.undo());

        // 戻ったトラックの値は削除の前と同じ。 置き場に残っていれば同じ `Arc` になる
        assert!(replaced(&before, &rig.loaded.session.time_map(track)));
    }

    #[test]
    fn missing_inputs_give_no_map() {
        let tmp = TempDir::new("time-map-store");
        let mut rig = Rig::new(&tmp);
        let track = rig.loaded.track;

        assert!(
            rig.loaded.session.time_map(track).is_none(),
            "解析結果がない"
        );
        rig.show(note_4_extended());
        assert!(rig.loaded.session.time_map(track).is_some(), "前提");
        assert!(
            rig.loaded.session.time_map(TrackId(999)).is_none(),
            "ないトラック"
        );

        // 音源の登録がないトラック
        let document = rig.loaded.session.document();
        let unknown = document.next_track_id();
        let analysis = document.tracks()[0].analysis.clone();
        let new = document
            .with_track_added(
                TrackRole::CoverVocal,
                SourceHash([7; 32]),
                "unknown".to_owned(),
            )
            .with_track_analysis(unknown, analysis)
            .expect("加えたトラックがある");
        rig.loaded.session.push_version_for_test(new);
        assert!(
            rig.loaded.session.time_map(unknown).is_none(),
            "音源の登録がない"
        );
    }

    #[test]
    fn the_store_recomputes_when_the_last_phrase_is_removed() {
        let store = TimeMapStore::default();
        let whole = VocalAnalysis {
            frames: AnalysisHash([2; 32]),
            phrases: phrases_with(|note| note),
            next_note_id: NoteId(100),
        };
        // 末尾のフレーズを除く。 残りのフレーズは同じ `Arc`
        let mut shorter = whole.clone();
        shorter.phrases.pop();
        let note_count = |analysis: &VocalAnalysis| {
            store
                .get(
                    TrackId(1),
                    SourceHash([1; 32]),
                    analysis,
                    None,
                    FrameCount(48_000),
                    48_000,
                )
                .notes()
                .len()
        };

        assert_eq!(note_count(&whole), 6);
        assert_eq!(note_count(&shorter), 4);
    }

    #[test]
    fn the_store_recomputes_when_an_input_changes() {
        let store = TimeMapStore::default();
        let analysis = |frames: u8| VocalAnalysis {
            frames: AnalysisHash([frames; 32]),
            phrases: phrases_with(|note| note),
            next_note_id: NoteId(100),
        };
        let first_analysis = analysis(2);
        let get = |track: u64, source: u8, analysis: &VocalAnalysis, len: u64, rate: u32| {
            Some(store.get(
                TrackId(track),
                SourceHash([source; 32]),
                analysis,
                None,
                FrameCount(len),
                rate,
            ))
        };
        let base = || get(1, 1, &first_analysis, 48_000, 48_000);

        let first = base();
        // ほかのトラックを引いても、残る
        assert!(get(2, 1, &first_analysis, 48_000, 48_000).is_some());
        assert!(same(&first, &base()), "同じ入力");

        let before = base();
        assert!(
            replaced(&before, &get(1, 2, &first_analysis, 48_000, 48_000)),
            "音源"
        );
        let before = base();
        assert!(
            replaced(&before, &get(1, 1, &analysis(3), 48_000, 48_000)),
            "解析のフレームの値のハッシュ"
        );
        let before = base();
        assert!(
            replaced(&before, &get(1, 1, &first_analysis, 47_000, 48_000)),
            "長さ"
        );
        let before = base();
        assert!(
            replaced(&before, &get(1, 1, &first_analysis, 48_000, 44_100)),
            "サンプルレート"
        );
    }
}
