//! 手元の曲で、曲の位置合わせと頭合わせの当たり方を測るコマンド `measure_song_alignment` の本体 (f232)。
//! アプリと同じ読み込み (`read_input`) と vox-analysis の公開の関数で求め、結果とかかった時間を
//! `項目: 値` の行にする。 値がない項目は `なし` と書く。 `examples/measure_song_alignment.rs` は `run` を
//! 呼ぶだけである。
//!
//! 結果は渡した出力にだけ書き、ファイルは作らず、入力のファイルも変えない。 出力と誤りの文に、ファイル名・
//! パス・渡された引数の文字列を入れない (測った数値を記録に写すときに、曲名が漏れないため)。

use std::io::Write;
use std::time::Duration;

use vox_analysis::{
    PlacementMethod, SongAlignment, SongAlignmentDetails, SongMismatch, SongTempo, VocalMismatch,
    VocalPlacement, VocalPlacementDetails, align_original_vocal_with_details,
    align_songs_with_details,
};
use vox_model::Seconds;

use super::measure_analysis::{
    Audio, NoProgress, load, seconds_text, timed, unfinished, write_lines,
};

/// 使い方の文。
const USAGE: &str = "使い方: measure_song_alignment <songs|vocal> <原曲> <カラオケかボーカル>";

/// 音名の数。 回転は、半分 (6 半音) より大きければ下げる向きに書く。
const PITCH_CLASSES: i32 = 12;

/// `項目: 値` の行。 値がなければ `なし`。
fn item(name: &str, value: Option<String>) -> String {
    let value = value.unwrap_or_else(|| "なし".to_string());
    format!("{name}: {value}")
}

/// 符号つきの秒の、小数第 3 位の文。 相対の位置と、その候補に使う。
fn offset_text(offset: Seconds) -> String {
    format!("{:+.3} 秒", offset.0)
}

fn yes_no_text(value: bool) -> String {
    if value { "はい" } else { "いいえ" }.to_string()
}

/// 音名の回転 (0〜11) を、−5〜+6 の半音の文にする。
fn rotation_text(rotation: u8) -> String {
    let up = i32::from(rotation);
    let semitones = if up > PITCH_CLASSES / 2 {
        up - PITCH_CLASSES
    } else {
        up
    };
    format!("{semitones:+} 半音")
}

/// 競合との度合いの差 (`A / C − 1`) の文。 `C` が 0 のときの正の無限大は、言葉で書く。
fn margin_text(margin: f64) -> String {
    if margin == f64::INFINITY {
        "比べる相手の度合いが 0".to_string()
    } else {
        format!("{:.1}%", margin * 100.0)
    }
}

fn mismatch_text(reason: SongMismatch) -> &'static str {
    match reason {
        SongMismatch::TooShort => "音が短い",
        SongMismatch::Silent => "無音",
        SongMismatch::NoCandidate => "候補がない",
        SongMismatch::ShortMatch => "続きが短い",
        SongMismatch::LowSimilarity => "似ている度合いが低い",
        SongMismatch::Ambiguous => "位置を 1 つに決められない",
        SongMismatch::NoOnset => "発音の強さで合わせられない",
    }
}

/// 曲の位置合わせの結果の行。 点の行は、テンポが違うときだけ出す。 点のカラオケの秒は、対応した後の秒に
/// 相対の位置を足した値で、正しい位置と比べるときに使う。
fn song_lines(
    alignment: &SongAlignment,
    details: &SongAlignmentDetails,
    time: Duration,
) -> Vec<String> {
    let songs = match alignment {
        SongAlignment::Aligned(songs) => Some(songs),
        SongAlignment::NotAligned => None,
    };
    let result = match (songs, details.reason) {
        (Some(_), _) => "合う".to_string(),
        (None, Some(reason)) => format!("合わない ({})", mismatch_text(reason)),
        (None, None) => "合わない".to_string(),
    };
    let competitor = details.competitor;
    let mut lines = vec![
        item("結果", Some(result)),
        item("相対の位置", songs.map(|songs| offset_text(songs.position))),
        item("一部だけ", songs.map(|songs| yes_no_text(songs.partial))),
        item(
            "テンポが違う",
            songs.map(|songs| yes_no_text(matches!(songs.tempo, SongTempo::Different(_)))),
        ),
        item("音名の回転", details.rotation.map(rotation_text)),
        item(
            "速さの比の範囲",
            details
                .ratio_range
                .map(|(low, high)| format!("{low:.4}〜{high:.4}")),
        ),
        item(
            "続きの始まり",
            details.span.map(|(start, _)| seconds_text(start.0)),
        ),
        item(
            "続きの終わり",
            details.span.map(|(_, end)| seconds_text(end.0)),
        ),
        item(
            "一番近い競合の位置",
            competitor.map(|found| offset_text(found.position)),
        ),
        item(
            "一番近い競合との度合いの差",
            competitor.map(|found| margin_text(found.margin)),
        ),
        item(
            "度合いの平均",
            details
                .similarity
                .map(|similarity| format!("{similarity:.3}")),
        ),
        item("対応の点の数", Some(details.point_count.to_string())),
    ];
    if let Some(songs) = songs
        && let SongTempo::Different(points) = &songs.tempo
    {
        lines.extend((1..).zip(points).map(|(number, point)| {
            format!(
                "点 {number}: 原曲 {} → カラオケ {}",
                seconds_text(point.source.0),
                seconds_text(point.mapped.0 + songs.position.0)
            )
        }));
    }
    lines.push(item("かかった時間", Some(seconds_text(time.as_secs_f64()))));
    lines
}

