//! エラーの文。 下位のクレートは種類と値だけを返し、ユーザー向けの文はここで組み立てる。

use std::path::Path;

use vox_core::{
    AlignmentReport, AnalysisFailure, AutosaveStatus, BufferChoice, BufferOption, DeviceChoice,
    DeviceOption, LoadError, MissingKind, ModelDownloadFailure, NoteSide, Notice, OnsetStop,
    ProjectOpenFailure, RateChoice, RateFallback, RateOption, ReportOutcome, SaveError, Seconds,
    SeparationFailure, SeparationModel, TimingStop, TrackRole, format_saved_at,
};

/// 後ろの手で決めた音符が値の位置から遠ざかるため結合できないときの文。 J でステータス表示に出す。
pub const MERGE_REFUSED_MESSAGE: &str = "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます。";
/// `MERGE_REFUSED_MESSAGE` の、選べない結合の項目のホバーに出す形 (最後の句点がない)。
pub const MERGE_REFUSED_REASON: &str = "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます";

/// 開始位置と長さの変更が止まった理由の文 (design doc `2026-12-22-phase3-timing-edit-design.md` の
/// `### 理由の文の一覧`)。 左右と右端のドラッグのポインターの近くと、← / → のステータス表示に出す。
pub fn timing_stop_message(stop: TimingStop) -> &'static str {
    match stop {
        TimingStop::NextNotStretchable => {
            "後ろの音符が短すぎて伸び縮みできないため、これ以上動かせません。後ろの音符も一緒に選ぶと動かせます。"
        }
        TimingStop::PreviousNotStretchable => {
            "前の手で動かした音符が短すぎて伸び縮みできないため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。"
        }
        TimingStop::NextFixedByHand => {
            "後ろに手で動かした音符があるため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。"
        }
        TimingStop::NextAtMinimum => {
            "後ろの音符が短いため、これ以上動かせません。後ろの音符も一緒に選ぶと動かせます。"
        }
        TimingStop::PreviousAtMinimum => {
            "前の手で動かした音符が短いため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。"
        }
        TimingStop::GapToNextMove => {
            "後ろの音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。"
        }
        TimingStop::GapToNextRightEdge => {
            "後ろの音符との間が足りないため、これ以上動かせません。先に間の向こうの音符だけを選んで右へ動かすと動かせます。"
        }
        TimingStop::GapToPrevious => {
            "前の音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。"
        }
        TimingStop::HeadGap => {
            "曲の頭との間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。"
        }
        TimingStop::TailGap => {
            "曲の終わりとの間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。"
        }
        TimingStop::SelectedNotStretchable => {
            "選んだ音符が短すぎて伸び縮みできないため、長さを変えられません。つながった音符と結合すると変えられます。"
        }
        TimingStop::SelectedAtMinimum => {
            "選んだ音符が短いため、これ以上縮められません。終わりを早めるときは、音符を左へ動かしてください。"
        }
        TimingStop::DisplacedNoteMove(NoteSide::Before) => {
            "前の手で動かした音符が、動かした位置に置けていないため、動かせません。その音符も一緒に選ぶと動かせます。"
        }
        TimingStop::DisplacedNoteMove(NoteSide::After) => {
            "後ろの手で動かした音符が、動かした位置に置けていないため、動かせません。その音符も一緒に選ぶと動かせます。"
        }
        TimingStop::DisplacedNoteRightEdge(NoteSide::Before) => {
            "前の手で動かした音符が、動かした位置に置けていないため、長さを変えられません。先にその音符の「タイミングを元に戻す」を使うと変えられます。"
        }
        TimingStop::DisplacedNoteRightEdge(NoteSide::After) => {
            "後ろの手で動かした音符が、動かした位置に置けていないため、長さを変えられません。先にその音符の「タイミングを元に戻す」を使うと変えられます。"
        }
    }
}

/// 発音位置の線のドラッグが止まった理由の文 (design doc の `### 理由の文の一覧` の発音位置の表)。 ポインターの近くに出す。
pub fn onset_stop_message(stop: OnsetStop) -> &'static str {
    match stop {
        OnsetStop::PreviousNoteTooShort => {
            "前の音符がなくなるため、これ以上動かせません。1 つの音符にするときは、前の音符と結合してください。"
        }
        OnsetStop::NoteTooShort => {
            "音符がなくなるため、これ以上動かせません。音符を消すときは、無音にしてください。"
        }
        OnsetStop::PreviousNoteEnd => {
            "前の音符の終わりに届いたため、これ以上動かせません。離してからもう一度ドラッグすると、前の音符の終わりも一緒に動かせます。"
        }
        OnsetStop::SongStart => {
            "曲の頭に届いたため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。"
        }
        OnsetStop::MovesCorrectedPosition => {
            "この音符か近くの音符のタイミングを補正してあるため、これ以上動かせません。先にその音符を選び、「詳細」の「選択の補正を消す」を使うと動かせます。音の高さの補正も一緒に消えます。"
        }
        OnsetStop::MovesHeardPosition => {
            "この音符か近くの音符のタイミングを変えてあるため、これ以上動かせません。先にその音符の「タイミングを元に戻す」を使うと動かせます。"
        }
    }
}

/// トラックを選んでいないときの、インスペクターの文。
pub const NO_TRACK_SELECTED: &str = "トラックを選んでください";

/// 読み込みのエラーのユーザー向けの文。
///
/// `CacheWriteFailed` の `pcm_dir` は、vox-io が末尾に `\` を付けた絶対パスで渡す (ここでは `\` を足さない)。
pub fn load_error_message(err: &LoadError) -> String {
    match err {
        LoadError::NotFound { path } => format!(
            "「{}」が見つかりません。ファイルが移動または削除されていないか確かめてください。",
            path.display()
        ),
        LoadError::DecodeFailed { file_name } => format!(
            "「{file_name}」を読み込めませんでした。ファイルが壊れているか、対応していない形式です。WAV、FLAC、MP3、OGG Vorbis のファイルを選んでください。"
        ),
        LoadError::UnsupportedChannels {
            file_name,
            channels,
        } => format!(
            "「{file_name}」はチャンネル数が {channels} のため読み込めません。モノラルかステレオのファイルを選んでください。"
        ),
        LoadError::UnsupportedSampleRate {
            file_name,
            sample_rate,
        } => format!(
            "「{file_name}」はサンプルレートが {sample_rate} Hz のため読み込めません。8000 Hz 以上 384000 Hz 以下のファイルを選んでください。"
        ),
        LoadError::ReadFailed { path } => format!(
            "「{}」を読み取れませんでした。ほかのアプリがファイルを使っていないか、読み取りの権限があるかを確かめてください。",
            path.display()
        ),
        LoadError::CacheWriteFailed { file_name, pcm_dir } => format!(
            "「{file_name}」の一時データを書き込めませんでした。ディスクの空き容量と、フォルダ「{}」に書き込めるかを確かめてください。",
            pcm_dir.display()
        ),
    }
}

