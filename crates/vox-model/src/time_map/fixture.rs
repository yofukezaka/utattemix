//! 時間マップのテストの共通の組み立て。 サンプルレート 1000 (1 フレーム = 1 ms) を前提にする。

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use super::correction::QuantizePlan;
use crate::analysis::fixtures::{layered, note1};
use crate::{
    AnalysisFrames, Cents, FrameClass, FrameCount, Layered, Note, NoteId, OutputSpan, Phrase,
    SourceFrame, SourceRange, TimingLayers, TrackFrame,
};

/// テストのサンプルレート。 1 フレーム = 1 ms なので、ミリ秒の値がそのままフレーム数になる。
pub(crate) const SAMPLE_RATE: u32 = 1000;

/// 決まった列を返す小さな乱数 (xorshift)。
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(crate) fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// (元の開始, 元の終わり, `manual` の (開始, 長さ))。
pub(crate) type NoteSpec = (u64, u64, Option<(i64, u64)>);

/// `specs` の順に、番号 1 からの音符の列を作る。
pub(crate) fn build_notes(specs: &[NoteSpec]) -> Vec<Note> {
    specs
        .iter()
        .enumerate()
        .map(|(index, &(start, end, manual))| {
            let base = note(index as u64 + 1, start, end);
            match manual {
                Some((manual_start, manual_len)) => with_manual(base, manual_start, manual_len),
                None => base,
            }
        })
        .collect()
}

/// 乱数で作った場面。 解析のフレームはホップ 1 で、`cells` の 1 つが 1 フレーム。 音源の長さは `cells` の数。
pub(crate) struct RandomScene {
    pub(crate) notes: Vec<NoteSpec>,
    /// (区別, 音量 dB)。
    pub(crate) cells: Vec<(FrameClass, f32)>,
}

impl RandomScene {
    pub(crate) fn source_len(&self) -> u64 {
        self.cells.len() as u64
    }

    pub(crate) fn build_frames(&self) -> AnalysisFrames {
        let runs: Vec<(u64, FrameClass, f32)> = self
            .cells
            .iter()
            .map(|&(class, db)| (1, class, db))
            .collect();
        frames(&runs, 1)
    }
}

/// 音符 0〜6 個の場面。 音符どうしの間は、0 (くっつく)、1〜50、50 ちょうど、51〜200 を混ぜる。
pub(crate) fn random_scene(rng: &mut Rng) -> RandomScene {
    random_scene_around(rng, 50)
}

/// `random_scene` と同じで、間の長さの区切りを `mid` にした場面。 0 (くっつく)、1〜`mid`、`mid` ちょうど、
/// `mid` より長い 150 通りを混ぜる。 乱数の使い方は `mid` によらない。
pub(crate) fn random_scene_around(rng: &mut Rng, mid: u64) -> RandomScene {
    let mut notes = Vec::new();
    // 曲の頭の間。
    let mut cursor = if rng.below(3) == 0 { 0 } else { rng.below(300) };
    let count = rng.below(7);
    for index in 0..count {
        if index > 0 {
            cursor += match rng.below(4) {
                0 => 0,
                1 => 1 + rng.below(mid),
                2 => mid,
                _ => mid + 1 + rng.below(150),
            };
        }
        let len = 1 + rng.below(400);
        let manual = (rng.below(3) != 0).then(|| {
            let start = match rng.below(10) {
                0 => i64::MIN,
                1 => i64::MAX,
                _ => cursor as i64 + rng.below(401) as i64 - 200,
            };
            let manual_len = match rng.below(10) {
                0 => 0,
                1 => u64::MAX,
                _ => rng.below(700),
            };
            (start, manual_len)
        });
        notes.push((cursor, cursor + len, manual));
        cursor += len;
    }
    let tail = if rng.below(3) == 0 { 0 } else { rng.below(300) };
    let source_len = (cursor + tail).max(1) as usize;
    let mut cells = Vec::with_capacity(source_len);
    while cells.len() < source_len {
        let len = 1 + rng.below(40) as usize;
        let class = match rng.below(4) {
            0 | 1 => FrameClass::Voiced,
            2 => FrameClass::Unvoiced,
            _ => FrameClass::Silence,
        };
        let db = -5.0 - rng.below(65) as f32;
        cells.resize((cells.len() + len).min(source_len), (class, db));
    }
    RandomScene { notes, cells }
}

/// (長さ (フレーム数), 区別, 音量 dB) の続きを並べた解析のフレーム。 `Voiced` には F0 `Cents(6000.0)` を入れる。
pub(crate) fn frames(runs: &[(u64, FrameClass, f32)], hop: u32) -> AnalysisFrames {
    let mut f0 = Vec::new();
    let mut probability = Vec::new();
    let mut loudness = Vec::new();
    let mut class = Vec::new();
    for &(len, kind, db) in runs {
        for _ in 0..len {
            f0.push((kind == FrameClass::Voiced).then_some(Cents(6000.0)));
            probability.push(if kind == FrameClass::Voiced { 1.0 } else { 0.0 });
            loudness.push(db);
            class.push(kind);
        }
    }
    let drift = vec![None; class.len()];
    let built = AnalysisFrames::new(SAMPLE_RATE, hop, 1, f0, drift, probability, loudness, class);
    assert!(built.is_some(), "fixture の解析のフレームが不正");
    built.unwrap()
}

