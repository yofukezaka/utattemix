# トラックの並びと「トラック」メニューの並び Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 上ペインと「トラック」メニューで、カラオケ音源を歌ってみたボーカルの上に置く (Issue #425、f193)。

**Architecture:** 表示の順は `track_list::display_order` だけが決めるので、その中身を「段の番号での安定ソート」に替える。 レーンの押しは、前のフレームに描いたレーンの順 (`Layout::lane_tracks`) でトラックを引く。 メニューは `LOAD_ITEMS` の先頭 2 行を入れ替える。

**Tech Stack:** Rust、egui / eframe 0.38.0、egui_kittest 0.38.0 (どれも今の版のまま)

**Spec:** `docs/superpowers/specs/2026-12-27-track-display-order-design.md` (design doc。 並びの正本)、`docs/superpowers/specs/2026-12-27-f193-track-display-order.md` (feature doc。 検証項目 T1〜T12)

## Global Constraints

- 段の順は、カラオケ音源、歌ってみたボーカル、オリジナル音源とオリジナルボーカル (区別しない)。 段の中はドキュメントの順。
- ドキュメントのトラックの順、保存形式、履歴、未保存の印、選択、再生、書き出しは変えない。
- vox-core、vox-engine、vox-io、依存ライブラリ、`ROLE_LABELS`、過去の design doc・feature doc・判断記録は変えない。
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。
- 既存のテストは、並びによる値だけを替え、確かめる内容は変えない。 アサーションの削除、`#[ignore]` で通さない。 feature doc の見込みにないテストの期待値を替えたら、報告に挙げる。
- 識別子は英語、コメントと文書は日本語。 コミットは `<種別>: <要約> (#425)`。
- コミットの前に `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を通す。

## 実装計画で決めること への答え

| 項目 | 決めたこと |
| --- | --- |
| 段の順の表し方 | `track_list.rs` の非公開の `fn display_tier(role: TrackRole) -> u8` (カラオケ音源 0、歌ってみたボーカル 1、オリジナルの 2 種 2)。 `match` は `_` を使わずに書く。 `display_order` は `sort_by_key` (安定ソート) で並べる |
| `c4_fixture` | 読み込みの順を、歌ってみたボーカル (1)、オリジナル音源 (2)、カラオケ音源 (3)、歌ってみたボーカル (4) に替える。 表示は 3、1、4、2 で、どの行も読み込んだ順と違う |
| テストの名前 | `display_order_puts_cover_vocals_first_in_document_order` → `display_order_sorts_by_tier_and_keeps_document_order`、`display_order_keeps_document_order_without_cover_vocals` → `display_order_closes_up_empty_tiers`、`c4_cover_vocals_are_listed_first` → `c4_tracks_are_listed_by_tier`、`f130_g6_the_cover_vocal_is_on_top_whichever_is_loaded_first` → `f130_g6_the_karaoke_is_on_top_whichever_is_loaded_first` |
| 読み込みが終わったフレームの押し | 前のフレームに描いた順で引く。 `Layout::lane_tracks: Vec<TrackId>` を足し、`lane_tops` と同じ所で空にして入れる。 `track_rows` はトラック一覧を隠すと空になるので使わない。 ドキュメントにもうないトラックは、レーンのない領域と同じ (`None`) に扱う。 ドキュメントを差し替えたとき (`reset_for_replacement`) は `lane_tracks` を空にする (同じ識別子が別のトラックを指しうるため)。 ホイールに渡すレーンの数は、今と同じくドキュメントのトラックの数。 行のクリックは、egui が部品の識別子 (トラックの識別子から作る) で引くので、直さなくてよい |
| テストの置き場所 | 決まりは `track_list.rs` の単体テスト。 画面は `app_tests/theme.rs`、書き出しは `app_tests/export.rs`、メニューは `app_tests/menu.rs` |

検証項目とテストの対応:

| ID | テスト |
| --- | --- |
| T1、T2 | `track_list.rs` の 2 つ、`c4_`、新しい `t1_` |
| T3 | `c6_`、新しい `t3_` |
| T4 | `c6_` (保存の順)、`t3_` (履歴と未保存の印) |
| T5 | `c5_`、新しい `t5_` の 2 つ |
| T6 | `c3_`、`c5b_` |
| T7 | 新しい `t7_` |
| T8 | 既存の `vocal_editor.rs` の `target_…`、`j12_`、`j10_`、`o2_overlays_follow_the_display_order` |
| T9 | 既存の vox-core の `x1_` (歌ってみたボーカルが 2 本以上)、新しい `t9_` (0 本) |
| T10 | `m2_track_menu_items`、既存の `menu.rs` 607〜621 行 (削除の有効・無効)、`c6_` (項目の名前どおりの役割で読み込む) |
| T11、T12 | 文書の読み合わせ、`cargo test --workspace` |

実装タスクは 1 件とする。 並びの変更は 1 つの決まりから出て、分けてレビューする意味がないためである。 コミットは、並び、レーンの押し、メニュー、文書で分ける。

## Review Focus

- カラオケ音源の読み込みが終わったのと同じフレームに、レーンを押した。 期待: 押す前に見えていたトラックが動く (Step 5 の `t5_`)。
- 同じく、見えていたトラックが、そのフレームの前に Undo で消えた。 期待: どのトラックも動かない (Step 5 の `t5_`)。
- トラック一覧を隠したまま、レーンをドラッグした。 期待: 見えているトラックが動く (Step 5 の `t5_`)。
- 行の番号でトラックを選ぶ既存のテストが、成功したまま別のトラックを確かめるようになる。 期待: カラオケ音源かオリジナルを読み込むテストの `click_row`、`lane_drag`、`lanes_pos` を見直し、元のトラックを指す (Step 4)。

---

### Task 1: トラックの並びと「トラック」メニューの並び

**Files:**
- Modify: `crates/vox-app/src/track_list.rs`、`app.rs`、`app/input.rs`、`app/project_flow.rs`、`app/menu.rs`、`vocal_editor.rs` (コメントだけ)
- Test: `crates/vox-app/src/track_list.rs`、`app_tests/theme.rs`、`guide.rs`、`analysis.rs`、`track_key.rs`、`menu.rs`、`export.rs`
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

**Interfaces:**

- `pub fn display_order(tracks: &[Arc<Track>]) -> Vec<Arc<Track>>` (今のまま)
- `Layout` に `/// 描いたレーンのトラック (表示の順。 表示の外のレーンも含む)。` `pub lane_tracks: Vec<TrackId>` を足す

