//! `自動` の推定のテスト (f136 の H6〜H11) と、`自動` の狙う位置のテスト (f140 の Y10〜Y12)。
//!
//! 基本は 48 kHz、120 BPM、起点 0、開始位置補正 0。 合成した列は、乱数の種を決めて作る。 期待値は literal で書く。

use std::f64::consts::TAU;

use crate::beat_target_tests::{
    aim_at, assert_targets, grid, hand_placed, long_note, muted, note, targets, timebase,
};
use crate::correction_plan::quantize_aim;
use crate::{
    BeatEstimate, BeatResolution, BeatTarget, BeatTargets, EstimateSettings, Grid, Note, Seconds,
    TargetStatus, TempoSection, TempoSections, TimeSignature, beat_targets,
};

// ---- 治具 ----

/// xorshift64。 正規乱数は Box–Muller で作る。
struct Random(u64);

impl Random {
    /// `[0, 1)` の一様乱数。
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// 平均 0、標準偏差 1 の正規乱数。
    fn normal(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        radius * (TAU * self.uniform()).cos()
    }
}

fn frame(seconds: f64) -> u64 {
    (seconds * 48000.0).round() as u64
}

/// それぞれの秒から始まる 200 ms の音符の列。
fn column(starts: impl IntoIterator<Item = f64>) -> Vec<Note> {
    starts
        .into_iter()
        .map(|start| long_note(frame(start)))
        .collect()
}

/// H7 の列と、音符ごとのもとの線の秒。 線は 1 秒おきの拍の中の 4 つの位置から選び、30 ms のばらつきと
/// 全体の遅れ `delay` でずらす。
fn played(seed: u64, delay: f64) -> (Vec<Note>, Vec<f64>) {
    let mut random = Random(seed);
    let lines: Vec<(f64, f64)> = (1..=400)
        .map(|beat| {
            let position = match random.uniform() {
                chance if chance < 0.45 => 0,
                chance if chance < 0.50 => 1,
                chance if chance < 0.95 => 2,
                _ => 3,
            };
            let line = f64::from(beat) + f64::from(position) * 0.125;
            (line, line + 0.030 * random.normal() + delay)
        })
        .collect();
    (
        column(lines.iter().map(|&(_, start)| start)),
        lines.iter().map(|&(line, _)| line).collect(),
    )
}

fn run(notes: &[Note], grid: &Grid, settings: &EstimateSettings) -> BeatTargets {
    let notes: Vec<&Note> = notes.iter().collect();
    beat_targets(
        &notes,
        timebase(0),
        Some(grid),
        BeatResolution::Auto,
        settings,
    )
}

/// 120 BPM、既定の数値の `自動`。
fn auto(notes: &[Note]) -> BeatTargets {
    run(notes, &grid(120.0), &EstimateSettings::default())
}

fn confidences(result: &BeatTargets) -> Vec<Option<f64>> {
    result
        .clusters
        .iter()
        .map(|found| found.confidence)
        .collect()
}

#[track_caller]
fn estimate_of(result: &BeatTargets) -> BeatEstimate {
    assert_eq!(result.status, TargetStatus::Found);
    result.estimate.expect("推定できた列には推定の値がある")
}

#[track_caller]
fn assert_close(actual: &[f64], expected: &[f64]) {
    let same = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() < 1e-12);
    assert!(same, "actual   {actual:?}\nexpected {expected:?}");
}

// ---- 既定の数値と式 ----

#[test]
fn the_default_settings() {
    assert_eq!(
        EstimateSettings::default(),
        EstimateSettings {
            min_clusters: 20,
            min_confidence: 0.7,
            weights: [0.4, 0.1, 0.4, 0.1],
            spread: 0.04,
            bias: 0.0,
            unrelated: 0.1,
            weight_prior: 2.0,
            bias_limit: 0.04,
            spread_range: (0.012, 0.07),
            unrelated_range: (0.02, 0.5),
            iterations: 40,
        }
    );
}

