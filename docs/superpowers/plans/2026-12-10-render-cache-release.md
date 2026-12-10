# ドキュメントの差し替えでレンダリングキャッシュを解放する 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ドキュメントを丸ごと差し替えたとき (開く・新規・復旧)、新しいドキュメントのどのトラックも参照しないソースのセグメントを `RenderCache` から取り除く。

**Architecture:** vox-render の `RenderCache` に、残すソースの集合を受け取って他のソースのエントリを取り除くメソッドと、キャッシュにあるソースの集合を返すアクセサを加える。 vox-core の `Playback::document_replaced` が、`document_changed` を呼ぶ前に、新しいドキュメントのトラックが参照する `SourceHash` の集合でそのメソッドを呼ぶ。

**Tech Stack:** Rust (std の `HashMap` / `HashSet`)。 外部クレートは追加しない。

**Spec:** [f010 feature doc](../specs/2026-12-10-f010-render-cache-release.md)、[design doc](../specs/2026-12-10-render-cache-release-design.md)、Issue #19

## Global Constraints

- 外部クレートを追加しない。 `Cargo.toml` を変えない
- 変更するのは `crates/vox-render` と `crates/vox-core` と本計画だけ (vox-app を変えない)
- ユーザーから見える挙動 (再生、表示、文言、保存データ) を変えない。 新しい用語を作らない
- `RenderCache` のキャッシュキーを変えない。 `render_count` は累計のままで、取り除いても減らさない
- 通常の編集の経路 (コマンドの適用、Undo/Redo、トランザクション、読み込みの完了) では取り除く処理を呼ばない
- テストの期待値は literal で書き、本番コードの関数で計算しない。 境界を持つ振る舞いは境界の両側で確かめる

## Review Focus

- 両方のドキュメントが参照するソース: 差し替えでエントリが残り、作り直さない (Task 2 の T6・T7 で確かめる)
- 同じソースを参照するトラックが新しいドキュメントに 2 つある場合も、集合として 1 つに数え、問題なく残る (Task 2 の T6 の新しいドキュメントに同じソースのトラックを 2 つ入れて確かめる)
- 差し替えの前にキャッシュが空 (起動直後に開く) でも、取り除く処理が失敗しない (Task 1 の T4 の空のキャッシュ版で確かめる)

## 実装計画で決めることへの答え

| 項目 | 答え |
| --- | --- |
| メソッドの名前と引数の型 | `pub fn retain_sources(&mut self, keep: &HashSet<SourceHash>)` |
| 観測の手段 (vox-render) | `pub fn cached_sources(&self) -> HashSet<SourceHash>`。 vox-core のテストのビルドから呼ぶため公開する。 feature で切ると Cargo.toml を変えることになるため、公開を選ぶ |
| 観測の手段 (vox-core) | `Playback` と `Session` に `#[cfg(test)] pub(crate) fn cached_render_sources(&self) -> HashSet<SourceHash>` |
| 呼ぶ位置 | `document_replaced` の先頭 (`self.selection = None` の前)。 `document_changed` より前であることは変えない |
| Rig と置き場所 | T1〜T5: `crates/vox-render/src/cache.rs` の `mod tests`。 T6・T8: `crates/vox-core/src/project_tests.rs` の `Rig`。 T7: `crates/vox-core/src/recovery_tests.rs` の `App`。 T9・T10: `crates/vox-core/src/project_tests.rs` の `Rig` |
| 確かめる手段と期待値 | T1〜T10 は `cargo test`。 T11 は手順 4 の検証コマンド (`git diff --name-only origin/main...HEAD` の出力が `crates/vox-render/`、`crates/vox-core/`、`docs/superpowers/plans/`、`docs/thoughts/` の下だけで、`Cargo.toml` を含まない) |

---

### Task 1: RenderCache に取り除く API を加える (T1〜T5)

**Files:**
- Modify: `crates/vox-render/src/cache.rs`
- Test: `crates/vox-render/src/cache.rs` の `mod tests`

