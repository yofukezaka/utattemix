//! 原曲とのキーの差 (移調量) の有効な値。
//!
//! 手の値があればその値、なければ、使うお手本と自分の歌の音符から推定した値。 推定した値は保存も編集履歴への
//! 記録もせず、推定に渡す音符が変わるまで使い回す (`TransposeMemo`)。

use std::sync::Arc;

use vox_analysis::{
    TransposeEstimate, TransposeNote, TransposeRival, estimate_transpose_semitones,
};
use vox_model::{
    Cents, Document, Note, Track, TrackId, TrackRole, TransposeSemitones, VocalAnalysis,
};

use crate::reference_vocal::used_reference_vocal;
use crate::registry::SourceRegistry;

/// 自信がないときに迷う相手。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveRival {
    /// 迷う相手の移調量。
    pub semitones: TransposeSemitones,
    /// 相手の割合 (%、1〜50)。 推定値の割合は 100 − percent。
    pub percent: i32,
}

/// 移調量の有効な値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveTranspose {
    /// 手で決めた値。
    Manual(TransposeSemitones),
    /// 音符から推定した値。 `confident` は自信があるか。 `rival` は、自信がなく、隣の半音との間で迷うときの相手。
    Estimated {
        semitones: TransposeSemitones,
        confident: bool,
        rival: Option<EffectiveRival>,
    },
}

impl EffectiveTranspose {
    /// 移調量。
    pub fn semitones(self) -> TransposeSemitones {
        match self {
            EffectiveTranspose::Manual(semitones)
            | EffectiveTranspose::Estimated { semitones, .. } => semitones,
        }
    }
}

/// 推定に渡す 2 つの歌の音符。
#[derive(PartialEq)]
struct Notes {
    reference: Vec<TransposeNote>,
    own: Vec<TransposeNote>,
}

/// 前に求めた推定値と、その入力。
struct Last {
    document: Arc<Document>,
    /// 使うお手本。 版が同じでも、音源に分離の印が付くと替わる。
    reference: Option<TrackId>,
    notes: Option<Notes>,
    value: Option<EffectiveTranspose>,
}

/// 推定値の使い回しの状態。
#[derive(Default)]
pub(crate) struct TransposeMemo {
    last: Option<Last>,
    #[cfg(test)]
    estimations: usize,
    #[cfg(test)]
    collections: usize,
}

impl TransposeMemo {
    /// 版 `document` の移調量の有効な値。 手の値も、推定できる音符もなければ `None`。
    ///
    /// 版と使うお手本が前と同じなら、音符を集めずに前の値を返す。 どちらかが替わっても、推定に渡す音符が前と
    /// 同じなら、推定をやり直さない。 手の値があるときは推定しない。
    pub(crate) fn effective(
        &mut self,
        document: &Arc<Document>,
        registry: &SourceRegistry,
    ) -> Option<EffectiveTranspose> {
        if let Some(manual) = document.transpose_semitones() {
            return Some(EffectiveTranspose::Manual(manual));
        }
        let reference = used_reference_vocal(document, registry);
        let reference_id = reference.map(|track| track.id);
        if let Some(last) = &self.last
            && Arc::ptr_eq(&last.document, document)
            && last.reference == reference_id
        {
            return last.value;
        }
        let notes = reference.and_then(|reference| {
            #[cfg(test)]
            {
                self.collections += 1;
            }
            collect_notes(document, reference, registry)
        });
        let value = match self.last.take() {
            Some(last) if last.notes == notes => last.value,
            _ => notes.as_ref().and_then(|notes| self.estimate(notes)),
        };
        self.last = Some(Last {
            document: Arc::clone(document),
            reference: reference_id,
            notes,
            value,
        });
        value
    }

    /// これまでに推定した回数。
    #[cfg(test)]
    pub(crate) fn estimations(&self) -> usize {
        self.estimations
    }

    /// これまでに音符を集めた回数。
    #[cfg(test)]
    pub(crate) fn collections(&self) -> usize {
        self.collections
    }

    fn estimate(&mut self, notes: &Notes) -> Option<EffectiveTranspose> {
        #[cfg(test)]
        {
            self.estimations += 1;
        }
        match estimate_transpose_semitones(&notes.reference, &notes.own) {
            TransposeEstimate::Estimated {
                semitones,
                confident,
                rival,
            } => {
                TransposeSemitones::new(semitones).map(|semitones| EffectiveTranspose::Estimated {
                    semitones,
                    confident,
                    rival: rival.and_then(effective_rival),
                })
            }
            TransposeEstimate::TooFewNotes => None,
        }
    }
}

/// 推定の迷う相手。 値が移調量の範囲に入らなければ `None`。
fn effective_rival(rival: TransposeRival) -> Option<EffectiveRival> {
    TransposeSemitones::new(rival.semitones).map(|semitones| EffectiveRival {
        semitones,
        percent: rival.percent,
    })
}

/// 推定に使う音符。 お手本の高さは手で直した値を含む有効な値、自分の歌の高さは解析した値。 お手本が未解析か
/// 音源が登録簿にないとき、自分の歌がないときは `None`。
fn collect_notes(
    document: &Document,
    reference: &Track,
    registry: &SourceRegistry,
) -> Option<Notes> {
    let own = longest_own_track(document, registry)?;
    Some(Notes {
        reference: transpose_notes(reference, registry, Note::effective_center)?,
        own: transpose_notes(own, registry, |note| note.center.base)?,
    })
}

/// 自分の歌のトラック。 解析済みで音源が登録簿にある歌ってみたボーカルのうち、無音でない音符の合計時間が最も
/// 長いもの。 同じなら `tracks()` の順で先のもの。
fn longest_own_track<'d>(document: &'d Document, registry: &SourceRegistry) -> Option<&'d Track> {
    // (トラック, 合計のフレーム数, サンプルレート)
    let mut longest: Option<(&Track, u128, u128)> = None;
    for track in document.tracks() {
        if track.role != TrackRole::CoverVocal {
            continue;
        }
        let (Some(analysis), Some(source)) = (&track.analysis, registry.get(&track.source)) else {
            continue;
        };
        let total: u128 = unmuted_notes(analysis)
            .map(|note| u128::from(note_frames(note)))
            .sum();
        let rate = u128::from(source.sample_rate);
        // `total / rate` と前の秒の大小を、丸めが入らないように、割らずに比べる
        if longest.is_none_or(|(_, best_total, best_rate)| total * best_rate > best_total * rate) {
            longest = Some((track, total, rate));
        }
    }
    longest.map(|(track, _, _)| track)
}

/// トラックの無音でない音符を、`center` の高さと元音源での長さにした列。 未解析か音源が登録簿になければ `None`。
fn transpose_notes(
    track: &Track,
    registry: &SourceRegistry,
    center: impl Fn(&Note) -> Cents,
) -> Option<Vec<TransposeNote>> {
    let analysis = track.analysis.as_ref()?;
    let rate = f64::from(registry.get(&track.source)?.sample_rate);
    Some(
        unmuted_notes(analysis)
            .map(|note| TransposeNote {
                center: center(note),
                seconds: note_frames(note) as f64 / rate,
            })
            .collect(),
    )
}

fn unmuted_notes(analysis: &VocalAnalysis) -> impl Iterator<Item = &Note> {
    analysis
        .phrases
        .iter()
        .flat_map(|phrase| phrase.notes())
        .filter(|note| !note.muted)
}

/// 元音源のフレーム数。
fn note_frames(note: &Note) -> u64 {
    note.src.end.0.saturating_sub(note.src.start.0)
}