fn method_text(method: PlacementMethod) -> &'static str {
    match method {
        PlacementMethod::Waveform => "波形の重なり",
        PlacementMethod::Sections => "場所ごとのずれ",
    }
}

fn vocal_mismatch_text(reason: VocalMismatch) -> &'static str {
    match reason {
        VocalMismatch::TooShortOrSilent => "音が短いか無音",
        VocalMismatch::LowSampleRate => "サンプルレートが足りない",
        VocalMismatch::UnclearLowBand => "低い帯域の比が足りない",
        VocalMismatch::BandsDisagree => "2 つの帯域の位置が合わない",
        VocalMismatch::FewSections => "使える区間が足りない",
    }
}

/// 頭合わせの結果の行。 行わなかった段の値は `なし`。
fn vocal_lines(
    placement: VocalPlacement,
    details: &VocalPlacementDetails,
    time: Duration,
) -> Vec<String> {
    let position = match placement {
        VocalPlacement::Placed(position) => Some(position),
        VocalPlacement::NotPlaced => None,
    };
    let result = match (position, details.reason) {
        (Some(_), _) => "合う".to_string(),
        (None, Some(reason)) => format!("合わない ({})", vocal_mismatch_text(reason)),
        (None, None) => "合わない".to_string(),
    };
    let ratio_text = |ratio: f64| format!("{ratio:.3}");
    vec![
        item("結果", Some(result)),
        item("相対の位置", position.map(offset_text)),
        item(
            "合わせた計算",
            details.method.map(|method| method_text(method).to_string()),
        ),
        item("2 番目の山の位置", details.second.map(offset_text)),
        item("2 番目の山との高さの比", details.ratio.map(ratio_text)),
        item("低い帯域の位置", details.low_band.map(offset_text)),
        item(
            "低い帯域の 2 番目との比",
            details.low_band_ratio.map(ratio_text),
        ),
        item("高い帯域の位置", details.high_band.map(offset_text)),
        item(
            "使えた区間の数",
            details.section_count.map(|count| count.to_string()),
        ),
        item("かかった時間", Some(seconds_text(time.as_secs_f64()))),
    ]
}

/// 原曲とカラオケの時間の対応を求めて、行にする。
fn measure_songs(song: &Audio, karaoke: &Audio) -> Result<Vec<String>, String> {
    let (result, time) = timed(|| {
        align_songs_with_details(
            &song.mono,
            song.sample_rate,
            &karaoke.mono,
            karaoke.sample_rate,
            &NoProgress,
        )
    });
    let (alignment, details) = result.ok_or_else(unfinished)?;
    Ok(song_lines(&alignment, &details, time))
}

/// 別に用意したボーカルが原曲のどこに当たるかを求めて、行にする。
fn measure_vocal(song: &Audio, vocal: &Audio) -> Result<Vec<String>, String> {
    let (result, time) = timed(|| {
        align_original_vocal_with_details(
            &song.mono,
            song.sample_rate,
            &vocal.mono,
            vocal.sample_rate,
            &NoProgress,
        )
    });
    let (placement, details) = result.ok_or_else(unfinished)?;
    Ok(vocal_lines(placement, &details, time))
}

