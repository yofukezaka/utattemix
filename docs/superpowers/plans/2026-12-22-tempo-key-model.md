# テンポ・キー・手の印のデータと保存形式の版 8 (#252, f124) 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** テンポ・曲のキー・トラックのキー・手の印を、編集・Undo・保存できるデータにする。 画面の動きは変えない。

**Architecture:** 値の型と起点の換算は vox-model、操作時刻の解釈と書き換えの規則は vox-core の `tempo_edit.rs`、版 8 の形と検査は vox-io に置く。 起点の不変条件 (カラオケがあれば使うカラオケ、なければ固定の秒) は `Document` を作る関数が保つ。

**Tech Stack:** Rust (edition は workspace のとおり)、serde / serde_json。 新しい依存は加えない。

**Spec:** [f124](../specs/2026-12-22-f124-tempo-key-model.md)、[design doc](../specs/2026-12-22-phase3-tempo-key-offset-design.md)。 節の名前だけを書いた参照は design doc の節を指す。

## Global Constraints

- 識別子は英語、コメントは日本語。 `Layered` は使わない。 新しい依存は加えない
- 手で入力できる BPM は 20 以上 400 以下。 判定値と、保存された値には、この範囲を当てはめない (有限の正の数であればよい)
- `#[serde(default)]` は使わない。 欠けたキーは誤りにする (ADR 0012)
- ドキュメントの浮動小数点の値はすべて有限 (`Document::same_content` の前提)
- 画面と、`### 意図した変更` に挙げたもの以外のテストの期待値は変えない。 型の変更に合わせる機械的な修正 (項目の追加、`Some(record)` の借用) はよい
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる
- コミットは `<種別>: <日本語の要約>`

## 実装計画で決めること への答え

- 型・項目・コマンドの名前とファイル、JSON のキーの名前: 各タスクの Interfaces のとおり
- 手の印とトラックのキーは `Track` に置く。 理由は `docs/thoughts/2026-12-22-f124-track-fields-and-migration.md`
- `AutoPitchRecord` は `Copy` をやめ、`Document::auto_pitch()` は `Option<&AutoPitchRecord>` を返す。 直す範囲は Task 4 の Files のとおり
- 移行は、`project.rs` の版 7 → 版 8 の JSON の関数 2 つで行う (使うカラオケ、手の印、記録の写しは JSON だけで決まり、サンプルレートが要らない)。 `file_version` による読み替えは加えない
- 検証項目の具体値と置き場所: 各タスクのテスト

### 意図した変更

feature doc の `### 以前の feature からの意図した変更` の表のとおり。 f116 の E9 と f119 の P14 は、まだコードにない (実装の時点で `git log origin/main` を見て、マージされていたら版 8 に合わせる)。

## Review Focus

1. 起点を引く計算の丸めで、区切りの始まりちょうどの再生位置が前の区切りとみなされる → 始まりと同じ位置の操作は、その区切りに効く (Task 2)
2. 使うカラオケでないカラオケを先に削除し、続けて起点のカラオケも削除する → 小節の頭の出力時刻は動かない (Task 1)
3. カラオケの読み込みを元に戻し、別の音源を読み込むと同じ `TrackId` になる → 前の音源の判定の反映を拒む (Task 2)
4. 開始位置を範囲の端で止めたまま、さらに外へ動かす → 値が変わらないので、手の印も履歴も増えない (Task 3)
5. 版 1〜6 のファイルを開く → 版 7 を経て版 8 になり、手の印と起点も付く (Task 4)

---

### Task 1: vox-model の型と `Document`

**Files:**
- Create: `crates/vox-model/src/estimated.rs`、`crates/vox-model/src/tempo.rs`、`crates/vox-model/src/song_key.rs`
- Modify: `crates/vox-model/src/{lib,document,track}.rs`、`crates/vox-core/src/lib.rs` (再公開)、`crates/vox-core/src/command.rs` (`RemoveTrack`)、`crates/vox-io/src/project_format.rs` (コンパイルを通すだけ)、`crates/vox-core/src/history_growth.rs` の `deep_copy`、`Track { … }` を直接組み立てる箇所 (vox-app の `inspector.rs`・`track_list.rs`、vox-core の `benches/baseline.rs`・`command.rs`・`history_index_tests.rs`・`recovery_tests.rs`、vox-io の `project_tests.rs`)
- Test: 各ファイルの `mod tests`