/// ステータス表示に出す知らせの文。 vox-core は種類と値だけを返し、文はここで組み立てる。
///
/// `SettingsNotSaved` と `CacheLimitNotSaved` の `dir` は、vox-core が末尾に `\` を付けた絶対パスで渡す (ここでは `\` を足さない)。
pub fn notice_message(notice: &Notice) -> String {
    match notice {
        Notice::SettingsUnreadable => {
            "オーディオ設定を読み込めなかったため、既定の設定を使います。".to_string()
        }
        Notice::SavedDeviceMissing { name } => format!(
            "保存されていた出力デバイス「{name}」が見つからないため、システムの既定のデバイスを使います。"
        ),
        Notice::RateFallback(RateFallback::NoCoverVocal { default }) => format!(
            "歌ってみたボーカルのトラックがないため、出力デバイスの既定のサンプルレート ({default} Hz) で再生しています。"
        ),
        Notice::RateFallback(RateFallback::Unsupported { requested, default }) => format!(
            "出力デバイスが {requested} Hz に対応していないため、出力デバイスの既定のサンプルレート ({default} Hz) で再生しています。"
        ),
        Notice::BufferFallback { requested } => format!(
            "出力デバイスがバッファサイズ {requested} に対応していないため、デバイスの既定値で再生しています。"
        ),
        Notice::SettingsNotSaved { dir } => format!(
            "オーディオ設定を保存できませんでした。フォルダ「{}」に書き込めるかを確かめてください。今回選んだ設定は、次回の起動時には使われません。",
            dir.display()
        ),
        Notice::CacheLimitNotSaved { dir } => format!(
            "キャッシュの上限を保存できませんでした。フォルダ「{}」に書き込めるかを確かめてください。今回の上限は、次回の起動時には使われません。",
            dir.display()
        ),
        Notice::SeparationModelNotSaved => {
            "ボーカル分離のモデルの選択を保存できませんでした。 アプリを閉じるまでは、選んだモデルを使います。"
                .to_string()
        }
    }
}

/// 分離のモデルのラジオボタンの説明。 GPU の専用メモリの下限は GB (10⁹ バイト) で、割り切れなければ小数 1 桁に切り上げる。
pub fn separation_model_hint(model: &SeparationModel) -> String {
    const GIGABYTE: u64 = 1_000_000_000;
    if model.runs_on_cpu {
        return "GPU がない PC でも使えます".to_string();
    }
    let bytes = model.min_gpu_bytes;
    let gigabytes = if bytes.is_multiple_of(GIGABYTE) {
        (bytes / GIGABYTE).to_string()
    } else {
        let tenths = bytes.div_ceil(GIGABYTE / 10);
        format!("{}.{}", tenths / 10, tenths % 10)
    };
    format!("専用メモリが {gigabytes} GB 以上の GPU が要ります")
}

/// 分離のモデル `name` に使える GPU がないため選べない理由。
pub fn separation_model_no_gpu_reason(name: &str) -> String {
    format!("この PC には、{name}に使える GPU がありません")
}

/// 使う直前の検証に落ちた分離のモデル `name` を消したときの、「エラー」ウィンドウの文。
pub fn separation_model_broken_message(name: &str) -> String {
    format!(
        "「{name}」が壊れていたため、削除しました。 「設定」→「ボーカル分離のモデル…」でダウンロードし直してください。"
    )
}

/// 分離のモデル `name` を消せないときの、「エラー」ウィンドウの文。
pub fn separation_model_remove_failed_message(name: &str) -> String {
    format!(
        "「{name}」を削除できませんでした。 ほかに開いている Utattemix があれば閉じて、もう一度削除してください。"
    )
}

/// 名前 `track_name` のオリジナル音源の分離が失敗したときの、「エラー」ウィンドウの文。
pub fn separation_failed_message(track_name: &str, failure: SeparationFailure) -> String {
    let cannot = format!("「{track_name}」のボーカルを分離できませんでした。");
    match failure {
        SeparationFailure::ProgramMissing => "ボーカルを分離できませんでした。 分離に使うファイルが見つかりません。 配布ページの ZIP を展開し直して、中のファイルをすべて同じフォルダに置いてください。".to_string(),
        SeparationFailure::SourceUnreadable => format!(
            "{cannot} 音源のデータを読み込めません。 音源のファイルが元の場所にあるかを確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。"
        ),
        SeparationFailure::TooLong => format!("{cannot} 音源が長すぎます。"),
        SeparationFailure::WriteFailed => format!(
            "{cannot} 作業用のファイルを書き込めません。 ディスクの空き容量を確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。"
        ),
        SeparationFailure::GpuOnlyModel => format!(
            "本家版で{cannot} GPU のメモリが足りないか、GPU が対応していない可能性があります。 「設定」→「ボーカル分離のモデル…」で蒸留版を選んでから、「解析」→「ボーカルを分離し直す」でやり直してください。"
        ),
        SeparationFailure::Other => format!(
            "「{track_name}」のボーカルの分離に失敗しました。 メモリが足りないか、内部でエラーが起きました。 ほかのアプリを閉じてから、「解析」→「ボーカルを分離し直す」でやり直してください。"
        ),
    }
}

/// 分離のモデル `name` のダウンロードが失敗したときの、「エラー」ウィンドウの文。
pub fn model_download_failure_message(name: &str, failure: ModelDownloadFailure) -> String {
    let cannot = format!("「{name}」をダウンロードできませんでした。");
    match failure {
        ModelDownloadFailure::Connection => format!(
            "{cannot} インターネットにつながっているか確かめてから、もう一度ダウンロードしてください。"
        ),
        ModelDownloadFailure::NotFound => format!(
            "{cannot} ダウンロード元にファイルが見つかりません。 公開が終わったか、場所が変わった可能性があります。"
        ),
        ModelDownloadFailure::BadResponse => format!(
            "{cannot} ダウンロード元から正しい応答がありませんでした。 時間をおいて、もう一度ダウンロードしてください。"
        ),
        ModelDownloadFailure::Write => format!(
            "「{name}」を保存できませんでした。 ディスクの空き容量を確かめてから、もう一度ダウンロードしてください。"
        ),
        ModelDownloadFailure::Corrupted => {
            format!("ダウンロードした「{name}」が壊れています。 もう一度ダウンロードしてください。")
        }
    }
}

/// 出力デバイスを使えないときの、「エラー」ウィンドウの文。
pub fn output_unusable_message(name: &str) -> String {
    format!(
        "出力デバイス「{name}」を使えません。デバイスの接続を確かめるか、オーディオ設定で別のデバイスを選んでください。"
    )
}

