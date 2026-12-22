# 0038: `auto` の層を `center` だけで使い始め、キーと補正の記録を `Document` に持ち、保存形式を版 5 にする

- 日付: 2026-12-14
- 対象クレート: なし
- 状態: 採用

## 背景

[ADR 0021](0021-onset-detection-and-timing-layers.md) と [ADR 0027](0027-phase2-round1-analysis-model-and-worker-pool.md) は、音符の層の鍵 (`auto`・`quantize`・`original`・`curve_override`) を round 1 から保存形式に `null` で置き、読むときに `null` 以外なら不正とした。 `auto` の型は補正を設計するときに加えるとした。 [ADR 0036](0036-curve-override-boundary-mark-and-schema-v4.md) は `curve_override` の「常に `null`」を改め、`auto`・`quantize`・`original` は変えなかった。

Phase 2 の 3 回目の設計 ([design doc](../superpowers/specs/2026-12-12-phase2-auto-pitch-correction-design.md)) は、お手本なしのピッチ補正 (キーに音を寄せる補正) を作る。 補正の結果を `auto` の層に持ち、`manual` には触れない (原則 3)。 キーはツールバーで選び (キーの自動判定は Phase 3)、ガイドの ①-3 は、補正をかけた後にキーが変わったことと、再解析で補正の値が消えたことを知らせる。 [feature doc f060](../superpowers/specs/2026-12-12-f060-key-and-auto-layer.md) (Issue #115) は、補正を計算する前に、型・保存・ツールバーの選択だけを先に作る。

## 選択肢

| 選択肢 | 内容 | 採否 |
| --- | --- | --- |
| A. 補正の値を `auto` に持たず、再生のたびにキーと補正率から求める | 値を持たない | 採らない。 補正率を音符ごとに変えられず、手で動かした音符の「元に戻す」で戻る先を持てない。 層の設計 (`manual` → `auto` → `base`) にも合わない |
| B. `Layered<T>` に `auto: Option<T>` を加え、有効値を `manual` → `auto` → `base` の順にする | 補正の値を `auto` に置く | 採る |
| C. `auto` を使う音符の値を `center` だけにする (`modulation_scale`・`drift_scale`・`gain_db` の `auto` は常に `None`) | 補正が動かすのは中心音高だけ (原則 6) | 採る |
| D. `Note::has_manual_edit` が `auto` も見る | 補正した音符も手で直した音符になる | 採らない。 補正だけの音符が再解析で残り、補正の値が消えない。 補正だけの音符は手で直した音符ではない (合意要件 25) |
| E. 補正と同時に、音符ごとに使ったキーを持つ | 音符のデータが増える | 採らない。 層の型 (`Layered<T>`) の形が崩れる。 知らせに要るのは全体の補正のキーだけである |
| F. キーを `Document` の外 (表示設定のような UI 状態) に持ち、Undo の対象にしない | キーは UI の設定 | 採らない。 Phase 3 でキーは自動判定の結果になり、解析結果の修正は Undo で取り消せる (原則 1、原則 5) |
| G. キーを `Document` に持つ (`key: Option<MusicalKey>`) | 保存し、Undo の対象にする | 採る |
| H. ①-3 の知らせを、キーの変更や再解析のときに立てる UI 状態にする | 知らせの状態を別に持つ | 採らない。 Undo/Redo で状態とドキュメントが食い違う (キーの変更を Undo しても「キーが変わりました」が残る) |
| I. 補正の記録 (`auto_pitch: Option<AutoPitchRecord>`) を `Document` に持ち、知らせはそこから決める | 補正をかけたときのキーと、再解析で補正の値が消えたかを持つ | 採る |
| J. 保存形式を版 4 のまま、`key` などの鍵を足す | 版の番号を上げない | 採らない。 版 4 の読み込みは、欠けたキーを不正とする (ADR 0012)。 古いアプリが「新しい版」ではなく「壊れている」と誤って伝える |
| K. 保存形式を版 5 に上げ、版 4 までは移行関数で開く | 版 5 のプロジェクトは、版 4 までのアプリでは今の版より新しい版 (`OpenError::NewerVersion`) として開けない | 採る |

## 決定

B・C・G・I・K を採る。

- `Layered<T>` に `auto: Option<T>` を加え、`Layered::effective` は `manual` があれば `manual`、なければ `auto` があれば `auto`、どちらもなければ `base` を返す。 値を持つのは `Note::center` の `auto` だけとする。 `modulation_scale`・`drift_scale`・`gain_db` の `auto` は常に `None` で、`notes_from_output` が作る音符の `auto` もすべて `None` にする。 `Note::has_manual_edit` は `auto` を見ない
- vox-model に `MusicalKey` (主音 `tonic` 0〜11 と調 `KeyMode`。フィールドは非公開で、`MusicalKey::new` が 12 以上を拒む) と `AutoPitchRecord` (補正に使ったキー `key: Option<MusicalKey>` と `reanalyzed: bool`) を置く。 `Document` に `key: Option<MusicalKey>` と `auto_pitch: Option<AutoPitchRecord>` を加え、新規は `None` とする。 `Document::from_parts` の引数は変えず (呼び出し側が多いため)、`with_key`・`with_auto_pitch` で変えた版を作る
- vox-core の `Command` に `SetKey { key: Option<MusicalKey> }` を加える。 今のキーと同じなら何もしない。 音符・補正の記録・トラックの `Arc` は変えず、トランザクションでは受けない。 ツールバーのキーの選択が、入力中の欄を確定してから適用する
- `project.json` と `history.bin` のスキーマバージョンを 5 にする。 ドキュメントに `key` (`null` か `{"tonic": 0〜11, "mode": "major"|"minor"}`) と `auto_pitch` (`null` か `{"key": ..., "reanalyzed": 真偽値}`) を足し、欠けたキーは不正とする (`#[serde(default)]` は使わない)。 音符の `center.auto` は `null` か、有限で `center.base` ± 1200 セントの範囲の数値とする。 `center` 以外の `auto` と、`quantize`・`original` は、今のとおり `null` だけを読む
- 移行は、版 4 の `project.json` と `history.bin` の各版のドキュメントに `"key": null` と `"auto_pitch": null` を加える。 音符は変えない。 移行関数 `migrate_project_v4_to_v5` と `migrate_history_v4_to_v5` は `crates/vox-io/src/project.rs` に置き、`Migrations::default()` の 2 つの列の末尾に足す。 版 1〜3 は版 4 を経て版 5 にする
- ADR 0021・0027 の「`auto` は常に `null`」を、本決定で `center` の `auto` について置き換える。 `modulation_scale`・`drift_scale`・`gain_db` の `auto` と、`quantize`・`original` は変えない。 ADR 0021・0027 は書き換えない

## 理由

- 補正の値を `auto` の層に置くと、手で直した値 (`manual`) に触れずに補正を重ねられる (原則 3)。 `manual` を消すと `auto` の値に戻り、`auto` を消すと `base` に戻る。 補正率 0% の部分は、`auto` に `base` と同じ値を持たせても有効値が解析値と一致し、元の音と同じに保てる (原則 2)。 案 A は、この「戻る先」を持てない
- 値を持つ層を `center` に絞るのは、補正が動かすのは中心音高だけで、揺れ・ドリフト・音量には作用しないため (原則 6)。 型は `Layered<T>` で共通にし、使わない `auto` は常に `None` として読み込みでも検査する
- `has_manual_edit` が `auto` を見ないのは、補正を再解析で消せるようにするため。 `auto` を見ると、補正だけの音符が手で直した音符になり、再解析で残って、補正の値が古いまま残る (案 D)
- キーを `Document` に持つのは、Phase 3 のキーの自動判定の結果を、ユーザーが修正でき (原則 5)、Undo で戻せる (原則 1) ようにするため。 補正の記録も同じ理由で `Document` に持つ。 Undo/Redo でドキュメントと知らせが食い違わない (案 H を採らない理由)
- 保存形式の変更を f060 に集め、版を上げるのは 1 回にする。 版を上げずに鍵を足す案 J は、古いアプリの「開けない」の伝え方を誤らせる。 版 5 のプロジェクトを古いアプリが開けないことは、版 3 (ADR 0031)・版 4 (ADR 0036) のときと同じ規則であり、これを許す
- `Document::from_parts` を変えないのは、呼び出し側 (テスト・読み込み・各コマンド) が多く、引数を増やす変更が広がりすぎるため。 キーと補正の記録は、作ったドキュメントに `with_key`・`with_auto_pitch` で足す
- 移行関数を `project.rs` に置くのは、v2→v3・v3→v4 の移行関数が同じファイルにあり、`Migrations` の 2 つの列 (project と history) を同じ場所で足せるため。 `history.bin` のフレーズとトラックの鍵 (ハッシュ) は、`center` 以外の層の JSON の形が変わらないため変わらない。 読むときの名前にだけ使い、次の保存で版 5 のハッシュで書き直す

## 影響と扱い

- [docs/tech-spec.md](../tech-spec.md) の `### ドキュメント（Document）` (キーと補正の記録)、`### 音符（Note）` (`Layered` の `auto`、有効値の順、`center` だけが `auto` を使うこと、`has_manual_edit` が `auto` を見ないこと)、`## 編集と Undo/Redo` (`SetKey`)、`## 永続化` (版 5 と移行) を、本 ADR の決定に合わせる。 [docs/spec.md](../spec.md) の `## 画面` のツールバーの段落にキーの選択を書き、[docs/glossary.md](../glossary.md) にキー・主音・調・キーなし・補正の記録・`SetKey` の用語を足す
- 補正の計算と `center.auto` を書くコマンドは f061、ガイドの ①-3 の知らせと「補正」メニューは f062、元の位置の線は f063 で作る。 f060 は型・保存・ツールバーの選択だけを作り、アプリが作るドキュメントの `auto` はすべて `None` で、再生音は変わらない (原則 2)
- キーの自動判定は Phase 3 で作る。 f060 は、読み込みと解析の完了でキーを変えない
- `quantize`・`original` の層を加える設計は、別に保存形式の版を上げる
- 版 5 のプロジェクトは、版 4 までのアプリでは開けない。 版 4 までのプロジェクトは、新しいアプリで版 5 に移行して開ける。 移行は読み込みの中だけで、元のファイルは書き換えない (保存したときに版 5 で書く)
- [ADR 0043](0043-tempo-key-layers-and-schema-v8.md) が、後から本決定の一部を改めた。 案 E の不採の理由にある「知らせに要るのは全体の補正のキーだけである」を改め、補正の記録はトラックごとのキーを持つ。 `Document` のキーの持ち方も、`key: Option<MusicalKey>` から判定値と手の値の 2 層に改めた (保存形式の版 8)
