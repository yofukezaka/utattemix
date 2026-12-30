# f222 オリジナルのトラックの扱い 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 役割「オリジナルカラオケ」と保存形式の版 10 を足し、オリジナルのトラックを既定でミュートにし、書き出しから外す。

**Architecture:** 役割の分類は vox-model の `TrackRole::is_original` の 1 か所で決める。 既定のミュートは `Document::with_track_added` で当てる。 書き出しは、`export_tracks` で先にオリジナルを除いたトラックの列を作り、判断も音もこの列だけから決める。

**Tech Stack:** Rust、serde_json、egui (依存は足さない)

**Spec:** [f222](../specs/2026-12-28-f222-original-tracks.md)、[ボーカル分離の design doc](../specs/2026-12-28-vocal-separation-design.md) (`## 合意要件`、`### 契約: 分離した音源の印と保存形式の版 10`、`### 文書の更新` の f222)、Issue #464

## Global Constraints

- 「オリジナルのトラック」は `OriginalMix`、`OriginalVocal`、`OriginalKaraoke` の 3 つの役割のトラックを指す。
- 役割の値: `TrackRole::OriginalKaraoke`、保存する名前 `OriginalKaraoke`、画面の名前 `オリジナルカラオケ`、種類の表記 `ORIGINAL KARAOKE`、色 `#B8D45A`。
- 新しい理由の文 (このまま): `書き出せるトラックがありません。 オリジナルのトラックは、書き出す音源に入りません。 カラオケ音源か歌ってみたボーカルを読み込んでください。`
- 知らせの文 (このまま): `オリジナルは書き出されません`
- ミュートとソロの規則 (`audible_in`)、再生、画面に出す曲の長さは変えない。
- 音源の場所の決め方 (f223)、オリジナルカラオケを作る操作 (f226)、「比較して聴く」は作らない。
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界は両側の値で確かめる。
- 既存のテストを直すときは、f222 の `### 以前の feature からの意図した変更` に当たるものだけを変える。 期待値を変えるのは版の番号、版 10 の `generated` の鍵、役割の数だけとし、ほかは前提 (ミュートを外す) を直す。 直したテストの名前を報告に全部書く。
- コードの識別子は英語、コメントと文書は日本語。 文書は各ファイルの今の書き方に合わせる。 コミットメッセージは `<種別>: <日本語の要約> (#464)`。
- 並走するセッションがビルドしている。 途中の確認は `cargo test -p <クレート> <名前>` に絞り、全体のテストはコミットの前に 1 回だけ流す。
- cargo の各コマンドは `;` や `&&` で git とつながず、1 つずつ実行する。

## Review Focus

- 印 (`generated`) のある音源を、ファイルが見つかる状態で開いて保存する。 印は残る (Task 2)。
- 印のある音源が参照切れで、再リンクするか、同じファイルを読み込む。 印は残る (Task 2)。
- 参照切れのオリジナルのトラックがミュート OFF で残っている。 書き出しを断らず、知らせも出さない (Task 4)。
- ミュートのボタンやトランザクションの途中の版。 知らせは最後に確定した版だけを見る (Task 4)。
- 選んでいた範囲が、オリジナルのトラックしかない所だけになる。 範囲は曲全体に戻り、項目は選べない (Task 4)。

## `## 実装計画で決めること` への答え

| 項目 | 答え |
| --- | --- |
| 書き出しの対象を求める関数と `audible_in` の呼び方 | `audible.rs` に `pub(crate) fn export_tracks(document: &Document) -> Vec<Arc<Track>>` を置く。 書き出しは `audible_in(&export_tracks(document))`、再生は今のまま `audible_in(document.tracks())` と呼ぶ |
| 既定のミュートを当てる層 | `Document::with_track_added`。 新しいトラックを作る口はここだけで、開く、移行、Undo は通らない。 `Command::AddTrack` もここを通る |
| 役割を網羅する `match` と固定長の配列 | `match`: `theme.rs` の `role_color`、`track_list.rs` の `display_tier`・`kind_labels`、`file_dialog.rs` の `audio_title`、`project_format.rs` の `role_name`・`role_from_name`。 配列: `track_list.rs` の `ROLE_LABELS` (4 → 5)、`menu.rs` の `LOAD_ITEMS` (4 のまま)。 テスト: `command.rs` の `MARK_ROLES`、`track_plan.rs`、`theme.rs` の色の数、`project_tests.rs` の `s1_project_json_writes_every_role_name` |
| 移行関数 | `migrate_project_v9_to_v10`、`migrate_history_v9_to_v10`。 `crates/vox-io/src/project.rs` の `migrate_*_v8_to_v9` の直後 |
| 直すテストと具体値 | 各 Task に書く。 版の番号は Task 2 の表 |

