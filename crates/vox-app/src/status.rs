//! ステータス表示。 プロジェクトの名前、操作の文 (操作が望んだ量だけできなかった理由と、選んだ音符の補正の結果)、オーディオ設定の知らせ
//! (フォールバックなど)、保存の最中の行、歌い出しの探索の結果、書き出しの結果、実行中のジョブを、それぞれ行を分けて出す (操作の文は複数の行になることがある)。

use eframe::egui;
use vox_core::{AlignmentReport, JobId, JobKind, JobStatus, Notice};

use crate::job_row::show_job_row;
use crate::messages::{HISTORY_LOST_NOTICE, alignment_report_text, notice_message, project_line};

/// ステータス表示に出すプロジェクトの状態。
pub struct ProjectStatus {
    /// プロジェクトの名前 (保存したプロジェクトのフォルダ名。 一度も保存していなければ `無題`)。
    pub name: String,
    /// 未保存の変更があるか。
    pub dirty: bool,
    /// 保存の最中なら、保存先のフォルダの名前。
    pub saving: Option<String>,
    /// 編集履歴を読み込めなかったため、編集履歴なしで開いた状態か。
    pub history_lost: bool,
    /// 自動保存が失敗しているときの、ステータス表示の文 (失敗していなければ `None`)。
    pub autosave: Option<String>,
}

/// ジョブの行の文の頭。 ピッチマークだけを求めるジョブは行を出さないので `None` (`Session::jobs` が除くため到達しない)。
fn job_head(kind: JobKind) -> Option<&'static str> {
    match kind {
        JobKind::Load => Some("読み込み中"),
        JobKind::OpenProject => Some("プロジェクトを開いています"),
        JobKind::Relink => Some("再リンクしています"),
        JobKind::Analyze => Some("解析しています"),
        JobKind::AnalyzeKaraoke => Some("テンポとキーを判定しています"),
        JobKind::PitchMarks => None,
        JobKind::AlignVocal => Some("歌い出しの位置を探しています"),
        JobKind::Export => Some("書き出しています"),
        JobKind::ProbeGpu => None,
        JobKind::DownloadModel => Some("モデルをダウンロードしています"),
        JobKind::SeparateVocals => Some("ボーカルを分離しています"),
    }
}

/// ジョブの行の全文。 読み込みは `読み込み中: <ファイル名> <進捗>%`、プロジェクトを開くジョブは
/// `プロジェクトを開いています: <名前> <進捗>%`、再リンクは `再リンクしています: <ファイル名> <進捗>%`、
/// 解析は `解析しています: <名前> <進捗>%`、カラオケの判定は `テンポとキーを判定しています: <トラック名> <進捗>%`、
/// 歌い出しの探索は `歌い出しの位置を探しています: <トラック名> <進捗>%`、書き出しは `書き出しています: <ファイル名> <進捗>%`、
/// モデルのダウンロードは `モデルをダウンロードしています: <モデルの名前> <進捗>%`、ボーカルの分離は
/// `ボーカルを分離しています: <トラック名> <進捗>%`。
/// ピッチマークだけを求めるジョブは行を出さない (到達しても空の文)。 画面は、行に収まらないときに短くして描く
/// (`job_row.rs`) ので、この関数は全文を確かめるテストだけが使う。
#[cfg(test)]
pub fn job_row_text(job: &JobStatus) -> String {
    job_head(job.kind).map_or_else(String::new, |head| {
        crate::job_row::full_line(head, &job.file_name, job.percent)
    })
}

/// ステータス表示を描いた結果。
pub struct StatusOutput {
    /// 押された「キャンセル」のジョブ。
    pub cancelled: Vec<JobId>,
    /// プロジェクトの名前の行だけのときより、中身が高くなっている量 (px)。 パネルが使える高さで切り詰められていないとき、
    /// パネルの高さからこれを引くと、名前の行だけのときのパネルの高さになる。 パネルの最小の高さに満たない分は、数えない。
    pub extra_rows_height: f32,
}