#[test]
fn h7_two_iterations_follow_the_formulas() {
    // 小節の頭を 100 秒に置き、線の番号を負にする。 期待値は、design doc の式を別に書いて求めた
    let section = TempoSection {
        start: None,
        bpm: 120.0,
        bar_start: Seconds(100.0),
        on_detected_beats: false,
    };
    let sections = TempoSections::new(vec![section]).expect("区切りの条件を満たす");
    let grid = Grid::new(&sections, Seconds(0.0), TimeSignature::FourFour);
    let notes = column([1.030, 2.150, 3.300, 4.320, 5.035, 6.170]);
    let settings = EstimateSettings {
        min_clusters: 1,
        iterations: 2,
        ..EstimateSettings::default()
    };
    let result = run(&notes, &grid, &settings);

    let estimate = estimate_of(&result);
    assert_close(
        &estimate.weights,
        &[
            0.2796045481823929,
            0.27487230967718845,
            0.2732903328861939,
            0.1722328092542247,
        ],
    );
    assert_close(
        &[estimate.spread, estimate.bias, estimate.unrelated],
        &[
            0.039304628007574866,
            0.031211656656632586,
            0.1149005585195032,
        ],
    );
    let found: Vec<f64> = confidences(&result).into_iter().flatten().collect();
    assert_close(
        &found,
        &[
            0.8509277851018324,
            0.8164878941841914,
            0.8066400004272596,
            0.6692777507080655,
            0.8402019647194201,
            0.750353037794719,
        ],
    );
    // b は 31 ms で、狙う位置は線の 20 ms 後ろ。 4 番目は確信が 0.7 未満で、2 番目は狙う位置との
    // 差が 10 ms 未満
    assert_targets(
        &targets(&result),
        &[
            aim_at(1.02),
            BeatTarget::Stay,
            aim_at(3.27),
            BeatTarget::Stay,
            aim_at(5.02),
            aim_at(6.145),
        ],
    );
}

#[test]
fn the_later_line_wins_a_tie_of_confidence() {
    // 1.0 秒と 1.125 秒の中間。 使われ方が同じで偏りがなければ、確信は等しい
    let settings = EstimateSettings {
        min_clusters: 1,
        min_confidence: 0.0,
        weights: [0.25; 4],
        iterations: 1,
        ..EstimateSettings::default()
    };
    let result = run(&column([1.0625]), &grid(120.0), &settings);
    assert_targets(&targets(&result), &[aim_at(1.125)]);
}

// ---- H6 ----

#[test]
fn h6_auto_also_stays_under_10_ms() {
    // 線ちょうどの 30 音の後ろに、調べる 1 音を置く。 1 秒、10 秒、600 秒の線の前後 480 フレーム。
    // 調べる音と逆向きに同じだけ外れた音を 200 秒の線に置いて、偏りを 0 にする
    let others = column((20..50).map(|beat| f64::from(beat) * 2.0));
    let lines = [(48000_u64, 1.0), (480_000, 10.0), (28_800_000, 600.0)];
    for (at, seconds) in lines {
        let cases = [
            (at - 480, aim_at(seconds)),
            (at - 479, BeatTarget::Stay),
            (at + 479, BeatTarget::Stay),
            (at + 480, aim_at(seconds)),
        ];
        for (start, expected) in cases {
            let mut notes = vec![long_note(start)];
            notes.extend(others.iter().cloned());
            notes.push(long_note(9_600_000 + at - start));
            let result = auto(&notes);
            assert!(result.clusters[0].confidence >= Some(0.7));
            assert_targets(&targets(&result)[..1], &[expected]);
        }
    }
}

// ---- H7 ----

/// `At` を返したまとまりのうち、返った位置から残す偏り `kept` を引いた線が、もとの線と一致した割合。
fn matching_ratio(result: &BeatTargets, truth: &[f64], kept: f64) -> f64 {
    let hits: Vec<bool> = targets(result)
        .iter()
        .zip(truth)
        .filter_map(|(target, truth)| match target {
            BeatTarget::At(at) => Some((at.0 - kept - truth).abs() < 1e-9),
            _ => None,
        })
        .collect();
    hits.iter().filter(|&&hit| hit).count() as f64 / hits.len() as f64
}

