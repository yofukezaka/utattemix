//! 頭合わせ (`align_original_vocal`) のテスト。 原曲は、合成の伴奏に声を埋めた音。

mod common;

use common::RecordingProgress;
use vox_analysis::{
    PlacementMethod, VocalMismatch, VocalPlacement, VocalPlacementDetails, align_original_vocal,
    align_original_vocal_with_details,
};
use vox_testkit::{AccompanimentSpec, SynthNote, accompaniment, noise, note_sequence};

/// 解析と同じサンプルレート。
const RATE: u32 = 12_000;

/// `seed` ごとに違う音高と長さの音符を並べた声。 長さは `seconds` 秒。
fn melody(rate: u32, seed: u64, seconds: f64) -> Vec<f32> {
    let mut random = noise(seed, 1.0, 2000)
        .into_iter()
        .map(|x| (f64::from(x) + 1.0) / 2.0);
    let mut next = || random.next().unwrap_or_default().min(0.999);
    let mut notes = Vec::new();
    let mut start = 0.0;
    loop {
        let end = start + 0.2 + 0.4 * next();
        // A3 から 2 オクターブ
        let cents = 5700.0 + 100.0 * (24.0 * next()).floor();
        if end > seconds {
            break;
        }
        notes.push(SynthNote {
            start,
            end: end - 0.05,
            cents,
        });
        start = end;
    }
    note_sequence(rate, seconds, &notes)
}