**Interfaces (Produces):**

```rust
// estimated.rs: 判定値と手の値の 2 層
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimated<D, M = D> { pub detected: Option<D>, pub manual: Option<M> }
impl<D, M> Default for Estimated<D, M>            // どちらも None (D・M に Default を求めない)
impl<D, M> Estimated<D, M> { pub fn is_estimated(&self) -> bool }  // detected が Some かつ manual が None

// song_key.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyChoice { NoKey, Key(MusicalKey) }     // 手で選んだキー
impl KeyChoice { pub fn key(self) -> Option<MusicalKey> }
impl From<Option<MusicalKey>> for KeyChoice
pub type SongKey = Estimated<[MusicalKey; 3], KeyChoice>;  // detected は可能性の高い順
impl Estimated<[MusicalKey; 3], KeyChoice> { pub fn effective(&self) -> Option<MusicalKey> }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackKey { #[default] SameAsSong, Own(KeyChoice) }
impl TrackKey { pub fn effective(self, song_key: Option<MusicalKey>) -> Option<MusicalKey> }

// tempo.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeSignature { TwoFour, ThreeFour, #[default] FourFour, FiveFour, SixEight }
impl TimeSignature { pub const ALL: [TimeSignature; 5]; pub fn name(self) -> &'static str }  // "2/4" など
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TempoOrigin { Track(TrackId), Fixed(Seconds) }
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoSection {
    pub start: Option<Seconds>,   // 起点からの秒。 最初の区切りだけ None
    pub bpm: f64,                 // 1 分あたりの 4 分音符の数
    pub bar_start: Seconds,       // 小節の頭の時刻 (起点からの秒)
    pub on_detected_beats: bool,  // 拍の位置が「判定のまま」の印
}
#[derive(Debug, Clone, PartialEq)]
pub struct TempoSections(Arc<[TempoSection]>);    // 中は非公開
impl TempoSections {
    pub fn new(sections: Vec<TempoSection>) -> Option<TempoSections>;
    pub fn as_slice(&self) -> &[TempoSection];
    pub fn shifted(&self, delta: Seconds) -> Option<TempoSections>;  // start と bar_start に足す。 結果も new で検査する
}
impl Estimated<TempoSections> { pub fn effective(&self) -> Option<&TempoSections> }
#[derive(Debug, Clone, PartialEq)]
pub struct SongTempo { pub origin: TempoOrigin, pub layers: Estimated<TempoSections>, pub time_signature: TimeSignature }
impl Default for SongTempo                         // Fixed(0 秒)、未判定、4/4
#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap { pub origin: TempoOrigin, pub sections: TempoSections }  // 有効な層の区切りと起点

// track.rs の Track に加える項目
pub offset_by_hand: bool,   // 開始位置を手で決めたか (手の印)
pub key: TrackKey,

// document.rs
pub fn key(&self) -> Option<MusicalKey>            // 今と同じ署名。 曲のキーの有効な値
pub fn with_key(&self, key: Option<MusicalKey>) -> Document  // 手の値を書く (None は「キーなし」)。 判定値は残す
pub fn song_key(&self) -> &SongKey;                pub fn with_song_key(&self, key: SongKey) -> Document
pub fn tempo(&self) -> &SongTempo;                 pub fn with_tempo(&self, tempo: SongTempo) -> Document
pub fn tempo_map(&self) -> Option<TempoMap>        // 有効な値がなければ None
pub fn analyzed_karaoke(&self) -> Option<TrackId>; pub fn with_analyzed_karaoke(&self, id: Option<TrackId>) -> Document
pub fn used_karaoke(&self) -> Option<&Arc<Track>>  // Karaoke のうち TrackId が最小
pub fn with_track_removed(&self, id: TrackId, offset_seconds: impl Fn(&Track) -> Option<Seconds>) -> Option<Document>
```

