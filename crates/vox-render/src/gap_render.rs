//! 間のレンダリング: フレーズの間の、時間マップの「縮める」「延ばす」の区分の音を作る。

use std::ops::Range;

use vox_dsp::{gap_extend, gap_shrink};
use vox_model::SourceRange;

use crate::renderer::{frame_index, frames_in_ms};
use crate::{SourceSamples, TimeRenderParams};

/// 間のレンダリングの手法の名前と版。 キャッシュキーに入れる。
pub const GAP_METHOD: &str = "gap-1";

/// `render_gap` の入力。
pub struct GapRenderInput<'a> {
    /// 音源。
    pub source: &'a dyn SourceSamples,
    /// 間の元音源時刻の範囲 (最も静かな所)。 出力の両端は、この範囲の両端のサンプルになる。
    pub region: SourceRange,
    /// 延ばす区分だけが持つ、素材を広げてよい範囲 (`region` を含む)。
    pub material: Option<SourceRange>,
    /// 出力の長さ (フレーム数)。
    pub output_len: u64,
    /// 時間を変えるレンダリングの数値。 `joint_ms`・`repeat_min_ms`・`repeat_max_ms` を読む。
    pub params: &'a TimeRenderParams,
}

/// 間の音を作る。 インターリーブで、長さは `output_len × チャンネル数`。
///
/// 出力が `region` 以下なら縮める (`vox_dsp::gap_shrink`)、長ければ延ばす (`vox_dsp::gap_extend`)。 延ばすときの
/// 素材は `region` (最も静かな所) で、繰り返す長さの下限 (`repeat_min_ms`) に足りなければ、`material` の中で
/// `region` の前後に広げて下限にする。 片側が足りなければ反対側へ寄せ、広げても足りなければある分だけ使う。
/// `material` が `region` を含まない (前提が破られた) ときは広げない。
/// 範囲が音源の外にはみ出す部分は読まない (音源の中だけを使う)。 同じ入力からは、ビット単位で同じ結果を返す。
/// チャンネルごとに同じ処理をかける。 panic しない。 チャンネル数が 0 か、`output_len × チャンネル数` が usize に収まらないなら空を返す。
pub fn render_gap(input: &GapRenderInput<'_>) -> Vec<f32> {
    let channels = usize::from(input.source.channels());
    let output_len = frame_index(input.output_len);
    let Some(total) = output_len.checked_mul(channels) else {
        return Vec::new();
    };
    if total == 0 {
        return Vec::new();
    }
    let sample_rate = input.source.sample_rate();
    let params = input.params;
    let joint = frames_in_ms(sample_rate, u64::from(params.joint_ms));
    let repeat = (
        frames_in_ms(sample_rate, u64::from(params.repeat_min_ms)),
        frames_in_ms(sample_rate, u64::from(params.repeat_max_ms)),
    );
    let samples = input.source.interleaved();
    let frames = frame_index(input.source.frames().0).min(samples.len() / channels);
    let region = clamp_range(input.region, frames);
    let region_len = region.end - region.start;
    let material = widened_material(input.region, input.material, repeat.0, frames);

    let mut out = vec![0.0_f32; total];
    for channel in 0..channels {
        let read = |range: &Range<usize>| -> Vec<f32> {
            range
                .clone()
                .map(|frame| samples[frame * channels + channel])
                .collect()
        };
        let region_samples = read(&region);
        let rendered = if output_len <= region_len {
            gap_shrink(&region_samples, output_len, joint)
        } else {
            gap_extend(&region_samples, &read(&material), output_len, joint, repeat)
        };
        for (frame, value) in rendered.into_iter().take(output_len).enumerate() {
            out[frame * channels + channel] = value;
        }
    }
    out
}

/// 範囲を、音源のフレーム数 `frames` の中に切り詰める。
fn clamp_range(range: SourceRange, frames: usize) -> Range<usize> {
    let end = frame_index(range.end.0).min(frames);
    let start = frame_index(range.start.0).min(end);
    start..end
}

