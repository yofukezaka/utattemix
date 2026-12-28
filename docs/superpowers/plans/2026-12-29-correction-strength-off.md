# 補正の強さの「しない」と、ガイドの ①-3 の並べ方 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドの ①-3 からキーの選択をなくし、補正の強さに「しない」(音の高さを補正せず、前の補正を消す) を足す。

**Architecture:** vox-core の全体の補正と上書きのコマンドは、補正率の代わりに `PitchStrength` (`Off` か `Amount`) を受け取る。 音の高さを補正したかどうかは記録に書かず、`center.auto` を持つ音符があるかで決める。 vox-app は、強さ、結果の文、知らせ、済みの印、押せない理由、部品の並びを合わせる。

**Tech Stack:** Rust、egui/eframe 0.38.0、egui_kittest

**Spec:** [f211](../specs/2026-12-29-f211-correction-strength-off.md)、[design doc](../specs/2026-12-29-guide-slider-dialog-polish-design.md) の `### ①-3 の部品` と `### 「しない」の決まり`、[Issue #461](https://github.com/yofukezaka/utattemix/issues/461)

## Global Constraints

- 「しない」は補正率 0% とは別である。 補正率 0% は、今のまま補正の値 (`center.auto`) と記録を書く。 「詳細」には「しない」を足さない
- 保存形式 (版 9)、`AutoPitchRecord` と `TrackCorrection` の項目、アプリの設定、依存ライブラリは変えない。 `TrackCorrection::key` の `None` は「キーなしで補正した」の意味なので、「補正していない」には使わない
- 1 回の補正は、どの組み合わせでも「元に戻す」の 1 回で戻る。 記録を含めて中身が何も変わらなければ、履歴を増やさない
- 手で直した値は、上書きを除いて変えない。 「しない」では `center.manual` を新しく書かない
- 文言: `ツールバーのキーの一覧から選んでください` を含む `キーを判定できませんでした。ツールバーのキーの一覧から選んでください`、`補正の強さかタイミングの強さを選ぶと使えます`、`タイミング <K> 個を補正しました`、`手で動かした <T> 個の位置は、そのままです`、読み上げの名前 `補正の強さ: しない`
- ツールバーのキーの選択とその処理 (`Command::SetKey`、`Command::ResetKey`)、「詳細」の部品、④ の文、`usage_text.rs` は変えない
- テストの期待値は literal で書き、本番コードの関数や定数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる
- 識別子は英語、コメントは日本語。 コミットメッセージは `<種別>: <要約>` で要約は日本語

## 実装計画で決めること への答え

- 「音の高さを補正しない」の指定: vox-core の公開の型 `PitchStrength::{Off, Amount(f64)}`。 `plan_correction`・`plan_overwrite` と `Command::ApplyPitchCorrection`・`Command::OverwriteManualEdits` の `amount: f64` を `pitch: PitchStrength` に替える。 選んだ音符の 2 つは `amount: f64` のまま
- `CorrectionResult`: `Applied { pitch: Option<PitchCounts>, timing }`。 `PitchCounts { notes, hand_edited }` は音の高さを補正したときだけ `Some`。 `summary()` は `Option<String>` を返す
- 高さの値を持つ音符があるか: 毎回数える (`any` で最初の 1 つで止まる)。 済みの印と補正の数も毎フレーム数えていて、版ごとに覚える仕組みを足す理由がない
- 不要になる項目: `CorrectionView::key` と `GuideOutput::key_choice` を消し、`show_correction_step` の戻り値を `Option<CorrectionRequest>` にする。 2 つの強さの行は、名前、ホバー、選択肢、文言を受け取る 1 つの関数で描く
- 直すテストと具体値は、各タスクのとおり

## Review Focus

1. 音源が登録簿にないトラックが混ざるとき: ふつうの「しない」はそのトラックの高さの値も消し、上書きの「しない」はそのトラックの手の値、補正の値、記録を変えない (Task 1)
2. 「しない」で補正した後の再解析、取り消し、「元に戻す」で、済みの印と知らせが食い違う (Task 2)
3. 「しない」で補正したプロジェクトを保存して開き直すと、知らせか済みの印が変わる (Task 2)
4. 上書きの「しない」で、手の値しか持たないプロジェクトが、値も記録もない状態になり、`補正を取り消す` が押せたままになる (Task 1、2)
5. 両方が「しない」の状態で、メニューやボタンの無効の判定を通らずに補正が走る (Task 2。 `run_correction` でも止める)

---

### Task 1: vox-core の計画、コマンド、記録

**Files:**
- Modify: `crates/vox-core/src/command.rs`、`pitch_correction.rs`、`correction_plan.rs`、`session.rs`、`lib.rs` (公開)、`dev/timing_correction.rs`、呼び出し元の `crates/vox-app/src/app.rs` (今の補正率を `PitchStrength::Amount` で渡すだけ)
- Test: `pitch_correction_tests.rs`、`correction_plan_tests.rs`、`overwrite_tests.rs` に足し、シグネチャの変更で壊れるほかのテストを機械的に直す
- Docs: `docs/tech-spec.md` 288、292、360〜368、371 行、`docs/glossary.md` のコマンドと計画の行 (223、272、273、279〜281、283 行のうち vox-core のもの)

**Interfaces:**
- Produces:
  - `pub enum PitchStrength { Off, Amount(f64) }` (`Debug, Clone, Copy, PartialEq`)。 `Off` は「音の高さを補正しない」で、`Amount(0.0)` とは別であることをコメントに書く
  - `Command::ApplyPitchCorrection { pitch: PitchStrength, timings }`、`Command::OverwriteManualEdits { pitch: PitchStrength, timings }`
  - `Session::plan_correction(&self, pitch: PitchStrength, timing: TimingSettings) -> Option<CorrectionPlan>`、`Session::plan_overwrite(&self, pitch: PitchStrength, timing: TimingSettings) -> Option<OverwritePlan>`
  - `pub fn has_pitch_correction(track: &Track) -> bool` (解析結果の音符に `center.auto` を持つものがあるか)。 vox-core から公開し、Task 2 の知らせが使う

**`Off` の決まり:**

| | `ApplyPitchCorrection` (手の値を残す) | `OverwriteManualEdits` (手の値を消す) |
| --- | --- | --- |
| 音源が登録簿にあるトラック | すべての音符に `clear_correction`。 `center.manual` は触らない | すべての音符に `clear_manual_edits` |
| 音源が登録簿にないトラック | 同じく `clear_correction` (音源は要らない) | 何も変えない。 記録の項目も、前のもの (なければ、なし) をキーごとそのまま残す |
| タイミングの値 | 渡された値を、今と同じ検査で書く | 同じ |
| 記録の項目のキー | 今の有効なキー | 同じ |

- 書いた後の版で、解析結果を持つ歌ってみたボーカルのどこにも `center.auto` も `timing.quantize` もなければ、記録を `None` にする。 `Amount` ではしない
- 上書きの `Off` で、対象のトラックの音源がどれも登録簿になければ、何も変えない (`None`)
- 記録を含めて変わらなければ `None` (今の `with_record`)
- 選んだ音符への補正と上書き (`apply_to_notes`): かける直前 (手の値を消す前) の版で、そのトラックの音符が 1 つも `center.auto` を持たなければ、記録のキーを今の有効なキーに改める。 1 つでも持てば今のまま

- [ ] **Step 1: 型とシグネチャを替えて、今の挙動のままコンパイルを通す** — `Off` は仮に `Amount(0.0)` と同じ動きにする。 既存のテストが通る
- [ ] **Step 2: 失敗するテストを書く** (名前と確かめること)
  - `off_clears_pitch_values_and_holds_and_writes_timing` (N5): 2 つの歌ってみたボーカルに `Amount(0.8)` と強さ 0.5 をかけた後、`Off` と強さ 0.5。 両方のトラックで `center.auto` は `None`、`pitch_correction_held` は偽、`timing.quantize` は計画の値。 `undo` 1 回で前の版と等しい
  - `off_keeps_manual_center_and_never_adds_one` (N6): 手で直した音高を持つ音符は `center.manual` が同じ値のまま。 補正の後にカーブを描き、`center.manual` のない音符は、`center.manual` が `None` で有効な中心音高が `center.base` に等しい
  - `off_differs_from_zero_amount` (N7): `Amount(0.0)` は `center.auto` が `Some(base)` で記録あり。 `Off` は `center.auto` が `None`
  - `off_drops_the_record_when_no_value_is_left` (N10): 動く音符がなく値が残らない、テンポがない、推定できない、のそれぞれで `auto_pitch()` が `None`。 値を持つ音符が 1 つ残るときは `Some`
  - `off_twice_does_not_add_history` と、キーを変えた後の `Off` は記録のキーだけが変わって履歴が 1 増える (値が残る場合)
  - `off_clears_a_track_without_its_source` と `overwrite_off_leaves_a_track_without_its_source` (上の表)。 後者は、記録の項目のキーが前の値のままであること、対象がすべて登録簿にないときに履歴が増えないことも確かめる
  - `overwrite_off_clears_manual_edits_and_only_corrects_timing` (N14): 手で直した音高・カーブ・揺れ・ふらつき・開始位置・長さが消え、無音、発音位置の修正、分割と結合、音量が同じ
  - `selected_correction_renews_the_key_without_pitch_values` と `selected_correction_keeps_the_key_with_a_pitch_value` (N12)。 上書き (`OverwriteManualEditsOfNotes`) でも両側を確かめる。 上書きでは、選んだ音符だけが `center.auto` を持っていた (消す前に 1 個ある) 場合にキーが変わらないことを含める
- [ ] **Step 3: `Off` と記録の決まりを実装する** — 計画 (`plan_correction`) は `Amount` のときだけ有限かを検査し、タイミングの計画は変えない。 記録の「あるトラックのキーは変えない」を確かめる既存のテストは、`center.auto` を持つ音符があるトラックで組む
- [ ] **Step 4: コマンドと関数のコメント、文書を直す**
- [ ] **Step 5: 検査とコミット** — `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が通る。 `feat: 全体の補正に、音の高さを補正しない指定を加える (f211)`

---

### Task 2: vox-app の「しない」(強さ、結果の文、知らせ、済みの印、押せない理由)

**Files:**
- Modify: `crates/vox-app/src/auto_correction.rs`、`app.rs`、`app/availability.rs`、`app/dialogs.rs`、`confirm_dialog.rs`、`guide.rs` (`correction_step_done` と結果の文の描画)
- Test: `auto_correction.rs` の単体テスト、`app_tests/` の `auto_correction.rs`、`timing_correction.rs`、`correction_result.rs`、`track_key.rs`、`overwrite_manual.rs`、`disabled_reasons_rest.rs`、`guide_correction_text.rs` ほか、失敗したもの
- Docs: `docs/spec.md` 41、75〜89、305、560〜585 (キーの選択の項目を除く)、592、647、668、670〜679、724、764 行、`docs/design-system.md` 202〜219 行、`docs/tech-spec.md` 791、891〜899 行のうちこのタスクのもの、`docs/glossary.md` の対応する行

**Interfaces:**
- Consumes: Task 1 の `PitchStrength`、`plan_correction`、`plan_overwrite`、`has_pitch_correction`
- Produces:
  - `CorrectionStrength::{Off, Weak, Normal, Strong}`、`ALL` はこの順の 4 つ、既定は `Normal`。 `amount()` をやめて `pub fn pitch(self) -> PitchStrength` (`Off`、`Amount(0.5)`、`Amount(0.8)`、`Amount(1.0)`)。 `Off` の `label()` は `しない`
  - `pub struct PitchCounts { pub notes: usize, pub hand_edited: usize }`、`CorrectionResult::Applied { pitch: Option<PitchCounts>, timing: TimingOutcome }`、`CorrectionResult::summary(&self) -> Option<String>`
  - `confirm_dialog::manual_overwrite` は、`すべての音符` を今の強さで補正できるか (`all_strengths_off: bool`) も受け取る

**決まり:**
- 結果の文 (`pitch` が `None`): `timing.corrected` があれば `タイミング <K> 個を補正しました` (K は 0 もある)、なければ文を出さない。 直し方の文は今と同じ `fixes`。 ホバーは T が 1 以上のときだけ `手で動かした <T> 個の位置は、そのままです`。 `pitch` が `Some` のときは今のまま
- `キーが変わりました`: 記録のあるトラックのうち、`has_pitch_correction` が真のトラックだけで比べる
- 済みの印 (`correction_step_done`): 記録があり、解析結果を持つ歌ってみたボーカルに、`center.auto` か `timing.quantize` を持つ音符が 1 つ以上
- 両方が `しない`: `apply_correction_availability` は、今の理由 (ボーカルなし、解析中、未解析、音符なし) を先に見て、当てはまらなければ `補正の強さかタイミングの強さを選ぶと使えます`。 閉じる処理の最中に理由を出さないこと (`and_quiet`) は変えない。 `run_correction` の `Apply` と `overwrite_manual_edits` の `AllNotes` も、両方が `しない` なら何もしない
- 確認の画面: `すべての音符` のラジオボタンと、それが選ばれている間の `消して補正する` は、数が 0 なら `対象の音符がありません`、そうでなく両方が `しない` なら上の理由で押せない。 `選んだ音符` と「補正」メニューの `手で直した音符も補正する…` の条件は変えない

- [ ] **Step 1: 失敗するテストを書く**
  - 単体 (`auto_correction.rs`): `strength_amounts_and_labels` を 4 つにする。 `notices_follow_the_record`、`the_key_notice_…`、`the_timing_notice_sits_between…` は、`center.auto` を持つ音符のある版で組み直し、持たない版ではキーの知らせが出ないことを足す (N11)。 結果の文とホバーは、K が 0 と 12、T が 0 と 3、`corrected` が `None` の組 (N8。 例: `タイミング 12 個を補正しました`、`手で動かした 3 個の位置は、そのままです`)
  - 単体 (`guide.rs`): `correction_step_done` は、`timing.quantize` だけを持つ音符が 1 個で真、0 個で偽、記録がなければ偽 (N9)
  - 画面 (`app_tests/`):
    - N4: 起動時は `ふつう` が選ばれ、`しない` を選んでも `Session` の版と履歴の数が同じ。 新規・開く・復旧の後も `しない` のまま
    - N5: 補正した後に `しない` を選んで `補正する` を押し、高さの値が消えてタイミングだけが残り、「元に戻す」1 回で戻る
    - N7: 「詳細」の補正率 0% の `選択を補正` が、`しない` を選んでいても高さの値と記録を書く
    - N8: テンポなし、すべて推定できない、一部だけ推定できない、すべて推定できる、の 4 通りの文。 前の 2 つでは結果の文がなく、直し方の文だけが出て、前の補正が消えている
    - N9: 取り消し、再解析、「元に戻す」で番号に戻る。 K が 0 でも値を持つ音符があれば印になる (手の値を持つ音符だけが動く場合など、作れる組み合わせで)
    - N10: 値が残らない補正の後、`補正を取り消す` が押せない
    - N11: `しない` の後に曲のキー、トラックのキーを変えても知らせが出ない。 `ふつう` の後は出る。 再解析の知らせと `テンポか開始位置が変わりました` は `しない` でも出る
    - N12: `しない`、キーの変更、`選択を補正` の順で知らせが出ない。 高さの値があるときは出たまま
    - N9 と N11 は、保存して開き直した後も同じ
    - N13: 両方が `しない` のとき、ボタンとメニューが押せず理由が出る。 どちらか片方を変えると押せる。 ボーカルなし、解析中、未解析、音符なしでは、今の理由が出る
    - N14、N15: 上書きの `しない` と、確認の画面の理由。 数が 0 と 1 以上、`選んだ音符` が使えること、`すべての音符` が選ばれた状態で開いたときの `消して補正する`
- [ ] **Step 2: 実装する**
- [ ] **Step 3: 失敗したほかのテストを直す** — 直してよいのは、済みの印、記録、結果の型、項目の数が前提のものだけ。 ほかの理由で落ちたら実装を疑う
- [ ] **Step 4: 文書を直す** — 済みの印の説明、結果の文の表 (行を足す)、理由の一覧、上書き、305・647・668・724・764 行の例外は、design doc の表のとおりに書く
- [ ] **Step 5: 検査とコミット** — Task 1 と同じ 3 つが通る。 `feat: 補正の強さに「しない」を加える (f211)`

---

### Task 3: ①-1 の文と、①-3 の部品の並び

**Files:**
- Modify: `crates/vox-app/src/guide.rs`、`app.rs` (`key_choice` の処理)、`toolbar.rs` (`key_select` の公開の範囲。 ガイドが使わなくなるので狭められれば狭める)
- Test: `app_tests/` の `key_select.rs`、`guide.rs`、`auto_correction.rs`、`auto_correction_layout.rs`、`guide_correction_text.rs`、`guide_manual_step.rs`、`fonts_layout.rs`、`karaoke_analysis.rs`、`rhea_layout.rs` ほか、失敗したもの
- Docs: `docs/spec.md` 110、113、537、538、560〜562、604 行、`docs/design-system.md` 39、169 行、`docs/tech-spec.md` 891〜895 行、`docs/glossary.md` 322、323、463、470、473、475 行のうち残り

**Interfaces:**
- Consumes: Task 2 の `CorrectionStrength::ALL`
- Produces: `CorrectionView` (`key` なし)、`GuideOutput` (`key_choice` なし)、`show_correction_step(…) -> Option<CorrectionRequest>`

- [ ] **Step 1: 失敗するテストを書く**
  - N1: ①-3 に `キー` の名前もキーの選択もなく、ツールバーのキーの選択で `Command::SetKey` と `Command::ResetKey` が今と同じに働く。 `key_select.rs` のうち、ガイドの選択だけを確かめるテストは消し、両方を確かめるテストはツールバーだけにする
  - N2: `キーを判定できませんでした。ツールバーのキーの一覧から選んでください`
  - N3: 広い右ペインと最小の幅の両方で、`補正の強さ` の名前の下端が 4 つの項目の上端以下。 項目は左から `しない`・`弱い`・`ふつう`・`強い`。 広い幅では 1 行 (上端が等しい)、1 行に入らない幅では 2 行以上に折り返し、どの 2 つも重ならない。 `補正の強さ: しない` と `タイミングの強さ: しない` を読み上げの名前で別々に取れる。 名前と 4 つの項目のホバーは `正しい音階にどれだけ近づけるかを指定します`
  - 部品の順: 題、`補正の強さ`、その項目、`タイミングの強さ`、その項目、ボタン、結果の文、直し方の文、知らせ
- [ ] **Step 2: 実装する** — 2 つの強さの行を 1 つの関数で描く (名前の行、折り返す項目の行、`WidgetInfo::selected` の読み上げの名前、ホバー)
- [ ] **Step 3: 並びと読み上げの名前が前提のテストを直す**
- [ ] **Step 4: 文書を直す** — f211 の `#### 文書` の表のうち残りをすべて直し、`rg -n "①-3 のキー|key_choice" docs/spec.md docs/design-system.md docs/tech-spec.md docs/glossary.md` で残りがないことを確かめる
- [ ] **Step 5: 検査とコミット** — Task 1 と同じ 3 つが通る。 `feat: ガイドの ①-3 からキーの選択をなくし、補正の強さの項目を次の行に並べる (f211)`

N1〜N3 は Task 3、N4〜N15 は Task 1 と 2 が確かめる。