規則:
- `TempoSections::new` は、空、最初の `start` が `Some`、2 つ目以降の `start` が `None`、`start` が増える順でない (等しい場合を含む)、`bpm` が有限の正の数でない、時刻が有限でない、のどれかなら `None`
- `Document::from_parts` は、起点を使うカラオケ (なければ `Fixed(0)`) にし、ほかの新しい項目を既定値にする。 署名は変えない
- `with_track_added` は、ほかにカラオケがない状態で `Karaoke` を加えたとき、起点を新しいトラックにし、2 つの層を `古い固定の秒 - 0` だけずらす (新しいトラックの開始位置補正は 0)
- `with_track_removed` は、起点のカラオケを取り除くときだけ `offset_seconds` を使う。 別のカラオケが残れば、起点を新しい使うカラオケにし、`古い補正の秒 - 新しい補正の秒` だけずらす。 残らなければ `Fixed(古い補正の秒)` にし、時刻はそのまま。 秒を求められなければ `None`
- `Document` を作り直す関数は `..self.clone()` を使い、新しい項目を引き継ぐ。 `same_content`・`same_track_content` は、分解した項目に新しい項目を足す
- `Command::RemoveTrack` は、登録簿のサンプルレートと `TrackTimebase::offset_seconds` で `offset_seconds` を作る
- vox-io は、この段では版 7 のまま、`document.key()` を書き、読むときは値があるときだけ `with_key` を呼ぶ (Task 4 が置き換える)。 `offset_by_hand` は `false`、`key` は既定値で読む

- [ ] **Step 1: 型とスタブを置き、テストを書く。** 新しいテスト:
  - `estimated` (M1): (なし, なし) → 有効な値なし・推定でない。 (`[E major, C# minor, B major]`, なし) → E major・推定。 (同じ, `NoKey`) → `None`・推定でない。 (なし, `Key(A minor)`) → A minor・推定でない。 `(なし, NoKey) != (なし, なし)`。 `SongTempo` の層も BPM 120 と 90 の区切りで同じ 4 通り
  - `track_key_effective`: 曲のキー D major に対し、`SameAsSong` → D major、`Own(NoKey)` → `None`、`Own(Key(A minor))` → A minor。 曲のキーが `None` の `SameAsSong` → `None`
  - `tempo_sections_new_rejects_invalid_sections`: 0 個は拒み、1 個は受ける。 `start` が 10.0・10.0 は拒み、10.0・10.5 は受ける。 `bpm` の 0.0・-1.0・NaN・無限大は拒み、`f64::MIN_POSITIVE` は受ける。 最初の `start` が `Some`、2 つ目の `start` が `None`、`bar_start` が NaN は拒む
  - 起点 (M4)。 `offset_seconds` は 48000 Hz で直書きした表 (トラック 1 = 0.5 秒、トラック 2 = -1.25 秒) を返すクロージャ:
    - 0 個 → 1 個: `Fixed(2.0)`、`bar_start` 0.25、`start` 8.0 → `Track(1)`、2.25、10.0 (判定値と手の値の両方)
    - 1 個 → 2 個: 起点も時刻も変わらない
    - 2 個 → 1 個: 起点のトラック 1 を削除 → `Track(2)`、`bar_start` 0.25 → 2.0。 起点でないトラック 2 の削除では変わらない
    - 1 個 → 0 個: `Fixed(0.5)`、`bar_start` 0.25 のまま
    - 2 個 → 起点でないほう → 起点、の順に削除 → `Fixed(0.5)`、0.25 のまま (Review Focus 2)
    - 歌ってみたボーカルの追加と削除では変わらない。 `offset_seconds` が `None` を返す起点の削除は `None`
  - `with_*` のそれぞれが、ほかのすべての新しい項目を引き継ぐ (既存の `track_edits_keep_the_key_and_the_auto_pitch_record` を広げる)
  - `same_content` が、`song_key`・`tempo` の起点・層・拍子・`analyzed_karaoke`・`offset_by_hand`・トラックの `key` の 1 つだけが違う版を偽にする
