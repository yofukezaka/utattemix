//! レンダリング結果のキャッシュ (容量上限つきの LRU) とそのキー。

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use vox_model::{AnalysisHash, Phrase, PitchMarksHash, SourceHash, SourceRange};

use crate::renderer::RenderedSegment;

/// キャッシュの容量の既定値 (バイト)。
pub const DEFAULT_RENDER_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// どの音源から作った結果かが分かるキー。 `RenderCache` が、使わなくなった音源の結果を取り除くのに使う。
pub trait SourceKeyed {
    /// 結果を作った音源。
    fn source(&self) -> SourceHash;
}

impl SourceKeyed for RenderKey {
    fn source(&self) -> SourceHash {
        self.source
    }
}

/// レンダリング結果のキャッシュキー。 レンダリングの結果を決める値だけを持つ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RenderKey {
    source: SourceHash,
    analysis: AnalysisHash,
    pitch_marks: PitchMarksHash,
    range: SourceRange,
    /// 目標のピッチカーブを求める範囲。 `new` では `range` と同じ。
    target: SourceRange,
    sample_rate: u32,
    method: &'static str,
    notes: Vec<NoteKey>,
}

/// 音符のうち、レンダリングの結果を決める値。 浮動小数点数は `to_bits()` で持つ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct NoteKey {
    src: SourceRange,
    center_base: u64,
    center_effective: u64,
    modulation_scale: u64,
    drift_scale: u64,
    muted: bool,
    /// 描いたカーブの区間ごとの `(元音源時刻, float_bits(相対値))` の列。 描いたカーブがなければ空の列。
    curve: Vec<Vec<(u64, u64)>>,
}

impl RenderKey {
    pub fn new(
        source: SourceHash,
        analysis: AnalysisHash,
        pitch_marks: PitchMarksHash,
        phrase: &Phrase,
        range: SourceRange,
        sample_rate: u32,
        method: &'static str,
    ) -> RenderKey {
        RenderKey::with_target(
            source,
            analysis,
            pitch_marks,
            phrase,
            range,
            range,
            sample_rate,
            method,
        )
    }

    /// 書き出す範囲 `range` と、目標のピッチカーブを求める範囲 `target` を分けたキー。
    /// `target` が `range` と同じなら `new` と同じキーになる。
    #[allow(clippy::too_many_arguments)]
    pub fn with_target(
        source: SourceHash,
        analysis: AnalysisHash,
        pitch_marks: PitchMarksHash,
        phrase: &Phrase,
        range: SourceRange,
        target: SourceRange,
        sample_rate: u32,
        method: &'static str,
    ) -> RenderKey {
        RenderKey {
            source,
            analysis,
            pitch_marks,
            range,
            target,
            sample_rate,
            method,
            notes: note_keys(phrase),
        }
    }

    pub fn source(&self) -> SourceHash {
        self.source
    }
}

/// フレーズの音符ごとの、レンダリングの結果を決める値。
pub(crate) fn note_keys(phrase: &Phrase) -> Vec<NoteKey> {
    phrase
        .notes()
        .iter()
        .map(|note| NoteKey {
            src: note.src,
            center_base: float_bits(note.center.base.0),
            center_effective: float_bits(note.effective_center().0),
            modulation_scale: float_bits(note.modulation_scale.effective()),
            drift_scale: float_bits(note.drift_scale.effective()),
            muted: note.muted,
            curve: note.curve_override.as_ref().map_or_else(Vec::new, |curve| {
                curve
                    .spans()
                    .iter()
                    .map(|span| {
                        span.points()
                            .iter()
                            .map(|(frame, relative)| (frame.0, float_bits(relative.0)))
                            .collect()
                    })
                    .collect()
            }),
        })
        .collect()
}

/// `-0.0` を `0.0` にそろえてから `to_bits()` で持つ (`==` で等しい値を同じキーにする)。
fn float_bits(value: f64) -> u64 {
    let normalized = if value == 0.0 { 0.0 } else { value };
    normalized.to_bits()
}