**Interfaces:**
- Produces: `RenderCache::retain_sources(&mut self, keep: &HashSet<SourceHash>)`、`RenderCache::cached_sources(&self) -> HashSet<SourceHash>`

- [ ] **Step 1: 失敗するテストを書く** (既存の `hash(byte)`、`rd1_source()`、`VecSource::mono` を使う)

```rust
#[test]
fn t1_t2_kept_source_stays_and_dropped_source_goes() {
    let mut cache = RenderCache::new();
    let range = ClipRange { start: 0, end: 6 };
    let kept = cache.render(hash(1), rd1_source(), range);
    cache.render(hash(2), rd1_source(), range);
    assert_eq!(cache.render_count(), 2);

    cache.retain_sources(&HashSet::from([hash(1)]));

    assert_eq!(cache.cached_sources(), HashSet::from([hash(1)]));
    let again = cache.render(hash(1), rd1_source(), range);
    assert!(Arc::ptr_eq(&kept, &again));
    assert_eq!(cache.render_count(), 2);
    cache.render(hash(2), rd1_source(), range);
    assert_eq!(cache.render_count(), 3);
}

#[test]
fn t3_all_ranges_of_a_source_follow_the_source() {
    let mut cache = RenderCache::new();
    for source in [hash(1), hash(2)] {
        cache.render(source, rd1_source(), ClipRange { start: 0, end: 6 });
        cache.render(source, rd1_source(), ClipRange { start: 2, end: 4 });
    }
    assert_eq!(cache.render_count(), 4);
    cache.retain_sources(&HashSet::from([hash(2)]));
    assert_eq!(cache.cached_sources(), HashSet::from([hash(2)]));
    cache.render(hash(2), rd1_source(), ClipRange { start: 0, end: 6 });
    cache.render(hash(2), rd1_source(), ClipRange { start: 2, end: 4 });
    assert_eq!(cache.render_count(), 4);
    cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
    cache.render(hash(1), rd1_source(), ClipRange { start: 2, end: 4 });
    assert_eq!(cache.render_count(), 6);
}

#[test]
fn t4_empty_set_removes_everything() {
    let mut cache = RenderCache::new();
    cache.retain_sources(&HashSet::new()); // 空のキャッシュでも失敗しない
    assert_eq!(cache.cached_sources(), HashSet::new());
    cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
    cache.render(hash(2), rd1_source(), ClipRange { start: 0, end: 6 });
    assert_eq!(cache.cached_sources(), HashSet::from([hash(1), hash(2)]));
    cache.retain_sources(&HashSet::new());
    assert_eq!(cache.cached_sources(), HashSet::new());
}

#[test]
fn t5_retain_does_not_decrease_render_count() {
    let mut cache = RenderCache::new();
    cache.render(hash(1), rd1_source(), ClipRange { start: 0, end: 6 });
    cache.render(hash(2), rd1_source(), ClipRange { start: 0, end: 6 });
    assert_eq!(cache.render_count(), 2);
    cache.retain_sources(&HashSet::new());
    assert_eq!(cache.render_count(), 2);
}
```

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-render cache::tests::t` → `retain_sources` / `cached_sources` が無いためコンパイルエラー

- [ ] **Step 3: 実装する** — `retain_sources` は `self.segments.retain(|key, _| keep.contains(&key.source))`。 `cached_sources` はキーの `source` を集める。 どちらにも doc コメントを日本語で付ける (`retain_sources` には「ドキュメントの差し替えで、新しいドキュメントが参照しないソースのセグメントを手放すために使う」旨)

- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-render` → 全件 PASS

- [ ] **Step 5: コミット** — `git add crates/vox-render/src/cache.rs` → `git commit -m "fix: RenderCache に残すソースの集合で取り除く API を加える"`

---

### Task 2: 差し替えで取り除く (T6〜T10)