- [ ] **Step 2: RED を確かめる。** `cargo test -p vox-model`。 新しいテストがアサーションで落ちる
- [ ] **Step 3: 実装し、`document.rs` と `history_growth.rs` の `deep_copy` に新しい項目を写す** (`with_song_key`・`with_tempo`・`with_analyzed_karaoke`)
- [ ] **Step 4: `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` が通る**
- [ ] **Step 5: コミット** `feat: テンポ・キー・手の印の型をドキュメントに加える`

---

### Task 2: テンポ・拍子・キー・判定の反映のコマンド

**Files:**
- Create: `crates/vox-core/src/tempo_edit.rs`、`crates/vox-core/src/tempo_edit_tests.rs`
- Modify: `crates/vox-core/src/command.rs`、`crates/vox-core/src/lib.rs`、`crates/vox-core/src/history_tests.rs` (コマンドの網羅があれば足す)

**Interfaces:**
- Consumes: Task 1 の型
- Produces:

```rust
// tempo_edit.rs
pub const TEMPO_BPM_MIN: f64 = 20.0;
pub const TEMPO_BPM_MAX: f64 = 400.0;
/// 起点の出力時刻の秒。 起点のトラックかソースがなければ None
pub fn tempo_origin_seconds(doc: &Document, registry: &SourceRegistry) -> Option<Seconds>;

// Command に加える (`at` は出力時刻の秒。 すべて setting_target は None)
SetTempoBpm { at: Seconds, bpm: f64, keep_beats: bool },   // keep_beats: 半分・2 倍
SetBarStart { at: Seconds },
AddTempoSection { at: Seconds },
RemoveTempoSection { at: Seconds },
ResetTempo,
SetTimeSignature { time_signature: TimeSignature },
ResetKey,
ApplyKaraokeAnalysis { track: TrackId, source: SourceHash, tempo: Option<TempoSections>, key: Option<[MusicalKey; 3]> },
SetTrackKey { track: TrackId, key: TrackKey },
```

規則 (`### 自動の値と手の値` の操作の表と `### 判定の実行と反映` の表を実装する。 ここには、表が決めていないことだけを書く):
- `at`・`bpm` が有限でなければ `None`。 結果が元の版と同じ内容なら `None`
- テンポの操作は、有効な区切りを写して変え、手の値に書く。 判定値だけのときの同じ値の `SetTempoBpm` は、写しただけの手の値を作る (版ができ、推定が消え、印は残る)。 手の値があるときの同じ値は `None`
- `SetTempoBpm` の `keep_beats` が偽なら、範囲の外を端に収める。 真なら、テンポがないときと、範囲の外のときに `None`
- 時刻は `t = at - 起点の秒`。 区切りの始まりとの比較には 1 µs (`SAME_TIME_SECONDS = 1e-6`) の許容を置く。 `t` を含む区切りは、`start <= t + 1e-6` の最後のもの。 その区切りの `start` より `t` が小さければ `start` にそろえる
- 吸い付き: 8 分音符の長さは `30 / bpm`。 最も近い位置は `bar_start + floor((t - bar_start) / 長さ + 0.5) * 長さ` (ちょうど中間は後ろ)。 区切りの範囲は `[start - 1e-6, 次の start - 1e-6)`。 範囲の外なら、範囲の中で最も近い位置、1 つもなければ `t`。 `start` より小さくなったら `start` にそろえる
- 吸い付くのは、区切りの印があり、かつ、使うカラオケがないか `analyzed_karaoke` が使うカラオケと同じときだけ
- `AddTempoSection` は、求めた時刻が今の区切りの始まりから 1 µs 以内なら `None`
- `ApplyKaraokeAnalysis` は、`track` が使うカラオケでない、または `source` がそのトラックの音源と違えば `None`。 「替わる」は `analyzed_karaoke != Some(track)`
- `SetTrackKey` は歌ってみたボーカルだけを受ける。 `SetKey` は、有効な値と同じなら `None` のまま
- `setting_target` の説明のコメントに、加えたコマンドを足す