/// キャッシュの 1 件。
struct Entry {
    rendered: Arc<RenderedSegment>,
    /// 容量 (バイト)。
    bytes: usize,
    /// 最後に使った通し番号。 大きいほど最近。
    last_used: u64,
}

/// レンダリング結果のキャッシュ。 容量の合計が上限を超える間、最も長く使われていないものを外す。
pub struct RenderCache<K = RenderKey> {
    entries: HashMap<K, Entry>,
    capacity: usize,
    used: usize,
    /// 使用の通し番号のカウンター。
    tick: u64,
}

impl<K: Clone + Eq + Hash + SourceKeyed> RenderCache<K> {
    pub fn new() -> RenderCache<K> {
        RenderCache::with_capacity(DEFAULT_RENDER_CACHE_BYTES)
    }

    pub fn with_capacity(bytes: usize) -> RenderCache<K> {
        RenderCache {
            entries: HashMap::new(),
            capacity: bytes,
            used: 0,
            tick: 0,
        }
    }

    /// 当たれば最近使ったことにする。
    pub fn get(&mut self, key: &K) -> Option<Arc<RenderedSegment>> {
        self.tick += 1;
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.tick;
        Some(Arc::clone(&entry.rendered))
    }

    /// 容量は `samples.len() * 4` バイト。 合計が上限を超える間、最も長く使われていないものを外す。
    /// 入れたもの自身が上限を超えるなら保持しない。
    pub fn insert(&mut self, key: K, rendered: Arc<RenderedSegment>) {
        if let Some(old) = self.entries.remove(&key) {
            self.used -= old.bytes;
        }
        let bytes = rendered.samples.len().saturating_mul(4);
        if bytes > self.capacity {
            return;
        }
        self.tick += 1;
        self.used += bytes;
        self.entries.insert(
            key,
            Entry {
                rendered,
                bytes,
                last_used: self.tick,
            },
        );
        while self.used > self.capacity {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.used -= removed.bytes;
            }
        }
    }

    /// 持っている結果の一覧 (順序は決めない)。 最近使ったかは変えない。
    pub fn entries(&self) -> impl Iterator<Item = (&K, &Arc<RenderedSegment>)> {
        self.entries
            .iter()
            .map(|(key, entry)| (key, &entry.rendered))
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `keep` に含まれないソースの結果をすべて取り除く。
    pub fn retain_sources(&mut self, keep: &HashSet<SourceHash>) {
        self.entries.retain(|key, _| keep.contains(&key.source()));
        self.used = self.entries.values().map(|entry| entry.bytes).sum();
    }
}