**Files:**
- Modify: `crates/vox-core/src/playback.rs` (`document_replaced`、`render_count` の隣にテスト用アクセサ)
- Modify: `crates/vox-core/src/session.rs` (`render_count` の隣にテスト用アクセサ)
- Test: `crates/vox-core/src/project_tests.rs`、`crates/vox-core/src/recovery_tests.rs`

**Interfaces:**
- Consumes: Task 1 の `RenderCache::retain_sources`、`RenderCache::cached_sources`
- Produces: `#[cfg(test)] pub(crate) fn cached_render_sources(&self) -> HashSet<SourceHash>` (`Playback` と `Session`)

- [ ] **Step 1: 失敗するテストを書く**。 ソースのハッシュは `session.document().tracks()` の各 `source` から取り、期待値の集合はそれらを並べた literal の `HashSet::from([...])` で書く。 サンプルの値は互いに違うものを使い、ソースのハッシュが別になるようにする (例: A = `[0.25; 4]`、B = `[0.5; 4]`、C = `[0.75; 4]`)。
  - `t6_open_drops_sources_only_the_old_document_used` (project_tests.rs): 保存用の Rig で A と B と B (同じ内容の別ファイル) のトラックを持つドキュメントを保存 → 開く側の別の Rig に B と C のトラックを加える → `cached_render_sources()` が `{B, C}` → `render_count` を控える → 保存したプロジェクトを開く → `cached_render_sources()` が `{A, B}`、`render_count` が控えた値 + 1 (A の分だけ)
  - `t8_new_project_empties_the_render_cache` (project_tests.rs): A と B のトラックを加える → `cached_render_sources()` が `{A, B}` → `new_project()` が `true` → `cached_render_sources()` が空
  - `t9_t10_removing_a_track_keeps_its_source_cached` (project_tests.rs): A と B のトラックを加える → `Command::RemoveTrack { track: <A のトラック> }` を適用 → `cached_render_sources()` が `{A, B}` → `render_count` を控える → `undo()` → `{A, B}` → `redo()` → `{A, B}`、`render_count` が控えた値のまま
  - `t7_recovery_drops_sources_only_the_old_document_used` (recovery_tests.rs): 既存の復旧テストの治具で、A と B のトラックを持つ自動保存の残りを用意する。 復旧の前のセッションに B と C のトラックを加えて `cached_render_sources()` が `{B, C}` を確かめ、`render_count` を控える → 復旧する → `cached_render_sources()` が `{A, B}`、`render_count` が控えた値 + 1。 自動保存の残りがソースのファイルを参照して読める形は、既存の復旧テスト (`recover` と `settle` を使うもの) を読んで合わせる

- [ ] **Step 2: 失敗を確かめる** — `cargo test -p vox-core -- t6_ t7_ t8_ t9_` → アクセサが無いためコンパイルエラー。 アクセサだけ先に足した状態で、T6・T7・T8 が古いソースが残ることで FAIL し、T9/T10 が PASS することを確かめる (T9/T10 は通常の編集で取り除かないことの確認なので、修正の前から通るのが正しい)

- [ ] **Step 3: 実装する** — `document_replaced` の先頭で、`new.tracks()` の各 `track.source` を集めた `HashSet<SourceHash>` で `self.render_cache.retain_sources(&keep)` を呼ぶ。 doc コメントに「新しいドキュメントが参照しないソースのセグメントをキャッシュから取り除く (`document_changed` で新しいセグメントを得る前)」を足す

- [ ] **Step 4: 通ることを確かめる** — `cargo test -p vox-core` → 全件 PASS (既存のテストを含む)

- [ ] **Step 5: コミット** — `git add crates/vox-core/src/playback.rs crates/vox-core/src/session.rs crates/vox-core/src/project_tests.rs crates/vox-core/src/recovery_tests.rs` → `git commit -m "fix: ドキュメントの差し替えで参照しないソースのセグメントを取り除く"`
