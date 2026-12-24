//! 時間マップの性質テスト (T14)。 任意の音符の列と任意の `manual`・自動の値で、panic せず、区分の列が両方の
//! [0, N) を覆い、音符の端が区分の写像で出力の端に写る。

use proptest::prelude::*;

use super::fixture::*;
use super::full_propagation::resolve_placements_full;
use super::layout::{TrackLayout, layout_track};
use super::params::{TimeMapParams, lengths};
use super::previous_rules::resolve_placements_previous;
use super::resolve::{Placement, resolve_placements};
use super::*;
use crate::{FrameClass, Note};

/// 音源の長さと、音符の元の範囲 (重ならない) と、各音符の `manual`。
#[derive(Debug, Clone)]
struct Scene {
    hop: u32,
    source_len: u64,
    /// (長さ (フレーム数), 区別 (0 = Voiced, 1 = Unvoiced, 2 = Silence), 音量 dB)。
    runs: Vec<(u64, u8, f32)>,
    /// (元の開始, 元の終わり, `manual` の (開始, 長さ))。
    notes: Vec<NoteSpec>,
    /// 音符ごとの自動の値 (開始, 長さ)。 `notes` と同じ順と件数。
    quantizes: Vec<Option<(i64, u64)>>,
    /// 音符の列を分けるフレーズの境 (その番号の音符から次のフレーズ)。 0 から 2 個で、1〜3 個のフレーズになる。
    cuts: Vec<usize>,
    /// 短い間の上限 (ミリ秒)。 テストのサンプルレートではフレーム数と同じ。
    short_gap_max_ms: u32,
    /// フレームごとの F0 の下がりを置く基準の高さ (セント)。
    base_cents: f64,
    /// (前の下がりからのフレーム数, 下がりのフレーム数, 下がりの高さ (セント))。
    dips: Vec<(usize, usize, f64)>,
    /// 有声の子音の上限 (ミリ秒)。
    voiced_consonant_max_ms: u32,
}

/// `manual` の開始か長さの作り方。
#[derive(Debug, Clone, Copy)]
enum ManualValue<T> {
    /// 音符の `src` の開始か長さからの差。
    Near(i64),
    /// その値そのもの。
    Exact(T),
}

/// 手の値と自動の値の作り方。 約 7 割は音符の `src` の近く (開始と長さがもとに近いと、有声の子音が 1:1 になる場面を通る)。 残りは広い範囲と両端。
fn manual_strategy() -> impl Strategy<Value = Option<(ManualValue<i64>, ManualValue<u64>)>> {
    let start = prop_oneof![
        26 => (-200i64..=200).prop_map(ManualValue::Near),
        8 => (-3000i64..8000).prop_map(ManualValue::Exact),
        1 => Just(ManualValue::Exact(i64::MIN)),
        1 => Just(ManualValue::Exact(i64::MAX)),
        1 => any::<i64>().prop_map(ManualValue::Exact),
    ];
    let len = prop_oneof![
        26 => (-200i64..=200).prop_map(ManualValue::Near),
        8 => (0u64..2500).prop_map(ManualValue::Exact),
        1 => Just(ManualValue::Exact(0u64)),
        1 => Just(ManualValue::Exact(u64::MAX)),
        1 => any::<u64>().prop_map(ManualValue::Exact),
    ];
    prop_oneof![
        2 => Just(None),
        3 => (start, len).prop_map(Some),
    ]
}

fn scene_strategy() -> impl Strategy<Value = Scene> {
    (
        1u32..=20,
        1u64..=4000,
        // 解析のフレームは音源より短いことも長いこともある。
        // 有声の子音は有声の続きの中でしか見つからないので、有声 (0) を多くする。
        prop::collection::vec(
            (
                1u64..=60,
                prop_oneof![6 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)],
                -70.0f32..-5.0,
            ),
            0..=200,
        ),
        // 音符の (前の間, 長さ, manual, 自動の値)。 前の間は 0 (くっつく) と短いものを多くする。
        prop::collection::vec(
            (
                prop_oneof![3 => Just(0u64), 3 => 1u64..=60, 5 => 0u64..400],
                1u64..800,
                manual_strategy(),
                manual_strategy(),
            ),
            0..=8,
        ),
        prop::bool::weighted(0.75),
        prop::collection::vec(1usize..8, 0..=2),
        prop_oneof![Just(0u32), 1u32..=400, Just(u32::MAX)],
        // 一定の高さに、3〜16 フレームの下がりを混ぜた F0。
        (
            6000.0f64..6500.0,
            prop::collection::vec((0usize..30, 3usize..=16, 5500.0f64..6000.0), 0..=300),
        ),
        prop_oneof![
            1 => Just(0u32),
            1 => Just(14),
            1 => Just(15),
            4 => 1u32..=400,
            2 => Just(u32::MAX),
        ],
    )
        .prop_map(
            |(hop, source_len, runs, specs, quantized, cuts, short_gap_max_ms, pitch, limit)| {
                let (base_cents, dips) = pitch;
                let mut notes = Vec::new();
                let mut quantizes = Vec::new();
                let mut cursor = 0u64;
                for (gap, len, manual, quantize) in specs {
                    let start = cursor + gap;
                    if start >= source_len {
                        break;
                    }
                    let end = (start + len).min(source_len);
                    let value = |(value_start, value_len): (ManualValue<i64>, ManualValue<u64>)| {
                        let value_start = match value_start {
                            ManualValue::Near(offset) => start as i64 + offset,
                            ManualValue::Exact(value) => value,
                        };
                        let value_len = match value_len {
                            ManualValue::Near(offset) => {
                                (end - start).saturating_add_signed(offset)
                            }
                            ManualValue::Exact(value) => value,
                        };
                        (value_start, value_len)
                    };
                    notes.push((start, end, manual.map(value)));
                    quantizes.push(quantize.filter(|_| quantized).map(value));
                    cursor = end;
                }
                Scene {
                    hop,
                    source_len,
                    runs,
                    notes,
                    quantizes,
                    cuts,
                    short_gap_max_ms,
                    base_cents,
                    dips,
                    voiced_consonant_max_ms: limit,
                }
            },
        )
}

