# オリジナルの組と曲の時間の対応 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** オリジナルのトラックをまとめて前後に動かせるようにし、曲の時間の対応と試した結果を保存する形と、後の設計が読む関数を作る (Issue #497、f233)。

**Architecture:** 組は保存せず、`vox-core` の新しい `original_group.rs` がドキュメントと登録簿から毎回求める。 連動は `Command::SetOffset` の適用の中で行うので、画面のドラッグと数値の欄は変えない。 曲の時間の対応 (`SongMap`) は `Document` の版に、試した結果は版の外 (`SongAlignmentStore`) に持ち、保存形式の版 13 に書く。

**Tech Stack:** Rust、egui/eframe、serde_json。 依存は足さない。

**Spec:** [f233](../specs/2026-12-29-f233-original-group-offset.md)、[design doc](../specs/2026-12-29-song-alignment-design.md) (`## 設計` の各「契約」が決まりの正本)

## Global Constraints

- 組、組の開始位置、組を動かす、手の印、加えるとき、対応、読む関数、試した結果、版 13 の決まりは、design doc の同じ名前の「契約」の節を正とする。 実装の前に、自分のタスクの節を読む
- 画面の文言は 1 文字も変えない: チェック `オリジナルと一緒に動かす`、ホバー `オンにすると、オリジナル音源と一緒に動きます。 外すと、このトラックだけを動かせます`
- 常に出る説明文は足さない。 見た目は `docs/design-system.md` に合わせる
- 今の保存形式は版 12。 この変更で版 13 になり、「新しい版」の例は 14 になる
- 曲の位置合わせの自動の開始、ジョブ、②-1 の行、「解析」メニューは作らない (f234)。 対応と試した結果を画面から使わない
- `vox-analysis` は変えない (ほかのセッションが `match_notes` を直している)
- 組を動かしても、音符、解析結果の `Arc`、レンダリングの結果は変わらない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。 時間では待たない。 画面のテストは文字の形や幅によらないようにする
- コード内の識別子は英語、コメントとコミットの要約は日本語。 コミットは `<種別>: <要約> (#497)` の形
- 曲名、人の名前、個人のパスを、コード、文書、コミットに書かない
- docs の行番号は古いことがある。 関数名で探す

## Review Focus

1. 組の端の 1 本が限度にあり、さらに同じ向きへ動かす: 位置も手の印も履歴も変わらない (Task 2)
2. レートの違う組を、片方では 1 サンプルに満たない量だけ動かす: 落ちず、丸めて 0 のトラックはそのまま、動いた分だけ 1 回で戻る (Task 2)
3. 分離したボーカルの WAV を「オリジナルボーカル」や「オリジナル音源」として読み込む: 前者は分離元の曲の組、後者は自分のハッシュの曲の組に入る (Task 2)
4. ドラッグの最中に読み込みが終わる: 確定の後に加わり、動かした後の組の開始位置に入る (Task 3)
5. 再生中に、オリジナル 3 本を鳴らしたまま組をドラッグする: リサンプラーを作り直さず、指示は 1 回の更新で 1 本につき 1 つである (Task 2)

## 「実装計画で決めること」への答え

| 項目 | 決めたこと |
| --- | --- |
| 組を求める関数 | `original_group.rs` の `original_group(document, registry, track) -> Option<OriginalGroup>` (`Song(SourceHash)` か `Single(TrackId)`)。 使い回さない。 トラックの数だけの走査で、ドラッグの更新 1 回に数回しか呼ばない |
| `AlignOriginals` の引数 | `Command::AlignOriginals { placement: OriginalsPlacement }`。 組の開始位置と対応は `Option<GroupPlacement>` にまとめ、「開始位置を変えずに対応を変える」を作れない形にする |
| 限度を超えたことの伝え方 | 公開の関数 `place_originals(document, registry, &placement) -> Result<Document, PlacementRefusal>` (`OutOfRange`、`Unchanged`、`Invalid`)。 コマンドの適用は同じ関数を `.ok()` で使う。 呼ぶ側 (f234) は、適用の前にこの関数で理由を知る |
| 秒とサンプルの変換と丸め | 動く量 δ (秒、`f64`) = (渡したトラックの新しい値 − 今の値) ÷ そのレート。 組の全部の「限度までの残り ÷ レート」の範囲に δ を収める。 各トラックは `今の値 + (δ × レート).round()` を自分の限度に収める。 δ が収まっていれば、渡したトラックは渡された値そのものにする。 絶対の秒からは `(秒 × レート).round()` |
| 加えるときの規則の層 | vox-core のコマンドの適用 (`AddTrack` と `ApplySeparation`)。 ミュートは今のまま `Document::with_track_added` が当てる。 版の外の試した結果は、`Session::apply_now` が `AddTrack` の適用の後に消す (Undo/Redo は `apply_now` を通らないので当たらない) |
| リサンプラーの使い回し | 今の仕組みのまま (`ResamplerPolicy::ReuseOffsetDrag` は、コマンドが `SetOffset` なら変わった全部の流れに当たる)。 指示の数は、リサンプルが要る 1 本につき 1 回の更新で 1 つで、キューは 256 件、あふれた分は `pending` に残る。 テストで数を確かめる |
| 移行関数 | `migrate_project_v12_to_v13`、`migrate_history_v12_to_v13` |
| チェックの余白 | 「サンプル数」の行の下に、今の行の間 (`item_spacing` 6 px) で、`theme::with_row_height(ui, theme::CHECK_ROW_HEIGHT, …)` の中に置く。 字下げはしない |
| 直すテスト | 下の各 Task の「直す既存のテスト」 |
| 具体値 | 各 Task のテストの手順 |

