# 時間と音高の型 (f015) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** vox-model に時間と音高の 8 つの型を作り、Phase 1 のコードの時間の値を載せ替える。 挙動と保存形式は変えない。

**Architecture:** 公開のタプルフィールドを持つ newtype (`TrackId(pub u64)` と同じ流儀) を `crates/vox-model/src/time.rs` に置き、vox-core が再公開する。 元音源時刻と出力時刻、秒とフレームの変換は `TrackTimebase` だけが持つ。 載せ替えは、型の追加 → `ClipRange` → `Track`・`TrackMix`・`Command` → 音源の長さ → `Seconds` の順に、各タスクの終わりで全テストが成功する状態を保って進める。

**Tech Stack:** Rust 1.100.1。 依存は増やさない (vox-model は依存なしのまま)。

**Spec:** [docs/superpowers/specs/2026-12-11-f015-time-pitch-types.md](../specs/2026-12-11-f015-time-pitch-types.md) (T1〜T11)、design doc [2026-12-11-phase2-preparation-design.md](../specs/2026-12-11-phase2-preparation-design.md) の `### 時間と音高の型`

## Global Constraints

- 既存のテストの期待値 (literal の数値・文字列・バイト列) を 1 つも変えない。 変えてよいのは、値を型で包む・`.0` で取り出すという式の形だけ
- 浮動小数点数の計算の式と丸めの順を変えない (`### 変換の式` に書いた式をそのまま関数の本体にする)
- `project.json` と `history.bin` のバイト列を変えない。 `crates/vox-io/src/project_format.rs` の JSON の型 (`TrackJson` など) は変えず、型との変換は `track_json`・`track_from_json`・`view_from_json` などの境目で行う
- `SourceFrame` と `TrackFrame` の間、および素の整数・浮動小数点数と各型の間に `From`・`Into` を実装しない
- `Cargo.toml`・`Cargo.lock`・`crates/vox-app/src/messages.rs` を変えない
- 新しいテストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- 各タスクの終わりに `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を成功させてからコミットする。 コミットメッセージは `<種別>: <要約>` (要約は日本語)
- 行番号は origin/main (f014 のマージ後) でずれうる。 名前で探すこと

## 実装計画で決めること (feature doc の 6 項目への答え)

1. **演算と関数**: `### Interfaces (全タスク共通)` のとおり。 演算子のトレイト (`Add` など) は作らず、使い手のあるメソッドだけを作る
2. **`Seconds` と `Cents` の比較**: `PartialEq`・`PartialOrd` を derive するだけにし、`Eq`・`Ord`・`Hash` は付けない。 NaN の扱いは `f64` と同じ。 `Seconds::max`・`min`・`clamp` は `f64` の同名の関数に委ねる (今の `f64::max` が NaN を無視する挙動を保つ)
3. **`offset_delta_samples` と `millis_to_samples_clamped`**: `TrackTimebase::frames_per(value, units_per_second) -> f64` (本体は `value * f64::from(sample_rate) / units_per_second`) を作り、2 つの関数は名前と引数を保ったまま、本体でこれを呼ぶ。 丸めと範囲の端にする処理 (`.round() as i64`、`clamp_to_samples`) は今の場所と順のまま残す
4. **`set_selection` の引数**: `Option<(Seconds, Seconds)>`。 範囲の型は作らない (feature doc の型は 8 つ)
5. **T11 を確かめる方法**: `## T11 の一覧` の表を正とし、Task 5 の最後に検証コマンド V6 で公開の項目を洗い直して表と突き合わせる
6. **検証の手段**: `## 検証コマンド` と各タスクのテスト

## 判断: 音源の長さとバッファの長さ

feature doc の載せ替える規則は `Source::frames` (音源の長さ) と、PCM の入れ物の `frames()` を名指ししていない。 どちらも「音源のレートで数えた長さ」で、クレートの境目を越える。 例外の一覧にないので、`FrameCount` に載せ替える (Task 4)。 理由は `docs/thoughts/2026-12-11-f015-source-length-type.md` に書く。

## Interfaces (全タスク共通)