/// 出力デバイスが 1 つもないときの、「エラー」ウィンドウの文 (デバイスの名前がないため、別の文にする)。
pub fn no_output_device_message() -> String {
    "出力デバイスが見つかりません。デバイスの接続を確かめてください。".to_string()
}

/// 「出力デバイス」の選択肢の文言。
pub fn device_option_label(option: &DeviceOption) -> String {
    match (&option.choice, option.available) {
        (DeviceChoice::SystemDefault, _) => "システムの既定のデバイス".to_string(),
        (DeviceChoice::Named(name), true) => name.clone(),
        (DeviceChoice::Named(name), false) => format!("{name} (見つかりません)"),
    }
}

/// 「サンプルレート」の選択肢の文言。
pub fn rate_option_label(option: &RateOption) -> String {
    match (option.choice, option.supported) {
        (RateChoice::MatchCoverVocal, _) => "ボーカル音源に合わせる".to_string(),
        (RateChoice::Fixed(rate), true) => format!("{rate} Hz"),
        (RateChoice::Fixed(rate), false) => format!("{rate} Hz (対応していません)"),
    }
}

/// 「バッファサイズ」の選択肢の文言。
pub fn buffer_option_label(option: &BufferOption) -> String {
    match (option.choice, option.supported) {
        (BufferChoice::DeviceDefault, _) => "デバイスの既定値".to_string(),
        (BufferChoice::Fixed(size), true) => format!("{size}"),
        (BufferChoice::Fixed(size), false) => format!("{size} (対応していません)"),
    }
}

/// 未保存の変更の確認のダイアログの文。
pub const UNSAVED_CHANGES_QUESTION: &str = "変更を保存しますか?";

/// 切り替えの確認のダイアログの文。 `name` は開き終えたプロジェクトの名前 (ステータス表示の行と同じもの)。
pub fn switch_question(name: &str) -> String {
    format!("「{name}」に切り替える前に、今のプロジェクトの変更を保存しますか?")
}

/// 確認のダイアログの、元に戻せないボタンのホバーの文: 未保存の変更の確認の「保存しない」。
pub const DISCARD_UNSAVED_HINT: &str = "保存していない変更は消えて、元に戻せません";

/// 同じく、復旧の提案の「破棄する」。
pub const DISCARD_RECOVERY_HINT: &str = "自動保存した作業は消えて、元に戻せません";

/// 同じく、プロジェクトの保存先の「上書きする」。
pub const OVERWRITE_PROJECT_HINT: &str = "前のプロジェクトは消えて、元に戻せません";

/// 同じく、書き出し先の「上書きする」。
pub const OVERWRITE_EXPORT_HINT: &str = "前のファイルは消えて、元に戻せません";

/// 画面が出る前の起動の失敗のメッセージの文。 `log_file` は今回のログのファイルで、作れていないときは `None`
/// (ログを案内する最後の段落を出さない)。
pub fn startup_failure_message(log_file: Option<&Path>) -> String {
    let mut text = "Utattemix を起動できませんでした。\n\nパソコンを再起動して、もう一度開いてください。 直らないときは、Windows Update で Windows を新しくしてください。".to_string();
    if let Some(path) = log_file {
        text.push_str(&format!(
            "\n\nくわしい人に見てもらうときは、次の動作の記録 (ログ) が手がかりになります。\n{}",
            path.display()
        ));
    }
    text
}

/// 編集履歴を読み込めなかったため、編集履歴なしで開いたときの、ステータス表示の文。
pub const HISTORY_LOST_NOTICE: &str = "編集履歴を読み込めなかったため、編集履歴なしで開きました。";

/// 別のプロジェクトがある保存先への、上書きの確認のダイアログの文。
pub fn overwrite_question(path: &Path) -> String {
    format!(
        "「{}」には別のプロジェクトがあります。上書きしますか?",
        path.display()
    )
}

/// 最近使ったプロジェクトの一覧から開こうとしたフォルダが見つからないときの、確認のダイアログの文。
pub fn missing_recent_project_question(path: &Path) -> String {
    format!(
        "「{}」が見つかりません。 移動したか、外付けのドライブを外していないか確かめてください。 一覧から消しますか？",
        path.display()
    )
}

/// 手で直した値の上書きの確認の題。
pub const MANUAL_OVERWRITE_QUESTION: &str = "手で直した音符も補正しますか？";

/// 手で直した値の上書きの確認の説明。
pub const MANUAL_OVERWRITE_EXPLANATION: &str = "手で直した音の高さ・カーブ・揺れ・ふらつき・開始位置・長さを消して、自動で補正し直します。無音、発音位置の修正、分割と結合はそのまま残ります。「元に戻す」で戻せます。";

/// 手で直した値の上書きの確認の、`すべての音符` の対象の文。 `count` は手で直した音符の数。
pub fn manual_overwrite_all_label(count: usize) -> String {
    format!("すべての音符（手で直した音符 {count} 個）")
}

/// 手で直した値の上書きの確認の、`選んだ音符` の対象の文。 `count` は手で直した音符の数。
pub fn manual_overwrite_selected_label(count: usize) -> String {
    format!("選んだ音符（手で直した音符 {count} 個）")
}

/// 保存の失敗の、「エラー」ウィンドウの文。 `path` はプロジェクトのフォルダのパス。
pub fn save_error_message(path: &Path, error: &SaveError) -> String {
    match error {
        SaveError::NotAProjectFolder => format!(
            "「{}」はプロジェクトではないフォルダのため、保存できません。別の名前を選んでください。",
            path.display()
        ),
        SaveError::WriteFailed => format!(
            "プロジェクトを「{}」に保存できませんでした。保存先に書き込めるか、ディスクの空き容量を確かめてください。前回保存した内容は変わっていません。",
            path.display()
        ),
    }
}

/// プロジェクトを開けなかったときの、「エラー」ウィンドウの文。 `path` はプロジェクトのフォルダのパス。
pub fn open_failure_message(path: &Path, failure: &ProjectOpenFailure) -> String {
    match failure {
        ProjectOpenFailure::NotProjectFolderName => format!(
            "「{}」はプロジェクトとして開けません。プロジェクトのフォルダは名前が .voxproj で終わります。プロジェクトのフォルダを選んでください。",
            path.display()
        ),
        ProjectOpenFailure::CannotOpen => format!(
            "「{}」はプロジェクトとして開けません。project.json が見つからないか、壊れています。",
            path.display()
        ),
        ProjectOpenFailure::NewerVersion => format!(
            "「{}」は新しいバージョンの Utattemix で保存されたため開けません。Utattemix を更新してください。",
            path.display()
        ),
        ProjectOpenFailure::FolderNotFound => format!(
            "「{}」が見つかりません。 移動または削除されていないか確かめてください。",
            path.display()
        ),
        // 復旧するセッションの `project.json` を読めない: f006 の「開けない」の文は出さず、この文だけを出す
        ProjectOpenFailure::RecoveryBroken => {
            "自動保存した作業を復旧できませんでした。自動保存のデータが壊れています。".to_string()
        }
    }
}