fn output_span((start, len): (i64, u64)) -> OutputSpan {
    OutputSpan {
        start: TrackFrame(start),
        len: FrameCount(len),
    }
}

/// 場面の音符の列 (手の値と自動の値を持つ)。
fn scene_notes(scene: &Scene) -> Vec<Note> {
    let mut notes = build_notes(&scene.notes);
    for (note, &quantize) in notes.iter_mut().zip(&scene.quantizes) {
        note.timing.quantize = quantize.map(output_span);
    }
    notes
}

/// 音符の列を、`cuts` の番号の音符の手前で区切ったフレーズの列にする。 境でくっついた音符も生じる。
fn build_groups(scene: &Scene) -> Vec<Vec<Note>> {
    group_notes(scene, scene_notes(scene))
}

/// `notes` を `cuts` で区切る。
fn group_notes(scene: &Scene, notes: Vec<Note>) -> Vec<Vec<Note>> {
    let mut groups: Vec<Vec<Note>> = vec![Vec::new()];
    for (index, note) in notes.into_iter().enumerate() {
        if scene.cuts.contains(&index) {
            groups.push(Vec::new());
        }
        if let Some(group) = groups.last_mut() {
            group.push(note);
        }
    }
    groups.retain(|group| !group.is_empty());
    groups
}

fn build_frames(scene: &Scene) -> AnalysisFrames {
    let runs: Vec<(u64, FrameClass, f32)> = scene
        .runs
        .iter()
        .map(|&(len, class, db)| {
            let class = match class {
                0 => FrameClass::Voiced,
                1 => FrameClass::Unvoiced,
                _ => FrameClass::Silence,
            };
            (len, class, db)
        })
        .collect();
    let analysis = frames(&runs, scene.hop);
    let mut paints = vec![(0..analysis.len(), scene.base_cents)];
    let mut cursor = 0;
    for &(gap, len, cents) in &scene.dips {
        let start = cursor + gap;
        cursor = start + len;
        paints.push((start..cursor, cents));
    }
    with_f0(&analysis, &paints)
}

/// 区分の列のうち、元音源時刻の [start, end) にある部分。 端をまたぐ 1:1 の区分は端で切る。
fn segments_in(map: &TimeMap, start: u64, end: u64) -> Vec<TimeSegment> {
    map.segments()
        .iter()
        .filter(|segment| segment.source.start.0 < end && start < segment.source.end.0)
        .map(|segment| {
            let mut part = segment.clone();
            if matches!(part.kind, SegmentKind::Identity { .. }) {
                let from = part.source.start.0.max(start);
                let to = part.source.end.0.min(end);
                let skipped = i64::try_from(from - part.source.start.0).unwrap_or(i64::MAX);
                part.output.start.0 += skipped;
                part.output.len.0 = to - from;
                part.source.start.0 = from;
                part.source.end.0 = to;
            }
            part
        })
        .collect()
}

/// 区分の写像で元音源時刻 `at` が写る出力時刻。 区分の中は端を結ぶ直線。
fn map_point(map: &TimeMap, at: u64, source_len: u64) -> Option<i128> {
    if at == source_len {
        let last = map.segments().last()?;
        return Some(i128::from(last.output.start.0) + i128::from(last.output.len.0));
    }
    let segment = map
        .segments()
        .iter()
        .find(|s| s.source.start.0 <= at && at < s.source.end.0)?;
    let offset = i128::from(at - segment.source.start.0);
    let source_span = i128::from(segment.source.end.0 - segment.source.start.0);
    let output_len = i128::from(segment.output.len.0);
    Some(i128::from(segment.output.start.0) + offset * output_len / source_span)
}

