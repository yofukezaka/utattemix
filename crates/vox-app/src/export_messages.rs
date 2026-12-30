//! 書き出しの画面の文 (design doc `2026-12-22-phase3-export-help-design.md` の `### 文言`)。 下位のクレートは種類と値だけを
//! 返し、ユーザー向けの文はここで組み立てる。

use std::path::{Path, PathBuf};

use vox_core::{
    ExportFailure, ExportMatchRate, ExportRateSource, ExportRefusal, Seconds, TrackId,
    has_voxproj_suffix,
};

use crate::toolbar::format_position;

/// サンプルレートの kHz の表記。 小数の末尾の 0 は出さない。
pub fn khz_text(rate: u32) -> String {
    let fraction = format!(".{:03}", rate % 1000);
    let fraction = fraction.trim_end_matches('0').trim_end_matches('.');
    format!("{}{fraction} kHz", rate / 1000)
}

/// 曲の頭からの時刻の表記 (`m:ss.mmm`。 ミリ秒に四捨五入する)。 ツールバーの再生位置と同じ形。
pub fn time_text(at: Seconds) -> String {
    // マイクロ秒を 1 MHz のフレーム番号として渡す。 ミリ秒の小数のまま丸めると、ちょうど半分の時刻が浮動小数点の
    // 誤差で切り下がり、ツールバーより 1 ms 小さくなる
    format_position((at.0 * 1e6).round() as u64, 1_000_000)
}

/// `サンプルレート` の、音源に合わせる項目の文。
pub fn match_rate_label(matched: Option<ExportMatchRate>) -> String {
    let Some(matched) = matched else {
        return "最初のトラックの音源に合わせる".to_string();
    };
    let name = match matched.source {
        ExportRateSource::CoverVocal => "ボーカル音源に合わせる",
        ExportRateSource::FirstAudible => "最初のトラックの音源に合わせる",
    };
    format!("{name}（{}）", khz_text(matched.rate))
}

/// `範囲` の項目の文。 範囲がなければ名前だけにする。
pub fn range_label(name: &str, range: Option<(Seconds, Seconds)>) -> String {
    match range {
        Some((start, end)) => format!("{name}（{}〜{}）", time_text(start), time_text(end)),
        None => name.to_string(),
    }
}

/// 解析の途中のトラックの勧めの文。
pub fn analyzing_message(track_name: &str) -> String {
    format!(
        "「{track_name}」の解析がまだ終わっていません。 終わってから書き出すのをおすすめします。"
    )
}

/// 書き出せない理由の文。 音源が見つからないときはトラックごとに 1 つ返す。
pub fn refusal_messages(
    refusal: &ExportRefusal,
    name_of: impl Fn(TrackId) -> String,
) -> Vec<String> {
    let message = match refusal {
        ExportRefusal::AlreadyRunning => {
            "書き出しの途中です。 終わるまで、次の書き出しは始められません。"
        }
        ExportRefusal::NoAudibleTrack => {
            "音が出るトラックがないため、書き出せません。 音源を読み込むか、トラックのミュートを外してください。"
        }
        ExportRefusal::OnlyOriginalTracks => {
            "書き出せるトラックがありません。 オリジナルのトラックは、書き出す音源に入りません。 カラオケ音源か歌ってみたボーカルを読み込んでください。"
        }
        ExportRefusal::MissingSources(tracks) => {
            return tracks
                .iter()
                .map(|&id| {
                    format!(
                        "「{}」の音源が見つからないか、読み込めないため、書き出せません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください。 使わないトラックなら、ミュートしてください。",
                        name_of(id)
                    )
                })
                .collect();
        }
        ExportRefusal::TooManyTracks => {
            "音が出るトラックが多すぎるため、書き出せません。 使わないトラックをミュートして、256 本以下にしてください。"
        }
        ExportRefusal::EmptyRange => {
            "書き出す範囲の長さが 0 秒のため、書き出せません。 トラックの開始位置が曲の頭より前に行き過ぎていないか、読み込んだ音源が空でないか確かめてください。"
        }
        ExportRefusal::TooLarge => {
            "ファイルが WAV の上限の 4 GB を超えるため、書き出せません。 範囲を短くするか、サンプルレートかビット深度を下げてください。"
        }
    };
    vec![message.to_string()]
}

/// 書き出し先が使用中の音源のときの文。
pub fn source_in_use_message(dest: &Path) -> String {
    format!(
        "「{}」は、Utattemix で使っている音源です。 元の音源を守るため、上書きできません。 別の名前を付けてください。",
        dest.display()
    )
}

