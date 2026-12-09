//! ステータス表示。 実行中のジョブを、始めた順に 1 行ずつ出す。

use eframe::egui;
use vox_core::{JobId, JobStatus};

/// ジョブの行の文。 `読み込み中: <ファイル名> <進捗>%`。
pub fn job_row_text(job: &JobStatus) -> String {
    format!("読み込み中: {} {}%", job.file_name, job.percent)
}

/// ジョブの行と「キャンセル」ボタンを描く。 押された「キャンセル」のジョブを返す。
pub fn show_jobs(ui: &mut egui::Ui, jobs: &[JobStatus]) -> Vec<JobId> {
    let mut cancelled = Vec::new();
    for job in jobs {
        ui.horizontal(|ui| {
            ui.label(job_row_text(job));
            if ui.button("キャンセル").clicked() {
                cancelled.push(job.id);
            }
        });
    }
    cancelled
}
