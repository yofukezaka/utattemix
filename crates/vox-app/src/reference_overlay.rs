//! ボーカル編集に重ねる、使うお手本の音符。 重ねる条件と、お手本の位置と高さの変換。
//!
//! 位置は今の版の `original_to_output` (開始位置補正と曲の時間の対応) で決め、高さには移調量を足す。 描画、
//! ホバー、縦の位置合わせが、どれもここを読む。

use eframe::egui::Rect;
use vox_core::{
    Cents, Document, Note, Seconds, Session, SourceRegistry, Track, VocalAnalysis,
    original_to_output, output_to_original, used_reference_vocal,
};

use crate::vocal_editor_view::{NoteGeometry, body_rect};

/// お手本のトラックの元音源時刻と画面の秒の対応と、高さの移調。
pub struct ReferencePlacement<'a> {
    document: &'a Document,
    registry: &'a SourceRegistry,
    track: &'a Track,
    sample_rate: u32,
    transpose_cents: f64,
}

impl ReferencePlacement<'_> {
    /// 元音源時刻 (端数つきのフレーム) の、画面の秒。
    pub fn seconds_at(&self, source_frame: f64) -> Option<Seconds> {
        let time = Seconds(source_frame / f64::from(self.sample_rate));
        original_to_output(self.document, self.registry, self.track, time)
    }

    /// `seconds_at` の逆。
    pub fn source_position_at(&self, seconds: Seconds) -> Option<f64> {
        output_to_original(self.document, self.registry, self.track, seconds)
            .map(|time| time.0 * f64::from(self.sample_rate))
    }

    /// 移調量を足した高さ。
    pub fn shifted(&self, cents: Cents) -> Cents {
        Cents(cents.0 + self.transpose_cents)
    }
}

/// 重ねるお手本。
pub struct ReferenceOverlay<'a> {
    pub analysis: &'a VocalAnalysis,
    pub placement: ReferencePlacement<'a>,
}

impl<'a> ReferenceOverlay<'a> {
    /// 使う (`muted` でない) 音符を、元音源の順に返す。
    pub fn notes(&self) -> impl Iterator<Item = &'a Note> {
        self.analysis
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes())
            .filter(|note| !note.muted)
    }

    /// 使う音符の、移調量を足した高さ。
    pub fn centers(&self) -> Vec<Cents> {
        self.notes()
            .map(|note| self.placement.shifted(note.effective_center()))
            .collect()
    }

    /// 右の領域に重なる音符と、切らない本体の四角を、描く順に返す。 範囲は `source_position_at` で元音源時刻に直して選ぶ。
    pub fn visible_bodies(&self, geometry: &NoteGeometry<'_>) -> Vec<(&'a Note, Rect)> {
        let area = geometry.area;
        let position = |x: f32| {
            let seconds = geometry.time.x_to_time(f64::from(x - area.left()));
            self.placement.source_position_at(seconds)
        };
        let (Some(first), Some(last)) = (position(area.left()), position(area.right())) else {
            return Vec::new();
        };
        self.notes()
            // 端に接する音符は、丸めの誤差があるので、ここでは落とさず、四角で判定する
            .filter(|note| note.src.end.0 as f64 >= first && note.src.start.0 as f64 <= last)
            .filter_map(|note| {
                let start = self.placement.seconds_at(note.src.start.0 as f64)?;
                let end = self.placement.seconds_at(note.src.end.0 as f64)?;
                let center = self.placement.shifted(note.effective_center());
                Some((note, body_rect(geometry, start, end, center)))
            })
            .filter(|(_, body)| body.right() > area.left() && body.left() < area.right())
            .collect()
    }
}

/// 重ねる条件 (使うお手本があり、解析済みで、`show` が真で、トラックが表示) を満たすお手本。 ミュート、ソロ、参照切れは
/// 見ない。 `document` は今の版 (`Session::document`)。 移調量は最後に確定した版から決まる。
pub fn reference_overlay<'a>(
    session: &'a Session,
    document: &'a Document,
    show: bool,
) -> Option<ReferenceOverlay<'a>> {
    if !show {
        return None;
    }
    let registry = session.registry();
    let track = used_reference_vocal(document, registry).filter(|track| track.visible)?;
    let analysis = track.analysis.as_ref()?;
    let sample_rate = registry.get(&track.source)?.sample_rate;
    let semitones = session
        .effective_transpose()
        .map_or(0, |transpose| transpose.semitones().get());
    Some(ReferenceOverlay {
        analysis,
        placement: ReferencePlacement {
            document,
            registry,
            track,
            sample_rate,
            transpose_cents: f64::from(semitones) * 100.0,
        },
    })
}
