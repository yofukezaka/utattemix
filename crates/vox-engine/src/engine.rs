//! エンジン。オーディオコールバックの本体 (`Engine::process`) と、UI 側の操作口 (`EngineHandle`)。
//!
//! UI とエンジンの間の受け渡しは、コールバックが待たない形に限る。
//!
//! - UI → エンジン: 操作 (`TransportCommand`) とリサンプラー (`ResamplerDelivery`) は、ロックのない
//!   単一生産者・単一消費者のキュー (rtrb) に `EngineMessage` として送る。 スナップショットは arc-swap で
//!   差し替える。
//! - エンジン → UI: 再生位置などは原子変数、コールバックの異常はエラーのキュー (rtrb) で返す。
//! - エンジン → 回収スレッド: 使い終えたスナップショット・リサンプラーは、回収スレッドへのキューで
//!   手放す (`reclaim.rs`)。 コールバックの中でメモリの確保・解放をしない。
//!
//! 新しいスナップショットが必要とするリサンプラーがすべてそろうまで、エンジンはそのスナップショットを
//! 採用しない (今のもので鳴らし続ける)。

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use arc_swap::ArcSwap;
use assert_no_alloc::{assert_no_alloc, permit_alloc};
use rtrb::{Consumer, Producer, PushError, RingBuffer};
use vox_model::TrackId;

use crate::mixer::{Mixer, SwitchView};
use crate::prefetch::{PrefetchState, PrefetchTrigger, Prefetcher};
use crate::queues::{EngineError, EngineMessage, ErrorSender};
use crate::reclaim::{ReclaimControl, ReclaimSender, Reclaimed};
use crate::resample::{ResamplerBank, ResamplerDelivery, ResamplerReuse, decode_spare_wanted};
use crate::snapshot::{PlaybackSnapshot, StreamLayer, crossfade_frames};
use crate::transport::{Transport, TransportCommand, TransportState};

/// 1 回のコールバックで処理するフレーム数の上限。
pub const MAX_CALLBACK_FRAMES: usize = 16384;

/// 予備の補充を知らせる原子変数の数 (リサンプルするトラック数の上限と同じ)。
const SPARE_WANTED_SLOTS: usize = 256;

/// エンジンの設定。キューの容量はテストから小さい値を与えられる。
#[derive(Debug, Clone, Copy)]
pub struct EngineConfig {
    /// UI からエンジンへのキューの容量。
    pub command_capacity: usize,
    /// エンジンから回収スレッドへのキューの容量。
    pub reclaim_capacity: usize,
    /// エンジンから UI へのエラーのキューの容量。
    pub error_capacity: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            command_capacity: 256,
            reclaim_capacity: 256,
            error_capacity: 16,
        }
    }
}

/// UI 側とコールバック側で共有する状態。
pub(crate) struct Shared {
    /// UI が最後に差し替えたスナップショット。 エンジンは `generation` が変わったときだけ読む。
    pub(crate) latest: ArcSwap<PlaybackSnapshot>,
    generation: AtomicU64,
    position: AtomicU64,
    play_start: AtomicU64,
    /// エンジンが取り込み終えたメッセージの累計 (`publish` で、ほかの値の後に書く)。
    processed_messages: AtomicU64,
    playing: AtomicBool,
    resampler_count: AtomicUsize,
    spare_count: AtomicUsize,
    /// 予備の補充が要るトラックの識別子 + 1 (不要な要素は 0)。 コールバックのたびに書き直す。
    spare_wanted: Box<[AtomicU64]>,
    /// 使い回しの指示を満たせなかった流れ (`encode_spare_wanted` の値。 空きは 0)。 エンジンが空いている要素に書き、
    /// UI が `take_reuse_failures` で読んで 0 に戻す。
    reuse_failed: Box<[AtomicU64]>,
    pub(crate) prefetch: PrefetchState,
    reclaim: Arc<ReclaimControl>,
}

/// UI 側のロック。 コールバックは取らない。
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 再生中の切り替え (クロスフェード)。 新しいスナップショットを採用した後の `length` フレームの間、古い
/// スナップショットも持って、中身が変わった要素と変わった係数だけを新旧で混ぜる。
struct LiveSwitch {
    /// 切り替え前に出力に使っていたスナップショット。 終えるときに回収スレッドへ送る。
    previous: Arc<PlaybackSnapshot>,
    /// 切り替えの始まりから混ぜた出力のフレーム数。
    elapsed: u64,
    /// 切り替えの長さ (出力のフレーム数。 出力のレート ÷ 100 の切り捨て)。
    length: u64,
    /// 次に混ぜる出力のフレーム番号 (再生位置の連続を見る)。
    next_position: u64,
}

/// オーディオコールバックの本体。メモリの確保・解放、待つロック、ファイル I/O、ログ出力をしない。
pub struct Engine {
    shared: Arc<Shared>,
    output_rate: u32,
    transport: Transport,
    mixer: Mixer,
    bank: ResamplerBank,
    /// 出力に使っているスナップショット。
    current: Arc<PlaybackSnapshot>,
    /// 取り込んだが、必要なリサンプラーがそろっていないため、まだ採用していないスナップショット。
    candidate: Option<Arc<PlaybackSnapshot>>,
    /// 再生中の切り替え。 切り替えの間は、次のスナップショットを採用しない (`candidate` で待たせる)。
    switch: Option<LiveSwitch>,
    /// 取り込み済みの `Shared::generation`。
    seen_generation: u64,
    messages: Consumer<EngineMessage>,
    reclaim: ReclaimSender,
    errors: ErrorSender,
    /// 取り込み終えたメッセージの累計 (`publish` で `Shared::processed_messages` に写す)。
    messages_taken: u64,
    /// 次のコールバックの終わりに先読みのきっかけを置くときの起点。
    prefetch_request: Option<u64>,
    /// 前回の先読みの起点。
    last_prefetch_start: u64,
}

/// 新しいスナップショット `new` に、古いもの `old` と混ぜる切り替えが要るトラックがあるか。 組になるトラック
/// (`TrackPlayback::pairs_with`) のうち、係数か中身が変わるものがあれば真。
fn needs_crossfade(new: &PlaybackSnapshot, old: &PlaybackSnapshot) -> bool {
    new.tracks.iter().any(|track| {
        old.tracks
            .iter()
            .find(|previous| track.pairs_with(previous))
            .is_some_and(|previous| track.needs_crossfade(previous))
    })
}

/// UI 側からエンジンを操作する口。
pub struct EngineHandle {
    shared: Arc<Shared>,
    messages: Mutex<Producer<EngineMessage>>,
    errors: Mutex<Consumer<EngineError>>,
}

