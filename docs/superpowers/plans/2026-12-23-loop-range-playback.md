# ループ範囲の再生 (f147) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 再生に、範囲選択とは別のループ範囲を加える。 今の位置から再生して範囲の終わりで戻ることと、再生中に範囲を変えることをできるようにする。

**Architecture:**
- `Transport` (vox-engine) にフレームのループ範囲を持たせる。 `limits` が、再生位置を見て、終わりの位置と戻り先を design doc の表のとおりに決める。
- エンジンは、範囲が変わったら、先読みのきっかけを置き直す。
- vox-core の `Playback` は、秒の正本を持つ。 出力のレートでフレームにしてエンジンへ送り、開き直しの間は `HeldOp` に溜める。
- `Session` は、読む口と決める口、選択範囲からの設定の口を公開する。
- 帯とメニュー (f148) は作らない。

**Tech Stack:** Rust、vox-engine、vox-core。

**Spec:** [f147](../specs/2026-12-22-f147-loop-range-playback.md)。 正本は design doc [Phase 3 の 5 回目](../specs/2026-12-22-phase3-export-help-design.md) の `### ループ範囲: 再生の決まり`。

## Global Constraints

- **終わりの位置と戻り先**は、次の表の上から、最初に当てはまるもので決まる (design doc の表)。

  | 状態 | 終わりの位置 | 戻り先 |
  | --- | --- | --- |
  | 範囲選択の再生中 | 選択範囲の終わり | 範囲の始め (今までどおり) |
  | ループ再生がオフ | 曲の終わり | なし。 止まる |
  | 有効なループ範囲がない | 曲の終わり | 曲の頭 |
  | 再生位置が範囲の終わりより前 | min(範囲の終わり, 曲の終わり) | 範囲の始め |
  | 再生位置が範囲の終わり以降 | 曲の終わり | 範囲の始め |

  - 範囲の終わりは、曲の終わりで切って比べる。
  - **有効なループ範囲**は、範囲があり、その始めが曲の終わりより前のもの。
- **ループ範囲の長さ**は 0.1 秒以上とする。 ちょうど 0.1 秒は受け付ける。
- **曲の終わりから再生したとき**
  - 有効なループ範囲があり、ループ再生がオンなら、範囲の始めから始める。 再生を始めた位置も、範囲の始めにする。
  - それ以外は、今までどおり曲の頭から始める。
- **変えない動き**: 停止で戻る位置、一時停止、再生中のシーク、範囲選択の再生。
- **折り返し**は、今のループと同じく、フレーム単位で途切れなく行う。
- **再生中に範囲を変えたり消したりしたとき**は、その時点の再生位置で表を決め直す。 再生は止めない。
- **ループ範囲を持つ場所と持たない場所**
  - プロジェクト、履歴、アプリの設定に入れない。 保存していない変更の印を付けない。 保存形式は変えない。
  - 新規・開く・復旧で消す。 ループ再生のオンとオフは変えない。 「元に戻す」「やり直す」では変わらない。
  - 曲が短くなっても、範囲の値 (秒) は変えない。

## 実装計画で決めること (f147) への答え

### 型・コマンド・関数の名前

| 置き場所 | 名前 |
| --- | --- |
| vox-engine | `TransportCommand::SetLoopRange(Option<(u64, u64)>)` (出力のフレーム番号 [a, b)。 `None` で消す) |
| vox-engine | `TransportState::loop_range: Option<(u64, u64)>` |
| vox-engine | `Transport::limits(&self, project_end: u64) -> (u64, u64)` (同じ署名のまま、再生位置も見る) |
| vox-engine | `PrefetchTrigger::wrap_limit: u64` (折り返した後の終わりの位置) |
| vox-core `Playback` | 秒の正本 `loop_range: Option<(Seconds, Seconds)>` |
| vox-core `Playback` | `pub(crate) fn set_loop_range(&mut self, range: Option<(Seconds, Seconds)>)`、`pub(crate) fn loop_range(&self) -> Option<(Seconds, Seconds)>` |
| vox-core `Playback` | `HeldOp::SetLoopRange(Option<(Seconds, Seconds)>)` |
| vox-core `Session` | `pub fn loop_range(&self) -> Option<(Seconds, Seconds)>` |
| vox-core `Session` | `pub fn set_loop_range(&mut self, range: Option<(Seconds, Seconds)>) -> bool` (長さが 0.1 秒より短い、または始め ≥ 終わりなら何もせず `false`) |
| vox-core `Session` | `pub fn can_loop_selection(&self) -> bool` |
| vox-core `Session` | `pub fn loop_selection(&mut self) -> bool` (できなければ何もせず `false`) |
| vox-core | 定数 `MIN_LOOP_RANGE_SECONDS: f64 = 0.1` |

