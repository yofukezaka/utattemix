# f090 PCM キャッシュの削除の I/O を pin のロックの外で行う Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `PcmPins::remove_unless_pinned` が削除の I/O の間に保護の表のロックを持たないようにし、保護されているファイルを消さない保証と 4 つの結果を今と同じに保つ。

**Architecture:** `PcmPins` の中身を `Mutex<PinTable>` (保護の数の表と削除中のパスの集合) と `Condvar` にする。 `remove_unless_pinned` はロックの中で判定と削除中の印を付け、ロックを外して消し、消し終えたら (panic でも) ガードの `Drop` で印を外して `notify_all` する。 削除中のパスへの `pin` と、同じパスへの重なった `remove_unless_pinned` だけが `Condvar` で待つ。

**Tech Stack:** Rust 標準ライブラリ (`std::sync::{Mutex, Condvar}`、`std::sync::mpsc`、`std::panic::catch_unwind`)。 新しい依存は加えない。

**Spec:** `docs/superpowers/specs/2026-12-19-f090-pcm-removal-outside-lock.md` (design doc: `docs/superpowers/specs/2026-12-19-carryover-perf-and-test-design.md`、Issue #145)

## Global Constraints

- 変えるのは `crates/vox-io/src/pins.rs` だけ。 `PcmPins`・`PcmPin`・`Removal` の公開の API (`new`、`pin`、`remove_unless_pinned`、`is_pinned`、`Removal` の 4 つの値) の形は変えない
- 不変条件: `pin` が返ってから、その `PcmPin` が drop されるまで、そのパスのファイルを `remove_unless_pinned` が消すことはなく、消している最中でもない
- 削除の終わりを待つのは、同じパスの `pin` (と、同じパスに重なった `remove_unless_pinned`) だけ。 別のパスの `pin` と `PcmPin` の drop は待たない
- `remove_unless_pinned` の結果 (`Removed`・`Pinned`・`Gone`・`Failed`) と、それぞれになる条件は今と同じ。 既存のテスト (`pins.rs` の tests、`crates/vox-io/src/cache_cleanup_tests.rs`) の期待値 (literal) を変えない
- ロックの毒 (`PoisonError`) は今と同じく `into_inner` で中身を使う (`Condvar::wait` の戻り値も同じ)

## 実装計画で決めること への答え

### 削除中の印の持ち方と、同じパスの `pin` を待たせる仕組み

- 保護の表と同じ `Mutex` の中に、別の集合として持つ: `struct PinTable { counts: HashMap<PathBuf, usize>, removing: HashSet<PathBuf>, waiting: usize }`。 `PcmPins` は `table: Mutex<PinTable>` と `removal_done: Condvar` を持つ
- `pin`: ロックを取り、`removing` にパスがある間は `removal_done.wait` で待つ。 なくなったら `counts` に 1 足して返す
- `waiting` は、`Condvar` で待っているスレッドの数 (待つ直前に 1 足し、起きたら 1 引く)。 テストが「待っている」ことを時間に頼らずに観測するために使う。 `#[cfg(test)] fn waiting(&self) -> usize` で読む
- 別に持つ理由: 保護の数の表は `PcmPin` の drop が数を減らして 0 で消す今の形のまま使え、削除中の状態が数の表の意味 (保護の数) に混ざらない

### 同じパスに `remove_unless_pinned` が重なって呼ばれたとき

- 後の呼び出しは、前の削除が終わるまで `removal_done.wait` で待ち、起きたら判定をやり直す (保護があれば `Pinned`、なければ自分で印を付けて消す)。 前の削除が成功していれば、後の呼び出しの `remove_file` は `NotFound` で `Gone` になる。 前の削除が失敗していれば、後の呼び出しがもう一度消そうとする
- 理由: 待たずに `Gone` を返すと、前の削除が失敗してファイルが残ったときに、ないはずのファイルを「ない」と報告してしまい、今の条件 (`Gone` は消そうとしたときファイルがなかった) と変わる

### 削除の I/O の途中で panic したとき

- 削除中の印を外す処理を、ガード (`struct RemovingGuard<'a> { pins: &'a PcmPins, path: &'a Path }`) の `Drop` に置く。 `Drop` はロックを取り直して `removing` からパスを外し、`removal_done.notify_all()` を呼ぶ。 `remove_file` が panic しても巻き戻しで `Drop` が走り、印が残らない
- `remove_file` はロックを持たずに呼ぶので、panic してもロックは毒にならない

### C1・C2 で削除の I/O を止める手段と、時間に頼らずに確かめる方法

- テスト用の `FileOps` の実装 `BlockingRemove` を `pins.rs` の tests モジュールに置く。 `remove_file` は、入ったことを `mpsc::Sender<()>` で知らせ、`Mutex<mpsc::Receiver<()>>` で放されるのを待ってから `std::fs::remove_file` を呼ぶ
- 「待たずに戻る」(C1): 削除を止めたまま、テストのスレッド自身で別のパスの `pin` と drop を呼ぶ。 放すのはその後なので、戻ってきたこと自体が待たなかった証拠になる。 退行したときにテストが永久に止まらないよう、番犬のスレッドが 10 秒後に放して `AtomicBool` の印を立て、テストの最後でその印が立っていないことを assert する (時間は失敗の検出にだけ使い、成功の判定には使わない)
- 「戻らない」(C2): 別のスレッドで同じパスの `pin` を呼び、`pins.waiting() == 1` になるまで `yield_now` で回して待つ (待ちに入ったことを観測する)。 その時点で、`pin` の戻りを知らせる `mpsc` の受け手の `try_recv()` が `Err(TryRecvError::Empty)` であることを確かめる。 そのあと削除を放す

### 各検証項目を確かめる手段

すべて `cargo test -p vox-io pins::` で確かめる。 テストは `crates/vox-io/src/pins.rs` の tests モジュールに置く。

| ID | テスト | 期待値 |
| --- | --- | --- |
| C1 | `pins_and_drops_of_other_paths_do_not_wait_for_a_removal` (新規) | 削除を止めている間に、別のパスの `pin` が返り `is_pinned(other) == true`、事前に取った別のパスの `PcmPin` の drop の後に `is_pinned(other2) == false`。 放した後の削除の結果が `Removal::Removed`。 番犬の印が `false` |
| C2 | `a_pin_of_the_path_being_removed_waits_and_then_protects_it` (新規) | 待ちに入ったとき `waiting() == 1` かつ `try_recv()` が `Empty`。 放した後、削除の結果 `Removal::Removed`、`pin` が戻り `is_pinned(path) == true`、ファイルはない。 ファイルを書き直してから `remove_unless_pinned` → `Removal::Pinned`、ファイルが残る |
| C2 (重なり) | `a_second_removal_of_the_same_path_waits_and_then_reports_gone` (新規) | 2 つ目の呼び出しが待っている間 `waiting() == 1`。 放した後、1 つ目 `Removal::Removed`、2 つ目 `Removal::Gone` |
| panic | `a_panicking_remove_leaves_no_removing_mark` (新規) | `catch_unwind` で panic を受けた後、同じパスの `pin` がすぐ返り (`waiting() == 0` のまま)、drop の後の `remove_unless_pinned(&path, &RealFileOps)` が `Removal::Removed` |
| C3 | 既存の `a_pinned_path_is_not_removed_and_an_unpinned_one_is` | 期待値を変えずに成功 (保護 2 → 1 で `Pinned`、0 で `Removed`) |
| C4 | 既存の `pins.rs` の tests 全部と `cache_cleanup_tests` | 期待値を変えずに成功。 `cargo test -p vox-io` が失敗 0 |

## Review Focus

- 同じパスの削除の前の削除が `Failed` だったとき、待っていた `pin` は起きて保護を付けて返る (ファイルは残っている)。 `Failed` の後に印が外れていること
- `Condvar` の見逃し: 印を外すのと `notify_all` を、同じロックを持った中で (またはロックを外した直後に) 行い、待つ側は `while removing.contains(path)` で条件を確かめ直す (偽の起床に耐える)
- `PcmPin` の drop は待たない。 drop の中で `Condvar` を待つ経路を作らない
- 保護の数の表のパスと削除中の集合のパスは同じキー (`pin` が作る `pcm_path` の形) で比べる。 `remove_unless_pinned` に渡されるパスは掃除が `pcm` フォルダから列挙した形で、今もこのまま表と比べている
- 削除中のパスにある `is_pinned` は `false` を返す (今と同じく `counts` だけを見る)

---

### Task 1: 削除の I/O をロックの外に出す

**Files:**
- Modify: `crates/vox-io/src/pins.rs`
- Test: `crates/vox-io/src/pins.rs` (tests モジュール)

**Interfaces:**
- Produces: 公開の API は今と同じ。 新しく `#[cfg(test)] pub(crate) fn waiting(&self) -> usize` (`PcmPins` のメソッド)

- [ ] **Step 1: C1・C2・重なり・panic のテストを書く**

テスト用の部品 (tests モジュールの中):

```rust
/// `remove_file` に入ったら `entered` で知らせ、`release` で放されるまで止まってから実際に消す。
struct BlockingRemove {
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}
impl FileOps for BlockingRemove {
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.entered.lock().unwrap().send(()).unwrap();
        self.release.lock().unwrap().recv().unwrap();
        std::fs::remove_file(path)
    }
}
```

`BlockingRemove` を作って `(Arc<BlockingRemove>, entered の受け手, release の送り手)` を返す補助の関数を置いてよい。 番犬は C1 のテストの中で、`release` の送り手の複製を持ったスレッドが 10 秒眠ってから送り、`AtomicBool` を立てる形にする (C1 の本体が先に放したときは、番犬の送信は相手がいなくても無視する: `let _ = sender.send(())`)。

4 つのテストの手順と assert は `### 各検証項目を確かめる手段` の表のとおり。 削除は `std::thread::scope` か `std::thread::spawn` の別のスレッドで `pins.remove_unless_pinned(&path, &*blocking)` を呼び、テストのスレッドは `entered.recv()` で削除が I/O に入ったのを待ってから確かめる。 C2 で `pin` を呼ぶスレッドは、返った `PcmPin` を `mpsc` で返す。

panic のテストは、`remove_file` が `panic!("remove panicked")` する `FileOps` の実装を使い、`std::panic::catch_unwind(AssertUnwindSafe(|| pins.remove_unless_pinned(&path, &PanickingRemove)))` が `Err` であることを確かめてから表の assert を行う。

- [ ] **Step 2: RED を確かめる**

Run: `cargo test -p vox-io pins::`
Expected: `waiting` がないためコンパイルが失敗する。 まず `waiting` を常に 0 を返すスタブとして足し、C1 は今のコードではロックを持ったまま止まるため番犬が放して「番犬の印が `false`」の assert で FAIL、C2 は `waiting() == 1` にならず番犬なしでは止まるので、C2 と重なりのテストにも同じ番犬 (10 秒後に放して印を立てる) を入れ、`waiting() == 1` を待つ回し方に期限 (番犬の印が立ったら抜ける) を付けて FAIL で終わるようにする。 FAIL の出力を完了報告に貼る。

- [ ] **Step 3: `PinTable`・`Condvar`・`RemovingGuard` で実装する**

- `PcmPins { table: Mutex<PinTable>, removal_done: Condvar }`。 `#[derive(Debug, Default)]` を保つ (`Condvar` は `Debug` と `Default` を持つ)
- `pin`: `### 削除中の印の持ち方と、同じパスの pin を待たせる仕組み` のとおり
- `remove_unless_pinned`: ロックの中で `loop { if counts.contains_key(path) { return Pinned } if !removing.contains(path) { break } waiting += 1; wait; waiting -= 1 }` のあと `removing.insert(path)`、ロックを外し、`RemovingGuard` を作ってから `fs.remove_file(path)` を呼び、結果を今と同じ 3 つに分ける
- `PcmPin` の `Drop` は `counts` だけを変え、待たない
- doc コメント (`remove_unless_pinned` の「判定と削除を同じロックの中で行うため…」) を、新しい仕組み (判定と削除中の印はロックの中、削除の I/O はロックの外、削除中のパスの `pin` は削除の終わりを待つ) に書き直す

- [ ] **Step 4: GREEN を確かめる**

Run: `cargo test -p vox-io pins::`
Expected: 新しい 4 件と既存の 4 件が PASS

Run: `cargo test -p vox-io`
Expected: 失敗 0 (`cache_cleanup_tests` を含む)

Run: `cargo clippy --workspace --all-targets -- -D warnings`
Expected: 警告 0

- [ ] **Step 5: Commit**

```bash
git add crates/vox-io/src/pins.rs
git commit -m "refactor: PCM キャッシュの削除の I/O を pin のロックの外で行う"
```