---

### Task 1: データの型と保存形式の版 13

**Files:**
- Create: `crates/vox-model/src/song_map.rs`、`crates/vox-model/src/song_alignment.rs`
- Modify: `crates/vox-model/src/{lib,track,document}.rs`、`crates/vox-io/src/{project,project_format}.rs`、`Track` と `ProjectData` を直接組み立てている所 (`git grep -n "offset_by_hand:"` と `git grep -n "vocal_alignments:"` で探す。 本番では `vox-core` の `autosave.rs`・`project_session.rs`)、`crates/vox-core/src/lib.rs` (再公開)
- Test: 上の `#[cfg(test)]`、`crates/vox-io/src/project_tests.rs`

**Interfaces — Produces** (vox-core からも再公開する):

```rust
// song_map.rs
/// 曲の時間の対応の 1 点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongMapPoint { pub source: Seconds, pub mapped: Seconds }
/// 曲の時間の対応。 中身は非公開で、条件に合わない列からは作れない。
#[derive(Debug, Clone, PartialEq)]
pub struct SongMap { /* song, karaoke: SourceHash, points: Arc<[SongMapPoint]> */ }
impl SongMap {
    pub fn new(song: SourceHash, karaoke: SourceHash, points: Vec<SongMapPoint>) -> Option<SongMap>;
    pub fn song(&self) -> SourceHash;
    pub fn karaoke(&self) -> SourceHash;
    pub fn points(&self) -> &[SongMapPoint];
    pub fn map(&self, source: Seconds) -> Seconds;      // 点の間は直線、外は端の区間の傾き
    pub fn inverse(&self, mapped: Seconds) -> Seconds;
}
// song_alignment.rs
/// 曲の位置合わせを試した結果。 位置は「組の開始位置 − カラオケの開始位置」の秒。
#[derive(Debug, Clone, PartialEq)]
pub struct SongAlignmentRecord {
    pub song: SourceHash, pub karaoke: SourceHash,
    /// 反映する直前の相対の位置。
    pub original: Seconds,
    /// 合わなければ `None`。
    pub found: Option<SongAlignmentFound>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongAlignmentFound { pub position: Seconds, pub partial: bool, pub tempo_differs: bool }
// track.rs: Track に pub follows_original: bool (offset_by_hand の次)。 with_track_added は true
// document.rs: song_maps: Vec<SongMap> (曲のハッシュの順。 曲ごとに高々 1 つ)
impl Document {
    pub fn song_maps(&self) -> &[SongMap];
    pub fn song_map(&self, song: &SourceHash) -> Option<&SongMap>;
    pub fn with_song_map(&self, map: SongMap) -> Document;          // 同じ曲は置き換える
    pub fn without_song_map(&self, song: &SourceHash) -> Document;
}
// vox-io ProjectData に pub song_alignments: Vec<SongAlignmentRecord>
```

この Task では、vox-core が `ProjectData::song_alignments` に空の `Vec` を渡す (Task 3 で置き場所をつなぐ)。