#[test]
fn h7_auto_finds_the_played_line_more_often_than_the_nearest_sixteenth() {
    for seed in [1, 2, 3] {
        for delay in [0.0, 0.025, -0.025] {
            let (notes, truth) = played(seed, delay);
            let estimated = auto(&notes);
            let notes: Vec<&Note> = notes.iter().collect();
            let nearest = beat_targets(
                &notes,
                timebase(0),
                Some(&grid(120.0)),
                BeatResolution::Sixteenth,
                &EstimateSettings::default(),
            );

            let bias = estimate_of(&estimated).bias;
            let ratio = matching_ratio(&estimated, &truth, bias.clamp(-0.02, 0.02));
            // 手で選んだ細かさの狙う位置は、線そのもの
            let nearest_ratio = matching_ratio(&nearest, &truth, 0.0);
            // 少しだけ選んで割合を上げていないこと。 `At` の数は、10 ms の境で動かないまとまりがあるので使わない
            let sure = confidences(&estimated)
                .iter()
                .filter(|&&confidence| confidence >= Some(0.7))
                .count();
            let seen = format!(
                "seed {seed}, delay {delay}: {sure} sure, {ratio} against {nearest_ratio}, bias {bias}"
            );
            assert!(sure >= 200, "{seen}");
            assert!(ratio > nearest_ratio, "{seen}");
            assert!((bias - delay).abs() <= 0.008, "{seen}");
        }
    }
}

// ---- H8 ----

#[test]
fn h8_a_cluster_below_the_least_confidence_stays() {
    let (notes, _) = played(1, 0.025);
    let with_least = |min_confidence: f64| {
        let settings = EstimateSettings {
            min_confidence,
            ..EstimateSettings::default()
        };
        run(&notes, &grid(120.0), &settings)
    };
    // 境を 0 にすると、10 ms の境だけで決まる
    let open = with_least(0.0);
    let usual = auto(&notes);
    estimate_of(&usual);
    let far = |index: &usize| matches!(targets(&open)[*index], BeatTarget::At(_));
    let confidence = |index: usize| open.clusters[index].confidence.expect("確信がある");

    let unsure = (0..notes.len())
        .filter(far)
        .find(|&index| confidence(index) < 0.7)
        .expect("10 ms 以上ずれて、確信が 0.7 未満のまとまりがある");
    let sure = (0..notes.len())
        .filter(far)
        .find(|&index| confidence(index) >= 0.7)
        .expect("10 ms 以上ずれて、確信が 0.7 以上のまとまりがある");
    assert_eq!(targets(&usual)[unsure], BeatTarget::Stay);
    assert!(matches!(targets(&usual)[sure], BeatTarget::At(_)));

    let c = confidence(sure);
    assert!(matches!(targets(&with_least(c))[sure], BeatTarget::At(_)));
    assert_eq!(targets(&with_least(c.next_up()))[sure], BeatTarget::Stay);
}

// ---- H9 ----

/// 拍の 30 ms 後から始まる `count` 音。
fn late(count: u32) -> Vec<Note> {
    column((0..count).map(|beat| f64::from(beat) + 1.03))
}

#[track_caller]
fn assert_cannot_estimate(result: &BeatTargets) {
    assert_eq!(result.status, TargetStatus::CannotEstimate);
    assert_eq!(result.estimate, None);
    for found in &result.clusters {
        assert_eq!(found.confidence, None);
        let expected = if found.cluster.muted {
            BeatTarget::NoAim
        } else {
            BeatTarget::Stay
        };
        assert_eq!(found.target, expected);
    }
}

#[test]
fn h9_fewer_than_20_clusters_cannot_be_estimated() {
    let enough = auto(&late(20));
    assert_eq!(enough.status, TargetStatus::Found);
    assert!(enough.estimate.is_some());
    assert!(confidences(&enough).iter().all(Option::is_some));
    assert_cannot_estimate(&auto(&late(19)));

    // 無音のまとまりは数えず、確信もない
    let with_muted = |count: u32| {
        let mut notes = late(count);
        notes.extend((0..5).map(|index| muted(long_note(frame(f64::from(index) + 100.0)))));
        auto(&notes)
    };
    assert_cannot_estimate(&with_muted(19));
    let found = with_muted(20);
    assert_eq!(found.status, TargetStatus::Found);
    assert_eq!(confidences(&found)[20..], [None; 5]);
    assert_eq!(targets(&found)[20..], [BeatTarget::NoAim; 5]);

    // 手で決めた音符のまとまりは数える
    let mut with_hand_placed = late(19);
    with_hand_placed.push(hand_placed(long_note(frame(100.03)), 0));
    assert_eq!(auto(&with_hand_placed).status, TargetStatus::Found);
}