- [ ] **Step 1: スタブと、`tempo_edit_tests.rs` のテストを書く。** 48000 Hz のカラオケ (補正 48000 フレーム = 1.0 秒) を使い、`at` は出力時刻で書く
  - **M2**: 判定値 120・手の値 90・拍子 3/4 で `ResetTempo` → 手の値が消え、3/4 のまま。 判定値だけ、手の値だけ、どちらもなし → `None`。 `ResetKey` も同じ 4 通り
  - **M3**: `bar_start` 0.5 で、補正 -48000・0・48000 のとき、`tempo_origin_seconds` + `bar_start` が -0.5・0.5・1.5。 `SetOffset` の前後で `tempo()` が等しい。 トランザクションの仮の版でも同じ
  - **M4**: 48000 Hz (補正 24000) と 44100 Hz (補正 -11025) のカラオケで、起点の削除の前後の小節の頭の出力時刻が 0.75 のまま (`bar_start` 0.25 → 1.0)。 続けて残ったカラオケを 44100 フレーム動かすと 1.75。 Undo 1 回で起点と時刻が戻る。 読み込み (`AddTrack`) も Undo 1 回で戻る
  - **M5**: テンポとキーの反映で `history_len` が 1 増える。 `### 判定の実行と反映` の 2 つの表のすべてのます。 手の値とトラックのキーは変わらない。 値が同じで `analyzed_karaoke` だけが違う → 版を作る。 両方とも判定できず、判定値がある (別のカラオケ) → 消して版を作る。 判定値がない → `None` で `analyzed_karaoke` も変わらない。 使うカラオケでないカラオケ、歌ってみたボーカル、音源の違う同じ `TrackId` (Review Focus 3) → `None`
  - **M6**: 区切り 2 つ (BPM 120、`start` 10.0 の BPM 150。 起点 1.0 秒) で、`at` 11.0 は 2 つ目、10.999 は 1 つ目だけを変える。 BPM 19.99→20、20→20、400→400、400.01→400。 半分・2 倍: 200→400 は通り、200.1→400.2 は `None`、40→20 は通り、39.9→19.95 は `None`。 テンポなし: `SetTempoBpm` 120 → `{start: None, 120.0, bar_start: 0.0, 印なし}`、ほかの操作と `keep_beats` は `None`。 `AddTempoSection` は同じ BPM と印を持ち、`start` = `bar_start`。 `at` 11.0 の `AddTempoSection` は `None`。 `RemoveTempoSection` は `at` 11.0 で 2 つ目を消し、10.999 では `None`。 拍子の選択で、小節の頭と `is_estimated` は変わらず、同じ拍子は `None`
  - **丸め** (Review Focus 1): 補正 14700 フレーム (44100 Hz。 1/3 秒) と `start` 0.1 で、`at` = `Seconds(14700.0 / 44100.0 + 0.1)` の BPM の変更が 2 つ目の区切りに効く
  - **M7**: BPM 120 (8 分音符 0.25 秒)、`bar_start` 0、印あり、起点 0 秒。 `SetBarStart` の `at` 1.124 → 1.0、1.125 → 1.25、1.126 → 1.25。 印なし → 1.124 のまま。 `start` 1.1 の区切り (BPM 120、`bar_start` 1.35) で `at` 1.2 → 1.1。 次の区切りの `start` が 2.1 のとき、1 つ目の区切りで `at` 2.09 → 2.0 (最も近い 2.0 は範囲の中)、`start` が 2.2・`at` 2.19 → 2.0 (最も近い 2.25 は範囲の外)。 範囲の中に 8 分音符の位置がない区切り (`start` 1.05、次の `start` 1.2、`bar_start` 0) で `at` 1.1 → 1.1。 BPM 121 で印が消え、`keep_beats` の 60 と、同じ 120 の確定では残る。 使うカラオケが未判定なら 1.124 のまま。 別のカラオケの反映で手の層の印だけが消え、BPM・`bar_start`・`start` は同じ
  - **M8**: 加えたコマンドのそれぞれを `Session::apply` し、`history_len` が 1 増え、Undo 1 回で `document()` が前の版と等しい
  - `SetTrackKey`: 歌ってみたボーカルに `Own(NoKey)` → 版ができ、曲のキーは変わらない。 同じ値とカラオケのトラックは `None`