fn check(scene: &Scene) -> Result<(), TestCaseError> {
    let notes = scene_notes(scene);
    let analysis = build_frames(scene);
    let params = TimeMapParams {
        short_gap_max_ms: scene.short_gap_max_ms,
        voiced_consonant_max_ms: scene.voiced_consonant_max_ms,
        ..TimeMapParams::default()
    };
    let resolve = || {
        resolve_with(
            build_groups(scene),
            Some(&analysis),
            scene.source_len,
            &params,
        )
    };
    let first = resolve();
    // 同じ入力から同じ結果。
    let second = resolve();
    prop_assert_eq!(&first, &second);

    // 有声の子音の上限は、音符の位置・長さ・印・伸縮比を変えない。
    let limit_zero = TimeMapParams {
        voiced_consonant_max_ms: 0,
        ..params
    };
    let without = resolve_with(
        build_groups(scene),
        Some(&analysis),
        scene.source_len,
        &limit_zero,
    );
    prop_assert_eq!(first.notes(), without.notes());
    // 手で決めた音符も自動の値もなければ区分も同じ。 長さがもとのままの音符の範囲の区分も同じ。
    // 上限が長さの下限 (15 ms) より短ければ、有声の子音はないので、区分は常に同じ。
    if notes
        .iter()
        .all(|note| note.timing.manual.is_none() && note.timing.quantize.is_none())
        || scene.voiced_consonant_max_ms < 15
    {
        prop_assert_eq!(first.segments(), without.segments());
    }
    for (&(start, end, _), resolved) in scene.notes.iter().zip(first.notes()) {
        if resolved.span.len.0 == end - start {
            prop_assert_eq!(
                segments_in(&first, start, end),
                segments_in(&without, start, end),
                "音符 [{}, {})",
                start,
                end
            );
        }
    }

    // 区分が元音源時刻と出力時刻の両方の [0, N) を隙間も重なりもなく覆う。
    let mut source_cursor = 0u64;
    let mut output_cursor = 0i128;
    for segment in first.segments() {
        prop_assert_eq!(
            segment.source.start.0,
            source_cursor,
            "{:?}",
            first.segments()
        );
        // 区分の元の長さと出力の長さは 1 以上 (`OutputSpan` の長さは 1 以上)。
        prop_assert!(segment.source.start.0 < segment.source.end.0);
        prop_assert!(segment.output.len.0 >= 1, "{:?}", first.segments());
        prop_assert_eq!(
            i128::from(segment.output.start.0),
            output_cursor,
            "{:?}",
            first.segments()
        );
        source_cursor = segment.source.end.0;
        output_cursor += i128::from(segment.output.len.0);
    }
    prop_assert_eq!(source_cursor, scene.source_len);
    prop_assert_eq!(output_cursor, i128::from(scene.source_len));

    let home = check_layers(scene, &notes, &analysis, &params, &first)?;

    // 音符の端が区分の写像で解決した出力の端に写る。 対応は単調に増える。
    let layout = layout_track(
        &notes.iter().collect::<Vec<_>>(),
        &analysis,
        scene.source_len,
        &lengths(&params, SAMPLE_RATE),
    );
    prop_assert_eq!(first.notes().len(), scene.notes.len());
    let mut previous_end = 0i128;
    for (index, resolved) in first.notes().iter().enumerate() {
        let (src_start, src_end, manual) = scene.notes[index];
        let span = resolved.span;
        let out_start = i128::from(span.start.0);
        let out_end = out_start + i128::from(span.len.0);
        prop_assert_eq!(
            map_point(&first, src_start, scene.source_len),
            Some(out_start)
        );
        prop_assert_eq!(map_point(&first, src_end, scene.source_len), Some(out_end));
        prop_assert!(out_start >= previous_end, "音符が前の音符と重なる");
        // 短い間より長い間と曲の頭の間は G 以上。
        if index == 0 || src_start - scene.notes[index - 1].1 > u64::from(scene.short_gap_max_ms) {
            prop_assert!(
                out_start - previous_end >= i128::from(layout.gaps[index].limit_len),
                "音符 {index} の前の間が G より短い"
            );
        }
        previous_end = out_end;
        prop_assert!(out_end <= i128::from(scene.source_len));
        // どの音符も最短の長さを割らない。 独立な下限は、もとの長さと、出だし 50 + 残す母音 50 の小さい方。
        prop_assert!(span.len.0 >= (src_end - src_start).min(100), "{span:?}");
        prop_assert!(span.len.0 >= layout.notes[index].min_len, "{span:?}");
        // 手で決めた音符の印は `manual` との比較で決まる。 手で決めていない音符は偽。
        match manual {
            Some((manual_start, manual_len)) => {
                prop_assert_eq!(
                    resolved.start_differs,
                    i128::from(manual_start) != out_start
                );
                prop_assert_eq!(resolved.len_differs, manual_len != span.len.0);
            }
            None => {
                prop_assert!(!resolved.start_differs && !resolved.len_differs);
            }
        }
        // テストのサンプルレートではミリ秒がそのままフレーム数。
        let limit = u64::from(scene.short_gap_max_ms);
        let previous_gap = index
            .checked_sub(1)
            .map(|previous| src_start - scene.notes[previous].1);
        // 短い間は、長さが変わらない。
        if let Some(gap) = previous_gap.filter(|gap| (1..=limit).contains(gap)) {
            let before = first.notes()[index - 1].span;
            let before_end = i128::from(before.start.0) + i128::from(before.len.0);
            prop_assert_eq!(out_start - before_end, i128::from(gap), "短い間の長さ");
        }
    }
    // 曲の終わりの間は、G (もとの間より長ければもとの間) 以上。
    if let (Some(&(_, last_end, _)), Some(gap)) = (scene.notes.last(), layout.gaps.last()) {
        let limit = gap.limit_len.min(scene.source_len - last_end);
        prop_assert!(i128::from(scene.source_len) - previous_end >= i128::from(limit));
    }
    check_auto_edges(scene, &layout, &home, &first)
}

