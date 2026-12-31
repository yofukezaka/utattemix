//! 後の機能が使うお手本のトラックの決め方。

use vox_model::{Document, Track, TrackRole};

use crate::registry::SourceRegistry;
use crate::separation_result::is_prepared;

/// 使うお手本のトラック (design doc の「使うお手本」)。 オリジナルボーカルのうち、分離で作ったものではないもの
/// (分離の印がない音源) を先にし、同じ種類ではドキュメントの順で先頭を選ぶ。 なければ `None`。 ミュート、非表示、
/// 参照切れ、未解析では替えない。
pub fn used_reference_vocal<'d>(
    document: &'d Document,
    registry: &SourceRegistry,
) -> Option<&'d Track> {
    let mut vocals = document
        .tracks()
        .iter()
        .map(|track| &**track)
        .filter(|track| track.role == TrackRole::OriginalVocal);
    vocals
        .clone()
        .find(|track| is_prepared(track, registry))
        .or_else(|| vocals.next())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_io::{PcmMap, PcmPins};
    use vox_model::{
        AnalysisHash, Document, FrameCount, GeneratedFrom, NoteId, Source, SourceHash, TrackId,
        TrackRole, VocalAnalysis,
    };

    use super::used_reference_vocal;
    use crate::peaks::WaveformPeaks;
    use crate::registry::MissingKind;
    use crate::test_support::{Silent, TempDir, TestRegistry, registry_with};

    const VOCAL: TrackRole = TrackRole::OriginalVocal;

    fn mark() -> GeneratedFrom {
        GeneratedFrom {
            from: SourceHash([99; 32]),
            model: "test-model".to_string(),
        }
    }

    /// 音源 1〜4 を登録した登録簿。 印はない。
    fn registry() -> TestRegistry {
        registry_with(
            "reference-vocal",
            &[
                (1, 48000, 10),
                (2, 48000, 10),
                (3, 48000, 10),
                (4, 48000, 10),
            ],
        )
    }

    /// 登録済みの音源 `byte` に、分離の印を直に付ける。
    fn add_mark(registry: &mut TestRegistry, byte: u8) {
        let mut source = registry
            .registry
            .get(&SourceHash([byte; 32]))
            .expect("登録済み")
            .clone();
        let pcm = PcmMap::open(&source.path).expect("PCM を開ける");
        let peaks = WaveformPeaks::build(pcm.samples(), 1, &Silent).expect("ピークを作れる");
        source.generated = Some(mark());
        registry.registry.adopt_generated(source, pcm, peaks);
    }

    /// 役割と音源の番号を順に持つドキュメント (識別子は 1 から)。
    fn document(tracks: &[(TrackRole, u8)]) -> Document {
        tracks
            .iter()
            .fold(Document::new(), |document, &(role, byte)| {
                document.with_track_added(role, SourceHash([byte; 32]), String::new())
            })
    }

    fn used(document: &Document, registry: &TestRegistry) -> Option<TrackId> {
        used_reference_vocal(document, &registry.registry).map(|track| track.id)
    }

    #[test]
    fn t8_no_original_vocal_gives_none() {
        let registry = registry();
        assert_eq!(used(&Document::new(), &registry), None);
        let others = document(&[
            (TrackRole::OriginalMix, 1),
            (TrackRole::OriginalKaraoke, 2),
            (TrackRole::CoverVocal, 3),
        ]);
        assert_eq!(used(&others, &registry), None);
    }

    #[test]
    fn t8_a_single_original_vocal_is_used() {
        let mut registry = registry();
        let one = document(&[
            (TrackRole::OriginalMix, 1),
            (TrackRole::OriginalKaraoke, 2),
            (VOCAL, 3),
        ]);
        assert_eq!(used(&one, &registry), Some(TrackId(3)));
        add_mark(&mut registry, 3);
        assert_eq!(used(&one, &registry), Some(TrackId(3)), "分離で作ったもの");
    }

    #[test]
    fn t8_a_prepared_vocal_comes_before_a_separated_one_and_then_the_document_order() {
        let mut registry = registry();
        add_mark(&mut registry, 1);
        add_mark(&mut registry, 2);
        // [分離, 用意]
        let mixed = document(&[(VOCAL, 1), (VOCAL, 3)]);
        assert_eq!(used(&mixed, &registry), Some(TrackId(2)));
        // [用意 A, 用意 B]
        let prepared = document(&[(VOCAL, 3), (VOCAL, 4)]);
        assert_eq!(used(&prepared, &registry), Some(TrackId(1)));
        // [分離 A, 分離 B]
        let separated = document(&[(VOCAL, 1), (VOCAL, 2)]);
        assert_eq!(used(&separated, &registry), Some(TrackId(1)));
    }

    #[test]
    fn t8_a_mark_added_later_moves_the_choice_to_the_other_prepared_vocal() {
        let mut registry = registry();
        let prepared = document(&[(VOCAL, 3), (VOCAL, 4)]);
        assert_eq!(used(&prepared, &registry), Some(TrackId(1)));

        add_mark(&mut registry, 3);

        assert_eq!(used(&prepared, &registry), Some(TrackId(2)));
    }

    #[test]
    fn t8_mute_visibility_missing_source_and_no_analysis_do_not_change_the_choice() {
        let mut registry = registry();
        let tmp = TempDir::new("reference-vocal-missing");
        // 音源 8 は、印のない参照切れ
        let gone = tmp.path().join("gone.wav");
        registry.registry.register_missing(
            Source {
                hash: SourceHash([8; 32]),
                path: gone.clone(),
                sample_rate: 48000,
                channels: 1,
                frames: FrameCount(10),
                generated: None,
            },
            MissingKind::NotFound { path: gone },
            Arc::new(PcmPins::new()).pin(&tmp.cache_dir(), SourceHash([8; 32])),
        );
        // 2 本目は、ミュートなし、表示、参照できる、解析済み。 1 本目はそこから 1 つの条件だけを悪くする
        let analyzed = VocalAnalysis {
            frames: AnalysisHash([1; 32]),
            phrases: Vec::new(),
            next_note_id: NoteId(1),
        };
        for (case, byte, mute, visible, analysis) in [
            ("ミュート", 3, true, true, Some(&analyzed)),
            ("非表示", 3, false, false, Some(&analyzed)),
            ("参照切れ", 8, false, true, Some(&analyzed)),
            ("未解析", 3, false, true, None),
        ] {
            let mut tracks = document(&[(VOCAL, byte), (VOCAL, 4)]);
            for (index, mute, visible, analysis) in [
                (0, mute, visible, analysis),
                (1, false, true, Some(&analyzed)),
            ] {
                let mut track = (*tracks.tracks()[index]).clone();
                track.mute = mute;
                track.visible = visible;
                track.analysis = analysis.cloned();
                tracks = tracks.with_track_replaced(track).expect("置き換える");
            }

            assert_eq!(used(&tracks, &registry), Some(TrackId(1)), "{case}");
        }
    }
}
