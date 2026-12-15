# f080 手で直した音符にも補正の値を書く Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** お手本なしのピッチ補正が範囲のすべての音符に `center.auto` を書き、手で直した音符には補正の保留の印 (`Note::pitch_correction_held`) か `center.manual` の固定で画面と音を保つ。 有効な中心音高を 1 つの関数にそろえ、解除・取り消し・保存を feature doc のとおりにする。

**Architecture:** vox-model の `Note` に `pitch_correction_held: bool` と、有効な中心音高 `Note::effective_center()`、印の不変条件を整える `Note::settle_correction_hold()` を足す。 `center.effective()` の全呼び出し (レンダラー・キャッシュ・カーブ・アプリ) を `Note::effective_center()` に差し替える。 補正のコマンドは feature doc の表で印と `center.manual` を決め、ほかの編集コマンドは音符を変えた後に `settle_correction_hold` を通す。 保存形式は版 6 にし、版 5 → 6 の移行で印 `false` を置く。

**Tech Stack:** Rust (vox-model、vox-render、vox-core、vox-io、vox-app)、serde、egui_kittest。

**Spec:** `docs/superpowers/specs/2026-12-15-f080-correct-hand-edited-notes.md` (feature doc)、`docs/superpowers/specs/2026-12-15-phase2-usability-feedback-design.md` (`## 合意要件` 20)、Issue #172。

## Global Constraints

- 手で直した音符の判定は f072 の `Note::is_hand_edited()` だけを使う (4 条件: `center.manual`、`curve_override`、倍率の有効値が 1.0 以外、`muted`)。 定義を重ねて書かない。 範囲を変えない
- 有効な中心音高: `center.manual` があればその値。 なければ、印があれば `center.base`、印がなければ `center.auto`、それもなければ `center.base`
- 不変条件: 印が真なら `center.auto` を持ち、`center.manual` を持たず、`is_hand_edited()` が真。 崩れる編集では同じ編集で印を外す
- 印は補正のコマンドだけが付ける。 `has_manual_edit` と `is_hand_edited` は印を見ない
- 補正のコマンドの表 (feature doc `### 補正の値を書く音符と印の付け直し`) の 5 つの行のとおり。 `center.auto` には今と同じ `corrected_center(center.base, キー, 補正率)` を書く
- 取り消しは範囲のすべての音符の `center.auto` と印を消し、`center.manual` を残す (カーブの音符も消す)
- 解析し直し (`ApplyAnalysis`) で補正の値を消す範囲は変えない。 消えた音符は印も外す
- 印の変化はそれを起こしたコマンドと同じ 1 回の Undo で戻る
- 保存のキー `pitch_correction_held` は必須 (`#[serde(default)]` を使わない)。 保存形式の版 6。 版 5 → 6 の移行で `false` を置く。 印が真で `center.auto` が `null` / `center.manual` が値を持つ / 手で直した音符でない音符は不正
- 手で直していない音符の補正と、ヌルテストの期待値 (literal) は変えない (R0)。 期待値を変えてよいテストは `### 以前の feature からの意図した変更` の表に当たるものだけで、各 Task に挙げる
- 依存ライブラリを足さない

## `## 実装計画で決めること` への回答