#[test]
fn h9_a_muted_note_in_the_middle_does_not_shift_the_lines_after_it() {
    // 拍の 45 ms 後から始まる 20 音の、5 音目 (5.045 秒) と 6 音目 (6.045 秒) の間の 5.5 秒に、無音の音符を
    // 置く。 b は 40 ms で、狙う位置は線の 20 ms 後ろ
    let mut notes = column((1..=20).map(|beat| f64::from(beat) + 0.045));
    notes.insert(5, muted(long_note(264_000)));
    let result = auto(&notes);
    assert_eq!(result.status, TargetStatus::Found);
    assert_targets(
        &targets(&result)[4..7],
        &[aim_at(5.02), BeatTarget::NoAim, aim_at(6.02)],
    );
    assert_eq!(result.clusters[5].confidence, None);
}

#[test]
fn h9_clusters_are_counted_instead_of_notes() {
    // 19 まとまりで、最初のまとまりの後ろに短い音符が 2 つ続く (21 音)
    let mut notes = late(19);
    let end = notes[0].src.end.0;
    notes.insert(1, note(end, end + 2400));
    notes.insert(2, note(end + 2400, end + 4800));
    let result = auto(&notes);
    assert_eq!(result.clusters.len(), 19);
    assert_cannot_estimate(&result);
}

#[test]
fn h9_a_chosen_resolution_needs_no_minimum() {
    let notes = late(19);
    let notes: Vec<&Note> = notes.iter().collect();
    let result = beat_targets(
        &notes,
        timebase(0),
        Some(&grid(120.0)),
        BeatResolution::Sixteenth,
        &EstimateSettings::default(),
    );
    assert_eq!(result.status, TargetStatus::Found);
    assert_eq!(result.estimate, None);
    assert_targets(&targets(&result)[..2], &[aim_at(1.0), aim_at(2.0)]);
}

// ---- H10 ----

/// 使われ方は 4 つとも 0 より大きく、合計は 1。
#[track_caller]
fn checked_estimate(notes: &[Note], bpm: f64) -> BeatEstimate {
    let estimate = estimate_of(&run(notes, &grid(bpm), &EstimateSettings::default()));
    assert!(estimate.weights.iter().all(|&weight| weight > 0.0));
    let total: f64 = estimate.weights.iter().sum();
    assert!((total - 1.0).abs() <= 1e-12, "total {total}");
    estimate
}

#[test]
fn h10_the_values_stop_at_both_ends_of_their_ranges() {
    // すべて拍の線ちょうど: ばらつきも無関係の割合も下の端
    let exact = checked_estimate(&column((1..=40).map(f64::from)), 120.0);
    assert_eq!((exact.spread, exact.unrelated), (0.012, 0.02));
    assert!(exact.weights[0] > 0.8);

    // すべて線の 50 ms 後か前: 偏りは端
    let behind = checked_estimate(&column((1..=40).map(|beat| f64::from(beat) + 0.05)), 120.0);
    assert_eq!(behind.bias, 0.04);
    let ahead = checked_estimate(&column((1..=40).map(|beat| f64::from(beat) - 0.05)), 120.0);
    assert_eq!(ahead.bias, -0.04);

    // 30 BPM (線は 0.5 秒おき) で、拍の 100 ms 前と後が半分ずつ: ばらつきは上の端
    let wide = column((1..=40).map(|beat| {
        let side = if beat % 2 == 0 { 0.1 } else { -0.1 };
        f64::from(beat) * 2.0 + side
    }));
    assert_eq!(checked_estimate(&wide, 30.0).spread, 0.07);

    // 30 BPM で、4 音に 3 音が 2 つの線の中間: 無関係の割合は上の端
    let scattered = column((1..=40).map(|beat| {
        let off = if beat % 4 == 0 { 0.0 } else { 0.25 };
        f64::from(beat) * 2.0 + off
    }));
    assert_eq!(checked_estimate(&scattered, 30.0).unrelated, 0.5);
}

