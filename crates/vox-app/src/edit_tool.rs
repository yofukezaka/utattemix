//! 編集ツールの共通の形。 押す・動かす・離す・取り消しで行う 1 つの操作を `EditTool` で定義し、共通の
//! 状態機械 `ToolMachine` が動かす。
//!
//! 状態は「待機」「押した (まだクリックかドラッグか決まらない)」「ドラッグ中」。 押した位置からの距離
//! (測り方と閾値は定義が持つ) が一度でも閾値以上になった時点でドラッグとし、離すまでドラッグとする。
//! 閾値が 0 の定義は、距離が 0 より大きくなった時点でドラッグとする。
//! トランザクションを使う定義は、ドラッグになった最初の動きで `ToolMachine` が `begin_transaction` を呼び、
//! 離す・取り消し (`CancelKind::Commit`) で、始めていれば `commit_transaction` を呼ぶ。 クリックでは始めない。
//!
//! 押したときの当たり判定は呼ぶ側が済ませてから `ToolEvent::Press` を渡す。

use eframe::egui::Pos2;
use vox_core::Session;

/// どの状態機械も始めていないトランザクションが最中なら、確定する。 ウィンドウを閉じる要求のとき、
/// 保存に続く操作を確かめるとき、`書き出す…` を押したときに、状態機械の取り消し (`CancelKind::Commit`)
/// のあとに呼ぶ。 トランザクションを始めるのは `ToolMachine` だけなので、本番では何も確定しない
/// (いずれかの状態機械の外で始まったトランザクションを残さない保険)。
pub fn commit_open_transaction(session: &mut Session) {
    session.commit_transaction();
}

/// 状態機械の状態。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolState {
    /// 何も押していない。
    Idle,
    /// 押した。 まだクリックかドラッグか決まらない。
    Pressed { press: Pos2 },
    /// ドラッグ中。
    Dragging { press: Pos2 },
}

/// 取り消しの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelKind {
    /// その時点の値で確定する (フォーカスを失った、次の押下、閉じる要求、保存に続く操作を確かめるとき、
    /// `書き出す…` を押したとき)。
    Commit,
    /// 確定せずに捨てる (ドキュメントの差し替え。 vox-core がトランザクションを捨てる)。
    Discard,
}

/// 状態機械に渡す出来事。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolEvent {
    Press(Pos2),
    Move(Pos2),
    Release(Pos2),
    Cancel(CancelKind),
}

/// 押す・動かす・離すで行う 1 つの操作の定義。
pub trait EditTool {
    /// その操作が触る、`Session` のほかのもの (`TimelineState` など)。
    type Env<'a>;

    /// クリックとドラッグを分ける閾値 (px)。 0.0 なら、少しでも動けばドラッグ。
    /// `threshold` と `distance` は env を受け取らない。 領域の左端のような値が要るときは、座標に織り込んで
    /// (`Pos2` をその領域の座標にして) 渡すこと。
    fn threshold(&self) -> f64;

    /// 押した位置からの距離。 水平・垂直・両方のどれで測るかを定義が決める。 水平 4 px の操作のように
    /// 閾値の境目で距離が決まるときは、2 つの x を `f64` にしてから引く
    /// (`(f64::from(now.x) - f64::from(press.x)).abs()`)。 `f32` で引くと、丸めで境目がずれうる。
    fn distance(&self, press: Pos2, now: Pos2) -> f64;

    /// 真なら、ドラッグになった最初の動きで `ToolMachine` がトランザクションを始め、離す・取り消し
    /// (`CancelKind::Commit`) で確定する。 確定するかは、始めたかどうかで決める (ここは問い直さない)。
    fn uses_transaction(&self) -> bool;