### 秒からフレームへの丸め

- 秒からフレームへの丸めは、今の `seconds_to_frames` (四捨五入) を使う。
- 丸めた後に a ≥ b になったときは、`SetLoopRange(None)` を送る。 秒の正本は変えない。
- 長さの判定は秒で行う。 `end - start >= MIN_LOOP_RANGE_SECONDS - 1e-9` なら受け付ける (0.1 ちょうどを、浮動小数の誤差で落とさないため)。
- 「選択範囲をループ範囲にする」では、まず選択範囲の終わりを曲の終わりで切る。 曲の終わりの秒は `project_end(rate) / rate` とする。 そのあと、同じ判定で長さを確かめる。

### 先に用意した音を置き直す時機

- エンジンが `SetLoopRange` を受けたときは、再生中なら `prefetch_request = Some(今の位置)` にする。 次のコールバックで、新しい `limit`・`wrap_to`・`wrap_limit` で、先読みのきっかけを出し直す。
- 先読み (`output_ranges`) の 2 つ目の範囲は、`trigger.limit` ではなく `trigger.wrap_limit` で切り詰める。 折り返した後は、範囲の終わりが終わりの位置になるためである。
- リサンプラー
  - 折り返しは、今のループ・シークと同じ経路を通る。 `next_chunk` が位置を飛ばし、`take_wrap` が先読みを置き、続かない位置では切り替えを終える。
  - 置き直しが間に合わないときの扱いも、今の折り返しと同じとする。 新しい仕組みは足さない。
  - リサンプルするトラックで途切れないことは、L11 のテストで確かめる。

### `HeldOp` への加え方

- `HeldOp::SetLoopRange(Option<(Seconds, Seconds)>)` を加える。 秒の正本は、受けた時点ですぐ変える (`Session::loop_range` がすぐ新しい値を返す)。
- エンジンへのコマンドは、開き直しの間は溜める。 開き直しの後に、新しいレートでフレームにして送る。
- 開き直しで `restore_transport` するときは、`loop_range` を、秒の正本から新しいレートで作り直して入れる。 古いフレームの値を換算しない。
- ドキュメントの差し替え (`HeldOp::ResetToStart`) の直前に、秒の正本を `None` にし、`SetLoopRange(None)` を送る。 新規・開く・復旧は、この経路を通る。 通らない入口があれば、その入口でも消す。

### 各検証項目の具体値と、テストの置き場所

**Transport の単体テスト** (`transport.rs` の `#[cfg(test)]`)

- 曲の終わりは 1000、範囲は [200, 400)、`want` は 64。
- L1
  - 再生位置 200 (範囲の始めちょうど) から始めて、399 (終わりの 1 フレーム前) まで再生する。
  - 400 で 200 に戻ることを 3 回繰り返す。
  - 50 (範囲より前) から始めても、400 で 200 に戻る。
  - 区間を並べると、抜けも重なりもない (返った区間の始めが、前の区間の終わりか戻り先である)。
- L2
  - 400 (範囲の終わりちょうど) から始めると、1000 まで行って 200 に戻り、その後は範囲を繰り返す。
  - 399 から始めると、400 で 200 に戻る。
- L3
  - ループ再生がオフなら、範囲があっても 1000 で止まる。
  - 再生中にオンからオフにすると、その時点から曲の終わりで止まる。 オフからオンにすると、範囲に従う。
- L4
  - 範囲 [800, 1200) では、1000 で 800 に戻る。
  - 範囲 [1000, 1100) と [1200, 1300) は有効でない。 1000 で 0 に戻る。
  - 位置が 1000 で再生したとき
    - 範囲 [200, 400) があれば、200 から始まり、再生を始めた位置も 200 になる。
    - 範囲がなければ、0 から始まる。
  - 曲の終わりを 300 に縮めると範囲は有効でなくなり、1000 に戻すとまた効く。 範囲の値は変わらない。
- L5
  - 範囲選択 [100, 150) の再生は、ループ範囲のあり・なし、ループ再生のオン・オフのどれでも、今と同じ区間を返す。
  - ループ範囲を足す前の今の挙動を、表にして固定してから比べる。
- L8
  - 位置 300 で再生中に、範囲を [200, 300)・[200, 299)・[200, 301) に変える。 それぞれ、表のとおりの次の区間になる。
    - 300 (終わりちょうど) と 299 は、範囲の終わり以降なので、1000 まで行く。
    - 301 は、301 で 200 に戻る。
  - 消すと、範囲のないループ (1000 で 0 に戻る) になる。
  - どの場合も、再生は止まらない。