#[test]
fn h10_unusual_columns_keep_the_weights_and_do_not_panic() {
    checked_estimate(&column([1.03; 40]), 120.0);
    checked_estimate(&column((1..=40).map(f64::from)), 120.0);

    let mut random = Random(1);
    let mut starts: Vec<f64> = (0..400).map(|_| random.uniform() * 400.0).collect();
    starts.sort_by(f64::total_cmp);
    checked_estimate(&column(starts), 120.0);

    let long = column((0..10_000).map(|index| f64::from(index) * 0.3 + 0.01));
    assert_eq!(long.len(), 10_000);
    checked_estimate(&long, 120.0);
}

#[test]
fn an_extreme_tempo_or_notes_far_from_every_line_leave_no_wild_line() {
    let notes = column((1..=40).map(|index| f64::from(index) * 5.0 + 2.0));
    // 1 BPM の線は 15 秒おきで、どの音符も 2 秒以上離れ、確信がすべて 0 になる
    let far = column((0..40).map(|index| f64::from(index) * 15.0 + 7.0));
    assert_cannot_estimate(&run(&far, &grid(1.0), &EstimateSettings::default()));
    assert_cannot_estimate(&run(&notes, &grid(1e-300), &EstimateSettings::default()));

    // 1e300 BPM の線は 0.25 ms おきで、どの音符も線から 10 ms 未満。 推定はできて、どれも動かさない
    let fast = run(&notes, &grid(1e300), &EstimateSettings::default());
    assert_eq!(fast.status, TargetStatus::Found);
    assert_eq!(targets(&fast), [BeatTarget::Stay; 40]);
}

// ---- H11 ----

/// 確信、推定の値、狙う線のビット。
fn bits(result: &BeatTargets) -> Vec<Option<u64>> {
    let estimate = estimate_of(result);
    let mut found: Vec<Option<u64>> = estimate
        .weights
        .iter()
        .chain([&estimate.spread, &estimate.bias, &estimate.unrelated])
        .map(|value| Some(value.to_bits()))
        .collect();
    for cluster in &result.clusters {
        found.push(cluster.confidence.map(f64::to_bits));
        found.push(match cluster.target {
            BeatTarget::At(at) => Some(at.0.to_bits()),
            _ => None,
        });
    }
    found
}

#[test]
fn h11_the_same_input_gives_bit_identical_results() {
    let (notes, _) = played(2, 0.025);
    assert_eq!(bits(&auto(&notes)), bits(&auto(&notes)));
}

#[test]
fn h11_each_cluster_uses_the_lines_and_the_quarter_of_its_own_section() {
    // 12 秒から 90 BPM。 前の区切りの最後の線は 11.875 秒、次の区切りの最初の線は 12.12498 秒
    let section = |start: Option<f64>, bpm: f64, bar_start: f64| TempoSection {
        start: start.map(Seconds),
        bpm,
        bar_start: Seconds(bar_start),
        on_detected_beats: false,
    };
    let sections = TempoSections::new(vec![
        section(None, 120.0, 0.0),
        section(Some(12.0), 90.0, 12.12498),
    ])
    .expect("区切りの条件を満たす");
    let grid = Grid::new(&sections, Seconds(0.0), TimeSignature::FourFour);
    // 2 つ目は区切りの始まりの 1 フレーム前、3 つ目は始まりちょうど
    let notes = [
        long_note(481_440),
        note(575_999, 576_000),
        long_note(576_000),
        long_note(631_680),
    ];
    let settings = EstimateSettings {
        min_clusters: 1,
        min_confidence: 0.0,
        weights: [0.25; 4],
        iterations: 1,
        ..EstimateSettings::default()
    };
    let result = run(&notes, &grid, &settings);
    // 線は 10、11.875、12.12498、13.12498 秒。 b は 23 ms (式を別に書いて求めた) で、狙う位置は線の 20 ms
    // 後ろ。 狙う位置との差は、1 つ目が 10 ms ちょうど、4 つ目が約 15 ms で、どちらも動く
    assert_targets(
        &targets(&result),
        &[
            aim_at(10.02),
            aim_at(11.895),
            aim_at(12.14498),
            aim_at(13.14498),
        ],
    );
    // 無関係の重みは、120 BPM では 0.1 / 0.5、90 BPM では 0.1 / (2/3)
    let found: Vec<f64> = confidences(&result).into_iter().flatten().collect();
    assert_close(
        &found,
        &[
            0.8349067115932294,
            0.07276037272730024,
            0.09252329093760665,
            0.9053146741871817,
        ],
    );
}