    /// 押した (`Idle` で `Press` を受けた)。 押した時点の値 (つまみの表示開始時刻など) はここで取る。
    /// `Idle` 以外での `Press` は無視し、ここも呼ばない。
    fn on_press(&mut self, _session: &mut Session, _env: &mut Self::Env<'_>, _press: Pos2) {}

    /// ドラッグを始められるか (トランザクションの対象がドキュメントにあるかなど)。 ドラッグを始める直前に
    /// 呼ぶ (始める値を取っておいてよい)。 偽なら、ドラッグにせず、次の動きでもう一度尋ねる。
    /// ドラッグになる距離に届いたあとで偽のまま離した場合は、クリックにもドラッグにもならず、何も起こらない。
    fn can_begin(&mut self, _session: &Session, _env: &Self::Env<'_>) -> bool {
        true
    }

    /// ドラッグの最中の動き (ドラッグになった最初の動きと、離す直前の「離した位置まで動かす」を含む)。
    fn on_drag(&mut self, session: &mut Session, env: &mut Self::Env<'_>, press: Pos2, now: Pos2);

    /// ドラッグにならずに離した。
    fn on_click(&mut self, session: &mut Session, env: &mut Self::Env<'_>, press: Pos2);

    /// ドラッグを離した (`on_drag` とトランザクションの確定の後)。
    fn on_drag_end(
        &mut self,
        _session: &mut Session,
        _env: &mut Self::Env<'_>,
        _press: Pos2,
        _release: Pos2,
    ) {
    }

    /// 取り消した (トランザクションの確定の後)。 `was` は取り消す前の状態。
    fn on_cancel(
        &mut self,
        _session: &mut Session,
        _env: &mut Self::Env<'_>,
        _was: ToolState,
        _kind: CancelKind,
    ) {
    }
}

/// `EditTool` を動かす状態機械。
pub struct ToolMachine<T: EditTool> {
    tool: T,
    state: ToolState,
    /// 押してから、距離が一度でもドラッグになる条件を満たしたか (離すまで変わらない)。
    exceeded: bool,
    /// この押しで、`ToolMachine` がトランザクションを始めたか。 確定するかはこれで決める。
    began: bool,
}

impl<T: EditTool> ToolMachine<T> {
    pub fn new(tool: T) -> Self {
        Self {
            tool,
            state: ToolState::Idle,
            exceeded: false,
            began: false,
        }
    }

    /// 今の状態。 操作の最中か (`Idle` でないか) は、ツールの旗でなくこの状態で判定する (ドラッグを始められずに離した
    /// 場合も、状態は `Idle` に戻る)。
    pub fn state(&self) -> ToolState {
        self.state
    }

    /// 定義 (読むだけ)。
    pub fn tool(&self) -> &T {
        &self.tool
    }

    pub fn tool_mut(&mut self) -> &mut T {
        &mut self.tool
    }

    /// 出来事を 1 つ処理する。
    pub fn handle(&mut self, session: &mut Session, env: &mut T::Env<'_>, event: ToolEvent) {
        match (self.state, event) {
            (ToolState::Idle, ToolEvent::Press(press)) => {
                self.state = ToolState::Pressed { press };
                self.exceeded = false;
                self.began = false;
                self.tool.on_press(session, env, press);
            }
            // 待機中の動き・離す・取り消しは何もしない。 2 回目の押下も無視する
            (ToolState::Idle, _) | (_, ToolEvent::Press(_)) => {}
            (ToolState::Pressed { press }, ToolEvent::Move(now)) => {
                if self.reaches_drag(press, now) && self.try_begin(session, env) {
                    self.state = ToolState::Dragging { press };
                    self.tool.on_drag(session, env, press, now);
                }
            }
            (ToolState::Pressed { press }, ToolEvent::Release(now)) => {
                let reached = self.reaches_drag(press, now);
                self.state = ToolState::Idle;
                if !reached {
                    self.tool.on_click(session, env, press);
                } else if self.try_begin(session, env) {
                    // 離した位置まで動かしてから、確定して終える
                    self.finish_drag(session, env, press, now);
                }
                // 距離が届いたのに始められなかった離しは、クリックにもドラッグにもしない
            }
            (ToolState::Pressed { .. }, ToolEvent::Cancel(kind)) => {
                let was = self.state;
                self.state = ToolState::Idle;
                self.tool.on_cancel(session, env, was, kind);
            }
            (ToolState::Dragging { press }, ToolEvent::Move(now)) => {
                self.tool.on_drag(session, env, press, now);
            }
            (ToolState::Dragging { press }, ToolEvent::Release(now)) => {
                self.state = ToolState::Idle;
                self.finish_drag(session, env, press, now);
            }
            (ToolState::Dragging { .. }, ToolEvent::Cancel(kind)) => {
                let was = self.state;
                self.state = ToolState::Idle;
                // 確定しない取り消し (ドキュメントの差し替え) では、vox-core がトランザクションを捨てる
                if kind == CancelKind::Commit {
                    self.commit_if_begun(session);
                } else {
                    self.began = false;
                }
                self.tool.on_cancel(session, env, was, kind);
            }
        }
    }

    /// 押した位置から `now` までの距離がドラッグになる条件を満たすか。 一度満たしたら、離すまで満たし続ける。
    fn reaches_drag(&mut self, press: Pos2, now: Pos2) -> bool {
        let distance = self.tool.distance(press, now);
        let threshold = self.tool.threshold();
        let reached = if threshold > 0.0 {
            distance >= threshold
        } else {
            distance > 0.0
        };
        self.exceeded |= reached;
        self.exceeded
    }

    /// ドラッグを始める。 始められる (`can_begin`) うえに、トランザクションを使う定義ならトランザクションを
    /// 始められたとき真。
    fn try_begin(&mut self, session: &mut Session, env: &mut T::Env<'_>) -> bool {
        if !self.tool.can_begin(session, env) {
            return false;
        }
        if self.tool.uses_transaction() {
            if !session.begin_transaction() {
                return false;
            }
            self.began = true;
        }
        true
    }

    /// この押しで始めたトランザクションがあれば確定する。 始めていなければ、ほかのトランザクションを含め、
    /// 何も確定しない。
    fn commit_if_begun(&mut self, session: &mut Session) {
        if self.began {
            self.began = false;
            session.commit_transaction();
        }
    }

    /// 離した位置まで動かし、トランザクションを確定して、ドラッグを終える。
    fn finish_drag(
        &mut self,
        session: &mut Session,
        env: &mut T::Env<'_>,
        press: Pos2,
        release: Pos2,
    ) {
        self.tool.on_drag(session, env, press, release);
        self.commit_if_begun(session);
        self.tool.on_drag_end(session, env, press, release);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use vox_core::{
        AudioFormat, Command, DecodeError, DecodeSink, Decoder, FakeOutput, ReadSeek,
        SessionConfig, TrackId, TrackRole, fake_device,
    };

    use super::*;

    // ---- 準備 ----

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// 一時フォルダ。 捨てるときに消す。
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> TempDir {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "utattemix-edit-tool-{}-{}",
                std::process::id(),
                n
            ));
            std::fs::create_dir_all(&path).expect("一時フォルダを作れる");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// ファイルの中身を読まず、44100 Hz のモノラルの 4 サンプルを渡す。
    struct StubDecoder;

    impl Decoder for StubDecoder {
        fn decode(
            &self,
            _src: &mut dyn ReadSeek,
            len: u64,
            sink: &mut dyn DecodeSink,
        ) -> Result<AudioFormat, DecodeError> {
            let format = AudioFormat {
                sample_rate: 44100,
                channels: 1,
            };
            sink.format(format)?;
            sink.samples(&[0.0, 0.5], len / 2)?;
            sink.samples(&[-1.0, 0.25], len)?;
            Ok(format)
        }
    }

    /// 1 つのトラックを読み込んだセッション。
    fn loaded_session(tmp: &TempDir) -> Session {
        let config = SessionConfig {
            cache_dir: tmp.path.join("cache"),
            decoder: Arc::new(StubDecoder),
            output: Arc::new(FakeOutput::new(vec![fake_device("Speakers (Test)", true)])),
            settings_dir: tmp.path.join("settings"),
            auto_analyze: false,
            ..SessionConfig::default()
        };
        let mut session = Session::new(config);
        let file = tmp.path.join("stub.wav");
        std::fs::write(&file, b"stub").expect("ファイルを書ける");
        session.start_load(TrackRole::CoverVocal, file);
        let deadline = Instant::now() + Duration::from_secs(30);
        while session.has_running_jobs() {
            session.poll();
            assert!(Instant::now() < deadline, "読み込みが終わらない");
            std::thread::yield_now();
        }
        session.poll();
        assert_eq!(session.document().tracks().len(), 1);
        session
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Axis {
        Horizontal,
        Vertical,
    }

    /// 呼び出しの記録。
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Call {
        Drag(Pos2, Pos2),
        Click(Pos2),
        DragEnd(Pos2, Pos2),
        Cancel(ToolState, CancelKind),
    }

    /// テスト用の編集ツール。 呼び出しを記録する。 トランザクションを使うときは、`on_drag` で
    /// `volume_db` を 1 つ目のトラックの音量にする。
    struct ProbeTool {
        axis: Axis,
        threshold: f64,
        uses_transaction: bool,
        can_begin: bool,
        track: TrackId,
        volume_db: f64,
        begin_asked: u32,
        presses: Vec<Pos2>,
        calls: Vec<Call>,
    }

    impl ProbeTool {
        /// 水平に測り、閾値 4 px。
        fn horizontal() -> Self {
            ProbeTool {
                axis: Axis::Horizontal,
                threshold: 4.0,
                uses_transaction: false,
                can_begin: true,
                track: TrackId(1),
                volume_db: 0.0,
                begin_asked: 0,
                presses: Vec::new(),
                calls: Vec::new(),
            }
        }

        /// 垂直に測り、閾値 4 px。
        fn vertical() -> Self {
            ProbeTool {
                axis: Axis::Vertical,
                ..Self::horizontal()
            }
        }

        /// 水平に測り、閾値 0。
        fn zero() -> Self {
            ProbeTool {
                threshold: 0.0,
                ..Self::horizontal()
            }
        }

        fn transactional(mut self) -> Self {
            self.uses_transaction = true;
            self
        }

        fn count(&self, matches: impl Fn(&Call) -> bool) -> usize {
            self.calls.iter().filter(|call| matches(call)).count()
        }

        fn clicks(&self) -> usize {
            self.count(|call| matches!(call, Call::Click(_)))
        }

        fn drags(&self) -> usize {
            self.count(|call| matches!(call, Call::Drag(..)))
        }

        fn drag_ends(&self) -> usize {
            self.count(|call| matches!(call, Call::DragEnd(..)))
        }
    }

    impl EditTool for ProbeTool {
        type Env<'a> = ();

        fn threshold(&self) -> f64 {
            self.threshold
        }

        fn distance(&self, press: Pos2, now: Pos2) -> f64 {
            match self.axis {
                Axis::Horizontal => (f64::from(now.x) - f64::from(press.x)).abs(),
                Axis::Vertical => (f64::from(now.y) - f64::from(press.y)).abs(),
            }
        }

        fn uses_transaction(&self) -> bool {
            self.uses_transaction
        }

        fn on_press(&mut self, _session: &mut Session, _env: &mut (), press: Pos2) {
            self.presses.push(press);
        }

        fn can_begin(&mut self, _session: &Session, _env: &()) -> bool {
            self.begin_asked += 1;
            self.can_begin
        }

        fn on_drag(&mut self, session: &mut Session, _env: &mut (), press: Pos2, now: Pos2) {
            self.calls.push(Call::Drag(press, now));
            if self.uses_transaction {
                session.update_transaction(Command::SetVolume {
                    track: self.track,
                    db: self.volume_db,
                });
            }
        }

        fn on_click(&mut self, _session: &mut Session, _env: &mut (), press: Pos2) {
            self.calls.push(Call::Click(press));
        }

        fn on_drag_end(
            &mut self,
            _session: &mut Session,
            _env: &mut (),
            press: Pos2,
            release: Pos2,
        ) {
            self.calls.push(Call::DragEnd(press, release));
        }

        fn on_cancel(
            &mut self,
            _session: &mut Session,
            _env: &mut (),
            was: ToolState,
            kind: CancelKind,
        ) {
            self.calls.push(Call::Cancel(was, kind));
        }
    }

    /// 1 つのトラックを読み込んだセッションと、そのセッションで `ProbeTool` を動かす状態機械。
    /// フィールドは、セッションが一時フォルダより先に捨てられる順に並べる。
    struct Rig {
        session: Session,
        machine: ToolMachine<ProbeTool>,
        _tmp: TempDir,
    }

    impl Rig {
        fn new(tool: ProbeTool) -> Rig {
            let tmp = TempDir::new();
            let session = loaded_session(&tmp);
            Rig {
                session,
                machine: ToolMachine::new(tool),
                _tmp: tmp,
            }
        }

        fn send(&mut self, event: ToolEvent) {
            self.machine.handle(&mut self.session, &mut (), event);
        }

        fn press(&mut self, x: f32, y: f32) {
            self.send(ToolEvent::Press(pos(x, y)));
        }

        fn move_to(&mut self, x: f32, y: f32) {
            self.send(ToolEvent::Move(pos(x, y)));
        }

        fn release(&mut self, x: f32, y: f32) {
            self.send(ToolEvent::Release(pos(x, y)));
        }

        fn tool(&self) -> &ProbeTool {
            self.machine.tool()
        }

        fn volume(&self) -> f64 {
            self.session.document().tracks()[0].volume_db
        }
    }

    fn pos(x: f32, y: f32) -> Pos2 {
        Pos2::new(x, y)
    }

    fn dragging(x: f32, y: f32) -> ToolState {
        ToolState::Dragging { press: pos(x, y) }
    }

    fn pressed(x: f32, y: f32) -> ToolState {
        ToolState::Pressed { press: pos(x, y) }
    }

    // ---- G1: クリックとドラッグの分かれ目 ----

    #[test]
    fn g1_three_pixels_is_a_click_and_four_is_a_drag() {
        // 右へ 3 px (103) は、動かして離してもクリック
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.move_to(103.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.release(103.0, 50.0);
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);

        // 右へ 4 px (104) はドラッグ
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.move_to(104.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        assert_eq!(
            rig.tool().calls,
            vec![Call::Drag(pos(100.0, 50.0), pos(104.0, 50.0))]
        );

        // 左へ 3 px (97) はクリック、4 px (96) はドラッグ
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.move_to(97.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.release(97.0, 50.0);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);

        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.move_to(96.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        assert_eq!(
            rig.tool().calls,
            vec![Call::Drag(pos(100.0, 50.0), pos(96.0, 50.0))]
        );
    }

    #[test]
    fn g1_a_drag_stays_a_drag_after_returning() {
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.move_to(104.0, 50.0);
        rig.move_to(100.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        rig.release(100.0, 50.0);
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(rig.tool().clicks(), 0);
        assert_eq!(rig.tool().drag_ends(), 1);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(104.0, 50.0)),
                Call::Drag(pos(100.0, 50.0), pos(100.0, 50.0)),
                Call::Drag(pos(100.0, 50.0), pos(100.0, 50.0)),
                Call::DragEnd(pos(100.0, 50.0), pos(100.0, 50.0)),
            ]
        );
    }

    #[test]
    fn g1_a_drag_stays_a_drag_when_released_nearer_than_the_threshold_but_not_at_the_press() {
        // 100 で押し、104 (4 px) を経て 102 (2 px) で離す。 押した位置には戻らないが、閾値の内側
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.move_to(104.0, 50.0);
        rig.move_to(102.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        rig.release(102.0, 50.0);
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(rig.tool().clicks(), 0);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(104.0, 50.0)),
                Call::Drag(pos(100.0, 50.0), pos(102.0, 50.0)),
                Call::Drag(pos(100.0, 50.0), pos(102.0, 50.0)),
                Call::DragEnd(pos(100.0, 50.0), pos(102.0, 50.0)),
            ]
        );
    }

    #[test]
    fn g1_release_alone_counts_as_a_move() {
        // 動きのイベントがなくても、離した位置が 4 px 以上ならドラッグ
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.release(104.0, 50.0);
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(rig.tool().clicks(), 0);
        assert_eq!(rig.tool().drags(), 1);
        assert_eq!(rig.tool().drag_ends(), 1);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(104.0, 50.0)),
                Call::DragEnd(pos(100.0, 50.0), pos(104.0, 50.0)),
            ]
        );