---

### Task 1: 役割「オリジナルカラオケ」

**Files:**
- Modify: `crates/vox-model/src/track.rs`、`crates/vox-io/src/project_format.rs`、`crates/vox-app/src/{theme,track_list,file_dialog}.rs`
- Test: 同じファイルの `mod tests`、`crates/vox-model/src/document.rs`、`crates/vox-core/src/{command,track_plan,karaoke_analysis_tests}.rs`、`crates/vox-io/src/project_tests.rs`、`crates/vox-app/src/app_tests/menu.rs`、`crates/vox-app/src/app_tests.rs` か `app_tests/theme.rs`
- Docs: `docs/spec.md` (29、94、113 行)、`docs/glossary.md` (トラックの役割の表)、`docs/design-system.md` (役割の色)、`docs/tech-spec.md` (役割を 4 つと書いている所があれば)

**Interfaces:**
- Produces: `TrackRole::OriginalKaraoke` (`OriginalVocal` の次、`CoverVocal` の前)。 `ROLE_LABELS: [(&str, TrackRole); 5]`

- [ ] **Step 1: 失敗するテストを書く** (T1、T2)。 コンパイルを通すため、変種と `match` の腕を先に置く。 腕はわざと別の値 (種類 `""`、段 0、色 `Color32::BLACK`、保存名 `""` と `None`) にして、アサーションで落とす
  - `t2_kind_labels_write_the_roles_in_english`: 5 本目の `OriginalKaraoke` が `"ORIGINAL KARAOKE"`
  - `display_order` のテスト: 加えた順が `OriginalKaraoke(1), CoverVocal(2), OriginalMix(3), Karaoke(4), OriginalVocal(5)` のとき `[4, 2, 1, 3, 5]`
  - `role_label(TrackRole::OriginalKaraoke) == "オリジナルカラオケ"`
  - `c2_role_colors_...`: `Color32::from_rgb(0xB8, 0xD4, 0x5A)`、異なる色は 5
  - `s1_project_json_writes_every_role_name`: `["Karaoke", "OriginalMix", "OriginalVocal", "OriginalKaraoke", "CoverVocal"]`。 開き直して役割が同じに戻ることも確かめる
  - `document.rs`: `OriginalKaraoke` だけのドキュメントは `used_karaoke()` が `None`、テンポの起点は `TempoOrigin::Fixed(Seconds(0.0))`。 続けて `Karaoke` (識別子 2) を加えると `used_karaoke()` の識別子は `TrackId(2)`
  - `karaoke_analysis_tests.rs`: 自動の解析が有効なセッションで、`OriginalKaraoke` を読み込んでもテンポとキーの判定も歌い出しの探索も音符の解析も始まらない。 後から `Karaoke` を読み込むと判定が始まる
  - `track_plan.rs` の役割の列に `OriginalKaraoke` を足す。 `MARK_ROLES` に `OriginalKaraoke` を足し、開始位置を動かしても手の印がほかのトラックに付かないことを今のオリジナルと同じに確かめる
  - `app_tests/menu.rs`: 「トラック」メニューの読み込みの項目は 4 つのままで、`オリジナルカラオケを読み込む…` がない
  - 画面: `OriginalKaraoke` を `Command::AddTrack` で加えた行に `ORIGINAL KARAOKE` が出て、`MUTE`・`SOLO`・音量・名前・開始位置・削除が効く (画面で押すのは `MUTE` と `SOLO`、残りはコマンドで確かめてよい)
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-app original_karaoke` など、対象を絞って流す
- [ ] **Step 3: 正しい値にする。** `audio_title` は、ほかのオリジナルと同じ `音声ファイルを選ぶ` とする
- [ ] **Step 4: 文書を直す。** `spec.md` 29 行の並び順、94 行の役割の数 (5 つ。 オリジナルカラオケは画面からはまだ作れない)、113 行の種類の表記。 `glossary.md` に `| オリジナルカラオケ | OriginalKaraoke | 原曲から歌声を除いた伴奏。 ボーカル分離で作る。 テンポ、キー、歌い出しの判定には使わない |` の行と、「トラックの役割」の説明。 `design-system.md` に `#B8D45A` の行
- [ ] **Step 5: 検査** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
- [ ] **Step 6: コミット** `feat: 役割「オリジナルカラオケ」を足す (#464)`