// ---- f140 の Y10〜Y12: `自動` の狙う位置 ----

/// 1〜30 秒の線の `offset` フレーム後ろから始まる 30 音。
fn shifted_column(offset: i64) -> Vec<Note> {
    (1..=30)
        .map(|second| long_note((48000 * second + offset) as u64))
        .collect()
}

/// 強さ `strength` でかけるときの、まとまりごとの動く量 (フレーム)。
fn aims(notes: &[Note], result: &BeatTargets, strength: f64) -> Vec<Option<i64>> {
    result
        .clusters
        .iter()
        .map(|found| {
            let start = notes[found.cluster.notes.start].src.start;
            let at = timebase(0).seconds_at_source(start);
            quantize_aim(found.target, at, strength, timebase(0))
        })
        .collect()
}

#[test]
fn y10_the_aim_is_the_line_plus_the_bias_kept_within_20_ms() {
    // (偏り b の大きさ, 残る偏り b') の秒。 45 ms ずれた列の b は、`bias_limit` ちょうどに収まる
    let cases = [
        (0.0, 0.0),
        (0.019, 0.019),
        (0.02, 0.02),
        (0.021, 0.02),
        (0.04, 0.02),
    ];
    for (bias_limit, kept) in cases {
        for sign in [1.0, -1.0] {
            let mut notes = shifted_column(sign as i64 * 2160);
            // 100 秒の線から 50 ms 外れた、調べる音
            notes.push(long_note((4_800_000 + sign as i64 * 2400) as u64));
            let settings = EstimateSettings {
                min_confidence: 0.0,
                bias_limit,
                ..EstimateSettings::default()
            };
            let result = run(&notes, &grid(120.0), &settings);

            // 推定の値は、±20 ms に収める前の b
            assert_eq!(estimate_of(&result).bias, sign * bias_limit);
            let expected: Vec<BeatTarget> = (1..=30)
                .chain([100])
                .map(|second| aim_at(f64::from(second) + sign * kept))
                .collect();
            assert_targets(&targets(&result), &expected);
        }
    }
}

#[test]
fn y11_a_cluster_stays_by_its_difference_from_the_aim() {
    // b を 15 ms にする。 狙う位置は、線の 15 ms (720 フレーム) 後ろか前
    let settings = EstimateSettings {
        min_confidence: 0.0,
        bias_limit: 0.015,
        ..EstimateSettings::default()
    };
    for sign in [1, -1] {
        // (調べる音の線からのずれ (フレーム), 動くか)。 遅れた歌の向きで書く
        let cases = [
            // 線から 20 ms。 狙う位置からは 5 ms
            (960, false),
            // 線から 2.5 ms。 狙う位置からは 12.5 ms
            (120, true),
            // 線から逆へ 5 ms。 狙う位置からは 20 ms
            (-240, true),
            // 狙う位置の後ろへ 479 フレームと 480 フレーム
            (1199, false),
            (1200, true),
            // 狙う位置の前へ 479 フレームと 480 フレーム
            (241, false),
            (240, true),
        ];
        for seconds in [100_i64, 600] {
            for (offset, moves) in cases {
                let mut notes = shifted_column(sign * 2160);
                notes.push(long_note((48000 * seconds + sign * offset) as u64));
                let result = run(&notes, &grid(120.0), &settings);
                let expected = if moves {
                    aim_at(seconds as f64 + sign as f64 * 0.015)
                } else {
                    BeatTarget::Stay
                };
                assert_targets(&targets(&result)[30..], &[expected]);
            }
        }
    }
}