- [ ] **Step 1: スタブを置き、vox-model のテストを書く**
  - `song_map_needs_two_points_that_increase`: 点 0 個と 1 個は `None`、`[(0,0),(1,1)]` は `Some`。 `[(0,0),(0,1)]`、`[(0,0),(1,0)]`、`[(1,1),(0,2)]`、NaN・無限大を 4 か所のそれぞれに入れたものは `None`
  - `song_map_allows_a_first_point_with_different_values`: `[(1,2),(3,5)]` は `Some`
  - `song_map_is_linear_between_points_and_extends_the_end_slopes`: 点 `(10,10) (20,30) (40,40)`。 `map`: 10→10、15→20、20→30、30→35、40→40、0→−10、60→50。 `inverse` はその逆。 `assert_eq!` で確かめる
  - `document_holds_one_map_per_song`: 曲 1 と 2 に入れて 2 つ、曲 1 を置き換えても 2 つ、曲 1 を消すと 1 つ。 トラックの設定の変更、追加、削除、`with_track_analysis` で変わらない
  - `new_tracks_follow_the_original_in_every_role`: 5 つの役割で `follows_original` が真
  - 今ある `same_content` のテストの表に、`follows_original` だけの違いと `song_maps` だけの違いを足す
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-model song_map` などで、アサーションで落ちる
- [ ] **Step 3: vox-model を実装し、GREEN を確かめる** — `same_content` と `same_track_content` は分解のパターンに項目を足す
- [ ] **Step 4: vox-io の書く側と読む側、移行のテストを書く** (`project_tests.rs`)
  - 書く形: トラックの `"follows_original"` は `"offset_by_hand"` の直後、`"song_maps"` は `document` と `versions[]` の `"transpose_semitones"` の直後、`"song_alignments"` は最上位の `"vocal_alignments"` の直後。 `{"song": "…64 桁…", "karaoke": "…", "points": [[0.5, 0.5], [10.25, 10.0]]}` と `{"song": …, "karaoke": …, "original": -1.25, "found": {"position": 0.1, "partial": true, "tempo_differs": false}}`、`"found": null` を literal の JSON で確かめる
  - 往復: 上の値と、`follows_original: false`、2 つの版で違う `song_maps` が、`project.json` と `history.bin` のどちらでも同じに戻る
  - 不正 (design doc `### 契約: 保存形式の版 13` の箇条を 1 つずつ): 鍵がない (トラック、`document`、`versions[]`、最上位、項目の中の各鍵)、型が違う (`follows_original: 1`、`points` の要素が 1 個と 3 個、`partial: null`)、ハッシュが 63 桁と大文字、JSON で表せる非有限の代わりの `null`、同じ `song` が 2 回、点が 1 つ、点の値が同じ。 `project.json` は `OpenError::CannotOpen`、`history.bin` は `history: None`
  - 不正にしない: `song` と `karaoke` がどのトラックにもない、最初の点の 2 つの値が違う、歌ってみたボーカルの `follows_original` が偽、点が 2 つ
  - 移行 (版 12 → 13): 5 つの役割 × 開始位置 −1・0・1 で、`offset_by_hand` はオリジナルの 3 つの役割の −1 と 1 だけが真になり、ほかは元の値のまま (元が真の歌ってみたボーカルは開始位置 0 でも真)。 `follows_original` はすべて真、`song_maps` と `song_alignments` は空、`offset` は変わらない。 `history.bin` も同じで、版どうしのトラックの共有が保たれる
  - 版 1〜12 のそれぞれのファイルが開け (今ある版ごとの保存の補助を使う)、版 13 が開け、版 14 は `OpenError::NewerVersion`。 `history.bin` だけが版 14 のときも、今までと同じく `OpenError::NewerVersion`