- [ ] **Step 2: RED を確かめる。** `cargo test -p vox-core tempo_edit`
- [ ] **Step 3: 実装する**
- [ ] **Step 4: Task 1 の Step 4 と同じ 3 つが通る**
- [ ] **Step 5: コミット** `feat: テンポ・拍子・キー・判定の反映のコマンドを加える`

---

### Task 3: 手の印とレーンのドラッグ

**Files:**
- Modify: `crates/vox-core/src/command.rs` (`SetOffset`)、`crates/vox-app/src/timeline.rs` (`LaneTool::on_drag`)
- Test: `crates/vox-core/src/command.rs` の `mod tests`、`crates/vox-core/src/playback_tests.rs`、レーンのドラッグの既存のテストがある `crates/vox-app/src/` のファイル

**Interfaces:**
- Consumes: `Track::offset_by_hand`、`Document::used_karaoke`
- Produces: `Command::SetOffset` は、範囲に収めた後の値が変わるときだけ、歌ってみたボーカルならその印を、使うカラオケならすべての歌ってみたボーカルの印を真にする。 値が変わらなければ `None`

- [ ] **Step 1: テストを書く**
  - **M9**: 歌ってみたボーカルに 0 → `None`、1 フレーム → 印あり、Undo 1 回で補正 0・印なし。 使うカラオケに 1 フレーム → 2 つの歌ってみたボーカルの両方に印、カラオケには付かない、Undo 1 回ですべて戻る。 2 つ目のカラオケ、`OriginalMix`、`OriginalVocal` → どの印も付かない。 印のあるボーカルを 0 に戻しても印は残る
  - 端 (Review Focus 4): 補正が 172800000 (48000 Hz の上限) のとき 172800001 → `None`
  - **M10** (vox-app): レーンを動かしてから元の位置 (ずれ 0 フレーム) に戻して離す → `history_len` が変わらず印なし。 ずれ 1 フレームで離す → 1 増えて印あり。 1 フレームになる拡大率はテストの中で直書きする
  - **M10** (vox-core): `update_transaction_from_base` の `SetOffset` の更新で、リサンプラーが使い回される。 `playback_tests.rs` にある、`update_transaction` の `ReuseOffsetDrag` のテストと同じ観測で確かめる
- [ ] **Step 2: RED を確かめる** (使い回しのテストは、`resampler_policy` を常に `Build` にする変異で落ちることを確かめる)
- [ ] **Step 3: 実装する。** `on_drag` は `update_transaction_from_base` を呼ぶ
- [ ] **Step 4: Task 1 の Step 4 と同じ 3 つが通る**
- [ ] **Step 5: コミット** `feat: 開始位置を手で変えたボーカルに手の印を付ける`

---

### Task 4: 補正の記録と保存形式の版 8

**Files:**
- Modify: `crates/vox-model/src/{auto_pitch,document}.rs`、`crates/vox-core/src/{command,pitch_correction}.rs`、`crates/vox-app/src/{auto_correction,correction_result,guide}.rs`、`crates/vox-io/src/{project,project_format}.rs`
- Test: `crates/vox-io/src/project_tests.rs`、`crates/vox-core/src/{project_tests,autosave_tests,recovery_tests,pitch_marks_tests,pitch_correction_tests}.rs`、`crates/vox-app/src/app_tests/` と `auto_correction.rs` の、記録と版を直書きした箇所

