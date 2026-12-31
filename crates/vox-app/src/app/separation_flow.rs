//! 分離を始める流れ (f226)。 オリジナル音源の読み込み、「解析」>「ボーカルを分離し直す」、ガイドの ②-1 の
//! `ボーカルを分離する` から始め、モデルがないか GPU を調べ終わるまでは、対象と分離元の音源の組を覚えて待つ。
//! トラックは、最後に commit した版で見る。

use vox_core::{
    SourceHash, Track, TrackId, TrackRole, has_prepared_original_vocal, used_reference_vocal,
};

use super::VoxApp;
use crate::guide_original_step::{self, OriginalStep};

/// モデルか GPU の調べを待っている分離。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SeparationWait {
    track: TrackId,
    source: SourceHash,
    /// 「ボーカルを分離し直す」か ②-1 の `ボーカルを分離する` で始めた。 別に用意したオリジナルボーカルがあっても始める。
    by_hand: bool,
    /// モデルのウィンドウを、分離を待つ形で開いた。
    window_shown: bool,
}

impl VoxApp {
    /// 選んでいるオリジナル音源。 なければ、一覧で最も上のオリジナル音源 (同じ役割のトラックは、一覧もドキュメントの順に並ぶ)。
    pub(super) fn separation_target(&self) -> Option<&Track> {
        let tracks = self.session.committed_document().tracks();
        let mut originals = tracks
            .iter()
            .filter(|track| track.role == TrackRole::OriginalMix);
        let selected = self.selection.track;
        originals
            .clone()
            .find(|track| Some(track.id) == selected)
            .or_else(|| originals.next())
            .map(|track| track.as_ref())
    }

    /// ガイドの ②-1 に出す値。
    pub(super) fn original_step(&self) -> OriginalStep {
        let target = self.separation_target();
        let waiting = target.is_some_and(|track| self.waits_for_model(track));
        // ほかの手順のボタンと同じく、閉じる処理の最中は押せない
        let separate = self.separation_availability().and_quiet(!self.flow.closing);
        let reference =
            used_reference_vocal(self.session.committed_document(), self.session.registry());
        let analyze = self
            .reference_availability(reference)
            .and_quiet(!self.flow.closing);
        guide_original_step::original_step(
            &self.session,
            target,
            waiting,
            self.separation_supported(),
            separate,
            analyze,
        )
    }

    /// `track` の分離がモデルか GPU の調べを待っているか。
    pub(super) fn waits_for_model(&self, track: &Track) -> bool {
        self.separation_wait
            .is_some_and(|wait| (wait.track, wait.source) == (track.id, track.source))
    }

    /// 「ボーカルを分離し直す」と ②-1 の `ボーカルを分離する`。 待っている分離があれば、今の対象に置き換える。
    pub(super) fn separate_by_hand(&mut self) {
        if self.separation_closing() || !self.separation_availability().enabled() {
            return;
        }
        let Some((track, source)) = self
            .separation_target()
            .map(|track| (track.id, track.source))
        else {
            return;
        };
        let window_shown = self.separation_wait.is_some_and(|wait| wait.window_shown);
        if window_shown {
            // 閉じていれば開き直し、開いていれば最前面に出す
            self.separation_models
                .open_for_separation(&mut self.session);
        }
        self.begin_separation_wait(SeparationWait {
            track,
            source,
            by_hand: true,
            window_shown,
        });
    }

    /// 読み込みで加わったトラック `track` がオリジナル音源なら、自動で分離を始める。 `TrackAdded` で呼ぶ。
    pub(super) fn separate_loaded_track(&mut self, track: TrackId) {
        if !self.session.auto_analyzes()
            || !self.separation_supported()
            || self.separation_closing()
        {
            return;
        }
        self.drop_stale_separation_wait();
        if self.session.separation_status().is_some() || self.separation_wait.is_some() {
            return;
        }
        let document = self.session.committed_document();
        if has_prepared_original_vocal(document, self.session.registry()) {
            return;
        }
        let Some(source) = document
            .tracks()
            .iter()
            .find(|found| found.id == track && found.role == TrackRole::OriginalMix)
            .map(|found| found.source)
        else {
            return;
        };
        self.begin_separation_wait(SeparationWait {
            track,
            source,
            by_hand: false,
            window_shown: false,
        });
    }

    /// 待っている分離を進める。 `poll` の結果を取り込んだ後に毎回呼ぶ (最小化中も進むように `logic_pass` から)。
    pub(super) fn advance_separation_wait(&mut self) {
        self.drop_stale_separation_wait();
        let Some(wait) = self.separation_wait else {
            return;
        };
        let active = self.session.active_separation_model();
        if active.is_some_and(|active| self.session.separation_model_is_downloaded(active.model)) {
            self.start_waiting_separation(wait);
        } else if !wait.window_shown {
            // GPU を調べ終わる前は、調べの結果でウィンドウが要らなくならないときだけ開く
            let shown = self.session.shown_separation_model();
            if active.is_some()
                || (shown.runs_on_cpu && !self.session.separation_model_is_downloaded(shown))
            {
                self.separation_models
                    .open_for_separation(&mut self.session);
                self.separation_wait = Some(SeparationWait {
                    window_shown: true,
                    ..wait
                });
            }
        } else if !self.separation_models.is_open() && self.session.model_download().is_none() {
            // GPU を調べる途中にダウンロードが終わったときは、使うモデルが決まるまで待つ
            let shown = self.session.shown_separation_model();
            if active.is_some() || !self.session.separation_model_is_downloaded(shown) {
                self.separation_wait = None;
            }
        }
    }

    fn begin_separation_wait(&mut self, wait: SeparationWait) {
        self.separation_wait = Some(wait);
        self.session.refresh_separation_models();
        self.session.start_gpu_probe();
        self.advance_separation_wait();
    }

    /// 閉じる途中か、対象と分離元の組が今の版にないときは、待つのをやめる。 ウィンドウは閉じない。
    fn drop_stale_separation_wait(&mut self) {
        let Some(wait) = self.separation_wait else {
            return;
        };
        let present = self
            .session
            .committed_document()
            .tracks()
            .iter()
            .any(|track| (track.id, track.source) == (wait.track, wait.source));
        if self.separation_closing() || !present {
            self.separation_wait = None;
        }
    }

    /// 待ちを終えて、分離を始める。 始める前に分かる失敗は、次の `poll` が知らせる。
    fn start_waiting_separation(&mut self, wait: SeparationWait) {
        self.separation_wait = None;
        if wait.window_shown {
            self.separation_models.close();
        }
        let prepared =
            has_prepared_original_vocal(self.session.committed_document(), self.session.registry());
        if wait.by_hand || !prepared {
            self.session.start_separation(wait.track);
        }
    }

    fn separation_closing(&self) -> bool {
        self.flow.closing || self.shutting_down()
    }
}