| 項目 | 決定 |
| --- | --- |
| 有効な中心音高の関数 | `Note::effective_center(&self) -> Cents` (vox-model `analysis.rs`)。 `Layered::effective` は残す (`timing`・`gain_db` などほかの `Layered` が使う)。 `note.center.effective()` の呼び出しは、テストの中の `Layered` の単体テストを除いてなくす。 f072 の `correction_result.rs` の `effective_center` は `Note::effective_center` を呼ぶ |
| 差し替える呼び出しの一覧 | `git grep -n "center.effective()"` の結果 (計画を書いた時点): `vox-render/src/target.rs` 143・173、`vox-render/src/drawn.rs` 145、`vox-render/src/cache.rs` 54、`vox-model/src/analysis.rs` 110 (`has_render_edit`)、`vox-core/src/note_edit.rs` 95、`vox-app/src/app.rs` 971・999、`vox-app/src/correction_result.rs` 9、`vox-app/src/note_select_tool.rs` 298、`vox-app/src/vocal_editor_view.rs` 826 (半透明の音符と鍵盤の枠も同じ関数を通るか確かめる)。 Task 1 の終わりに grep で 0 件 (テストを除く) を確かめる |
| 不変条件を保つ置き場 | `Note::settle_correction_hold(&mut self)` (不変条件を満たさなければ印を外す)。 音符を変えるコマンドの共通の出口 (音符の列を差し替える所。 `replace_notes` など) で、変えた音符すべてに呼ぶ。 補正のコマンドは表の規則で直接決める。 `center.manual` を書くコマンド: 音高の手動値 (`command.rs` 486 行付近の `new_manual`)、キー操作の音高 (1407 行付近)、補正のかけ直しの固定。 開発用の `dev/shift_vocal.rs` も共通の出口を通す |
| `is_pitch_correction_target` / `keeps_pitch_correction_on_clear` | `is_pitch_correction_target` は消す (補正の対象の判定に使わなくなる)。 `keeps_pitch_correction_on_clear` は解析し直し (`analysis_result.rs`) だけが使うので残し、doc を「解析し直しで補正の値を残す音符」に改める。 補正の取り消し (`pitch_correction.rs`、`app/note_ops.rs` 308 行) は使わなくなる |
| `PitchCorrectionCounts` | `notes` (補正で `center.auto` を書く音符の数 = 範囲のすべての音符、N)、`hand_edited` (そのうち `is_hand_edited()` が真の数、M)、`clearable` (`center.auto` を持つ音符の数、取り消しの N)、`clearable_kept` (そのうち印か `center.manual` を持つ数、取り消しの M)。 旧 `targets`・`non_targets` は消す。 アプリの `can_apply` は `notes > 0`、`can_clear` は今の条件の `clearable` を新しい数に |
| 版 5 → 6 の移行の関数 | `migrate_project_v5_to_v6`・`migrate_history_v5_to_v6` (`vox-io/src/project.rs`、版 3 → 4 の移行と同じ形。 フレーズの鍵の扱いも同じ) |
| 検証の手段 | すべて `cargo test`。 vox-model (関数と不変条件)、vox-render (E1 のビット単位の出力、キャッシュの鍵、E3)、vox-core (コマンド、Undo、counts)、vox-io (保存・移行・不正)、vox-app (結果の行、押せる条件、ホバー、ドラッグ) |

## Review Focus

1. 表の 5 行目 (前の補正の後に手を入れた音符) の固定: `center.manual` に書く値は、書き換える直前の `Note::effective_center()` (= 前の `center.auto`) で、ビット単位で同じ。 再生の出力も変わらない
2. 印のある音符の分割・結合と、解析し直し (`center.auto` が消える) で印が残らない
3. 印のある音符をキー操作 (↑↓) で動かす・ドラッグで動かす、どちらの経路でも印が外れる
4. 補正 → 手直し → かけ直し → 取り消し → 音高を元に戻す、の流れで、各段の有効な中心音高が feature doc のとおり (RF・C1・U3)
5. 版 5 の `history.bin` の移行後の Undo・Redo

---

### Task 1: 印と有効な中心音高と不変条件の型 (E3、K1 の土台)

**Files:**
- Modify: `crates/vox-model/src/analysis.rs` (`Note::pitch_correction_held`、`effective_center`、`settle_correction_hold`、`has_render_edit`)
- Modify: `crates/vox-render/src/target.rs`・`drawn.rs`・`cache.rs`、`crates/vox-core/src/note_edit.rs`、`crates/vox-app/src/app.rs`・`correction_result.rs`・`note_select_tool.rs`・`vocal_editor_view.rs`
- Modify: `Note` を組み立てるすべての所 (`pitch_correction_held: false` を足す。 vox-io の保存形式は Task 4 なので、この Task では読み込みで `false`、書き込みでキーを出さない今の形のまま)
- Test: 各クレートの既存のテストの場所

**Interfaces:**
- Produces: `Note::pitch_correction_held: bool`、`Note::effective_center(&self) -> Cents`、`Note::settle_correction_hold(&mut self)`

- [ ] **Step 1: テストを書く**
  - vox-model: `effective_center` の 4 つの場合 (manual あり / 印あり / auto あり / どれもなし)。 印が真でも manual があれば manual
  - vox-model: `settle_correction_hold` は、印が真で (a) auto がない、(b) manual がある、(c) `is_hand_edited()` が偽、のそれぞれで印を外し、どれにも当たらなければ残す。 印が偽なら何もしない
  - vox-model: `has_render_edit` が `effective_center` を使う (印のある音符で auto があっても base と同じなら、中心の編集値なしと判定)
  - vox-render: 印のある音符と、同じ音符で印なし・auto なしの音符で、目標の中心・つなぎ・描いたカーブの中心・キャッシュの鍵がビット単位で同じ (E1 の土台)。 auto を書いても印があれば変わらない
  - vox-core `note_edit`: 印のある音符にカーブを描くと、点は `effective_center` (= base) からの相対値 (K1)
  - vox-app: ボーカル編集の本体の縦の位置、音符のドラッグの元の値、ホバーの補正後の音名が `effective_center` から決まる (印のある音符で base の位置)
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**。 `git grep -n "center.effective()" crates` がテストの中の `Layered` の単体テストを除いて 0 件
- [ ] **Step 4:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` (既存の期待値は変えない)
- [ ] **Step 5:** コミット `feat: 補正の保留の印と音符の有効な中心音高を足す`

### Task 2: 補正と取り消しのコマンドと数 (J1、W1、W2、H1、RA、RF、C1、C2、S1 の core)

**Files:**
- Modify: `crates/vox-core/src/pitch_correction.rs`、`crates/vox-core/src/command.rs` (補正・取り消しのコマンドの doc)、`crates/vox-model/src/analysis.rs` (`is_pitch_correction_target` を消す、`keeps_pitch_correction_on_clear` の doc)、`crates/vox-app/src/app/note_ops.rs` 308 行付近 (選択中の音符の補正を消せる条件)、`crates/vox-app/src/auto_correction.rs` (`can_apply`・`can_clear` と数の型の変更に合わせるだけ。 結果の行の文は Task 5)
- Test: `crates/vox-core/src/pitch_correction_tests.rs`

**Interfaces:**
- Consumes: Task 1 の 3 つ
- Produces: `PitchCorrectionCounts { notes, hand_edited, clearable, clearable_kept }` (意味は `## 実装計画で決めること` の表)

