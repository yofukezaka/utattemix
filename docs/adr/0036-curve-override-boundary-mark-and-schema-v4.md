# 0036: 描いたカーブを中心音高からの相対値で持ち、境界の印を加え、保存形式を版 4 にする

- 日付: 2026-12-13
- 対象クレート: なし
- 状態: 採用

## 背景

[ADR 0021](0021-onset-detection-and-timing-layers.md) と [ADR 0027](0027-phase2-round1-analysis-model-and-worker-pool.md) は、音符の層の鍵 (`auto`・`quantize`・`original`・`curve_override`) を round 1 から保存形式に `null` で置き、読むときに `null` 以外なら不正とした。 `curve_override` の型は補正を設計するときに加え、そのときに保存形式の版を上げるかを決めるとした。

Phase 2 の 2 回目の設計 ([design doc](../superpowers/specs/2026-12-12-phase2-manual-editing-design.md)) は、音符の手の編集のうち、描いたカーブ (ピッチカーブの描き直し。 f055) と、分割・結合でできた音符の印 (f053) を、再解析から守る値として音符に持たせる。 手で直した値を再解析で変えない (原則 3) ためである。 [feature doc f051](../superpowers/specs/2026-12-12-f051-note-selection-and-data.md) (Issue #107) は、操作を作る前に、データの形と保存と再解析での保持だけを先に作る。 本 ADR はその判断を記録する。

## 選択肢

| 選択肢 | 内容 | 採否 |
| --- | --- | --- |
| A. 描いたカーブを絶対の音高 (セント) で持つ | 点の値を音高そのもので持つ | 採らない。 描いた後に音符を上下に動かしても、描いた区間が動かない。 合意要件 17 (音符を動かすと、描いた区間も一緒に動く) を満たせない |
| B. 描いたカーブを、有効な中心音高からの相対値 (セント) で持つ | 描いた区間の目標は「有効な中心音高 + 相対値」。 点の間は線形に補間する | 採る |
| C. 分割・結合の結果を、`center.manual` に解析値と同じ値を入れて守る | 新しい鍵を足さず、既存の `manual` に印の役をさせる | 採らない。 「音高を元に戻す」で `manual` を消すと、分割・結合も再解析で失われる |
| D. 境界の印 (`boundaries_edited`) を独立した値として持つ | 分割・結合でできた音符なら真。 戻す操作はなく、Undo で戻す | 採る |
| E. 保存形式を版 3 のまま、音符のキーを足す | 版の番号を上げない | 採らない。 版 3 の読み込みは、欠けたキーと `null` でない `curve_override` を不正とする。 古いアプリが「新しい版」ではなく「壊れている」と誤って伝える |
| F. 保存形式を版 4 に上げ、版 3 までは移行関数で開く | 版 4 のプロジェクトは、版 3 までのアプリでは今の版より新しい版 (`OpenError::NewerVersion`) として開けない | 採る |
| G. `CurveOverride` のフィールドを公開し、読み込みとコマンドで不変条件を検査する | 値を直接組み立てられる | 採らない。 不変条件 (点が狭義に増える、`src` の範囲内、区間が重ならず接しない) を満たさない値を、型を使うすべての箇所で作れてしまう。 検査が読み込みとコマンドの 2 か所に分かれ、後から足す feature で抜けやすい |
| H. `CurveOverride`・`CurveSpan` のフィールドを非公開にし、検査つきの作り方 (`CurveSpan::new`・`CurveOverride::new`) だけで作る | 作れた値は不変条件を満たす | 採る |

## 決定

B・D・F・H を採る。

- 音符 (`Note`) に 2 つを加える。 `curve_override: Option<CurveOverride>` (描いたカーブ。 `None` は描いていない) と、`boundaries_edited: bool` (分割・結合でできた音符なら真)
- `CurveOverride` は、1 つ以上の描いた区間 (`CurveSpan`) の列とする。 `CurveSpan` は 2 つ以上の点の列で、点は元音源時刻 (`SourceFrame`) と、有効な中心音高からの相対値 (`Cents`) の組とする。 どちらもフィールドは非公開で、作り方は検査つきの `CurveSpan::new(points) -> Option<CurveSpan>` (2 点以上、元音源時刻が狭義に増える、相対値が有限) と `CurveOverride::new(spans, src) -> Option<CurveOverride>` (1 区間以上、すべての点が `src.start` 以上 `src.end` 未満、前の区間の最後の点が次の区間の最初の点より前で、接しない) だけとする。 読み出しは `spans()`・`points()`
- `Note::has_manual_edit` は、今の条件に加えて、`curve_override` が値を持つか、`boundaries_edited` が真なら真にする。 再解析 (`merge_analysis`。 変えない) は、描いたカーブと分割・結合の結果を持つフレーズを残す。 `Note::has_render_edit` は変えない (描いたカーブの判定は f055 が加える)
- 解析の結果から作る音符は、`curve_override` を `None`、`boundaries_edited` を偽にする
- `project.json` と `history.bin` のスキーマバージョンを 4 にする。 音符の JSON に `boundaries_edited` (真偽値) を加え、`curve_override` は `null` か、描いた区間の配列 (区間は点の配列、点は `[元音源時刻, 相対値 (セント)]` の 2 要素の配列) とする
- 版 4 の読み込みでは、`boundaries_edited` が欠けている・真偽値でない、`curve_override` が `null` でも配列でもない・空の配列である、不変条件を満たさない (点が 2 つ未満の区間、元音源時刻が狭義に増えない、`src` の範囲の外、区間が重なるか接する、相対値が数値でない) を不正とする。 `project.json` の不正は「開けない」、`history.bin` の不正は「編集履歴を読み込めなかった」とする。 検査の順は、serde の段階 (欠落と型) の後に、`note_from_json` の `CurveSpan::new` と `CurveOverride::new` (不変条件) とする
- 移行は、版 3 の `project.json` と `history.bin` の各音符に `"boundaries_edited": false` を加える。 `curve_override` は版 3 で常に `null` のため変えない。 移行関数 `migrate_project_v3_to_v4` と `migrate_history_v3_to_v4` は `crates/vox-io/src/project.rs` に置き、今の v2→v3 と同じ形 (`fn(Value) -> Value`) で `Migrations::default()` の 2 つの列に足す。 版 1・版 2 は版 3 を経て版 4 にする
- ADR 0021・0027 の「`curve_override` は常に `null`」を、本決定で置き換える。 `auto`・`quantize`・`original` の 3 つの鍵は変えず、今のとおり常に `null` で書き、`null` だけを読む (2 つ目の設計が、それぞれの層を加えるときに改める)

## 理由

- 描いたカーブを中心音高からの相対値で持つと、音符を動かしたとき (中心音高の有効値が変わるとき) に、描いた区間も同じ量だけ動く (合意要件 17)。 2 つ目の設計の自動補正で中心音高が動いたときも、描いた区間が一緒に動く。 絶対値で持つ案 A では、音符を動かしても描いた区間が動かず、合意要件 17 を満たせない
- 境界の印を独立した値にするのは、「音高を元に戻す」が `center.manual` を消しても、分割・結合の結果が再解析で失われないようにするため (案 C を採らない理由)。 編集値を持たない分割・結合の結果も、`has_manual_edit` が真になり、再解析で残る
- 保存形式の変更を f051 に集め、版を上げるのは 1 回にする。 版を上げずにキーを足す案 E は、古いアプリの「開けない」の伝え方を誤らせる。 版 4 のプロジェクトを古いアプリが開けないことは、版 3 (ピッチマーク。 [ADR 0031](0031-pitch-marks-outside-document.md)) のときと同じ規則であり、これを許す
- 型の作り方を検査つきにするのは、不変条件を満たさない値を型の外で作れなくするため。 読み込み (`note_from_json`) と、f055 のコマンドが同じ作り方を通るので、検査が 1 か所になる。 読み込みで `None` になれば不正として扱う
- 移行関数を `project.rs` に置くのは、v2→v3 の移行関数が同じファイルにあり、`Migrations` の 2 つの列 (project と history) を同じ場所で足せるため。 `history.bin` のフレーズとトラックの鍵 (ハッシュ) は、版 2 の移行 (f029) と同じく、読むときの名前にだけ使い、次の保存で版 4 のハッシュで書き直す

## 影響と扱い

- [docs/tech-spec.md](../tech-spec.md) の `## GUI の実装` (`SelectionState`)、`### 音符（Note）` (`curve_override`・`boundaries_edited`・`has_manual_edit`)、`## 永続化` (版 4 と移行) を、本 ADR の決定に合わせる。 ADR 0021・0027 は書き換えず、置き換えたことは本 ADR に書く。 [docs/glossary.md](../glossary.md) に、描いたカーブと境界の印と選択の用語を足す
- 描いたカーブを作る操作と、レンダリングで使う処理は、f055 で作る。 分割・結合の操作は f053 で作る。 f051 は型・保存・再解析での保持だけを作り、`Note::has_render_edit` は変えない
- `auto`・`quantize`・`original` の層を加える 2 つ目の設計は、別に保存形式の版を上げる
- 版 4 のプロジェクトは、round 2 までのアプリでは開けない。 版 3 までのプロジェクトは、新しいアプリで版 4 に移行して開ける。 移行は読み込みの中だけで、元のファイルは書き換えない (保存したときに版 4 で書く)