- [ ] **Step 5: RED を確かめる**
- [ ] **Step 6: vox-io を実装する** — 移行は `Migrations::default()` の 2 列の末尾に足し、doc comment の「現在の版 (12)」も直す。 鍵はすべて必須 (`#[serde(default)]` を使わない)。 点は `Vec<(f64, f64)>` で読み、検査は `SongMap::new` に任せる。 曲の重複は読む側で拒む
- [ ] **Step 7: 直す既存のテスト** — 版 12 の期待を 13 に、「新しい版」の例の 13 を 14 に替える: `project_tests.rs` (`s8_a_newer_schema_version_is_not_opened`、`v13-*` の 4 つの例、`"schema_version": 12` の literal の JSON、必須の鍵の一覧)、`vox-app/src/app_tests/autosave.rs` の `set_value(text, "schema_version", "13")` 2 か所、vox-core のテストに残る版の literal。 版 12 の形を作っているテストのうち、版 12 を名指ししているものは版 12 のままにして移行を確かめる。 期待を本番の関数で作らない
- [ ] **Step 8: 検査** — `cargo test -p vox-model`、`cargo test -p vox-io`、`cargo test -p vox-core`、`cargo test -p vox-app`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check`
- [ ] **Step 9: Commit** — `feat: 曲の時間の対応と連動の設定を持ち、版 13 で保存する (#497)`

### Task 2: 組と連動、手の印、連動のオンとオフ

**Files:**
- Create: `crates/vox-core/src/original_group.rs`、`crates/vox-core/src/original_group_tests.rs`
- Modify: `crates/vox-core/src/{command,separation_result,lib}.rs`
- Test: `command.rs` の `m9_*`、`playback_tests.rs`、`effective_transpose_tests.rs`、`export_mix_tests.rs`

**Interfaces — Consumes:** Task 1 の `Track::follows_original`。 今ある `is_prepared`、`SourceRegistry::get`、`FrameOffset::limit`

**Interfaces — Produces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginalGroup { Song(SourceHash), Single(TrackId) }
/// トラックの組。 オリジナルの 3 つの役割でなければ `None`。
pub fn original_group(document: &Document, registry: &SourceRegistry, track: &Track) -> Option<OriginalGroup>;
/// トラックだけで決まる曲 (オリジナル音源は自分の音源、分離の印のあるオリジナルボーカルとオリジナルカラオケは分離元)。 ほかは `None`。
pub(crate) fn own_song(track: &Track, registry: &SourceRegistry) -> Option<SourceHash>;
/// 曲の組の開始位置。 その曲のトラックがなければ `None`。
pub fn group_start(document: &Document, registry: &SourceRegistry, song: &SourceHash) -> Option<Seconds>;
/// 別に用意したボーカル (分離の印のないオリジナルボーカル) か。
pub fn is_prepared_original_vocal(track: &Track, registry: &SourceRegistry) -> bool;
// command.rs
Command::SetFollowsOriginal { track: TrackId, on: bool }
```

- `has_prepared_original_vocal` は `is_prepared_original_vocal` を使う
- `set_offset`: 歌ってみたボーカルとカラオケは今のまま。 オリジナルは組の全部を動かす (上の表の丸め)。 組のどれかの音源が登録簿になければ `None`。 渡したトラックの値が変わらなければ `None`
- 手の印は、値が変わるとき、曲の組では `own_song` を持つ全部と渡したトラックに、単独ではそのトラックに付ける (位置が丸めで動かなかったトラックにも付く)
- `SetFollowsOriginal`: 別に用意したボーカル以外と、今と同じ値では `None`。 位置も手の印も変えない。 `setting_target` は `SetMute` と同じ `Some(track)`、`clears_alignment_reports` は真
- `Command` と `SetOffset` の doc comment を、組の決まりに合わせて直す

- [ ] **Step 1: スタブを置き、`original_group_tests.rs` を書く** — 48000 Hz の音源を基本とし、曲 1 = 原曲 (音源 1)、分離した 2 本 (音源 2・3、`mark_source` で分離元を音源 1 にする。 補助の分離元が固定なら、分離元を渡せるように広げる)、別に用意したボーカル (音源 4)
  - T1: 4 本のそれぞれに `SetOffset` +480 → 4 本とも +480。 `undo` 1 回で全部 0。 参照切れ (`register_missing`)、非表示、ミュートのトラックも動く
  - T1/T4 レート違い: 原曲 48000 Hz、ボーカル 44100 Hz。 原曲を +480 → ボーカル +441。 ボーカルを +441 → 原曲 +480。 原曲を +1 → ボーカル +1、ボーカル (44100) と原曲 (96000) で原曲を +1 → ボーカル 0 のまま原曲だけ 1、`undo` で戻る
  - T2: 2 曲と、別に用意したボーカル: 曲 2 を動かすと曲 2 の組だけ、曲 1 を動かすと曲 1 とボーカル。 曲 0 で 2 本のボーカルは互いに動かない。 同じ音源の原曲を 2 本読み込むと一緒に動く。 原曲を消した後、分離した 1 本を動かすと、残りとボーカルが動く。 曲 1 の全部を消すと、ボーカルは曲 2 と動き、消した時点では位置が変わらない。 `mark_source` で後から印を付けた時点では、ドキュメントは同じ
  - T3: カラオケ、歌ってみたボーカル、印のある音源を持つ役割カラオケのトラックを動かしても、オリジナルの位置と印は変わらない。 印のある音源のオリジナル音源は、自分の音源の曲になる
  - T4: 48000 Hz で組が `[172_799_999, 0]` のとき、後ろへ +10 → `[172_800_000, 1]`。 もう一度 +10 → `None`。 前も `[-172_799_999, 0]` で同じに確かめる。 そろっていない `[100, 250]` に +50 → `[150, 300]`
  - T5 (モデル): オフのボーカルは、自分だけが動き、組を動かしても残る。 切り替えは位置を変えず、履歴 1、`undo` で戻る。 オンに戻すと `[0, 30]` から +10 で `[10, 40]`。 印が付くと、オフのままでも組と動き、`SetFollowsOriginal` は `None`
  - T7: 原曲、分離した 1 本、ボーカルのどれを +1 しても、原曲と分離した 2 本に印。 ボーカルには、それを動かしたときだけ。 単独 (曲なし、オフ) のボーカルは自分だけ。 今と同じ値では印も履歴もない。 `begin_transaction` → `update_transaction_from_base` +480 → 0 → `commit_transaction` で、履歴 0、印なし。 `discard_transaction` でも同じ
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-core original_group`
- [ ] **Step 3: 実装し、GREEN を確かめる**
- [ ] **Step 4: 直す既存のテスト** — `m9_the_other_karaoke_and_the_original_tracks_mark_nothing` を、2 本目のカラオケだけの `m9_the_other_karaoke_marks_nothing` にする (オリジナルの分は上の T7)。 `offsets`・`marks` の補助とほかの `m9_*` の期待は変えない
- [ ] **Step 5: 再生、書き出し、移調量のテストを足す** (本番コードを変えずに通るはずなので、変異で確かめる)
  - `playback_tests.rs` `t8_dragging_a_group_while_playing_reuses_every_resampler`: 44100 Hz の出力で 48000 Hz の 3 本の組 (ミュートなし) を再生しながら、`update_transaction_from_base` で 441・882・1323 と動かす。 `resamplers_built` は増えず、エンジンへ送った数は 1 回の更新で 3 (補充の分は、今ある `r1`・`r2` のテストと同じ数え方で分ける)。 確定の後、3 本とも動いた後の位置で鳴る (`playback_tests.rs` の番号付きの音で、動いた量を出力のサンプルで確かめる)
  - `export_mix_tests.rs` `t8_moving_the_group_does_not_change_the_export`: カラオケ、歌ってみたボーカル、ミュートを外したオリジナル 2 本。 組を動かす前と後の書き出しの WAV のバイト列が同じ
  - `effective_transpose_tests.rs` `moving_the_group_does_not_change_the_value`: 推定値が出る今の例で、組を動かしても `effective_transpose` が同じで、`estimations` が増えない
  - 組を動かした後も、組のトラックの `analysis` のフレーズが `Arc::ptr_eq` で、音量・パン・フェード・ミュート・ソロ・表示・名前が同じ
- [ ] **Step 6: 検査** — `cargo test -p vox-core`、clippy、fmt
- [ ] **Step 7: Commit** — `feat: オリジナルの組をまとめて前後に動かせるようにする (#497)`

### Task 3: 加えるときの規則と、試した結果の置き場所

**Files:**
- Create: `crates/vox-core/src/song_alignment_store.rs`、`crates/vox-core/src/song_alignment_store_tests.rs`
- Modify: `crates/vox-core/src/{command,separation_result,session,project_session,autosave,history_growth,lib}.rs`、`crates/vox-core/benches/baseline.rs`
- Test: `original_group_tests.rs`、`separation_result_tests.rs`、`separation_job_tests.rs`、`project_tests.rs`、`recovery_tests.rs`

**Interfaces — Consumes:** Task 1 の `SongAlignmentRecord`、`Document::without_song_map`。 Task 2 の `own_song`、`original_group`、`group_start`

**Interfaces — Produces:**

```rust
#[derive(Debug, Default)]
pub(crate) struct SongAlignmentStore { /* BTreeMap<SourceHash, SongAlignmentRecord> */ }
// from_load(Vec<…>)、set、get(&SourceHash)、remove(&SourceHash)、
// referenced_by(&[Arc<Document>], &SourceRegistry) -> Vec<SongAlignmentRecord> (曲のハッシュの順)
impl Session {
    /// 曲の位置合わせを試した結果を持つ。 同じ曲の結果は置き換える。 版は増えず、「未保存の変更あり」も変わらない。
    pub fn set_song_alignment(&mut self, record: SongAlignmentRecord);
    pub fn song_alignment(&self, song: &SourceHash) -> Option<&SongAlignmentRecord>;
}
```

- 加えるときの規則は、`Document::with_track_added` の後に当てる vox-core の関数 1 つにまとめ、`AddTrack` と `ApplySeparation` の両方が使う。 「加える前の状態」は、コマンドを当てる前の版で見る。 `ApplySeparation` は 2 本加えるので、2 本とも反映の前の版で決める
- 位置は `group_start` の秒を、加えるトラックのレートで丸めた値にする。 `ApplySeparation` の doc comment の「オリジナル音源と同じ開始位置」も直す
- 版にある曲は `own_song` で見分ける。 `referenced_by` は、置き場所が空なら版を走査しない。 版の全部の曲を 1 回集めてから絞る
- `Session` は `vocal_alignments` と同じ経路 (保存、自動保存、復旧の強制の自動保存、開く、新規プロジェクト、`install`) で運ぶ

- [ ] **Step 1: スタブを置き、テストを書く**
  - T6 (`original_group_tests.rs`): 組が +480 にあるとき、オリジナル音源 (同じ音源)、印のあるオリジナルボーカル、別に用意したボーカルを `AddTrack` → どれも +480。 44100 Hz の音源なら +441。 印のある組では前の 2 つに手の印が付き、別に用意したボーカルには付かない。 手の印が別に用意したボーカルだけにあるときは付かない。 別に用意したボーカルだけが +480 にある所へ原曲 → 0。 違う曲の原曲 → 0。 カラオケと歌ってみたボーカル → 0
  - T6 対応: 曲 1 の `SongMap` を持つ版で、曲 1 のトラックが 0 本なら、原曲の `AddTrack` で対応が消え、`undo` 1 回でトラックと対応が戻る。 分離した 1 本が残っていれば消えない。 別に用意したボーカルを加えても、曲 2 を加えても消えない。 対応は `push_version_for_test` で入れる
  - T6 結果: 同じ条件で `song_alignment` が `None` になり、`undo` でも戻らない。 `redo` では、新しく入れた結果が消えない
  - ドラッグの最中の `AddTrack`: 組を +480 まで動かす途中に `apply(AddTrack)`、確定の後、+480 に加わる
  - 分離 (`separation_result_tests.rs`): 組の開始位置が一番上の原曲の位置になる。 同じ音源の原曲 2 本の位置が違い、下の 1 本から分離したとき、上の位置に加わる。 原曲に手の印があれば、加えた 2 本に付く。 音源だけを替える反映では、位置も印も変わらない
  - 置き場所: `set` は置き換える。 `referenced_by` は、Redo の側の版だけにある曲も返し、どの版にもない曲は返さない。 分離した 1 本だけがある版の曲も返す
  - T11 (`project_tests.rs`、`recovery_tests.rs`): 開始位置 (4 本)、`follows_original: false`、`SongMap`、`found` がある結果と `null` の結果が、保存して開き直しても、自動保存から復旧しても同じ。 開き直した後の `undo` で、前の版の位置と対応に戻る。 どの版にもない曲の結果は、書いた `project.json` にない。 結果を入れただけでは `is_dirty` (今ある未保存の判定の関数) が変わらない。 新規プロジェクトで結果は空になる
- [ ] **Step 2: RED を確かめる**
- [ ] **Step 3: 実装し、GREEN を確かめる**
- [ ] **Step 4: 直す既存のテスト** — `separation_result_tests.rs` の、原曲に手の印がある例 (開始位置 960) は、加えた 2 本にも印が付く期待に替える。 `history_growth.rs` は `vocal_alignments` と同じ形で `song_alignments` を足し、数の上限の期待が変わるなら理由を報告に書く
- [ ] **Step 5: 検査** — `cargo test -p vox-core`、`cargo test -p vox-app`、clippy、fmt
- [ ] **Step 6: Commit** — `feat: オリジナルを組の位置に加え、位置合わせの結果の置き場所を作る (#497)`

### Task 4: 読む関数と、位置と対応を入れるコマンド

**Files:**
- Create: `crates/vox-core/src/original_time.rs`、`crates/vox-core/src/originals_placement.rs` と、それぞれの `_tests.rs`
- Modify: `crates/vox-core/src/{command,lib}.rs`

**Interfaces — Consumes:** Task 1 の `SongMap`。 Task 2 の `original_group`、`group_start`、`own_song`、`is_prepared_original_vocal`

**Interfaces — Produces:**

```rust
/// 音源が登録簿になければ `None`。 どの版で求めるかは呼ぶ側が渡す。
pub fn original_to_output(document: &Document, registry: &SourceRegistry, track: &Track, time: Seconds) -> Option<Seconds>;
pub fn output_to_original(document: &Document, registry: &SourceRegistry, track: &Track, output: Seconds) -> Option<Seconds>;

#[derive(Debug, Clone, PartialEq)]
pub struct GroupPlacement { pub start: Seconds, /* None は前の対応を消す */ pub song_map: Option<SongMap> }
#[derive(Debug, Clone, PartialEq)]
pub struct OriginalsPlacement {
    pub song: SourceHash,
    /// `None` は、組の開始位置も対応も変えない。
    pub group: Option<GroupPlacement>,
    /// 別に用意したボーカルと、組の開始位置からの相対の秒。
    pub vocals: Vec<(TrackId, Seconds)>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementRefusal { OutOfRange, Unchanged, Invalid }
pub fn place_originals(document: &Document, registry: &SourceRegistry, placement: &OriginalsPlacement) -> Result<Document, PlacementRefusal>;
Command::AlignOriginals { placement: OriginalsPlacement } // 適用は place_originals(..).ok()
```

- `Invalid`: その曲のトラックがない、秒が有限でない、`song_map` の曲が違う、`vocals` に重複か、その組に入っていない (別に用意したボーカルでない、連動がオフ、違う曲) トラックがある、音源が登録簿にない。 判定は `Invalid`、`OutOfRange`、`Unchanged` の順
- 丸めた値が限度を超えたら `OutOfRange` (ちょうどは入れる)。 寄せない
- 相対の位置のないボーカルは、組の開始位置の動いた秒だけ動かす。 `group` が `None` なら動かさない
- `setting_target` は `None`、`clears_alignment_reports` は偽

- [ ] **Step 1: スタブを置き、テストを書く**
  - T10: 48000 Hz。 カラオケ (音源 9)、組の開始位置 2.0 秒、対応 `(10,10) (20,30)`。 原曲の時刻 15 秒 → 出力 `2 + 20 = 22`。 組に対して +1.0 秒にある別に用意したボーカルの 14 秒 → 22。 分離した 2 本の 15 秒 → 22。 点の外: 原曲 5 秒 → `2 + 0 = 2`、25 秒 → `2 + 40 = 42`。 最初と最後の点 10 → 12、20 → 32。 `output_to_original` は上の逆
  - T10 聴こえる位置: 対応がない、連動がオフのボーカル、カラオケの音源が違う、カラオケがない、歌ってみたボーカル (開始位置 0.5 秒) → 開始位置 + 時刻。 カラオケを同じ音源に戻すとまた当たる。 使うカラオケは 1 本目だけを見る
  - T10 平行: 組を `SetOffset` で +48000 動かすと、どのトラックの出力もちょうど 1 秒増える
  - T9: 原曲 `+100`、分離した 2 本 `+200`・`0`、ボーカル A `+500`、B `+700`。 `start: 1.0`、対応あり、`vocals: [(A, 0.25)]` → `48000, 48000, 48000, A 60000, B 48600` で、対応が入る。 `undo` 1 回で位置と対応が戻る。 手の印は、真も偽も変わらない
  - T9 `group: None`、`vocals: [(A, 0.25)]` → A だけが `100 + 12000 = 12100`。 対応は変わらない
  - T9 `song_map: None` → 前の対応が消える。 位置が同じで対応だけが変わるときも版が 1 つ増える
  - T9 限度: `start: 3600.0` は入り (`172_800_000`)、`3600.0 + 1/48000` は `OutOfRange` で版も履歴も同じ。 前も同じ。 ボーカルだけが超えるときも、どれも動かない
  - T9 `Unchanged`: 同じ位置と同じ対応。 1 サンプルの差 (`start` が 1/48000 秒後ろ) は入る。 `Invalid` の各条件を 1 つずつ
  - トランザクションの仮の版に `update_transaction` で渡しても何も変わらない。 歌い出しの結果の行が残る (今ある `alignment_reports` のテストと同じ形)
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-core original_time`、`cargo test -p vox-core originals_placement`
- [ ] **Step 3: 実装し、GREEN を確かめる**
- [ ] **Step 4: 検査** — `cargo test -p vox-core`、clippy、fmt
- [ ] **Step 5: Commit** — `feat: オリジナルの時刻を読む関数と、位置と対応を入れるコマンドを足す (#497)`

### Task 5: 「詳細」のチェックと画面のテスト

**Files:**
- Modify: `crates/vox-app/src/inspector.rs`
- Create: `crates/vox-app/src/app_tests/original_group.rs` (`app_tests.rs` に登録する)

**Interfaces — Consumes:** `Command::SetFollowsOriginal`、`vox_core::is_prepared_original_vocal`

- `Panel::show` の「サンプル数」の行の下に、`is_prepared_original_vocal` のときだけチェックを置く。 適用は `Panel::apply` (入力中の欄を先に確定する)。 ホバーは `theme::hints`

- [ ] **Step 1: テストを書く**
  - T5: チェックが、別に用意したオリジナルボーカルを選んだときだけ出る (オリジナル音源がなくても出る。 カラオケ、歌ってみたボーカル、オリジナル音源、分離した 2 本では出ない)。 既定はオン。 押すとオフになり、位置は変わらず、履歴 1、未保存になり、Ctrl+Z で戻る。 分離の印が付くと消える。 ホバーの文。 「サンプル数」の欄より下にあり、右ペインの中に収まる
  - T5: サンプル数の欄に `480` を入力中にチェックを押すと、履歴が 2 つ増える (位置、切り替えの順)
  - T1 画面: 原曲と分離した 2 本とボーカルで、原曲のレーンのドラッグ、ボーカルの「詳細」のミリ秒 `10`、サンプル数 `480` が、48000 Hz でどれも 4 本を +480 にする (ドラッグは 480 サンプルに当たる px で動かす)。 離す前の仮の版でも 4 本が動いている。 Ctrl+Z 1 回で戻る
  - T4 画面: 組の別の 1 本が `172_799_990` にあるとき、原曲のドラッグの量の文は止まった後の値になり、「詳細」の欄に `480` を入れると、確定の後は `10` が出る
  - T7 画面: 動かして押した位置に戻して離すと、位置も印も履歴も変わらない
- [ ] **Step 2: RED を確かめる** — `cargo test -p vox-app original_group`
- [ ] **Step 3: 実装し、GREEN を確かめる** — 連動は Task 2 で動いているので、T1・T4・T7 の画面のテストは変異で確かめる
- [ ] **Step 4: 検査** — `cargo test -p vox-app`、clippy、fmt
- [ ] **Step 5: Commit** — `feat: 「詳細」に「オリジナルと一緒に動かす」を出す (#497)`

### Task 6: 文書と ADR

**Files:**
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/README.md`
- Create: `docs/adr/0070-original-group-and-song-map.md` (`docs/adr/README.md` のテンプレート。 番号 0068 は #501 のブランチが使っている)

- design doc `### 文書の更新` の f233 の欄を、1 つずつ当てる。 行番号は古いので、語で探す
- `docs/spec.md`: 開始位置の節に、組の連動 (曲ごと、別に用意したボーカルは一番上の曲、限度で全部が止まる、カラオケと自分の歌では動かない)、オリジナルの手で決めた扱い、読み込みの位置、`オリジナルと一緒に動かす` (出る条件、ホバー、1 回で戻る)。 分離の節の「開始位置は反映する時点のオリジナル音源と同じ」を組の開始位置に。 保存の内容に、連動のオンとオフ、曲の時間の対応、試した結果。 自動の位置合わせは、まだない機能として書き足さない
- `docs/tech-spec.md`: ドキュメントの構成 (`song_maps`、`follows_original`)、手の印 (オリジナルの 3 つの役割にも付く)、同期マップとの違い、組と読む関数 (`original_group.rs`、`original_time.rs`、`originals_placement.rs`)、加えるときの規則、試した結果の置き場所、版 13 (版 12 の節の後。 鍵、移行、不正にするものとしないもの)
- `docs/glossary.md`: 手の印を直し、組、組の開始位置、曲の時間の対応、別に用意したボーカル、試した結果を足す。 「時間軸の同期」は歌どうしの対応で、曲の時間の対応とは別であることを書く
- ADR: 組を保存しないこと、曲の時間の対応の持ち方、試した結果を版の外に置くこと、版 13 の 4 つの決定と、採らなかった案 (design doc の `## 検討した代替案`)
- 名前と挙動は、design doc でなく、実装したコードに合わせる

- [ ] **Step 1: 書く**
- [ ] **Step 2: 検査** — `pwsh scripts/check-adr.ps1`、足したリンクの先があること、挙げた識別子がコードにあること (`git grep`)
- [ ] **Step 3: Commit** — `docs: オリジナルの組と曲の時間の対応、版 13 を文書に反映する (#497)`

---

Task は 1 から順に行う (後の Task が前の Task の型を使う)。 T8・T12 の全体は、最後に `cargo test --workspace` でまとめて確かめる。