/// 保存は成功したが、中に置く音源のファイルをプロジェクトに入れられなかったときの、「エラー」ウィンドウの文。 音源ごとに
/// 1 つ出す。 `track_name` はその音源を使うトラックの名前。
pub fn source_not_saved_message(track_name: &str) -> String {
    format!(
        "「{track_name}」の音声をプロジェクトに入れられませんでした。 音声のファイルが見つからないか、読み込めないか、内容が変わっています。 ほかの内容は保存しました。"
    )
}

/// 再リンクで、選んだファイルの内容が元の音源と違うときの、「エラー」ウィンドウの文。
pub fn relink_hash_mismatch_message() -> String {
    "選んだファイルは元の音源と内容が異なるため、再リンクできません。元の音源と同じファイルを選んでください。"
        .to_string()
}

/// 再リンクで、選んだファイル `path` を読めないときの、「エラー」ウィンドウの文。
pub fn relink_unreadable_message(path: &Path) -> String {
    format!(
        "「{}」を読み込めなかったため、再リンクできません。ファイルを読み取れるかを確かめてください。",
        path.display()
    )
}

/// 解析のジョブが失敗したときの、「エラー」ウィンドウの文。 `role` と `track_name` はジョブを始めた時点のトラックの役割と
/// 名前で、文は原因 `failure` と、案内するメニューの名前を役割で選ぶ。
pub fn analysis_failed_message(
    role: TrackRole,
    track_name: &str,
    failure: AnalysisFailure,
) -> String {
    let menu = if role == TrackRole::OriginalVocal {
        "お手本の音符を解析し直す"
    } else {
        "音符を解析し直す"
    };
    match failure {
        AnalysisFailure::SourceUnreadable => format!(
            "「{track_name}」の音符を解析できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「{menu}」でやり直してください。"
        ),
        // やり直しても同じ結果になるため、やり直しを案内しない
        AnalysisFailure::UnsupportedSampleRate { sample_rate } => format!(
            "「{track_name}」の音符を解析できませんでした。この音源のサンプルレート（{sample_rate} Hz）には対応していません。"
        ),
        AnalysisFailure::Internal => format!(
            "「{track_name}」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「{menu}」でやり直してください。"
        ),
    }
}

/// 判定のジョブが失敗したときの、「エラー」ウィンドウの文。 `track_name` はジョブを始めた時点のカラオケのトラックの名前で、
/// 文は原因 `failure` で選ぶ。
pub fn karaoke_analysis_failed_message(track_name: &str, failure: AnalysisFailure) -> String {
    match failure {
        AnalysisFailure::SourceUnreadable => format!(
            "「{track_name}」のテンポとキーを判定できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「テンポとキーを解析し直す」でやり直してください。"
        ),
        // やり直しても同じ結果になるため、やり直しを案内しない
        AnalysisFailure::UnsupportedSampleRate { sample_rate } => format!(
            "「{track_name}」のテンポとキーを判定できませんでした。この音源のサンプルレート（{sample_rate} Hz）には対応していません。"
        ),
        AnalysisFailure::Internal => format!(
            "「{track_name}」のテンポとキーの判定に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「テンポとキーを解析し直す」でやり直してください。"
        ),
    }
}

/// 歌い出しを動かした量の表示 (`120 ms 前`・`90 ms 後ろ`)。 `shift` は元の位置からの差 (後ろへ動かす向きが正) で、
/// ミリ秒の整数に四捨五入する。
pub fn shift_text(shift: Seconds) -> String {
    let millis = (shift.0.abs() * 1000.0).round();
    let direction = if shift.0 < 0.0 { "前" } else { "後ろ" };
    format!("{millis} ms {direction}")
}

/// 歌い出しを `shift` だけ動かしたことの文。 ステータス表示の結果の行 (`alignment_report_text`) だけが使う。
fn alignment_moved_text(shift: Seconds) -> String {
    format!("歌い出しを {}へ動かしました", shift_text(shift))
}

/// ステータス表示の、歌い出しの探索の結果の行。
pub fn alignment_report_text(report: &AlignmentReport) -> String {
    let name = &report.track_name;
    match report.outcome {
        ReportOutcome::Moved { shift } => {
            format!("「{name}」の{}", alignment_moved_text(shift))
        }
        ReportOutcome::InPlace => format!("「{name}」の歌い出しの位置は合っています"),
        ReportOutcome::NotFound => format!(
            "「{name}」の歌い出しを自動で合わせられませんでした。ボーカルを大まかな位置へ動かしてから、もう一度試してください"
        ),
        ReportOutcome::KeptManual => {
            format!("「{name}」は、位置を手で決めているため、自動では動かしていません")
        }
        ReportOutcome::Failed => format!("「{name}」の歌い出しの位置を探せませんでした"),
    }
}

/// 探索のジョブが失敗したときの、「エラー」ウィンドウの文 (ユーザーが始めた探索だけ)。 `track_name` はジョブを始めた
/// 時点のボーカルのトラックの名前で、文は原因 `failure` で選ぶ。 音源とサンプルレートは、カラオケのものである。
pub fn vocal_alignment_failed_message(track_name: &str, failure: AnalysisFailure) -> String {
    match failure {
        AnalysisFailure::SourceUnreadable => format!(
            "「{track_name}」の歌い出しの位置を探せませんでした。カラオケ音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「歌い出しの位置を解析し直す」でやり直してください。"
        ),
        // やり直しても同じ結果になるため、やり直しを案内しない
        AnalysisFailure::UnsupportedSampleRate { sample_rate } => format!(
            "「{track_name}」の歌い出しの位置を探せませんでした。カラオケ音源のサンプルレート（{sample_rate} Hz）には対応していません。"
        ),
        AnalysisFailure::Internal => format!(
            "「{track_name}」の歌い出しの位置の探索に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「歌い出しの位置を解析し直す」でやり直してください。"
        ),
    }
}

/// 参照切れのソースを使うトラックのレーンに出す文。
pub fn missing_lane_text(missing: &MissingKind) -> String {
    match missing {
        MissingKind::NotFound { path } => format!("音源が見つかりません: {}", path.display()),
        MissingKind::HashMismatch { path } => {
            format!("音源の内容が保存時と異なります: {}", path.display())
        }
        MissingKind::Unreadable { path } => format!("音源を読み込めません: {}", path.display()),
    }
}