**エンジンのテスト** (`engine.rs` の `#[cfg(test)]`。 既存のループのテスト (760 行付近) と同じ形)

- L1 と L8 を、エンジンを通して確かめる。 ランプ信号のトラックを混ぜ、出力のサンプルが、期待するフレームの並びと一致することを見る。
- 範囲を変えた直後のコールバックで、先読みのきっかけが新しい `limit`・`wrap_to`・`wrap_limit` で出る。
- `output_ranges` の単体テスト
  - 位置が範囲の終わりより前なら、`wrap_limit` = 範囲の終わり。
  - 位置が範囲の終わり以降なら、`limit` = 曲の終わりで、`wrap_limit` = 範囲の終わり。
  - 2 つ目の範囲が `wrap_limit` で切れる。
- L11 (エンジン)
  - 出力のレートと違うレートのトラック (リサンプルするトラック) で、範囲の折り返しの前後に、抜けと急な段差がない。
  - 確かめ方は、既存のループの折り返しのテストと同じ。

**`Playback` と `Session` のテスト** (vox-core の既存の再生のテストの置き場所。 偽の出力を使う既存のテストに合わせる)

- L6
  - 停止・一時停止・再生中・範囲選択の再生中の 4 つの状態で、選択範囲 [1.0 s, 2.0 s) を `loop_selection` にする。
  - ループ再生がオンになる。
  - 停止と一時停止では、再生位置が 1.0 s になる。
  - 再生中は、位置が飛ばない。
  - 範囲選択の再生中は、範囲選択の再生がやめになる (エンジンの `range` が `None`)。 位置は飛ばず、ループ範囲に従う。
- L7
  - 曲の長さは 3.0 s とする。
  - 選択範囲 [2.5 s, 4.0 s) は [2.5 s, 3.0 s) になる。
  - [2.9 s, 4.0 s) は、0.1 s ちょうどで受け付ける。
  - [2.9000001 s, 4.0 s) は短いので、`can_loop_selection` が `false`、`loop_selection` が `false` を返し、何も変わらない。
  - `set_loop_range` に 0.0999999 s の範囲を渡すと `false` になる。
- L9
  - 範囲を決めて、新規・開く・復旧のそれぞれで、`loop_range()` が `None` になる。 ループ再生のオン・オフは変わらない。
  - 「元に戻す」「やり直す」では、範囲が変わらない。
- L10
  - 範囲を変えても、Undo の履歴の数と、保存していない変更の印が変わらない。
  - 保存したファイルのバイト列は、範囲を決める前と後で同じ。
- L11 (vox-core)
  - 再生中に出力のレートを変えても (開き直し)、`loop_range()` は同じ秒で、エンジンのフレームの範囲は新しいレートで作り直したものになる。 再生は続く。
  - 開き直しの間に範囲を変えると、開き直しの後に新しい範囲が届く。

## Review Focus

1. **再生位置が範囲の前にあるときに、範囲を変える**。 範囲の始めより前の位置は、表の「範囲の終わりより前」に当たる。 範囲の始めまで進んでから範囲に入るのが期待どおりである。 L8 に、位置 100 で範囲 [200, 400) にするケースを足す。
2. **停止のとき、範囲の終わりで止まらない**。 ループ再生がオフの間は範囲が効かないので、`position_after_stop` は今のままでよい。 オンの間は止まらない。 オンで範囲を消して曲の終わりに達したときは、今のループの動きになることをテストする。
3. **開き直しの後、フレームの範囲が古いレートのまま残る**。 L11 で、44100 Hz から 48000 Hz に変えた後のフレームの値を確かめる。
4. **折り返しの直後に、先読みが範囲の外を読む**。 `output_ranges` のテストで確かめる (上)。
5. **曲が範囲の始めより短くなってから戻る**。 L4 の「縮めて戻す」で確かめる。 範囲の値 (秒) が `Session::loop_range` で変わらないことも確かめる。

---

### Task 1: トランスポートにループ範囲を持たせる

**Files:**
- Modify: `crates/vox-engine/src/transport.rs`

**Interfaces:**
- Produces:
  - `TransportCommand::SetLoopRange(Option<(u64, u64)>)`
  - `TransportState::loop_range`
  - `Transport::limits(project_end)`: 再生位置とループ範囲を見る
  - `Transport::wrap_limit(&self, project_end: u64) -> u64`: 折り返した後の終わりの位置

- [ ] **Step 1:** L1〜L5・L8 と Review Focus 1・2・5 の単体テストを書く。
  - L5 は、変更の前に今の挙動の表を作って固定する。