impl Engine {
    /// 出力のサンプルレート `output_rate` (Hz) のエンジンと、その操作口を作る。 回収スレッドも作る
    /// (エンジンを捨てると、回収スレッドは残りを解放して終わる)。
    pub fn new(output_rate: u32, config: EngineConfig) -> (Engine, EngineHandle) {
        let (message_producer, message_consumer) = RingBuffer::new(config.command_capacity);
        let (error_producer, error_consumer) = RingBuffer::new(config.error_capacity);
        let initial = Arc::new(PlaybackSnapshot::default());
        let reclaim_control = Arc::new(ReclaimControl::new());
        let shared = Arc::new(Shared {
            latest: ArcSwap::from(Arc::clone(&initial)),
            generation: AtomicU64::new(0),
            position: AtomicU64::new(0),
            play_start: AtomicU64::new(0),
            processed_messages: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            resampler_count: AtomicUsize::new(0),
            spare_count: AtomicUsize::new(0),
            spare_wanted: (0..SPARE_WANTED_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            reuse_failed: (0..SPARE_WANTED_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            prefetch: PrefetchState::new(),
            reclaim: Arc::clone(&reclaim_control),
        });
        let engine = Engine {
            shared: Arc::clone(&shared),
            output_rate,
            transport: Transport::default(),
            mixer: Mixer::new(output_rate),
            bank: ResamplerBank::new(output_rate),
            current: initial,
            candidate: None,
            switch: None,
            seen_generation: 0,
            messages: message_consumer,
            reclaim: ReclaimSender::spawn(config.reclaim_capacity, reclaim_control),
            errors: ErrorSender::new(error_producer),
            messages_taken: 0,
            prefetch_request: None,
            last_prefetch_start: 0,
        };
        let handle = EngineHandle {
            shared,
            messages: Mutex::new(message_producer),
            errors: Mutex::new(error_consumer),
        };
        (engine, handle)
    }

    /// 出力のサンプルレートを変える (ストリームを別のレートで開き直すとき。 コールバックの外で呼ぶ)。
    ///
    /// リサンプラーはすべて使い終えたものとして、ここで解放する (新しいレートのリサンプラーが
    /// `EngineMessage::Resamplers` で届くまで、リサンプルするトラックは鳴らさない)。 再生位置などの
    /// フレーム番号の変換は呼び出し側が `TransportCommand` で行う。
    pub fn set_output_rate(&mut self, output_rate: u32) {
        self.output_rate = output_rate;
        self.mixer = Mixer::new(output_rate);
        // 再生中の切り替えは終える (コールバックの外なので、古いスナップショットはここで解放してよい)。
        self.switch = None;
        self.bank.end_switch();
        self.bank.set_output_rate(output_rate);
        self.bank.drop_retired();
        self.publish();
    }

    /// トランスポートの状態の全体 (コールバックの外で呼ぶ。 UI から送った操作は、次のコールバック
    /// (0 フレームのコールバックでもよい) で取り込まれるまで含まない)。
    pub fn transport_state(&self) -> TransportState {
        self.transport.state()
    }

    /// トランスポートの状態の全体を `state` にして、UI から読める値にも反映する (ストリームを別のレートで開き直す
    /// ときに、変換したフレーム番号を戻す。 コールバックの外で呼ぶ)。 再生中の状態なら、先読みのきっかけも置く。
    pub fn restore_transport(&mut self, state: TransportState) {
        self.transport.restore(state);
        // 再生位置が飛ぶので、再生中の切り替えは終える (コールバックの外なので、ここで解放してよい)。
        self.switch = None;
        self.bank.end_switch();
        self.bank.release_fading();
        self.last_prefetch_start = state.position;
        self.prefetch_request = state.playing.then_some(state.position);
        self.publish();
    }

    /// オーディオコールバック。`out` は `channels` チャンネルのインターリーブされた出力のバッファ。
    ///
    /// 異常 (出力のチャンネル数が 2 でない場合、フレーム数が `MAX_CALLBACK_FRAMES` を超える場合、
    /// リサンプラーに必要な入力が入力のバッファに収まらない場合) は、出力をすべて無音にして再生位置を
    /// 進めず (UI からの操作の取り込みとスナップショットの採用は行う)、1 回の異常につき 1 件の
    /// `EngineError` をエラーのキューで UI に知らせる。
    ///
    /// デバッグビルドでは `assert_no_alloc` で囲み、確保・解放を検出する (検出は、実行ファイルが
    /// `assert_no_alloc::AllocDisabler` をグローバルアロケーターにしているときに働く)。
    pub fn process(&mut self, out: &mut [f32], channels: usize) {
        assert_no_alloc(|| self.process_inner(out, channels));
    }

    fn process_inner(&mut self, out: &mut [f32], channels: usize) {
        self.reclaim.flush_pending();
        self.drain_retired();
        self.errors.flush();
        // コールバックの初めに再生していたか (再生を始めたコールバックで採用するスナップショットは、切り替えない)。
        let was_playing = self.transport.is_playing();
        self.receive_messages();
        // 終えた切り替えの古いスナップショットが送り残っていれば、送る。
        self.finish_switch_if_done();
        self.adopt_snapshot(was_playing);

        if channels != 2 || !out.len().is_multiple_of(2) {
            self.abnormal(out, EngineError::WrongChannels);
            return;
        }
        if out.len() / 2 > MAX_CALLBACK_FRAMES {
            self.abnormal(out, EngineError::TooManyFrames);
            return;
        }

        // リサンプラーの入れ替えで手放せる分 (ここまでの操作で手放した分はすでに送り口にある)。
        self.bank.set_retire_budget(self.reclaim.free_room());
        let frames = out.len() / 2;
        let project_end = self.current.project_end(self.output_rate);
        let transport_at_start = self.transport.clone();
        let mut done = 0;
        while done < frames {
            let Some((from, chunk)) = self.transport.next_chunk(frames - done, project_end) else {
                break;
            };
            if let Some(wrapped_to) = self.transport.take_wrap() {
                self.prefetch_request = Some(wrapped_to);
            }
            // 再生位置が続いていない (ループの折り返し、シーク) ときは、混ぜる前に切り替えを終える。
            if self
                .switch
                .as_ref()
                .is_some_and(|switch| switch.next_position != from)
            {
                self.end_switch();
            }
            let region = &mut out[done * 2..(done + chunk) * 2];
            let view = self.switch.as_ref().map(|switch| SwitchView {
                previous: &switch.previous.tracks,
                elapsed: switch.elapsed,
                length: switch.length,
            });
            if self
                .mixer
                .mix(&mut self.bank, &self.current.tracks, view, from, region)
                .is_err()
            {
                self.transport = transport_at_start;
                self.bank.invalidate_all();
                self.end_switch();
                self.abnormal(out, EngineError::ResamplerInputOverflow);
                return;
            }
            if let Some(switch) = self.switch.as_mut() {
                switch.elapsed += chunk as u64;
                switch.next_position = from + chunk as u64;
            }
            done += chunk;
        }
        // 終端の判定は、チャンクの最後のフレームで達した場合も `next_chunk` の中で済んでいる。
        // ここでまだ達していない再生は続く。 終端に達して止まった (または折り返した) 後のフレームは無音。
        out[done * 2..].fill(0.0);
        // 再生していなければ (終端に達して止まった) 切り替えを終える。 再生中は、切り替えの長さ以上を混ぜ終え、
        // リサンプラーの入力の窓も終わっていれば終える。
        if self.transport.is_playing() {
            self.finish_switch_if_done();
        } else {
            self.end_switch();
        }
        self.update_prefetch(project_end);
        self.drain_retired();
        self.publish();
    }

    /// コールバックの異常。出力をすべて無音にして、エラーを 1 件知らせる。
    fn abnormal(&mut self, out: &mut [f32], error: EngineError) {
        out.fill(0.0);
        self.errors.report(error);
        self.drain_retired();
        self.publish();
    }

    /// UI から届いているメッセージを、届いた順に処理する。 リサンプラーを受け取るときは、使い終えた
    /// ものを手放す場所が要る。 その場所がないとき (保留の場所が満杯)、またはリサンプラーの置き場が
    /// 満杯のときは、そのメッセージと後ろのものを受け取らず、キューに残す。 置き場が満杯のときは、
    /// 先に、二度と使われないもの (版が古いもの、どのスナップショットにもないトラックのもの) を手放す。
    fn receive_messages(&mut self) {
        loop {
            let (is_delivery, full) = match self.messages.peek() {
                Err(_) => break,
                Ok(EngineMessage::Transport(_)) => (false, false),
                Ok(EngineMessage::Resamplers(delivery)) => (true, !self.bank.can_receive(delivery)),
                Ok(EngineMessage::ReuseResamplers(reuse)) => {
                    (true, !self.bank.can_receive_reuse(reuse))
                }
            };
            if full {
                let candidate = self.candidate.as_ref().map_or(&[][..], |next| &next.tracks);
                self.bank
                    .purge_stale_inbox(&self.current.tracks, candidate, true);
                self.drain_retired();
            }
            if is_delivery {
                let receivable = match self.messages.peek() {
                    Ok(EngineMessage::Resamplers(delivery)) => self.bank.can_receive(delivery),
                    Ok(EngineMessage::ReuseResamplers(reuse)) => self.bank.can_receive_reuse(reuse),
                    _ => false,
                };
                if !receivable || self.reclaim.free_room() < ResamplerBank::RETIRE_ON_DELIVER {
                    break;
                }
            }
            let Ok(message) = self.messages.pop() else {
                break;
            };
            self.messages_taken += 1;
            match message {
                EngineMessage::Transport(command) => self.apply_transport(command),
                EngineMessage::Resamplers(delivery) => self.receive_delivery(delivery),
                EngineMessage::ReuseResamplers(reuse) => self.receive_reuse(reuse),
            }
        }
    }

    fn apply_transport(&mut self, command: TransportCommand) {
        let was_playing = self.transport.is_playing();
        self.transport.apply(command);
        match command {
            TransportCommand::Play { .. } if !was_playing && self.transport.is_playing() => {
                self.prefetch_request = Some(self.transport.position());
            }
            TransportCommand::Seek(target) => self.prefetch_request = Some(target),
            // 範囲が変わると、終点・折り返し先・折り返した後の終点が変わるので、再生中は先読みのきっかけを置き直す。
            // 範囲選択をやめるときと、ループ再生のオン・オフも、終点が変わるので同じ。
            TransportCommand::SetLoopRange(_)
            | TransportCommand::SetLoop(_)
            | TransportCommand::ClearPlayRange
                if self.transport.is_playing() =>
            {
                self.prefetch_request = Some(self.transport.position());
            }
            _ => {}
        }
        // シーク・停止・一時停止では、再生中の切り替えを終える (再生位置が続かない、または再生しないため)。
        if matches!(
            command,
            TransportCommand::Seek(_) | TransportCommand::Stop | TransportCommand::Pause
        ) {
            self.end_switch();
        }
    }

    /// 再生中の切り替えを終える。 リサンプラーの入力の窓を捨て、古いスナップショットを回収スレッドへ送る。
    /// 送る場所がなければ、切り替えは長さを混ぜ終えた形 (新しいものだけを鳴らす) で残し、次のコールバックの
    /// 初めに送り直す (その間、次のスナップショットは採用しない)。
    fn end_switch(&mut self) {
        let Some(switch) = self.switch.as_mut() else {
            return;
        };
        switch.elapsed = switch.length;
        self.bank.end_switch();
        // 切り替えの間だけ残していた、消えていく音のリサンプラーを手放す。
        self.bank.release_fading();
        if self.reclaim.free_room() >= 1
            && let Some(switch) = self.switch.take()
        {
            self.reclaim.send(Reclaimed::Snapshot(switch.previous));
        }
    }

    /// 切り替えが長さを混ぜ終え、リサンプラーの入力の窓も終わっていれば、切り替えを終える。
    fn finish_switch_if_done(&mut self) {
        let mixed_through = self
            .switch
            .as_ref()
            .is_some_and(|switch| switch.elapsed >= switch.length);
        if mixed_through && self.bank.crossfades_settled() {
            self.end_switch();
        }
    }

    /// 届いたリサンプラーを受け取る。 採用済みのスナップショットのトラックのものなら、そのまま使い始める。
    fn receive_delivery(&mut self, delivery: ResamplerDelivery) {
        self.bank.deliver(delivery);
        self.bank.adopt_arrived(&self.current.tracks);
        self.drain_retired();
    }

    /// 使い回しの指示を受け取る。 リサンプラーはまだ採用済みのスナップショットのものにしない
    /// (指示に合う入力の版番号のスナップショットが採用されるときに引き継ぐ)。
    fn receive_reuse(&mut self, reuse: ResamplerReuse) {
        self.bank.deliver_reuse(reuse);
        self.drain_retired();
    }

    /// UI が差し替えたスナップショットを取り込み、必要なリサンプラーがそろっていれば採用する。
    ///
    /// 古いものは回収スレッドへ送る (コールバックの中で解放しない)。 手放す場所がなければ、取り込みも
    /// 採用もせず、今のものを使い続ける。 `was_playing` はコールバックの初めに再生していたか。 切り替えは、
    /// 初めから再生していて、今も再生しているときだけ始める (停止中・一時停止中に届いたスナップショットを、
    /// 再生を始めるコールバックで採用するときは、すぐに使い始める)。
    fn adopt_snapshot(&mut self, was_playing: bool) {
        let generation = self.shared.generation.load(Ordering::Acquire);
        if generation != self.seen_generation {
            let displaced = usize::from(self.candidate.is_some());
            if self.reclaim.free_room() >= displaced {
                // arc-swap は、スレッドごとの最初の読み出しで管理用の領域を確保する (一度きり)。
                let latest = permit_alloc(|| self.shared.latest.load_full());
                if let Some(old) = self.candidate.replace(latest) {
                    self.reclaim.send(Reclaimed::Snapshot(old));
                }
                self.seen_generation = generation;
            }
        }
        // 切り替えの間は、次のスナップショットを採用せず、`candidate` で待たせる (同時に鳴らすのは 2 つの版まで)。
        if self.switch.is_some() {
            return;
        }
        let Some(next) = self.candidate.as_ref() else {
            return;
        };
        // 元のチャンネル数が合わず使い回せない指示は、ここで失敗として知らせて取り除く (`can_adopt` が偽のまま
        // 止まらないように、UI が本物の受け渡しを送り直せる)。
        self.bank.reject_unusable_reuses(&next.tracks);
        // 手放す場所は、古いスナップショット 1 件分があればよい。 採用で手放すリサンプラーが多くて送りきれない
        // 分は、`bank` に残し、コールバックのたびに送り直す (その間は次の手放しをしない)。
        if !self.bank.can_adopt(&next.tracks) || self.reclaim.free_room() < 1 {
            return;
        }
        let Some(next) = self.candidate.take() else {
            return;
        };
        self.bank.adopt(&next.tracks, &self.current.tracks);
        let old = std::mem::replace(&mut self.current, next);
        let length = crossfade_frames(self.output_rate);
        if length > 0
            && was_playing
            && self.transport.is_playing()
            && needs_crossfade(&self.current, &old)
        {
            // 再生中で、中身か係数が変わるトラックがあれば、古いものも持って新旧を混ぜる (送るのは切り替えを終えるとき)。
            self.switch = Some(LiveSwitch {
                previous: old,
                elapsed: 0,
                length,
                next_position: self.transport.position(),
            });
        } else {
            self.reclaim.send(Reclaimed::Snapshot(old));
            // 切り替えないので、消えていく音のために残したリサンプラーは要らない。
            self.bank.release_fading();
        }
        // どのスナップショットでも二度と使われない、版が古い受け渡しを手放す。
        self.bank
            .purge_stale_inbox(&self.current.tracks, &[], false);
        self.drain_retired();
    }

    /// 使い終えたリサンプラーを、回収スレッドへ送る。 手放す場所がなくなったら止め、残りは次の
    /// コールバックで送り直す (解放しない)。
    fn drain_retired(&mut self) {
        while self.reclaim.free_room() > 0 {
            let Some(resampler) = self.bank.pop_retired() else {
                break;
            };
            self.reclaim.send(Reclaimed::Resampler(resampler));
        }
    }

    /// 先読みのきっかけを置く。 再生を始めたとき、シークの直後、ループの折り返しの直後、再生中にループ範囲・ループの
    /// オン・オフ・範囲選択が変わった直後 (`prefetch_request`) と、再生位置が前回の先読みの起点から 1 秒分以上進んだとき。
    fn update_prefetch(&mut self, project_end: u64) {
        let position = self.transport.position();
        let start = self.prefetch_request.take().or_else(|| {
            let progressed = position.checked_sub(self.last_prefetch_start);
            (self.transport.is_playing()
                && progressed.is_some_and(|frames| frames >= u64::from(self.output_rate)))
            .then_some(position)
        });
        if let Some(start) = start {
            let (limit, wrap_to) = self.transport.limits(project_end);
            self.shared.prefetch.publish(PrefetchTrigger {
                start,
                limit,
                wrap_to,
                wrap_limit: self.transport.wrap_limit(project_end),
                looping: self.transport.is_looping(),
                output_rate: self.output_rate,
            });
            self.last_prefetch_start = start;
        }
    }

    /// 再生位置などを UI から読めるようにする。
    fn publish(&mut self) {
        self.shared
            .position
            .store(self.transport.position(), Ordering::Relaxed);
        self.shared
            .play_start
            .store(self.transport.play_start(), Ordering::Relaxed);
        self.shared
            .playing
            .store(self.transport.is_playing(), Ordering::Relaxed);
        self.shared
            .resampler_count
            .store(self.bank.active_count(), Ordering::Relaxed);
        self.shared
            .spare_count
            .store(self.bank.spare_count(), Ordering::Relaxed);
        self.bank.publish_spare_wanted(&self.shared.spare_wanted);
        self.bank.publish_reuse_failures(&self.shared.reuse_failed);
        // ほかの値の後に書く: これを読んだ UI は、ここまでの値も読める
        self.shared
            .processed_messages
            .store(self.messages_taken, Ordering::Release);
    }

    /// テスト用: トラックの今のリサンプラーの通し番号。
    #[cfg(test)]
    pub(crate) fn active_serial(&self, track: vox_model::TrackId) -> Option<u64> {
        self.bank.active_serial(track)
    }
}

impl EngineHandle {
    /// UI からエンジンへのキューにメッセージを送る。 満杯ならメッセージをそのまま返す (呼び出し側が
    /// 手元に残して、順番を保って送り直す)。 待たない。
    pub fn send_message(&self, message: EngineMessage) -> Result<(), EngineMessage> {
        match lock(&self.messages).push(message) {
            Ok(()) => Ok(()),
            Err(PushError::Full(message)) => Err(message),
        }
    }

    /// トランスポートの操作を送る。 満杯なら操作をそのまま返す (`send_message` の簡易版)。
    pub fn send(&self, command: TransportCommand) -> Result<(), TransportCommand> {
        self.send_message(EngineMessage::Transport(command))
            .map_err(|message| match message {
                EngineMessage::Transport(command) => command,
                // 送ったのは `Transport` なので、返ってくるのも `Transport`。
                EngineMessage::Resamplers(_) | EngineMessage::ReuseResamplers(_) => command,
            })
    }

    /// 再生用スナップショットを差し替える (待たない)。 エンジンは、必要なリサンプラーがそろったときに
    /// 採用し、使い終えた古いものは回収スレッドで解放する。
    pub fn swap_snapshot(&self, snapshot: Arc<PlaybackSnapshot>) {
        self.shared.latest.store(snapshot);
        self.shared.generation.fetch_add(1, Ordering::Release);
    }

    /// エンジンが送ったコールバックの異常を 1 件取り出す。 なければ `None`。
    pub fn try_recv_error(&self) -> Option<EngineError> {
        lock(&self.errors).pop().ok()
    }

    /// 先読みのワーカーの 1 回分の処理を持つ値を作る (`Prefetcher::spawn_worker` でスレッドにできる)。
    pub fn prefetcher(&self) -> Prefetcher {
        Prefetcher::new(Arc::clone(&self.shared))
    }

    /// エンジンが取り込み終えたメッセージ (操作とリサンプラーの受け渡し) の累計。 UI が送った件数と比べて、
    /// 送ったものがすべて取り込まれたか (再生位置などの原子変数が、送った操作を反映済みか) を知る。
    pub fn processed_messages(&self) -> u64 {
        self.shared.processed_messages.load(Ordering::Acquire)
    }

    /// 再生位置 (出力のフレーム番号)。
    pub fn position(&self) -> u64 {
        self.shared.position.load(Ordering::Relaxed)
    }

    /// 再生の開始位置 (最後に再生を始めた位置。出力のフレーム番号)。
    pub fn play_start(&self) -> u64 {
        self.shared.play_start.load(Ordering::Relaxed)
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// エンジンが再生に使っているリサンプラーの数 (予備を含まない)。
    pub fn resampler_count(&self) -> usize {
        self.shared.resampler_count.load(Ordering::Relaxed)
    }

    /// エンジンが持っている予備のリサンプラーの数。
    pub fn spare_count(&self) -> usize {
        self.shared.spare_count.load(Ordering::Relaxed)
    }

    /// 予備の補充が要るトラック (補正後の流れに、使うリサンプラーがあり、予備がない)。 シークやループの折り返しで
    /// 予備に入れ替えた後に現れ、`ResamplerDelivery { active: None, spare: Some(..) }` を送って
    /// エンジンが受け取ると消える。 エンジンがコールバックのたびに更新するので、UI は描画のたびに読む。
    /// 補正前の流れも含めるなら `streams_wanting_spare`。
    pub fn tracks_wanting_spare(&self) -> Vec<TrackId> {
        self.streams_wanting_spare()
            .into_iter()
            .filter(|(_, layer)| *layer == StreamLayer::Corrected)
            .map(|(track, _)| track)
            .collect()
    }

    /// 予備の補充が要る流れ (使うリサンプラーがあり、予備がない、トラックと流れの組)。 `tracks_wanting_spare` と
    /// 同じく、`ResamplerDelivery { layer, active: None, spare: Some(..) }` を送ると消える。
    pub fn streams_wanting_spare(&self) -> Vec<(TrackId, StreamLayer)> {
        self.shared
            .spare_wanted
            .iter()
            .filter_map(|cell| decode_spare_wanted(cell.load(Ordering::Relaxed)))
            .collect()
    }

    /// 使い回しの指示が満たせなかった流れ (取り出すと消える)。 エンジンが受け取ったときに、指示に合う
    /// リサンプラーがなかった流れと、使い回しできなかった流れ。 UI は、その流れの今のスナップショットの
    /// リサンプラーを `ResamplerDelivery` で送る。
    pub fn take_reuse_failures(&self) -> Vec<(TrackId, StreamLayer)> {
        self.shared
            .reuse_failed
            .iter()
            .filter_map(|cell| decode_spare_wanted(cell.swap(0, Ordering::Relaxed)))
            .collect()
    }

    /// 回収スレッドが解放した件数 (スナップショットとリサンプラーの合計)。
    pub fn reclaimed_count(&self) -> u64 {
        self.shared.reclaim.reclaimed()
    }

    /// テスト用: 回収スレッドを止める・再開する。
    #[cfg(test)]
    pub(crate) fn set_reclaim_paused(&self, paused: bool) {
        self.shared.reclaim.set_paused(paused);
    }
}

#[cfg(test)]
mod tests {
    // feature doc の表の値 (例: 0.3662261962890625) をそのまま literal で書く
    #![allow(clippy::excessive_precision)]

    use super::*;
    use crate::test_support::{Rig, left, mono_track, numbered_track, right, track};

    fn bits(values: &[f32]) -> Vec<u32> {
        values.iter().map(|v| v.to_bits()).collect()
    }

    fn all_zero(values: &[f32]) -> bool {
        values.iter().all(|v| *v == 0.0)
    }

    // ---- ミキサー (M1〜M4) ----

    #[test]
    fn m1_single_mono_track_is_bit_identical_on_both_sides() {
        let samples = vec![0.0, -0.0, 0.5, -1.0, 1.5, 1.0e-40];
        let mut rig = Rig::new(48000, vec![mono_track(1, samples)]);
        rig.play(0);
        let out = rig.read(6);
        let expected = vec![
            0x0000_0000,
            0x8000_0000,
            0x3F00_0000,
            0xBF80_0000,
            0x3FC0_0000,
            0x0001_16C2,
        ];
        assert_eq!(bits(&left(&out)), expected);
        assert_eq!(bits(&right(&out)), expected);
    }

    #[test]
    fn m2_two_mono_tracks_are_summed() {
        let mut rig = Rig::new(
            48000,
            vec![mono_track(1, vec![0.25]), mono_track(2, vec![0.5])],
        );
        rig.play(0);
        let out = rig.read(1);
        assert_eq!(left(&out), vec![0.75]);
        assert_eq!(right(&out), vec![0.75]);
    }

    #[test]
    fn m3_stereo_track_keeps_sides_and_mono_goes_to_both() {
        let mut rig = Rig::new(
            48000,
            vec![
                track(1, vec![0.5, -0.5], 2, 48000),
                mono_track(2, vec![0.25]),
            ],
        );
        rig.play(0);
        let out = rig.read(1);
        assert_eq!(left(&out), vec![0.75]);
        assert_eq!(right(&out), vec![-0.25]);
    }

    #[test]
    fn m4_sum_over_one_is_not_clipped() {
        let mut rig = Rig::new(
            48000,
            vec![mono_track(1, vec![0.75]), mono_track(2, vec![0.5])],
        );
        rig.play(0);
        let out = rig.read(1);
        assert_eq!(left(&out), vec![1.25]);
        assert_eq!(right(&out), vec![1.25]);
    }

    // ---- トランスポート (T1〜T20) ----

    #[test]
    fn t1_stops_at_project_end_without_range_or_loop() {
        let mut rig = Rig::numbered();
        rig.play(0);
        let first = rig.read(48000);
        assert_eq!(left(&first)[47999], 0.732421875);
        let after = rig.read(256);
        assert!(all_zero(&after));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 48000);
    }

    #[test]
    fn t2_loops_back_to_zero_at_project_end() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.play(0);
        let out = left(&rig.read(48256));
        assert_eq!(out[47999], 0.732421875);
        assert_eq!(out[48000], 0.0000152587890625);
        assert!(rig.is_playing());
    }

    #[test]
    fn t3_range_play_stops_before_b_and_returns_to_a() {
        let mut rig = Rig::numbered();
        rig.play_range(24000, 36000);
        let out = left(&rig.read(12256));
        assert_eq!(out[0], 0.3662261962890625);
        assert_eq!(out[11999], 0.54931640625);
        assert!(all_zero(&out[12000..]));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 24000);
    }

