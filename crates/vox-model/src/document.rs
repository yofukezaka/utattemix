//! 不変のドキュメント。

use std::sync::Arc;

use crate::{
    AutoPitchRecord, Estimated, FrameCount, FrameOffset, KeyChoice, MusicalKey, NoteMatches,
    Phrase, Seconds, SongKey, SongMap, SongTempo, SourceHash, TempoMap, TempoOrigin, TempoSections,
    Track, TrackId, TrackKey, TrackRole, TransposeSemitones, VocalAnalysis,
};

#[cfg(test)]
thread_local! {
    /// テストのときだけ。 `same_content` がフレーズの値を比べた回数。
    static PHRASE_VALUE_COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// プロジェクトの編集状態を表す不変の値。変更は新しい版を作る。
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    tracks: Vec<Arc<Track>>,
    next_track_id: TrackId,
    song_key: SongKey,
    auto_pitch: Option<AutoPitchRecord>,
    /// テンポの起点は、カラオケがあれば使うカラオケ、なければ固定の秒。 トラックを増減する関数がこれを保つ。
    tempo: SongTempo,
    /// 判定値を得たときに使ったカラオケ。
    analyzed_karaoke: Option<TrackId>,
    /// 移調量の手の値。 自動の値は持たない。
    transpose_semitones: Option<TransposeSemitones>,
    /// 曲の時間の対応。 曲のハッシュの順で、曲ごとに高々 1 つ。
    song_maps: Vec<SongMap>,
}

impl Document {
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            next_track_id: TrackId(1),
            song_key: SongKey::default(),
            auto_pitch: None,
            tempo: SongTempo::default(),
            analyzed_karaoke: None,
            transpose_semitones: None,
            song_maps: Vec::new(),
        }
    }

    /// 保存したプロジェクトを読み込むときの組み立て。 トラックの並びと次に振る識別子をそのまま持つ。
    /// 呼び出し側が、識別子が 1 以上で重ならないこと、`next_track_id` が最大の識別子より大きいことを確かめておく。
    /// テンポの起点は使うカラオケ (なければ固定の 0 秒)、キー・テンポ・判定に使ったカラオケ・補正の記録・移調量の手の値・
    /// 曲の時間の対応は既定値にする。
    pub fn from_parts(tracks: Vec<Arc<Track>>, next_track_id: TrackId) -> Document {
        let mut doc = Document {
            tracks,
            next_track_id,
            ..Document::new()
        };
        if let Some(id) = doc.used_karaoke().map(|track| track.id) {
            doc.tempo.origin = TempoOrigin::Track(id);
        }
        doc
    }

    pub fn tracks(&self) -> &[Arc<Track>] {
        &self.tracks
    }

    pub fn next_track_id(&self) -> TrackId {
        self.next_track_id
    }

    /// 曲のキーの有効な値。 未判定と、手で選んだ「キーなし」は `None`。
    pub fn key(&self) -> Option<MusicalKey> {
        self.song_key.effective()
    }

    /// 曲のキーの判定値と手の値。
    pub fn song_key(&self) -> &SongKey {
        &self.song_key
    }

    /// 曲のキーを `key` に置き換えた新しい版を返す。
    pub fn with_song_key(&self, key: SongKey) -> Document {
        Document {
            song_key: key,
            ..self.clone()
        }
    }

    pub fn tempo(&self) -> &SongTempo {
        &self.tempo
    }

    /// テンポを `tempo` に置き換えた新しい版を返す。 起点は呼び出し側が保つ。
    pub fn with_tempo(&self, tempo: SongTempo) -> Document {
        Document {
            tempo,
            ..self.clone()
        }
    }

    /// 有効な区切りの列と起点。 有効な値がなければ `None`。
    pub fn tempo_map(&self) -> Option<TempoMap> {
        self.tempo.layers.effective().map(|sections| TempoMap {
            origin: self.tempo.origin,
            sections: sections.clone(),
        })
    }

    /// 判定値を得たときに使ったカラオケ。
    pub fn analyzed_karaoke(&self) -> Option<TrackId> {
        self.analyzed_karaoke
    }

    /// 判定に使ったカラオケを `id` に置き換えた新しい版を返す。
    pub fn with_analyzed_karaoke(&self, id: Option<TrackId>) -> Document {
        Document {
            analyzed_karaoke: id,
            ..self.clone()
        }
    }

    /// テンポとキーの判定と起点に使うカラオケ。 カラオケのうち `TrackId` が最小のもの。
    pub fn used_karaoke(&self) -> Option<&Arc<Track>> {
        self.tracks
            .iter()
            .filter(|track| track.role == TrackRole::Karaoke)
            .min_by_key(|track| track.id)
    }

    /// 自動補正の記録。 補正していなければ `None`。
    pub fn auto_pitch(&self) -> Option<&AutoPitchRecord> {
        self.auto_pitch.as_ref()
    }

    /// 曲のキーの手の値を `key` (`None` は「キーなし」) にした新しい版を返す。 判定値は残す。
    /// トラックの `Arc` はすべて共有し、補正の記録は変えない。
    pub fn with_key(&self, key: Option<MusicalKey>) -> Document {
        self.with_song_key(SongKey {
            manual: Some(KeyChoice::from(key)),
            ..self.song_key
        })
    }

    /// 自動ピッチ補正の記録を `record` に置き換えた新しい版を返す。 トラックの `Arc` はすべて共有し、キーは変えない。
    pub fn with_auto_pitch(&self, record: Option<AutoPitchRecord>) -> Document {
        Document {
            auto_pitch: record,
            ..self.clone()
        }
    }

    /// 移調量の手の値。 手で決めていなければ `None`。
    pub fn transpose_semitones(&self) -> Option<TransposeSemitones> {
        self.transpose_semitones
    }

    /// 移調量の手の値を `semitones` に置き換えた新しい版を返す。 トラックの `Arc` はすべて共有する。
    pub fn with_transpose_semitones(&self, semitones: Option<TransposeSemitones>) -> Document {
        Document {
            transpose_semitones: semitones,
            ..self.clone()
        }
    }

    /// 曲の時間の対応。 曲のハッシュの順で、曲ごとに高々 1 つ。
    pub fn song_maps(&self) -> &[SongMap] {
        &self.song_maps
    }

    /// 曲 `song` の対応。 なければ `None`。
    pub fn song_map(&self, song: &SourceHash) -> Option<&SongMap> {
        self.song_maps.iter().find(|map| map.song() == *song)
    }

    /// `map` を置いた新しい版を返す。 同じ曲の対応があれば置き換える。
    pub fn with_song_map(&self, map: SongMap) -> Document {
        let mut song_maps = self.song_maps.clone();
        match song_maps.binary_search_by_key(&map.song(), SongMap::song) {
            Ok(position) => song_maps[position] = map,
            Err(position) => song_maps.insert(position, map),
        }
        Document {
            song_maps,
            ..self.clone()
        }
    }

    /// 曲 `song` の対応を取り除いた新しい版を返す。 なければ同じ内容の版になる。
    pub fn without_song_map(&self, song: &SourceHash) -> Document {
        let mut song_maps = self.song_maps.clone();
        song_maps.retain(|map| map.song() != *song);
        Document {
            song_maps,
            ..self.clone()
        }
    }

    /// トラックを末尾に加えた新しい版を返す。既存のトラックの `Arc` は共有する。
    /// ほかにカラオケがない状態でカラオケを加えると、テンポの起点をそのトラックにする (出力上の時刻は変えない)。
    /// オリジナルのトラック (`TrackRole::is_original`) はミュートを ON にして加える。 ミュートを当てるのは新しく
    /// 加えるときだけで、開く・移行・Undo はここを通らず、持っている値を変えない。
    pub fn with_track_added(&self, role: TrackRole, source: SourceHash, name: String) -> Document {
        let track = Track {
            id: self.next_track_id,
            role,
            source,
            name,
            volume_db: 0.0,
            pan: 0.0,
            fade_in: FrameCount(0),
            fade_out: FrameCount(0),
            mute: role.is_original(),
            solo: false,
            visible: true,
            offset: FrameOffset(0),
            offset_by_hand: false,
            follows_original: true,
            key: TrackKey::default(),
            note_matches: NoteMatches::default(),
            analysis: None,
        };
        let mut tempo = self.tempo.clone();
        if role == TrackRole::Karaoke
            && self.used_karaoke().is_none()
            && let TempoOrigin::Fixed(fixed) = tempo.origin
        {
            // 加えるカラオケの開始位置補正は 0 なので、固定の秒がそのまま差になる。
            tempo.origin = TempoOrigin::Track(track.id);
            // ずらせないのは、区切りの始まりが丸めで並ぶほど近いときだけ。 その場合は時刻を変えない。
            if let Some(layers) = shifted_layers(&tempo.layers, fixed) {
                tempo.layers = layers;
            }
        }
        let mut tracks = self.tracks.clone();
        tracks.push(Arc::new(track));
        Document {
            tracks,
            next_track_id: TrackId(self.next_track_id.0 + 1),
            tempo,
            ..self.clone()
        }
    }

    /// 識別子 `id` のトラックを取り除いた新しい版を返す。 `next_track_id` は変えない (識別子を再利用しない)。
    /// テンポの起点のカラオケを取り除くときは、出力上の時刻が変わらないように起点を移す。 別のカラオケが残れば
    /// 新しい使うカラオケに、残らなければ取り除くカラオケの開始位置補正の秒で固定する。 `offset_seconds` は
    /// トラックの開始位置補正の秒で、起点のカラオケを取り除くときだけ使う。
    ///
    /// そのトラックがないか、必要な秒が求められなければ `None`。
    pub fn with_track_removed(
        &self,
        id: TrackId,
        offset_seconds: impl Fn(&Track) -> Option<Seconds>,
    ) -> Option<Document> {
        let position = self.tracks.iter().position(|track| track.id == id)?;
        let mut tracks = self.tracks.clone();
        let removed = tracks.remove(position);
        let mut doc = Document {
            tracks,
            ..self.clone()
        };
        if self.tempo.origin != TempoOrigin::Track(id) {
            return Some(doc);
        }
        let old = offset_seconds(&removed)?;
        match doc.used_karaoke().map(Arc::clone) {
            Some(karaoke) => {
                let new = offset_seconds(&karaoke)?;
                doc.tempo.layers = shifted_layers(&self.tempo.layers, Seconds(old.0 - new.0))?;
                doc.tempo.origin = TempoOrigin::Track(karaoke.id);
            }
            None => doc.tempo.origin = TempoOrigin::Fixed(old),
        }
        Some(doc)
    }

    /// `track` と同じ識別子のトラックを `track` に置き換えた新しい版を返す (並びの位置は変えない)。
    /// そのトラックがなければ `None`。
    pub fn with_track_replaced(&self, track: Track) -> Option<Document> {
        let position = self.tracks.iter().position(|old| old.id == track.id)?;
        let mut tracks = self.tracks.clone();
        tracks[position] = Arc::new(track);
        Some(Document {
            tracks,
            ..self.clone()
        })
    }

    /// 識別子 `id` のトラックの解析結果を `analysis` に置き換えた新しい版を返す。
    /// ほかのトラックの `Arc` と、渡された `VocalAnalysis` のフレーズの `Arc` は共有する。
    /// そのトラックがなければ `None`。
    pub fn with_track_analysis(
        &self,
        id: TrackId,
        analysis: Option<VocalAnalysis>,
    ) -> Option<Document> {
        let track = self.tracks.iter().find(|track| track.id == id)?;
        let mut replaced = (**track).clone();
        replaced.analysis = analysis;
        self.with_track_replaced(replaced)
    }

    /// トラック `id` の音符を指す行を、自分の側 (`id` の表) と相手の側 (ほかの表の `reference == id` の行) から除いた版。
    /// 変わらないトラックの `Arc` は共有する。
    pub fn without_matches_of(&self, id: TrackId) -> Document {
        let tracks = self
            .tracks
            .iter()
            .map(|track| {
                let matches = track
                    .note_matches
                    .filtered(|row| track.id != id && row.reference != id);
                if matches == track.note_matches {
                    return Arc::clone(track);
                }
                let mut replaced = Track::clone(track);
                replaced.note_matches = matches;
                Arc::new(replaced)
            })
            .collect();
        Document {
            tracks,
            ..self.clone()
        }
    }

    /// `other` と値が等しいか。 `==` と同じ結果を返す。
    ///
    /// トラックと、解析結果の中のフレーズは、`Arc` のポインタが同じならその中を比べずに等しいとする。
    /// ポインタが違うときは値で比べる (短絡は等しいときの近道だけ)。 ポインタが同じなら等しいと言えるのは、
    /// ドキュメントの浮動小数点の値がどれも有限で、有限なら `x == x` だから。
    /// ドラッグの更新で毎回、変わっていないトラックとフレーズの全音符を比べないために使う。
    ///
    /// ポインタが同じなら同じ実体なので、等しいとする方が呼び出し側にとって正しい (`==` が NaN で偽になるのは、
    /// 同じ実体を「違う」と言う誤りになる)。 有限でない値を持つ項目をドキュメントに足すときは、この前提を見直す。
    pub fn same_content(&self, other: &Document) -> bool {
        // 項目を足したら、ここで受け取る形が合わなくなり、比べ漏れをコンパイルで知らせる。
        let Document {
            tracks,
            next_track_id,
            song_key,
            auto_pitch,
            tempo,
            analyzed_karaoke,
            transpose_semitones,
            song_maps,
        } = self;
        *next_track_id == other.next_track_id
            && *song_key == other.song_key
            && *auto_pitch == other.auto_pitch
            && *tempo == other.tempo
            && *analyzed_karaoke == other.analyzed_karaoke
            && *transpose_semitones == other.transpose_semitones
            && *song_maps == other.song_maps
            && tracks.len() == other.tracks.len()
            && tracks
                .iter()
                .zip(&other.tracks)
                .all(|(left, right)| Arc::ptr_eq(left, right) || same_track_content(left, right))
    }
}