/// ステータス表示に出す、自動保存の失敗の文。 失敗していなければ `None`。 `dir` は自動保存のフォルダ。
pub fn autosave_status_message(status: &AutosaveStatus) -> Option<String> {
    match status {
        AutosaveStatus::Ok => None,
        AutosaveStatus::WriteFailed { dir } => Some(format!(
            "自動保存に失敗しました。ディスクの空き容量と、フォルダ「{}」に書き込めるかを確かめてください。編集は続けられます。",
            dir.display()
        )),
        AutosaveStatus::PrepareFailed { dir } => Some(format!(
            "自動保存の準備ができませんでした。フォルダ「{}」に書き込めるかを確かめてください。編集は続けられますが、異常終了したときに作業を復旧できません。",
            dir.display()
        )),
    }
}

/// 復旧の提案のダイアログの 1 行目。
pub const RECOVERY_QUESTION: &str =
    "前回、Utattemix が正常に終了しなかったため、自動保存した作業が残っています。復旧しますか?";

/// 復旧の提案のダイアログの 2 行目。 `saved_at` (Unix 秒) を、時差 `offset_seconds` のローカル時刻にする。
pub fn recovery_saved_at_line(saved_at: i64, offset_seconds: i32) -> String {
    format!(
        "自動保存した日時: {}",
        format_saved_at(saved_at, offset_seconds)
    )
}

/// 復旧の提案のダイアログの 3 行目。 `project_path` は元のプロジェクト (一度も保存していなければ `None`)。
pub fn recovery_project_line(project_path: Option<&Path>) -> String {
    match project_path {
        Some(path) => format!("元のプロジェクト: {}", path.display()),
        None => "元のプロジェクト: 無題".to_string(),
    }
}