- [ ] **Step 1: テストを書く**
  - 表の 5 行のそれぞれの音符を 1 つずつ持つトラックに、全体の補正と選択の補正: auto はすべて `corrected_center(base, キー, 補正率)`、印と manual は表のとおり、`effective_center` は表の「画面と音」のとおり (W1、H1)
  - J1: `timing.manual`・`boundaries_edited`・`gain_db.manual` だけの音符は 1 行目 (印なし、動く)。 倍率 100% ちょうどは手で直した音符でない (1 行目)、100% 以外は手で直した音符
  - W2: 補正の前後ですべての音符の `has_manual_edit` が同じ。 手で直した値は 5 行目の `center.manual` を除いて同じ。 1 回の Undo で前の版と一致 (`Document` の比較)
  - RA: かけ直しの 1 回目と 2 回目で表のとおり (`center.manual` と揺れを持っていた音符は印が付かない)
  - RF: 補正 → カーブを描く (揺れだけ・ふらつきだけ・無音のそれぞれも) → かけ直し: `effective_center` がビット単位で同じ、印なし、`center.manual` = 直前の値。 「音高を元に戻す」(`ResetNoteCenters`) で新しい auto に。 2 回目のかけ直しで manual が残る。 取り消しで固定した高さのまま
  - C1: 全体の取り消しで、すべての音符 (カーブの音符・印の音符を含む) の auto と印が消え、manual は残る。 印も manual もない手直しの音符は base に戻る。 補正の済みが偽。 1 回の Undo で戻る
  - C2: 選択の取り消しが選んだ音符だけを変え、manual を残す。 選んだ音符の auto を持つ数 0 と 1 で、押せる条件 (アプリの `note_ops.rs` の判定) が偽と真
  - counts: 表の各行の音符について `notes`・`hand_edited`・`clearable`・`clearable_kept`
  - S1 (core): 手で直した音符だけのトラックに初めて補正 → すべての音符が auto を持つ (補正の済みが真になる条件)
  - 期待値を変える既存のテスト: `pitch_correction_tests.rs` の、対象でない音符の auto が `None` のままを確かめる部分と、533 行付近のカーブの音符の値が残る部分。 揺れ・ふらつきだけを直した音符のかけ直しで動くことを確かめる部分があればそこも。 改めたテストの名前をレポートに列挙する
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する** (表の規則。 5 行目は、書き換える直前の `effective_center()` を `center.manual` に書いてから auto を書く)
- [ ] **Step 4:** テスト・clippy・fmt
- [ ] **Step 5:** コミット `feat: 補正をすべての音符に書き、手で直した音符を印と固定で保つ`

### Task 3: 編集コマンドでの印の外れ方 (H2、U1、U2、U3、分割・結合、解析し直し)

**Files:**
- Modify: `crates/vox-core/src/command.rs` (音符を変えるコマンドの共通の出口で `settle_correction_hold`。 分割・結合の引き継ぎ)、`crates/vox-core/src/analysis_result.rs`、`crates/vox-core/src/dev/shift_vocal.rs`
- Test: vox-core のコマンドのテスト、vox-app の音符のドラッグとキー操作のテスト

**Interfaces:**
- Consumes: Task 1 の `settle_correction_hold`、Task 2 の補正のコマンド (テストで印を付けるのに使う)