/// 書き出しの失敗の文。
pub fn export_failure_message(dest: &Path, failure: &ExportFailure) -> String {
    match failure {
        ExportFailure::MissingAnalysis { track_name } => format!(
            "「{track_name}」の解析のデータがないため、編集した音を作れません。 「解析」→「音符を解析し直す」でやり直してから、もう一度書き出してください。"
        ),
        ExportFailure::RenderFailed { track_name, at } => format!(
            "「{track_name}」の {} 付近の音を作れなかったため、書き出しを中止しました。 その付近の音符を選び、「編集」→「音符を解析値に戻す」を試してから、もう一度書き出してください。",
            time_text(*at)
        ),
        ExportFailure::SourceInUse => source_in_use_message(dest),
        ExportFailure::Write => format!(
            "「{}」に書き出せませんでした。 保存先に書き込めるか、ディスクの空き容量を確かめてください。",
            dest.display()
        ),
        ExportFailure::Replace => format!(
            "「{}」を置き換えられませんでした。 ほかのアプリで開いていれば閉じて、もう一度書き出してください。 元のファイルは変わっていません。",
            dest.display()
        ),
        ExportFailure::Other => {
            "書き出しの途中で問題が起きたため、中止しました。 ほかのアプリを閉じてから、もう一度書き出してください。"
                .to_string()
        }
    }
}

/// ④-1 の、書き出しが終わったときの文。 最後の句点は付けない。 `attenuation_tenths_db` は、下げた量
/// (0.1 dB 単位)。
pub fn export_result_summary(dest: &Path, attenuation_tenths_db: Option<u32>) -> String {
    let written = format!("「{}」に書き出しました", file_name_of(dest));
    match attenuation_tenths_db {
        Some(tenths) => format!(
            "{written}。 音が割れないように、全体の音量を {}.{} dB 下げました",
            tenths / 10,
            tenths % 10
        ),
        None => written,
    }
}

/// ステータス表示の、書き出しが終わったときの文。 `export_result_summary` に最後の句点を足したもの。
pub fn export_result_message(dest: &Path, attenuation_tenths_db: Option<u32>) -> String {
    format!("{}。", export_result_summary(dest, attenuation_tenths_db))
}

/// フォルダを開けないときの文。
pub fn open_folder_failed_message(folder: &Path) -> String {
    format!(
        "「{}」を開けませんでした。 フォルダが移動または削除されていないか確かめてください。",
        folder.display()
    )
}

/// 書き出し先がすでにあるときの、上書きの確認の文。
pub fn export_overwrite_question(dest: &Path) -> String {
    format!(
        "「{}」はすでにあります。 上書きしますか？",
        file_name_of(dest)
    )
}

/// 保存ダイアログに最初に入れるファイル名。 プロジェクトのフォルダ名から `.voxproj` を除いた名前に `.wav` を付ける。
/// 名前が残らないとき (一度も保存していないときを含む) は `無題.wav`。
pub fn default_export_name(project: Option<&Path>) -> String {
    let name = project.map_or_else(String::new, |project| {
        let name = file_name_of(project);
        if has_voxproj_suffix(project) {
            // 末尾の ASCII の文字列を除くので、文字の境界で切れる
            name[..name.len() - ".voxproj".len()].to_string()
        } else {
            name
        }
    });
    let name = if name.is_empty() { "無題" } else { &name };
    format!("{name}.wav")
}

/// (書き出し先, `.wav` を足したか)
pub fn with_wav_extension(picked: PathBuf) -> (PathBuf, bool) {
    // `extension` は名前が `.wav` だけのものを拡張子とみなさないので、名前の末尾で調べる
    let is_wav = picked.file_name().is_some_and(|name| {
        name.as_encoded_bytes()
            .to_ascii_lowercase()
            .ends_with(b".wav")
    });
    if is_wav {
        return (picked, false);
    }
    // `set_extension` は `v1.2` の `.2` を置き換えるので、後ろに足す
    let mut path = picked.into_os_string();
    path.push(".wav");
    (PathBuf::from(path), true)
}