impl<K: Clone + Eq + Hash + SourceKeyed> Default for RenderCache<K> {
    fn default() -> Self {
        RenderCache::new()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use vox_model::{
        Cents, CurveOverride, CurveSpan, FrameCount, Layered, Note, NoteId, OutputSpan,
        SourceFrame, TimingLayers, TrackFrame,
    };

    use super::*;
    use crate::{GapKey, TimeRenderParams};

    fn span(start: u64, end: u64) -> SourceRange {
        SourceRange {
            start: SourceFrame(start),
            end: SourceFrame(end),
        }
    }

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    fn note(start: u64, end: u64) -> Note {
        let layered = |base| Layered {
            base,
            auto: None,
            manual: None,
        };
        Note {
            id: NoteId(1),
            src: span(start, end),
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
                    start: TrackFrame(start as i64),
                    len: FrameCount(end - start),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    fn phrase_of(note: Note) -> Phrase {
        Phrase::new(vec![note]).expect("1 音符")
    }

    fn key_with(source: u8, range: SourceRange, method: &'static str) -> RenderKey {
        RenderKey::new(
            hash(source),
            AnalysisHash([1; 32]),
            PitchMarksHash([2; 32]),
            &phrase_of(note(100, 200)),
            range,
            48000,
            method,
        )
    }

    fn key(source: u8) -> RenderKey {
        key_with(source, span(0, 300), "psola-1")
    }

    fn key_of_note(note: Note) -> RenderKey {
        RenderKey::new(
            hash(1),
            AnalysisHash([1; 32]),
            PitchMarksHash([2; 32]),
            &phrase_of(note),
            span(0, 300),
            48000,
            "psola-1",
        )
    }

    /// `bytes` バイト (`bytes / 4` サンプル) の結果。
    fn rendered(bytes: usize, fill: f32) -> Arc<RenderedSegment> {
        Arc::new(RenderedSegment {
            range: span(0, (bytes / 4) as u64),
            samples: vec![fill; bytes / 4],
        })
    }

    #[test]
    fn s6_total_bytes_never_exceed_the_capacity() {
        let mut cache = RenderCache::with_capacity(100);
        cache.insert(key(1), rendered(40, 1.0));
        cache.insert(key(2), rendered(40, 2.0));
        // 合計 80 バイトは上限の内
        assert_eq!(cache.used_bytes(), 80);
        assert_eq!(cache.len(), 2);

        cache.insert(key(3), rendered(40, 3.0));

        // 合計 120 バイトは上限の外。 最初に入れたものを外して 80 バイト
        assert_eq!(cache.used_bytes(), 80);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&key(1)).is_none());
        assert!(cache.get(&key(2)).is_some());
        assert!(cache.get(&key(3)).is_some());
    }

    #[test]
    fn a_total_exactly_at_the_capacity_is_kept() {
        let mut cache = RenderCache::with_capacity(100);
        cache.insert(key(1), rendered(40, 1.0));
        cache.insert(key(2), rendered(60, 2.0));
        assert_eq!(cache.used_bytes(), 100);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&key(1)).is_some());
        // 4 バイト増えて 104 バイトになると、最も長く使われていない key(2) (60 バイト) が外れる
        cache.insert(key(3), rendered(4, 3.0));
        assert_eq!(cache.used_bytes(), 44);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&key(2)).is_none());
    }

    #[test]
    fn s6_least_recently_used_is_evicted_first() {
        let mut cache = RenderCache::with_capacity(100);
        cache.insert(key(1), rendered(40, 1.0));
        cache.insert(key(2), rendered(40, 2.0));
        assert!(cache.get(&key(1)).is_some());

        cache.insert(key(3), rendered(40, 3.0));

        assert!(cache.get(&key(2)).is_none());
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(3)).is_some());
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn an_entry_larger_than_the_capacity_is_returned_but_not_kept() {
        let mut cache = RenderCache::with_capacity(100);
        cache.insert(key(1), rendered(40, 1.0));
        let big = rendered(104, 9.0);
        cache.insert(key(2), Arc::clone(&big));
        // 上限を超える 1 つの結果は保持しない。 ほかの結果は上限の内なので残す
        assert!(cache.get(&key(2)).is_none());
        assert!(cache.get(&key(1)).is_some());
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.used_bytes(), 40);
        // 呼び出し側が持つ Arc はそのまま読める
        assert_eq!(big.samples.len(), 26);
        assert_eq!(big.samples[25], 9.0);

        let mut empty = RenderCache::with_capacity(100);
        empty.insert(key(3), rendered(104, 9.0));
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.used_bytes(), 0);
        // ちょうど上限の 100 バイトは保持する
        empty.insert(key(4), rendered(100, 8.0));
        assert_eq!(empty.len(), 1);
        assert_eq!(empty.used_bytes(), 100);
    }

    #[test]
    fn s6_evicted_result_stays_alive_while_referenced() {
        let mut cache = RenderCache::with_capacity(100);
        let first = rendered(40, 1.0);
        cache.insert(key(1), Arc::clone(&first));
        assert_eq!(Arc::strong_count(&first), 2);
        cache.insert(key(2), rendered(40, 2.0));
        cache.insert(key(3), rendered(40, 3.0));

        assert!(cache.get(&key(1)).is_none());
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(first.samples, vec![1.0; 10]);
    }

    #[test]
    fn rd2_the_same_key_hits() {
        let mut cache = RenderCache::with_capacity(1000);
        let stored = rendered(40, 1.0);
        cache.insert(key(1), Arc::clone(&stored));
        let hit = cache.get(&key(1)).expect("同じキーは当たる");
        assert!(Arc::ptr_eq(&stored, &hit));
        // 同じキーを入れ直しても 1 件のまま、容量は二重に数えない
        cache.insert(key(1), rendered(40, 2.0));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.used_bytes(), 40);
    }

    #[test]
    fn rd3_a_different_source_range_or_method_does_not_hit() {
        let mut cache = RenderCache::with_capacity(1000);
        cache.insert(key_with(1, span(0, 300), "psola-1"), rendered(40, 1.0));
        assert!(cache.get(&key_with(2, span(0, 300), "psola-1")).is_none());
        assert!(cache.get(&key_with(1, span(0, 299), "psola-1")).is_none());
        assert!(cache.get(&key_with(1, span(1, 300), "psola-1")).is_none());
        assert!(cache.get(&key_with(1, span(0, 300), "psola-2")).is_none());
        assert!(cache.get(&key_with(1, span(0, 300), "psola-1")).is_some());
    }

    #[test]
    fn the_key_reports_its_source() {
        assert_eq!(key(7).source(), hash(7));
    }

    #[test]
    fn t1_t2_kept_source_stays_and_dropped_source_goes() {
        let mut cache = RenderCache::with_capacity(1000);
        let kept = rendered(40, 1.0);
        cache.insert(key(1), Arc::clone(&kept));
        cache.insert(key(2), rendered(40, 2.0));

        cache.retain_sources(&HashSet::from([hash(1)]));

        assert_eq!(cache.len(), 1);
        assert_eq!(cache.used_bytes(), 40);
        assert!(Arc::ptr_eq(&kept, &cache.get(&key(1)).expect("残る")));
        assert!(cache.get(&key(2)).is_none());
    }

    #[test]
    fn t3_all_ranges_of_a_source_follow_the_source() {
        let mut cache = RenderCache::with_capacity(1000);
        for source in [1, 2] {
            cache.insert(key_with(source, span(0, 300), "psola-1"), rendered(40, 1.0));
            cache.insert(
                key_with(source, span(100, 200), "psola-1"),
                rendered(40, 1.0),
            );
        }
        assert_eq!(cache.len(), 4);

        cache.retain_sources(&HashSet::from([hash(2)]));

        assert_eq!(cache.len(), 2);
        assert_eq!(cache.used_bytes(), 80);
        assert!(cache.get(&key_with(2, span(0, 300), "psola-1")).is_some());
        assert!(cache.get(&key_with(2, span(100, 200), "psola-1")).is_some());
        assert!(cache.get(&key_with(1, span(0, 300), "psola-1")).is_none());
        assert!(cache.get(&key_with(1, span(100, 200), "psola-1")).is_none());
    }

    #[test]
    fn t4_empty_set_removes_everything() {
        let mut cache = RenderCache::with_capacity(1000);
        cache.retain_sources(&HashSet::new()); // 空のキャッシュでも失敗しない
        assert!(cache.is_empty());
        cache.insert(key(1), rendered(40, 1.0));
        cache.insert(key(2), rendered(40, 2.0));
        assert_eq!(cache.len(), 2);
        cache.retain_sources(&HashSet::new());
        assert!(cache.is_empty());
        assert_eq!(cache.used_bytes(), 0);
    }

    #[test]
    fn t5_a_kept_source_still_hits_after_retain() {
        let mut cache = RenderCache::with_capacity(1000);
        cache.insert(key(1), rendered(40, 1.0));
        cache.insert(key(2), rendered(40, 2.0));
        cache.retain_sources(&HashSet::from([hash(1), hash(3)]));
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(2)).is_none());
    }

    #[test]
    fn entries_lists_every_result_without_changing_the_order() {
        let mut cache = RenderCache::with_capacity(100);
        cache.insert(key(1), rendered(40, 1.0));
        cache.insert(key(2), rendered(40, 2.0));

        let mut listed: Vec<(u8, f32)> = cache
            .entries()
            .map(|(key, result)| (key.source().0[0], result.samples[0]))
            .collect();
        listed.sort_by_key(|(source, _)| *source);

        assert_eq!(listed, vec![(1, 1.0), (2, 2.0)]);
        // 一覧は「最近使った」の順を変えないので、次に入れると、最初に入れたものが外れる
        cache.insert(key(3), rendered(40, 3.0));
        assert!(cache.get(&key(1)).is_none());
        assert!(cache.get(&key(2)).is_some());
    }

    fn gap_key(source: u8) -> GapKey {
        GapKey::new(
            hash(source),
            FrameCount(1_000),
            span(0, 100),
            None,
            10,
            &TimeRenderParams::default(),
            48_000,
            "gap-1",
        )
    }

    #[test]
    fn a_cache_of_another_key_type_evicts_and_retains_the_same_way() {
        let mut cache: RenderCache<GapKey> = RenderCache::with_capacity(100);
        cache.insert(gap_key(1), rendered(40, 1.0));
        cache.insert(gap_key(2), rendered(40, 2.0));
        assert!(cache.get(&gap_key(1)).is_some());

        // 120 バイトは上限の外。 最も長く使われていない gap_key(2) が外れる
        cache.insert(gap_key(3), rendered(40, 3.0));
        assert_eq!(cache.used_bytes(), 80);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&gap_key(2)).is_none());

        cache.retain_sources(&HashSet::from([hash(3)]));
        assert_eq!(cache.used_bytes(), 40);
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&gap_key(3)).is_some());
        assert!(cache.get(&gap_key(1)).is_none());
    }

    #[test]
    fn s16_same_effective_values_make_the_same_key() {
        let plain = key_of_note(note(100, 200));

        // 中心音高: manual が base と同じ値でも、manual なしと同じキー
        let mut same_center = note(100, 200);
        same_center.center.manual = Some(Cents(6000.0));
        assert_eq!(key_of_note(same_center), plain);
        // manual が base + 1 セントなら違うキー
        let mut shifted_center = note(100, 200);
        shifted_center.center.manual = Some(Cents(6001.0));
        assert_ne!(key_of_note(shifted_center), plain);

        // 揺れの倍率
        let mut same_modulation = note(100, 200);
        same_modulation.modulation_scale.manual = Some(1.0);
        assert_eq!(key_of_note(same_modulation), plain);
        let mut other_modulation = note(100, 200);
        other_modulation.modulation_scale.manual = Some(1.5);
        assert_ne!(key_of_note(other_modulation), plain);

        // ドリフトの倍率
        let mut same_drift = note(100, 200);
        same_drift.drift_scale.manual = Some(1.0);
        assert_eq!(key_of_note(same_drift), plain);
        let mut other_drift = note(100, 200);
        other_drift.drift_scale.manual = Some(0.5);
        assert_ne!(key_of_note(other_drift), plain);
    }

    #[test]
    fn e1_held_note_makes_the_same_key_as_a_note_without_auto() {
        let corrected = |auto: Option<f64>, held: bool| {
            let mut note = note(100, 200);
            note.muted = true;
            note.center.auto = auto.map(Cents);
            note.pitch_correction_held = held;
            note
        };
        let plain = key_of_note(corrected(None, false));
        assert_eq!(key_of_note(corrected(Some(6200.0), true)), plain);
        // 印がなければ auto が有効値になり、違うキー
        assert_ne!(key_of_note(corrected(Some(6200.0), false)), plain);
    }

    /// `note(100, 200)` の中に収まる、区間の列 `spans` (各区間は点の列) のカーブ。
    fn curve_of_spans(spans: Vec<Vec<(u64, f64)>>) -> CurveOverride {
        let drawn_spans = spans
            .into_iter()
            .map(|points| {
                CurveSpan::new(
                    points
                        .into_iter()
                        .map(|(frame, cents)| (SourceFrame(frame), Cents(cents)))
                        .collect(),
                )
                .expect("2 点以上で増加する区間")
            })
            .collect();
        CurveOverride::new(drawn_spans, span(100, 200)).expect("音符の中に収まる")
    }

    /// `note(100, 200)` の中に収まる、点の列 `points` の 1 区間のカーブ。
    fn curve_of(points: Vec<(u64, f64)>) -> CurveOverride {
        curve_of_spans(vec![points])
    }

    fn key_with_curve(curve: Option<CurveOverride>) -> RenderKey {
        let mut with_curve = note(100, 200);
        with_curve.curve_override = curve;
        key_of_note(with_curve)
    }

    #[test]
    fn cd8_curve_override_changes_the_key() {
        let plain = key_with_curve(None);
        let drawn = key_with_curve(Some(curve_of(vec![(120, 0.0), (140, -40.0)])));
        assert_ne!(drawn, plain, "描いたカーブの有無でキーが変わる");

        let one_value_apart = key_with_curve(Some(curve_of(vec![(120, 0.0), (140, -41.0)])));
        assert_ne!(one_value_apart, drawn, "点の値が 1 つ違えばキーが変わる");

        let one_frame_apart = key_with_curve(Some(curve_of(vec![(120, 0.0), (141, -40.0)])));
        assert_ne!(one_frame_apart, drawn, "点の時刻が 1 つ違えばキーが変わる");

        let same = key_with_curve(Some(curve_of(vec![(120, 0.0), (140, -40.0)])));
        assert_eq!(same, drawn, "同じ点の列ならキーが等しい");

        let negative_zero = key_with_curve(Some(curve_of(vec![(120, -0.0), (140, -40.0)])));
        assert_eq!(negative_zero, drawn, "-0.0 と 0.0 は同じキー");

        // 区間が 2 つ以上のカーブ。 区間の切れ目が違えば音が変わるので、キーで区別する
        let two_spans = key_with_curve(Some(curve_of_spans(vec![
            vec![(110, 0.0), (120, 10.0)],
            vec![(150, 20.0), (160, 30.0)],
        ])));
        let one_span = key_with_curve(Some(curve_of_spans(vec![vec![
            (110, 0.0),
            (120, 10.0),
            (150, 20.0),
            (160, 30.0),
        ]])));
        assert_ne!(
            two_spans, one_span,
            "同じ点でも区間の切れ目が違えばキーが変わる"
        );

        let second_span_value_apart = key_with_curve(Some(curve_of_spans(vec![
            vec![(110, 0.0), (120, 10.0)],
            vec![(150, 20.0), (160, 31.0)],
        ])));
        assert_ne!(
            second_span_value_apart, two_spans,
            "2 つ目の区間の点の値が 1 つ違えばキーが変わる"
        );
    }

    #[test]
    fn the_note_range_and_mute_change_the_key() {
        let plain = key_of_note(note(100, 200));
        assert_ne!(key_of_note(note(100, 201)), plain);
        assert_ne!(key_of_note(note(101, 200)), plain);
        let mut muted = note(100, 200);
        muted.muted = true;
        assert_ne!(key_of_note(muted), plain);
        // 解析値の中心音高 (base) が違えば、有効値が同じでも違うキー
        let mut other_base = note(100, 200);
        other_base.center.base = Cents(5900.0);
        other_base.center.manual = Some(Cents(6000.0));
        let mut manual_same_as_plain = note(100, 200);
        manual_same_as_plain.center.manual = Some(Cents(6000.0));
        assert_ne!(key_of_note(other_base), key_of_note(manual_same_as_plain));
    }

    #[test]
    fn the_phrase_notes_all_count() {
        let two = |second_end| {
            let phrase = Phrase::new(vec![note(100, 200), note(200, second_end)]).expect("2 音符");
            RenderKey::new(
                hash(1),
                AnalysisHash([1; 32]),
                PitchMarksHash([2; 32]),
                &phrase,
                span(0, 300),
                48000,
                "psola-1",
            )
        };
        assert_eq!(two(250), two(250));
        assert_ne!(two(250), two(251));
        assert_ne!(two(250), key_of_note(note(100, 200)));
    }

    #[test]
    fn negative_zero_and_zero_make_the_same_key() {
        let mut negative = note(100, 200);
        negative.drift_scale.manual = Some(-0.0);
        let mut positive = note(100, 200);
        positive.drift_scale.manual = Some(0.0);
        assert_eq!(key_of_note(negative), key_of_note(positive));
        // 0.0 と、ごく小さい値は別のキー
        let mut tiny = note(100, 200);
        tiny.drift_scale.manual = Some(1.0e-300);
        let mut zero = note(100, 200);
        zero.drift_scale.manual = Some(0.0);
        assert_ne!(key_of_note(tiny), key_of_note(zero));
    }

    #[test]
    fn gain_and_timing_do_not_change_the_key() {
        let plain = key_of_note(note(100, 200));
        let mut gain = note(100, 200);
        gain.gain_db.manual = Some(-6.0);
        assert_eq!(key_of_note(gain), plain);
        let mut timing = note(100, 200);
        timing.timing.manual = Some(OutputSpan {
            start: TrackFrame(5000),
            len: FrameCount(77),
        });
        assert_eq!(key_of_note(timing), plain);
    }

    #[test]
    fn analysis_and_pitch_marks_change_the_key() {
        let build = |analysis: u8, marks: u8, rate: u32| {
            RenderKey::new(
                hash(1),
                AnalysisHash([analysis; 32]),
                PitchMarksHash([marks; 32]),
                &phrase_of(note(100, 200)),
                span(0, 300),
                rate,
                "psola-1",
            )
        };
        let base = build(1, 2, 48000);
        assert_eq!(build(1, 2, 48000), base);
        assert_ne!(build(9, 2, 48000), base);
        assert_ne!(build(1, 9, 48000), base);
        assert_ne!(build(1, 2, 44100), base);
    }

    fn with_target_key(range: SourceRange, target: SourceRange) -> RenderKey {
        RenderKey::with_target(
            hash(1),
            AnalysisHash([1; 32]),
            PitchMarksHash([2; 32]),
            &phrase_of(note(100, 200)),
            range,
            target,
            48000,
            "psola-1",
        )
    }

    fn hash_of(key: &RenderKey) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn with_target_equal_to_the_range_matches_new() {
        let new = key_with(1, span(0, 300), "psola-1");
        let same = with_target_key(span(0, 300), span(0, 300));
        assert_eq!(same, new);
        assert_eq!(hash_of(&same), hash_of(&new));
        let mut cache = RenderCache::with_capacity(1000);
        cache.insert(new, rendered(40, 1.0));
        assert!(cache.get(&same).is_some());
    }

    #[test]
    fn a_different_target_changes_the_key() {
        let plain = with_target_key(span(10, 300), span(0, 300));
        assert_eq!(plain, with_target_key(span(10, 300), span(0, 300)));
        assert_ne!(plain, with_target_key(span(10, 300), span(1, 300)));
        assert_ne!(plain, with_target_key(span(10, 300), span(0, 301)));
        assert_ne!(plain, with_target_key(span(10, 300), span(10, 300)));
        // 書き出す範囲だけが違っても別のキー
        assert_ne!(plain, with_target_key(span(11, 300), span(0, 300)));
    }
}
