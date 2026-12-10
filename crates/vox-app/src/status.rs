//! ステータス表示。 オーディオ設定の知らせ (フォールバックなど) と、実行中のジョブを、それぞれ 1 行ずつ出す。

use eframe::egui;
use vox_core::{JobId, JobStatus, Notice};

use crate::messages::notice_message;

/// ジョブの行の文。 `読み込み中: <ファイル名> <進捗>%`。
pub fn job_row_text(job: &JobStatus) -> String {
    format!("読み込み中: {} {}%", job.file_name, job.percent)
}

/// 知らせの行 (vox-core が返す順。 サンプルレートの文が上、バッファサイズの文が下) と、
/// ジョブの行と「キャンセル」ボタンを描く。 押された「キャンセル」のジョブを返す。
pub fn show(ui: &mut egui::Ui, notices: &[Notice], jobs: &[JobStatus]) -> Vec<JobId> {
    for notice in notices {
        ui.label(notice_message(notice));
    }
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