    #[test]
    fn t4_range_loop_returns_to_a() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.play_range(24000, 36000);
        let out = left(&rig.read(12256));
        assert_eq!(out[11999], 0.54931640625);
        assert_eq!(out[12000], 0.3662261962890625);
        assert!(rig.is_playing());
    }

    // ---- ループ範囲 (f147 の L1・L8) ----

    /// 1000 フレームのランプ信号 (フレーム番号がそのまま値) の 1 トラック。 48000 Hz で、出力も 48000 Hz。
    fn ramp_rig() -> Rig {
        let samples = (0..1000).map(|frame| frame as f32).collect();
        Rig::new(48000, vec![mono_track(1, samples)])
    }

    type LoopRange = Option<(u64, u64)>;

    /// ランプ信号の、フレーム番号の範囲 (半開区間) を並べた期待値。
    fn ramp(ranges: &[std::ops::Range<u32>]) -> Vec<f32> {
        ranges
            .iter()
            .flat_map(|range| range.clone().map(|frame| frame as f32))
            .collect()
    }

    #[test]
    fn l1_loop_range_wraps_at_its_end_and_returns_to_its_start() {
        for start in [200, 50] {
            let mut rig = ramp_rig();
            rig.send(TransportCommand::SetLoop(true));
            rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
            rig.play(start);
            let out = left(&rig.read(700));
            // 範囲の始めから始めても、範囲より前から始めても、終わりの 400 で始めに戻り、抜けも重なりもなく繰り返す。
            let expected = match start {
                200 => ramp(&[200..400, 200..400, 200..400, 200..300]),
                _ => ramp(&[50..400, 200..400, 200..350]),
            };
            assert_eq!(bits(&out), bits(&expected), "start {start}");
            assert!(rig.is_playing());
        }
    }

    #[test]
    fn l1_loop_range_wraps_inside_a_callback_without_a_gap() {
        // 1 回のコールバックが折り返しをまたぐ (終わりちょうどで折り返す場合も含む)。
        let mut rig = ramp_rig();
        rig.send(TransportCommand::SetLoop(true));
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        rig.play(200);
        let out = left(&rig.read_one_callback(600));
        assert_eq!(bits(&out), bits(&ramp(&[200..400, 200..400, 200..400])));
    }

    #[test]
    fn l8_changing_the_range_during_play_decides_the_table_again_from_the_position() {
        // 位置 300 で再生中に範囲を変える。 再生は止めない。
        let cases: [(LoopRange, Vec<f32>); 4] = [
            // 位置が範囲の終わり (300) 以降: 曲の終わりまで行って範囲の始めに戻る。
            (Some((200, 300)), ramp(&[300..1000, 200..300, 200..300])),
            (Some((200, 299)), ramp(&[300..1000, 200..299, 200..299])),
            // 位置が範囲の終わりより前: 301 で範囲の始めに戻る。
            (Some((200, 301)), ramp(&[300..301, 200..301, 200..301])),
            // 消すと、範囲のないループ (曲の終わりで頭に戻る)。
            (None, ramp(&[300..1000, 0..300])),
        ];
        for (range, expected) in cases {
            let mut rig = ramp_rig();
            rig.send(TransportCommand::SetLoop(true));
            rig.send(TransportCommand::SetLoopRange(Some((100, 500))));
            rig.play(0);
            rig.read(300);
            rig.send(TransportCommand::SetLoopRange(range));
            assert!(rig.is_playing(), "{range:?}");
            let out = left(&rig.read(expected.len()));
            assert_eq!(bits(&out), bits(&expected), "{range:?}");
            assert!(rig.is_playing(), "{range:?}");
        }
    }

    #[test]
    fn l8_setting_a_range_ahead_of_the_position_enters_it_when_the_position_gets_there() {
        // 位置 100 で再生中に範囲 [200, 400) にする。 範囲の始めまで進んでから範囲に入り、400 で 200 に戻る。
        let mut rig = ramp_rig();
        rig.send(TransportCommand::SetLoop(true));
        rig.play(0);
        rig.read(100);
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        let out = left(&rig.read(500));
        assert_eq!(bits(&out), bits(&ramp(&[100..400, 200..400])));
    }

    #[test]
    fn a_range_change_while_playing_puts_the_prefetch_trigger_again() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.play(0);
        rig.read(300);
        rig.prefetcher.run_once().expect("the trigger from play");
        // 位置 300 が範囲の終わり (400) より前: 終点は 400、折り返し先は 200、折り返した後の終点も 400。
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        assert_eq!(rig.prefetcher.run_once(), Some(vec![300..400, 200..400]));
        // 消すと、終点は曲の終わり、折り返し先は頭。
        rig.send(TransportCommand::SetLoopRange(None));
        assert_eq!(rig.prefetcher.run_once(), Some(vec![300..48000, 0..48000]));
        // 位置 300 が範囲の終わり (200) 以降: 終点は曲の終わり、折り返し先は 100、折り返した後の終点は範囲の終わり (200)。
        // 終点 (`limit`) と折り返した後の終点 (`wrap_limit`) が別の値になるので、取り違えると見分けられる。
        rig.send(TransportCommand::SetLoopRange(Some((100, 200))));
        assert_eq!(rig.prefetcher.run_once(), Some(vec![300..48000, 100..200]));
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn a_loop_switch_while_playing_puts_the_prefetch_trigger_again() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        rig.play(0);
        rig.read(300);
        rig.prefetcher.run_once().expect("the trigger from play");
        // ループ再生をオンにすると、範囲が効いて、終点が 400 になる。
        rig.send(TransportCommand::SetLoop(true));
        assert_eq!(rig.prefetcher.run_once(), Some(vec![300..400, 200..400]));
        // オフにすると、範囲が効かなくなり、終点は曲の終わりで、折り返さない。
        rig.send(TransportCommand::SetLoop(false));
        assert_eq!(rig.prefetcher.run_once(), Some(vec![300..48000]));
    }

    #[test]
    fn clearing_the_play_range_while_playing_continues_by_the_loop_range_from_the_position() {
        let mut rig = ramp_rig();
        rig.send(TransportCommand::SetLoop(true));
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        rig.play_range(100, 600);
        rig.read(100);
        rig.send(TransportCommand::ClearPlayRange);
        assert!(rig.is_playing());
        assert_eq!(rig.position(), 200);
        // 位置が飛ばず、範囲選択の終わり (600) ではなく、ループ範囲の終わり (400) で戻る。
        let out = left(&rig.read(300));
        assert_eq!(bits(&out), bits(&ramp(&[200..400, 200..300])));
        assert!(rig.is_playing());
    }

    #[test]
    fn clearing_the_play_range_while_playing_puts_the_prefetch_trigger_again() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        rig.play_range(100, 600);
        rig.read(100);
        rig.prefetcher.run_once().expect("the trigger from play");
        rig.send(TransportCommand::ClearPlayRange);
        assert_eq!(rig.prefetcher.run_once(), Some(vec![200..400, 200..400]));
    }

    #[test]
    fn a_loop_switch_while_not_playing_puts_no_prefetch_trigger() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        assert_eq!(rig.prefetcher.run_once(), None);
    }

    #[test]
    fn a_range_change_while_not_playing_puts_no_prefetch_trigger() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        assert_eq!(rig.prefetcher.run_once(), None);
    }

    #[test]
    fn play_after_the_loop_range_end_prefetches_the_wrap_only_up_to_the_range_end() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.send(TransportCommand::SetLoopRange(Some((200, 400))));
        rig.play(500);
        // 位置 500 は範囲の終わり以降: 終点は曲の終わり。 折り返した後は範囲の終わり (400) までしか読まない。
        assert_eq!(rig.prefetcher.run_once(), Some(vec![500..48000, 200..400]));
    }

    #[test]
    fn t5_pause_keeps_position() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Pause);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 1024);
    }

    #[test]
    fn t6_resume_continues_and_stop_returns_to_last_play_start() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Pause);
        rig.play(1024);
        let out = left(&rig.read(1024));
        assert_eq!(out[0], 0.0156402587890625);
        rig.send(TransportCommand::Stop);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 1024);
    }

    #[test]
    fn reset_while_playing_stops_and_zeroes_position_and_play_start_in_one_message() {
        let mut rig = Rig::numbered();
        rig.play(1024);
        rig.read(512);
        assert!(rig.is_playing());
        assert_eq!(rig.position(), 1536);
        assert_eq!(rig.handle.play_start(), 1024);
        let before = rig.handle.processed_messages();

        rig.send(TransportCommand::Reset);

        assert_eq!(rig.handle.processed_messages(), before + 1);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 0);
        assert_eq!(rig.handle.play_start(), 0);
        // 範囲もなくなっている: 次の再生は範囲なしの終端まで続く。 リセット後の読み出しは無音
        assert!(all_zero(&rig.read(256)));
    }

    #[test]
    fn reset_while_paused_zeroes_position_and_play_start() {
        let mut rig = Rig::numbered();
        rig.play(2048);
        rig.read(256);
        rig.send(TransportCommand::Pause);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 2304);

        rig.send(TransportCommand::Reset);

        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 0);
        assert_eq!(rig.handle.play_start(), 0);
    }

    #[test]
    fn reset_while_stopped_zeroes_position_and_play_start() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::Seek(500));
        rig.play(700);
        rig.send(TransportCommand::Stop);
        assert_eq!(rig.position(), 700);
        assert_eq!(rig.handle.play_start(), 700);

        rig.send(TransportCommand::Reset);

        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 0);
        assert_eq!(rig.handle.play_start(), 0);
        // 次の「停止」は位置 0 に戻る (再生の開始位置が 0 のため)
        rig.send(TransportCommand::Stop);
        assert_eq!(rig.position(), 0);
    }

    #[test]
    fn reset_keeps_the_loop_setting_and_clears_the_range() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.play_range(100, 200);
        rig.read(50);

        rig.send(TransportCommand::Reset);
        // ループは入ったまま: 範囲なしで再生すると、終端で折り返して再生し続ける
        rig.play(0);
        let out = left(&rig.read(48256));

        assert!(rig.is_playing());
        assert_eq!(rig.position(), 256);
        assert_eq!(out.len(), 48256);
        // 範囲 [100, 200) は残っていない: 最初の 256 フレームは番号付きの信号がそのまま出る
        assert_eq!(out[255], 256.0 / 65536.0);
    }

    #[test]
    fn t8_play_from_start_when_position_was_at_end() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::Seek(48000));
        assert_eq!(rig.position(), 48000);
        rig.play(0);
        let out = left(&rig.read(256));
        assert_eq!(out[0], 0.0000152587890625);
        assert_eq!(rig.handle.play_start(), 0);
    }

    #[test]
    fn t9_last_frame_is_played_then_stops() {
        let mut rig = Rig::numbered();
        rig.play(47999);
        let out = left(&rig.read(256));
        assert_eq!(out[0], 0.732421875);
        assert!(all_zero(&out[1..]));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 48000);
    }

    #[test]
    fn t11_loop_toggle_applies_from_the_next_callback() {
        let mut on = Rig::numbered();
        on.play(47488);
        on.read(256);
        on.send(TransportCommand::SetLoop(true));
        let out = left(&on.read(512));
        assert_eq!(out[255], 0.732421875);
        assert_eq!(out[256], 0.0000152587890625);

        let mut off = Rig::numbered();
        off.send(TransportCommand::SetLoop(true));
        off.play(47488);
        off.read(256);
        off.send(TransportCommand::SetLoop(false));
        let out = left(&off.read(512));
        assert_eq!(out[255], 0.732421875);
        assert!(all_zero(&out[256..]));
        assert!(!off.is_playing());
    }

    #[test]
    fn t12_range_ending_at_project_end() {
        let mut stop = Rig::numbered();
        stop.play_range(36000, 48000);
        let out = left(&stop.read(12256));
        assert_eq!(out[0], 0.5493316650390625);
        assert_eq!(out[11999], 0.732421875);
        assert!(all_zero(&out[12000..]));
        assert!(!stop.is_playing());
        assert_eq!(stop.position(), 36000);

        let mut looped = Rig::numbered();
        looped.send(TransportCommand::SetLoop(true));
        looped.play_range(36000, 48000);
        let out = left(&looped.read(12256));
        assert_eq!(out[11999], 0.732421875);
        assert_eq!(out[12000], 0.5493316650390625);
    }

    #[test]
    fn t13b_range_starting_at_last_frame() {
        let mut rig = Rig::numbered();
        rig.play_range(47999, 48000);
        let out = left(&rig.read(256));
        assert_eq!(out[0], 0.732421875);
        assert!(all_zero(&out[1..]));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 47999);
    }

    #[test]
    fn t14a_rangeless_play_follows_the_latest_project_end() {
        let mut rig = Rig::numbered();
        rig.play(0);
        let mut out = left(&rig.read(1024));
        rig.swap(vec![numbered_track(), mono_track(2, vec![0.25; 96000])]);
        out.extend(left(&rig.read(95232)));
        assert_eq!(out[47999], 0.982421875);
        assert_eq!(out[48000], 0.25);
        assert_eq!(out[95999], 0.25);
        assert!(all_zero(&out[96000..]));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 96000);
    }

    #[test]
    fn t14b_range_play_keeps_b_when_the_project_end_grows() {
        let mut rig = Rig::numbered();
        rig.play_range(24000, 48000);
        let mut out = left(&rig.read(1024));
        rig.swap(vec![numbered_track(), mono_track(2, vec![0.25; 96000])]);
        out.extend(left(&rig.read(23232)));
        assert_eq!(out[23999], 0.982421875);
        assert!(all_zero(&out[24000..]));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 24000);
    }

    #[test]
    fn t14c_range_play_plays_silence_up_to_b_when_the_project_end_shrinks() {
        let mut rig = Rig::numbered();
        rig.play_range(36000, 48000);
        rig.read(1024);
        rig.swap(vec![mono_track(1, vec![0.5; 40000])]);
        // 元のフレーム 40000 以降 (通算 4000 以降) は終端を過ぎて無音。b = 48000 までは再生中のまま続く。
        let first = left(&rig.read(5000));
        assert_eq!(first[2975], 0.5);
        assert!(all_zero(&first[2976..]));
        assert!(rig.is_playing());
        rig.read(6232);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 36000);
    }

    #[test]
    fn t15a_seek_beyond_end_without_loop_stops_at_end() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Seek(72000));
        let out = left(&rig.read(256));
        assert!(all_zero(&out));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 48000);
    }

    #[test]
    fn t15b_seek_beyond_end_with_loop_continues_from_zero() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Seek(72000));
        let out = left(&rig.read(256));
        assert_eq!(out[0], 0.0000152587890625);
        assert!(rig.is_playing());
    }

    #[test]
    fn t15c_seek_exactly_at_end_is_the_same_as_beyond_end() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Seek(48000));
        let out = left(&rig.read(256));
        assert!(all_zero(&out));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 48000);
    }

    #[test]
    fn t15d_stop_after_seek_beyond_end_returns_to_the_clicked_frame() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Seek(72000));
        rig.read(256);
        rig.send(TransportCommand::Stop);
        assert_eq!(rig.position(), 72000);
    }

    #[test]
    fn t16b_one_frame_range_with_loop_repeats_the_frame() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::SetLoop(true));
        rig.play_range(24000, 24001);
        let out = left(&rig.read(3));
        assert_eq!(
            out,
            vec![0.3662261962890625, 0.3662261962890625, 0.3662261962890625]
        );
    }

    #[test]
    fn t18a_pause_while_not_playing_changes_nothing() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.send(TransportCommand::Pause);
        rig.send(TransportCommand::Pause);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 1024);
        rig.send(TransportCommand::Stop);
        assert_eq!(rig.position(), 0);
    }

    #[test]
    fn t18b_pause_while_stopped_keeps_position_and_play_start() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::Seek(2048));
        rig.send(TransportCommand::Pause);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 2048);
        rig.send(TransportCommand::Stop);
        assert_eq!(rig.position(), 0);
    }

    #[test]
    fn t20_seek_during_range_play_clears_the_range() {
        let mut rig = Rig::numbered();
        rig.play_range(24000, 36000);
        rig.read(1024);
        rig.send(TransportCommand::Seek(28800));
        let out = left(&rig.read(19456));
        assert_eq!(out[0], 0.4394683837890625);
        assert_eq!(out[7200], 0.5493316650390625);
        assert_eq!(out[19199], 0.732421875);
        assert!(all_zero(&out[19200..]));
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 48000);
    }

    // ---- 終端・範囲の終点・折り返しの即時判定 (そのコールバックの最後のフレームで達した場合) ----

    #[test]
    fn a_callback_ending_exactly_at_the_project_end_stops_in_that_callback() {
        let mut rig = Rig::numbered();
        rig.play(47744);
        let out = left(&rig.read_one_callback(256));
        assert_eq!(out[255], 0.732421875);
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 48000);
    }

    #[test]
    fn a_callback_ending_one_frame_before_the_project_end_keeps_playing() {
        let mut rig = Rig::numbered();
        rig.play(47744);
        rig.read_one_callback(255);
        assert!(rig.is_playing());
        assert_eq!(rig.position(), 47999);
    }

    #[test]
    fn a_callback_ending_exactly_at_the_range_end_returns_to_the_range_start_in_that_callback() {
        let mut stopped = Rig::numbered();
        stopped.play_range(24000, 36000);
        let out = left(&stopped.read_one_callback(12000));
        assert_eq!(out[11999], 0.54931640625);
        assert!(!stopped.is_playing());
        assert_eq!(stopped.position(), 24000);

        let mut before = Rig::numbered();
        before.play_range(24000, 36000);
        before.read_one_callback(11999);
        assert!(before.is_playing());
        assert_eq!(before.position(), 35999);
    }

    #[test]
    fn a_callback_ending_exactly_at_the_loop_end_wraps_in_that_callback() {
        let mut whole = Rig::numbered();
        whole.send(TransportCommand::SetLoop(true));
        whole.play(47744);
        whole.read_one_callback(256);
        assert!(whole.is_playing());
        assert_eq!(whole.position(), 0);

        let mut ranged = Rig::numbered();
        ranged.send(TransportCommand::SetLoop(true));
        ranged.play_range(24000, 36000);
        ranged.read_one_callback(12000);
        assert!(ranged.is_playing());
        assert_eq!(ranged.position(), 24000);
        let out = left(&ranged.read_one_callback(1));
        assert_eq!(out[0], 0.3662261962890625);
    }

    // ---- コマンドの扱い (表の補足) ----

    #[test]
    fn play_while_playing_is_ignored() {
        let mut rig = Rig::numbered();
        rig.play(0);
        rig.read(1024);
        rig.play(30000);
        assert_eq!(rig.position(), 1024);
        assert_eq!(rig.handle.play_start(), 0);
    }

    #[test]
    fn play_with_an_empty_range_is_ignored() {
        let mut rig = Rig::numbered();
        rig.send(TransportCommand::Play {
            range: Some((24000, 24000)),
            start: 24000,
        });
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 0);
    }

    #[test]
    fn commands_are_applied_at_the_next_callback() {
        let mut rig = Rig::numbered();
        rig.handle
            .send(TransportCommand::Play {
                range: None,
                start: 0,
            })
            .unwrap();
        assert!(!rig.is_playing());
        rig.read(1);
        assert!(rig.is_playing());
    }

    #[test]
    fn send_returns_the_command_when_the_queue_is_full() {
        let (_engine, handle) = Engine::new(
            48000,
            EngineConfig {
                command_capacity: 1,
                ..EngineConfig::default()
            },
        );
        assert_eq!(handle.send(TransportCommand::Pause), Ok(()));
        assert_eq!(
            handle.send(TransportCommand::Stop),
            Err(TransportCommand::Stop)
        );
    }

    // ---- コールバックの異常 ----

    #[test]
    fn callback_with_one_channel_outputs_silence_and_does_not_advance() {
        let mut rig = Rig::numbered();
        rig.play(0);
        let mut buffer = vec![1.0_f32; 256];
        rig.callback(&mut buffer, 1);
        assert!(all_zero(&buffer));
        assert_eq!(rig.position(), 0);
    }

    #[test]
    fn callback_over_the_frame_limit_outputs_silence() {
        let mut rig = Rig::numbered();
        rig.play(0);
        let out = rig.read_one_callback(16385);
        assert!(all_zero(&out));
        assert_eq!(rig.position(), 0);
    }

    // ---- 開き直しのための状態の取り出しと復元 ----

    #[test]
    fn transport_state_is_the_state_after_the_queued_commands_are_applied() {
        let mut rig = Rig::numbered();
        rig.handle
            .send(TransportCommand::Play {
                range: Some((24000, 36000)),
                start: 24000,
            })
            .unwrap();
        rig.handle.send(TransportCommand::SetLoop(true)).unwrap();
        // 取り込む前は、何も変わっていない
        assert_eq!(rig.engine.transport_state(), TransportState::default());
        rig.apply_pending();
        assert_eq!(
            rig.engine.transport_state(),
            TransportState {
                playing: true,
                position: 24000,
                play_start: 24000,
                range: Some((24000, 36000)),
                looping: true,
                loop_range: None,
            }
        );
    }

    #[test]
    fn restore_transport_resumes_from_the_given_position_inside_the_given_range() {
        let mut rig = Rig::numbered();
        rig.engine.restore_transport(TransportState {
            playing: true,
            position: 30000,
            play_start: 24000,
            range: Some((24000, 36000)),
            looping: false,
            loop_range: None,
        });
        // UI から読める値にもすぐ反映される
        assert!(rig.is_playing());
        assert_eq!(rig.position(), 30000);
        assert_eq!(rig.handle.play_start(), 24000);
        let out = left(&rig.read(6000 + 256));
        // フレーム 30000 の番号付きの信号は 30001 ÷ 65536、範囲の最後のフレーム 35999 は 36000 ÷ 65536
        assert_eq!(out[0], 0.4577789306640625);
        assert_eq!(out[5999], 0.54931640625);
        assert!(all_zero(&out[6000..]));
        // 範囲の終点に達して止まり、再生位置は範囲の始点 (復元した範囲を使っている)
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 24000);
    }

    #[test]
    fn restore_transport_keeps_the_loop_setting_it_was_given() {
        let mut rig = Rig::numbered();
        rig.engine.restore_transport(TransportState {
            playing: true,
            position: 47744,
            play_start: 0,
            range: None,
            looping: true,
            loop_range: None,
        });
        let out = left(&rig.read(512));
        // 終端 48000 で 0 に折り返す
        assert_eq!(out[255], 0.732421875);
        assert_eq!(out[256], 0.0000152587890625);
        assert!(rig.is_playing());
    }

    #[test]
    fn restore_transport_brings_the_loop_range_back_and_plays_by_it() {
        let mut rig = ramp_rig();
        let state = TransportState {
            playing: true,
            position: 350,
            play_start: 0,
            range: None,
            looping: true,
            loop_range: Some((200, 400)),
        };
        rig.engine.restore_transport(state);
        assert_eq!(rig.engine.transport_state(), state);
        // 先読みのきっかけも、復元したループ範囲の終点・折り返し先で置かれる。
        rig.apply_pending();
        assert_eq!(rig.prefetcher.run_once(), Some(vec![350..400, 200..400]));
        let out = left(&rig.read(100));
        assert_eq!(bits(&out), bits(&ramp(&[350..400, 200..250])));
        assert!(rig.is_playing());
    }

    #[test]
    fn restore_transport_while_stopped_sets_the_position_and_the_play_start() {
        let mut rig = Rig::numbered();
        rig.engine.restore_transport(TransportState {
            playing: false,
            position: 1000,
            play_start: 500,
            range: None,
            looping: false,
            loop_range: None,
        });
        assert!(!rig.is_playing());
        assert_eq!(rig.position(), 1000);
        assert_eq!(rig.handle.play_start(), 500);
        rig.send(TransportCommand::Stop);
        assert_eq!(rig.position(), 500);
    }

    #[test]
    fn processed_messages_counts_what_the_callback_has_taken_in() {
        let mut rig = Rig::numbered();
        let before = rig.handle.processed_messages();
        rig.handle
            .send(TransportCommand::Play {
                range: None,
                start: 0,
            })
            .unwrap();
        rig.handle.send(TransportCommand::SetLoop(true)).unwrap();
        // 送っただけでは増えない
        assert_eq!(rig.handle.processed_messages(), before);
        rig.apply_pending();
        assert_eq!(rig.handle.processed_messages(), before + 2);
        // 取り込むものがないコールバックでは増えない
        rig.read(256);
        assert_eq!(rig.handle.processed_messages(), before + 2);
    }

    #[test]
    fn processed_messages_counts_resampler_deliveries_too() {
        let mut rig = Rig::numbered();
        let before = rig.handle.processed_messages();
        let other = track(2, vec![0.5; 44100], 1, 44100);
        rig.deliver(&other, true, true);
        assert_eq!(rig.handle.processed_messages(), before + 1);
    }

    #[test]
    fn callback_at_the_frame_limit_plays() {
        let mut rig = Rig::numbered();
        rig.play(0);
        let out = left(&rig.read_one_callback(16384));
        assert_eq!(out[0], 0.0000152587890625);
        assert_eq!(out[16383], 0.25);
        assert!(rig.is_playing());
    }
}

#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod live_switch_tests;
#[cfg(test)]
mod mix_tests;
#[cfg(test)]
mod realtime_tests;
#[cfg(test)]
mod resample_tests;
#[cfg(test)]
mod segment_list_tests;