/// パスの最後の名前。
fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn khz_text_drops_the_trailing_zeros_of_the_fraction() {
        let cases = [
            (8000, "8 kHz"),
            (11025, "11.025 kHz"),
            (44100, "44.1 kHz"),
            (48000, "48 kHz"),
            (176400, "176.4 kHz"),
            (192000, "192 kHz"),
        ];
        for (rate, expected) in cases {
            assert_eq!(khz_text(rate), expected, "{rate}");
        }
    }

    #[test]
    fn time_text_rounds_to_milliseconds_and_carries_into_the_minute() {
        let cases = [
            (0.0, "0:00.000"),
            (1.0, "0:01.000"),
            (59.9994, "0:59.999"),
            (59.9996, "1:00.000"),
            (61.5, "1:01.500"),
            (600.25, "10:00.250"),
        ];
        for (at, expected) in cases {
            assert_eq!(time_text(Seconds(at)), expected, "{at}");
        }
    }

    /// ツールバーはフレーム番号から整数で丸める。 秒の浮動小数点の誤差で 1 ms 小さくしない。
    #[test]
    fn time_text_of_a_half_millisecond_frame_matches_the_toolbar() {
        assert_eq!(time_text(Seconds(24024.0 / 48000.0)), "0:00.501");
    }

    #[test]
    fn match_rate_label_names_what_the_rate_follows() {
        let cover = ExportMatchRate {
            rate: 44100,
            source: ExportRateSource::CoverVocal,
        };
        let first = ExportMatchRate {
            rate: 32000,
            source: ExportRateSource::FirstAudible,
        };
        assert_eq!(
            match_rate_label(Some(cover)),
            "ボーカル音源に合わせる（44.1 kHz）"
        );
        assert_eq!(
            match_rate_label(Some(first)),
            "最初のトラックの音源に合わせる（32 kHz）"
        );
        assert_eq!(match_rate_label(None), "最初のトラックの音源に合わせる");
    }

    #[test]
    fn range_label_shows_the_two_ends_when_there_is_a_range() {
        assert_eq!(
            range_label("選択範囲", Some((Seconds(1.0), Seconds(61.5)))),
            "選択範囲（0:01.000〜1:01.500）"
        );
        assert_eq!(
            range_label("ループ範囲", Some((Seconds(0.0), Seconds(2.25)))),
            "ループ範囲（0:00.000〜0:02.250）"
        );
        assert_eq!(range_label("選択範囲", None), "選択範囲");
    }

    #[test]
    fn analyzing_message_names_the_track() {
        assert_eq!(
            analyzing_message("歌"),
            "「歌」の解析がまだ終わっていません。 終わってから書き出すのをおすすめします。"
        );
    }

    /// トラックの番号から、テストで使う名前を返す。
    fn name_of(id: TrackId) -> String {
        match id {
            TrackId(3) => "歌".to_string(),
            TrackId(7) => "ハモリ".to_string(),
            _ => "?".to_string(),
        }
    }

    #[test]
    fn refusal_messages_give_the_sentence_of_each_reason() {
        let cases = [
            (
                ExportRefusal::AlreadyRunning,
                "書き出しの途中です。 終わるまで、次の書き出しは始められません。",
            ),
            (
                ExportRefusal::NoAudibleTrack,
                "音が出るトラックがないため、書き出せません。 音源を読み込むか、トラックのミュートを外してください。",
            ),
            (
                ExportRefusal::TooManyTracks,
                "音が出るトラックが多すぎるため、書き出せません。 使わないトラックをミュートして、256 本以下にしてください。",
            ),
            (
                ExportRefusal::EmptyRange,
                "書き出す範囲の長さが 0 秒のため、書き出せません。 トラックの開始位置が曲の頭より前に行き過ぎていないか、読み込んだ音源が空でないか確かめてください。",
            ),
            (
                ExportRefusal::TooLarge,
                "ファイルが WAV の上限の 4 GB を超えるため、書き出せません。 範囲を短くするか、サンプルレートかビット深度を下げてください。",
            ),
        ];
        for (refusal, expected) in cases {
            assert_eq!(
                refusal_messages(&refusal, name_of),
                vec![expected.to_string()],
                "{refusal:?}"
            );
        }
    }

    #[test]
    fn refusal_messages_give_the_sentence_for_only_original_tracks() {
        assert_eq!(
            refusal_messages(&ExportRefusal::OnlyOriginalTracks, name_of),
            vec![
                "書き出せるトラックがありません。 オリジナルのトラックは、書き出す音源に入りません。 カラオケ音源か歌ってみたボーカルを読み込んでください。"
                    .to_string()
            ]
        );
    }

    #[test]
    fn refusal_messages_give_one_sentence_per_missing_track() {
        let refusal = ExportRefusal::MissingSources(vec![TrackId(3), TrackId(7)]);
        assert_eq!(
            refusal_messages(&refusal, name_of),
            vec![
                "「歌」の音源が見つからないか、読み込めないため、書き出せません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください。 使わないトラックなら、ミュートしてください。".to_string(),
                "「ハモリ」の音源が見つからないか、読み込めないため、書き出せません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください。 使わないトラックなら、ミュートしてください。".to_string(),
            ]
        );
    }

    #[test]
    fn source_in_use_message_names_the_destination() {
        assert_eq!(
            source_in_use_message(Path::new(r"C:\a\mix.wav")),
            "「C:\\a\\mix.wav」は、Utattemix で使っている音源です。 元の音源を守るため、上書きできません。 別の名前を付けてください。"
        );
    }

    #[test]
    fn export_failure_message_gives_the_sentence_of_each_failure() {
        let dest = Path::new(r"C:\a\mix.wav");
        let cases = [
            (
                ExportFailure::MissingAnalysis {
                    track_name: "歌".to_string(),
                },
                "「歌」の解析のデータがないため、編集した音を作れません。 「解析」→「音符を解析し直す」でやり直してから、もう一度書き出してください。",
            ),
            (
                ExportFailure::RenderFailed {
                    track_name: "歌".to_string(),
                    at: Seconds(61.5),
                },
                "「歌」の 1:01.500 付近の音を作れなかったため、書き出しを中止しました。 その付近の音符を選び、「編集」→「音符を解析値に戻す」を試してから、もう一度書き出してください。",
            ),
            (
                ExportFailure::SourceInUse,
                "「C:\\a\\mix.wav」は、Utattemix で使っている音源です。 元の音源を守るため、上書きできません。 別の名前を付けてください。",
            ),
            (
                ExportFailure::Write,
                "「C:\\a\\mix.wav」に書き出せませんでした。 保存先に書き込めるか、ディスクの空き容量を確かめてください。",
            ),
            (
                ExportFailure::Replace,
                "「C:\\a\\mix.wav」を置き換えられませんでした。 ほかのアプリで開いていれば閉じて、もう一度書き出してください。 元のファイルは変わっていません。",
            ),
            (
                ExportFailure::Other,
                "書き出しの途中で問題が起きたため、中止しました。 ほかのアプリを閉じてから、もう一度書き出してください。",
            ),
        ];
        for (failure, expected) in cases {
            assert_eq!(
                export_failure_message(dest, &failure),
                expected,
                "{failure:?}"
            );
        }
    }

    #[test]
    fn export_result_message_adds_the_attenuation_only_when_the_volume_was_lowered() {
        let dest = Path::new(r"C:\a\mix.wav");
        let cases = [
            (None, "「mix.wav」に書き出しました。"),
            (
                Some(1),
                "「mix.wav」に書き出しました。 音が割れないように、全体の音量を 0.1 dB 下げました。",
            ),
            (
                Some(12),
                "「mix.wav」に書き出しました。 音が割れないように、全体の音量を 1.2 dB 下げました。",
            ),
            (
                Some(100),
                "「mix.wav」に書き出しました。 音が割れないように、全体の音量を 10.0 dB 下げました。",
            ),
        ];
        for (tenths, expected) in cases {
            assert_eq!(export_result_message(dest, tenths), expected, "{tenths:?}");
        }
    }

    #[test]
    fn export_result_summary_has_no_final_period() {
        let dest = Path::new(r"C:\a\mix.wav");
        let cases = [
            (None, "「mix.wav」に書き出しました"),
            (
                Some(12),
                "「mix.wav」に書き出しました。 音が割れないように、全体の音量を 1.2 dB 下げました",
            ),
        ];
        for (tenths, expected) in cases {
            assert_eq!(export_result_summary(dest, tenths), expected, "{tenths:?}");
        }
    }

    #[test]
    fn open_folder_failed_message_names_the_folder() {
        assert_eq!(
            open_folder_failed_message(Path::new(r"C:\a\b")),
            "「C:\\a\\b」を開けませんでした。 フォルダが移動または削除されていないか確かめてください。"
        );
    }

    #[test]
    fn export_overwrite_question_names_the_file_only() {
        assert_eq!(
            export_overwrite_question(Path::new(r"C:\a\mix.wav")),
            "「mix.wav」はすでにあります。 上書きしますか？"
        );
    }

    #[test]
    fn default_export_name_follows_the_project_folder_name() {
        let cases = [
            (None, "無題.wav"),
            (Some(r"C:\a\曲.voxproj"), "曲.wav"),
            (Some(r"C:\a\曲.VOXPROJ"), "曲.wav"),
            (Some(r"C:\a\曲"), "曲.wav"),
            (Some(r"C:\a\v1.2.voxproj"), "v1.2.wav"),
            (Some(r"C:\a\.voxproj"), "無題.wav"),
        ];
        for (project, expected) in cases {
            assert_eq!(
                default_export_name(project.map(Path::new)),
                expected,
                "{project:?}"
            );
        }
    }

    #[test]
    fn with_wav_extension_appends_wav_unless_the_name_already_ends_with_it() {
        let cases = [
            (r"C:\a\mix", r"C:\a\mix.wav", true),
            (r"C:\a\mix.wav", r"C:\a\mix.wav", false),
            (r"C:\a\mix.WAV", r"C:\a\mix.WAV", false),
            (r"C:\a\mix.mp3", r"C:\a\mix.mp3.wav", true),
            (r"C:\a\v1.2", r"C:\a\v1.2.wav", true),
            (r"C:\a\.wav", r"C:\a\.wav", false),
            (r"C:\a\wav", r"C:\a\wav.wav", true),
        ];
        for (picked, expected, appended) in cases {
            assert_eq!(
                with_wav_extension(PathBuf::from(picked)),
                (PathBuf::from(expected), appended),
                "{picked}"
            );
        }
    }
}