/// 測定のコマンドを実行する。 `args` はプログラム名を除いた引数 (`<songs|vocal> <原曲> <カラオケかボーカル>`)。
/// `songs` は曲の位置合わせ、`vocal` は頭合わせを測る。 結果は `out` に 1 行 1 項目で書く。 合わないのは
/// 結果の 1 つで、誤りではない。
///
/// 入力をすべて読んで確かめてから測るので、引数と入力の誤りでは何も書かない。
///
/// # Errors
///
/// 引数の数が 3 でない、1 番目の引数が `songs` でも `vocal` でもない、入力を読めない、音声が空、サンプル
/// レートが解析の範囲 (8000 Hz 以上 384000 Hz 以下) の外、結果を書けないとき。 文にはファイル名・パス・
/// 引数の文字列を入れず、何番目の引数かで示す。
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let [mode, song_path, other_path] = args else {
        return Err(USAGE.to_string());
    };
    let measure = match mode.as_str() {
        "songs" => measure_songs,
        "vocal" => measure_vocal,
        _ => {
            return Err(format!(
                "1 番目の引数に指定できるのは songs か vocal だけです\n{USAGE}"
            ));
        }
    };
    let song = load(2, song_path)?;
    let other = load(3, other_path)?;
    write_lines(out, &measure(&song, &other)?)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use vox_analysis::{AlignedSongs, CompetitorDetails, SongMismatch, SongTempo, TimePoint};
    use vox_model::Seconds;
    use vox_testkit::{
        AccompanimentSpec, SynthNote, TempDir, accompaniment, noise, note_sequence, silence,
        wav_f32,
    };

    use super::*;

    /// 解析と同じサンプルレート。
    const RATE: u32 = 12_000;

    fn write_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> String {
        let written = fs::write(path, wav_f32(1, sample_rate, samples));
        assert!(written.is_ok(), "{written:?}");
        path.display().to_string()
    }

    /// `run` の結果と、出力した行。
    fn run_lines(args: &[&str]) -> (Result<(), String>, Vec<String>) {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let mut out = Vec::new();
        let result = run(&args, &mut out);
        let text = String::from_utf8_lossy(&out);
        (result, text.lines().map(ToString::to_string).collect())
    }

    /// `項目: 値` の行の値。
    fn value_of<'a>(lines: &'a [String], item: &str) -> Option<&'a str> {
        let prefix = format!("{item}: ");
        lines.iter().find_map(|line| line.strip_prefix(&prefix))
    }

    /// `+1.234 秒` の形の値の秒。 形が違えば `None`。
    fn signed_seconds(value: Option<&str>) -> Option<f64> {
        let number = value?.strip_suffix(" 秒")?;
        number
            .starts_with(['+', '-'])
            .then(|| number.parse().ok())
            .flatten()
    }

    fn points(pairs: &[(f64, f64)]) -> Vec<TimePoint> {
        pairs
            .iter()
            .map(|&(source, mapped)| TimePoint {
                source: Seconds(source),
                mapped: Seconds(mapped),
            })
            .collect()
    }

    #[test]
    fn the_lines_of_an_aligned_pair_list_every_item() {
        let alignment = SongAlignment::Aligned(AlignedSongs {
            position: Seconds(1.234),
            partial: false,
            tempo: SongTempo::Same,
        });
        let details = SongAlignmentDetails {
            reason: None,
            rotation: Some(3),
            ratio_range: Some((0.999, 1.001)),
            span: Some((Seconds(4.0), Seconds(76.5))),
            similarity: Some(0.8766),
            competitor: Some(CompetitorDetails {
                position: Seconds(-6.766),
                margin: 0.1234,
            }),
            point_count: 15,
        };
        assert_eq!(
            song_lines(&alignment, &details, Duration::from_millis(2500)),
            [
                "結果: 合う",
                "相対の位置: +1.234 秒",
                "一部だけ: いいえ",
                "テンポが違う: いいえ",
                "音名の回転: +3 半音",
                "速さの比の範囲: 0.9990〜1.0010",
                "続きの始まり: 4.000 秒",
                "続きの終わり: 76.500 秒",
                "一番近い競合の位置: -6.766 秒",
                "一番近い競合との度合いの差: 12.3%",
                "度合いの平均: 0.877",
                "対応の点の数: 15",
                "かかった時間: 2.500 秒",
            ]
        );
    }

    /// 点のカラオケの秒は、対応した後の秒に相対の位置を足した値。
    #[test]
    fn the_lines_of_another_tempo_list_the_points_in_karaoke_seconds() {
        let alignment = SongAlignment::Aligned(AlignedSongs {
            position: Seconds(-1.5),
            partial: true,
            tempo: SongTempo::Different(points(&[(4.0, 4.0), (10.0, 10.6), (20.0, 21.75)])),
        });
        let details = SongAlignmentDetails {
            rotation: Some(0),
            point_count: 20,
            ..SongAlignmentDetails::default()
        };
        assert_eq!(
            song_lines(&alignment, &details, Duration::from_millis(1)),
            [
                "結果: 合う",
                "相対の位置: -1.500 秒",
                "一部だけ: はい",
                "テンポが違う: はい",
                "音名の回転: +0 半音",
                "速さの比の範囲: なし",
                "続きの始まり: なし",
                "続きの終わり: なし",
                "一番近い競合の位置: なし",
                "一番近い競合との度合いの差: なし",
                "度合いの平均: なし",
                "対応の点の数: 20",
                "点 1: 原曲 4.000 秒 → カラオケ 2.500 秒",
                "点 2: 原曲 10.000 秒 → カラオケ 9.100 秒",
                "点 3: 原曲 20.000 秒 → カラオケ 20.250 秒",
                "かかった時間: 0.001 秒",
            ]
        );
    }

    #[test]
    fn a_rejected_pair_reports_the_reason_and_no_position() {
        for (reason, text) in [
            (SongMismatch::TooShort, "音が短い"),
            (SongMismatch::Silent, "無音"),
            (SongMismatch::NoCandidate, "候補がない"),
            (SongMismatch::ShortMatch, "続きが短い"),
            (SongMismatch::LowSimilarity, "似ている度合いが低い"),
            (SongMismatch::Ambiguous, "位置を 1 つに決められない"),
            (SongMismatch::NoOnset, "発音の強さで合わせられない"),
        ] {
            let details = SongAlignmentDetails {
                reason: Some(reason),
                ..SongAlignmentDetails::default()
            };
            assert_eq!(
                song_lines(&SongAlignment::NotAligned, &details, Duration::from_secs(1)),
                [
                    format!("結果: 合わない ({text})").as_str(),
                    "相対の位置: なし",
                    "一部だけ: なし",
                    "テンポが違う: なし",
                    "音名の回転: なし",
                    "速さの比の範囲: なし",
                    "続きの始まり: なし",
                    "続きの終わり: なし",
                    "一番近い競合の位置: なし",
                    "一番近い競合との度合いの差: なし",
                    "度合いの平均: なし",
                    "対応の点の数: 0",
                    "かかった時間: 1.000 秒",
                ]
            );
        }
    }

    /// 音名の回転は、−5〜+6 の半音で書く。
    #[test]
    fn the_rotation_is_written_from_minus_five_to_plus_six_semitones() {
        for (rotation, text) in [
            (0, "+0 半音"),
            (1, "+1 半音"),
            (6, "+6 半音"),
            (7, "-5 半音"),
            (11, "-1 半音"),
        ] {
            let details = SongAlignmentDetails {
                rotation: Some(rotation),
                ..SongAlignmentDetails::default()
            };
            let lines = song_lines(&SongAlignment::NotAligned, &details, Duration::ZERO);
            assert_eq!(value_of(&lines, "音名の回転"), Some(text), "{rotation}");
        }
    }

    /// 競合の度合いが 0 で差が無限大のときは、`inf` と書かない。
    #[test]
    fn an_infinite_margin_is_written_in_words() {
        for (margin, text) in [(f64::INFINITY, "比べる相手の度合いが 0"), (-1.0, "-100.0%")]
        {
            let details = SongAlignmentDetails {
                competitor: Some(CompetitorDetails {
                    position: Seconds(2.0),
                    margin,
                }),
                ..SongAlignmentDetails::default()
            };
            let lines = song_lines(&SongAlignment::NotAligned, &details, Duration::ZERO);
            assert_eq!(
                value_of(&lines, "一番近い競合との度合いの差"),
                Some(text),
                "{margin}"
            );
            assert_eq!(
                value_of(&lines, "一番近い競合の位置"),
                Some("+2.000 秒"),
                "{margin}"
            );
        }
    }

    #[test]
    fn the_lines_of_a_vocal_show_the_position_or_the_reason() {
        // 波形の山の値だけがある内訳。 後の段の値は、ここに足していく
        let waveform = VocalPlacementDetails {
            best: Some(Seconds(3.0)),
            second: Some(Seconds(12.125)),
            ratio: Some(1.2),
            ..VocalPlacementDetails::default()
        };
        let low_band = VocalPlacementDetails {
            low_band: Some(Seconds(-0.041)),
            low_band_ratio: Some(5.4876),
            ..waveform
        };
        let sections = VocalPlacementDetails {
            method: Some(PlacementMethod::Sections),
            high_band: Some(Seconds(-0.063)),
            section_count: Some(120),
            ..low_band
        };
        let rejected = |reason, details| VocalPlacementDetails {
            reason: Some(reason),
            ..details
        };

        // 波形の山で合う
        let placed = VocalPlacementDetails {
            best: Some(Seconds(7.25)),
            second: Some(Seconds(-0.5)),
            ratio: Some(2.3456),
            method: Some(PlacementMethod::Waveform),
            ..VocalPlacementDetails::default()
        };
        assert_eq!(
            vocal_lines(
                VocalPlacement::Placed(Seconds(7.25)),
                &placed,
                Duration::from_millis(1500)
            ),
            [
                "結果: 合う",
                "相対の位置: +7.250 秒",
                "合わせた計算: 波形の重なり",
                "2 番目の山の位置: -0.500 秒",
                "2 番目の山との高さの比: 2.346",
                "低い帯域の位置: なし",
                "低い帯域の 2 番目との比: なし",
                "高い帯域の位置: なし",
                "使えた区間の数: なし",
                "かかった時間: 1.500 秒",
            ]
        );
        // 区間ごとの包絡で合う。 相対の位置は、一番高い山ではなく結果の位置
        assert_eq!(
            vocal_lines(
                VocalPlacement::Placed(Seconds(-0.042)),
                &sections,
                Duration::from_secs(2)
            ),
            [
                "結果: 合う",
                "相対の位置: -0.042 秒",
                "合わせた計算: 場所ごとのずれ",
                "2 番目の山の位置: +12.125 秒",
                "2 番目の山との高さの比: 1.200",
                "低い帯域の位置: -0.041 秒",
                "低い帯域の 2 番目との比: 5.488",
                "高い帯域の位置: -0.063 秒",
                "使えた区間の数: 120",
                "かかった時間: 2.000 秒",
            ]
        );
        assert_eq!(
            vocal_lines(
                VocalPlacement::NotPlaced,
                &rejected(
                    VocalMismatch::TooShortOrSilent,
                    VocalPlacementDetails::default()
                ),
                Duration::ZERO
            ),
            [
                "結果: 合わない (音が短いか無音)",
                "相対の位置: なし",
                "合わせた計算: なし",
                "2 番目の山の位置: なし",
                "2 番目の山との高さの比: なし",
                "低い帯域の位置: なし",
                "低い帯域の 2 番目との比: なし",
                "高い帯域の位置: なし",
                "使えた区間の数: なし",
                "かかった時間: 0.000 秒",
            ]
        );
        assert_eq!(
            vocal_lines(
                VocalPlacement::NotPlaced,
                &rejected(VocalMismatch::LowSampleRate, waveform),
                Duration::from_secs(1)
            ),
            [
                "結果: 合わない (サンプルレートが足りない)",
                "相対の位置: なし",
                "合わせた計算: なし",
                "2 番目の山の位置: +12.125 秒",
                "2 番目の山との高さの比: 1.200",
                "低い帯域の位置: なし",
                "低い帯域の 2 番目との比: なし",
                "高い帯域の位置: なし",
                "使えた区間の数: なし",
                "かかった時間: 1.000 秒",
            ]
        );
        let unclear = VocalPlacementDetails {
            low_band_ratio: Some(1.5),
            ..low_band
        };
        assert_eq!(
            vocal_lines(
                VocalPlacement::NotPlaced,
                &rejected(VocalMismatch::UnclearLowBand, unclear),
                Duration::from_secs(1)
            ),
            [
                "結果: 合わない (低い帯域の比が足りない)",
                "相対の位置: なし",
                "合わせた計算: なし",
                "2 番目の山の位置: +12.125 秒",
                "2 番目の山との高さの比: 1.200",
                "低い帯域の位置: -0.041 秒",
                "低い帯域の 2 番目との比: 1.500",
                "高い帯域の位置: なし",
                "使えた区間の数: なし",
                "かかった時間: 1.000 秒",
            ]
        );
        let disagreeing = VocalPlacementDetails {
            high_band: Some(Seconds(2.5)),
            ..low_band
        };
        assert_eq!(
            vocal_lines(
                VocalPlacement::NotPlaced,
                &rejected(VocalMismatch::BandsDisagree, disagreeing),
                Duration::from_secs(1)
            ),
            [
                "結果: 合わない (2 つの帯域の位置が合わない)",
                "相対の位置: なし",
                "合わせた計算: なし",
                "2 番目の山の位置: +12.125 秒",
                "2 番目の山との高さの比: 1.200",
                "低い帯域の位置: -0.041 秒",
                "低い帯域の 2 番目との比: 5.488",
                "高い帯域の位置: +2.500 秒",
                "使えた区間の数: なし",
                "かかった時間: 1.000 秒",
            ]
        );
        let few = VocalPlacementDetails {
            method: None,
            section_count: Some(4),
            ..sections
        };
        assert_eq!(
            vocal_lines(
                VocalPlacement::NotPlaced,
                &rejected(VocalMismatch::FewSections, few),
                Duration::from_secs(1)
            ),
            [
                "結果: 合わない (使える区間が足りない)",
                "相対の位置: なし",
                "合わせた計算: なし",
                "2 番目の山の位置: +12.125 秒",
                "2 番目の山との高さの比: 1.200",
                "低い帯域の位置: -0.041 秒",
                "低い帯域の 2 番目との比: 5.488",
                "高い帯域の位置: -0.063 秒",
                "使えた区間の数: 4",
                "かかった時間: 1.000 秒",
            ]
        );
        // 理由がなければ、`合わない` だけを書く
        let lines = vocal_lines(VocalPlacement::NotPlaced, &waveform, Duration::ZERO);
        assert_eq!(value_of(&lines, "結果"), Some("合わない"), "{lines:?}");
    }

    /// 小節ごとに、乱数の長三和音か短三和音を鳴らす伴奏。 `transpose` 半音上げる。
    fn backing(rate: u32, seconds: f64, transpose: u8) -> Vec<f32> {
        let random = noise(1, 1.0, 400);
        let (pairs, _) = random.as_chunks::<2>();
        let mut spec = AccompanimentSpec::new(rate, seconds, 120.0);
        spec.chords = pairs
            .iter()
            .map(|&[root, quality]| {
                let root = 48.0 + (6.0 * (f64::from(root) + 1.0)).floor().min(11.0);
                let third = if quality < 0.0 { 3.0 } else { 4.0 };
                [0.0, third, 7.0]
                    .iter()
                    .map(|step| root + step + f64::from(transpose))
                    .collect()
            })
            .collect();
        spec.chord_gain = 3.0;
        accompaniment(&spec).pcm
    }

    /// `seed` ごとに違う音高と長さの音符を並べた声。
    fn melody(rate: u32, seed: u64, seconds: f64) -> Vec<f32> {
        let mut random = noise(seed, 1.0, 2000)
            .into_iter()
            .map(|x| (f64::from(x) + 1.0) / 2.0);
        let mut next = || random.next().unwrap_or_default().min(0.999);
        let mut notes = Vec::new();
        let mut start = 0.0;
        loop {
            let end = start + 0.2 + 0.4 * next();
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

    /// 出力の行に、入力のファイル名とフォルダ名がないことを確かめる。 入力の名前は `himitsu` を含むこと。
    #[track_caller]
    fn assert_no_names(lines: &[String], folder: &Path) {
        let folder = folder.display().to_string();
        for line in lines {
            assert!(
                !line.contains("himitsu") && !line.contains(&folder),
                "{line}"
            );
        }
    }

    /// フォルダのファイルの名前と中身が `before` のままであることを確かめる。 中身は大きいので、失敗の文には
    /// 名前だけを出す。
    #[track_caller]
    fn assert_unchanged(folder: &Path, before: &[(OsString, Vec<u8>)]) {
        let after = contents(folder);
        let names: Vec<_> = after.iter().map(|(name, _)| name).collect();
        assert!(after == before, "入力のフォルダが変わった: {names:?}");
    }

    /// カラオケは、原曲の伴奏を 3 半音上げて、頭に 3 秒の無音を足した音。 サンプルレートは原曲と違う。
    #[test]
    fn songs_takes_the_original_and_then_the_karaoke() {
        let dir = TempDir::new("himitsu-songs");
        let original = write_wav(
            &dir.path().join("himitsu-original.wav"),
            RATE,
            &backing(RATE, 45.0, 0),
        );
        // 24 kHz の 3 秒は 72000 サンプル
        let mut shifted = silence(72_000);
        shifted.extend(backing(24_000, 45.0, 3));
        let karaoke = write_wav(&dir.path().join("himitsu-karaoke.wav"), 24_000, &shifted);
        let before = contents(dir.path());

        let (result, lines) = run_lines(&["songs", &original, &karaoke]);

        assert_eq!(result, Ok(()));
        assert_eq!(value_of(&lines, "結果"), Some("合う"), "{lines:?}");
        let position = signed_seconds(value_of(&lines, "相対の位置"));
        assert!(
            position.is_some_and(|position| (position - 3.0).abs() <= 0.01),
            "{lines:?}"
        );
        assert_eq!(value_of(&lines, "一部だけ"), Some("いいえ"), "{lines:?}");
        assert_eq!(
            value_of(&lines, "テンポが違う"),
            Some("いいえ"),
            "{lines:?}"
        );
        assert_eq!(value_of(&lines, "音名の回転"), Some("+3 半音"), "{lines:?}");
        assert!(value_of(&lines, "かかった時間").is_some(), "{lines:?}");
        assert_no_names(&lines, dir.path());
        assert_unchanged(dir.path(), &before);
    }

    /// ボーカルは、原曲の伴奏に埋めた声で、原曲の 7.25 秒目から。 サンプルレートは原曲と違う。
    #[test]
    fn vocal_takes_the_original_and_then_the_vocal() {
        let dir = TempDir::new("himitsu-original-vocal");
        let mut mix = backing(RATE, 20.0, 0);
        // 7.25 秒は 87000 サンプル目
        for (slot, sample) in mix.iter_mut().skip(87_000).zip(&melody(RATE, 1, 10.0)) {
            *slot += 0.3 * sample;
        }
        let original = write_wav(&dir.path().join("himitsu-original.wav"), RATE, &mix);
        let vocal = write_wav(
            &dir.path().join("himitsu-vocal.wav"),
            24_000,
            &melody(24_000, 1, 10.0),
        );
        let before = contents(dir.path());

        let (result, lines) = run_lines(&["vocal", &original, &vocal]);

        assert_eq!(result, Ok(()));
        assert_eq!(value_of(&lines, "結果"), Some("合う"), "{lines:?}");
        assert_eq!(
            value_of(&lines, "相対の位置"),
            Some("+7.250 秒"),
            "{lines:?}"
        );
        assert!(value_of(&lines, "かかった時間").is_some(), "{lines:?}");
        assert_no_names(&lines, dir.path());
        assert_unchanged(dir.path(), &before);
    }

    /// 48 kHz の違う声は、波形の山では合わず、帯域の位置を比べる計算まで進む。
    #[test]
    fn a_vocal_that_reaches_the_band_check_is_measured_without_names() {
        let dir = TempDir::new("himitsu-processed-vocal");
        let original = write_wav(
            &dir.path().join("himitsu-original.wav"),
            48_000,
            &melody(48_000, 1, 8.0),
        );
        let vocal = write_wav(
            &dir.path().join("himitsu-vocal.wav"),
            48_000,
            &melody(48_000, 2, 8.0),
        );
        let before = contents(dir.path());

        let (result, lines) = run_lines(&["vocal", &original, &vocal]);

        assert_eq!(result, Ok(()));
        assert!(
            signed_seconds(value_of(&lines, "低い帯域の位置")).is_some(),
            "{lines:?}"
        );
        assert_eq!(value_of(&lines, "合わせた計算"), Some("なし"), "{lines:?}");
        assert_no_names(&lines, dir.path());
        assert_unchanged(dir.path(), &before);
    }

    /// 2 秒の音は、曲の位置合わせにも頭合わせにも短い。
    #[test]
    fn short_sounds_do_not_align_in_either_mode() {
        let dir = TempDir::new("measure-short-songs");
        let short = write_wav(&dir.path().join("s.wav"), RATE, &backing(RATE, 2.0, 0));

        let (result, lines) = run_lines(&["songs", &short, &short]);
        assert_eq!(result, Ok(()));
        assert_eq!(value_of(&lines, "結果"), Some("合わない (音が短い)"));

        let (result, lines) = run_lines(&["vocal", &short, &short]);
        assert_eq!(result, Ok(()));
        assert_eq!(value_of(&lines, "結果"), Some("合わない (音が短いか無音)"));
    }

    /// 特徴のある名前のファイル。
    struct Inputs {
        dir: TempDir,
        song: String,
        other: String,
        text: String,
        empty: String,
        low_rate: String,
        missing: String,
    }

    fn inputs() -> Inputs {
        let dir = TempDir::new("himitsu-folder");
        let path = |name: &str| dir.path().join(name);
        let song = write_wav(&path("himitsu-song.wav"), RATE, &backing(RATE, 2.0, 0));
        let other = write_wav(&path("himitsu-other.wav"), RATE, &melody(RATE, 1, 6.0));
        let empty = write_wav(&path("himitsu-empty.wav"), RATE, &[]);
        let low_rate = write_wav(&path("himitsu-low.wav"), 4000, &silence(4000));
        let text = path("himitsu-text.wav");
        let written = fs::write(&text, "音声ではないファイル");
        assert!(written.is_ok(), "{written:?}");
        let text = text.display().to_string();
        let missing = path("himitsu-missing.wav").display().to_string();
        Inputs {
            dir,
            song,
            other,
            text,
            empty,
            low_rate,
            missing,
        }
    }

    /// 失敗の引数の組と、誤りの文の始まり。
    fn failures(inputs: &Inputs) -> Vec<(Vec<&str>, &'static str)> {
        let Inputs {
            song,
            other,
            text,
            empty,
            low_rate,
            missing,
            ..
        } = inputs;
        let usage = "使い方: measure_song_alignment ";
        vec![
            (vec![], usage),
            (vec!["songs", song], usage),
            (vec!["songs", song, other, "himitsu-extra"], usage),
            (vec!["himitsu-mode", song, other], "1 番目の引数"),
            (vec!["songs", missing, other], "2 番目の引数"),
            (vec!["vocal", song, missing], "3 番目の引数"),
            (vec!["songs", text, other], "2 番目の引数"),
            (vec!["vocal", song, text], "3 番目の引数"),
            (vec!["vocal", empty, other], "2 番目の引数"),
            (vec!["songs", song, empty], "3 番目の引数"),
            (vec!["songs", low_rate, other], "2 番目の引数"),
            (vec!["vocal", song, low_rate], "3 番目の引数"),
        ]
    }

    #[test]
    fn invalid_arguments_and_inputs_fail_with_the_position_of_the_argument() {
        let inputs = inputs();
        for (args, start) in failures(&inputs) {
            let (result, lines) = run_lines(&args);
            assert!(
                result
                    .as_ref()
                    .is_err_and(|message| message.starts_with(start)),
                "{start}: {result:?}"
            );
            assert_eq!(lines, Vec::<String>::new(), "{start}");
        }
    }

    #[test]
    fn neither_the_output_nor_the_errors_contain_the_names_of_the_inputs() {
        let inputs = inputs();
        let folder = inputs.dir.path().display().to_string();
        let mut texts = Vec::new();
        for mode in ["songs", "vocal"] {
            let (result, lines) = run_lines(&[mode, &inputs.song, &inputs.other]);
            assert_eq!(result, Ok(()));
            assert!(!lines.is_empty());
            texts.extend(lines);
        }
        for (args, _) in failures(&inputs) {
            let (result, _) = run_lines(&args);
            assert!(result.is_err(), "{args:?}");
            texts.extend(result.err());
        }
        for text in texts {
            assert!(
                !text.contains("himitsu") && !text.contains(&folder),
                "{text}"
            );
        }
    }

    /// フォルダの中のファイルの名前と中身 (名前の順)。
    fn contents(folder: &Path) -> Vec<(OsString, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name(),
                    fs::read(entry.path()).unwrap_or_default(),
                )
            })
            .collect();
        files.sort();
        files
    }

    #[test]
    fn the_inputs_are_not_changed_and_no_file_is_created() {
        let inputs = inputs();
        let before = contents(inputs.dir.path());
        assert_eq!(before.len(), 5);

        for mode in ["songs", "vocal"] {
            let (result, lines) = run_lines(&[mode, &inputs.song, &inputs.other]);
            assert_eq!(result, Ok(()));
            assert!(value_of(&lines, "結果").is_some(), "{lines:?}");
        }

        assert_eq!(contents(inputs.dir.path()), before);
    }
}