**Interfaces:**
- Consumes: Task 1〜3
- Produces:

```rust
// auto_pitch.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoPitchRecord {
    pub keys: BTreeMap<TrackId, Option<MusicalKey>>,  // 補正したときの有効なキー (None は「キーなし」)
    pub reanalyzed: bool,
}
// document.rs
pub fn auto_pitch(&self) -> Option<&AutoPitchRecord>
// project.rs
pub fn migrate_project_v7_to_v8(value: Value) -> Value
pub fn migrate_history_v7_to_v8(value: Value) -> Value
```

記録の規則:
- 全体の補正は、対象のすべてのトラック (解析結果を持つ歌ってみたボーカル) の記録を、曲のキーで作り直す。 選んだ音符の補正は、そのトラックの記録がなければ足し、あれば変えない。 解析の反映で補正の値が消えたら `reanalyzed` を真にし、そのトラックの記録がなければ今の曲のキーで足す
- 本 feature では、補正に使うキーと、`auto_correction::notices` が比べる今のキーは、どちらも `doc.key()` のままとする (トラックのキーを使うのは f129)。 知らせは、記録のどれかのキーが `doc.key()` と違うときに出す

版 8 の JSON (`…` は今のまま。 例の値はそのまま golden に使ってよい):

```json
{
  "schema_version": 8,
  "document": {
    "next_track_id": 3,
    "tracks": [{ "…": "…", "offset": 0, "offset_by_hand": false, "key": null }],
    "key": { "detected": [{"tonic": 4, "mode": "major"}, {"tonic": 1, "mode": "minor"}, {"tonic": 11, "mode": "major"}],
             "manual": { "key": null } },
    "tempo": {
      "origin": { "track": 1, "seconds": null },
      "detected": [{ "start": null, "bpm": 113.98765432109876, "bar_start": 0.5, "on_detected_beats": true }],
      "manual": null,
      "time_signature": "4/4"
    },
    "analyzed_karaoke": 1,
    "auto_pitch": { "keys": [{ "track": 2, "key": null }], "reanalyzed": false }
  },
  "vocal_alignments": []
}
```

- 手の値がないことは `"manual": null`、手で選んだ「キーなし」は `"manual": {"key": null}`。 トラックの `key` は `null` が「曲のキーと同じ」、`{"key": null}` が「キーなし」、`{"key": {...}}` がキー
- `origin` は `track` と `seconds` の片方だけが値を持つ。 `history.bin` の `versions` の各要素も同じ 4 つ (`key`・`tempo`・`analyzed_karaoke`・`auto_pitch`) を持つ。 書く側と読む側は `DocumentJson` と `VersionJson` で同じ関数を使う
- `vocal_alignments` は配列であることだけを確かめ、`ProjectData` には持たない (f135 が使う)
- 誤りにするもの: `TempoSections::new` が拒む値、知らない拍子、`origin` が両方 `null` か両方に値、`origin` がその版の使うカラオケと違う (`### 保存形式の版 8` の節と f124 の規則)、`tonic` が 12 以上、`detected` のキーが 3 つでない、`auto_pitch.keys` の同じトラックの重なり。 `analyzed_karaoke` と `auto_pitch.keys` のトラックは、版になくてもよい
- 移行は `### 保存形式の版 8` の表のとおり。 `history` は `versions[].tracks` のハッシュから `tracks` を引き、版ごとに起点と記録を決める。 オブジェクト以外や型の違うものは変えずに通し、読む側に誤りとさせる。 使うカラオケがなければ `{"track": null, "seconds": 0.0}`