/// 2 つの層の区切りを `delta` 秒ずらした版。 ずらした列が区切りの条件を満たさない層があれば `None`。
fn shifted_layers(
    layers: &Estimated<TempoSections>,
    delta: Seconds,
) -> Option<Estimated<TempoSections>> {
    let shift = |layer: &Option<TempoSections>| match layer {
        Some(sections) => sections.shifted(delta).map(Some),
        None => Some(None),
    };
    Some(Estimated {
        detected: shift(&layers.detected)?,
        manual: shift(&layers.manual)?,
    })
}

/// `left` と `right` のトラックの値が等しいか (`Track` の `==` と同じ結果)。 解析結果の中のフレーズは `Arc` で短絡する。
fn same_track_content(left: &Track, right: &Track) -> bool {
    // 項目を足したら、ここで受け取る形が合わなくなり、比べ漏れをコンパイルで知らせる。
    let Track {
        id,
        role,
        source,
        name,
        volume_db,
        pan,
        fade_in,
        fade_out,
        mute,
        solo,
        visible,
        offset,
        offset_by_hand,
        follows_original,
        key,
        note_matches,
        analysis,
    } = left;
    *id == right.id
        && *role == right.role
        && *source == right.source
        && *name == right.name
        && *volume_db == right.volume_db
        && *pan == right.pan
        && *fade_in == right.fade_in
        && *fade_out == right.fade_out
        && *mute == right.mute
        && *solo == right.solo
        && *visible == right.visible
        && *offset == right.offset
        && *offset_by_hand == right.offset_by_hand
        && *follows_original == right.follows_original
        && *key == right.key
        && *note_matches == right.note_matches
        && match (analysis, &right.analysis) {
            (Some(left), Some(right)) => same_analysis_content(left, right),
            (None, None) => true,
            _ => false,
        }
}

