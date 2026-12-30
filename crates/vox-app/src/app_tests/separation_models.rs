//! 分離のモデル (f225) の画面のテスト。 通信はしない。

use vox_core::{ModelDownloadFailure, ModelDownloadResult, SEPARATION_MODELS, SessionEvent};

use super::Fixture;

#[test]
fn a_failed_model_download_is_shown_in_the_error_window() {
    let mut fixture = Fixture::new("f225-download-error");
    let ctx = fixture.harness.ctx.clone();
    for result in [
        ModelDownloadResult::Completed,
        ModelDownloadResult::Cancelled,
        ModelDownloadResult::Failed(ModelDownloadFailure::Corrupted),
    ] {
        fixture.harness.state_mut().handle_event_for_test(
            &ctx,
            SessionEvent::ModelDownloadFinished {
                model: &SEPARATION_MODELS[1],
                result,
            },
        );
    }
    assert_eq!(
        fixture.error_messages(),
        ["ダウンロードした「本家版」が壊れています。 もう一度ダウンロードしてください。"]
    );
}