fn rms(pcm: &[f32]) -> f64 {
    (pcm.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt()
}

/// `seconds` 秒の伴奏の `at` 秒 (負なら声の頭が原曲より前) に声を置いた原曲。
/// 声の RMS は、伴奏の 3.5 分の 1。
fn song(rate: u32, seconds: f64, voice: &[f32], at: f64) -> Vec<f32> {
    let mut mix = accompaniment(&AccompanimentSpec::new(rate, seconds, 120.0)).pcm;
    let gain = (rms(&mix) / (3.5 * rms(voice))) as f32;
    let shift = (at * f64::from(rate)).round() as i64;
    for (index, sample) in voice.iter().enumerate() {
        if let Some(slot) = usize::try_from(index as i64 + shift)
            .ok()
            .and_then(|index| mix.get_mut(index))
        {
            *slot += gain * sample;
        }
    }
    mix
}

fn align(
    song: &[f32],
    song_rate: u32,
    vocal: &[f32],
    vocal_rate: u32,
) -> Option<(VocalPlacement, VocalPlacementDetails)> {
    align_original_vocal_with_details(
        song,
        song_rate,
        vocal,
        vocal_rate,
        &RecordingProgress::new(),
    )
}

/// `expected` 秒に、誤差 1 ms 以内で合ったことを確かめる。
fn assert_placed(result: Option<(VocalPlacement, VocalPlacementDetails)>, expected: f64) {
    assert!(
        matches!(
            result,
            Some((VocalPlacement::Placed(at), _)) if (at.0 - expected).abs() <= 0.001
        ),
        "{expected} 秒に合う: {result:?}"
    );
    let Some((VocalPlacement::Placed(at), details)) = result else {
        return;
    };
    assert_eq!(details.best, Some(at), "{details:?}");
    // 波形の山で合えば、区間ごとの包絡の計算は行わない
    assert_eq!(
        details,
        VocalPlacementDetails {
            method: Some(PlacementMethod::Waveform),
            reason: None,
            low_band: None,
            low_band_ratio: None,
            high_band: None,
            section_count: None,
            ..details
        }
    );
    assert!(
        details.ratio.is_some_and(|ratio| ratio >= 1.5),
        "{details:?}"
    );
    assert!(
        details
            .second
            .is_some_and(|second| (second.0 - at.0).abs() >= 0.02),
        "{details:?}"
    );
}

/// 比べる前に「合わない」と決まったことを確かめる。
fn assert_rejected_before_comparing(result: Option<(VocalPlacement, VocalPlacementDetails)>) {
    assert_eq!(
        result,
        Some((
            VocalPlacement::NotPlaced,
            VocalPlacementDetails {
                best: None,
                second: None,
                ratio: None,
                method: None,
                reason: Some(VocalMismatch::TooShortOrSilent),
                low_band: None,
                low_band_ratio: None,
                high_band: None,
                section_count: None,
            }
        ))
    );
}

#[test]
fn a_buried_vocal_is_placed() {
    let voice = melody(RATE, 1, 20.0);
    for at in [7.25, -2.0, 0.0] {
        let song = song(RATE, 40.0, &voice, at);
        assert_placed(align(&song, RATE, &voice, RATE), at);
        let placement = align_original_vocal(&song, RATE, &voice, RATE, &RecordingProgress::new());
        assert!(
            matches!(
                placement,
                Some(VocalPlacement::Placed(found)) if (found.0 - at).abs() <= 0.001
            ),
            "{at}: {placement:?}"
        );
    }
}

#[test]
fn the_new_computation_is_tried_only_below_one_and_a_half_times() {
    // 声を 7 秒と 27 秒に埋め、2 つ目の大きさで、2 番目の山との比を変える
    let voice = melody(48_000, 8, 12.0);
    let run = |second: f32| {
        let mut mix = song(48_000, 40.0, &voice, 7.0);
        let once = song(48_000, 40.0, &voice, 27.0);
        let alone = accompaniment(&AccompanimentSpec::new(48_000, 40.0, 120.0)).pcm;
        for ((mix, once), alone) in mix.iter_mut().zip(&once).zip(&alone) {
            *mix += second * (once - alone);
        }
        align(&mix, 48_000, &voice, 48_000)
    };

    let clear = run(0.74);
    assert!(
        matches!(
            clear,
            Some((VocalPlacement::Placed(_), details))
                if details.ratio.is_some_and(|ratio| (1.5..1.7).contains(&ratio))
        ),
        "{clear:?}"
    );
    assert_placed(clear, 7.0);

    let unclear = run(0.8);
    assert!(
        matches!(
            unclear,
            Some((_, details))
                if details.ratio.is_some_and(|ratio| (1.3..1.5).contains(&ratio))
                    && details.low_band.is_some()
        ),
        "{unclear:?}"
    );
}

#[test]
fn a_vocal_file_cut_from_the_middle_is_placed() {
    let whole = melody(RATE, 2, 30.0);
    let song = song(RATE, 40.0, &whole, 5.0);
    // 声の 8 秒目から 20 秒目まで。 原曲では 13 秒目から
    let vocal = &whole[96_000..240_000];
    assert_placed(align(&song, RATE, vocal, RATE), 13.0);
}

#[test]
fn rates_may_differ() {
    let song = song(44_100, 40.0, &melody(44_100, 3, 20.0), 7.25);
    let vocal = melody(48_000, 3, 20.0);
    assert_placed(align(&song, 44_100, &vocal, 48_000), 7.25);
}

#[test]
fn a_mostly_silent_vocal_file_is_placed() {
    let phrase = melody(RATE, 4, 6.0);
    // 40 秒のファイルの 18 秒目からの 6 秒だけに声がある。 原曲では 25 秒目から
    let mut vocal = vec![0.0; 480_000];
    vocal[216_000..216_000 + phrase.len()].copy_from_slice(&phrase);
    let song = song(RATE, 40.0, &phrase, 25.0);
    assert_placed(align(&song, RATE, &vocal, RATE), 7.0);
}

#[test]
fn a_short_inverted_vocal_is_placed_late_in_a_ten_minute_song() {
    let voice = melody(RATE, 7, 6.0);
    let song = song(RATE, 600.0, &voice, 434.0);
    let inverted: Vec<f32> = voice.iter().map(|x| -x).collect();
    let result = align(&song, RATE, &inverted, RATE);
    assert_placed(result, 434.0);
    // 負の山の横の、正の山ではなく、声の頭のサンプルに合う
    assert!(
        matches!(
            result,
            Some((VocalPlacement::Placed(at), _)) if (at.0 - 434.0).abs() < 1e-9
        ),
        "{result:?}"
    );
}

#[test]
fn an_unrelated_vocal_is_not_placed() {
    let song = song(RATE, 40.0, &melody(RATE, 1, 20.0), 7.25);
    for seed in [101, 102, 103] {
        let result = align(&song, RATE, &melody(RATE, seed, 20.0), RATE);
        assert!(
            matches!(
                result,
                Some((VocalPlacement::NotPlaced, details))
                    if details.best.is_some()
                        && details.ratio.is_some_and(|ratio| ratio < 1.5)
                        && details.reason == Some(VocalMismatch::LowSampleRate)
            ),
            "種 {seed}: {result:?}"
        );
    }
}

#[test]
fn five_seconds_is_long_enough_and_one_sample_less_is_not() {
    // 44100 Hz の 220499 サンプルは、12 kHz にすると 5 秒ちょうどと同じ 60000 サンプルになる
    let voice = melody(44_100, 5, 10.0);
    let short_song = song(44_100, 5.0, &voice, 0.0);
    assert_eq!(short_song.len(), 220_500);
    assert_placed(align(&short_song, 44_100, &voice, 44_100), 0.0);
    assert_rejected_before_comparing(align(&short_song[..220_499], 44_100, &voice, 44_100));

    let short_voice = melody(44_100, 6, 5.0);
    assert_eq!(short_voice.len(), 220_500);
    let long_song = song(44_100, 10.0, &short_voice, 2.0);
    assert_placed(align(&long_song, 44_100, &short_voice, 44_100), 2.0);
    assert_rejected_before_comparing(align(&long_song, 44_100, &short_voice[..220_499], 44_100));
}

#[test]
fn silence_is_not_placed() {
    let voice = melody(RATE, 1, 10.0);
    let silent = vec![0.0; 120_000];
    assert_rejected_before_comparing(align(&silent, RATE, &voice, RATE));
    assert_rejected_before_comparing(align(&song(RATE, 10.0, &voice, 0.0), RATE, &silent, RATE));
}

#[test]
fn non_finite_and_huge_samples_do_not_panic() {
    let mut vocal = melody(RATE, 1, 20.0);
    let mut song = song(RATE, 40.0, &vocal, 7.25);
    // 有限でないサンプルは 0 として扱うので、位置は変わらない
    song[1000..1100].fill(f32::NAN);
    vocal[500] = f32::INFINITY;
    vocal[600] = f32::NEG_INFINITY;
    assert_placed(align(&song, RATE, &vocal, RATE), 7.25);

    song[2000..2100].fill(1e38);
    vocal[3000..3100].fill(f32::MIN);
    for rate in [RATE, 48_000] {
        let result = std::panic::catch_unwind(|| align(&song, rate, &vocal, rate));
        assert!(matches!(result, Ok(Some(_))), "{rate}: {result:?}");
    }

    let broken = vec![f32::NAN; 120_000];
    assert_rejected_before_comparing(align(&broken, RATE, &vocal, RATE));
}

#[test]
fn progress_reaches_one_without_decreasing() {
    let voice = melody(44_100, 1, 10.0);
    let song = song(44_100, 20.0, &voice, 3.0);
    let progress = RecordingProgress::new();
    let result = align_original_vocal(&song, 44_100, &voice, 44_100, &progress);
    assert!(result.is_some());
    let reports = progress.reports();
    assert_eq!(reports.first(), Some(&0.0), "{reports:?}");
    assert_eq!(reports.last(), Some(&1.0), "{reports:?}");
    assert!(
        reports.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reports:?}"
    );
    // 変換は 0.10 まで、相互相関は 0.20 まで
    for end in [0.10, 0.20] {
        assert!(
            reports.iter().any(|&value| (value - end).abs() < 1e-9),
            "{end}: {reports:?}"
        );
    }

    // 短すぎる音でも 1.0 で終わる
    let progress = RecordingProgress::new();
    let result = align_original_vocal(&[0.0; 10], RATE, &voice, 44_100, &progress);
    assert_eq!(result, Some(VocalPlacement::NotPlaced));
    assert_eq!(progress.reports().last(), Some(&1.0));
}