        // 3 px ならクリック
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.release(103.0, 50.0);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);
    }

    #[test]
    fn idle_ignores_move_release_and_cancel() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        rig.move_to(110.0, 50.0);
        rig.release(110.0, 50.0);
        rig.send(ToolEvent::Cancel(CancelKind::Commit));
        rig.send(ToolEvent::Cancel(CancelKind::Discard));
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(rig.tool().calls, vec![]);
        assert!(!rig.session.in_transaction());
    }

    // ---- G12: 距離の測り方と閾値は定義が持つ ----

    #[test]
    fn g12_the_vertical_tool_measures_only_the_vertical_distance() {
        // 垂直に 3 px はクリック
        let mut rig = Rig::new(ProbeTool::vertical());
        rig.press(100.0, 50.0);
        rig.move_to(100.0, 53.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.release(100.0, 53.0);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);

        // 垂直に 4 px はドラッグ (上向きも同じ)
        for y in [54.0, 46.0] {
            let mut rig = Rig::new(ProbeTool::vertical());
            rig.press(100.0, 50.0);
            rig.move_to(100.0, y);
            assert_eq!(rig.machine.state(), dragging(100.0, 50.0), "y {y}");
        }

        // 水平に 200 px だけ動いて離してもクリック
        let mut rig = Rig::new(ProbeTool::vertical());
        rig.press(100.0, 50.0);
        rig.move_to(300.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.release(300.0, 50.0);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);
    }

    #[test]
    fn a_zero_threshold_tool_drags_on_any_movement() {
        // 動かさずに離す (0 px) はクリック
        let mut rig = Rig::new(ProbeTool::zero());
        rig.press(100.0, 50.0);
        rig.move_to(100.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.release(100.0, 50.0);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);

        // 1 px 動かすとドラッグ (左も同じ)
        for x in [101.0, 99.0] {
            let mut rig = Rig::new(ProbeTool::zero());
            rig.press(100.0, 50.0);
            rig.move_to(x, 50.0);
            assert_eq!(rig.machine.state(), dragging(100.0, 50.0), "x {x}");
            assert_eq!(
                rig.tool().calls,
                vec![Call::Drag(pos(100.0, 50.0), pos(x, 50.0))]
            );
        }

        // 離した位置だけが 1 px 離れていてもドラッグ
        let mut rig = Rig::new(ProbeTool::zero());
        rig.press(100.0, 50.0);
        rig.release(101.0, 50.0);
        assert_eq!(rig.tool().clicks(), 0);
        assert_eq!(rig.tool().drag_ends(), 1);

        // 垂直だけの動きは、水平に測る定義ではドラッグにならない
        let mut rig = Rig::new(ProbeTool::zero());
        rig.press(100.0, 50.0);
        rig.move_to(100.0, 80.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
    }

    // ---- G2: トランザクション ----

    #[test]
    fn g2_a_click_does_not_begin_a_transaction() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        rig.press(100.0, 50.0);
        assert!(!rig.session.in_transaction());
        rig.move_to(103.0, 50.0);
        assert!(!rig.session.in_transaction());
        rig.release(103.0, 50.0);
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);
        assert_eq!(rig.session.history_len(), history);
    }

    #[test]
    fn g2_the_first_dragging_move_begins_and_release_commits_one_history_entry() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        assert_eq!(rig.volume(), 0.0);
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(103.0, 50.0);
        assert!(!rig.session.in_transaction(), "3 px ではまだ始めない");
        rig.move_to(104.0, 50.0);
        assert!(rig.session.in_transaction(), "4 px で始める");
        assert_eq!(rig.volume(), -6.0, "仮の版に入っている");
        assert_eq!(rig.session.history_len(), history, "確定前は積まない");

        // 離した位置まで動かしてから確定する
        rig.machine.tool_mut().volume_db = -12.0;
        rig.release(110.0, 50.0);
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history + 1);
        assert_eq!(rig.volume(), -12.0);
        assert_eq!(rig.machine.state(), ToolState::Idle);
    }

    #[test]
    fn g2_a_drag_back_to_the_starting_value_adds_no_history() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert_eq!(rig.volume(), -6.0);
        // 最後の動きで元の値に戻して離す
        rig.machine.tool_mut().volume_db = 0.0;
        rig.release(100.0, 50.0);
        assert_eq!(rig.volume(), 0.0);
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history);
    }

    #[test]
    fn a_tool_without_a_transaction_never_touches_it() {
        let mut rig = Rig::new(ProbeTool::horizontal());
        let history = rig.session.history_len();
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert!(!rig.session.in_transaction());
        rig.send(ToolEvent::Cancel(CancelKind::Commit));
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(110.0, 50.0)),
                Call::Cancel(dragging(100.0, 50.0), CancelKind::Commit),
            ]
        );
    }

    // ---- 取り消し ----

    #[test]
    fn cancel_commit_commits_the_transaction_and_cancel_discard_leaves_it() {
        // Commit: その時点の値で確定する
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert!(rig.session.in_transaction());
        rig.send(ToolEvent::Cancel(CancelKind::Commit));
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history + 1);
        assert_eq!(rig.volume(), -6.0);
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(110.0, 50.0)),
                Call::Cancel(dragging(100.0, 50.0), CancelKind::Commit),
            ]
        );
        // そのあとの離すは何も起こさない
        rig.release(120.0, 50.0);
        assert_eq!(rig.tool().calls.len(), 2);

        // Discard: ToolMachine は確定しない (vox-core が差し替えで捨てる)
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        rig.send(ToolEvent::Cancel(CancelKind::Discard));
        assert!(rig.session.in_transaction(), "確定も破棄もしない");
        assert_eq!(rig.session.history_len(), history);
        assert_eq!(rig.machine.state(), ToolState::Idle);
        assert_eq!(
            rig.tool().calls.last(),
            Some(&Call::Cancel(dragging(100.0, 50.0), CancelKind::Discard))
        );
        rig.session.discard_transaction();
    }

    #[test]
    fn cancel_commit_with_an_unchanged_value_adds_no_history_and_skips_drag_end() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        // 値は 0.0 のまま (既定)
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert!(rig.session.in_transaction());
        rig.send(ToolEvent::Cancel(CancelKind::Commit));
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history);
        assert_eq!(rig.volume(), 0.0);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(110.0, 50.0)),
                Call::Cancel(dragging(100.0, 50.0), CancelKind::Commit),
            ]
        );
        assert_eq!(rig.tool().drag_ends(), 0);
    }

    #[test]
    fn cancel_while_pressed_applies_nothing() {
        for kind in [CancelKind::Commit, CancelKind::Discard] {
            let mut rig = Rig::new(ProbeTool::horizontal().transactional());
            let history = rig.session.history_len();
            rig.press(100.0, 50.0);
            rig.move_to(102.0, 50.0);
            rig.send(ToolEvent::Cancel(kind));
            assert_eq!(rig.machine.state(), ToolState::Idle);
            assert_eq!(rig.tool().clicks(), 0, "{kind:?}");
            assert_eq!(
                rig.tool().calls,
                vec![Call::Cancel(pressed(100.0, 50.0), kind)]
            );
            assert!(!rig.session.in_transaction());
            assert_eq!(rig.session.history_len(), history);
            // そのあとの離すは何も起こさない
            rig.release(102.0, 50.0);
            assert_eq!(rig.tool().calls.len(), 1);
        }
    }

    // ---- ドラッグを始められないとき ----

    #[test]
    fn can_begin_false_keeps_the_tool_pressed_and_asks_again() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        rig.machine.tool_mut().can_begin = false;
        rig.press(100.0, 50.0);
        rig.move_to(103.0, 50.0);
        assert_eq!(rig.tool().begin_asked, 0, "閾値に届くまでは尋ねない");
        rig.move_to(110.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        assert_eq!(rig.tool().begin_asked, 1);
        rig.move_to(120.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        assert_eq!(rig.tool().begin_asked, 2);
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.tool().calls, vec![]);

        // 始められるようになった次の動きでドラッグになる
        rig.machine.tool_mut().can_begin = true;
        rig.move_to(130.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        assert!(rig.session.in_transaction());
        assert_eq!(
            rig.tool().calls,
            vec![Call::Drag(pos(100.0, 50.0), pos(130.0, 50.0))]
        );
        rig.release(130.0, 50.0);
        assert!(!rig.session.in_transaction());
    }

    #[test]
    fn releasing_after_a_drag_that_could_not_begin_is_neither_a_click_nor_a_drag() {
        // 閾値に届いたあとで始められないまま離すと、何も起こらない (距離が閾値に戻っていても同じ)
        for release_x in [110.0, 100.0] {
            let mut rig = Rig::new(ProbeTool::horizontal().transactional());
            rig.machine.tool_mut().can_begin = false;
            rig.press(100.0, 50.0);
            rig.move_to(110.0, 50.0);
            rig.release(release_x, 50.0);
            assert_eq!(rig.machine.state(), ToolState::Idle, "x {release_x}");
            assert_eq!(rig.tool().calls, vec![], "x {release_x}");
            assert!(!rig.session.in_transaction());
        }

        // 閾値に届かないまま離せば、始められなくてもクリック
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        rig.machine.tool_mut().can_begin = false;
        rig.press(100.0, 50.0);
        rig.release(103.0, 50.0);
        assert_eq!(rig.tool().calls, vec![Call::Click(pos(100.0, 50.0))]);

        // 動きのイベントがなく、離した位置だけが閾値以上の場合も、何も起こらない
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        rig.machine.tool_mut().can_begin = false;
        rig.press(100.0, 50.0);
        rig.release(104.0, 50.0);
        assert_eq!(rig.tool().calls, vec![]);
        assert_eq!(rig.machine.state(), ToolState::Idle);
    }

    #[test]
    fn a_drag_cannot_begin_while_another_transaction_is_open() {
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        assert!(rig.session.begin_transaction());
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        assert_eq!(rig.tool().calls, vec![], "ほかのトランザクションを変えない");
        assert_eq!(rig.volume(), 0.0);
        rig.release(110.0, 50.0);
        assert_eq!(rig.tool().calls, vec![]);
        assert!(
            rig.session.in_transaction(),
            "ほかのトランザクションを確定しない"
        );
        rig.session.discard_transaction();
    }

    // ---- 押した時点のフックと、確定の判断 ----

    #[test]
    fn on_press_is_called_once_per_press_from_idle_only() {
        let mut rig = Rig::new(ProbeTool::horizontal());
        assert_eq!(rig.tool().presses, vec![]);
        rig.press(100.0, 50.0);
        assert_eq!(rig.tool().presses, vec![pos(100.0, 50.0)]);
        // Pressed での 2 回目の押下では呼ばない
        rig.press(200.0, 80.0);
        assert_eq!(rig.tool().presses, vec![pos(100.0, 50.0)]);
        // Dragging での押下でも呼ばない
        rig.move_to(104.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        rig.press(300.0, 90.0);
        assert_eq!(rig.tool().presses, vec![pos(100.0, 50.0)]);
        // 離して待機に戻れば、次の押下で呼ぶ
        rig.release(104.0, 50.0);
        rig.press(10.0, 20.0);
        assert_eq!(rig.tool().presses, vec![pos(100.0, 50.0), pos(10.0, 20.0)]);
        // 待機中の動き・離すでは呼ばない
        rig.release(10.0, 20.0);
        rig.move_to(30.0, 20.0);
        rig.release(30.0, 20.0);
        assert_eq!(rig.tool().presses.len(), 2);
    }

    #[test]
    fn a_transaction_that_was_begun_is_committed_even_if_uses_transaction_changes() {
        // 離すで確定する
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert!(rig.session.in_transaction());
        rig.machine.tool_mut().uses_transaction = false;
        rig.release(120.0, 50.0);
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history + 1);
        assert_eq!(rig.volume(), -6.0);

        // 取り消し (Commit) でも確定する
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        let history = rig.session.history_len();
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        rig.machine.tool_mut().uses_transaction = false;
        rig.send(ToolEvent::Cancel(CancelKind::Commit));
        assert!(!rig.session.in_transaction());
        assert_eq!(rig.session.history_len(), history + 1);
    }

    #[test]
    fn a_transaction_that_was_not_begun_is_never_committed() {
        // トランザクションを使わないツールのドラッグを、ほかのトランザクションの最中に離す
        let mut rig = Rig::new(ProbeTool::horizontal());
        assert!(rig.session.begin_transaction());
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        rig.release(120.0, 50.0);
        assert!(
            rig.session.in_transaction(),
            "ほかのトランザクションを確定しない"
        );
        rig.session.discard_transaction();

        // ドラッグの途中で uses_transaction が真に変わっても、始めていなければ確定しない
        let mut rig = Rig::new(ProbeTool::horizontal());
        assert!(rig.session.begin_transaction());
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        rig.machine.tool_mut().uses_transaction = true;
        rig.release(120.0, 50.0);
        assert!(rig.session.in_transaction());
        rig.session.discard_transaction();

        // 取り消し (Commit) でも同じ
        let mut rig = Rig::new(ProbeTool::horizontal());
        assert!(rig.session.begin_transaction());
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        rig.machine.tool_mut().uses_transaction = true;
        rig.send(ToolEvent::Cancel(CancelKind::Commit));
        assert!(rig.session.in_transaction());
        rig.session.discard_transaction();
    }

    #[test]
    fn began_does_not_carry_over_to_the_next_press() {
        // 1 回目: トランザクションを始めたドラッグを、確定せずに取り消す (ドキュメントの差し替え)
        let mut rig = Rig::new(ProbeTool::horizontal().transactional());
        rig.machine.tool_mut().volume_db = -6.0;
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        assert!(rig.session.in_transaction());
        rig.send(ToolEvent::Cancel(CancelKind::Discard));
        rig.session.discard_transaction();
        assert!(!rig.session.in_transaction());
        // 2 回目: トランザクションを使わないドラッグを、ほかのトランザクションの最中に離す
        rig.machine.tool_mut().uses_transaction = false;
        assert!(rig.session.begin_transaction());
        rig.press(100.0, 50.0);
        rig.move_to(110.0, 50.0);
        rig.release(110.0, 50.0);
        assert!(
            rig.session.in_transaction(),
            "始めていないトランザクションを確定しない"
        );
        rig.session.discard_transaction();
    }

    #[test]
    fn a_second_press_is_ignored() {
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.press(200.0, 80.0);
        assert_eq!(rig.machine.state(), pressed(100.0, 50.0));
        rig.move_to(104.0, 50.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        rig.press(300.0, 90.0);
        assert_eq!(rig.machine.state(), dragging(100.0, 50.0));
        rig.release(104.0, 50.0);
        assert_eq!(
            rig.tool().calls,
            vec![
                Call::Drag(pos(100.0, 50.0), pos(104.0, 50.0)),
                Call::Drag(pos(100.0, 50.0), pos(104.0, 50.0)),
                Call::DragEnd(pos(100.0, 50.0), pos(104.0, 50.0)),
            ]
        );
    }

    #[test]
    fn the_machine_can_be_reused_after_a_release() {
        let mut rig = Rig::new(ProbeTool::horizontal());
        rig.press(100.0, 50.0);
        rig.move_to(150.0, 50.0);
        rig.release(150.0, 50.0);
        // 2 回目の押しは、前の押しの「ドラッグになった」を引き継がない
        rig.press(10.0, 20.0);
        rig.move_to(11.0, 20.0);
        assert_eq!(rig.machine.state(), pressed(10.0, 20.0));
        rig.release(11.0, 20.0);
        assert_eq!(rig.tool().clicks(), 1);
        assert_eq!(rig.tool().calls.last(), Some(&Call::Click(pos(10.0, 20.0))));
    }
}