### Task 2: 保存形式の版 10 と分離した音源の印

**Files:**
- Modify: `crates/vox-model/src/source.rs`、`crates/vox-model/src/lib.rs`、`crates/vox-io/src/{project,project_format,load}.rs`、`crates/vox-core/src/{registry,project_session}.rs`、`Source { .. }` を作るテストと `benches`
- Test: `crates/vox-io/src/project_tests.rs`、`crates/vox-core/src/{project_tests,relink_tests,recovery_tests}.rs`
- Docs: `docs/tech-spec.md` (版 9 の節の後に版 10 の節、版 9 の節の「版が10」の例を 11 に、`Source` の形を書いている所)

**Interfaces:**
- Produces:
  ```rust
  /// 分離で作った音源の印。
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct GeneratedFrom { pub from: SourceHash, pub model: String }
  // Source に足す
  pub generated: Option<GeneratedFrom>,
  pub fn migrate_project_v9_to_v10(value: Value) -> Value
  pub fn migrate_history_v9_to_v10(value: Value) -> Value
  ```
- `project.json` の `sources[]` の鍵の順は `hash, path, sample_rate, channels, frames, generated`

- [ ] **Step 1: 失敗するテストを書く** (T9、T10)。 型とスタブ (`generated` は常に `null` を書き、常に `None` を読む。 移行関数は恒等) を先に置く
  - 移行 (`migrate_project_v9_to_v10`): `{"sources": [{"hash": "a"}, {"hash": "b", "generated": 5}], "document": {"tracks": [{"mute": false}]}}` → 2 つの項目とも `"generated": null`、`document` は同じ。 `json!(7)`、`{"sources": 5}`、`{"sources": [7]}` は変えない。 `migrate_history_v9_to_v10` は恒等
  - 往復: `source_aa` に `GeneratedFrom { from: SourceHash([0xbb; 32]), model: "unknown-model-v99" }`、`source_bb` は `None`。 保存した JSON は `{"from": "bb"×32, "model": "unknown-model-v99"}` と `null`。 開くと同じ `Source` に戻る
  - 開けない (`OpenError::CannotOpen`): `generated` の鍵なし、`5`、`"x"`、`[]`、`{}`、`from` なし、`model` なし、`model` が数、`from` が 63 桁・65 桁・大文字・16 進でない字、`model` が `""`
  - 開ける: `from` と `model` のほかに `"extra": 1` がある、`model` が `"x"` (1 文字)
  - 版の境: 版 9 の本当の形 (`sources[]` から `generated` を除き、`schema_version` とヘッダーを 9 にする `downgrade_to_v9`) が、履歴ごと開け、ミュート OFF のオリジナル音源とオリジナルボーカルのミュートと音量・開始位置が変わらず、「元に戻す」も使える。 版 10 は開ける。 `project.json` が版 11、または `history.bin` のヘッダーだけが版 11 なら `NewerVersion`
  - 版 1 の本当の形の今のテスト (`s8_schema_version_1_opens` など) と、`[2, 3, 4, 5, 6, 7, 8, 9]` の列 (10 を足す) が通る
  - 自動保存と復旧: 版 9 の形の自動保存を復旧すると、ミュート OFF のオリジナル音源は OFF のまま、印は残る
  - vox-core: 印のある音源を、ファイルが見つかる状態で開いて別名で保存すると、JSON の印が同じ。 参照切れで開いて再リンクした後と、同じファイルを読み込んで解消した後も同じ。 再リンクの前後でミュート OFF のオリジナルは OFF のまま (T4)
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-io v10`、`cargo test -p vox-core generated`
- [ ] **Step 3: 実装する**
  - `SourceJson` に `#[serde(deserialize_with = "required_option_object")] generated: Option<GeneratedJson>`。 `from` と空の `model` の検査は `sources_from_json`
  - `Migrations::default()` の 2 つの列の末尾に足し、`Migrations` の説明に版 10 の 1 段落を足す
  - `load.rs` が作る `Source` は `generated: None`。 `project_session.rs` で用意できた音源を登録するときは、`project.json` の `generated` を写す。 `SourceRegistry::relink` は、置き換える前の `generated` を残す