- [ ] **Step 1: テストを書く**
  - H2: 印のある音符の音高をドラッグ (アプリのテスト) とキー操作 (↑↓) で直す → 同じコマンドで印が外れ、`effective_center` が手で直した音高。 その後「音高を元に戻す」で auto の高さ。 ドラッグの Undo で印と高さが戻る
  - U1: 印のある音符で、描いたカーブを消す・揺れを 100% に戻す・ふらつきを 100% に戻す・無音の解除のそれぞれで手で直した状態がなくなると、印が外れ、`effective_center` が auto。 Undo で戻る
  - U2: 無音と揺れを持つ印のある音符で無音だけを解除 → 印が残り、`effective_center` は base のまま
  - U3: manual を持つ音符で「音高を元に戻す」→ auto があれば auto、なければ base。 カーブ・揺れ・無音が残っていても同じ
  - A1: 補正で動いた音符 (印なし) にカーブを描く・揺れを変える・無音にする → 印は付かず、`effective_center` は auto のまま
  - 分割: 印のある音符を分ける → どちらも印を引き継ぐ (不変条件を満たす限り)。 結合: center を引き継ぐ音符の印を引き継ぐ。 引き継いだ後に不変条件を満たさなければ外れる
  - 解析し直しで auto が消えた音符は印も外れる (描いたカーブの音符で auto が残るものは印も残る)
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** テスト・clippy・fmt
- [ ] **Step 5:** コミット `feat: 手で直す・解除する編集で補正の保留の印を整える`

### Task 4: 保存形式の版 6 (P1、P2)

**Files:**
- Modify: `crates/vox-io/src/project_format.rs` (`NoteJson::pitch_correction_held`、必須)、`crates/vox-io/src/project.rs` (版 6、`migrate_project_v5_to_v6`・`migrate_history_v5_to_v6`、読み込みの検査)、自動保存と復旧の音符の経路、`docs` は Task 5
- Test: `crates/vox-io/src/project_tests.rs` など

- [ ] **Step 1: テストを書く**
  - P1: 印のある音符と印のない音符を持つプロジェクトを保存して開くと印が戻る。 自動保存からの復旧、`history.bin` の Undo・Redo でも戻る
  - P2: 版 5 の `project.json` と `history.bin` がすべての音符を印なしとして開ける (フレーズの鍵の扱いは版 3 → 4 の移行と同じ)。 版 6 で、キーがない・真偽値でない・印が真で auto が null・印が真で manual が値・印が真で手で直した音符でない、のそれぞれが不正 (project.json は開けない、history.bin は読み込めない)。 不変条件を満たす真の印は開ける
  - 期待値を変える既存のテスト: 音符の JSON の literal (`NOTE1_TEXT` など)、版の数のテスト。 改めたテストの名前をレポートに列挙する
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4:** テスト・clippy・fmt
- [ ] **Step 5:** コミット `feat: 補正の保留の印を保存し、保存形式を版 6 にする`

### Task 5: 結果の行と画面と文書 (L1、L2、E1、E3、S1、D1)

**Files:**
- Modify: `crates/vox-app/src/auto_correction.rs` (結果の行の N と M)、①-3 と「詳細」の押せる条件の表示
- Modify: `docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md` (feature doc `### 文書` のとおり)
- Test: `crates/vox-app/src/auto_correction.rs` の単体テスト、①-3 のアプリのテスト、vox-core の再生の出力のテスト

- [ ] **Step 1: テストを書く**
  - L1: 補正の結果の行の N・M (表の 2〜5 行目のそれぞれの音符の有無。 5 行目は N と M の両方。 開始位置・長さを変えた音符・分割した音符は N だけ)。 M が 0 なら 1 文目だけ
  - L2: 取り消しの N・M (印、manual、どちらもない手直しの音符)。 M が 0 なら 1 文目だけ
  - E1: 4 条件のそれぞれの手で直した音符 (manual の有無の両方) を持つトラックで、補正の前後と取り消しの前後で再生の出力 (隣の音符とのつなぎを含む) がビット単位で同じ (vox-core の再生のテストか、レンダラーのテスト)
  - E2: 手で直した音符でない音符は補正で出力が動く
  - S1 (アプリ): 手で直した音符だけのトラックに初めて補正 → ホバーが `→` 以降まである形、①-3 の済みの印。 チェックはどの音符にも付かない
  - 期待値を変える既存のテスト: `auto_correction.rs` の単体テストと、①-3 の結果の行の文を確かめるアプリのテスト、カーブの音符だけを選んだときに「選択中の音符の補正を消す」が押せないことを確かめるテスト。 改めたテストの名前をレポートに列挙する
- [ ] **Step 2:** FAIL を確かめる
- [ ] **Step 3: 実装する**
- [ ] **Step 4: 文書** (feature doc `### 文書` の全項目。 「手で直した音符」の定義は spec.md の 1 か所)
- [ ] **Step 5:** テスト・clippy・fmt
- [ ] **Step 6:** コミット `feat: 補正の結果の行を新しい数え方にし、文書を改める`