/// 2 段の性質。 `manual` を除いた結果は P1 と一致し、収め直しは P1 を変えず、かけ直すと何も直さない。
/// 戻り値は P1。
fn check_layers(
    scene: &Scene,
    notes: &[Note],
    analysis: &AnalysisFrames,
    params: &TimeMapParams,
    first: &TimeMap,
) -> Result<Vec<OutputSpan>, TestCaseError> {
    let solve = |notes: Vec<Note>| {
        let phrases: Vec<_> = group_notes(scene, notes)
            .into_iter()
            .flat_map(phrases)
            .collect();
        let input = TimeMapInput {
            phrases: &phrases,
            frames: Some(analysis),
            source_len: FrameCount(scene.source_len),
            sample_rate: SAMPLE_RATE,
            params,
        };
        let home = PlacementSolver::new(&input).map(|solver| solver.home().to_vec());
        (
            home,
            resolve_time_map(&input),
            resolve_quantized_time_map(&input),
            settle_quantizes(&input),
        )
    };
    let (home, resolved, quantized, settled) = solve(notes.to_vec());
    prop_assert_eq!(&resolved, first);
    let Some(home) = home else {
        return Err(TestCaseError::fail("順に並んだ音符の口がない"));
    };
    let spans = |map: &TimeMap| -> Vec<OutputSpan> { map.notes().iter().map(|n| n.span).collect() };
    prop_assert_eq!(&spans(&quantized), &home);

    let mut without_manual = notes.to_vec();
    for note in &mut without_manual {
        note.timing.manual = None;
    }
    let (_, without, quantized_without, _) = solve(without_manual);
    prop_assert_eq!(&without, &quantized);
    prop_assert_eq!(&quantized_without, &quantized);

    let mut rewritten = notes.to_vec();
    for (id, value) in &settled {
        if let Some(note) = rewritten.iter_mut().find(|note| note.id == *id) {
            prop_assert!(note.timing.quantize.is_some(), "値のない音符を直した");
            note.timing.quantize = *value;
        }
    }
    let (settled_home, _, _, again) = solve(rewritten.clone());
    prop_assert_eq!(settled_home.as_ref(), Some(&home), "P1 が変わった");
    prop_assert_eq!(again, Vec::new());
    for (note, home) in rewritten.iter().zip(&home) {
        if let Some(value) = note.timing.quantize {
            prop_assert_eq!(value.start, home.start);
        }
    }
    Ok(home)
}