`crates/vox-model/src/time.rs` (Task 1 が作る):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SourceFrame(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TrackFrame(pub i64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FrameCount(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FrameOffset(pub i64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceRange { pub start: SourceFrame, pub end: SourceFrame }
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f64);
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Cents(pub f64);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackTimebase { /* sample_rate: u32, offset: FrameOffset (非公開) */ }

impl FrameOffset {
    pub fn saturating_add(self, other: FrameOffset) -> FrameOffset;
    /// 開始位置補正の限度 (OFFSET_LIMIT_SECONDS * i64::from(sample_rate))。
    pub fn limit(sample_rate: u32) -> FrameOffset;
}
impl SourceRange {
    /// end - start (start が end より後なら 0)。
    pub fn len(self) -> FrameCount;
    pub fn is_empty(self) -> bool;
}
impl Seconds {
    pub fn max(self, other: Seconds) -> Seconds;   // f64::max
    pub fn min(self, other: Seconds) -> Seconds;   // f64::min
    pub fn clamp(self, min: Seconds, max: Seconds) -> Seconds; // f64::clamp
}
impl TrackTimebase {
    pub fn new(sample_rate: u32, offset: FrameOffset) -> TrackTimebase;
    pub fn sample_rate(self) -> u32;
    pub fn offset(self) -> FrameOffset;
    /// 元音源時刻 → 出力時刻。 i64 に収まらなければ None。
    pub fn track_frame(self, frame: SourceFrame) -> Option<TrackFrame>;
    /// 出力時刻 → 元音源時刻。 0 より前 (音源の外) と、収まらない値は None。
    pub fn source_frame(self, frame: TrackFrame) -> Option<SourceFrame>;
    /// 秒 → 出力時刻のフレーム。 (seconds.0 * f64::from(sample_rate)).round() as i64
    pub fn frame_at(self, seconds: Seconds) -> TrackFrame;
    /// 出力時刻のフレーム → 秒。 frame.0 as f64 / f64::from(sample_rate)
    pub fn seconds_at(self, frame: TrackFrame) -> Seconds;
    /// 元音源時刻の出力上の秒。 (i128::from(frame.0) + i128::from(offset.0)) as f64 / f64::from(sample_rate)
    pub fn seconds_at_source(self, frame: SourceFrame) -> Seconds;
    /// 開始位置補正の秒。 offset.0 as f64 / f64::from(sample_rate)
    pub fn offset_seconds(self) -> Seconds;
    /// 1 秒あたり units_per_second 個の単位で数えた value を、端数つきのフレーム数にする。
    /// value * f64::from(sample_rate) / units_per_second (先に掛けてから割る)
    pub fn frames_per(self, value: f64, units_per_second: f64) -> f64;
}
```

`f64::round` は、ちょうど半分を 0 から遠い方に丸める (T3 の規則)。

## 変換の式 (変えないもの)

| 今の場所 | 今の式 | 載せ替え後 |
| --- | --- | --- |
| `vox-app/src/interaction.rs` `offset_delta_samples(delta_px, pixels_per_second, sample_rate) -> i64` | `(delta_px * f64::from(sample_rate) / pixels_per_second).round() as i64` | 名前を保ち、戻り値を `FrameOffset` にする。 本体は `FrameOffset(TrackTimebase::new(sample_rate, FrameOffset(0)).frames_per(delta_px, pixels_per_second).round() as i64)` |
| `vox-app/src/number_input.rs` `millis_to_samples_clamped(ms, rate, min, max) -> i64` | `clamp_to_samples(ms * f64::from(rate) / 1000.0, min, max)` | シグネチャを保つ (`SetFadeIn`・`SetFadeOut` の `i64` に渡すため)。 本体は `clamp_to_samples(TrackTimebase::new(rate, FrameOffset(0)).frames_per(ms, 1000.0), min, max)` |
| `vox-core/src/session.rs` `project_seconds` | `(i128::from(frames) + i128::from(offset)) as f64 / f64::from(rate)` を `fold(0.0, f64::max)` | `TrackTimebase::new(rate, track.offset).seconds_at_source(SourceFrame(frames))` を `fold(Seconds(0.0), Seconds::max)` |
| `vox-app/src/timeline.rs` `waveform_columns` の `frame_time` | `(i128::from(frame) + offset) as f64 / rate` | `seconds_at_source` |
| 同 `vp.start_sec - lane.offset as f64 / rate` | 同左 | `vp.start_sec.0 - timebase.offset_seconds().0` |
| `vox-core/src/playback.rs` `seconds_to_frames(seconds, rate) -> u64` (出力のレート) | そのまま | 引数を `Seconds` にするだけ。 本体は `.0` で取り出して今の式のまま (出力のフレーム番号は例外) |
| 開始位置補正の限度 (`command.rs`・`inspector.rs`・`project_format.rs` の 3 か所) | `OFFSET_LIMIT_SECONDS * i64::from(rate)` | `FrameOffset::limit(rate)` |

## T11 の一覧

載せ替えるもの (公開で、クレートの境目を越える):

| クレート | 項目 | 型 |
| --- | --- | --- |
| vox-model | `Track::offset` | `FrameOffset` |
| vox-model | `Track::fade_in`・`fade_out` | `FrameCount` |
| vox-model | `Source::frames` | `FrameCount` |
| vox-model | `ViewSettings::view_start` | `Seconds` |
| vox-render | `ClipRange` → `SourceRange`、`SegmentKey::range` | `SourceRange` |
| vox-render | `Segment::frames()`、`SourceSamples::frames()` | `FrameCount` |
| vox-engine | `TrackMix` の `fade_in`・`fade_out`・`offset`、`TrackMix::new` の引数 | `FrameCount`・`FrameOffset` |
| vox-engine | `SegmentSamples::frames()` | `FrameCount` |
| vox-io | `PcmMap::frames()` | `FrameCount` |
| vox-core | `Command::SetOffset { samples }` (フィールド名は保つ) | `FrameOffset` |
| vox-core | `Session::seek`・`set_selection`・`project_seconds`・`playhead_seconds` | `Seconds` |
| vox-core | `peaks::visible_range` の `start_sec`・`frames` | `Seconds`・`FrameCount` |
| vox-app | `Viewport::start_sec` と、秒を受ける・返すメソッド (`time_to_x`、`x_to_time`、`view_sec`、`max_start_sec`、`scroll_by` の `sec`、`drag_thumb` の `start_at_press`、各 `project_len_sec`) | `Seconds` |
| vox-app | `TimeSelection::start_sec`・`end_sec`、`TimelineEdit::Seek::time_sec`、`TimelineState::playhead`、`PressTarget::Thumb::start_sec` | `Seconds` |
| vox-app | `LaneSource::offset`、`LaneDragState::base_offset`、`offset_delta_samples` の戻り値 | `FrameOffset` |

素の値のまま残すもの (feature doc の例外):

| 項目 | 例外の区分 |
| --- | --- |
| vox-engine の `Transport`・`TransportCommand::Seek`・`PrefetchTrigger`・`TrackPlayback::end_frame`・`PlaybackSnapshot::project_end`・`scale_rounded`、vox-core の `seconds_to_frames` の戻り値・`convert_frames` | 出力デバイスのレートのフレーム番号 |
| `Session::playhead_frames`・`output_rate` | 再生位置の表示のための例外 |
| `Command::SetFadeIn`・`SetFadeOut` の `samples: i64`、`millis_to_samples_clamped`・`clamp_to_samples` の `i64` | 範囲の端にする前の入力の値 |
| `pixels_per_second`、パネルの幅、x・px の値、`ruler.rs` の目盛りの間隔と見出し、`format_millis`・`format_position` | 画面の値・表示用の文字列 |
| `project_format.rs` の `TrackJson`・`SourceJson`・`ViewJson` のフィールド | 保存形式の中の値 |
| vox-engine の `TrackInput` (`pub(crate)`) の `index`・`length`・`index_at`・`fill` | クレートの内部 (境目を越えない)。 `mix.offset.0`・`mix.fade_in.0` で読む |

---

### Task 1: 型を作る (T1〜T4)

**Files:**
- Create: `crates/vox-model/src/time.rs`
- Modify: `crates/vox-model/src/lib.rs` (`mod time;` と 8 つの型の `pub use`)、`crates/vox-core/src/lib.rs` (`pub use vox_model::{…}` に 8 つを足す)
- Test: `crates/vox-model/src/time.rs` の `#[cfg(test)]`、`crates/vox-app/src/app_tests.rs` (または既存の適切なテストモジュール) に T1 の参照のテスト 1 件

**Interfaces:** Produces: `### Interfaces (全タスク共通)` のすべて。

- [ ] **Step 1: 失敗するテストを書く** (`time.rs` の tests)

```rust
#[test]
fn t3_seconds_round_half_away_from_zero_on_both_sides_of_the_half() {
    let tb = TrackTimebase::new(1, FrameOffset(0));
    assert_eq!(tb.frame_at(Seconds(2.5)), TrackFrame(3));
    assert_eq!(tb.frame_at(Seconds(2.4999999999999996)), TrackFrame(2));
    assert_eq!(tb.frame_at(Seconds(2.5000000000000004)), TrackFrame(3));
    assert_eq!(tb.frame_at(Seconds(-2.5)), TrackFrame(-3));
    assert_eq!(tb.frame_at(Seconds(-2.4999999999999996)), TrackFrame(-2));
}
#[test]
fn t3_seconds_scale_by_the_sample_rate() {
    let tb = TrackTimebase::new(48000, FrameOffset(123));
    assert_eq!(tb.frame_at(Seconds(1.5)), TrackFrame(72000));
    assert_eq!(tb.seconds_at(TrackFrame(72000)), Seconds(1.5));
    assert_eq!(tb.seconds_at(TrackFrame(-24000)), Seconds(-0.5));
}
#[test]
fn t4_source_and_track_frames_round_trip_and_frames_before_the_source_are_outside() {
    // (補正, 元音源 0 に当たる出力時刻)
    for (offset, zero_at) in [(5_i64, 5_i64), (0, 0), (-5, -5)] {
        let tb = TrackTimebase::new(48000, FrameOffset(offset));
        assert_eq!(tb.track_frame(SourceFrame(0)), Some(TrackFrame(zero_at)));
        assert_eq!(tb.source_frame(TrackFrame(zero_at)), Some(SourceFrame(0)));
        assert_eq!(tb.source_frame(TrackFrame(zero_at - 1)), None);
        assert_eq!(tb.track_frame(SourceFrame(7)), Some(TrackFrame(zero_at + 7)));
        assert_eq!(tb.source_frame(TrackFrame(zero_at + 7)), Some(SourceFrame(7)));
    }
}
#[test]
fn frames_that_do_not_fit_are_none() {
    let tb = TrackTimebase::new(48000, FrameOffset(1));
    assert_eq!(tb.track_frame(SourceFrame(u64::MAX)), None);
    assert_eq!(tb.track_frame(SourceFrame(9_223_372_036_854_775_806)), Some(TrackFrame(i64::MAX)));
    assert_eq!(tb.track_frame(SourceFrame(9_223_372_036_854_775_807)), None);
    let back = TrackTimebase::new(48000, FrameOffset(i64::MIN));
    assert_eq!(back.source_frame(TrackFrame(i64::MAX)), None);
}
#[test]
fn seconds_at_source_adds_the_offset_before_dividing() {
    assert_eq!(TrackTimebase::new(48000, FrameOffset(-48000)).seconds_at_source(SourceFrame(96000)), Seconds(1.0));
    assert_eq!(TrackTimebase::new(48000, FrameOffset(-96000)).seconds_at_source(SourceFrame(48000)), Seconds(-1.0));
    assert_eq!(TrackTimebase::new(48000, FrameOffset(24000)).offset_seconds(), Seconds(0.5));
}
#[test]
fn frames_per_multiplies_before_dividing() {
    let tb = TrackTimebase::new(48000, FrameOffset(0));
    assert_eq!(tb.frames_per(4.0, 25600.0), 7.5);   // 4 px、25600 px/秒
    assert_eq!(tb.frames_per(1.0, 1000.0), 48.0);   // 1 ミリ秒
}
#[test]
fn offset_limit_and_saturating_add() {
    assert_eq!(FrameOffset::limit(48000), FrameOffset(172_800_000));
    assert_eq!(FrameOffset::limit(44100), FrameOffset(158_760_000));
    assert_eq!(FrameOffset(i64::MAX).saturating_add(FrameOffset(1)), FrameOffset(i64::MAX));
    assert_eq!(FrameOffset(3).saturating_add(FrameOffset(-5)), FrameOffset(-2));
}
#[test]
fn source_range_length() {
    let r = SourceRange { start: SourceFrame(2), end: SourceFrame(5) };
    assert_eq!(r.len(), FrameCount(3));
    assert!(!r.is_empty());
    let e = SourceRange { start: SourceFrame(5), end: SourceFrame(5) };
    assert_eq!(e.len(), FrameCount(0));
    assert!(e.is_empty());
    assert_eq!(SourceRange { start: SourceFrame(6), end: SourceFrame(5) }.len(), FrameCount(0));
}
#[test]
fn seconds_max_min_follow_f64_for_nan() {
    assert_eq!(Seconds(1.0).max(Seconds(f64::NAN)), Seconds(1.0));
    assert_eq!(Seconds(f64::NAN).max(Seconds(1.0)), Seconds(1.0));
    assert_eq!(Seconds(2.0).min(Seconds(1.0)), Seconds(1.0));
    assert_eq!(Seconds(-1.0).clamp(Seconds(0.0), Seconds(3.0)), Seconds(0.0));
    assert_eq!(Seconds(4.0).clamp(Seconds(0.0), Seconds(3.0)), Seconds(3.0));
    assert!(Seconds(f64::NAN) != Seconds(f64::NAN));
}
#[test]
fn t1_the_inner_types_are_as_specified() {
    let _: u64 = SourceFrame(1).0;
    let _: i64 = TrackFrame(-1).0;
    let _: u64 = FrameCount(1).0;
    let _: i64 = FrameOffset(-1).0;
    let _: f64 = Seconds(0.5).0;
    let _: f64 = Cents(6900.0).0;
    let tb = TrackTimebase::new(44100, FrameOffset(-3));
    let _: u32 = tb.sample_rate();
    assert_eq!(tb.offset(), FrameOffset(-3));
}
```

T2 は `time.rs` のモジュールの doc コメントに、`compile_fail` の doc テストを 4 件置く (`SourceFrame` → `TrackFrame`、`TrackFrame` → `SourceFrame` の `From`・`Into` それぞれ。 例: `let _: vox_model::TrackFrame = vox_model::SourceFrame(1).into();`)。 エラー番号は `.into()` の 2 件が `E0277`、`::from` の 2 件が `E0308` である。 安定版の rustdoc はエラー番号を検査しないので、番号は注記として書き、同じパスと式の形で必ずコンパイルできる対照の doc テスト (`TrackTimebase::track_frame` を使う変換) を 1 件置いて、パスの誤りなど別の理由の失敗を捕らえる (Task 1 のレビューの指摘による訂正)。 T1 の「vox-core から使える」は、vox-app のテストに `use vox_core::{Cents, FrameCount, FrameOffset, Seconds, SourceFrame, SourceRange, TrackFrame, TrackTimebase};` して各型の値を 1 つ作るテストを置く。

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-model` がコンパイルエラー (型がない) になる
- [ ] **Step 3: 型と関数を実装する** (`### Interfaces` の署名とコメントの式のとおり。 `track_frame` は `i64::try_from(frame.0).ok()?.checked_add(offset.0)`、`source_frame` は `frame.0.checked_sub(offset.0)` を `u64::try_from`)
- [ ] **Step 4: 成功を確かめる** — `cargo test -p vox-model` (doc テストを含む)、`cargo test -p vox-app -- t1_`
- [ ] **Step 5: 変異の確認** — `frame_at` の `.round()` を `.floor()` に変えると T3 が失敗すること、`source_frame` の 0 より前の判定を外すと T4 が失敗することを確かめ、戻す
- [ ] **Step 6: コミット** — `feat: 時間と音高の型を vox-model に加える`

### Task 2: `ClipRange` を `SourceRange` に置き換える (T5)

**Files:**
- Modify: `crates/vox-render/src/segment.rs`、`cache.rs`、`lib.rs`、`crates/vox-core/src/playback.rs`、`crates/vox-core/src/source_adapter.rs`

**Interfaces:** Consumes: `SourceRange`・`SourceFrame`。 Produces: `Segment::new(data, range: SourceRange)`、`SegmentKey { source, range: SourceRange, algorithm }`、`RenderCache::render(.., range: SourceRange)`。 `vox_render` は `ClipRange` を公開しない。

- [ ] **Step 1**: `ClipRange` の定義と再公開を消し、使用箇所を `SourceRange { start: SourceFrame(a), end: SourceFrame(b) }` に置き換える。 テストは、テストモジュールの中の補助 `fn range(start: u64, end: u64) -> SourceRange` を使ってよい (数値の literal は変えない)。 `Segment::new` の切り詰め (`range.end.min(data.frames())`) と `samples()`・`frames()` の計算は結果を変えない。 `Segment::frames()` の戻り値はこのタスクでは `u64` のまま (Task 4 で変える)
- [ ] **Step 2**: `cargo test -p vox-render`、`cargo test -p vox-core` が成功し、RD1〜RD3 と f010 の T1〜T5 のテストの期待値に差分がないことを `git diff` で確かめる
- [ ] **Step 3**: V1 (`ClipRange` が 0 件) を確かめる
- [ ] **Step 4: コミット** — `refactor: ClipRange を SourceRange に置き換える`

### Task 3: `Track`・`TrackMix`・`Command::SetOffset` を載せ替える (T6、T8)

**Files:**
- Modify: `crates/vox-model/src/{track.rs,document.rs}`、`crates/vox-io/src/{project_format.rs,project_tests.rs}`、`crates/vox-engine/src/{snapshot.rs,prefetch.rs,engine/mix_tests.rs,test_support.rs,resample.rs}`、`crates/vox-engine/tests/real_device.rs`、`crates/vox-core/src/{command.rs,playback.rs,session.rs,source_adapter.rs,playback_tests.rs,history_tests.rs,project_tests.rs}`、`crates/vox-app/src/{app.rs,inspector.rs,timeline.rs,interaction.rs}`、`crates/vox-app/src/app_tests/*.rs`

**Interfaces:**
- Consumes: Task 1 の型
- Produces: `Track { offset: FrameOffset, fade_in: FrameCount, fade_out: FrameCount, .. }`、`TrackMix::new(volume_db: f64, pan: f64, audible: bool, fade_in: FrameCount, fade_out: FrameCount, offset: FrameOffset)` (フィールドも同じ型)、`Command::SetOffset { track: TrackId, samples: FrameOffset }`、`offset_delta_samples(..) -> FrameOffset`、`LaneSource::offset: FrameOffset`、`LaneDragState::base_offset: FrameOffset`

- [ ] **Step 1: T8 のゴールデンを型を変える前に用意する** — `crates/vox-io/src/project_tests.rs` の f014 のゴールデン (`p3_golden_*`) が、負の `offset` と 0 でない `fade_in`・`fade_out` を持つトラックの `project.json` と `history.bin` の両方のバイト列を literal で確かめているかを調べる。 足りなければ、型を変える前のコードで出力を作り、literal として `t8_golden_bytes_of_a_track_with_a_negative_offset_and_fades` を足す (トラック: `offset = -441`、`fade_in = 10`、`fade_out = 20`)。 このテストが今のコードで成功することを確かめる
- [ ] **Step 2**: `Track` のフィールドの型を変え、コンパイルエラーをすべて直す。 規則:
  - 範囲の端にする処理は式を保つ: `clamp_fade(samples: i64, frames) -> FrameCount` (vox-core・vox-io)、開始位置補正は `samples.clamp(FrameOffset(-limit.0), limit)` (`limit = FrameOffset::limit(rate)`。 3 か所の重複した限度の式をこれに置き換える)
  - vox-io は `track_json` で `i64::try_from(track.fade_in.0)`・`track.offset.0`、`track_from_json` で `FrameCount(..)`・`FrameOffset(..)` に包む。 `TrackJson` は変えない
  - vox-engine の `TrackInput` の中は `self.mix.fade_in.0`・`self.mix.offset.0` で読み、式を変えない (`fade_factor`、`index_at`、`fill`、`end_frame`、`prefetch.rs`)。 コールバックの中でメモリを確保しない
  - `SetFadeIn`・`SetFadeOut` の `samples: i64` は変えない
  - `app.rs` のレーンのドラッグは `state.base_offset.saturating_add(delta)`
  - テストは literal を型で包むだけ (`FrameOffset(441)`、`.0` での比較)。 proptest の戦略は `prop_map` で包む
- [ ] **Step 3**: `cargo test --workspace` が成功する。 f005 の範囲の端のテスト (`h17_fade_in_is_clamped_between_zero_and_the_track_frames`、`fade_out_is_clamped_between_zero_and_the_track_frames`、`h17_offset_is_clamped_to_plus_minus_3600_seconds_of_samples`、vox-io の `s28b_*`) と Step 1 のゴールデン、`o5_*` が、数値の literal を変えずに成功することを `git diff` で確かめる
- [ ] **Step 4: コミット** — `refactor: トラックの開始位置補正とフェードを FrameOffset と FrameCount に載せ替える`

### Task 4: 音源の長さを `FrameCount` に載せ替える (T11)

**Files:**
- Modify: `crates/vox-model/src/source.rs`、`crates/vox-io/src/{cache.rs,load.rs,project_format.rs}` とテスト、`crates/vox-render/src/{segment.rs,cache.rs}`、`crates/vox-engine/src/snapshot.rs` ほか `SegmentSamples` の実装と使用箇所、`crates/vox-core/src/{command.rs,session.rs,playback.rs,peaks.rs,source_adapter.rs}` とテスト、`crates/vox-app/src/{inspector.rs,timeline.rs,app.rs}` とテスト

**Interfaces:** Produces: `Source { frames: FrameCount, .. }`、`PcmMap::frames() -> FrameCount`、`SourceSamples::frames() -> FrameCount`、`Segment::frames() -> FrameCount`、`SegmentSamples::frames() -> FrameCount`、`peaks::visible_range(.., frames: FrameCount, ..)` (`start_sec` は Task 5)。 `clamp_fade(samples: i64, frames: FrameCount) -> FrameCount`

- [ ] **Step 1**: 上の 5 つの型を変え、コンパイルエラーを直す。 使う側は `.0` で取り出して今の式を保つ。 `SourceJson` と PCM キャッシュのヘッダー (`PcmHeader`) の整数は変えない。 `pub(crate)` の内部の値 (`TrackInput::length` など) は素のままでよい
- [ ] **Step 2**: `cargo test --workspace` が成功し、テストの数値の literal に差分がないことを確かめる
- [ ] **Step 3: コミット** — `refactor: 音源の長さを FrameCount に載せ替える`

### Task 5: `Seconds` に載せ替え、変換を `TrackTimebase` に集める (T7、T9、T11)

**Files:**
- Modify: `crates/vox-model/src/view.rs`、`crates/vox-io/src/project_format.rs` (境目だけ) とテスト、`crates/vox-core/src/{session.rs,playback.rs,peaks.rs}` とテスト、`crates/vox-app/src/{viewport.rs,ruler.rs,interaction.rs,timeline.rs,app.rs,number_input.rs,app/project_flow.rs}` とテスト
- Modify (食い違いがあれば): `docs/tech-spec.md` の `### 時間と音高の型`、`docs/glossary.md`

**Interfaces:**
- Produces: `Session::seek(&mut self, seconds: Seconds)`、`Session::set_selection(&mut self, selection: Option<(Seconds, Seconds)>)`、`Session::project_seconds(&self) -> Seconds`、`Session::playhead_seconds(&self) -> Seconds`、`peaks::visible_range(start_sec: Seconds, ..)`、`ViewSettings::view_start: Seconds`、`## T11 の一覧` の vox-app の項目
- 変えない: `Session::playhead_frames(&self) -> u64`、`Session::output_rate(&self) -> u32`、`format_position`、`format_millis`、`ruler.rs` の `tick_interval`・`tick_label` の署名

- [ ] **Step 1**: `## 変換の式` の表のとおりに載せ替える。 `Viewport` の中の計算は `.0` で取り出して今の式と順を保つ (`time_to_x` は `(time.0 - self.start_sec.0) * self.pixels_per_second` のように、今の式の `f64` を `.0` に置き換えるだけ)。 `ViewSettings::clamped` の `view_start.max(0.0)` は `Seconds::max(Seconds(0.0))`。 vox-io は `view_from_json` で `Seconds(json.view_start)`、書く側で `.0`
- [ ] **Step 2**: `offset_delta_samples` と `millis_to_samples_clamped` の本体を `frames_per` を使う形にする (署名は表のとおり)
- [ ] **Step 3**: テストは literal を `Seconds(..)` で包むか `.0` で比べるだけにする。 `cargo test --workspace` が成功し、次のテストの数値の literal に差分がないことを `git diff` で確かめる: `o5_*` (interaction.rs)、`millis_to_samples_*`・`clamp_to_samples_*` (number_input.rs)、`project_seconds` を比べるテスト (vox-core `playback_tests.rs`、vox-app `app_tests/lane.rs`)、`u5_*` (transport_panel.rs)、vox-io の `view_start` のテスト、f006 の proptest (S3)
- [ ] **Step 4: T7 のテストを足す** — vox-app のテストに、`Session` の 4 つのメソッドが `Seconds` を受け渡すことを型で確かめるテストを 1 件置く (`let _: Seconds = session.project_seconds();`、`let _: Seconds = session.playhead_seconds();`、`session.seek(Seconds(0.0));`、`session.set_selection(Some((Seconds(0.0), Seconds(1.0))));`、`let _: u64 = session.playhead_frames();`、`let _: u32 = session.output_rate();`)
- [ ] **Step 5: T11 の確認** — V6 を実行し、出力の各行が `## T11 の一覧` の「素の値のまま残すもの」のどれかに当たることを確かめる。 当たらないものがあれば載せ替える。 判断に迷うものは完了報告に挙げる
- [ ] **Step 6**: `docs/tech-spec.md` の `### 時間と音高の型` と `docs/glossary.md` を読み、実装と食い違う記述があれば合わせる (なければ変えない)
- [ ] **Step 7: コミット** — `refactor: トラックをまたぐ時刻を Seconds に載せ替え、変換を TrackTimebase に集める`

## 検証コマンド

PowerShell で、リポジトリのルートから実行する。

| ID | 確かめること | コマンド | 期待値 |
| --- | --- | --- | --- |
| V1 | T5: `ClipRange` が残っていない | `@(Get-ChildItem crates -Recurse -Filter *.rs \| Select-String -Pattern 'ClipRange' -CaseSensitive).Count` | `0` |
| V2 | T2: 型に `From` の実装がない | `@(Select-String -Path crates/vox-model/src/time.rs -Pattern 'impl\s+(From\|Into)<').Count` | `0` |
| V3 | T7: 4 つのメソッドが `Seconds` を受け渡す | `@(Select-String -Path crates/vox-core/src/session.rs -Pattern 'pub fn (seek\|set_selection\|project_seconds\|playhead_seconds)\b.*Seconds').Count` | `4` |
| V4 | 変えないファイル | `git diff --name-only origin/main...HEAD -- crates/vox-app/src/messages.rs Cargo.toml Cargo.lock crates/*/Cargo.toml` | 出力なし |
| V5 | T10: テストが減っていない | `cargo test --workspace` の `test result:` の合計 | 変更前 (Task 1 の前に数える) より多く、`FAILED` がない |
| V6 | T11: 素の値で残る公開の項目の洗い出し | `Get-ChildItem crates -Recurse -Filter *.rs \| Where-Object { $_.Name -notmatch 'tests?\.rs$' -and $_.FullName -notmatch '\\(tests\|app_tests)\\' } \| Select-String -Pattern 'pub\s+(fn\s+\w+.*\|\w+:\s*)\b(u64\|i64\|f64)\b' \| Where-Object { $_.Line -match 'offset\|fade\|frames\|seconds\|_sec\b\|start\|end\|position\|playhead\|samples' }` | 各行が `## T11 の一覧` の「素の値のまま残すもの」に当たる |

## Review Focus

1. 浮動小数点数の式の順が変わり、丸めの結果が 1 サンプルずれる (レーンのドラッグの 7.5、ミリ秒の入力の半分)。 Task 5 の Step 3 の既存のテストが捕らえる
2. `i64` に収まらない和 (`frames + offset`) を `TrackFrame` に入れて溢れる。 Task 1 の `frames_that_do_not_fit_are_none` と、`project_seconds` を `i128` 経由の `seconds_at_source` にすることで防ぐ
3. NaN の秒 (`seek(NaN)`、`f64::max` の畳み込み) の扱いが変わる。 Task 1 の `seconds_max_min_follow_f64_for_nan` と、`seconds_to_frames` の本体を変えないことで防ぐ
4. 保存形式のバイト列が変わる。 Task 3 の Step 1 のゴールデンと f014 のゴールデンが捕らえる
5. オーディオコールバックの中の式が変わる (フェードの係数、開始位置補正)。 vox-engine の `mix_tests.rs` と `snapshot.rs` の既存のテストが期待値を変えずに成功することで確かめる