- [ ] **Step 1: スタブとテストを書く**
  - 記録: 既存の `pitch_correction_tests.rs` の期待値を `keys` に直す。 加えて、2 つのトラックの全体の補正 → 両方の記録。 1 つだけの記録があるとき、もう一方の音符の補正 → 足される、同じトラックの音符の補正 → キーを変えた後でも元の記録のまま
  - **M11**: 版 7 の `project.json` と `history.bin` を直書きする。 キーが値 → `manual`、`null` → 未判定。 ボーカルの補正 0・1・-1 → 印が偽・真・真、カラオケの補正 1 → 偽。 記録のキーが値と `null` のそれぞれで、解析結果を持つボーカル 2 つに写り、解析結果のないボーカルには写らない。 版ごとにトラックの構成と記録が違う 3 つの版で、それぞれの版の構成に写り、起点も版ごと (カラオケなしの版は固定の 0 秒)。 トラックを版どうしで共有したまま。 開いた後に Undo・Redo ができる (vox-core の `project_tests.rs`)
  - 版 1〜6: 版のループのテスト (5 か所) に 7 を足す。 版 6 で補正 1 のボーカルが、音符の時刻の読み替えと手の印の両方を受ける (Review Focus 5)
  - **M12**: 新しい項目すべてに既定でない値を入れた版 (BPM 113.98765432109876、区切り 2 つ、判定値と手の値の両方) を、`write_project` と `read_project`、自動保存と復旧で往復し、`project` と `history` が等しい
  - **M13**: 区切り 0 個は `CannotOpen`、1 個は開ける。 `start` が 10.0・10.0 は `CannotOpen`、10.0・10.5 は開ける。 `bpm` 0・-1、拍子 `"7/8"` は `CannotOpen`。 起点が、カラオケがあるのに固定の秒、版にないトラック、2 つ目のカラオケ、カラオケがないのにトラック → `CannotOpen`。 `history.bin` だけが壊れていれば `history: None`。 `analyzed_karaoke` が版にないトラックなら開ける。 `vocal_alignments` が欠けているか、オブジェクトなら `CannotOpen`
  - 版 7 を今の版として直書きしたテストと golden を版 8 にし、版 8 を「新しい版」としているテストを版 9 にする
- [ ] **Step 2: RED を確かめる。** `cargo test -p vox-io`、`cargo test -p vox-core`
- [ ] **Step 3: 実装する。** `Migrations` の列に足し、`Migrations` の説明の版を 8 に直す
- [ ] **Step 4: Task 1 の Step 4 と同じ 3 つが通る**
- [ ] **Step 5: コミット** `feat: 補正の記録をトラックごとにし、保存形式を版 8 にする`

---

### Task 5: 文書 (M14)

**Files:**
- Create: `docs/adr/0043-tempo-key-layers-and-schema-v8.md`
- Modify: `docs/adr/0038-auto-layer-key-and-schema-v5.md`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1: ADR 0043 を書く。** `- 対象クレート: なし`、`- 日付: 2026-12-22`、`- 状態: 採用`。 節の構成は ADR 0038 に合わせる。 内容は、2 層 (`Layered` を使わない理由)、起点の持ち方、トラックのキーと補正の記録 (記録をトラックに置かない理由)、手の印を `Track` に置く理由、版 8 と移行 (JSON の関数で行う理由)
- [ ] **Step 2: ADR 0038 に、「知らせに要るのは全体の補正のキーだけ」とキーの持ち方を ADR 0043 が改めたことの参照を加える。** 元の決定の文は書き換えない。 `docs/adr/README.md` には ADR の一覧がないため、何も加えない (ファイルを読み、一覧があれば足す)
- [ ] **Step 3: feature doc の `### 文書` の `spec.md`・`tech-spec.md`・`glossary.md` の項目を直す。** 画面の動きは書かない。 `tech-spec.md` はドキュメントの構成、`## 編集と Undo/Redo` のコマンド、`## 永続化` の版 8 と移行を、コードの名前と一致させる
- [ ] **Step 4: 文書に書いた型・関数・コマンドの名前が `crates/` にあることを `grep` で 1 つずつ確かめる。** `pwsh scripts/check-adr.ps1` の最後の行が `True`
- [ ] **Step 5: コミット** `docs: テンポとキーの 2 層と版 8 を ADR と仕様書に書く`