- [ ] **Step 1: 並びの単体テストを直す** (`track_list.rs`)

```rust
// display_order_sorts_by_tier_and_keeps_document_order: どの段も 2 本以上
// OriginalVocal(1)、CoverVocal(2)、OriginalMix(3)、Karaoke(4)、CoverVocal(5)、Karaoke(6)、OriginalVocal(7)
assert_eq!(ids(&display_order(&tracks)), [4, 6, 2, 5, 1, 3, 7]);

// display_order_closes_up_empty_tiers
// カラオケ音源なし: OriginalMix(1)、CoverVocal(2)、OriginalVocal(3)
assert_eq!(ids(&display_order(&tracks)), [2, 1, 3]);
// 歌ってみたボーカルなし: OriginalMix(1)、OriginalVocal(2)、Karaoke(3)
assert_eq!(ids(&display_order(&tracks)), [3, 1, 2]);
// トラックなし
assert_eq!(ids(&display_order(&[])), Vec::<u64>::new());
```

- [ ] **Step 2: 画面のテストを直し、足す** (`app_tests/theme.rs`)

`c4_fixture` を上の表の順に替える。 直すテストの期待値:

- `c3_`: 歌ってみたボーカル (1)、オリジナル音源 (2)、オリジナルボーカル (3)、カラオケ音源 (4) の順に読み込む。 表示は 4、1、2、3 と、それぞれの役割の色。 非表示にするのはカラオケ音源 (表示の 1 段目)。 残りのレーンの波形も確かめる
- `c4_`: 行は `[TrackId(3), TrackId(1), TrackId(4), TrackId(2)]`
- `c5_`: 1 行目は `TrackId(3)`、3 行目は `TrackId(4)`。 ドラッグは、1 段目 +100 px で `TrackId(3)` が 8000、3 段目 +50 px で `TrackId(4)` が 4000、2 段目 +25 px で `TrackId(1)` が 2000。 そのたびに 4 トラックの補正をすべて確かめる。 波形の左端は、2 段目が `Some(25.0)`、3 段目が `Some(50.0)`
- `c5b_`: カラオケ音源のファイルは `role2.wav`、ドキュメントの 3 番目、表示の 1 段目 (`TrackId(3)`)
- `c6_`: 保存とドキュメントの役割は CoverVocal、OriginalMix、Karaoke、CoverVocal。 2 行目 (`TrackId(1)`。 歌ってみたボーカルの段の 1 つ目) を選んで削除すると、行は `[3, 4, 2]`。 元に戻すと `[3, 1, 4, 2]`、ドキュメントは `[1, 2, 3, 4]`。 やり直すと行は `[3, 4, 2]`