/// 手で決めていない音符の端が、design doc `### 時間マップ` の「端が動ける向き」と「動く量の限り」の中にある。
fn check_auto_edges(
    scene: &Scene,
    layout: &TrackLayout,
    home: &[OutputSpan],
    map: &TimeMap,
) -> Result<(), TestCaseError> {
    let notes = &scene.notes;
    // もとの位置 (P1) の開始と終わり。
    let home_start = |i: usize| i128::from(home[i].start.0);
    let home_end = |i: usize| home_start(i) + i128::from(home[i].len.0);
    let limit = u64::from(scene.short_gap_max_ms);
    // 音符 `i` が直前の音符と同じ続く列にあるか (くっつくか短い間)。
    let joined = |i: usize| i > 0 && i < notes.len() && notes[i].0 - notes[i - 1].1 <= limit;
    let rigid = |from: usize, until: usize| (from..until).all(|i| !layout.notes[i].stretchable());
    for (k, resolved) in map.notes().iter().enumerate() {
        let (_, _, manual) = notes[k];
        if manual.is_some() {
            continue;
        }
        // 同じ続く列の、手で決めた音符 (近い順)。
        let mut before = Vec::new();
        let mut i = k;
        while joined(i) {
            i -= 1;
            if notes[i].2.is_some() {
                before.push(i);
            }
        }
        let mut after = Vec::new();
        let mut i = k;
        while joined(i + 1) {
            i += 1;
            if notes[i].2.is_some() {
                after.push(i);
            }
        }
        let start = i128::from(resolved.span.start.0);
        let end = start + i128::from(resolved.span.len.0);
        for (is_end, out, src) in [(false, start, home_start(k)), (true, end, home_end(k))] {
            // この端と手で決めた音符の間の音符がすべて伸ばせない、最も近い手で決めた音符。
            let next = after
                .iter()
                .copied()
                .find(|&d| rigid(if is_end { k + 1 } else { k }, d));
            let previous = before
                .iter()
                .copied()
                .find(|&a| rigid(a + 1, if is_end { k + 1 } else { k }));
            let last_end = is_end && !joined(k + 1);
            let right = !before.is_empty() || next.is_some();
            let left = !after.is_empty() || previous.is_some() || last_end;
            let context = format!("音符 {k} の{}", if is_end { "終わり" } else { "開始" });
            prop_assert!(right || out <= src, "{context}が後ろへ動いた");
            prop_assert!(left || out >= src, "{context}が前へ動いた");
            if let Some(d) = next
                && before.is_empty()
                && !(is_end && d == k + 1)
                && let Some((wished, _)) = notes[d].2
            {
                let most = (i128::from(wished) - home_start(d)).max(0);
                prop_assert!(out <= src + most, "{context}が求められた量より後ろ");
            }
            if let Some(a) = previous
                && after.is_empty()
                && !(!is_end && a + 1 == k)
                && !last_end
                && let Some((wished, wished_len)) = notes[a].2
            {
                let src_len = home[a].len.0;
                let desired = if layout.notes[a].stretchable() {
                    wished_len.max(layout.notes[a].min_len)
                } else {
                    src_len
                };
                let hoped_end = i128::from(wished) + i128::from(desired);
                let most = (home_end(a) - hoped_end).max(0);
                prop_assert!(out >= src - most, "{context}が求められた量より前");
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        // 有声の子音を通る場面は 3% ほどなので、件数を多くする。
        cases: 1024,
        // 失敗の記録のファイル (proptest-regressions) をリポジトリに作らない
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn time_map_invariants(scene in scene_strategy()) {
        check(&scene)?;
    }

    #[test]
    fn solver_matches_the_time_map(scene in scene_strategy()) {
        check_solver(&scene)?;
    }
}

/// 解き直しの結果が、時間マップと古い解き方に一致する。
fn check_solver(scene: &Scene) -> Result<(), TestCaseError> {
    let analysis = build_frames(scene);
    let params = TimeMapParams {
        short_gap_max_ms: scene.short_gap_max_ms,
        voiced_consonant_max_ms: scene.voiced_consonant_max_ms,
        ..TimeMapParams::default()
    };
    let notes = scene_notes(scene);
    let refs: Vec<&Note> = notes.iter().collect();
    let layout = layout_track(
        &refs,
        &analysis,
        scene.source_len,
        &lengths(&params, SAMPLE_RATE),
    );
    prop_assert_eq!(
        resolve_placements(&refs, &layout, scene.source_len),
        resolve_placements_full(&refs, &layout, scene.source_len)
    );
    let phrases: Vec<_> = build_groups(scene).into_iter().flat_map(phrases).collect();
    let input = TimeMapInput {
        phrases: &phrases,
        frames: Some(&analysis),
        source_len: FrameCount(scene.source_len),
        sample_rate: SAMPLE_RATE,
        params: &params,
    };
    let solver = PlacementSolver::new(&input);
    prop_assert!(solver.is_some());
    let manuals: Vec<_> = notes.iter().map(|note| note.timing.manual).collect();
    let expected: Vec<_> = resolve_time_map(&input)
        .notes()
        .iter()
        .map(|note| note.span)
        .collect();
    prop_assert_eq!(solver.map(|solver| solver.solve(&manuals)), Some(expected));
    Ok(())
}

/// FNV-1a (64 bit)。 時間マップの結果を 1 つの値にまとめて、記録した値と比べる。
struct Fnv(u64);

impl Fnv {
    fn write(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn write_range(&mut self, range: SourceRange) {
        self.write(range.start.0);
        self.write(range.end.0);
    }

    fn write_span(&mut self, span: OutputSpan) {
        self.write(span.start.0 as u64);
        self.write(span.len.0);
    }

    /// `segments()` と `notes()` の全部の値・種類・印。
    fn write_map(&mut self, map: &TimeMap) {
        self.write(map.segments().len() as u64);
        for segment in map.segments() {
            self.write_range(segment.source);
            self.write_span(segment.output);
            match &segment.kind {
                SegmentKind::Identity { shift } => {
                    self.write(0);
                    self.write(shift.0 as u64);
                }
                SegmentKind::VowelStretch => self.write(1),
                SegmentKind::GapShrink => self.write(2),
                SegmentKind::GapExtend { material } => {
                    self.write(3);
                    self.write_range(*material);
                }
            }
        }
        self.write(map.notes().len() as u64);
        for resolved in map.notes() {
            self.write(resolved.id.0);
            self.write_span(resolved.span);
            self.write(u64::from(resolved.start_differs));
            self.write(u64::from(resolved.len_differs));
            match resolved.stretch {
                None => self.write(0),
                Some(stretch) => {
                    self.write(1);
                    self.write(stretch.ratio.to_bits());
                    self.write(u64::from(stretch.out_of_range));
                }
            }
        }
    }
}

/// 手で決めた音符の値を、もとの配置の近くにした場面。 値のとおりに置ける場面を増やす。
fn with_small_moves(mut scene: RandomScene, rng: &mut super::fixture::Rng) -> RandomScene {
    for (start, end, manual) in &mut scene.notes {
        if manual.is_some() {
            let moved = *start as i64 + rng.below(21) as i64 - 10;
            let len = (*end - *start + rng.below(3) * 5).saturating_sub(rng.below(3) * 5);
            *manual = Some((moved, len));
        }
    }
    scene
}

/// これまでの規則の配置。 手で決めた音符に、値のとおりの位置と長さに置けないものがあれば `None`。
fn previous_placements_if_met(
    notes: &[Note],
    frames: &AnalysisFrames,
    source_len: u64,
    params: &TimeMapParams,
) -> Option<Vec<Placement>> {
    let refs: Vec<&Note> = notes.iter().collect();
    let layout = layout_track(&refs, frames, source_len, &lengths(params, SAMPLE_RATE));
    let placements = resolve_placements_previous(&refs, &layout, source_len);
    refs.iter()
        .zip(&placements)
        .all(|(note, placement)| !placement.start_differs(note) && !placement.len_differs(note))
        .then_some(placements)
}

#[test]
fn limit_zero_matches_the_results_before_short_gaps() {
    // 短い間の上限が 0 のときの時間マップを、記録した値と比べる。 比べるのは、これまでの規則で手で決めた音符が
    // すべて値のとおりに置ける場面である。
    let params = TimeMapParams {
        short_gap_max_ms: 0,
        ..TimeMapParams::default()
    };
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut value_rng = Rng(0x3C6E_F372_FE94_F82B);
    let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
    let (mut compared, mut edited) = (0, 0);
    for round in 0..400 {
        let scene = random_scene(&mut rng);
        let scene = match round % 2 {
            0 => scene,
            _ => with_small_moves(scene, &mut value_rng),
        };
        let notes = build_notes(&scene.notes);
        let analysis = scene.build_frames();
        if previous_placements_if_met(&notes, &analysis, scene.source_len(), &params).is_none() {
            continue;
        }
        let map = resolve_with(vec![notes], Some(&analysis), scene.source_len(), &params);
        compared += 1;
        edited += usize::from(map.has_time_edit());
        hash.write_map(&map);
    }
    assert_eq!(
        (compared, edited, hash.0),
        (117, 26, 3_467_105_080_272_936_224)
    );
}

/// `scene` の有声のフレームの F0 を、5 フレームごとに `rng` の 5800〜6200 セントの値にしたもの。
fn wavy_frames(scene: &RandomScene, rng: &mut super::fixture::Rng) -> AnalysisFrames {
    let analysis = scene.build_frames();
    let paints: Vec<_> = (0..analysis.len())
        .step_by(5)
        .map(|start| (start..start + 5, 5800.0 + rng.below(401) as f64))
        .collect();
    with_f0(&analysis, &paints)
}

#[test]
fn voiced_limit_zero_matches_the_results_before_voiced_consonants() {
    // 有声の子音の上限が 0 のときの時間マップを、記録した値と比べる。 比べるのは、これまでの規則で手で決めた
    // 音符がすべて値のとおりに置ける場面である。 短い間の上限は 50 ミリ秒とする。
    let params = TimeMapParams {
        short_gap_max_ms: 50,
        voiced_consonant_max_ms: 0,
        ..TimeMapParams::default()
    };
    let mut rng = Rng(0x6A09_E667_F3BC_C909);
    let mut pitch_rng = Rng(0xBB67_AE85_84CA_A73B);
    let mut value_rng = Rng(0xA54F_F53A_5F1D_36F1);
    let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
    let (mut compared, mut edited) = (0, 0);
    for round in 0..400 {
        let scene = random_scene(&mut rng);
        let scene = match round % 2 {
            0 => scene,
            _ => with_small_moves(scene, &mut value_rng),
        };
        let notes = build_notes(&scene.notes);
        let analysis = wavy_frames(&scene, &mut pitch_rng);
        if previous_placements_if_met(&notes, &analysis, scene.source_len(), &params).is_none() {
            continue;
        }
        let map = resolve_with(vec![notes], Some(&analysis), scene.source_len(), &params);
        compared += 1;
        edited += usize::from(map.has_time_edit());
        hash.write_map(&map);
    }
    assert_eq!(
        (compared, edited, hash.0),
        (113, 25, 3_972_321_730_502_466_690)
    );
}

/// 短い間 (1〜10) をすべて詰めて 0 フレームにし、後ろの音符と `manual` の開始位置も詰めた分だけ前へ
/// ずらした場面と、音符ごとの、その音符より前に詰めた長さの合計。
fn close_short_gaps(scene: &RandomScene) -> (RandomScene, Vec<u64>) {
    let mut notes = Vec::new();
    let mut removed_before = Vec::new();
    let mut cells = Vec::new();
    let mut copied = 0usize;
    let mut removed = 0u64;
    let mut previous_end = None;
    for &(start, end, manual) in &scene.notes {
        if let Some(previous_end) = previous_end
            && (1..=10).contains(&(start - previous_end))
        {
            cells.extend_from_slice(&scene.cells[copied..previous_end as usize]);
            copied = start as usize;
            removed += start - previous_end;
        }
        previous_end = Some(end);
        removed_before.push(removed);
        let manual =
            manual.map(|(manual_start, len)| (manual_start.saturating_sub_unsigned(removed), len));
        notes.push((start - removed, end - removed, manual));
    }
    cells.extend_from_slice(&scene.cells[copied..]);
    (RandomScene { notes, cells }, removed_before)
}

#[test]
fn short_gaps_resolve_like_touching_notes() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    // 短い間が 1 つ以上ある場面と、10 ちょうどの間がある場面の数。
    let mut with_short_gap = 0;
    let mut with_limit_gap = 0;
    for round in 0..400 {
        let scene = random_scene_around(&mut rng, 10);
        let (closed, removed_before) = close_short_gaps(&scene);
        with_short_gap += usize::from(closed.source_len() < scene.source_len());
        with_limit_gap += usize::from(
            scene
                .notes
                .windows(2)
                .any(|pair| pair[1].0 - pair[0].1 == 10),
        );
        let resolve = |scene: &RandomScene| {
            resolve_default(
                build_notes(&scene.notes),
                Some(&scene.build_frames()),
                scene.source_len(),
            )
        };
        let original = resolve(&scene);
        let touching = resolve(&closed);
        let expected: Vec<(i64, u64)> = touching
            .notes()
            .iter()
            .zip(&removed_before)
            .map(|(n, &removed)| (n.span.start.0 + removed as i64, n.span.len.0))
            .collect();
        let actual: Vec<(i64, u64)> = original
            .notes()
            .iter()
            .map(|n| (n.span.start.0, n.span.len.0))
            .collect();
        assert_eq!(actual, expected, "round {round}: {:?}", scene.notes);
    }
    assert!(with_short_gap >= 100, "{with_short_gap}");
    assert!(with_limit_gap >= 1, "{with_limit_gap}");
}

#[test]
fn placements_match_the_previous_rules_when_every_value_is_met() {
    let params = TimeMapParams::default();
    let lengths = lengths(&params, SAMPLE_RATE);
    let mut rng = Rng(0x510E_527F_ADE6_82D1);
    let mut value_rng = Rng(0x9B05_688C_2B3E_6C1F);
    // 手で決めた音符がすべて値のとおりに置けている版の数と、そのうち配置がもとと違う版の数。
    let (mut compared, mut edited) = (0, 0);
    for round in 0..8000 {
        let scene = with_small_moves(random_scene(&mut rng), &mut value_rng);
        let notes = build_notes(&scene.notes);
        let n = scene.source_len();
        let analysis = scene.build_frames();
        let Some(previous) = previous_placements_if_met(&notes, &analysis, n, &params) else {
            continue;
        };
        let refs: Vec<&Note> = notes.iter().collect();
        let layout = layout_track(&refs, &analysis, n, &lengths);
        assert_eq!(
            resolve_placements(&refs, &layout, n),
            previous,
            "round {round}: {:?} n {n}",
            scene.notes
        );
        compared += 1;
        edited += usize::from(previous.iter().zip(&scene.notes).any(
            |(placement, &(start, end, _))| {
                (placement.start, placement.len) != (start, end - start)
            },
        ));
    }
    assert!(compared >= 1000, "{compared}");
    assert!(edited >= 500, "{edited}");
}

#[test]
fn extreme_manual_values_do_not_panic() {
    // 開始位置 i64::MIN・i64::MAX と、長さ 0・u64::MAX の組み合わせ。
    let frames = standard_frames(&[(1000, 1300), (1300, 1600), (1700, 2000)], 3000);
    // くっついた境 1300 の手前に谷のある解析。
    let dipped = with_f0(&frames, &[(1290..1300, 5900.0)]);
    let starts = [i64::MIN, -1, 0, 1500, i64::MAX];
    let lens = [0u64, 1, 300, u64::MAX];
    for &start in &starts {
        for &len in &lens {
            let notes = vec![
                with_manual(note(1, 1000, 1300), start, len),
                with_manual(note(2, 1300, 1600), start, len),
                note(3, 1700, 2000),
            ];
            for analysis in [&frames, &dipped] {
                let map = resolve_default(notes.clone(), Some(analysis), 3000);
                let total: u64 = map.segments().iter().map(|s| s.output.len.0).sum();
                assert_eq!(total, 3000, "start {start} len {len}");
                assert_eq!(map.notes().len(), 3);
                assert!(map.notes().iter().all(|n| n.span.len.0 <= 3000));
                assert!(map.segments().iter().all(|s| s.output.len.0 >= 1));
            }
            // 同じ値を自動の値にし、手の値は別の極端な値と組み合わせる。
            for &manual_start in &starts {
                let mut quantized = vec![
                    note(1, 1000, 1300),
                    with_manual(note(2, 1300, 1600), manual_start, len),
                    note(3, 1700, 2000),
                ];
                for note in &mut quantized {
                    note.timing.quantize = Some(output_span((start, len)));
                }
                let map = resolve_default(quantized, Some(&frames), 3000);
                let total: u64 = map.segments().iter().map(|s| s.output.len.0).sum();
                assert_eq!(total, 3000, "start {start} len {len} manual {manual_start}");
                assert!(map.notes().iter().all(|n| n.span.len.0 >= 100));
                assert!(map.segments().iter().all(|s| s.output.len.0 >= 1));
            }
        }
    }
}

#[test]
fn w1_random_scenes_map_there_and_back() {
    let mut rng = Rng(0xC2B2_AE3D_27D4_EB4F);
    let mut fraction_rng = Rng(0x1656_67B1_9E37_79F9);
    // 母音の伸縮がある場面と、間の伸縮がある場面の数。
    let mut with_vowel = 0;
    let mut with_gap = 0;
    for round in 0..400 {
        let scene = random_scene(&mut rng);
        let source_len = scene.source_len();
        let map = resolve_default(
            build_notes(&scene.notes),
            Some(&scene.build_frames()),
            source_len,
        );
        let has = |matches: fn(&SegmentKind) -> bool| {
            map.segments().iter().any(|segment| matches(&segment.kind))
        };
        with_vowel += usize::from(has(|kind| *kind == SegmentKind::VowelStretch));
        with_gap += usize::from(has(|kind| {
            matches!(kind, SegmentKind::GapShrink | SegmentKind::GapExtend { .. })
        }));

        // [0, N] の整数の時刻と、その間の端数の時刻を、小さい順に写す。
        let mut previous = f64::NEG_INFINITY;
        for whole in 0..=source_len {
            let fraction = (1 + fraction_rng.below(999)) as f64 / 1000.0;
            let times = [whole as f64, whole as f64 + fraction];
            for time in times.into_iter().filter(|&time| time <= source_len as f64) {
                let output = map.output_at(time);
                assert!(output > previous, "round {round}: {time} で増えていない");
                previous = output;
                let back = map.source_at(output);
                assert!(
                    (back - time).abs() <= 1e-6,
                    "round {round}: {time} → {output} → {back}"
                );
                let there = map.output_at(map.source_at(time));
                assert!(
                    (there - time).abs() <= 1e-6,
                    "round {round}: 逆向きの {time} → {there}"
                );
            }
        }

        // 音符の端は、解決した後の端に誤差なく写り、解決した後の端は `src` の端に誤差なく写る。
        for (&(start, end, _), resolved) in scene.notes.iter().zip(map.notes()) {
            let out_start = resolved.span.start.0 as f64;
            let out_end = out_start + resolved.span.len.0 as f64;
            assert_eq!(map.output_at(start as f64), out_start, "round {round}");
            assert_eq!(map.output_at(end as f64), out_end, "round {round}");
            assert_eq!(map.source_at(out_start), start as f64, "round {round}");
            assert_eq!(map.source_at(out_end), end as f64, "round {round}");
        }
    }
    assert!(with_vowel >= 100, "{with_vowel}");
    assert!(with_gap >= 100, "{with_gap}");
}

#[test]
fn w1_outputs_at_ascending_matches_output_at_in_random_scenes() {
    let mut rng = Rng(0x9E6C_63D0_676A_9A99);
    let mut edited = 0;
    for round in 0..400 {
        let scene = random_scene(&mut rng);
        let source_len = scene.source_len();
        let map = resolve_default(
            build_notes(&scene.notes),
            Some(&scene.build_frames()),
            source_len,
        );
        edited += usize::from(map.has_time_edit());
        // 0 より前から N より後まで、同じ値の繰り返し、細かい歩み、区分を飛び越す歩みを混ぜる
        let mut sources = Vec::new();
        let mut time = -(rng.below(50) as f64);
        while time <= source_len as f64 + 50.0 {
            sources.push(time);
            time += match rng.below(10) {
                0 => 0.0,
                1..=6 => rng.below(4000) as f64 / 1000.0,
                7 | 8 => rng.below(60) as f64,
                _ => rng.below(800) as f64,
            };
        }
        let actual: Vec<u64> = map
            .outputs_at_ascending(sources.iter().copied())
            .map(f64::to_bits)
            .collect();
        let expected: Vec<u64> = sources
            .iter()
            .map(|&source| map.output_at(source).to_bits())
            .collect();
        assert_eq!(actual, expected, "round {round}");
    }
    assert!(edited >= 100, "{edited}");
}