- [ ] **Step 2:** テストが落ちるのを確かめる。
- [ ] **Step 3:** 実装する。
  - `Play` で、範囲選択がなく、`start ≥ project_end` に当たるときは、有効なループ範囲の始めから始める。
  - ただし、`apply` は `project_end` を持たない。 曲の終わりから始めるかどうかは、今は vox-core が `start` を 0 にして送っている (`do_play`)。 そのため、範囲の始めにする判定も vox-core の `do_play` に置く (Task 3)。 Transport の単体テストからは、この項目を除く。
- [ ] **Step 4:** テストを通す。 既存の transport と engine のテストもすべて通す。
- [ ] **Step 5:** コミットする (`feat: トランスポートにループ範囲を持たせる`)。

### Task 2: エンジンで範囲の変更と先読みを扱う

**Files:**
- Modify: `crates/vox-engine/src/engine.rs`、`crates/vox-engine/src/prefetch.rs`

**Interfaces:**
- Consumes: Task 1。
- Produces: `PrefetchTrigger::wrap_limit`。 エンジンは `SetLoopRange` を受けると、再生中なら先読みのきっかけを置き直す。

- [ ] **Step 1:** 上の「エンジンのテスト」を書く。
- [ ] **Step 2:** テストが落ちるのを確かめる。
- [ ] **Step 3:** 実装する。 `restore_transport` で、`loop_range` も戻ることを確かめる。
- [ ] **Step 4:** `cargo test -p vox-engine` を通す。
- [ ] **Step 5:** コミットする (`feat: エンジンでループ範囲の変更を先読みに反映する`)。

### Task 3: vox-core でループ範囲を持ち、Session から操作する

**Files:**
- Modify: `crates/vox-core/src/playback.rs`、`crates/vox-core/src/session.rs`、`crates/vox-core/src/lib.rs` (定数の公開が要れば)
- Test: vox-core の既存の再生のテストの置き場所

**Interfaces:**
- Consumes: Task 1・2。
- Produces: 表の `Playback` と `Session` の口と、`MIN_LOOP_RANGE_SECONDS`。

- [ ] **Step 1:** 次のテストを書く。
  - L6・L7・L9・L10・L11 (vox-core)
  - L4 の「曲の終わりから再生すると、範囲の始めから」と、「範囲がなければ曲の頭から」
  - Review Focus 3
- [ ] **Step 2:** テストが落ちるのを確かめる。
- [ ] **Step 3:** 実装する。
  - `do_play` で、範囲選択がなく、位置が曲の終わり以降のとき
    - ループ再生がオンで有効なループ範囲があれば、範囲の始めのフレームを `start` にする。
    - それ以外は 0 にする。
  - `loop_selection` は、次の 3 つを 1 回の呼び出しで行う。
    1. 範囲を決める。
    2. `SetLoop(true)` を送る。
    3. 再生中なら、選択範囲の再生をやめる。 停止・一時停止なら、範囲の始めへシークする。
  - 3 の「再生中なら、選択範囲の再生をやめる」は、`Seek(今の位置)` で範囲選択を消す (再生中のシークは範囲選択を消し、位置は飛ばない)。 ただし `Seek` は再生を始めた位置も変える。 design doc の「停止で戻る位置は変えない」と食い違うなら、範囲選択だけを消す新しいコマンドを足す。 足すかどうかは、テストで確かめてから決め、報告に書く。
- [ ] **Step 4:** `cargo test -p vox-core` と `cargo clippy --workspace --all-targets -- -D warnings` を通す。
- [ ] **Step 5:** コミットする (`feat: ループ範囲を秒で持ち、選択範囲から決められるようにする`)。

### Task 4: 文書

**Files:**
- Create: `docs/adr/0049-loop-range.md` (`docs/adr/README.md` のテンプレートに従う。 番号は design doc の `### 文書と ADR` のとおり)
- Modify: `docs/adr/README.md`、`docs/spec.md`、`docs/tech-spec.md`、`docs/glossary.md`

- [ ] **Step 1:** 文書を書く。
  - ADR 0049
    - ループ範囲をトランスポートに持たせ、正本を秒で `Playback` が持つこと
    - 再生の決まりの表
    - 保存しないこと
    - 検討した代替案 (design doc から)
  - `docs/spec.md`: ループ範囲の再生の決まり
  - `docs/tech-spec.md`: トランスポートの状態とコマンド (`SetLoopRange`)、出力のレートの変更、先に用意する音 (`wrap_limit`)
  - `docs/glossary.md`: ループ範囲、有効なループ範囲 (コード上の名前を添える)
- [ ] **Step 2:** `pwsh scripts/check-adr.ps1` を通す。
- [ ] **Step 3:** コミットする (`docs: ループ範囲の再生を ADR と仕様に書く`)。