足すテスト:

```rust
// t1_rows_and_lanes_follow_the_tiers_as_tracks_are_loaded
// 1 本読み込むたびに、行の識別子と、行とレーンの上端がそろうことを確かめる
// OriginalVocal(1) → [1]、CoverVocal(2) → [2, 1]、OriginalMix(3) → [2, 1, 3]、
// Karaoke(4) → [4, 2, 1, 3]、Karaoke(5) → [4, 5, 2, 1, 3]

// t3_an_opened_project_uses_the_display_order_and_stays_unmodified
// c4_fixture を保存し、別の Fixture で開く。 行は [3, 1, 4, 2]、ドキュメントは [1, 2, 3, 4]。
// 何フレームか描いても、履歴の数は 0 のままで、未保存の印は付かない

// t7_loading_a_karaoke_keeps_the_selection_and_the_scroll
// 歌ってみたボーカルを、縦にスクロールできる本数だけ読み込み、3 行目 (TrackId(3)) を選び、縦に 1 段スクロールする。
// カラオケ音源を読み込んだ後、選んでいるのは TrackId(3)、vertical_scroll は読み込みの前の値 (literal) のまま、
// 強調されている行は TrackId(3)、その行の上端は読み込みの前より 80 px 下
```

`load_roles` はトラックが 0 本の状態から始める前提なので、1 本ずつ読み込むテストは `start_load` と `wait_jobs_and_reopen` を使う。

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p vox-app track_list::` と `cargo test -p vox-app app_tests::theme::`
Expected: 新しい並びの期待値で FAIL (コンパイルのエラーではなく)

- [ ] **Step 4: `display_tier` と `display_order` を実装し、ほかのテストの行の番号を直す**

コメントは feature doc の `### コメント` の 4 か所と、テストのコメント (`theme.rs` の冒頭と見出しなど)。 既存のテストの新しい値:

- `guide.rs` の `j12_`: カラオケ音源を読み込んだ後は、上の行が 2 行目、下の行が 3 行目、カラオケ音源が 1 行目
- `guide.rs` の `f130_g6_`: 一番上は `TrackRole::Karaoke`
- `analysis.rs` の `j10_notes_targets_the_topmost_cover_vocal_while_a_karaoke_is_selected`: カラオケ音源は 1 行目
- `track_key.rs`: 読み込んだ後の行は、カラオケ音源が 1 行目、オリジナル音源が 3 行目、オリジナルボーカルが 4 行目