/// プロジェクトの行、操作の文の行 (`operation_notice` があるとき)、知らせの行 (vox-core が返す順。 サンプルレートの文が上、バッファサイズの文が下)、
/// 保存の最中の行 (「キャンセル」はない)、歌い出しの探索の結果の行 (`reports` の順)、書き出しの結果の行 (`export_result` があるとき)、
/// ジョブの行と「キャンセル」ボタンを描く。
pub fn show(
    ui: &mut egui::Ui,
    notices: &[Notice],
    jobs: &[JobStatus],
    project: &ProjectStatus,
    operation_notice: Option<&str>,
    reports: &[AlignmentReport],
    export_result: Option<&str>,
) -> StatusOutput {
    // ジョブの行に使える幅。 どの行も足す前に取るので、長い行があっても後の行の幅は変わらない
    let row_width = ui.available_width();
    ui.label(project_line(&project.name, project.dirty));
    // 名前の行だけを置いた時点の中身の高さ (パネルの最小の高さの分を含む)。 後から足す行は、種類によらず
    // `extra_rows_height` に入る
    let name_only_height = ui.min_rect().height();
    // 名前の行のすぐ下。 パネルは下端に付いて上へ伸びるので、ここに足しても、ジョブの行の画面上の位置は動かない
    if let Some(text) = operation_notice {
        ui.label(text);
    }
    if project.history_lost {
        ui.label(HISTORY_LOST_NOTICE);
    }
    for notice in notices {
        ui.label(notice_message(notice));
    }
    if let Some(name) = &project.saving {
        ui.label(format!("プロジェクトを保存しています: {name}"));
    }
    if let Some(message) = &project.autosave {
        ui.label(message);
    }
    for report in reports {
        ui.label(alignment_report_text(report));
    }
    if let Some(text) = export_result {
        ui.label(text);
    }
    let mut cancelled = Vec::new();
    for job in jobs {
        let Some(head) = job_head(job.kind) else {
            continue;
        };
        if show_job_row(ui, head, &job.file_name, job.percent, row_width) {
            cancelled.push(job.id);
        }
    }
    StatusOutput {
        cancelled,
        extra_rows_height: ui.min_rect().height() - name_only_height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(kind: JobKind, file_name: &str, percent: u8) -> JobStatus {
        JobStatus {
            id: JobId(1),
            kind,
            file_name: file_name.to_string(),
            percent,
        }
    }

    #[test]
    fn the_analysis_job_row_names_the_track_and_the_percent() {
        assert_eq!(
            job_row_text(&job(JobKind::Analyze, "vocal", 42)),
            "解析しています: vocal 42%"
        );
    }

    #[test]
    fn the_karaoke_analysis_job_row_names_the_track_and_the_percent() {
        assert_eq!(
            job_row_text(&job(JobKind::AnalyzeKaraoke, "karaoke", 42)),
            "テンポとキーを判定しています: karaoke 42%"
        );
    }

    #[test]
    fn the_vocal_alignment_job_row_names_the_track_and_the_percent() {
        assert_eq!(
            job_row_text(&job(JobKind::AlignVocal, "vocal", 42)),
            "歌い出しの位置を探しています: vocal 42%"
        );
    }

    #[test]
    fn the_other_job_rows_keep_their_sentences() {
        assert_eq!(
            job_row_text(&job(JobKind::Load, "a.wav", 7)),
            "読み込み中: a.wav 7%"
        );
        assert_eq!(
            job_row_text(&job(JobKind::OpenProject, "p", 100)),
            "プロジェクトを開いています: p 100%"
        );
        assert_eq!(
            job_row_text(&job(JobKind::Relink, "b.wav", 0)),
            "再リンクしています: b.wav 0%"
        );
    }

    #[test]
    fn the_export_job_row_names_the_file_and_the_percent() {
        assert_eq!(
            job_row_text(&job(JobKind::Export, "mix.wav", 42)),
            "書き出しています: mix.wav 42%"
        );
    }

    #[test]
    fn v8_the_export_job_row_writes_the_percent_as_given() {
        assert_eq!(
            job_row_text(&job(JobKind::Export, "mix.wav", 0)),
            "書き出しています: mix.wav 0%"
        );
        assert_eq!(
            job_row_text(&job(JobKind::Export, "mix.wav", 100)),
            "書き出しています: mix.wav 100%"
        );
    }

    #[test]
    fn the_model_download_job_row_names_the_model_and_the_percent() {
        assert_eq!(
            job_row_text(&job(JobKind::DownloadModel, "蒸留版", 42)),
            "モデルをダウンロードしています: 蒸留版 42%"
        );
    }

    #[test]
    fn the_separation_job_row_names_the_track_and_the_percent() {
        assert_eq!(
            job_row_text(&job(JobKind::SeparateVocals, "song", 42)),
            "ボーカルを分離しています: song 42%"
        );
    }

    #[test]
    fn the_pitch_mark_job_has_no_row_sentence() {
        // `Session::jobs` が除くため、画面には出ない。 到達しても何も書かない
        assert_eq!(
            job_row_text(&job(JobKind::PitchMarks, "song.wav", 30)),
            String::new()
        );
    }
}