#[test]
fn cancelling_returns_none() {
    let voice = melody(RATE, 1, 10.0);
    let song = song(RATE, 20.0, &voice, 3.0);
    for progress in [
        RecordingProgress::cancelled_from_start(),
        RecordingProgress::cancel_at_fraction(0.15),
    ] {
        let result = align_original_vocal(&song, RATE, &voice, RATE, &progress);
        let reports = progress.reports();
        assert_eq!(result, None, "{reports:?}");
        // 最後まで計算せずに止める
        assert!(reports.iter().all(|&value| value < 0.20), "{reports:?}");
    }
    // 短すぎる音でも、キャンセルが先
    let result = align_original_vocal(
        &[],
        RATE,
        &voice,
        RATE,
        &RecordingProgress::cancelled_from_start(),
    );
    assert_eq!(result, None);
}

#[test]
fn repeated_runs_agree() {
    let voice = melody(44_100, 1, 10.0);
    let song = song(44_100, 20.0, &voice, 3.0);
    let run = || {
        align(&song, 44_100, &voice, 44_100)
            .map(|(placement, details)| (placement, details, details.ratio.map(f64::to_bits)))
    };
    let first = run();
    assert!(first.is_some());
    assert_eq!(run(), first);
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("スレッドプールを作る");
        assert_eq!(pool.install(run), first, "{threads} スレッド");
    }
}

/// `run` が panic したときの文。 panic しなければ空。
fn panic_message(run: impl FnOnce() + std::panic::UnwindSafe) -> String {
    std::panic::catch_unwind(run)
        .err()
        .and_then(|payload| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
        })
        .unwrap_or_default()
}

#[test]
fn a_sample_rate_outside_the_range_panics() {
    for (song_rate, vocal_rate) in [(7999, RATE), (RATE, 7999), (384_001, RATE), (RATE, 384_001)] {
        let message = panic_message(move || {
            let _ = align(&[0.0; 10], song_rate, &[0.0; 10], vocal_rate);
        });
        assert!(
            message.contains("sample_rate"),
            "{song_rate} {vocal_rate}: {message:?}"
        );
    }
}