/// 延ばすときの素材の範囲 (音源のフレーム `frames` の中に切り詰めた、フレームの範囲)。 `region` が `repeat_min`
/// 以上なら `region` のまま。 足りなければ `material` の中で、`region` の前後に半分ずつ広げて `repeat_min` にする。
/// 片側が足りなければ反対側へ寄せ、広げても足りなければ `material` の全体。 `material` がない、または `region` を
/// 含まないときは `region` のまま。 間のレンダリングのキーも、同じ広げ方で素材の範囲を求める。
pub(crate) fn widened_material(
    region: SourceRange,
    material: Option<SourceRange>,
    repeat_min: usize,
    frames: usize,
) -> Range<usize> {
    let region = clamp_range(region, frames);
    let material = material.map(|material| clamp_range(material, frames));
    let region_len = region.end - region.start;
    let Some(material) =
        material.filter(|material| material.start <= region.start && region.end <= material.end)
    else {
        return region;
    };
    let want = repeat_min.min(material.end - material.start);
    if want <= region_len {
        return region;
    }
    let extra = want - region_len;
    let room_before = region.start - material.start;
    let room_after = material.end - region.end;
    let after = (extra - extra / 2).min(room_after);
    let before = (extra - after).min(room_before);
    let after = (extra - before).min(room_after);
    region.start - before..region.end + after
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_model::{
        AnalysisFrames, FrameClass, FrameCount, NoteId, OutputSpan, Phrase, TimeMap, TimeMapInput,
        TimeMapParams, TrackFrame, resolve_time_map,
    };

    use super::*;
    use crate::test_fixture::{RATE, Samples, note, painted_frames, range_of};
    use crate::{TimePlanInput, TimePlannedKind, TimePlannedSegment, plan_time_segments};

    fn mono(data: Vec<f32>) -> Samples {
        Samples { data, channels: 1 }
    }

    /// 値が少しずつ違う、決まった並びのサンプル (-0.5 以上 0.5 未満)。
    fn pattern(len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| ((i * 7_919 + 13) % 1_000) as f32 / 1_000.0 - 0.5)
            .collect()
    }

    fn render(
        source: &dyn SourceSamples,
        region: SourceRange,
        material: Option<SourceRange>,
        output_len: u64,
    ) -> Vec<f32> {
        let params = TimeRenderParams::default();
        render_gap(&GapRenderInput {
            source,
            region,
            material,
            output_len,
            params: &params,
        })
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    #[test]
    fn shrinking_keeps_both_ends_of_the_region() {
        // 領域 [1000, 5800) (4800 サンプル) を 2400 に縮める。 頭は 1200、尻は 1200。 つなぎ 240 は頭の最後と尻の
        // 手前に入るので、頭の最初の 960 サンプルと尻の最後の 1200 サンプルは元のまま
        let data = pattern(8_000);
        let source = mono(data.clone());
        let out = render(&source, range_of(1_000, 5_800), None, 2_400);
        assert_eq!(out.len(), 2_400);
        assert_eq!(bits(&out[..960]), bits(&data[1_000..1_960]));
        assert_eq!(bits(&out[1_200..]), bits(&data[4_600..5_800]));
        assert_eq!(out[0], data[1_000]);
        assert_eq!(out[2_399], data[5_799]);
    }

    #[test]
    fn a_region_of_the_requested_length_is_copied() {
        let data = pattern(3_000);
        let source = mono(data.clone());
        let out = render(&source, range_of(500, 1_500), None, 1_000);
        assert_eq!(bits(&out), bits(&data[500..1_500]));
    }

    /// 領域 [1000, 1480) (10 ms) の値を 0 にし、素材の範囲の外を 4.0、素材の中の領域の外を 0.5 にした音源。
    fn quiet_region_source(material: std::ops::Range<usize>) -> Samples {
        let mut data = vec![4.0_f32; 8_000];
        for value in &mut data[material] {
            *value = 0.5;
        }
        for value in &mut data[1_000..1_480] {
            *value = 0.0;
        }
        mono(data)
    }

    fn max_abs(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0_f32, |max, x| max.max(x.abs()))
    }

    #[test]
    fn extending_widens_the_material_within_the_allowed_range() {
        // 領域が繰り返す長さの下限 (20 ms = 960) に足りないので、素材の中 [0, 5000) で 960 サンプルに広げる。
        // 領域だけが素材なら出力は無音のまま。 広げた所の 0.5 が混ざる。 素材の外 (4.0) は混ざらない
        let source = quiet_region_source(0..5_000);
        let out = render(
            &source,
            range_of(1_000, 1_480),
            Some(range_of(0, 5_000)),
            3_000,
        );
        assert_eq!(out.len(), 3_000);
        assert!(
            max_abs(&out) > 0.3,
            "広げた所の音が混ざる: {}",
            max_abs(&out)
        );
        assert!(
            max_abs(&out) < 1.0,
            "素材の外は混ざらない: {}",
            max_abs(&out)
        );
        assert_eq!(out[0], 0.0);
        assert_eq!(out[2_999], 0.0);
    }

    #[test]
    fn extending_without_material_uses_only_the_region() {
        let source = quiet_region_source(0..5_000);
        let out = render(&source, range_of(1_000, 1_480), None, 3_000);
        assert_eq!(out.len(), 3_000);
        assert!(out.iter().all(|x| *x == 0.0), "領域だけが素材");
    }

    #[test]
    fn a_region_of_the_minimum_repeat_length_or_more_is_not_widened() {
        // 領域が 960 サンプル (20 ms、下限ちょうど) か 2400 サンプル (50 ms) なら、そのまま素材にする。
        // 素材の範囲に 0.5 があっても使わない
        for region_len in [960_usize, 2_400] {
            let mut data = vec![0.5_f32; 8_000];
            for value in &mut data[2_000..2_000 + region_len] {
                *value = 0.0;
            }
            let source = mono(data);
            let out = render(
                &source,
                range_of(2_000, 2_000 + region_len as u64),
                Some(range_of(0, 8_000)),
                6_000,
            );
            assert_eq!(out.len(), 6_000);
            assert!(out.iter().all(|x| *x == 0.0), "{region_len}");
        }
    }

    /// 音源が十分長い (10000 フレーム) ときの `widened_material`。 範囲は (始まり, 終わり)。 下限は 960。
    fn widen(region: (u64, u64), material: Option<(u64, u64)>) -> Range<usize> {
        widened_material(
            range_of(region.0, region.1),
            material.map(|(start, end)| range_of(start, end)),
            960,
            10_000,
        )
    }

    #[test]
    fn widened_material_follows_the_room_on_each_side() {
        // 領域 [1000, 1480) (480)、下限 960。 足す 480 を前後に半分ずつ
        assert_eq!(widen((1_000, 1_480), Some((0, 5_000))), 760..1_720);
        // 前に 100 しかないときは、残りを後ろへ
        assert_eq!(widen((1_000, 1_480), Some((900, 5_000))), 900..1_860);
        // 後ろに 100 しかないときは、残りを前へ
        assert_eq!(widen((1_000, 1_480), Some((0, 1_580))), 620..1_580);
        // 素材が下限に足りないときは、素材の全体
        assert_eq!(widen((1_000, 1_480), Some((900, 1_580))), 900..1_580);
        // 素材がないときと、素材が領域を含まないときは、領域のまま
        assert_eq!(widen((1_000, 1_480), None), 1_000..1_480);
        assert_eq!(widen((1_000, 1_480), Some((2_000, 5_000))), 1_000..1_480);
        // 余りが奇数なら、後ろを 1 つ多く
        assert_eq!(widen((1_000, 1_481), Some((0, 5_000))), 761..1_721);
    }

    #[test]
    fn widening_starts_below_the_minimum_repeat_length() {
        // 領域が下限 960 の 1 つ手前 (959) なら 1 サンプル広げ、960 ちょうどと 961 は広げない
        assert_eq!(widen((1_000, 1_959), Some((0, 5_000))), 1_000..1_960);
        assert_eq!(widen((1_000, 1_960), Some((0, 5_000))), 1_000..1_960);
        assert_eq!(widen((1_000, 1_961), Some((0, 5_000))), 1_000..1_961);
        // 素材が下限ちょうど (960) なら素材の全体、1 つ手前 (959) でも素材の全体
        assert_eq!(widen((1_000, 1_480), Some((900, 1_860))), 900..1_860);
        assert_eq!(widen((1_000, 1_480), Some((900, 1_859))), 900..1_859);
        // 素材が下限の 1 つ先 (961) なら 960 だけ使う (前に 100 しかないので後ろへ寄せる)
        assert_eq!(widen((1_000, 1_480), Some((900, 1_861))), 900..1_860);
    }

    #[test]
    fn widened_material_stays_inside_the_source() {
        // 音源が 1300 フレームしかないとき、領域 [1000, 1480) は [1000, 1300) に、素材は [0, 1300) に切り詰める。
        // 足りない 660 サンプルは前へ広げて 340..1300 (960 サンプル)
        assert_eq!(
            widened_material(range_of(1_000, 1_480), Some(range_of(0, 5_000)), 960, 1_300),
            340..1_300
        );
        // 領域が音源の外なら空の範囲
        assert_eq!(
            widened_material(range_of(2_000, 2_400), None, 960, 1_300),
            1_300..1_300
        );
    }

    #[test]
    fn a_short_material_is_used_as_far_as_it_reaches() {
        // 素材の範囲 [900, 1580) は 680 サンプルで下限 960 に足りない。 ある分だけ使う (4.0 は混ざらない)
        let source = quiet_region_source(900..1_580);
        let out = render(
            &source,
            range_of(1_000, 1_480),
            Some(range_of(900, 1_580)),
            3_000,
        );
        assert_eq!(out.len(), 3_000);
        assert!(max_abs(&out) > 0.3, "{}", max_abs(&out));
        assert!(max_abs(&out) < 1.0, "{}", max_abs(&out));
    }

    #[test]
    fn silent_gaps_stay_silent() {
        let source = mono(vec![0.0; 20_000]);
        for (output_len, material) in [
            (2_000_u64, None),
            (12_000, None),
            (12_000, Some(range_of(0, 20_000))),
        ] {
            let out = render(&source, range_of(5_000, 9_000), material, output_len);
            assert_eq!(out.len() as u64, output_len);
            assert!(out.iter().all(|x| *x == 0.0), "{output_len}");
        }
    }

    #[test]
    fn the_same_input_returns_the_same_samples() {
        let source = mono(pattern(30_000));
        for (output_len, material) in [
            (3_000_u64, None),
            (20_000, None),
            (20_000, Some(range_of(0, 30_000))),
        ] {
            let first = render(&source, range_of(8_000, 12_000), material, output_len);
            let second = render(&source, range_of(8_000, 12_000), material, output_len);
            assert_eq!(first.len() as u64, output_len);
            assert_eq!(bits(&first), bits(&second));
        }
    }

    #[test]
    fn stereo_channels_get_the_same_treatment() {
        // 右チャンネルは左の半分の値。 同じ処理なら、右の出力は左の出力の半分にビット単位で等しい
        let left = pattern(30_000);
        let mut interleaved = Vec::new();
        for value in &left {
            interleaved.push(*value);
            interleaved.push(*value * 0.5);
        }
        let source = Samples {
            data: interleaved,
            channels: 2,
        };
        for (output_len, material) in [(3_000_u64, None), (20_000, Some(range_of(0, 30_000)))] {
            let out = render(&source, range_of(8_000, 12_000), material, output_len);
            assert_eq!(out.len() as u64, output_len * 2);
            let mono_left = render(
                &mono(left.clone()),
                range_of(8_000, 12_000),
                material,
                output_len,
            );
            for (frame, expected) in mono_left.iter().enumerate() {
                assert_eq!(out[frame * 2].to_bits(), expected.to_bits(), "{frame}");
                assert_eq!(
                    out[frame * 2 + 1].to_bits(),
                    (expected * 0.5).to_bits(),
                    "{frame}"
                );
            }
        }
    }

    #[test]
    fn bad_input_still_returns_the_requested_length() {
        let source = mono(pattern(10_000));
        let cases: Vec<(SourceRange, Option<SourceRange>, u64)> = vec![
            (range_of(9_000, 20_000), None, 5_000),
            (range_of(20_000, 30_000), None, 700),
            (range_of(20_000, 30_000), Some(range_of(0, 40_000)), 7_000),
            (range_of(3_000, 3_000), None, 400),
            (range_of(3_000, 3_000), Some(range_of(3_000, 3_000)), 400),
            (range_of(3_000, 4_000), Some(range_of(6_000, 9_000)), 3_000),
            (range_of(3_000, 4_000), Some(range_of(0, 20_000)), 0),
            (range_of(3_000, 4_000), None, 0),
            (range_of(3_000, 4_000), None, 1),
            (range_of(3_000, 4_000), Some(range_of(0, 5_000)), 1),
            (range_of(3_000, 4_000), Some(range_of(0, 5_000)), 2),
            (range_of(0, 1), Some(range_of(0, 1)), 2),
            (range_of(0, 0), None, 0),
        ];
        for (region, material, output_len) in cases {
            let out = render(&source, region, material, output_len);
            assert_eq!(out.len() as u64, output_len, "{region:?} {material:?}");
            assert!(out.iter().all(|x| x.is_finite()));
        }
        let empty = mono(Vec::new());
        let out = render(&empty, range_of(0, 100), Some(range_of(0, 100)), 300);
        assert_eq!(out, vec![0.0; 300]);
    }

    /// 1 つのフレーズ [96000, 108000) を 30 ms 後ろへ動かし、後ろにもう 1 つのフレーズ [201600, 213600) を
    /// 30 ms 前へ動かした計画。 間が延びる所と縮む所ができる。
    fn gap_plan() -> Vec<TimePlannedSegment> {
        let timed_phrase = |id: u64, start: u64, end: u64, manual: (i64, u64)| {
            let mut note = note(start, end);
            note.id = NoteId(id);
            note.timing.manual = Some(OutputSpan {
                start: TrackFrame(manual.0),
                len: FrameCount(manual.1),
            });
            Arc::new(Phrase::new(vec![note]).unwrap())
        };
        let phrases = vec![
            timed_phrase(1, 96_000, 108_000, (97_440, 12_000)),
            timed_phrase(2, 201_600, 213_600, (200_160, 12_000)),
        ];
        let frames: AnalysisFrames = painted_frames(
            2_000,
            (FrameClass::Silence, -60.0),
            &[
                (400..450, FrameClass::Voiced, -10.0),
                (840..890, FrameClass::Voiced, -10.0),
            ],
        );
        let map_params = TimeMapParams::default();
        let time_map: TimeMap = resolve_time_map(&TimeMapInput {
            phrases: &phrases,
            frames: Some(&frames),
            source_len: FrameCount(480_000),
            sample_rate: RATE,
            params: &map_params,
        });
        assert!(time_map.has_time_edit());
        let params = TimeRenderParams::default();
        plan_time_segments(&TimePlanInput {
            phrases: &phrases,
            time_map: &time_map,
            frames: Some(&frames),
            source_frames: FrameCount(480_000),
            sample_rate: RATE,
            params: &params,
        })
    }

    /// 要素の元音源のサンプル (`Source` の要素なら、そのまま参照した音)。
    fn source_run<'a>(data: &'a [f32], segment: &TimePlannedSegment) -> &'a [f32] {
        &data[segment.source.start.0 as usize..segment.source.end.0 as usize]
    }

    #[test]
    fn gap_edges_continue_into_the_neighbours() {
        let data = pattern(480_000);
        let source = mono(data.clone());
        let plan = gap_plan();
        let params = TimeRenderParams::default();
        let mut checked_both_sides = 0;
        let mut kinds = Vec::new();
        for (index, segment) in plan.iter().enumerate() {
            let TimePlannedKind::Gap { region, material } = &segment.kind else {
                continue;
            };
            kinds.push((
                region.start.0,
                region.end.0,
                segment.output.len.0,
                material.is_some(),
            ));
            let out = render_gap(&GapRenderInput {
                source: &source,
                region: *region,
                material: *material,
                output_len: segment.output.len.0,
                params: &params,
            });
            assert_eq!(out.len() as u64, segment.output.len.0);
            // 出力の両端は区分の両端のサンプル
            assert_eq!(out[0], data[region.start.0 as usize]);
            assert_eq!(*out.last().unwrap(), data[region.end.0 as usize - 1]);
            // 前の要素が音源の参照なら、前の最後のサンプルと間の最初のサンプルは、元の連続した 2 サンプル
            if let Some(previous) = index.checked_sub(1).map(|i| &plan[i])
                && previous.kind == TimePlannedKind::Source
            {
                let run = source_run(&data, previous);
                assert_eq!(previous.source.end, region.start);
                assert_eq!(
                    [*run.last().unwrap(), out[0]],
                    data[region.start.0 as usize - 1..][..2]
                );
                checked_both_sides += 1;
            }
            if let Some(next) = plan.get(index + 1)
                && next.kind == TimePlannedKind::Source
            {
                let run = source_run(&data, next);
                assert_eq!(next.source.start, region.end);
                assert_eq!(
                    [*out.last().unwrap(), run[0]],
                    data[region.end.0 as usize - 1..][..2]
                );
                checked_both_sides += 1;
            }
        }
        // 延ばす間 (素材つき) と縮める間の、前後の音源とのつなぎ目を確かめた
        assert!(kinds.iter().any(|kind| kind.3), "{kinds:?}");
        assert!(kinds.iter().any(|kind| !kind.3), "{kinds:?}");
        assert!(checked_both_sides >= 4, "{checked_both_sides} {plan:?}");
    }
}
