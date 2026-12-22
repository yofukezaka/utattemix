# 先送りしたテストの指摘への対応 実装計画 (f105 / #225)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** #204〜#214 のレビューで先送りした、テストのコードとテストのコメントの指摘を直す。

**Architecture:** 製品のコードは変えず、既存のテストの部品 (`Rig`、`AutoFs`、`FakeOutput`、`set_hash_for_test`、`builds_during`) の上にテストとアサートを足す。 すでに正しく動くコードへのテストなので、RED の代わりに変異で、テストが誤りを捕らえることを確かめる。

**Tech Stack:** Rust (vox-model、vox-core、vox-io、vox-app、vox-engine)。 依存の追加なし。

**Spec:** `docs/superpowers/specs/2026-12-21-f105-deferred-test-followups.md` (合意要件は `docs/superpowers/specs/2026-12-21-select-level-and-test-followups-design.md`)

## Global Constraints

- 変えてよいのは、テストのファイル (`*_tests.rs`、`crates/vox-app/src/app_tests.rs`、`crates/vox-app/src/app_tests/`、`crates/vox-core/tests/`)、`crates/vox-model/src/analysis.rs`・`crates/vox-core/src/command.rs`・`crates/vox-io/src/instance_lock.rs`・`crates/vox-io/src/fs_ops.rs` の `#[cfg(test)]` のテストのモジュール、`crates/vox-engine/src/test_support.rs` だけ
- `FakeOutput` (`crates/vox-engine/src/fake_output.rs`) を変えない。 テストのための `#[cfg(test)]` の関数を製品のコードの本体に足さない
- `crates/vox-core/src/peaks.rs` と `crates/vox-core/src/peaks_tests.rs` を変えない (#224 が先にマージされ、d2 のコメントはなくなっている)
- 既存のアサートの期待値 (literal) を変えない。 例外は、#207 の `catch_unwind` のアサートを `Option` の確認に替えること、#206 のテスト名の変更、#214 の属性の削除だけ
- `drag_shifts_notes_by_the_net_change_once` の名前を変えない。 過去の feature doc と計画の文面を書き換えない
- panic フックを差し替えない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側の値で確かめる
- 識別子は英語、コメントは日本語
- 変異は 1 つずつ入れ、テストがアサーションで落ちることを確かめて元に戻す。 コミットしない

## Review Focus

仕様が暗に含み、壊れやすい点は、次のとおり各タスクのテストで確かめる。

- `Option` の項目がどちらも `Some` で値だけが違うとき: `same_bits` は偽 (Task 2 の表)
- まとめる設定を偽から真にした後の、偽の間に積んだフレーズと 1 つだけ値の違うフレーズ: まとめない (Task 1)
- 補正を当ててから編集したときの右のチャンネル: 左と同じだけずれる (Task 1)
- `mklink` が成功しても指す先がないジャンクション: 作れなかったとみなす (Task 2)
- 復旧の終わりを待つ間に開き直しが余分に起きないこと: `open_attempts` が変わらない (Task 3)

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| M2 | `AutoFs::stop(AOp::WriteFile, "history.bin.tmp")` で復旧の強制の自動保存を止め、止めない `FakeOutput` で開き直しを先に終わらせる。 残ったセッションは `a8_start` のもの。 「待ち続けずに戻る」は、関数が戻ること (中の待ちは上限で失敗する) と、待つ前後で `FakeOutput::open_attempts` が変わらないことで確かめる。 順序は、書き込みを放す前に「知らせが消えている」と「`autosave_in_flight()` が真」を並べてアサートする |
| M3 | 項目を 1 つ変える関数の表を 2 つ作る。 1 つは `Option` がすべて `None` の音符、もう 1 つはすべて `Some` の音符を基にし、`Some` どうしの値の違いも組にする |
| M4 | `set_hash_for_test` に、呼ばれた回数をスレッドローカルに数えるハッシュの関数を渡す。 真のままなら 0 回、偽→真なら履歴のフレーズの数だけ増える |
| M5 | レンダリングのキーを作った回数 (`builds_during`) で見分ける。 再生の計画は、前の計画と同じ `Arc` のフレーズのキーを使い回す。 まとめた後の版が渡っていれば、続く音量の変更でキーを作らない (0)。 まとめる前の版が渡っていれば、`Arc` が違うので作り直す |
| M7 の名前 | `a_draft_with_a_changed_offset_is_pushed_on_commit_and_a_discard_returns_to_the_base` |
| M8 | `vocal_setup` の解析結果の音符 1 に `center.auto` を持たせ、`with_auto_pitch` で `reanalyzed: false` の記録を付ける。 音符 1 は手で直した値がなく再解析で置き換わるので、記録は `reanalyzed: true` に変わる |
| M12 | `offset_rig` は変えず、補正を当ててからコマンドで編集する `offset_then_edit_rig` を足す。 出力は音源の全体と先頭の無音を、左右とも比べる。 T6 の出力の比べ方は補助の関数に切り出して両方で使う (期待値は変えない) |
| M13 | 失敗させる版 `pcm_sample_bits` を、結果を返す版 `try_pcm_sample_bits` の上に作り、`None` なら panic させる。 失敗はこの構成で保証し、境界は `Option` で確かめる |
| M14 の形 | `instance_lock.rs` の `make_junction` に `link.is_dir()` を足し、`fs_ops.rs` のテストのモジュールに同じ形の `make_junction` を置く (`shift_vocal.rs` と同じ書き方) |
| M14 の境界 | 実際の `mklink` で作れる。 `link` の場所にフォルダがあれば `mklink` は失敗し `link.is_dir()` は真、指す先がなければ `mklink` は成功し `link.is_dir()` は偽になる。 この 2 つと成功の場合を、両方の `make_junction` のテストで確かめる |
| M15 | #224 が先にマージされたので何も変えない。 `git diff --stat origin/main...HEAD` に `peaks_tests.rs` が出ないことで確かめる |
| M1・M6・M7・M16・M17 | diff のレビューと、`cargo test`・`cargo clippy --workspace --all-targets -- -D warnings` の成功。 M16 は `cargo test -p vox-engine test_support::tests` が 3 passed |

| ID | 手段 | 期待値 |
| --- | --- | --- |
| M4〜M9、M11、M12 | `cargo test -p vox-core` | 対象のテストが ok |
| M3、M10、M13、M14、M16 | `cargo test -p vox-model`・`-p vox-io`・`-p vox-engine` | 対象のテストが ok。 M13 は `--nocapture` で `panicked at` が出ない |
| M1、M2 | `cargo test -p vox-app t1_wait_recovered` | 2 passed |
| M15、M17 | `git diff --name-only origin/main...HEAD` とレビュー | 変えてよい範囲のファイルだけ |

---

### Task 1: vox-core のテスト (M4〜M9、M11、M12)

**Files:**
- Test: `crates/vox-core/src/history_index_tests.rs` (M4)
- Test: `crates/vox-core/src/phrase_sharing_tests.rs` (M5、M6)
- Test: `crates/vox-core/src/history_tests.rs` (M7)
- Test: `crates/vox-core/src/command.rs` の `mod tests` (M8、M9)
- Test: `crates/vox-core/src/render_playback_tests.rs` (M11、M12)

**Interfaces:**
- Consumes: 既存の `History::{set_sharing, set_hash_for_test, commit_hashes_for_test}`、`Rig`、`builds_during`、`Session::{set_phrase_sharing_for_test, set_key_reuse_for_test}`
- Produces: なし

- [ ] **Step 1 (M4): `History::set_sharing` の切り替えのテスト 3 件を `history_index_tests.rs` に足す**

`turning_sharing_on_shares_with_phrases_pushed_while_it_was_off`:

1. `p = phrase(1, 6000.0)` の版で `History::new`、`set_sharing(false)`、`q = phrase(1, 6001.0)` の版を push、`set_sharing(true)`
2. 新しい `phrase(1, 6001.0)` の版を push し、現在のフレーズが `q` と `Arc::ptr_eq`
3. 新しい `phrase(1, 6002.0)` の版を push し、現在のフレーズが渡した `Arc` のままで、`q` とは別

`turning_sharing_off_stops_sharing_for_later_versions`:

1. `p` の版で始め、`phrase(1, 6001.0)` の版、新しい `phrase(1, 6000.0)` の版を順に push し、現在のフレーズが `p` と `Arc::ptr_eq` (切り替える前はまとめる)
2. `commit_hashes_for_test()` を控えて `set_sharing(false)`、新しい `phrase(1, 6000.0)` の版を push
3. `history.current()` が渡した版と `Arc::ptr_eq`、フレーズは `p` と別、`commit_hashes_for_test()` は控えた値のまま

`setting_sharing_on_again_does_not_rebuild_the_index`:

ハッシュの関数は `fn` ポインターなので、`thread_local!` の `Cell<usize>` を増やしてから `phrase.notes()[0].id.0` を返す関数を渡す。

1. 中身の違うフレーズ 2 つの版で始め、`set_hash_for_test(counting_hash)` を呼んで、数を 0 に戻す
2. `set_sharing(true)` の後、数は 0
3. `set_sharing(false)`、`set_sharing(true)` の後、数は 2 (作り直すと数が増えることの確認)

変異: `set_sharing` の条件 `enabled && !self.sharing` を `enabled` にすると 3 件目、`false` にすると 1 件目が落ちる。 `self.sharing = enabled;` を消すと 2 件目が落ちる。

- [ ] **Step 2 (M5): `apply_now_notifies_playback_of_the_shared_version` を `phrase_sharing_tests.rs` に足す**

1. `rendering_rig(&tmp, true)` に `ApplyPitchCorrection { amount: 1.0 }` を当て、`current_phrases` を `corrected` に控える。 `wait_jobs_finished` の後、`ClearPitchCorrection` を当て、もう一度 `wait_jobs_finished`
2. もう一度 `ApplyPitchCorrection { amount: 1.0 }` を当て、`assert_shared(&current_phrases(&rig), &corrected, ..)` で、まとめられたことを確かめる
3. `poll` を挟まずに `builds_during` の中で `SetVolume { db: -3.0 }` を当て、作ったキーは 0 (literal)
4. 前提の確認: `set_key_reuse_for_test(false)` にして `SetVolume { db: -6.0 }` を当てると 3 (3 つのフレーズがどれもレンダリングの対象)

コメントに、`poll` を挟むと再生が履歴の版で計画を作り直して誤りが隠れるので、挟まないことを書く。

変異: `Session::apply_now` で `Arc::new(next)` を先に変数に取り、`history.push` にその `Arc::clone` を渡し、`document_changed` に `history.current()` でなくその変数を渡すと、手順 3 が 0 でなくなって落ちる。 落ちなければ、テストが誤りを捕らえていないので報告する。

- [ ] **Step 3 (M6): `s8_rebuilt_history_does_not_share_with_the_previous_history` で、`Rig::with_frames` の直後に `rig.loaded.session.set_phrase_sharing_for_test(true);` を呼ぶ**

- [ ] **Step 4 (M7): `history_tests.rs` の `a_draft_with_a_changed_note_value_is_pushed_on_commit_and_a_discard_returns_to_the_base` を `a_draft_with_a_changed_offset_is_pushed_on_commit_and_a_discard_returns_to_the_base` に改名する。 本体は変えない**

- [ ] **Step 5 (M8): `apply_analysis_makes_the_notes_with_the_offset_zero_timebase_whatever_the_offset` の末尾に、記録を持つ場合の比較を足す**

既存のアサートは残す。 `vocal_setup("applyrecord")` の文書の音符 1 を `center.auto = Some(Cents(6800.0))` にした解析結果に替え、`with_auto_pitch(Some(AutoPitchRecord { key: Some(key_of(0, KeyMode::Major)), reanalyzed: false }))` を付ける。 開始位置補正 0 の文書と、`set_offset(1000)` を当てた文書のそれぞれに、同じ `apply_analysis(T1, hash(1), vec![analyzed(5000, 9000)])` を当てる。

```rust
        let expected = Some(AutoPitchRecord {
            key: Some(key_of(0, KeyMode::Major)),
            reanalyzed: true,
        });
        assert_eq!(recorded_at_zero.auto_pitch(), expected);
        assert_eq!(recorded_at_1000.auto_pitch(), expected);
```

変異: `Command::ApplyAnalysis` の `Some(record)` の腕の `reanalyzed: true` を `reanalyzed: target.offset == FrameOffset(0)` にすると落ちる。

- [ ] **Step 6 (M9): `set_offset_to_the_same_value_makes_no_version` の末尾に足す**

```rust
        let at_minus_500 = applied(&set_offset(-500), &doc, &reg);
        assert_eq!(set_offset(-500).apply_to(&at_minus_500, &reg.registry), None);
```

変異: `Command::SetOffset` の腕で、`change` を呼ぶ前に、`samples` が 0 未満なら `Some(doc.clone())` を返すようにすると、足したアサートで落ちる。

- [ ] **Step 7 (M11): T6 (`t6_an_offset_shifts_the_playback_and_keeps_the_rendered_range_and_samples`) の `assert_silent(&out.left[..1_000], "補正前の流れを含む先頭の無音");` の次に、`out.right[..1_000]` の `assert_silent` を足す**

- [ ] **Step 8 (M12): 補正を当ててから編集する順のテストを足す**

T6 の `for buffer in [100, 4_096]` のループを、そのままの期待値で補助の関数に切り出し、T6 と新しいテストの両方で使う。

```rust
/// 補正 0 の出力が `corrected` で、補正 1000 の出力が先頭の 1000 フレームの無音の後に同じものになること。
/// 編集していない部分と補正率 0% の部分は、元のサンプルとビット単位で同じ。
#[track_caller]
fn assert_playback_shifts_by_1000(zero: &mut Rig, shifted: &mut Rig, corrected: &[f32])
```

「編集していない部分」の比較は、左に加えて右のチャンネルでも行う。

```rust
/// 編集のない文書を表示し、開始位置補正を `offset` フレームにしてから、コマンドで音符を編集してレンダリングを待った `Rig`。
/// 編集の結果は `edited_zero_percent_and_untouched` と同じ中心音高になる。
fn offset_then_edit_rig(tmp: &TempDir, offset: i64) -> Rig
```

組み立て: `Rig::new`、`insert_marks`、`show(phrases_with(|note| note))`、`offset != 0` なら `SetOffset`、`SetNoteCenters` で音符 3 を `PITCH + 100.0`、続けて音符 5・6 を `PITCH` (補正率 0%) にし、`wait_rendered(&[B_RANGE])` と `wait_jobs_finished`。

`t6_editing_after_an_offset_renders_and_plays_the_same_apart_from_the_offset` のアサート:

- 補正 1000 の `Rig` のトラックの `offset` は `FrameOffset(1_000)`
- 両方の `Rig` で、列の範囲は `[span_of(0, 18_240), span_of(18_240, 29_760), span_of(29_760, 48_000)]`、レンダリングした範囲は `[B_RANGE]`
- `corrected` は T6 と同じく `zero.direct(&edited_zero_percent_and_untouched()[1], B_RANGE)` の結果で `B_RANGE` を置き換えたもの。 元のサンプルと違うことを前提として確かめる
- `assert_playback_shifts_by_1000`

変異: `Command::SetNoteCenters` の腕で、対象のトラックの `offset` が 0 でなければ `None` を返す (補正のあるトラックの編集を拒む) ようにすると、`offset_then_edit_rig` の編集の適用のアサートで落ちる。 出力の比較の検出力は、新しいテストの `shifted` の補正を 1_001 にすると無音の後の比較で落ちることで確かめる (`offset` のアサートは一時的に外す)。

- [ ] **Step 9: 検査してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-core`
Expected: すべて成功。

コミットメッセージ: `test: vox-core の先送りしたテストの指摘を直す (#225)`

### Task 2: vox-model・vox-io・vox-engine のテスト (M3、M10、M13、M14、M16)

**Files:**
- Test: `crates/vox-model/src/analysis.rs` の `mod tests` (M3)
- Test: `crates/vox-io/src/project_tests.rs` (M10)
- Test: `crates/vox-io/src/load_tests.rs` (M13)
- Test: `crates/vox-io/src/instance_lock.rs` と `crates/vox-io/src/fs_ops.rs` の `mod tests` (M14)
- Modify: `crates/vox-engine/src/test_support.rs` (M16)

**Interfaces:**
- Consumes: 既存の `note1`、`single_phrase`、`bits_hash`、`two_phrase_analysis_at`、`save_at_version`
- Produces: なし

- [ ] **Step 1 (M3): `same_bits_and_hash_bits_see_every_note_field` を `analysis.rs` に足す**

表は `[(&str, fn(&mut Note)); N]` で、各関数が 1 項目だけを変える。 既存の `same_bits_is_false_when_one_value_differs` は残す。

`Option` がすべて `None` の `note1()` を基にする 24 組:

- `id`、`src.start`、`src.end`、`confidence`、`tags`、`muted`、`curve_override` (`None`→`Some`)、`boundaries_edited`、`pitch_correction_held`
- `center`・`modulation_scale`・`drift_scale`・`gain_db` のそれぞれの `base`、`auto` (`None`→`Some`)、`manual` (`None`→`Some`)。 `Some` にする値は `base` と同じ値にし、値でなく有無の違いだけにする
- `timing.base.start`、`timing.base.len`、`timing.manual` (`None`→`Some`。 値は `base` と同じ)

`Option` がすべて `Some` の音符 (補助の関数 `note_with_every_option()`。 カーブは 2 区間) を基にする 14 組:

- 4 つの `Layered` の `auto` と `manual` の値
- `timing.manual` の `start` と `len`
- `curve_override` の点の時刻、点の相対値、区間の点の数、区間の数

各組で確かめること (`base` と `changed` は音符 1 つのフレーズ):

```rust
        assert!(!base.same_bits(&changed), "{field}");
        assert!(!changed.same_bits(&base), "{field}");
        assert_ne!(bits_hash(&base), bits_hash(&changed), "{field}");
```

変えない組: 2 つの基の音符のそれぞれで、別に作った同じフレーズどうしの `same_bits` が両方向で真、`bits_hash` が同じ。
音符の数: `note1()` だけのフレーズと、`note1()`・`note2()` のフレーズで、両方向の `same_bits` が偽、`bits_hash` が違う。
表の長さ (24 と 14) は配列の型で固定する。

変異: `note_same_bits` の `drift_scale` の比較を `true` に替えると `drift_scale` の組で、`note_hash_bits` の `boundaries_edited` のハッシュを消すと `boundaries_edited` の組で落ちる。

- [ ] **Step 2 (M10): `f096_t9_the_offset_at_the_limit_and_one_beyond_it_are_subtracted_after_clamping` に負の側を足す**

トラック 3 (`-172_800_000`) とトラック 4 (`-172_800_001`) を足し、`document_of_tracks` の次の識別子を 5 にする。 既存のアサートは残し、次を足す。 doc コメントに負の側の限度も書く。

```rust
    assert_eq!(tracks[2].offset.0, -172_800_000);
    assert_eq!(tracks[3].offset.0, -172_800_000);
    let expected_negative = two_phrase_analysis_at(172_804_800, 172_814_400, 172_814_000);
    assert_eq!(tracks[2].analysis.as_ref(), Some(&expected_negative));
    assert_eq!(tracks[3].analysis.as_ref(), Some(&expected_negative));
```

変異: 版 6 の読み込みの切り詰めの下限を 1 大きくすると (`-172_799_999`)、足したアサートで落ちる。

- [ ] **Step 3 (M13): `load_tests.rs` の `pcm_sample_bits` を分ける**

```rust
/// 半端なバイトが残れば `None`。
fn try_pcm_sample_bits(pcm: &[u8]) -> Option<Vec<u32>>
/// `try_pcm_sample_bits` が `None` なら失敗する。
fn pcm_sample_bits(pcm: &[u8]) -> Vec<u32>
```

`pcm_sample_bits` は `try_pcm_sample_bits` を呼び、`None` なら今と同じ意味のメッセージ (`ヘッダーより後ろの長さが 4 の倍数でない` と、ヘッダーより後ろのバイト数) で panic する。 今の呼び出し側は変えない。

`pcm_sample_bits_fails_on_a_partial_sample` は中身に合わせて `try_pcm_sample_bits_is_none_on_a_partial_sample` に改名し、`catch_unwind` をやめる。

- 余り 0: `Some(vec![0x3E80_0000, 0x7F7F_FFFF])`
- 余り 1、2、3: `None`

変異: `try_pcm_sample_bits` が余りを見ずに `Some` を返すようにすると落ちる。
確認: `cargo test -p vox-io try_pcm_sample_bits -- --nocapture` の出力に `panicked at` が出ない。

- [ ] **Step 4 (M14): ジャンクションの判定に `link.is_dir()` を足す**

`instance_lock.rs` の `make_junction` を `crates/vox-core/tests/shift_vocal.rs` の `make_junction` と同じ形 (終了コードの成功 `&& link.is_dir()`) にする。 `fs_ops.rs` のテストのモジュールに同じ形の `make_junction` を置き、`inspect_reports_a_reparse_point_as_reparse` で使う。 既存のアサートは変えない。

両方のモジュールに、`#[cfg(windows)]` のテスト `make_junction_needs_both_the_command_and_a_reachable_folder` を足す。

- 指す先のフォルダがある: `true`
- `link` の場所にすでにフォルダがある (`mklink` が失敗し、`link.is_dir()` は真): `false`
- 指す先がない (`mklink` は成功し、`link.is_dir()` は偽): `false`。 `std::fs::symlink_metadata(&link).is_ok()` で、ジャンクション自体はできていることも確かめる

作ったジャンクションは `std::fs::remove_dir` で消す。

変異: `&& link.is_dir()` を消すと 3 つ目、終了コードの条件を消すと 2 つ目で落ちる。

- [ ] **Step 5 (M16): `test_support.rs` の `mod tests` に付けた `#[cfg(test)]` を消す**

Run: `cargo test -p vox-engine test_support::tests`
Expected: 3 passed

- [ ] **Step 6: 検査してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-model -p vox-io -p vox-engine`
Expected: すべて成功。

コミットメッセージ: `test: vox-model・vox-io・vox-engine の先送りしたテストの指摘を直す (#225)`

### Task 3: vox-app のテスト (M1、M2)

**Files:**
- Test: `crates/vox-app/src/app_tests/autosave.rs`

**Interfaces:**
- Consumes: 既存の `a8_start`、`Opts::{output, fs}`、`AutoFs::stop`、`Fixture::{guard, step_until}`、`FakeOutput::open_attempts`、`assert_layout_settled`
- Produces: なし

- [ ] **Step 1 (M1): `t1_wait_recovered_and_reopen_waits_for_the_stream_reopen_after_recovering` の先頭の `// f094 T1: …` を、`#[test]` の前の `/// f094 T1: …` に移す**

文は変えない。 関数の中の `// 境界: 開き直しの完了が復旧の終わりより後になる` は、テストの説明でなく直後のアサートの説明なので残す。

- [ ] **Step 2 (M2): `t1_wait_recovered_and_reopen_returns_when_the_reopen_finished_before_recovering` を足す**

1. `FakeOutput::new(vec![super::audio::speakers()])` と `AutoFs::new()` を `Opts` に渡して `a8_start("a-f105-m2", ..)`。 `NO_COVER_VOCAL_NOTICE` が出ている
2. `fixture.guard(fs.stop(AOp::WriteFile, "history.bin.tmp"))` で強制の自動保存の書き込みを止め、`recover()`
3. `step_until` で `NO_COVER_VOCAL_NOTICE` が消えるまで描画し、`write_stop.wait_arrived()`
4. 境界の順序のアサート: `!has_label(NO_COVER_VOCAL_NOTICE)` (開き直しは終わっている) と `session().autosave_in_flight()` (復旧は終わっていない)
5. `fake.open_attempts()` を控え、`write_stop.release()`、`wait_recovered_and_reopen()`
6. 戻った時点のアサート: `!recovery_in_progress()`、`!autosave_in_flight()`、`!has_label(NO_COVER_VOCAL_NOTICE)`、`open_attempts()` が控えた値と同じ、`assert_layout_settled`

doc コメントに、f094 の T1 と逆向きの境界で、開き直しの完了が復旧の終わりより前になるときに待ち続けずに戻ることを書く。

変異: `wait_recovered_and_reopen` を、`wait_recovered` を呼ばずに `wait_reopen` だけにすると、手順 6 で落ちる。 手順 5 の `release` を別スレッドで 1 秒遅らせないと変異で落ちないときは、遅らせずに `!autosave_in_flight()` が落ちるかを先に確かめ、落ちなければ f094 の T1 と同じく別スレッドで遅らせる。

- [ ] **Step 3: 検査してコミットする**

Run: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p vox-app`
Expected: すべて成功。 `cargo test -p vox-app t1_wait_recovered` は 2 passed。

コミットメッセージ: `test: 開き直しが復旧より先に終わるときの待ちを確かめる (#225)`