#[test]
fn y12_a_consistently_early_or_late_song_does_not_move() {
    for sign in [1, -1] {
        // 線の 18 ms (864 フレーム) 後ろか前を中心に、±5 ms (240 フレーム) を交互
        let notes: Vec<Note> = (1..=30)
            .map(|second| {
                let spread = if second % 2 == 0 { 240 } else { -240 };
                long_note((48000 * second + sign * (864 + spread)) as u64)
            })
            .collect();
        let result = auto(&notes);
        let bias = estimate_of(&result).bias;
        assert!((bias - sign as f64 * 0.018).abs() < 1e-6, "bias {bias}");
        for strength in [0.3, 0.5, 0.8, 1.0] {
            assert_eq!(aims(&notes, &result, strength), [Some(0); 30], "{strength}");
        }
    }
}

#[test]
fn y12_a_song_shifted_as_a_whole_moves_only_from_30_ms() {
    for sign in [1, -1] {
        // 1439 フレームは 30 ms に届かない
        let notes = shifted_column(sign * 1439);
        let result = auto(&notes);
        for strength in [0.3, 0.5, 0.8, 1.0] {
            assert_eq!(aims(&notes, &result, strength), [Some(0); 30], "{strength}");
        }

        // 1440 フレーム (30 ms) は、ずれを 20 ms 残した位置に向けて動く
        let notes = shifted_column(sign * 1440);
        let result = auto(&notes);
        for (strength, amount) in [(0.3, 144), (0.5, 240), (0.8, 384), (1.0, 480)] {
            assert_eq!(
                aims(&notes, &result, strength),
                [Some(-sign * amount); 30],
                "{strength}"
            );
        }
    }
}

#[test]
fn s5_a_note_on_the_line_follows_a_bias_of_10_ms_or_more() {
    // (偏りの大きさ, 強さ 30%・50%・80%・100% で動く量)。 残すのは 20 ms まで
    let cases = [
        (0.0099, [0, 0, 0, 0]),
        (0.01, [144, 240, 384, 480]),
        (0.03, [288, 480, 768, 960]),
    ];
    for (bias_limit, amounts) in cases {
        for sign in [1_i64, -1] {
            // 列を 45 ms (2160 フレーム) ずらして、偏りを `bias_limit` ちょうどに収める
            let mut notes = shifted_column(sign * 2160);
            // 100 秒の線ちょうど
            notes.push(long_note(4_800_000));
            let settings = EstimateSettings {
                min_confidence: 0.0,
                bias_limit,
                ..EstimateSettings::default()
            };
            let result = run(&notes, &grid(120.0), &settings);
            assert_eq!(estimate_of(&result).bias, sign as f64 * bias_limit);
            for (strength, amount) in [0.3, 0.5, 0.8, 1.0].into_iter().zip(amounts) {
                assert_eq!(
                    aims(&notes, &result, strength)[30],
                    Some(sign * amount),
                    "{bias_limit} {sign} {strength}"
                );
            }
        }
    }
}

#[test]
fn s5_a_song_12_ms_off_moves_a_note_on_the_line_by_6_ms_at_half_strength() {
    for sign in [1_i64, -1] {
        // 12 ms (576 フレーム) ずれた 30 音と、線ちょうどの音。 24 ms ずれた音を足して、偏りを 12 ms に保つ
        let mut notes = shifted_column(sign * 576);
        notes.push(long_note(4_800_000));
        notes.push(long_note((4_896_000 + sign * 1152) as u64));
        let result = auto(&notes);
        let bias = estimate_of(&result).bias;
        assert!((bias - sign as f64 * 0.012).abs() < 1e-6, "bias {bias}");
        let moved = aims(&notes, &result, 0.5);
        assert_eq!(moved[..30], [Some(0); 30]);
        assert_eq!(moved[30..], [Some(sign * 288), Some(-sign * 288)]);
    }
}