- [ ] **Step 4: 版の番号を固定しているテストを直す**

  | 今 | 変え方 |
  | --- | --- |
  | 今の版の例の 9 (`vox-io/project_tests.rs`、`vox-core` の `autosave_tests` 894、`pitch_marks_tests`、`project_tests` 2421・2460・2985、`recovery_tests`、`timed_switch_tests` 959・960) と、版 9 と書いた名前・コメント | 10 |
  | 新しい版の例の 10 (`vox-io/project_tests.rs` の `s8_*`・2010・8435〜8454、`vox-core` の `project_tests` 1182・2437、`recent_projects_session_tests` 149、`recovery_tests` 1087・1974、`autosave_tests` 915) | 11 |
  | `newer_than_default_migrations` の 9 つずつ | 10 ずつ |
  | 版 9 のゴールデンの `sources[]` | `"generated": null` を末尾に足す |
  | 版 8 → 9 の移行そのもののテスト (n11 など) | 変えない |

- [ ] **Step 5: 文書を直す。** `tech-spec.md` に「保存形式の版10（f222）」の節。 加えた役割の名前と `generated` の形、不正とするもの、知らないモデルの識別子は開けること、移行、印は音源の登録に付き Undo の対象でないこと、版 9 までのアプリでは開けないこと、場所の決め方は f223 で作ること
- [ ] **Step 6: 検査** (Task 1 の Step 5 と同じ)
- [ ] **Step 7: コミット** `feat: 保存形式を版 10 にして、分離した音源の印を持つ (#464)`

### Task 3: オリジナルのトラックの既定のミュート

**Files:**
- Modify: `crates/vox-model/src/{track,document}.rs`
- Test: `crates/vox-model/src/{track,document}.rs`、`crates/vox-core/src/{command,history_tests,playback_tests}.rs`、ミュートの前提が変わる既存のテスト
- Docs: `docs/spec.md` (`## トラックと再生` の役割の項目)、`docs/tech-spec.md` (`AddTrack` を説明している所があれば)

**Interfaces:**
- Consumes: `TrackRole::OriginalKaraoke`
- Produces: `impl TrackRole { pub fn is_original(self) -> bool }` (全変種を `match` で書く)