/// `left` と `right` の解析結果の値が等しいか (`VocalAnalysis` の `==` と同じ結果)。 フレーズは `Arc` で短絡する。
fn same_analysis_content(left: &VocalAnalysis, right: &VocalAnalysis) -> bool {
    // 項目を足したら、ここで受け取る形が合わなくなり、比べ漏れをコンパイルで知らせる。
    let VocalAnalysis {
        frames,
        phrases,
        next_note_id,
    } = left;
    *frames == right.frames
        && *next_note_id == right.next_note_id
        && phrases.len() == right.phrases.len()
        && phrases
            .iter()
            .zip(&right.phrases)
            .all(|(left, right)| Arc::ptr_eq(left, right) || same_phrase_value(left, right))
}

/// フレーズの値を比べる。 テストのときは、比べた回数を数える。
fn same_phrase_value(left: &Phrase, right: &Phrase) -> bool {
    #[cfg(test)]
    PHRASE_VALUE_COMPARISONS.with(|count| count.set(count.get() + 1));
    left == right
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::analysis::fixtures;
    use crate::{
        AnalysisHash, Estimated, KeyChoice, KeyMode, NoteId, NoteMatch, Phrase, SongMapPoint,
        TempoOrigin, TempoSection, TempoSections, TimeSignature, TrackCorrection,
    };

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    #[test]
    fn new_document_has_no_tracks_and_next_id_one() {
        let doc = Document::new();
        assert!(doc.tracks().is_empty());
        assert_eq!(doc.next_track_id(), TrackId(1));
    }

    #[test]
    fn add_three_tracks_assigns_ids_1_2_3_in_append_order() {
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "a".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string())
            .with_track_added(TrackRole::OriginalMix, hash(3), "c".to_string());
        let ids: Vec<u64> = doc.tracks().iter().map(|t| t.id.0).collect();
        assert_eq!(ids, vec![1, 2, 3]);
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["a", "b", "c"]);
        assert_eq!(doc.tracks()[1].role, TrackRole::CoverVocal);
        assert_eq!(doc.tracks()[2].source, hash(3));
        assert_eq!(doc.next_track_id(), TrackId(4));
    }

    #[test]
    fn an_original_karaoke_is_not_the_used_karaoke() {
        let only =
            Document::new().with_track_added(TrackRole::OriginalKaraoke, hash(1), "o".to_string());
        assert!(only.used_karaoke().is_none());
        assert_eq!(only.tempo().origin, TempoOrigin::Fixed(Seconds(0.0)));

        let both = only.with_track_added(TrackRole::Karaoke, hash(2), "k".to_string());
        assert_eq!(both.used_karaoke().map(|track| track.id), Some(TrackId(2)));
    }

    #[test]
    fn add_track_keeps_previous_version_unchanged() {
        let first = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let _second = first.with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string());
        assert_eq!(first.tracks().len(), 1);
        assert_eq!(first.next_track_id(), TrackId(2));
    }

    #[test]
    fn added_track_has_the_default_settings() {
        let doc = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let track = &doc.tracks()[0];
        assert_eq!(track.volume_db.to_bits(), 0.0_f64.to_bits());
        assert_eq!(track.pan.to_bits(), 0.0_f64.to_bits());
        assert_eq!(track.fade_in, FrameCount(0));
        assert_eq!(track.fade_out, FrameCount(0));
        assert!(!track.mute);
        assert!(!track.solo);
        assert!(track.visible);
        assert_eq!(track.offset, FrameOffset(0));
    }

    #[test]
    fn only_an_original_track_is_added_muted() {
        for (role, mute) in [
            (TrackRole::Karaoke, false),
            (TrackRole::OriginalMix, true),
            (TrackRole::OriginalVocal, true),
            (TrackRole::OriginalKaraoke, true),
            (TrackRole::CoverVocal, false),
        ] {
            let doc = Document::new().with_track_added(role, hash(1), "a".to_string());
            assert_eq!(doc.tracks()[0].mute, mute, "{role:?} の mute");
            assert!(!doc.tracks()[0].solo, "{role:?} の solo");
        }
    }

    #[test]
    fn adding_tracks_keeps_an_original_mute_removed_by_hand() {
        let added =
            Document::new().with_track_added(TrackRole::OriginalMix, hash(1), "a".to_string());
        let mut unmuted = (*added.tracks()[0]).clone();
        unmuted.mute = false;
        let doc = added
            .with_track_replaced(unmuted)
            .expect("トラックがある")
            .with_track_added(TrackRole::OriginalVocal, hash(2), "b".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(3), "c".to_string());

        let mutes: Vec<bool> = doc.tracks().iter().map(|track| track.mute).collect();
        assert_eq!(mutes, vec![false, true, false]);
    }

    fn three_tracks() -> Document {
        Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "x".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(2), "y".to_string())
            .with_track_added(TrackRole::OriginalMix, hash(3), "z".to_string())
    }

    #[test]
    fn remove_track_drops_only_that_track_and_keeps_next_id() {
        let doc = three_tracks();
        let removed = doc.with_track_removed(TrackId(2), offsets);
        assert!(removed.is_some(), "存在するトラックは取り除ける");
        let removed = removed.unwrap();
        let names: Vec<&str> = removed.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["x", "z"]);
        assert_eq!(removed.next_track_id(), TrackId(4));
        assert_eq!(doc.tracks().len(), 3);
        assert!(Arc::ptr_eq(&doc.tracks()[0], &removed.tracks()[0]));
    }

    #[test]
    fn remove_unknown_track_is_none() {
        assert!(
            three_tracks()
                .with_track_removed(TrackId(9), offsets)
                .is_none()
        );
        assert!(
            Document::new()
                .with_track_removed(TrackId(1), offsets)
                .is_none()
        );
    }

    #[test]
    fn replace_track_keeps_position_and_shares_the_others() {
        let doc = three_tracks();
        let mut changed = (*doc.tracks()[1]).clone();
        changed.name = "w".to_string();
        let replaced = doc.with_track_replaced(changed);
        assert!(replaced.is_some(), "存在するトラックは置き換えられる");
        let replaced = replaced.unwrap();
        let names: Vec<&str> = replaced.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["x", "w", "z"]);
        assert_eq!(doc.tracks()[1].name, "y");
        assert!(Arc::ptr_eq(&doc.tracks()[0], &replaced.tracks()[0]));
        assert!(Arc::ptr_eq(&doc.tracks()[2], &replaced.tracks()[2]));
        assert_eq!(replaced.next_track_id(), TrackId(4));
    }

    #[test]
    fn replace_unknown_track_is_none() {
        let doc = three_tracks();
        let mut ghost = (*doc.tracks()[0]).clone();
        ghost.id = TrackId(9);
        assert!(doc.with_track_replaced(ghost).is_none());
    }

    #[test]
    fn from_parts_keeps_the_track_order_and_the_next_id() {
        let source = three_tracks();
        let tracks: Vec<Arc<Track>> = vec![source.tracks()[2].clone(), source.tracks()[0].clone()];
        let doc = Document::from_parts(tracks, TrackId(7));
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["z", "x"]);
        assert_eq!(doc.next_track_id(), TrackId(7));
        assert!(Arc::ptr_eq(&doc.tracks()[1], &source.tracks()[0]));
    }

    #[test]
    fn from_parts_of_no_tracks_with_next_id_one_equals_a_new_document() {
        assert_eq!(
            Document::from_parts(Vec::new(), TrackId(1)),
            Document::new()
        );
        assert_ne!(
            Document::from_parts(Vec::new(), TrackId(2)),
            Document::new()
        );
    }

    fn sample_analysis() -> VocalAnalysis {
        let first = fixtures::expect_some(Phrase::new(vec![fixtures::note1()]), "フレーズ 1");
        let second = fixtures::expect_some(Phrase::new(vec![fixtures::note2()]), "フレーズ 2");
        VocalAnalysis {
            frames: AnalysisHash([0xab; 32]),
            phrases: vec![Arc::new(first), Arc::new(second)],
            next_note_id: NoteId(3),
        }
    }

    #[test]
    fn with_track_analysis_shares_other_tracks_and_given_phrases() {
        let doc = three_tracks();
        let analysis = sample_analysis();
        let replaced = fixtures::expect_some(
            doc.with_track_analysis(TrackId(2), Some(analysis.clone())),
            "存在するトラックは置き換えられる",
        );
        // ほかのトラックの Arc は共有される。
        assert!(Arc::ptr_eq(&doc.tracks()[0], &replaced.tracks()[0]));
        assert!(Arc::ptr_eq(&doc.tracks()[2], &replaced.tracks()[2]));
        // 渡したフレーズの Arc は共有される。
        let stored =
            fixtures::expect_some(replaced.tracks()[1].analysis.as_ref(), "解析結果が置かれる");
        assert_eq!(stored.phrases.len(), 2);
        for (given, kept) in analysis.phrases.iter().zip(&stored.phrases) {
            assert!(Arc::ptr_eq(given, kept));
        }
        assert_eq!(stored.frames, analysis.frames);
        assert_eq!(stored.next_note_id, NoteId(3));
        // 置き換えたのは解析結果だけで、並びと元の版は変わらない。
        let names: Vec<&str> = replaced.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["x", "y", "z"]);
        assert_eq!(replaced.next_track_id(), TrackId(4));
        assert_eq!(doc.tracks()[1].analysis, None);
        // 解析結果を取り除くこともできる。
        let cleared = fixtures::expect_some(
            replaced.with_track_analysis(TrackId(2), None),
            "存在するトラックは置き換えられる",
        );
        assert_eq!(cleared.tracks()[1].analysis, None);
    }

    #[test]
    fn with_track_analysis_of_an_unknown_track_is_none() {
        assert!(
            three_tracks()
                .with_track_analysis(TrackId(9), Some(sample_analysis()))
                .is_none()
        );
        assert!(
            Document::new()
                .with_track_analysis(TrackId(1), None)
                .is_none()
        );
    }

    #[test]
    fn added_track_has_no_analysis() {
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        assert_eq!(doc.tracks()[0].analysis, None);
    }

    #[test]
    fn add_track_shares_existing_track_arc_with_previous_version() {
        let first = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "a".to_string());
        let second = first.with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string());
        assert!(Arc::ptr_eq(&first.tracks()[0], &second.tracks()[0]));
    }

    fn a_minor() -> MusicalKey {
        let key = MusicalKey::new(9, KeyMode::Minor);
        assert!(key.is_some());
        key.unwrap()
    }

    fn record() -> AutoPitchRecord {
        AutoPitchRecord {
            tracks: [(
                TrackId(2),
                TrackCorrection {
                    key: Some(a_minor()),
                    timing: None,
                },
            )]
            .into(),
            reanalyzed: true,
        }
    }

    #[test]
    fn document_key_and_auto_pitch_default_to_none() {
        let new = Document::new();
        assert_eq!(new.key(), None);
        assert_eq!(new.auto_pitch(), None);
        let parts = Document::from_parts(Vec::new(), TrackId(1));
        assert_eq!(parts.key(), None);
        assert_eq!(parts.auto_pitch(), None);
    }

    #[test]
    fn with_key_shares_tracks_and_keeps_auto_pitch() {
        let base = three_tracks().with_auto_pitch(Some(record()));
        let keyed = base.with_key(Some(a_minor()));
        assert_eq!(keyed.key(), Some(a_minor()));
        assert_eq!(keyed.auto_pitch(), Some(&record()));
        assert_eq!(base.key(), None, "元の版は変わらない");
        assert_eq!(keyed.next_track_id(), base.next_track_id());
        assert_eq!(keyed.tracks().len(), 3);
        for (old, new) in base.tracks().iter().zip(keyed.tracks()) {
            assert!(Arc::ptr_eq(old, new));
        }
        assert_eq!(keyed.with_key(None).key(), None);
    }

    #[test]
    fn with_auto_pitch_shares_tracks_and_keeps_key() {
        let base = three_tracks().with_key(Some(a_minor()));
        let recorded = base.with_auto_pitch(Some(record()));
        assert_eq!(recorded.auto_pitch(), Some(&record()));
        assert_eq!(recorded.key(), Some(a_minor()));
        assert_eq!(base.auto_pitch(), None, "元の版は変わらない");
        for (old, new) in base.tracks().iter().zip(recorded.tracks()) {
            assert!(Arc::ptr_eq(old, new));
        }
        assert_eq!(recorded.with_auto_pitch(None).auto_pitch(), None);
    }

    #[test]
    fn track_edits_keep_the_key_and_the_auto_pitch_record() {
        let base = rich_document();
        let added = base.with_track_added(TrackRole::Karaoke, hash(4), "w".to_string());
        let mut changed = (*base.tracks()[1]).clone();
        changed.name = "w".to_string();
        let replaced = base.with_track_replaced(changed);
        assert!(replaced.is_some());
        let removed = base.with_track_removed(TrackId(3), offsets);
        assert!(removed.is_some());
        let analyzed = base.with_track_analysis(TrackId(1), None);
        assert!(analyzed.is_some());
        let versions = [
            added,
            replaced.unwrap(),
            removed.unwrap(),
            analyzed.unwrap(),
        ];
        for (index, doc) in versions.iter().enumerate() {
            assert_eq!(doc.key(), Some(a_minor()));
            assert_eq!(doc.auto_pitch(), Some(&record()));
            assert_eq!(top_level(doc), top_level(&base), "{index} 番目");
            // 置き換えた版 (1 番目) は、2 番目のトラックの名前だけを変えている。
            assert!(doc.tracks()[1].offset_by_hand, "{index} 番目");
            assert_eq!(
                doc.tracks()[1].key,
                TrackKey::Own(KeyChoice::Key(a_minor())),
                "{index} 番目"
            );
        }
    }

    /// トラック 3 つで、2 番目に `sample_analysis` を持つ。 キーと補正の記録も置く。
    fn analyzed_document() -> Document {
        let analyzed = fixtures::expect_some(
            three_tracks().with_track_analysis(TrackId(2), Some(sample_analysis())),
            "解析結果を置く",
        );
        analyzed
            .with_key(Some(a_minor()))
            .with_auto_pitch(Some(record()))
    }

    /// 値は同じで、トラックとフレーズの `Arc` をすべて新しく作った版。
    fn deep_copy(doc: &Document) -> Document {
        let tracks: Vec<Arc<Track>> = doc
            .tracks()
            .iter()
            .map(|track| {
                let mut copy = (**track).clone();
                if let Some(analysis) = &mut copy.analysis {
                    analysis.phrases = analysis
                        .phrases
                        .iter()
                        .map(|phrase| Arc::new((**phrase).clone()))
                        .collect();
                }
                Arc::new(copy)
            })
            .collect();
        let copy = Document::from_parts(tracks, doc.next_track_id())
            .with_song_key(*doc.song_key())
            .with_tempo(doc.tempo().clone())
            .with_analyzed_karaoke(doc.analyzed_karaoke())
            .with_auto_pitch(doc.auto_pitch().cloned())
            .with_transpose_semitones(doc.transpose_semitones());
        doc.song_maps()
            .iter()
            .fold(copy, |copy, map| copy.with_song_map(map.clone()))
    }

    fn song_map_of(song: u8, karaoke: u8, shift: f64) -> SongMap {
        let points = vec![
            SongMapPoint {
                source: Seconds(0.0),
                mapped: Seconds(shift),
            },
            SongMapPoint {
                source: Seconds(1.0),
                mapped: Seconds(shift + 1.0),
            },
        ];
        fixtures::expect_some(
            SongMap::new(hash(song), hash(karaoke), points),
            "対応を作れる",
        )
    }

    #[test]
    fn document_holds_one_map_per_song() {
        let base = three_tracks();
        assert!(base.song_maps().is_empty());
        assert_eq!(base.song_map(&hash(1)), None);

        // 曲のハッシュの順に持つので、先に曲 2 を入れても曲 1 が前になる。
        let two = base
            .with_song_map(song_map_of(2, 9, 0.5))
            .with_song_map(song_map_of(1, 9, 0.25));
        assert_eq!(
            two.song_maps(),
            [song_map_of(1, 9, 0.25), song_map_of(2, 9, 0.5)]
        );
        assert_eq!(two.song_map(&hash(1)), Some(&song_map_of(1, 9, 0.25)));
        assert_eq!(two.song_map(&hash(3)), None);
        assert!(base.song_maps().is_empty(), "元の版は変わらない");

        let replaced = two.with_song_map(song_map_of(1, 8, 2.0));
        assert_eq!(
            replaced.song_maps(),
            [song_map_of(1, 8, 2.0), song_map_of(2, 9, 0.5)]
        );

        let removed = replaced.without_song_map(&hash(1));
        assert_eq!(removed.song_maps(), [song_map_of(2, 9, 0.5)]);
        assert_eq!(
            removed.without_song_map(&hash(7)).song_maps(),
            [song_map_of(2, 9, 0.5)],
            "ない曲を消しても変わらない"
        );

        // トラックの設定の変更、追加、削除、解析結果の置き換えで、対応は変わらない。
        let mut changed = (*two.tracks()[1]).clone();
        changed.name = "w".to_string();
        changed.offset = FrameOffset(441);
        for (label, doc) in [
            ("設定の変更", two.with_track_replaced(changed)),
            (
                "追加",
                Some(two.with_track_added(TrackRole::OriginalMix, hash(4), "n".to_string())),
            ),
            ("削除", two.with_track_removed(TrackId(3), offsets)),
            (
                "解析結果",
                two.with_track_analysis(TrackId(2), Some(sample_analysis())),
            ),
        ] {
            let doc = fixtures::expect_some(doc, label);
            assert_eq!(doc.song_maps(), two.song_maps(), "{label}");
        }
    }

    #[test]
    fn new_tracks_follow_the_original_in_every_role() {
        for role in [
            TrackRole::Karaoke,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
            TrackRole::CoverVocal,
        ] {
            let doc = Document::new().with_track_added(role, hash(1), "a".to_string());
            assert!(doc.tracks()[0].follows_original, "{role:?}");
        }
    }

    /// (音符, お手本) の行を持つ表。 相手は各行の音符と同じ番号 1 つ。
    fn matches_of(rows: &[(u64, u64)]) -> NoteMatches {
        let rows = rows
            .iter()
            .map(|(note, reference)| NoteMatch {
                note: NoteId(*note),
                reference: TrackId(*reference),
                partners: vec![NoteId(*note)],
            })
            .collect();
        fixtures::expect_some(NoteMatches::new(rows), "表を作れる")
    }

    fn with_matches(doc: &Document, id: u64, matches: NoteMatches) -> Document {
        let track = doc.tracks().iter().find(|track| track.id == TrackId(id));
        let mut track = Track::clone(fixtures::expect_some(track, "トラックがある").as_ref());
        track.note_matches = matches;
        fixtures::expect_some(doc.with_track_replaced(track), "置き換える")
    }

    fn matches_in(doc: &Document) -> Vec<NoteMatches> {
        doc.tracks()
            .iter()
            .map(|track| track.note_matches.clone())
            .collect()
    }

    /// 歌ってみた 1 (行 (1, 3)、(2, 4))、歌ってみた 2 (行 (1, 3))、お手本 3 と 4。
    fn matched_document() -> Document {
        let doc = Document::new()
            .with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(2), "b".to_string())
            .with_track_added(TrackRole::OriginalVocal, hash(3), "c".to_string())
            .with_track_added(TrackRole::OriginalVocal, hash(4), "d".to_string());
        let doc = with_matches(&doc, 1, matches_of(&[(1, 3), (2, 4)]));
        with_matches(&doc, 2, matches_of(&[(1, 3)]))
    }

    #[test]
    fn without_matches_of_drops_rows_on_both_sides() {
        let doc = matched_document();
        let empty = NoteMatches::default;

        // お手本 3 を指す行は、どちらの歌ってみたからも消える
        let removed = doc.without_matches_of(TrackId(3));
        assert_eq!(
            matches_in(&removed),
            [matches_of(&[(2, 4)]), empty(), empty(), empty()]
        );
        assert!(Arc::ptr_eq(&doc.tracks()[2], &removed.tracks()[2]));
        assert!(Arc::ptr_eq(&doc.tracks()[3], &removed.tracks()[3]));

        // 歌ってみた 1 で呼ぶと自分の表が空になり、歌ってみた 2 は残る
        let removed = doc.without_matches_of(TrackId(1));
        assert_eq!(
            matches_in(&removed),
            [empty(), matches_of(&[(1, 3)]), empty(), empty()]
        );
        assert!(Arc::ptr_eq(&doc.tracks()[1], &removed.tracks()[1]));

        // お手本 4 を指す行がないトラックは、`Arc` を共有する
        let removed = doc.without_matches_of(TrackId(4));
        assert_eq!(
            matches_in(&removed),
            [
                matches_of(&[(1, 3)]),
                matches_of(&[(1, 3)]),
                empty(),
                empty()
            ]
        );
        assert!(Arc::ptr_eq(&doc.tracks()[1], &removed.tracks()[1]));

        assert_eq!(doc, matched_document(), "元の版は変わらない");
    }

    #[test]
    fn a_new_track_of_any_role_has_no_note_matches() {
        for role in [
            TrackRole::Karaoke,
            TrackRole::OriginalMix,
            TrackRole::OriginalVocal,
            TrackRole::OriginalKaraoke,
            TrackRole::CoverVocal,
        ] {
            let doc = Document::new().with_track_added(role, hash(1), "a".to_string());
            assert_eq!(
                doc.tracks()[0].note_matches,
                NoteMatches::default(),
                "{role:?}"
            );
        }
    }

    #[test]
    fn note_matches_stay_through_an_analysis_and_a_removed_reference() {
        let doc = matched_document();
        let expected = [
            matches_of(&[(1, 3), (2, 4)]),
            matches_of(&[(1, 3)]),
            NoteMatches::default(),
            NoteMatches::default(),
        ];
        assert_eq!(matches_in(&doc), expected, "前提");
        let analyzed = fixtures::expect_some(
            doc.with_track_analysis(TrackId(1), Some(sample_analysis())),
            "解析結果を置く",
        );
        assert_eq!(matches_in(&analyzed), expected);
        let removed = fixtures::expect_some(
            doc.with_track_removed(TrackId(3), offsets),
            "お手本を取り除く",
        );
        assert_eq!(
            matches_in(&removed),
            [
                matches_of(&[(1, 3), (2, 4)]),
                matches_of(&[(1, 3)]),
                NoteMatches::default(),
            ]
        );
    }

    /// 2 番目のトラックを `edit` で変えて新しい `Arc` に置いた版 (ほかのトラックの `Arc` は共有する)。
    fn with_second_track_edited(doc: &Document, edit: impl FnOnce(&mut Track)) -> Document {
        let mut track = (*doc.tracks()[1]).clone();
        edit(&mut track);
        fixtures::expect_some(
            doc.with_track_replaced(track),
            "2 番目のトラックを置き換える",
        )
    }

    fn phrase_value_comparisons() -> usize {
        PHRASE_VALUE_COMPARISONS.with(Cell::get)
    }

    fn reset_phrase_value_comparisons() {
        PHRASE_VALUE_COMPARISONS.with(|count| count.set(0));
    }

    /// `same_content` が `==` と同じ結果を返し、向きを入れ替えても変わらないことを確かめる。
    #[track_caller]
    fn assert_same_content_matches_eq(left: &Document, right: &Document, expected: bool) {
        assert_eq!(left == right, expected, "== の結果");
        assert_eq!(left.same_content(right), expected, "same_content の結果");
        assert_eq!(right.same_content(left), expected, "逆向きの結果");
    }

    #[test]
    fn same_content_is_true_for_the_same_arcs() {
        let doc = analyzed_document();
        let shared = doc.clone();
        assert!(Arc::ptr_eq(&doc.tracks()[1], &shared.tracks()[1]));
        assert_same_content_matches_eq(&doc, &shared, true);
        assert_same_content_matches_eq(&doc, &doc, true);
        assert_same_content_matches_eq(&Document::new(), &Document::new(), true);
    }

    #[test]
    fn same_content_is_true_for_different_arcs_with_equal_values() {
        let doc = analyzed_document();
        let copy = deep_copy(&doc);
        assert!(!Arc::ptr_eq(&doc.tracks()[1], &copy.tracks()[1]));
        assert_same_content_matches_eq(&doc, &copy, true);
    }

    #[test]
    fn same_content_is_false_when_a_track_value_differs() {
        let doc = analyzed_document();
        let renamed = with_second_track_edited(&doc, |track| track.name = "w".to_string());
        assert_same_content_matches_eq(&doc, &renamed, false);
        let louder = with_second_track_edited(&doc, |track| track.volume_db = 3.0);
        assert_same_content_matches_eq(&doc, &louder, false);
        let no_analysis = with_second_track_edited(&doc, |track| track.analysis = None);
        assert_same_content_matches_eq(&doc, &no_analysis, false);
        let other_frames = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.frames = AnalysisHash([0xcd; 32]);
            }
        });
        assert_same_content_matches_eq(&doc, &other_frames, false);
        let other_next_note = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.next_note_id = NoteId(9);
            }
        });
        assert_same_content_matches_eq(&doc, &other_next_note, false);
        let not_following = with_second_track_edited(&doc, |track| {
            track.follows_original = !track.follows_original
        });
        assert_same_content_matches_eq(&doc, &not_following, false);
        let matched = with_second_track_edited(&doc, |track| {
            let table = std::mem::take(&mut track.note_matches);
            track.note_matches = table.with(NoteId(1), TrackId(3), vec![NoteId(2)]);
        });
        assert_same_content_matches_eq(&doc, &matched, false);
    }

    #[test]
    fn same_content_is_false_when_a_note_value_in_a_phrase_differs() {
        let doc = analyzed_document();
        let edited = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                let mut note = analysis.phrases[1].notes()[0].clone();
                note.muted = true;
                let phrase = fixtures::expect_some(Phrase::new(vec![note]), "フレーズ");
                analysis.phrases[1] = Arc::new(phrase);
            }
        });
        // 1 つ目のフレーズの `Arc` は共有したまま、2 つ目だけが違う。
        let before = doc.tracks()[1].analysis.as_ref();
        let after = edited.tracks()[1].analysis.as_ref();
        assert!(matches!((before, after), (Some(b), Some(a))
            if Arc::ptr_eq(&b.phrases[0], &a.phrases[0]) && !Arc::ptr_eq(&b.phrases[1], &a.phrases[1])));
        assert_same_content_matches_eq(&doc, &edited, false);
    }

    #[test]
    fn same_content_is_false_when_the_phrase_count_differs() {
        let doc = analyzed_document();
        let fewer = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.phrases.pop();
            }
        });
        assert_same_content_matches_eq(&doc, &fewer, false);
    }

    #[test]
    fn same_content_is_false_when_the_track_count_differs() {
        let doc = analyzed_document();
        let more = doc.with_track_added(TrackRole::Karaoke, hash(9), "n".to_string());
        assert_same_content_matches_eq(&doc, &more, false);
        let fewer = fixtures::expect_some(doc.with_track_removed(TrackId(3), offsets), "取り除く");
        assert_same_content_matches_eq(&doc, &fewer, false);
    }

    #[test]
    fn same_content_is_false_when_a_top_level_value_differs() {
        let doc = analyzed_document();
        assert_same_content_matches_eq(&doc, &doc.with_key(None), false);
        assert_same_content_matches_eq(&doc, &doc.with_auto_pitch(None), false);
        assert_same_content_matches_eq(&doc, &doc.with_song_map(song_map_of(1, 2, 0.5)), false);
        let other_next_id = Document::from_parts(doc.tracks().to_vec(), TrackId(9));
        let same_next_id = Document::from_parts(doc.tracks().to_vec(), doc.next_track_id());
        assert_same_content_matches_eq(&doc, &other_next_id.with_key(doc.key()), false);
        assert_same_content_matches_eq(
            &doc,
            &same_next_id
                .with_key(doc.key())
                .with_auto_pitch(doc.auto_pitch().cloned()),
            true,
        );
    }

    #[test]
    fn same_content_does_not_compare_phrases_of_shared_tracks_or_shared_phrases() {
        let doc = analyzed_document();
        // トラックの `Arc` が同じなら、フレーズの値を比べない。
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&doc.clone()));
        assert_eq!(phrase_value_comparisons(), 0);
        // トラックの `Arc` は違うが、フレーズの `Arc` が同じなら、フレーズの値を比べない。
        let replaced = with_second_track_edited(&doc, |_| {});
        assert!(!Arc::ptr_eq(&doc.tracks()[1], &replaced.tracks()[1]));
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&replaced));
        assert_eq!(phrase_value_comparisons(), 0);
    }

    #[test]
    fn same_content_compares_only_the_phrases_with_a_different_arc() {
        let doc = analyzed_document();
        // フレーズの `Arc` が違えば値で比べる (短絡は等しいときの近道だけ)。
        let copy = deep_copy(&doc);
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&copy));
        assert_eq!(phrase_value_comparisons(), 2);
        // 2 つ目だけ別の `Arc` なら、その 1 つだけを比べる。
        let one_copied = with_second_track_edited(&doc, |track| {
            if let Some(analysis) = &mut track.analysis {
                analysis.phrases[1] = Arc::new((*analysis.phrases[1]).clone());
            }
        });
        reset_phrase_value_comparisons();
        assert!(doc.same_content(&one_copied));
        assert_eq!(phrase_value_comparisons(), 1);
    }

    // ---- テンポ・キー・手の印 ----

    /// 48000 Hz のトラックの開始位置補正の秒。 トラック 1 は 0.5 秒、トラック 2 は -1.25 秒。
    fn offsets(track: &Track) -> Option<Seconds> {
        match track.id.0 {
            1 => Some(Seconds(0.5)),
            2 => Some(Seconds(-1.25)),
            _ => None,
        }
    }

    /// 小節の頭が `first_bar` 秒の区切りと、`second_start` 秒から始まる区切りの列。
    fn two_sections(bpm: f64, first_bar: f64, second_start: f64) -> TempoSections {
        let first = TempoSection {
            start: None,
            bpm,
            bar_start: Seconds(first_bar),
            on_detected_beats: true,
        };
        let second = TempoSection {
            start: Some(Seconds(second_start)),
            bpm,
            bar_start: Seconds(second_start),
            on_detected_beats: false,
        };
        fixtures::expect_some(TempoSections::new(vec![first, second]), "区切り")
    }

    /// 判定値 (BPM 120) と手の値 (BPM 90) を持つ 3/4 のテンポ。
    fn two_layer_tempo(origin: TempoOrigin, first_bar: f64, second_start: f64) -> SongTempo {
        SongTempo {
            origin,
            layers: Estimated {
                detected: Some(two_sections(120.0, first_bar, second_start)),
                manual: Some(two_sections(90.0, first_bar, second_start)),
            },
            time_signature: TimeSignature::ThreeFour,
        }
    }

    fn major(tonic: u8) -> MusicalKey {
        fixtures::expect_some(MusicalKey::new(tonic, KeyMode::Major), "キー")
    }

    /// 判定値と、手の値 (A minor) を持つ曲のキー。
    fn two_layer_key() -> SongKey {
        SongKey {
            detected: Some([major(4), major(2), major(11)]),
            manual: Some(KeyChoice::Key(a_minor())),
        }
    }

    /// 役割の順にトラックを足す。 識別子は 1 から順。
    fn tracks_of(roles: &[TrackRole]) -> Document {
        roles.iter().fold(Document::new(), |doc, role| {
            doc.with_track_added(*role, hash(1), "t".to_string())
        })
    }

    fn removed(doc: &Document, id: u64) -> Document {
        fixtures::expect_some(doc.with_track_removed(TrackId(id), offsets), "取り除く")
    }

    #[test]
    fn from_parts_puts_the_origin_on_the_used_karaoke() {
        let source = tracks_of(&[
            TrackRole::CoverVocal,
            TrackRole::Karaoke,
            TrackRole::Karaoke,
        ]);
        let reordered: Vec<Arc<Track>> = [0, 2, 1]
            .map(|index| source.tracks()[index].clone())
            .to_vec();
        let doc = Document::from_parts(reordered, TrackId(4));
        assert_eq!(doc.used_karaoke().map(|track| track.id), Some(TrackId(2)));
        assert_eq!(doc.tempo().origin, TempoOrigin::Track(TrackId(2)));
        assert_eq!(doc.tempo().layers, Estimated::default());
        assert_eq!(doc.tempo().time_signature, TimeSignature::FourFour);
        assert_eq!(doc.song_key(), &SongKey::default());
        assert_eq!(doc.analyzed_karaoke(), None);

        let without = Document::from_parts(vec![source.tracks()[0].clone()], TrackId(4));
        assert!(without.used_karaoke().is_none());
        assert_eq!(without.tempo().origin, TempoOrigin::Fixed(Seconds(0.0)));
    }

    #[test]
    fn m4_adding_the_first_karaoke_moves_the_origin_to_it() {
        let fixed = TempoOrigin::Fixed(Seconds(2.0));
        let base = Document::new().with_tempo(two_layer_tempo(fixed, 0.25, 8.0));
        let added = base.with_track_added(TrackRole::Karaoke, hash(1), "k".to_string());
        assert_eq!(
            added.tempo(),
            &two_layer_tempo(TempoOrigin::Track(TrackId(1)), 2.25, 10.0)
        );
        assert_eq!(base.tempo().origin, fixed, "元の版は変わらない");
    }

    #[test]
    fn m4_adding_a_second_karaoke_keeps_the_origin_and_the_times() {
        let tempo = two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0);
        let base = tracks_of(&[TrackRole::Karaoke]).with_tempo(tempo.clone());
        let added = base.with_track_added(TrackRole::Karaoke, hash(2), "k".to_string());
        assert_eq!(added.tracks().len(), 2);
        assert_eq!(added.tempo(), &tempo);
    }

    #[test]
    fn m4_removing_the_origin_karaoke_moves_the_origin_to_the_remaining_one() {
        let tempo = two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0);
        let base = tracks_of(&[TrackRole::Karaoke, TrackRole::Karaoke]).with_tempo(tempo.clone());
        // 0.5 - (-1.25) = 1.75 秒だけずれる。
        assert_eq!(
            removed(&base, 1).tempo(),
            &two_layer_tempo(TempoOrigin::Track(TrackId(2)), 2.0, 9.75)
        );
        assert_eq!(removed(&base, 2).tempo(), &tempo, "起点でないほうの削除");
    }

    #[test]
    fn m4_removing_the_only_karaoke_fixes_the_origin_at_its_offset() {
        let base = tracks_of(&[TrackRole::Karaoke]).with_tempo(two_layer_tempo(
            TempoOrigin::Track(TrackId(1)),
            0.25,
            8.0,
        ));
        assert_eq!(
            removed(&base, 1).tempo(),
            &two_layer_tempo(TempoOrigin::Fixed(Seconds(0.5)), 0.25, 8.0)
        );
    }

    #[test]
    fn m4_removing_the_other_karaoke_and_then_the_origin_keeps_the_bar_times() {
        let base = tracks_of(&[TrackRole::Karaoke, TrackRole::Karaoke])
            .with_tempo(two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0));
        assert_eq!(
            removed(&removed(&base, 2), 1).tempo(),
            &two_layer_tempo(TempoOrigin::Fixed(Seconds(0.5)), 0.25, 8.0)
        );
    }

    #[test]
    fn m4_adding_and_removing_a_cover_vocal_keeps_the_tempo() {
        let tempo = two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0);
        let base = tracks_of(&[TrackRole::Karaoke]).with_tempo(tempo.clone());
        let added = base.with_track_added(TrackRole::CoverVocal, hash(2), "v".to_string());
        assert_eq!(added.tempo(), &tempo);
        assert_eq!(removed(&added, 2).tempo(), &tempo);

        // カラオケがない (起点が固定の秒の) ときも、起点は移らない。
        let fixed = two_layer_tempo(TempoOrigin::Fixed(Seconds(2.0)), 0.25, 8.0);
        let without = Document::new().with_tempo(fixed.clone());
        let added = without.with_track_added(TrackRole::CoverVocal, hash(2), "v".to_string());
        assert_eq!(added.tempo(), &fixed);
        assert_eq!(removed(&added, 1).tempo(), &fixed);
    }

    #[test]
    fn m4_removing_the_origin_karaoke_needs_the_offset_seconds() {
        let base = tracks_of(&[TrackRole::Karaoke, TrackRole::Karaoke])
            .with_tempo(two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0));
        assert!(base.with_track_removed(TrackId(1), |_| None).is_none());
        // 新しい起点の秒が求められないときも拒む。
        let only_old = |track: &Track| (track.id == TrackId(1)).then_some(Seconds(0.5));
        assert!(base.with_track_removed(TrackId(1), only_old).is_none());
        // 起点でないトラックの削除には、秒を使わない。
        assert!(base.with_track_removed(TrackId(2), |_| None).is_some());
    }

    /// 判定値が 1 区切り、手の値が始まりの差が 1 秒の 3 区切りのテンポ。 1e17 秒ずらすと、丸めで手の値の始まりが
    /// 並んで、ずらせない。
    fn tempo_that_cannot_be_shifted(origin: TempoOrigin) -> SongTempo {
        let section = |start: Option<f64>| TempoSection {
            start: start.map(Seconds),
            bpm: 120.0,
            bar_start: Seconds(0.0),
            on_detected_beats: false,
        };
        let sections = |list| {
            let sections = TempoSections::new(list);
            assert!(sections.is_some());
            sections.unwrap()
        };
        SongTempo {
            origin,
            layers: Estimated {
                detected: Some(sections(vec![section(None)])),
                manual: Some(sections(vec![
                    section(None),
                    section(Some(1.0)),
                    section(Some(2.0)),
                ])),
            },
            time_signature: TimeSignature::FourFour,
        }
    }

    #[test]
    fn m4_adding_the_first_karaoke_keeps_the_sections_that_cannot_be_shifted() {
        let tempo = tempo_that_cannot_be_shifted(TempoOrigin::Fixed(Seconds(1e17)));
        let added = Document::new().with_tempo(tempo.clone()).with_track_added(
            TrackRole::Karaoke,
            hash(1),
            "k".to_string(),
        );
        assert_eq!(
            added.tempo(),
            &SongTempo {
                origin: TempoOrigin::Track(TrackId(1)),
                ..tempo
            }
        );
    }

    #[test]
    fn m4_removing_the_origin_karaoke_is_refused_when_the_sections_cannot_be_shifted() {
        let base = tracks_of(&[TrackRole::Karaoke, TrackRole::Karaoke])
            .with_tempo(tempo_that_cannot_be_shifted(TempoOrigin::Track(TrackId(1))));
        // 2 つのカラオケの開始位置補正の秒の差が 1e17
        let apart = |track: &Track| Some(Seconds(if track.id == TrackId(1) { 1e17 } else { 0.0 }));
        assert!(base.with_track_removed(TrackId(1), apart).is_none());
        // 差がなければ削除できる
        let together = |_: &Track| Some(Seconds(0.0));
        assert!(base.with_track_removed(TrackId(1), together).is_some());
    }

    #[test]
    fn with_key_writes_the_manual_key_and_keeps_the_detected_one() {
        let detected = two_layer_key().detected;
        let base = Document::new().with_song_key(SongKey {
            detected,
            manual: None,
        });
        assert_eq!(base.key(), Some(major(4)), "判定値の 1 つ目");
        let chosen = base.with_key(Some(a_minor()));
        assert_eq!(chosen.key(), Some(a_minor()));
        assert_eq!(chosen.song_key(), &two_layer_key());
        let no_key = base.with_key(None);
        assert_eq!(no_key.key(), None);
        assert_eq!(
            no_key.song_key(),
            &SongKey {
                detected,
                manual: Some(KeyChoice::NoKey)
            }
        );
    }

    #[test]
    fn tempo_map_is_the_effective_sections_and_the_origin() {
        assert_eq!(Document::new().tempo_map(), None);
        let origin = TempoOrigin::Fixed(Seconds(2.0));
        let both = two_layer_tempo(origin, 0.25, 8.0);
        let manual = Document::new().with_tempo(both.clone()).tempo_map();
        assert_eq!(
            manual,
            Some(TempoMap {
                origin,
                sections: two_sections(90.0, 0.25, 8.0)
            })
        );
        let detected_only = SongTempo {
            layers: Estimated {
                detected: both.layers.detected.clone(),
                manual: None,
            },
            ..both
        };
        assert_eq!(
            Document::new().with_tempo(detected_only).tempo_map(),
            Some(TempoMap {
                origin,
                sections: two_sections(120.0, 0.25, 8.0)
            })
        );
    }

    // ---- 移調量の手の値 ----

    fn semitones(value: i32) -> TransposeSemitones {
        fixtures::expect_some(TransposeSemitones::new(value), "移調量")
    }

    #[test]
    fn a_new_document_has_no_manual_transpose() {
        assert_eq!(Document::new().transpose_semitones(), None);
        let parts = Document::from_parts(Vec::new(), TrackId(1));
        assert_eq!(parts.transpose_semitones(), None);
    }

    #[test]
    fn with_transpose_semitones_changes_only_that_value() {
        let base = rich_document();
        let changed = base.with_transpose_semitones(Some(semitones(-3)));
        assert_eq!(changed.transpose_semitones(), Some(semitones(-3)));
        assert_eq!(
            base.transpose_semitones(),
            Some(semitones(5)),
            "元の版は変わらない"
        );
        let (key, tempo, analyzed, auto_pitch, _) = top_level(&base);
        assert_eq!(
            top_level(&changed),
            (key, tempo, analyzed, auto_pitch, Some(semitones(-3)))
        );
        assert_eq!(changed.next_track_id(), base.next_track_id());
        assert_eq!(changed.tracks().len(), 3);
        for (old, new) in base.tracks().iter().zip(changed.tracks()) {
            assert!(Arc::ptr_eq(old, new));
        }
        assert_eq!(
            changed.with_transpose_semitones(None).transpose_semitones(),
            None
        );
        assert_eq!(changed.with_transpose_semitones(Some(semitones(5))), base);
    }

    #[test]
    fn the_manual_transpose_survives_track_changes() {
        let base = rich_document().with_transpose_semitones(Some(semitones(-3)));
        let added = base.with_track_added(TrackRole::OriginalVocal, hash(4), "w".to_string());
        let analyzed = fixtures::expect_some(
            base.with_track_analysis(TrackId(1), Some(sample_analysis())),
            "解析結果を置く",
        );
        for (label, doc) in [
            ("追加", added),
            ("解析", analyzed),
            ("削除", removed(&base, 3)),
            ("起点のカラオケの削除", removed(&base, 1)),
        ] {
            assert_eq!(doc.transpose_semitones(), Some(semitones(-3)), "{label}");
        }
    }

    #[test]
    fn same_content_is_false_when_the_manual_transpose_differs() {
        let doc = analyzed_document();
        let lowered = doc.with_transpose_semitones(Some(semitones(-3)));
        assert_same_content_matches_eq(&doc, &lowered, false);
        let zero = doc.with_transpose_semitones(Some(semitones(0)));
        assert_same_content_matches_eq(&doc, &zero, false);
        assert_same_content_matches_eq(&lowered, &zero, false);
        assert_same_content_matches_eq(&lowered, &deep_copy(&lowered), true);
    }

    /// 新しい項目のすべてに既定値でない値を置いた版。
    fn rich_document() -> Document {
        let doc = with_second_track_edited(&analyzed_document(), |track| {
            track.offset_by_hand = true;
            track.key = TrackKey::Own(KeyChoice::Key(a_minor()));
        });
        doc.with_song_key(two_layer_key())
            .with_tempo(two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0))
            .with_analyzed_karaoke(Some(TrackId(1)))
            .with_transpose_semitones(Some(semitones(5)))
    }

    type TopLevel = (
        SongKey,
        SongTempo,
        Option<TrackId>,
        Option<AutoPitchRecord>,
        Option<TransposeSemitones>,
    );

    fn top_level(doc: &Document) -> TopLevel {
        (
            *doc.song_key(),
            doc.tempo().clone(),
            doc.analyzed_karaoke(),
            doc.auto_pitch().cloned(),
            doc.transpose_semitones(),
        )
    }

    #[test]
    fn each_top_level_edit_keeps_the_other_new_fields() {
        let base = rich_document();
        let key = two_layer_key();
        let tempo = two_layer_tempo(TempoOrigin::Track(TrackId(1)), 0.25, 8.0);
        let analyzed = Some(TrackId(1));
        let auto_pitch = Some(record());
        let transpose = Some(semitones(5));
        assert_eq!(
            top_level(&base),
            (key, tempo.clone(), analyzed, auto_pitch.clone(), transpose)
        );
        let no_key = SongKey {
            manual: Some(KeyChoice::NoKey),
            ..key
        };
        let cases = [
            (
                base.with_key(None),
                (
                    no_key,
                    tempo.clone(),
                    analyzed,
                    auto_pitch.clone(),
                    transpose,
                ),
            ),
            (
                base.with_song_key(SongKey::default()),
                (
                    SongKey::default(),
                    tempo.clone(),
                    analyzed,
                    auto_pitch.clone(),
                    transpose,
                ),
            ),
            (
                base.with_tempo(SongTempo::default()),
                (
                    key,
                    SongTempo::default(),
                    analyzed,
                    auto_pitch.clone(),
                    transpose,
                ),
            ),
            (
                base.with_analyzed_karaoke(None),
                (key, tempo.clone(), None, auto_pitch.clone(), transpose),
            ),
            (
                base.with_auto_pitch(None),
                (key, tempo, analyzed, None, transpose),
            ),
        ];
        for (doc, expected) in cases {
            assert_eq!(top_level(&doc), expected);
            for (old, new) in base.tracks().iter().zip(doc.tracks()) {
                assert!(Arc::ptr_eq(old, new));
            }
        }
    }

    #[test]
    fn same_content_is_false_when_a_tempo_key_or_mark_value_differs() {
        let doc = rich_document();
        assert_same_content_matches_eq(&doc, &deep_copy(&doc), true);
        let key = two_layer_key();
        let other_keys = [
            SongKey {
                detected: None,
                ..key
            },
            SongKey {
                manual: Some(KeyChoice::NoKey),
                ..key
            },
        ];
        for other in other_keys {
            assert_same_content_matches_eq(&doc, &doc.with_song_key(other), false);
        }
        let tempo = doc.tempo().clone();
        let other_tempos = [
            SongTempo {
                origin: TempoOrigin::Fixed(Seconds(0.0)),
                ..tempo.clone()
            },
            SongTempo {
                layers: Estimated {
                    detected: None,
                    ..tempo.layers.clone()
                },
                ..tempo.clone()
            },
            SongTempo {
                layers: Estimated {
                    manual: Some(two_sections(90.0, 0.5, 8.0)),
                    ..tempo.layers.clone()
                },
                ..tempo.clone()
            },
            SongTempo {
                time_signature: TimeSignature::SixEight,
                ..tempo
            },
        ];
        for other in other_tempos {
            assert_same_content_matches_eq(&doc, &doc.with_tempo(other), false);
        }
        assert_same_content_matches_eq(&doc, &doc.with_analyzed_karaoke(None), false);
        let unmarked = with_second_track_edited(&doc, |track| track.offset_by_hand = false);
        assert_same_content_matches_eq(&doc, &unmarked, false);
        let other_track_key =
            with_second_track_edited(&doc, |track| track.key = TrackKey::SameAsSong);
        assert_same_content_matches_eq(&doc, &other_track_key, false);
    }
}