カラオケ音源かオリジナルを読み込むほかのテストも、行・段の番号が元のトラックを指しているかを見直す (成功していても)。
Run: `cargo test -p vox-app` Expected: PASS。 コミット `feat: カラオケ音源を上ペインの一番上に並べる (#425)`

- [ ] **Step 5: レーンの押しのテストを書き、失敗を確かめてから直す** (`theme.rs`、`app.rs`、`app/input.rs`、`app/project_flow.rs`)

```rust
// t5_a_press_uses_the_lanes_that_were_drawn
// 歌ってみたボーカル (1)、カラオケ音源 (2) を読み込み、カラオケ音源の読み込みを元に戻して描く (行は [1])。
// 描かずに session_mut() でやり直し、1 段目のレーンの押しを次のフレームに届け、続けて 100 px 右へ動かして離す
// (拡大率 100、8000 Hz)。 補正は TrackId(1) が 8000、TrackId(2) が 0
// 同じ始まりから、逆に: 行が [2, 1] のときに、描かずにカラオケ音源の読み込みを元に戻し、1 段目を押して動かす。
// TrackId(1) の補正は 0 のまま、履歴の数も変わらない

// t5_lane_drags_work_while_the_track_list_is_hidden
// c4_fixture でトラック一覧を隠し、1 段目を 100 px 右へドラッグ。 TrackId(3) だけが 8000
```

1 つ目は今のコードで FAIL、2 つ目は今のコードでも PASS (`track_rows` を使う誤りを防ぐため)。
直し方は「実装計画で決めること への答え」のとおり。 コミット `fix: レーンの押しを、描いたときの並びで受ける (#425)`

- [ ] **Step 6: メニューと、書き出しのテスト**

`m2_track_menu_items` の期待値を先に直して FAIL を確かめ、`LOAD_ITEMS` の先頭 2 行を入れ替える。

```rust
// 項目: カラオケ音源を読み込む…、歌ってみたボーカルを読み込む…、オリジナル音源を読み込む…、
//       オリジナルボーカルを読み込む…、トラックを削除
// 区切り線: (歌ってみたボーカルを読み込む…, オリジナル音源を読み込む…)、(オリジナルボーカルを読み込む…, トラックを削除)
```

`export.rs` に `t9_the_first_loaded_track_decides_the_rate_not_the_top_row` を足す。 オリジナル音源 (8000 Hz)、カラオケ音源 (16000 Hz) の順に読み込むと、レートの選択は `最初のトラックの音源に合わせる（8 kHz）`。 今のコードでも PASS する (変えないことの確認)。
コミット `feat: 「トラック」メニューの一番上を「カラオケ音源を読み込む…」にする (#425)`

- [ ] **Step 7: 文書**

- `docs/spec.md` 29 行: `トラック一覧とタイムラインは、上から、カラオケ音源、歌ってみたボーカル、オリジナル（オリジナル音源とオリジナルボーカル）の順にトラックを並べる。同じ役割どうしと、オリジナル音源とオリジナルボーカルの間は、読み込んだ順にする。表示の順だけで、保存するトラックの順は変えない。`
- `docs/spec.md` の「メニューは…の9つ」の子の先頭に: `「トラック」の項目は、上から「カラオケ音源を読み込む…」「歌ってみたボーカルを読み込む…」、区切り線、「オリジナル音源を読み込む…」「オリジナルボーカルを読み込む…」、区切り線、「トラックを削除」。「トラックを削除」は、トラックを選んでいないときは無効で出す。`
- `docs/spec.md` 705 行: `書き出すトラックのうち、読み込んだ順で最初のトラックの音源のレートにする`
- `docs/tech-spec.md` 472 行と `docs/glossary.md` 364 行: 2 か所ずつの「並びの最初の」を「ドキュメントの順 (読み込んだ順) で最初の」にする。 括弧の全角・半角は、その行の書き方に合わせる

コミット `docs: トラックの並びと「トラック」メニューの並びを新しい順に合わせる (#425)`