- [ ] **Step 1: 失敗するテストを書く** (T3、T4)
  - `is_original`: `Karaoke` と `CoverVocal` は `false`、残り 3 つは `true`
  - `with_track_added` の `mute`: `Karaoke` `false`、`CoverVocal` `false`、`OriginalMix`・`OriginalVocal`・`OriginalKaraoke` `true`。 `solo` はどれも `false`
  - 手で外したミュート: `OriginalMix` を加えて外し、`OriginalVocal`・`CoverVocal` を加えても、1 本目は `false` のまま
  - `history_tests.rs`: `Session` で `OriginalMix` を読み込む → 本数 1、ミュート ON。 `undo` 1 回 → 0 本。 `redo` → 1 本でミュート ON
  - `playback_tests.rs`: 定数 0.5 の `OriginalMix` と `OriginalVocal` をそれぞれ読み込んで再生すると 0.0、`SetMute` で外すと 0.5。 ミュート ON のままソロにすると、ほかのトラック (0.25 のカラオケ) も 0.0
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-model original`、`cargo test -p vox-core original`
- [ ] **Step 3: `with_track_added` の `mute` を `role.is_original()` にする。** 説明のコメントに、開く・移行・Undo では当てないことを書く
- [ ] **Step 4: 前提を直す。** `g7_first_frame` と `rt11_two_tracks_added_while_the_queue_is_full_become_audible_together` は、読み込みの後に `OriginalMix` のミュートを外す。 期待値は変えない。 `rt11` は、キューが満杯の間に 2 本が加わる場面を保つ。 ほかに落ちるテストがあれば、同じくミュートを外す
- [ ] **Step 5: 文書を直す。** 読み込んだ直後のミュートは、オリジナルが ON、ほかが OFF。 読み込みと 1 回の操作。 外せば鳴る。 開く・復旧・再リンク・元に戻す・やり直すでは変えない。 ミュートが ON のトラックだけをソロにすると何も鳴らない
- [ ] **Step 6: 検査** (Task 1 の Step 5 と同じ)
- [ ] **Step 7: コミット** `feat: オリジナルのトラックをミュートで加える (#464)`

### Task 4: 書き出しからオリジナルを外す

**Files:**
- Modify: `crates/vox-core/src/{audible,export_audio,export_request}.rs`、`crates/vox-app/src/{export_messages,export_window}.rs`、`crates/vox-app/src/app/export_flow.rs`
- Test: `crates/vox-core/src/{audible,export_request_tests,export_mix_tests,export_job_tests}.rs`、`crates/vox-app/src/export_messages.rs`、`crates/vox-app/src/app_tests/export.rs`
- Docs: `docs/spec.md` (`## ファイル` の書き出し、`## エラー` の書き出せない理由)、`docs/tech-spec.md` (内容の写し取り、口の表、断る条件、書き出しの画面)

**Interfaces:**
- Consumes: `TrackRole::is_original`
- Produces:
  ```rust
  // audible.rs。 オリジナルを除いたトラック (ドキュメントの順)
  pub(crate) fn export_tracks(document: &Document) -> Vec<Arc<Track>>
  // export_audio.rs。 引数を document から変える
  pub(crate) fn song_end(tracks: &[Arc<Track>], registry: &SourceRegistry, rate: u32) -> u64
  // ExportRefusal の NoAudibleTrack の直後
  OnlyOriginalTracks,
  // Session (export_request.rs)。 聴こえているオリジナルのトラックが 1 本以上あるか
  pub fn has_audible_original(&self) -> bool
  // ExportView
  pub original_audible: bool,
  ```

- [ ] **Step 1: 失敗するテストを書く。** スタブは `export_tracks` が全トラックを返し、`has_audible_original` が `false` を返す。 下の「外す」は `SetMute` でミュートを OFF にすること。 トラックは 48000 Hz
  - T5 (`export_mix_tests.rs`): 歌ってみた 0.125 とカラオケ 0.25 の書き出しと、0.5 のオリジナル 3 役割を外して足した書き出しが、`f32::to_bits` で同じ。 値は 0.375。 オリジナルは長く (歌ってみたの 2 倍) しても長さが同じ。 版 9 の形で保存したミュート OFF のオリジナル入りのプロジェクトを開いて書き出しても同じ
  - T6: 上でオリジナルを外してソロ → 0.375。 歌ってみたもソロ → 0.125。 歌ってみたをミュートしオリジナルをソロ → 0.25
  - T7 (`export_request_tests.rs`):
    - 長さ: 歌ってみた 100 フレーム、オリジナル 200 フレーム → `span()` は `(48000, 0..100)`。 `clip_export_range`: `(100/48000, 150/48000)` は `None`、`(99/48000, 150/48000)` は `Some((99/48000, 100/48000))`。 参照切れでない `session` の曲の長さ (再生) は 200 フレームのまま
    - レート: 外したオリジナル 32000 Hz を先、カラオケ 44100 Hz を後に加える → `rate: 44100, source: FirstAudible`。 カラオケがなければ `None`
    - 本数: カラオケ 256 本と外したオリジナル 1 本 → 断らない。 カラオケ 257 本 → `TooManyTracks`
    - 参照切れ: 外したオリジナルだけが参照切れ → 断らない。 カラオケも参照切れ → カラオケだけの `MissingSources`
    - 解析の途中: 解析中の歌ってみたと、ソロで外したオリジナル → `analyzing_export_tracks()` は歌ってみただけ
    - 書き出し先: オリジナルの音源のファイル → `StartExportError::SourceInUse`
  - T8: トラック 0 本 → `NoAudibleTrack`。 外したオリジナルだけ、ミュートのオリジナルだけ → `OnlyOriginalTracks`。 オリジナルとミュートの歌ってみた 1 本 → `NoAudibleTrack`。 書き出しの途中なら `AlreadyRunning` が先。 `refusal_messages(&OnlyOriginalTracks, ..)` は Global Constraints の文 1 つ
  - T11 (`export_request_tests.rs`): ミュートのオリジナル `false` → 外す `true` → カラオケだけソロ `false` → オリジナルもソロ `true` → カラオケのソロだけ解く `true` → ミュート `false`。 音量を最小にしても `true`。 参照切れだけなら `false`、参照切れと鳴る 1 本なら `true`。 外したカラオケ・歌ってみただけなら `false`。 トランザクションの途中のミュートでは変わらず、確定すると変わる
  - 画面 (`app_tests/export.rs`): オリジナルを外すと設定画面に `オリジナルは書き出されません` が出て、`書き出す…` は押せ、ミュートに戻すと消える。 解析の途中の勧め、この文、書き出せない理由の順に上から並ぶ (3 つがそろう場面を `ExportView` を直接渡す `alone` でも作る)。 範囲がオリジナルしかない所だけのとき「選択範囲」と「ループ範囲」が押せず、理由の文が出て、選んでいれば `曲全体` に戻る。 オリジナルだけのとき新しい理由の文
- [ ] **Step 2: 落ちることを確かめる** `cargo test -p vox-core original`、`cargo test -p vox-app original`
- [ ] **Step 3: 実装する。** `ExportContent::capture`、`export_match_rate`、`analyzing_export_tracks`、`clip_export_range`、`check_export` はどれも最初に `export_tracks` を呼び、以後は `document.tracks()` を見ない。 `prepare_export` の `source_places` は変えない。 `check_export` は、音が出るトラックが 0 本のとき、対象が空でドキュメントが空でなければ `OnlyOriginalTracks`、ほかは `NoAudibleTrack`。 `has_audible_original` は `audible_in(document.tracks())` と `registry.pcm(..).is_some()` で決める。 `notices` は 3 つのどれもなければ欄を描かない
- [ ] **Step 4: 文書を直す。** `spec.md`: 対象の項目に、オリジナルのトラックは入らず、先に除いてからソロとミュートを当て、長さ・レート・本数・参照切れにも数えないこと。 原則「聴いた音がそのまま書き出される」は MIX に入るトラックの話であること。 範囲の「曲の終わり」は書き出すトラックの終わりであること。 知らせの文と出る条件・順。 `## エラー` に新しい理由の文と条件。 `tech-spec.md`: `export_tracks`、口の表に `has_audible_original`、断る条件に `OnlyOriginalTracks`、画面の `original_audible`
- [ ] **Step 5: 検査** (Task 1 の Step 5 と同じ)
- [ ] **Step 6: コミット** `feat: オリジナルのトラックを書き出しに入れない (#464)`

## 検証項目との対応

| 検証項目 | Task |
| --- | --- |
| T1、T2 | 1 |
| T3 | 3 |
| T4 | 2 (開く、復旧、移行、再リンク)、3 (ほかのトラックの読み込み) |
| T5〜T8、T11 | 4 |
| T9、T10 | 2 |