/// ステータス表示の、プロジェクトの名前の行。 `name` は保存したプロジェクトのフォルダ名 (一度も保存していなければ `無題`)。
pub fn project_line(name: &str, dirty: bool) -> String {
    if dirty {
        format!("プロジェクト: {name} (未保存の変更あり)")
    } else {
        format!("プロジェクト: {name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use vox_core::{SEPARATION_MODELS, TrackId};

    const FILE_NAME: &str = "a.wav";
    const PATH: &str = r"C:\t\a.wav";
    const PCM_DIR: &str = r"C:\c\pcm\";

    fn message_for(err: LoadError) -> String {
        load_error_message(&err)
    }

    #[test]
    fn o8_each_onset_stop_has_the_sentence_of_the_design_doc() {
        for (stop, expected) in [
            (
                OnsetStop::PreviousNoteTooShort,
                "前の音符がなくなるため、これ以上動かせません。1 つの音符にするときは、前の音符と結合してください。",
            ),
            (
                OnsetStop::NoteTooShort,
                "音符がなくなるため、これ以上動かせません。音符を消すときは、無音にしてください。",
            ),
            (
                OnsetStop::PreviousNoteEnd,
                "前の音符の終わりに届いたため、これ以上動かせません。離してからもう一度ドラッグすると、前の音符の終わりも一緒に動かせます。",
            ),
            (
                OnsetStop::SongStart,
                "曲の頭に届いたため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。",
            ),
            (
                OnsetStop::MovesCorrectedPosition,
                "この音符か近くの音符のタイミングを補正してあるため、これ以上動かせません。先にその音符を選び、「詳細」の「選択の補正を消す」を使うと動かせます。音の高さの補正も一緒に消えます。",
            ),
            (
                OnsetStop::MovesHeardPosition,
                "この音符か近くの音符のタイミングを変えてあるため、これ以上動かせません。先にその音符の「タイミングを元に戻す」を使うと動かせます。",
            ),
        ] {
            assert_eq!(onset_stop_message(stop), expected, "{stop:?}");
        }
    }

    #[test]
    fn d12_each_timing_stop_has_the_sentence_of_the_design_doc() {
        use NoteSide::{After, Before};
        for (stop, expected) in [
            (
                TimingStop::NextNotStretchable,
                "後ろの音符が短すぎて伸び縮みできないため、これ以上動かせません。後ろの音符も一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::PreviousNotStretchable,
                "前の手で動かした音符が短すぎて伸び縮みできないため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::NextFixedByHand,
                "後ろに手で動かした音符があるため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::NextAtMinimum,
                "後ろの音符が短いため、これ以上動かせません。後ろの音符も一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::PreviousAtMinimum,
                "前の手で動かした音符が短いため、これ以上動かせません。その音符までを一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::GapToNextMove,
                "後ろの音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::GapToNextRightEdge,
                "後ろの音符との間が足りないため、これ以上動かせません。先に間の向こうの音符だけを選んで右へ動かすと動かせます。",
            ),
            (
                TimingStop::GapToPrevious,
                "前の音符との間が足りないため、これ以上動かせません。その間の向こうの音符までを一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::HeadGap,
                "曲の頭との間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。",
            ),
            (
                TimingStop::TailGap,
                "曲の終わりとの間が足りないため、これ以上動かせません。トラック全体をずらすときは、「詳細」の「開始位置」を変えてください。",
            ),
            (
                TimingStop::SelectedNotStretchable,
                "選んだ音符が短すぎて伸び縮みできないため、長さを変えられません。つながった音符と結合すると変えられます。",
            ),
            (
                TimingStop::SelectedAtMinimum,
                "選んだ音符が短いため、これ以上縮められません。終わりを早めるときは、音符を左へ動かしてください。",
            ),
            (
                TimingStop::DisplacedNoteMove(Before),
                "前の手で動かした音符が、動かした位置に置けていないため、動かせません。その音符も一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::DisplacedNoteRightEdge(Before),
                "前の手で動かした音符が、動かした位置に置けていないため、長さを変えられません。先にその音符の「タイミングを元に戻す」を使うと変えられます。",
            ),
            (
                TimingStop::DisplacedNoteMove(After),
                "後ろの手で動かした音符が、動かした位置に置けていないため、動かせません。その音符も一緒に選ぶと動かせます。",
            ),
            (
                TimingStop::DisplacedNoteRightEdge(After),
                "後ろの手で動かした音符が、動かした位置に置けていないため、長さを変えられません。先にその音符の「タイミングを元に戻す」を使うと変えられます。",
            ),
        ] {
            assert_eq!(timing_stop_message(stop), expected, "{stop:?}");
        }
    }

    #[test]
    fn r15_the_alignment_report_rows_name_the_track_and_the_outcome() {
        let text = |outcome| {
            alignment_report_text(&AlignmentReport {
                track: TrackId(1),
                track_name: "v".to_string(),
                outcome,
            })
        };
        let moved = |shift| {
            text(ReportOutcome::Moved {
                shift: Seconds(shift),
            })
        };
        assert_eq!(moved(-0.12), "「v」の歌い出しを 120 ms 前へ動かしました");
        assert_eq!(moved(0.09), "「v」の歌い出しを 90 ms 後ろへ動かしました");
        // ミリ秒の整数に四捨五入する
        assert_eq!(moved(-0.0304), "「v」の歌い出しを 30 ms 前へ動かしました");
        assert_eq!(moved(0.1205), "「v」の歌い出しを 121 ms 後ろへ動かしました");
        assert_eq!(
            text(ReportOutcome::InPlace),
            "「v」の歌い出しの位置は合っています"
        );
        assert_eq!(
            text(ReportOutcome::NotFound),
            "「v」の歌い出しを自動で合わせられませんでした。ボーカルを大まかな位置へ動かしてから、もう一度試してください"
        );
        assert_eq!(
            text(ReportOutcome::KeptManual),
            "「v」は、位置を手で決めているため、自動では動かしていません"
        );
        assert_eq!(
            text(ReportOutcome::Failed),
            "「v」の歌い出しの位置を探せませんでした"
        );
    }

    #[test]
    fn r17_the_alignment_failure_sentences_name_the_vocal_and_the_cause() {
        for (failure, expected) in [
            (
                AnalysisFailure::SourceUnreadable,
                "「v」の歌い出しの位置を探せませんでした。カラオケ音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「歌い出しの位置を解析し直す」でやり直してください。",
            ),
            (
                AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 },
                "「v」の歌い出しの位置を探せませんでした。カラオケ音源のサンプルレート（7999 Hz）には対応していません。",
            ),
            (
                AnalysisFailure::Internal,
                "「v」の歌い出しの位置の探索に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「歌い出しの位置を解析し直す」でやり直してください。",
            ),
        ] {
            assert_eq!(vocal_alignment_failed_message("v", failure), expected);
        }
    }

    #[test]
    fn j5_the_analysis_failed_sentence_names_the_track_and_the_retry_menu() {
        assert_eq!(
            analysis_failed_message(TrackRole::CoverVocal, "vocal", AnalysisFailure::Internal),
            "「vocal」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「音符を解析し直す」でやり直してください。"
        );
    }

    #[test]
    fn af3_each_cause_has_its_sentence() {
        assert_eq!(
            analysis_failed_message(
                TrackRole::CoverVocal,
                "vocal",
                AnalysisFailure::SourceUnreadable
            ),
            "「vocal」の音符を解析できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「音符を解析し直す」でやり直してください。"
        );
        assert_eq!(
            analysis_failed_message(TrackRole::CoverVocal, "vocal", AnalysisFailure::Internal),
            "「vocal」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「音符を解析し直す」でやり直してください。"
        );
        // サンプルレートの値は桁区切りなしの 10 進。 範囲の外の両側の値で確かめる
        let below = analysis_failed_message(
            TrackRole::CoverVocal,
            "vocal",
            AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 },
        );
        assert_eq!(
            below,
            "「vocal」の音符を解析できませんでした。この音源のサンプルレート（7999 Hz）には対応していません。"
        );
        let above = analysis_failed_message(
            TrackRole::CoverVocal,
            "vocal",
            AnalysisFailure::UnsupportedSampleRate {
                sample_rate: 384001,
            },
        );
        assert_eq!(
            above,
            "「vocal」の音符を解析できませんでした。この音源のサンプルレート（384001 Hz）には対応していません。"
        );
        // やり直しても同じ結果になる原因では、やり直しを案内しない
        assert!(!below.contains("解析し直す"));
        assert!(!above.contains("解析し直す"));
    }

    #[test]
    fn the_analysis_failure_sentences_are_chosen_by_the_role_and_the_cause() {
        let rate = AnalysisFailure::UnsupportedSampleRate { sample_rate: 7999 };
        for (role, failure, expected) in [
            (
                TrackRole::CoverVocal,
                AnalysisFailure::SourceUnreadable,
                "「v」の音符を解析できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「音符を解析し直す」でやり直してください。",
            ),
            (
                TrackRole::CoverVocal,
                rate,
                "「v」の音符を解析できませんでした。この音源のサンプルレート（7999 Hz）には対応していません。",
            ),
            (
                TrackRole::CoverVocal,
                AnalysisFailure::Internal,
                "「v」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「音符を解析し直す」でやり直してください。",
            ),
            (
                TrackRole::OriginalVocal,
                AnalysisFailure::SourceUnreadable,
                "「v」の音符を解析できませんでした。音源のデータを読み込めません。音源のファイルが元の場所にあるかを確かめてから、「解析」→「お手本の音符を解析し直す」でやり直してください。",
            ),
            (
                TrackRole::OriginalVocal,
                rate,
                "「v」の音符を解析できませんでした。この音源のサンプルレート（7999 Hz）には対応していません。",
            ),
            (
                TrackRole::OriginalVocal,
                AnalysisFailure::Internal,
                "「v」の音符の解析に失敗しました。メモリが足りないか、内部でエラーが起きました。ほかのアプリを閉じてから、「解析」→「お手本の音符を解析し直す」でやり直してください。",
            ),
        ] {
            assert_eq!(
                analysis_failed_message(role, "v", failure),
                expected,
                "{role:?} {failure:?}"
            );
        }
    }

    #[test]
    fn a12_recovery_broken_is_the_corrupt_autosave_sentence_only() {
        // 復旧するセッションの `project.json` を読めないときは、f006 の「開けない」の文を出さず、この文だけを出す
        assert_eq!(
            open_failure_message(
                Path::new(r"C:\L\Utattemix\autosave\1000-42"),
                &ProjectOpenFailure::RecoveryBroken
            ),
            "自動保存した作業を復旧できませんでした。自動保存のデータが壊れています。"
        );
    }

    #[test]
    fn a_missing_project_folder_is_reported_as_not_found() {
        assert_eq!(
            open_failure_message(
                Path::new(r"C:\a\b.voxproj"),
                &ProjectOpenFailure::FolderNotFound
            ),
            "「C:\\a\\b.voxproj」が見つかりません。 移動または削除されていないか確かめてください。"
        );
    }

    #[test]
    fn a_missing_recent_project_asks_whether_to_remove_it_from_the_list() {
        assert_eq!(
            missing_recent_project_question(Path::new(r"C:\a\b.voxproj")),
            "「C:\\a\\b.voxproj」が見つかりません。 移動したか、外付けのドライブを外していないか確かめてください。 一覧から消しますか？"
        );
    }

    // ---- 自動保存の文 (feature doc f007: `### エラーの文`、A11、A14、A25) ----

    #[test]
    fn a11_a_write_failure_names_the_autosave_folder() {
        assert_eq!(
            autosave_status_message(&AutosaveStatus::WriteFailed {
                dir: PathBuf::from(r"C:\t\autosave")
            }),
            Some("自動保存に失敗しました。ディスクの空き容量と、フォルダ「C:\\t\\autosave」に書き込めるかを確かめてください。編集は続けられます。".to_string())
        );
    }

    #[test]
    fn a14_a_prepare_failure_names_the_autosave_folder() {
        assert_eq!(
            autosave_status_message(&AutosaveStatus::PrepareFailed {
                dir: PathBuf::from(r"C:\t\autosave")
            }),
            Some("自動保存の準備ができませんでした。フォルダ「C:\\t\\autosave」に書き込めるかを確かめてください。編集は続けられますが、異常終了したときに作業を復旧できません。".to_string())
        );
    }

    #[test]
    fn a11_a_healthy_autosave_has_no_sentence() {
        assert_eq!(autosave_status_message(&AutosaveStatus::Ok), None);
    }

    #[test]
    fn a25_the_proposal_lines_use_the_given_offset_and_the_project_path() {
        assert_eq!(
            RECOVERY_QUESTION,
            "前回、Utattemix が正常に終了しなかったため、自動保存した作業が残っています。復旧しますか?"
        );
        assert_eq!(
            recovery_saved_at_line(1_767_225_600, 32400),
            "自動保存した日時: 2026-01-01 09:00:00"
        );
        assert_eq!(
            recovery_saved_at_line(1_767_225_600, 0),
            "自動保存した日時: 2026-01-01 00:00:00"
        );
        assert_eq!(
            recovery_project_line(Some(Path::new(r"C:\t\song.voxproj"))),
            "元のプロジェクト: C:\\t\\song.voxproj"
        );
        assert_eq!(recovery_project_line(None), "元のプロジェクト: 無題");
    }

    #[test]
    fn et1_a_not_found() {
        assert_eq!(
            message_for(LoadError::NotFound {
                path: PathBuf::from(PATH)
            }),
            "「C:\\t\\a.wav」が見つかりません。ファイルが移動または削除されていないか確かめてください。"
        );
    }

    #[test]
    fn et1_b_decode_failed() {
        assert_eq!(
            message_for(LoadError::DecodeFailed {
                file_name: FILE_NAME.to_string()
            }),
            "「a.wav」を読み込めませんでした。ファイルが壊れているか、対応していない形式です。WAV、FLAC、MP3、OGG Vorbis のファイルを選んでください。"
        );
    }

    #[test]
    fn et1_c_unsupported_channels() {
        assert_eq!(
            message_for(LoadError::UnsupportedChannels {
                file_name: FILE_NAME.to_string(),
                channels: 3
            }),
            "「a.wav」はチャンネル数が 3 のため読み込めません。モノラルかステレオのファイルを選んでください。"
        );
    }

    #[test]
    fn et1_d_unsupported_sample_rate() {
        assert_eq!(
            message_for(LoadError::UnsupportedSampleRate {
                file_name: FILE_NAME.to_string(),
                sample_rate: 7999
            }),
            "「a.wav」はサンプルレートが 7999 Hz のため読み込めません。8000 Hz 以上 384000 Hz 以下のファイルを選んでください。"
        );
    }

    #[test]
    fn et1_e_read_failed() {
        assert_eq!(
            message_for(LoadError::ReadFailed {
                path: PathBuf::from(PATH)
            }),
            "「C:\\t\\a.wav」を読み取れませんでした。ほかのアプリがファイルを使っていないか、読み取りの権限があるかを確かめてください。"
        );
    }

    #[test]
    fn et1_f_cache_write_failed() {
        assert_eq!(
            message_for(LoadError::CacheWriteFailed {
                file_name: FILE_NAME.to_string(),
                pcm_dir: PathBuf::from(PCM_DIR)
            }),
            "「a.wav」の一時データを書き込めませんでした。ディスクの空き容量と、フォルダ「C:\\c\\pcm\\」に書き込めるかを確かめてください。"
        );
    }

    // ---- ステータス表示の知らせ (feature doc f004: D2、D3、D5、D8、S2、S4、S5 の文) ----

    #[test]
    fn notice_rate_fallback_without_a_cover_vocal_track() {
        assert_eq!(
            notice_message(&Notice::RateFallback(RateFallback::NoCoverVocal {
                default: 48000
            })),
            "歌ってみたボーカルのトラックがないため、出力デバイスの既定のサンプルレート (48000 Hz) で再生しています。"
        );
    }

    #[test]
    fn notice_rate_fallback_for_an_unsupported_rate() {
        assert_eq!(
            notice_message(&Notice::RateFallback(RateFallback::Unsupported {
                requested: 44100,
                default: 48000
            })),
            "出力デバイスが 44100 Hz に対応していないため、出力デバイスの既定のサンプルレート (48000 Hz) で再生しています。"
        );
    }

    #[test]
    fn notice_buffer_fallback() {
        assert_eq!(
            notice_message(&Notice::BufferFallback { requested: 4096 }),
            "出力デバイスがバッファサイズ 4096 に対応していないため、デバイスの既定値で再生しています。"
        );
    }

    #[test]
    fn notice_settings_unreadable() {
        assert_eq!(
            notice_message(&Notice::SettingsUnreadable),
            "オーディオ設定を読み込めなかったため、既定の設定を使います。"
        );
    }

    #[test]
    fn notice_saved_device_missing() {
        assert_eq!(
            notice_message(&Notice::SavedDeviceMissing {
                name: "Speakers (Test)".to_string()
            }),
            "保存されていた出力デバイス「Speakers (Test)」が見つからないため、システムの既定のデバイスを使います。"
        );
    }

    #[test]
    fn notice_settings_not_saved_shows_the_folder_as_given() {
        // 設定フォルダは vox-core が末尾に `\` を付けた絶対パスで渡す (ここでは `\` を足さない)
        assert_eq!(
            notice_message(&Notice::SettingsNotSaved {
                dir: PathBuf::from(r"C:\s\settings\")
            }),
            "オーディオ設定を保存できませんでした。フォルダ「C:\\s\\settings\\」に書き込めるかを確かめてください。今回選んだ設定は、次回の起動時には使われません。"
        );
    }

    #[test]
    fn cache_limit_not_saved_message() {
        // 設定フォルダは SettingsNotSaved と同じく、vox-core が末尾に `\` を付けた絶対パスで渡す
        assert_eq!(
            notice_message(&Notice::CacheLimitNotSaved {
                dir: PathBuf::from(r"C:\s\settings\")
            }),
            "キャッシュの上限を保存できませんでした。フォルダ「C:\\s\\settings\\」に書き込めるかを確かめてください。今回の上限は、次回の起動時には使われません。"
        );
    }

    // ---- 分離のモデル (f225) ----

    #[test]
    fn separation_model_hint_names_the_cpu_or_the_dedicated_memory() {
        let model = SEPARATION_MODELS[0];
        assert_eq!(separation_model_hint(&model), "GPU がない PC でも使えます");
        for (bytes, gigabytes) in [
            (6_000_000_000, "6"),
            (6_000_000_001, "6.1"),
            (6_100_000_000, "6.1"),
            (6_500_000_000, "6.5"),
            (6_999_999_999, "7.0"),
            (8_000_000_000, "8"),
        ] {
            let needs_gpu = SeparationModel {
                min_gpu_bytes: bytes,
                runs_on_cpu: false,
                ..model
            };
            assert_eq!(
                separation_model_hint(&needs_gpu),
                format!("専用メモリが {gigabytes} GB 以上の GPU が要ります"),
                "{bytes}"
            );
        }
    }

    #[test]
    fn separation_model_no_gpu_reason_names_the_model() {
        assert_eq!(
            separation_model_no_gpu_reason("本家版"),
            "この PC には、本家版に使える GPU がありません"
        );
    }

    #[test]
    fn separation_model_not_saved_message() {
        assert_eq!(
            notice_message(&Notice::SeparationModelNotSaved),
            "ボーカル分離のモデルの選択を保存できませんでした。 アプリを閉じるまでは、選んだモデルを使います。"
        );
    }

    #[test]
    fn separation_model_error_messages_name_the_model_and_the_remedy() {
        assert_eq!(
            separation_model_broken_message("本家版"),
            "「本家版」が壊れていたため、削除しました。 「設定」→「ボーカル分離のモデル…」でダウンロードし直してください。"
        );
        assert_eq!(
            separation_model_remove_failed_message("蒸留版"),
            "「蒸留版」を削除できませんでした。 ほかに開いている Utattemix があれば閉じて、もう一度削除してください。"
        );
    }

    #[test]
    fn separation_failed_messages_are_the_six_sentences() {
        use SeparationFailure::{
            GpuOnlyModel, Other, ProgramMissing, SourceUnreadable, TooLong, WriteFailed,
        };

        for (failure, expected) in [
            (
                GpuOnlyModel,
                "本家版で「song」のボーカルを分離できませんでした。 GPU のメモリが足りないか、GPU が対応していない可能性があります。 「設定」→「ボーカル分離のモデル…」で蒸留版を選んでから、「解析」→「ボーカルを分離し直す」でやり直してください。",
            ),
            (
                ProgramMissing,
                "ボーカルを分離できませんでした。 分離に使うファイルが見つかりません。 配布ページの ZIP を展開し直して、中のファイルをすべて同じフォルダに置いてください。",
            ),
            (
                SourceUnreadable,
                "「song」のボーカルを分離できませんでした。 音源のデータを読み込めません。 音源のファイルが元の場所にあるかを確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。",
            ),
            (
                TooLong,
                "「song」のボーカルを分離できませんでした。 音源が長すぎます。",
            ),
            (
                WriteFailed,
                "「song」のボーカルを分離できませんでした。 作業用のファイルを書き込めません。 ディスクの空き容量を確かめてから、「解析」→「ボーカルを分離し直す」でやり直してください。",
            ),
            (
                Other,
                "「song」のボーカルの分離に失敗しました。 メモリが足りないか、内部でエラーが起きました。 ほかのアプリを閉じてから、「解析」→「ボーカルを分離し直す」でやり直してください。",
            ),
        ] {
            assert_eq!(
                separation_failed_message("song", failure),
                expected,
                "{failure:?}"
            );
        }
    }

    #[test]
    fn model_download_failure_messages_name_the_model_and_the_remedy() {
        use ModelDownloadFailure::{BadResponse, Connection, Corrupted, NotFound, Write};

        for (failure, expected) in [
            (
                Connection,
                "「蒸留版」をダウンロードできませんでした。 インターネットにつながっているか確かめてから、もう一度ダウンロードしてください。",
            ),
            (
                NotFound,
                "「蒸留版」をダウンロードできませんでした。 ダウンロード元にファイルが見つかりません。 公開が終わったか、場所が変わった可能性があります。",
            ),
            (
                BadResponse,
                "「蒸留版」をダウンロードできませんでした。 ダウンロード元から正しい応答がありませんでした。 時間をおいて、もう一度ダウンロードしてください。",
            ),
            (
                Write,
                "「蒸留版」を保存できませんでした。 ディスクの空き容量を確かめてから、もう一度ダウンロードしてください。",
            ),
            (
                Corrupted,
                "ダウンロードした「蒸留版」が壊れています。 もう一度ダウンロードしてください。",
            ),
        ] {
            assert_eq!(model_download_failure_message("蒸留版", failure), expected);
        }
    }

    // ---- 出力デバイスのエラー (E1、E6、E7、D19 の文) ----

    #[test]
    fn output_unusable_names_the_device_and_the_remedy() {
        assert_eq!(
            output_unusable_message("Broken Device"),
            "出力デバイス「Broken Device」を使えません。デバイスの接続を確かめるか、オーディオ設定で別のデバイスを選んでください。"
        );
    }

    #[test]
    fn merge_refused_names_the_reason_and_the_remedy() {
        assert_eq!(
            MERGE_REFUSED_MESSAGE,
            "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます。"
        );
    }

    #[test]
    fn the_hover_reason_for_a_refused_merge_drops_only_the_last_period() {
        assert_eq!(
            MERGE_REFUSED_REASON,
            "後ろの手で動かした音符の位置が変わってしまうため、結合できません。先にその音符の「タイミングを元に戻す」を使うと結合できます"
        );
    }

    #[test]
    fn no_output_device_has_its_own_sentence() {
        assert_eq!(
            no_output_device_message(),
            "出力デバイスが見つかりません。デバイスの接続を確かめてください。"
        );
    }

    // ---- 「オーディオ設定」ウィンドウの選択肢 (D6、D7、U4、U8、U9) ----

    #[test]
    fn device_option_labels() {
        let label = |choice, available| device_option_label(&DeviceOption { choice, available });
        assert_eq!(
            label(DeviceChoice::SystemDefault, true),
            "システムの既定のデバイス"
        );
        assert_eq!(
            label(DeviceChoice::Named("Speakers (Test)".to_string()), true),
            "Speakers (Test)"
        );
        assert_eq!(
            label(DeviceChoice::Named("Speakers (Test)".to_string()), false),
            "Speakers (Test) (見つかりません)"
        );
    }

    #[test]
    fn rate_option_labels() {
        let label = |choice, supported| rate_option_label(&RateOption { choice, supported });
        assert_eq!(
            label(RateChoice::MatchCoverVocal, true),
            "ボーカル音源に合わせる"
        );
        assert_eq!(label(RateChoice::Fixed(44100), true), "44100 Hz");
        assert_eq!(
            label(RateChoice::Fixed(96000), false),
            "96000 Hz (対応していません)"
        );
    }

    #[test]
    fn buffer_option_labels() {
        let label = |choice, supported| buffer_option_label(&BufferOption { choice, supported });
        assert_eq!(label(BufferChoice::DeviceDefault, true), "デバイスの既定値");
        assert_eq!(label(BufferChoice::Fixed(64), true), "64");
        assert_eq!(
            label(BufferChoice::Fixed(4096), false),
            "4096 (対応していません)"
        );
    }
}