/// `frames` の F0 を、解析のフレームの番号の範囲ごとに順に書き換えたもの。 範囲の中の有声のフレームだけを書き換える。
pub(crate) fn with_f0(frames: &AnalysisFrames, paints: &[(Range<usize>, f64)]) -> AnalysisFrames {
    let mut f0 = frames.f0().to_vec();
    for (range, cents) in paints {
        for index in range.clone() {
            if let Some(Some(value)) = f0.get_mut(index) {
                *value = Cents(*cents);
            }
        }
    }
    let built = AnalysisFrames::new(
        frames.sample_rate(),
        frames.hop(),
        frames.method_version(),
        f0,
        frames.drift().to_vec(),
        frames.voiced_probability().to_vec(),
        frames.loudness_db().to_vec(),
        frames.class().to_vec(),
    );
    assert!(built.is_some(), "fixture の解析のフレームが不正");
    built.unwrap()
}

/// 元音源時刻 `[start, end)` の音符。 `manual` はなし。
pub(crate) fn note(id: u64, start: u64, end: u64) -> Note {
    Note {
        id: NoteId(id),
        src: SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        },
        center: Layered {
            base: Cents(6000.0),
            auto: None,
            manual: None,
        },
        modulation_scale: layered(1.0),
        drift_scale: layered(1.0),
        gain_db: layered(0.0),
        confidence: 1.0,
        tags: BTreeSet::new(),
        timing: TimingLayers {
            base: OutputSpan {
                start: TrackFrame(i64::try_from(start).unwrap_or(i64::MAX)),
                len: FrameCount(end.saturating_sub(start)),
            },
            quantize: None,
            manual: None,
        },
        ..note1()
    }
}

/// `timing.manual` を (`start`, `len`) にした音符。
pub(crate) fn with_manual(mut note: Note, start: i64, len: u64) -> Note {
    note.timing.manual = Some(OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    });
    note
}

/// 音符の中を `Voiced`・-10 dB、間を `Silence`・-60 dB にした、長さ `n` のフレーム (ホップ 1)。
pub(crate) fn standard_frames(notes: &[(u64, u64)], n: u64) -> AnalysisFrames {
    let mut runs = Vec::new();
    let mut cursor = 0;
    for &(start, end) in notes {
        if start > cursor {
            runs.push((start - cursor, FrameClass::Silence, -60.0));
        }
        runs.push((end - start, FrameClass::Voiced, -10.0));
        cursor = end;
    }
    if n > cursor {
        runs.push((n - cursor, FrameClass::Silence, -60.0));
    }
    frames(&runs, 1)
}

/// 解析のフレームを、`RandomScene::cells` と同じ 1 フレームごとの (区別, 音量 dB) にする。 ホップ 1 のフレーム用。
pub(crate) fn cells_of(frames: &AnalysisFrames) -> Vec<(FrameClass, f32)> {
    frames
        .class()
        .iter()
        .copied()
        .zip(frames.loudness_db().iter().copied())
        .collect()
}

/// `notes` にタイミングの補正の計画の値を書いた版。
pub(crate) fn applied(notes: &[Note], plan: &QuantizePlan) -> Vec<Note> {
    let mut notes = notes.to_vec();
    for &(id, value) in &plan.quantizes {
        for note in notes.iter_mut().filter(|x| x.id == id) {
            note.timing.quantize = value;
        }
    }
    notes
}

/// 音符の列を 1 つのフレーズにして、`TimeMapInput::phrases` に渡せる形にする。 音符が空なら空の列。
pub(crate) fn phrases(notes: Vec<Note>) -> Vec<Arc<Phrase>> {
    match Phrase::new(notes) {
        Some(phrase) => vec![Arc::new(phrase)],
        None => Vec::new(),
    }
}

/// 既定の数値の組とテストのサンプルレートで、`notes` を 1 つのフレーズにして時間マップを求める。
pub(crate) fn resolve_default(
    notes: Vec<Note>,
    frames: Option<&AnalysisFrames>,
    source_len: u64,
) -> super::TimeMap {
    resolve_in_phrases(vec![notes], frames, source_len)
}

/// `resolve_default` と同じで、音符の列を複数のフレーズに分けて渡す。 空のフレーズは作らない。
pub(crate) fn resolve_in_phrases(
    groups: Vec<Vec<Note>>,
    frames: Option<&AnalysisFrames>,
    source_len: u64,
) -> super::TimeMap {
    resolve_with(groups, frames, source_len, &super::TimeMapParams::default())
}

/// `resolve_in_phrases` と同じで、数値の組を受ける。
pub(crate) fn resolve_with(
    groups: Vec<Vec<Note>>,
    frames: Option<&AnalysisFrames>,
    source_len: u64,
    params: &super::TimeMapParams,
) -> super::TimeMap {
    let phrases: Vec<Arc<Phrase>> = groups.into_iter().flat_map(phrases).collect();
    super::resolve_time_map(&super::TimeMapInput {
        phrases: &phrases,
        frames,
        source_len: FrameCount(source_len),
        sample_rate: SAMPLE_RATE,
        params,
    })
}
