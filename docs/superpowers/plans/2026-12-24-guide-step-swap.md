# ガイドの手順 1・2 の入れ替え Implementation Plan (#258)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ガイドの ① の手順 1 を「カラオケ音源を読み込む」、手順 2 を「歌ってみたボーカルを読み込む」にし、カラオケがなくても進めることを案内する。

**Architecture:** 手順 (`GuideStep`) に種類を持たせ、描画の分岐を番号でなく種類で行う。 手順の並びと番号は `BASIC_STEPS` の 1 か所だけで決まる。

**Tech Stack:** Rust、egui 0.38、vox-app (依存は足さない)

**Spec:** `docs/superpowers/specs/2026-12-22-f130-guide-step-swap.md`。 規則の正本は `docs/superpowers/specs/2026-12-22-phase3-tempo-key-offset-design.md` の合意要件 19・23 と `### 文言`

## Global Constraints

- ①-1 は「カラオケ音源を読み込む」、①-2 は「歌ってみたボーカルを読み込む」。 ①-3 と ①-4 の番号・題・中身は変えない
- 案内の文は `カラオケ音源がなくても、次の手順へ進めます` (句点なし)。 カラオケのトラックが 1 つもないときだけ出す
- どの手順のボタンも、前の手順が済んでいなくても押せる
- 1 つのフレームで 2 つの読み込みのボタンが押されたら、カラオケだけを始める
- タイムラインの並び、「トラック」メニューの読み込みの項目の順、ドロップしたファイルの役割は変えない
- 判定と歌い出しの行は足さない (f134・f135)
- 既存のテストは、手順の題・番号・順・位置・済みの印と、案内の文が増えたことによる変更だけを直す。 それ以外の理由で落ちたら、直さずに報告する
- テストの期待値は literal で書く
- 過去の design doc・feature doc・ADR・`docs/thoughts/`・過去の計画は直さない
- コード内の名前は英語、コメントと文書は日本語

## Review Focus

- 右ペインを最も狭くしたとき: 案内の文が折り返して全文が読める
- ボーカルだけを読み込んで補正まで進む: カラオケがないことで止まる所がない
- カラオケを読み込んだ後に消す: 案内の文と番号が戻る
- 2 つのボタンが同じフレームで押される: ファイルの選択が 1 回だけ開き、カラオケとして読み込む
- カラオケが参照切れか非表示: 案内の文は出ず、済みの印のまま

## `## 実装計画で決めること` への答え

- **分岐:** 種類で行う。 `GuideStep` に `kind: GuideStepKind` を足す。 番号で分けると、入れ替えのたびに描画と番号の両方を直すことになるため
- **案内の文の置き場所:** ①-1 のボタンの行のすぐ下に、題と同じ左端から折り返して出す。 ボタンと同じ行では、右ペインの幅に入らない。 カラオケがあるときの ①-1 の高さは、今と同じ 56 px (題 28 + ボタン 28)
- **「やり直しのボタン」:** 今の ①-1 にある、`＋ 追加` までの中身をそのまま移す。 ガイドに解析のやり直しのボタンは今もなく、やり直しは「補正」>「解析し直す」で行う。 新しいボタンは足さない (design doc の `### 文言` は「今の文のまま残す」とする)
- **テストの置き場所:** G1〜G6 は `app_tests/guide.rs`。 G7 は検索で確かめる

---

### Task 1: 手順の入れ替え、案内の文、文書

**Files:** Modify: `crates/vox-app/src/guide.rs`、`app.rs`、`vocal_editor.rs` (コメント)、`app_tests/guide.rs`、`app_tests/guide_manual_step.rs`、`app_tests/layout_and_hints.rs`、`CLAUDE.md`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`README.md` (番号か順番を書いた箇所があるときだけ)

**Interfaces:**
- Produces:
  - `pub enum GuideStepKind { LoadKaraoke, LoadCoverVocal, Correct, EditByHand, Unavailable }`、`GuideStep { number, title, kind }`。 ②〜④ の手順は `Unavailable` (無効の表示)
  - `const KARAOKE_OPTIONAL: &str = "カラオケ音源がなくても、次の手順へ進めます"`

決まり:
1. `show` の分岐は `step.kind` だけで行う
2. `show_karaoke_step` は、`done` が偽のとき、ボタンの行の下に `KARAOKE_OPTIONAL` を `theme::TEXT` で折り返して出し、その下に `MANUAL_BOTTOM_PADDING` を空ける。 選択できない文にする
3. `app.rs` は、`karaoke_load_requested` を先に見る

- [ ] **Step 1: 落ちるテストを書き、既存のテストを新しい順に直す**
  - G1: ① の題が、上から「カラオケ音源を読み込む」「歌ってみたボーカルを読み込む」「ボーカルを自動補正」「気になるところを手で直す」で、番号が 1〜4
  - G2: ①-1 のボタンでカラオケ、①-2 のボタンで歌ってみたボーカルが読み込まれる。 2 つのボタンを同じフレームで押すと、ファイルの選択が 1 回だけ開き、カラオケのトラックだけができる
  - G3: トラックなしで印が [なし, なし, なし, なし]。 ボーカルだけで、解析中は同じ、終わると [なし, あり, なし, なし]。 カラオケだけで [あり, なし, なし, なし]
  - G4: カラオケなしで、①-2 に進み具合と結果が出て、「補正する」が押せて、補正が済みになる。 「解析し直す」>「音符」の進み具合も ①-2 に出る
  - G5: 案内の文が、カラオケ 0 個で 1 つ、1 個で 0 個。 ボーカルだけのときは出る。 元に戻すと戻る。 参照切れと非表示では出ない。 最も狭い右ペインで折り返し、右端からはみ出さず、省略されない。 文の下端が ①-2 の題の行の上端より上にある
  - G6: カラオケ → ボーカルと、ボーカル → カラオケの両方で、一番上の行が歌ってみたボーカル
- [ ] **Step 2:** 新しいテストがアサーションで落ちることを見る
- [ ] **Step 3:** 実装し、コードのコメントの番号を合わせる
- [ ] **Step 4: 文書を直す。** feature doc の `### 文書` に挙げた箇所すべて。 `docs/spec.md` には案内の文と、同じフレームの優先は書かず、案内の文だけを足す。 `docs/tech-spec.md` には優先も書く
- [ ] **Step 5 (G7):** `CLAUDE.md`、`README.md`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`、`crates/` で `①-1`・`①-2`・`手順 1`・`手順 2`・`手順1`・`手順2` を検索し、すべての行が新しい番号に合うことを、行ごとに報告に書く
- [ ] **Step 6:** `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app` が通る
- [ ] **Step 7:** `feat: ガイドの手順 1 と 2 を入れ替え、カラオケがなくても進めることを案内する (#258)` でコミットする
