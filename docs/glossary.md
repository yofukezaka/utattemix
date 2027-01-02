# 用語集

仕様書・コード・UI で同じものを同じ名前で呼ぶための対応表。新しい型・関数・変数・UI の文言に名前を付けるときはこの表に従う。ない用語を新しく使う場合は、この表に追加してから使う。

## トラックの役割

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| カラオケ音源 | `Karaoke` | 伴奏だけの音源。テンポ・拍の解析元 |
| オリジナル音源 | `OriginalMix` | 原曲の完成音源（ボーカル入り）。ボーカル分離の入力 |
| オリジナルボーカル | `OriginalVocal` | 原曲のボーカル。分離した結果か、ユーザーが別に読み込んだ音源 |
| オリジナルカラオケ | `OriginalKaraoke` | 原曲から歌声を除いた伴奏。ボーカル分離で作る。テンポ、キー、歌い出しの判定には使わない |
| 歌ってみたボーカル | `CoverVocal` | ユーザーが歌ったボーカル。編集・補正の対象 |
| トラックの役割 | `TrackRole` | トラックがカラオケ音源・オリジナル音源・オリジナルボーカル・オリジナルカラオケ・歌ってみたボーカルのどれか |
| オリジナルのトラック | `TrackRole::is_original` | 役割がオリジナル音源・オリジナルボーカル・オリジナルカラオケのトラックの総称。ミュートして加わり、書き出しに入らない |

「ボーカル」とだけ書くと、オリジナルボーカルと歌ってみたボーカルのどちらか分からない。コードでも文書でも必ずどちらかを明記する。

## 音高

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| F0（基本周波数） | `f0` | 声の基本周波数。解析の結果（`F0Frame::f0`・`AnalysisFrames`）ではセント（`Cents`）で持つ |
| セント | `Cents` | 音高の内部単位。MIDIノート番号×100。補正の計算はすべてセントで行う。`f64` を包んだ型 |
| ピッチカーブ | `PitchCurve` | 時間とともに変わる音高（セント）の列 |
| 音符 | `Note` | ボーカル編集で操作する単位。開始・終了・音高を持つ |
| フレーズ | `Phrase` | 無声区間で区切った音符のまとまり。 音符列の構造共有、編集履歴の重複除去、レンダリングのセグメントの単位 |
| 中心音高 | `center` | 音符を代表する音高 (セントの絶対値)。 解析値 (`base`)・自動補正値 (`auto`)・手動値 (`manual`) の層を持つ `Layered<Cents>` で、補正が動かすのはこの値 (`auto` を持つのは `center` だけ)。 ずらし量ではない |
| ドリフト | `drift` | 音符内のゆっくりした音高の変化。 しゃくり・フォールの区間 (中心音高の計算が外したフレーム) は F0 − 中心音高、安定した区間は F0 − 中心音高を端の傾きを延ばした直線で埋めて通した 3 Hz の低域通過 (境目から 180 ms は前後の区間の値からつなぐ) |
| モジュレーション | `modulation` | 音符内の速い揺れ（ビブラートなど） |
| ビブラート | `Vibrato` | 周期的な音高の揺れ |
| 揺れ | `modulation_scale` | UI での名前。 音符のモジュレーションの倍率。 `Layered<f64>` で持ち、解析値 (`base`) は常に 1.0。 範囲は 0〜200% (0.0〜2.0)、既定は 100%。 100% は `manual` を持たない。 右ペインの「詳細」の「音符」の欄のスライダーで、選んだ音符ごとに変える (f054)。 ガイドの ①-4 のスライダー (f056) も同じ値を変える。 枠があるスライダーは ← / → で 1% ずつ変える (f212) |
| ふらつき | `drift_scale` | UI での名前。 音符のドリフトの倍率。 範囲・既定・持ち方・スライダーは「揺れ」と同じ (f054)。 ← / → の操作も同じ (f212) |
| しゃくり | `Scoop` | 音符の頭で下から目標の音高へ上がる表現 |
| フォール | `Fall` | 音符の終わりで音高が下がる表現 |
| 解析信頼度 | `confidence` | 解析結果の確からしさ（0.0〜1.0） |
| 移調量 | `transpose_semitones`、`TransposeSemitones` | 原曲とのキーの差。 「自分の歌 − オリジナルの歌」の半音の整数で、−24〜＋24 (`TransposeSemitones` は範囲の外の値を作れない)。 `お手本の高さ (セント) + 移調量 × 100 = 自分の歌の高さ (セント)`。 曲全体で 1 つ。 UI の文言は `原曲とのキーの差` |
| 音符の識別子 | `NoteId` | トラックの中で一意に音符を指す整数。 次に振る番号は `VocalAnalysis` が持ち、再利用しない |
| トラックの解析結果 | `VocalAnalysis` | 歌ってみたボーカルとオリジナルボーカルのトラックが持つ解析結果 (持てる役割かは `TrackRole::holds_analysis`)。 解析のフレームの値のファイルのハッシュ (`AnalysisHash`)、フレーズの塊の列、次に振る音符の識別子を持つ。 `Track::analysis` は `Option<VocalAnalysis>` で、解析していないトラックは `None`。 解析して音符が 0 個だったトラックは、空のフレーズの列を持つ `Some` で、`None` と区別する |
| 解析のフレームの値 | `AnalysisFrames` | 解析のフレーム (一定のホップで並べた、F0 などを求める単位。 i 番目は元音源時刻 i × ホップ) ごとの F0、有声確率、音量、`FrameClass`、ドリフトと、ホップ、解析の手法の版。 `analysis\` のファイルに置き、ドキュメントには入れない |
| フレームの区別 | `FrameClass` | 解析のフレームの区別。 有声 (`Voiced`。 F0 推定器が有声と判定)、無声 (`Unvoiced`。 子音・ブレス)、無音 (`Silence`。 有声でなく、音量が無音の閾値 (-50 dBFS) 未満) |
| 解析結果のハッシュ | `AnalysisHash` | 解析結果のファイルの内容の blake3 ハッシュ (32 バイト)。 ドキュメントが解析のフレームの値を参照するときの名前 |
| ピッチマーク | `PitchMarks` | 声の 1 周期ごとの基準点と、その作り元。 音源のハッシュ (`SourceHash`)、解析のフレームの値のハッシュ (`AnalysisHash`)、サンプルレート、求め方の版、マークの列 (`SourceFrame`。 狭義に増える) を持つ。 マークの列が狭義に増えない値は `PitchMarks::new` が `None` を返す。 ドキュメントの版 (`VocalAnalysis`) には入れず、(音源のハッシュ、解析のフレームの値のハッシュ) の組で引く |
| ピッチマークのハッシュ | `PitchMarksHash` | ピッチマークのファイルの内容の blake3 ハッシュ (32 バイト)。 `project.json` の `pitch_marks` が参照するときの名前で、ファイルの名前になる |
| 層を持つ値 | `Layered<T>` | 解析値 (`base`)、自動補正値 (`auto: Option<T>`)、手動値 (`manual: Option<T>`) を持つ値。 有効値 (`effective`) は `manual` があれば `manual`、なければ `auto` があれば `auto`、どちらもなければ `base`。 `Note` の `center`・`modulation_scale`・`drift_scale`・`gain_db` が使う |
| 出力上の範囲 | `OutputSpan` | 出力上の開始位置 (`TrackFrame`) と長さ (`FrameCount`) の組。 音符のタイミングの層と、再生の列の要素 (`PlaybackSegment::span`) が持つ (開始位置は開始位置補正を足す前の時刻) |
| 表現のタグ | `ExpressionTag` | 音符につける表現の種類。 `Vibrato`、`Scoop`、`Fall` |
| 解析した音符 | `AnalyzedNote` | 解析が返す音符。 元音源上の範囲、中心音高、信頼度、タグを持つ。 ドキュメントの `Note` に入れるときに層と出力時刻 (開始位置補正を足す前の出力時刻) が加わる |
| F0 推定の結果 | `F0Track` | `F0Estimator` の結果。 ホップと、解析のフレームごとの F0 (セント。 無声なら値なし)、有声確率、有声の判定の列 |
| 解析のフレームの F0 | `F0Frame` | `F0Track` の 1 フレーム分の値。 F0 (`f0`。 セント。 有声のフレームだけが持つ) と有声確率 (`voiced_probability`) の組。 有声の判定は `is_voiced` で、F0 を持つかどうかで決まる |
| トラックの解析結果の置き換え | `Document::with_track_analysis` | 指定したトラックの解析結果 (`VocalAnalysis`) を置き換えた新しいドキュメントを返す。 解析の結果と解析し直した結果を、1 つの履歴として積むために使う |
| 手で直した値を持つか | `Note::has_manual_edit` | `Layered` のどれかの `manual`、または `TimingLayers` の `manual` が値を持つか、無音化 (`muted`) されているか、描いたカーブ (`curve_override`) が値を持つか、境界の印 (`boundaries_edited`) が真の音符か。 自動の値 (`Layered` の `auto` と `TimingLayers` の `quantize`) は見ない。 解析し直しで、この音符を含むフレーズは分け直さない (手の対応の行にある音符を含むフレーズも分け直さないが、手の対応はこの判定に数えない) |
| 描いたカーブ | `CurveOverride`、`Note::curve_override` | 音符の一部分を描き直した区間 (`CurveSpan`) の列。 `Note::curve_override` は `Option<CurveOverride>` で、`None` は描いていない。 点は元音源時刻 (`SourceFrame`) と、有効な中心音高からの相対値 (`Cents`) の組。 フィールドは非公開で、検査つきの `CurveOverride::new(spans, src)` で作る。 保存形式の版 4 から ([ADR 0036](adr/0036-curve-override-boundary-mark-and-schema-v4.md)) |
| 描いた区間 | `CurveSpan` | 描いたカーブの 1 区間。 2 点以上で、元音源時刻が狭義に増える。 フィールドは非公開で、検査つきの `CurveSpan::new(points)` で作る。 読み出しは `points()` |
| カーブを描く | `VocalEditorState::draw_curve`、`NoteSelectTool` の描くモード、「詳細」の「音符」の欄のチェックボックス「カーブを描く」 | ON にして音符の中 (時刻が音符の解決した後の範囲 `[start, end)` にある点。 縦の位置は問わない) をなぞると、なぞった区間の目標のピッチカーブがマウスの軌跡に置き換わる操作 (f055)。 描いた区間は描いた形のまま鳴り、両端は前後のカーブへ 30 ms でつながる。 描ける音高は `center.base` ± 1200 セント。 `draw_curve` の既定は false で、保存せず、右ペインを「ガイド」にしたら OFF にする。 ON の間は、音符の本体と右端のドラッグで音高・開始位置・長さを変えず、右の領域のうち音符の領域 (声の大きさのグラフの欄を除く) の上のポインターを十字 (`CursorIcon::Crosshair`) にする。 表示対象がない、または音符が 0 個のときはチェックボックスを無効にする。 「発音位置を直す」と同時には ON にならない (片方を ON にすると、もう片方を OFF にする) |
| 境界の印 | `Note::boundaries_edited` | 分割・結合でできた音符と、発音位置の修正で始まりか終わりが動いた音符なら真になる真偽値。 `Note::has_manual_edit` を真にし、再解析で分割・結合と発音位置の修正の結果を残す。 保存形式の版 4 から |
| 音を作り直す編集値を持つか | `Note::has_render_edit` | 中心音高・揺れの倍率 (`modulation_scale`)・ドリフトの倍率 (`drift_scale`) のどれかで有効値が解析値と一致しないか、無音化 (`muted`) されているか、描いたカーブ (`curve_override`) を持つ音符か (描いたカーブの判定は f055 から)。 値の一致は `f64` の `==` で判定する (許容差なし。 `-0.0` と `0.0` は一致、NaN は不一致)。 音量 (`gain_db`) と開始位置・長さ (`timing`) は見ない。 このような音符を 1 つでも含むフレーズだけが、`plan_segments` でレンダリングの範囲になる。 解析値と同じ値の `manual` だけを持つ音符は偽 (`has_manual_edit` とは別) |
| フレーズの組み立て | `Phrase::new` | 音符の列からフレーズを作る。 空の列、元音源時刻の順でない列、重なる列は `None` を返し、接する列 (前の `src.end` が次の `src.start` と等しい) は作れる |
| 解析のフレームの値の組み立て | `AnalysisFrames::new` | 列からフレームの値を作る。 列の長さの不一致、ホップ 0、F0 と `FrameClass::Voiced` の不一致、有限でない値、範囲外の有声確率は `None` を返す |

## 時間とテンポ

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| 元音源時刻 | `source time`、`SourceFrame` | 音源ファイル上の位置。編集しても変わらない |
| 出力時刻 | `output time`、`TrackFrame`、`Seconds` | タイムライン上の位置。タイミング編集・開始位置補正で変わる (音符の時刻 (`TimingLayers`) は開始位置補正を足す前の時刻で、補正では変わらない)。 トラックの中は `TrackFrame`、トラックをまたぐ位置は `Seconds` で表す |
| 元音源のフレーム番号 | `SourceFrame` | 元音源時刻。 音源の先頭からのフレーム番号 (音源のサンプルレートで数える。 `u64`) |
| 音源上の範囲 | `SourceRange` | 音源上の範囲 `[start, end)`。 `SourceFrame` の組 |
| トラックのフレーム番号 | `TrackFrame` | 出力時刻を、そのトラックの音源のサンプルレートで数えたフレーム番号。 タイムラインの 0 秒が 0 で、開始位置補正で負になりうる (`i64`)。 音符の時刻 (`TimingLayers`) は例外で、開始位置補正を足す前の時刻を `TrackFrame` の値として持つ |
| フレーム数 | `FrameCount` | 音源のサンプルレートで数えた長さ (`u64`)。 フェードの長さ、音源の長さ (`Source::frames`)、音符の長さに使う |
| フレームのずれ | `FrameOffset` | 元音源時刻と出力時刻の差 (`i64`)。 開始位置補正の型。 `TrackFrame` = `SourceFrame` + `FrameOffset` |
| 秒 | `Seconds` | トラックをまたぐ時刻 (位置と長さ) を秒で表す型 (`f64`) |
| トラックの時間の基準 | `TrackTimebase` | 音源のサンプルレートと開始位置補正を持ち、トラックの中の時刻と秒の変換を 1 か所に集める値 |
| 時間マップ | `TimeMap`、`resolve_time_map` (`TimeMapInput`) | 出力時刻から元音源時刻への対応。 音符の値から求め、保存しない (`TimeMapStore` が、入力が同じなら前の結果を使い回す)。 開始位置補正 (`Track::offset`) は含まない。 自動の値だけで補正だけの配置を決める 1 段目と、手の値を入れる 2 段目で求める。 区分の列 (`TimeMap::segments`) と、音符ごとの結果 (`TimeMap::notes`) を持つ |
| 補正だけの配置 (P1) | `PlacementSolver::home`、`resolve_quantized_time_map`、`settle_quantizes` | 手の値を除き、タイミングの自動の値 (`timing.quantize`) だけで決めた音符の配置。 自動の値がなければ `src` の位置と長さ。 保存せず毎回求める。 時間マップの 2 段目はこれを「もとの位置」「もとの長さ」にする。 `resolve_quantized_time_map` は手の値をないものとした時間マップ、`settle_quantizes` は保存した自動の値の開始をこの配置の開始に直す一覧を返す (vox-model) |
| 動く量 | `PlannedNote::offset`、`QuantizeCluster::aim` | タイミングの自動の値の開始 − `src` の開始。 整数のフレーム数で、自動の値がなければ 0。 まとまりの中では同じ値にする。 計画の結果の K は、対象のうち、無音でも手で決めた音符でもなく、今のままにしておらず、動く量が 0 でない音符の数 (`TrackTimingResult::moved`) |
| 音の高さの扱い | `PitchStrength` (`Off`、`Amount`) | 全体の補正と全体の上書きの計画とコマンドが受け取る、音の高さを補正するかどうかと補正率。 `Off` は音の高さを補正せず、前の補正の値 (`center.auto` と補正の保留の印) を消す。 補正率 0.0 の `Amount(0.0)` とは別で、`Amount(0.0)` は解析値と同じ高さを `center.auto` に書く。 選んだ音符の補正と上書きは、`Off` を持たず補正率 (`amount`) を受け取る (f211) |
| 補正の値を持つかの判定 | `has_pitch_correction` | トラックの解析結果の音符に、音の高さの補正の値 (`center.auto`) を持つものがあるかを返す vox-core の関数 (f211) |
| 補正の計画 | `Session::plan_correction`、`plan_correction_of_notes`、`plan_clear_correction_of_notes`、`can_clear_correction_of_notes`、`CorrectionPlan`、`TimingSettings`、`TrackTimingResult`、`TimingStatus`、`plan_quantizes` (`QuantizeCluster`、`QuantizePlan`) | 狙う位置と強さから、音符ごとのタイミングの自動の値を限界の中で決め、音高の補正と同じコマンドにする計算 (f139)。 版は変えない。 限界と「今のまま」にする音符の判定と解き方は vox-model の `plan_quantizes`、狙いの動く量、対象、記録、数は vox-core の `correction_plan.rs`。 `CorrectionPlan` は、コマンドと、トラックごとの結果 (状態 `TimingStatus`、動かした音符の数、対象の手で決めた音符の数) を持つ。 画面 (ガイドの ①-3、「補正」メニュー、「詳細」) は、このコマンドをそのまま適用し、結果から文を作る (f141)。 `can_clear_correction_of_notes` は、選んだ音符の補正を消すと値が消えるかだけを返し、「詳細」のボタンの有効の判定に使う |
| 補正のコマンドのタイミングの値 | `TimingCorrection`、`TimingRecordChange` (`Keep`、`Set`) | 補正のコマンドが書く、自動の値の列 (`None` は消す。 ない音符は変えない) と、タイミングの記録の書き方。 コマンドは限界の判定をせず、そのまま書く |
| 上書き (手で直した値の上書き) | `Command::OverwriteManualEdits`、`OverwriteManualEditsOfNotes`、`note_edit::clear_manual_edits` | 対象の音符の手の値 (中心音高、揺れ・ふらつきの倍率、描いたカーブ、開始位置と長さ) と前の補正の音高の値を消してから、自動で補正し直す操作 (f143)。 無音、発音位置の修正、分割と結合、音量は残る。 1 つの履歴になる。 全体の上書きを `PitchStrength::Off` で行うと、音の高さは補正し直さず、タイミングだけを補正する (音源が登録簿にないトラックは何も変えない。 f211) |
| 上書きの計画 | `Session::plan_overwrite`、`plan_overwrite_of_notes`、`OverwritePlan` | 手の値を消した版 (`OverwritePlan::cleared`) で補正の計画を求め、上書きのコマンドにしたもの。 結果の数と文は `cleared` から作る |
| 上書きで消す手の値を持つ音符 | `Note::has_overwritable_edit`、`overwritable_note_count`、`overwritable_note_count_of` | 中心音高の手の値、描いたカーブ、揺れ・ふらつきの倍率の手の値、開始位置と長さの手の値のどれかを持つ音符と、その数。 `is_hand_edited` (手で直した音符) とは違い、開始位置と長さを数え、無音は数えない |
| 上書きの確認の画面 (`手で直した音符も補正する…`) | `confirm_dialog::manual_overwrite`、`ManualOverwriteTarget` (`AllNotes`・`SelectedNotes`)、`ManualOverwriteCounts`、`ManualOverwriteChoice`、`CorrectionAction::OverwriteManual`、`Flow::manual_overwrite` (vox-app) | 「補正」メニューから開き、`すべての音符` か `選んだ音符` を選んで `消して補正する` を押すモーダルの確認の画面 (f143)。 別のプロジェクトがある保存先への上書きの確認 (`confirm_dialog::overwrite`) と、書き出し先のファイルの上書きの確認 (`confirm_dialog::overwrite_export`) とは別の画面 |
| 時間マップの写し | `TimeMap::output_at`、`TimeMap::source_at`、`TimeMap::outputs_at_ascending` | 元音源時刻を出力時刻へ (`output_at`)、出力時刻を元音源時刻へ (`source_at`) 写す。 どちらも端数つきのフレームで、開始位置補正を含まず、区分の列の外の時刻はそのまま返す。 `outputs_at_ascending` は、小さい順の元音源時刻の列を 1 回の走査で写し、結果は `output_at` とビット単位で同じ |
| 時間マップの置き場 | `TimeMapStore` (vox-core) | トラックごとに最後の時間マップを 1 つ持ち、入力が同じなら同じ `Arc` を返す置き場。 再生の計画と `Session::time_map` が共有する |
| 時間マップを引く口 | `Session::time_map` | 今の版 (トランザクションの間は仮の版) のトラックの時間マップを返す。 トラック、解析結果、音源の登録のどれかがなければ `None` |
| 時間の編集を反映した時刻の対応 | `TrackTime` (vox-app の `track_time.rs`)、`VoxApp::track_time` | 開始位置補正 (`TrackTimebase`) と時間マップをまとめた値。 ボーカル編集の描画と当たり判定が、聞こえる位置を求めるのに使う。 音符の位置 (`placed_notes`、`span_seconds`)、元音源時刻から秒 (`seconds_at_sources`)、秒から元音源時刻 (`source_position_at` は端数つき、`source_frame_at` は整数のフレーム) を持つ |
| 見えているフレーム | `VisibleFrames` (vox-app の `vocal_editor_view.rs`) | 表示に入る解析のフレームの番号の範囲と、各フレームの x。 1 回の描画で 1 回だけ求め、無声区間の帯、ピッチカーブ、声の大きさのグラフが共有する |
| 時間マップの区分 | `TimeSegment` | 元音源時刻の範囲 (`source`) と、開始位置補正を足す前の出力時刻の範囲 (`output`) と、種類 (`SegmentKind`) の組。 区分の列は、[0, N) の両方を隙間も重なりもなく覆う |
| 区分の種類 | `SegmentKind` (`Identity`、`VowelStretch`、`GapShrink`、`GapExtend`) | `Identity` は 1:1 で写す (ずれ `shift` つき)、`VowelStretch` は母音の伸縮、`GapShrink` は間の最も静かな所を縮める、`GapExtend` は間の最も静かな所を延ばす (素材を広げてよい範囲 `material` つき) |
| 解決した後の音符 | `ResolvedNote` | 時間マップが求めた音符の識別子 (`id`)、出力の範囲 (`span`)、開始位置・長さが `manual` の値のとおりにならなかった印 (`start_differs`、`len_differs`)、母音の伸縮 (`stretch`) |
| 母音の伸縮比 | `VowelStretch` (`ratio`、`out_of_range`) | 伸ばし部分の合計の、出力の長さ ÷ もとの長さと、判定の範囲 (0.5〜2.0。 端ちょうどは範囲の中) を外れたか。 伸ばせない音符では持たない (`ResolvedNote::stretch` が `None`) |
| 時間マップの数値の組 | `TimeMapParams` | 出だし・残す母音・直前の子音の上限・つなぎの長さ・短い間の上限 (`short_gap_max_ms`)・有声の子音とみなす部分の上限 (`voiced_consonant_max_ms`。 0 なら探さない) (ミリ秒)、静かさの幅 (dB)、伸縮の判定の下限と上限。 既定値は `Default` に 1 か所だけ置く。 ミリ秒は、サンプルレートで四捨五入してフレーム数にする |
| 位置を解く口 | `PlacementSolver` (`new`、`solve`、`solve_linear`、`home`、`join_notes`、`move_note_start`) | 配置の材料を 1 回だけ求め、音符の `manual` の値だけを差し替えて開始位置と長さを何度も解く vox-model の型。 `resolve_time_map` と同じ解き方を通る。 `join_notes` は、くっついて続く音符を 1 つにまとめた版の口を、まとめた音符の材料だけを求め直して作る。 `move_note_start` は、音符の始まり (つながった前の音符は終わりも) を元音源時刻で動かした版の口を、触る音符と前の間の材料だけを求め直して作る。 `join_notes` と `move_note_start` は、触る音符の自動の値を引数で受け取り、P1 を求め直す |
| 配置の材料 | `NoteLimits`、`GapLimits` (`PlacementSolver::notes`、`PlacementSolver::gaps`) | 音符ごとの識別子・元音源の範囲・最短の長さ・伸ばせるかと、間ごとの長さ・縮む限界 (G)・短い間か。 長さが変わらない間 (くっついている、短い間) かは `GapLimits::keeps_len` |
| δ に比例して動く値 | `Linear`、`LinearSpan` | δ が t のとき `at + slope × t` の値と、その開始位置と長さの組。 `PlacementSolver::solve_linear` の入出力 |
| 動かす量 | `delta` (文書では δ) | 音符の開始位置か右端を動かす量。 音源のレートのフレーム数 |
| 操作の計画 | `TimingPlan`、`Session::plan_timing`、`plan_timing` (`timing_plan.rs`) | 押した時点の版から 1 回作り、動かせる δ の範囲 (`range`)、望む δ に対する書くコマンドと止まった原因 (`step`) を返す vox-core の値 |
| 分割・結合の計画 | `Session::plan_split`、`Session::plan_merge`、`plan_split`・`plan_merge` (`split_merge_plan.rs`)、`PlanMemo` | 今の版とその時間マップから、分割・結合で適用するコマンドと、`timing.quantize` (自動の値の段) と `timing.manual` (手の値の段) に書く値を作る vox-core の口。 分割は `Option<Command>`、結合は `Option<MergeDecision>` を返し、できないときは `None` (結合のうち、後ろの手で決めた音符が値の位置から遠ざかるときと、曲の終わりとの間が 0 フレームで、まとめた音符自身を書く位置に置けないときは `MergeDecision::MovesHandPlacedNote`。 自動の値の段で端を保てないときは `None`)。 vox-app は分割の計画、結合の計画、解析値に戻すコマンドの最後の 1 つずつを `PlanMemo` に覚える |
| 結合の計画の結果 | `MergeDecision` (`Merge`、`MovesHandPlacedNote`) | `Session::plan_merge` の結果。 `Merge(Command)` は結合できて適用するコマンド、`MovesHandPlacedNote` は、まとめられる列はあるが、後ろの手で決めた音符が値の位置から遠ざかるか、曲の終わりとの間が 0 フレームで、まとめた音符自身を書く位置に置けないため結合できないこと。 まとめる列がないなど、ほかの原因は `None` |
| 操作の種類 | `TimingEdit` (`Move`、`RightEdge`) | 開始位置と長さを変える操作の区別。 `Move` は本体のドラッグと ← / →、`RightEdge` は右端のドラッグ |
| 望む量に対する結果 | `TimingStep` | 範囲に収めた δ、書くコマンド、止まった原因の組 |
| 止まった原因 | `TimingStop`、`NoteSide` | 限界で止まった理由の区別 (design doc の `### 理由の文の一覧` の行)。 `NoteSide` は 13・14 の原因の音符が選んだ音符の前 (`Before`) か後ろ (`After`) か。 文は vox-app が持つ |
| 理由の文 | `messages::timing_stop_message` (vox-app) | 止まった原因 (`TimingStop`) ごとの、理由と次にできることを伝える文。 左右と右端のドラッグのポインターの近くと、← / → の操作の文の行に出す |
| 開始位置のキー操作 | `ShortcutAction::MoveNotesEarlier`・`MoveNotesLater`・`MoveNotesEarlierFine`・`MoveNotesLaterFine`、`VoxApp::nudge_selected_notes` (`app/timing_nudge.rs`) | ← / → で、選んだ音符の開始位置を 10 ms、Shift+← / → で 1 ms 動かす操作 (f122)。 音源のサンプルレートで最も近いフレーム数にし、操作の計画 (`TimingEdit::Move`) の値を `SetNoteTimings` で適用する。 1 回の押下が Undo の 1 段 |
| 操作の文の行 | `VoxApp::operation_notice`、`OperationNotice` (`app/timing_nudge.rs`) | ← / → と J の操作ができなかった理由の文 (f122) と、「詳細」の `選択を補正` のタイミングの結果の文 (f141) を、ステータス表示のプロジェクトの名前の行のすぐ下に出すもの。 文 (`String`。 複数の文は改行でつなぐ) と、出したときの版・表示対象・選んでいる音符を持ち、どれかが変わったら捨てる。 補正と取り消し (全体と選んだ音符) でも、置き換えるか消す |
| 結合できない理由の文 | `messages::MERGE_REFUSED_MESSAGE`、`messages::MERGE_REFUSED_REASON`、`VoxApp::merge_refusal` | `MergeDecision::MovesHandPlacedNote` のときの文。 J では操作の文の行に `MERGE_REFUSED_MESSAGE` を出し、選べない「結合」「音符を結合」のホバーには、同じ文から最後の句点を外した `MERGE_REFUSED_REASON` を出す |
| 右端 | `right_edge_at`、`RIGHT_EDGE_WIDTH_PX` (`timing_drag.rs`) | 左右にドラッグすると長さが変わる、音符の本体の右の線から内側へ 6 px (本体の幅の 3 分の 1 が小さければその幅) の範囲。 重なるときは手前の音符で決め、間のない音符の境目の線の上は前の音符の右端。 ポインターは「↔」(`CursorIcon::ResizeHorizontal`) |
| 左右と右端のドラッグ | `TimingDrag` (`timing_drag.rs`)、`TimingDragEnv`、`NoteSelectTool::timing_drag` | 音符の本体を左右にドラッグして開始位置を、右端を左右にドラッグして長さを変える操作と、その間に持つ値 (計画、押した時点の時間マップ、ポインターの位置、範囲に収めた量、止まった原因) |
| 量の表示 | `amount_text`、`drag_text` (`timing_drag.rs`)、`vocal_editor_view::paint_wrapped_hover_text` | 左右と右端のドラッグの間、ポインターの近くに出す文。 範囲に収めた量 (`+35 ms`・`-35 ms`・`0 ms`)、理由の文、伸び縮みの警告の順 |
| レーンの量の文 | `LaneDrag`、`TimelineTools::lane_drag`、`lane_offset_text` (`timeline.rs`) | レーンのドラッグで開始位置を動かしている間、ポインターの近くに出す、押した時点の開始位置との差の文 (f201)。 `+0.120 秒`・`-0.120 秒`・`0.000 秒` の形 |
| 発音位置の修正 | `VocalEditorState::edit_onsets`、`VoxApp::onset_edit_active`、「詳細」の「音符」の欄のチェックボックス「発音位置を直す」 | 解析した音符の始まり (発音位置) に縦線を出し、左右のドラッグで直すモード (f123)。 `edit_onsets` の既定は false で、保存せず、右ペインを「ガイド」にしたら OFF にする。 「カーブを描く」と同時には ON にならない。 表示対象がない、音符が 0 個、解析のフレームの値がないときは選べず、OFF と同じに扱う |
| 始まりの線 | `onset_line`、`onset_line_at`、`ONSET_LINE_OVERHANG_PX`・`ONSET_LINE_WIDTH_PX`・`ONSET_GRAB_PX`、`OnsetDrag` (`onset_line.rs`)、`NoteSelectTool::onset_drag` | 表示対象の音符の始まりに出す縦線と、その形、つかめる範囲 (左右 4 px)、ドラッグの間に持つ値 (トラック、計画、ポインターの位置、止まった原因) |
| 発音位置の計画 | `OnsetPlan`、`Session::plan_onset`、`plan_onset` (`onset_plan.rs`) | 押した時点の版から 1 回作り、動かした量に対する音符の始まりの位置、書くコマンド、止まった原因 (`step`) を返す vox-core の値。 解析のフレームの境を今の位置から 1 つずつ調べ、端の聞こえる位置を保てなくなる手前で止める。 保てるかは、自動の値の段、手の値の段の順に調べる |
| 発音位置の計画の結果と止まった原因 | `OnsetStep`、`OnsetStop` | 収めた位置 (`at`)、書くコマンド、止まった原因の組。 原因は、前の音符が短くなる、音符自身が短くなる、前の音符の終わり、曲の頭、補正のために聞こえる位置を保てない (`MovesCorrectedPosition`)、聞こえる位置を保てない (`MovesHeardPosition`)、の 6 つ (優先の順) |
| 発音位置の理由の文 | `messages::onset_stop_message` (vox-app) | 止まった原因 (`OnsetStop`) ごとの、理由と次にできることを伝える文。 始まりの線のドラッグの間、ポインターの近くに出す |
| くっついている | — | 前の音符の `src.end` と次の音符の `src.start` が等しいこと (間が 0 フレーム。 `MergeNotes` と同じ)。 フレーズの境をまたいでもよい |
| 間 | — | 続く 2 つの音符の間の、1 フレーム以上の部分。 曲の頭から最初の音符までと、最後の音符から曲の終わりまでも間とする |
| 短い間 | `GapLayout::is_short`、`TimeMapParams::short_gap_max_ms` | 続く 2 つの音符の間のうち、`src` での長さが 1 フレーム以上、短い間の上限以下 (ちょうどを含む) のもの。 曲の頭と終わりの間は、短くても含まない。 動かした後の長さでは決めない。 長さを変えず、前後の音符の母音が伸び縮みして吸収する (伸び縮みできない音符は、長さを変えずにずれ、その先の音符か間が吸収する)。 上限は 10 ms (f114 の試聴で 50 ms と聴き比べて確定した)。 0 なら短い間はない |
| 続く列 | `GapLimits::keeps_len` (`timing_plan.rs` の `OtherColumn`) | くっついている (間が 0 フレーム) か短い間だけを挟んでつながる音符の、最大の並び。 手で決めた音符かどうかを問わない。 1 つだけの音符も続く列とする。 手で決めていない音符の端は、同じ続く列にある手で決めた音符のためにだけ動く。 例外として、続く列の最後の音符の終わりは、手で決めた音符がどちらの側にもない続く列でも、後ろの長い間が足りないときに縮む。 右端のドラッグで値を書く「列」(選んだ音符だけで作る) と、結合でまとめる列 (間が 0 フレームの音符だけ) とは違う |
| つなぎ以下の間 | — | 前に音符がある間のうち、長さが「つなぎの長さ」(5 ms) 以下のもの (曲の終わりの間も含む)。 残すと伸び縮みする所がなくなるため、音符の直後の部分は置かない。 端数は間の中で戻す。 曲の頭の間は含まない |
| 出だし | — | 音符の `src` の最初の部分。 長さは 50 ms と音符の長さの小さい方。 分割でできた後ろの音符にも同じに当てる。 伸び縮みさせず、音符と一緒に動く。 50 ms は合意要件の値で、変えるときは設計ステージに戻す |
| 母音の伸ばし部分 | `SegmentKind::VowelStretch` (区分の種類) | 音符の `src` のうち、出だしより後ろの、有声のフレーム (`FrameClass::Voiced`) の部分。 伸び縮みするのはここだけである。 ただし、有声の子音とみなす部分のうち 1:1 で写す長さは、伸び縮みしない。 有声でないフレームが音符に入ることがあり (解析し直した後に残ったフレーズ)、その部分は 1:1 で写す。 1 つの音符に伸ばし部分が複数あれば、同じ比で伸縮する |
| 最短の長さ | — | 音符を縮められる限界の長さ。 出だし + 出だしより後ろの有声でない部分 + 残す母音の長さ (50 ms。 合意要件の値で、変えるときは設計ステージに戻す)。 ただし、もとの長さがそれより短い音符は、もとの長さを最短とする。 有声でない部分がなければ「出だし + 50 ms」になる。 伸ばし部分がない音符 (伸ばせない音符) は、長さが変わらない |
| 直前の子音とみなす部分 | — | 音符の直前の間のうち、音符の始まりから前へ続く `FrameClass::Unvoiced` のフレーム。 上限は 50 ms (f114 の試聴で 30・80 ms と比べて確定した) と、間から音符の直後の部分を除いた長さの半分 (切り捨て) の小さい方。 伸び縮みさせず、音符と一緒に動く |
| 有声の子音とみなす部分 | `NoteLayout::voiced_consonant_len`、`TimeMapParams::voiced_consonant_max_ms` | くっついた音符の境の手前の、前の音符の中の部分で、音高が一瞬下がって戻る所の始まりから境まで。 解析の F0 と有声・無声の区別から見つける。 上限は 80 ms (f114 の試聴で確かめて確定した)。 0 と 15 ms 未満では見つからない。 後ろの音符と同じずれで 1:1 に写すが、母音を残すことを優先し、1:1 にする長さは「伸ばし部分の、もとと解決後の短い方 − 残す母音の長さ」まで。 `voiced_consonant_len` は、このうち伸ばし部分にある長さである |
| 音符の直後の部分 | — | 前に音符がある間の、最初の「つなぎの長さ」(5 ms)。 端数を戻す場所として、伸び縮みさせずに残す。 つなぎ以下の間と、曲の頭の間には置かない |
| 最も静かな所 | — | 間から、音符の直後の部分と、直前の子音とみなす部分を除いた範囲で、音量が最も小さいフレームを含み、音量が「最小 + 静かさの幅 (6 dB。 f114 の試聴で 3 dB と比べて確定した)」以下のフレームの続き。 -50 dBFS より小さい音量は、すべて -50 dBFS とみなす。 候補が複数あれば最も長いもの、長さも同じなら前のもの。 間で伸び縮みするのはここだけである |
| 周期の端数 | — | PSOLA で周期を並べたときに、目標の長さに対して余る・足りない 1 周期未満の長さ。 1 周期あたり 10 セント未満で吸収し、残りはくっついた音符へ声が途切れるまで持ち越し、間があればそこで戻す。 時間マップの位置からのずれは半周期以内。 吸収しきれない残りは「持ち越す位相のずれ」(`carry_in`・`carry_out`) |
| 開始位置補正（トラック） | `track offset` | トラック全体を前後にずらす量。カラオケとボーカルの頭を合わせるのに使う |
| 手の印 | `Track::offset_by_hand` | トラックの位置を手で決めたことを示す印。 `SetOffset` で、歌ってみたボーカルの開始位置を変えるとそのトラックに、使うカラオケの開始位置を変えるとすべての歌ってみたボーカルに付く。 オリジナルのトラックの開始位置を変えると、組のオリジナル音源と分離の印のあるものの全部と、動かしたトラックに付く (別に用意したボーカルには、それ自身を動かしたときだけ)。 組にオリジナルのトラックを加えるときは、曲が決まるトラックの印を、加える曲が決まるトラックに写す |
| 発音位置 | `onset`、`Note::src` の始まり | 音が鳴り始める位置。 音符では始まり (`src.start`) そのもので、別の値も信頼度も持たない。 ずれていれば「発音位置を直す」で直す (f123) |
| 拍 | `beat`、`GridBeat` | 拍子の分母の音符 1 つ分のリズムの単位。 6/8 では 8 分音符。 `GridBeat` は、出力時刻、小節番号、小節の中の順番 (1 が小節の頭) の組 |
| 小節 | `bar`、`TempoSection::bar_start` | 拍子の分子の数の拍からなる単位。 区切りごとの小節の頭の時刻 (`bar_start`) から数える |
| 小節番号 | `GridBeat::bar`、`GridPosition::bar` | 小節の通し番号。 テンポの起点の半拍前以降で最初の小節の頭が 1 で、それより前の小節は番号がない (`None`) |
| 小節と拍の線 | `GridLine`、`visible_grid_lines`、`visible_bar_numbers`、`paint_lines` (vox-app の `grid_lines.rs`)、`VoxApp::show_grid_lines` | タイムラインとボーカル編集に引く、小節の頭と拍の縦の線。 画面では同じ名前で、「表示」メニューで消せる。 タイミングを合わせる先の「細かさの線」とは別で、細かさの線は画面に引いていない |
| テンポマップ | `TempoMap` (`Document::tempo_map`) | 時間とともに変わるテンポの記録。 有効な区切りの列 (`TempoSections`) と起点 (`TempoOrigin`) の組で、有効な値がなければ `None` |
| 曲のテンポ | `SongTempo` (`Document::tempo`) | テンポの起点、区切りの列の 2 つの層 (`Estimated<TempoSections>`)、拍子をまとめた値 (vox-model)。 区切りの列の全体が 1 つの層で、起点は 2 つの層が共有する |
| テンポの区切り | `TempoSection`、`TempoSections` | 同じ BPM が続く範囲。 1 つの区切りは、始まり (`start`。 最初の区切りは持たない)、BPM (`bpm`)、小節の頭の時刻 (`bar_start`)、判定のままの印を持つ。 時刻は起点を 0 とする秒。 `TempoSections` は 1 つ以上の区切りを始まりの順に持つ列で、`TempoSections::new` が条件を満たさない列を拒む |
| 判定のままの印 | `TempoSection::on_detected_beats` | 区切りの拍の位置が判定した拍に乗っていることを示す印。 印のある区切りでは、小節の頭を置く操作と区切りを足す操作が 8 分音符の位置に吸い付く |
| テンポの起点 | `TempoOrigin` (`Track`、`Fixed`)、`tempo_origin_seconds` | 区切りの時刻の 0 に当たる位置。 使うカラオケのトラックか、カラオケがなければ固定の秒。 出力時刻は、起点の秒 (`tempo_origin_seconds`) を足して求める。 オリジナル基準の補正の「起点」(`baseline`) とは別のもの |
| 拍子 | `TimeSignature` | 2/4、3/4、4/4、5/4、6/8 のどれか。 曲全体で 1 つで、判定せず、最初は 4/4 |
| BPM の入力の範囲 | `TEMPO_BPM_MIN`、`TEMPO_BPM_MAX` | 手で入力できる BPM の下限 20 と上限 400 (vox-core)。 判定値と、保存された値には当てはめない |
| 使うカラオケ | `Document::used_karaoke` | 今あるカラオケ音源のトラックのうち `TrackId` が最小のもの (最初に読み込んだもの)。 テンポの起点と、テンポとキーの判定 (f134) に使う |
| グリッド | `Grid`、`GridPosition`、`Session::grid` | テンポの区切りの列、起点の出力時刻、拍子から作る小節と拍の格子 (vox-model)。 拍 (`beats_in`) は拍子の分母の音符ごとで、8分、16分、3連などは、拍とは別の「細かさの線」で求める。 `GridPosition` は小節番号と拍の番号の組 |
| 細かさ | `BeatResolution`、`VoxApp::correction_resolution` | タイミングを合わせる線の間隔。 `自動`・`4分`・`8分`・`8分3連`・`16分`・`16分3連` の 6 つで、既定は `自動`。 「詳細」の `自動補正` の欄の `細かさ` で選ぶ (ポインターを重ねると説明の吹き出し)。 ガイドの ①-3、「補正」メニュー、「詳細」の補正が共通で使う 1 つの設定で、保存せず、ドキュメントの差し替えでも変えない。 自動補正の線の間隔で、手の左右のドラッグには効かない (手のドラッグは「合わせる単位」) |
| 細かさの線 | `ResolutionLine`、`ResolutionLines`、`Grid::resolution_lines`、`Grid::lines_in` | タイミングを合わせる先の線。 区切りの小節の頭から、4 分音符を、細かさごとの線の数 (`lines_per_quarter`) で割った間隔で並ぶ (拍子によらない。 `自動` は 16 分と同じ)。 画面の「小節と拍の線」とは別のもの。 手の左右のドラッグが吸い付くのは「合わせる単位の線」(`Grid::snap_lines_in`) |
| 合わせる単位 | `SnapUnit`、`VocalEditorState::snap_unit`、`Grid::snap_lines_in`、`note_section::show_snap_unit_row` | 手の左右のドラッグが吸い付く線の、最も細かい単位 (f179)。 `4分`・`8分`・`8分3連`・`16分`・`16分3連`・`32分` の 6 つで、4 分音符 1 つの中の線の数は順に 1・2・3・4・6・8。 起動時と新規で `16分`、保存しない。 縮小して線の間隔が 8 px 未満になると、粗い単位 (使う単位) に切り替わる。 自動補正の「細かさ」とは別の設定 |
| まとまり | `NoteCluster`、`note_clusters` | タイミングを一緒に動かす音符の組。 先頭の音符と、その後ろにくっついて続く 100 ms 未満の音符。 無音の音符と手で決めた音符 (`timing.manual` を持つ) は、前後でまとまりを切る |
| 狙う線 | `beat_targets`、`BeatTargets`、`ClusterTarget`、`TargetStatus` | まとまりを合わせる先として選んだ、細かさの線。 `自動` は歌全体からの推定で、ほかの細かさは最も近い線を選ぶ。 合わせる位置は、この線をもとに決める (狙う位置) |
| 狙う位置 | `BeatTarget::At` | 強さ 100% で合わせる先の出力時刻。 `自動` では、狙う線に、推定した歌全体の偏りを ±20 ms に収めた値を足した時刻で、ほかの細かさでは狙う線そのもの。 補正前の位置との差が 10 ms 未満のまとまりと、狙う線の確信が足りないまとまりは、動かさない (`BeatTarget::Stay`)。 無音の音符は狙いなし (`BeatTarget::NoAim`) |
| 確信 | `ClusterTarget::confidence`、`EstimateSettings::min_confidence` | `自動` の推定で、まとまりがその線を狙って歌われたとみなす確からしさ (0〜1)。 境より低ければ動かさない (境は 0.7)。 画面には出さない |
| 横軸 | `TimeAxis` | 時刻と x 座標の変換を持つ値。 波形のレーンとボーカル編集が共有する |
| レーンの縦軸 | `LaneAxis` | 波形のレーンの縦方向の座標変換を持つ値 |
| 音高軸 | `PitchAxis` | ボーカル編集の、セントと y 座標の変換、縦の表示位置 (`scroll_px`)、縦の拡大率 (`px_per_semitone`、1 半音あたりの px) を持つ値。 表示できる音高の範囲は MIDI 21 の段の下端 (2050 セント) から MIDI 108 の段の上端 (10850 セント)。 UI 状態で、保存しない (`vocal_editor.rs`) |
| ボーカル編集の UI 状態 | `VocalEditorState` | `PitchAxis`、ピッチカーブの表示 (`show_curve`)、声の大きさのグラフの欄の表示 (`show_loudness`。 既定は表示)、「カーブを描く」の ON/OFF (`draw_curve`)、「発音位置を直す」の ON/OFF (`edit_onsets`)、縦の表示位置の合わせ具合 (`fit`。 `PitchFit`) を持つ値。 保存しない (`vocal_editor.rs`) |
| 半音に合わせる | `VocalEditorState::snap_to_semitone` | 音符の中心音高を動かすときに、半音の位置 (100 セントの整数倍) に吸い付くかの設定。 起動時は ON で、保存しない。 Alt を押している間は逆になる (ドラッグと ↑ / ↓)。 画面の文言は「半音に合わせる」で、右ペインの「詳細」の「音符」の欄のチェックボックスで切り替える。 ガイドの ①-4 の切り替え (f056) も同じ値を読み書きする |
| 拍に合わせる | `VocalEditorState::snap_to_beat` | 音符の本体と右端の左右のドラッグを、拍の線に吸い付かせるかの設定 (f142)。 合わせる線の単位は「合わせる単位」。 起動時は ON で、保存せず、プロジェクトの差し替えでは変えない。 Alt を押している間は逆になる。 画面の文言は「拍に合わせる」で、「詳細」の「音符」の欄とガイドの ①-4 の「半音に合わせる」の下のチェックボックスで切り替える。 ← / → と発音位置の線のドラッグには効かない |
| 吸い付き | `beat_snap::snap`、`SnapEdge`、`BeatSnap`、`TimingDrag::snap_line` | 左右のドラッグで、つかんだ音符の端 (`SnapEdge`) が拍の線から吸い付く距離 (線の間隔が 24 px 以上なら 8 px、8 px 以上 24 px 未満なら間隔の 3 分の 1) 以内に来たときに、端をその線に合わせること。 線の間隔が 8 px 未満なら粗い線にする。 `snap` が返す `BeatSnap` は、合わせる量と線の出力時刻。 吸い付いている線は、黄の 2 px の線で描く |
| スライダーの吸い付き | `slider::snaps`、`slider::SNAP_DISTANCE_PX`、`snapped_percent_at`、`percent_at`、`SliderKind::command` | マウスでスライダーを動かすとき、ポインターの x が基準の値の位置から左右 4 px 以内なら、値を基準の値ちょうどにすること (f207)。 音量は 0.0 dB、パンは中央、揺れ・ふらつきは 100%、補正率・タイミングの強さは 50%。 Alt を押している間は吸い付かない。 拍の線への「吸い付き」(上の行) とは別で、「拍に合わせる」「半音に合わせる」の設定は関係しない |
| 音符を動かす量の計算 | `pitch_move` (`pitch_move.rs`) | 動かせる量の範囲 (`move_range`。 音符ごとの `center.base` ± 1200 セントと押した時点の有効値から求めた共通部分)、ドラッグの量 (`snapped_drag_amount`・`free_amount`)、次の半音の位置 (`next_semitone_amount`)、固定量を範囲に収める (`clamped_step`) を求める、egui の型を持たない純粋な関数 |
| ホイールの修飾キーの状態 | `WheelModifiers` (`None`、`Shift`、`Ctrl`、`Alt`) | マウスホイールの段 (ノッチ) の端数を分ける修飾キーの状態。 `from_flags(ctrl, shift, alt)` は Ctrl、Alt、Shift の順に優先する。 タイムラインとトラック一覧の上では Alt を渡さない (`wheel.rs`) |
| ホイールの段数の共有 | `TimelineState::feed_wheel`、`scroll_time_by_notches`、`zoom_by_wheel` | タイムライン・トラック一覧と「ボーカル編集」の中身の上で、1 つの `WheelAccumulator` を共有して段数を数える。 `scroll_time_by_notches` (Shift の横のスクロール) と `zoom_by_wheel` (Ctrl の拡大・縮小。 `feed_wheel` を通さず、端数を持ち越さない) は、タイムラインと同じ `TimeAxis` を動かす (`timeline.rs`) |
| 横ホイールの段数 | `WheelAccumulator::feed_horizontal`、`InputEvent::HorizontalWheel`、`TimelineState::on_horizontal_wheel` | マウスの横ホイール (egui の水平成分) の段数。 縦の端数 (`WheelModifiers` ごと) とは別の 1 つの端数 `horizontal` で数え、修飾キーを見ない。 後ろの時刻へ動かす向きが正で、1 段 (1 行か 40 px) で Shift+ホイールの 1 段と同じ量 (表示している時間の 10%) 横にスクロールする (f074。 `wheel.rs`、`timeline.rs`、`app/input.rs`) |
| ホイールの拡大・縮小 (無段階) | `TimeAxis::zoom_by_steps_at`、`TimelineState::zoom_by_wheel` | Ctrl+ホイールの横の拡大・縮小。 `WheelAccumulator` を通さず、実数の段数 (手前 (下) が正。 1 段は 1 行か 40 px) を受けて、倍率 `2^(−段数/4)` (1 段で約 1.19 倍、4 段で 2 倍) で拡大率を変える。 端数は持ち越さない。 拡大率は 0.5〜65536 px/秒で止める。 ボタンと「表示」メニューの 2 倍刻み (`zoom_in_at`・`zoom_out_at`・`zoom_in`・`zoom_out`) とは別 (f074。 以前の `zoom_by_notches_at` は廃止) (`time_axis.rs`、`timeline.rs`) |
| 中クリック | `InputEvent::MiddlePress`、`InputEvent::MiddleRelease`、`VoxApp::middle_press`、`VoxApp::primary_held`、`VoxApp::middle_click_applies_at`、`MIDDLE_CLICK_DISTANCE_PX`、`timeline::seek_at_x` | 中ボタンを押してから離すまでの動きが 4 px 未満 (`MIDDLE_CLICK_DISTANCE_PX`) のクリックで、押した位置の x の時刻に再生位置を移す操作 (f074)。 押したとき、左ボタンを押している間 (`primary_held`) でなく、効く場所 (`middle_click_applies_at`。 時間ルーラー、レーンの表示領域、ボーカル編集の音符の領域のうち表示対象の音符の本体の外) なら、位置を `middle_press` に覚える。 再生位置の移動は `seek_at_x` (レーンのクリックと同じ結果。 範囲選択を消す)。 `EditTool` の状態機械は使わない (`app/input.rs`、`timeline.rs`) |
| レーンのクリックの選択 | `LaneTool::clicked`、`TimelineTools::take_clicked_track`、`VoxApp::select_track_from_lane`、`VoxApp::select_track` | レーンを左ボタンで 4 px 未満動かさずにクリックしたとき、押したトラックを選ぶ仕組み (f074)。 `LaneTool::clicked` に押したトラックを入れ、`TimelineTools::take_clicked_track` で取り出し、`select_track_from_lane` が (トラックがドキュメントにあれば) `select_track` を呼ぶ。 `select_track` は、トラック一覧の行のクリックと同じ手順 (`commit_pending_input`、`selection.track = Some(id)`、`refresh_note_selection`) (`timeline.rs`、`app.rs`、`app/input.rs`) |
| カーブの間引き | `thin_curve` | ピッチカーブの 1 区間の点を、1 px の列ごとに、最初・y が最小・y が最大・最後の点だけに減らす関数 (`vocal_editor.rs`) |
| 縦の表示位置の置き直し | `VocalEditorState::prepare`、`request_recenter` | 毎フレームの描く前に、表示の高さを設定して制限をかけ、ドキュメントを差し替えた後 (起動の後を含む) に歌ってみたボーカルが初めて表示されたときと、まだ音符に合わせていない間に表示対象の音符が 1 個以上になったときに (表示対象の切り替えだけでは置き直さない)、音符の有効な中心音高の中央値 (音符がなければ 6000 セント) を、ステータス表示がプロジェクトの名前の行だけのときの音符の領域の高さ (`prepare` の `centering_height`。 `status::StatusOutput::extra_rows_height` から求める) の中央に置き、その高さで制限してから、実際の表示の高さでも制限する (`PitchAxis::center_on`、#347)。 `request_recenter` は、ドキュメントの差し替えの後に呼んで、次の `prepare` で置き直す (`vocal_editor.rs`) |
| 縦の表示位置の合わせ具合 | `PitchFit` | 縦の表示位置をいつ置き直すかを決める状態。 `Replaced` (差し替えて、まだ描いていない)、`AwaitingVocal` (起動か差し替えの後、歌ってみたボーカルがまだ表示されていない。 起動時の値)、`AwaitingNotes` (まだ音符に合わせていない)、`Fitted` (音符に合わせた後。 半透明の音符のクリックを含む) (`vocal_editor.rs`) |
| ボーカルがなくなった | `VocalEditorState::note_no_vocal` | 歌ってみたボーカルが 1 本もなくなったときに呼び、次に音符が表示されたときに改めて合わせる状態にする (`Fitted` を `AwaitingNotes` にする。 その時点では動かさない)。 `VoxApp::clear_stale_selection` が呼ぶ (`vocal_editor.rs`、`app.rs`) |
| ボーカル編集の描画 | `vocal_editor_view::paint`、`VocalEditorView`、`AnalysisView` | 表示対象があるときの、音高の目盛り (左の列)、鍵盤の枠 (音高のドラッグの間だけ。 左の列の音名の直後)、段の背景、無声区間、半透明の音符 (表示対象の音符の下)、音符 (塗り、手で直した線、輪郭、チェックの順)、ピッチカーブ、音符の始まりの縦線 (「発音位置を直す」が効いている間だけ)、再生位置、範囲のドラッグの四角、下端の声の大きさのグラフの欄 (背景、グラフ、上端の線、「音量」の文字、再生位置) の描画。 `VocalEditorView` が描画に渡す値 (左の列と音符の領域の矩形、欄の矩形、縦軸、横軸、再生位置、カーブの表示、半透明の音符として重ねるトラック `overlays`、鍵盤の枠の中心音高 `key_frame`、始まりの縦線を描くか `onset_lines`)、`AnalysisView` が解析結果 (`VocalAnalysis`、`AnalysisFrames` と時刻の変換 `TrackTime`)。 位置は、時間の編集を反映した聞こえる位置 (`vocal_editor_view.rs`) |
| 半透明の音符 | `OverlayTrack`、`VocalEditorView::overlays`、`VoxApp::overlay_tracks`、`vocal_editor_view::paint_overlay_notes`、`OVERLAY_NOTE_RGB`、`OVERLAY_NOTE_FILL_ALPHA`、`OVERLAY_NOTE_OUTLINE_ALPHA` | 表示対象でない歌ってみたボーカルのトラック (解析結果あり、`visible` が真、ソースが登録済み。 ミュート・ソロは見ない) の音符を、表示対象の音符の下に半透明で重ねる表示 (f075)。 色は `#B4BCCC`、塗りの不透明度 56、1 px の輪郭の不透明度 110。 `OverlayTrack` はトラックの識別子・そのトラック自身の `TrackTime`・解析結果を持ち、`overlay_tracks` が `track_list::display_order` の順 (後のトラックが前面) で求める。 編集できず、音符の選択に入らない |
| 半透明の音符のクリック | `NoteSelectEnv::overlays`、`NoteSelectTool::pressed_overlay`、`NoteSelectTool::take_clicked_track`、`VoxApp::overlay_body_rects`、`VoxApp::select_track_from_overlay`、`VocalEditorState::keep_position` | 半透明の音符の本体を左ボタンで 4 px 未満の動きでクリックして離すと、そのトラックを選ぶ操作 (f075)。 当たり判定は表示対象の音符の本体が優先し、半透明の音符どうしは前面が優先する。 `select_track` と同じ手順で選び、`keep_position` で、まだ音符に合わせていなくても縦の表示位置 (縦のスクロール量と拡大率) を置き直さないようにする (以後は合わせた後と同じ)。 4 px 以上のドラッグは空いた場所からのドラッグ (範囲のドラッグの選択) と同じ |
| 鍵盤の枠 | `VocalEditorView::key_frame`、`vocal_editor_view::paint_key_frame`、`KEY_FRAME_STROKE_WIDTH`、`NoteSelectTool::grabbed_note` | 音高のドラッグ (4 px の閾値を超えてから離すまで) の間だけ、左の列に出す、掴んだ音符の今の版の有効な中心音高を中心とする高さ 16 px の枠 (f075)。 左の列の幅いっぱい、線 2 px の `SELECTED_NOTE_STROKE`、`StrokeKind::Inside`、塗りなしで、音名の後に描く。 複数の音符を動かしても掴んだ音符の 1 つだけ。 矢印キー、左右と右端のドラッグ、始まりの線のドラッグ、「カーブを描く」のドラッグ、範囲のドラッグでは出さない |
| 声の大きさのグラフ | `paint_loudness_graph`、`loudness_graph_height`、`Layout::loudness_graph`、`Layout::loudness_graph_keys`、`VocalEditorState::show_loudness`、`LOUDNESS_GRAPH_HEIGHT`、`LOUDNESS_MIN_DB`、`LOUDNESS_MAX_DB`、`LOUDNESS_GRAPH_BACKGROUND` | ボーカル編集の下端の欄 (高さ `LOUDNESS_GRAPH_HEIGHT` = 57 px。 縦の拡大率に依らない) に描く、解析した声の大きさ (`AnalysisFrames::loudness_db`) のグラフ (f069。 f056 の音符ごとの帯を置き換えた)。 欄は、右の領域の部分 (`Layout::loudness_graph`) と左の列の部分 (`Layout::loudness_graph_keys`。 左の列の幅が 0 のときは `None`) からなり、背景 `LOUDNESS_GRAPH_BACKGROUND` (#0E1014)、グラフ、上端の 1 px の線 (右は `ROW_LINE_C`、左は `KEY_LINE_C`)、再生位置の順に描く。 左の列には「音量」と書く。 `Layout::vocal_editor_area` は、欄を除いた音符の領域を指す。 縦は、`LOUDNESS_MIN_DB` (-60 dB) を欄の下端、`LOUDNESS_MAX_DB` (0 dB) を欄の上端の線のすぐ下とし、高さ (最大 56 px) は dB に線形。 -60 dB 以下と -∞・NaN は 0 (描かない)、0 dB 以上は 56 px で止める。 矩形は、x の整数部が同じ 1 px の列ごとに連続するフレームをまとめ、高さは列のフレームの最大、横は列の最初のフレームの左端から最後のフレームの右端まで。 1 フレームが 1 px 以上の幅になる拡大率では、フレームごとの矩形になる。 色は橙 #FF9F45 の alpha 158 (無音の音符の範囲は灰色 #8A8A8A の alpha 158。 列の最大の値を持つフレームの色で、同じ値なら橙)。 橙と灰色の `Mesh` を 1 つずつ作る (矩形のない色は作らない)。 音符の有無に依らず、解析のフレームのある区間をすべて描く。 表示だけで、欄の中の押下・右クリック・S は何も起こさない (ホイールはボーカル編集の中身と同じに扱う)。 「表示」メニューの「ピッチカーブ」の次の「声の大きさ」で出し入れし、状態は `VocalEditorState::show_loudness` (起動時は表示で、保存しない)。 隠すと、欄の分の高さが音符の領域に戻る。 解析のフレームがないときは、グラフだけを描かない |
| 手で直した印 | `paint_manual_line`、`manual_line_points`、`MANUAL_LINE_COLOR`、`MANUAL_LINE_HEIGHT`、`NOTE_OUTLINE_WIDTH`、`SELECTED_NOTE_STROKE_WIDTH` | `Note::has_manual_edit` が真の音符の本体の下端の内側に描く、白の半透明 (alpha 153、不透明度 0.6) の線 (色は `MANUAL_LINE_COLOR`。 f056 の三角形の印を、f069 で線に替え、f070 で本体の上寄りの位置から下端の内側へ移した。 用語の名前は「印」のまま)。 線の下端は、本体の下端からその音符に描く枠線の太さだけ上 (選んでいない音符は `NOTE_OUTLINE_WIDTH` (1 px)、選んだ音符は `SELECTED_NOTE_STROKE_WIDTH` (2 px))、高さは `MANUAL_LINE_HEIGHT` (2 px) で、枠線の下辺にすき間なく接する。 横は本体の左端から右端まで。 下の左右の角は本体の角の丸みに沿って寄せる (`manual_line_points`)。 位置と幅は、領域で切らない本体から求め、描くときに音符の領域で切る。 音符の本体の塗りのあと、輪郭の前に描く (ピッチカーブは線の後)。 表示だけで当たり判定に入れない。 揺れの倍率を 100% に戻すなど、手で直した値がなくなると描かない |
| ホバーの文 | `correction_result::hover_text`、`correction_result::timing_shift_text`、`correction_result::HAND_EDITED_TEXT`、`vocal_editor_view::paint_hover_text`、`vocal_editor_view::hover_text_origin`、`vocal_editor_view::hovered_note` | 音符の本体 (`note_body_rect`) にポインターを重ね、ボタンを押していないときに、ポインターの近くに出す文 (f072)。 1 行目は高さの文。 手で直した音符 (`Note::has_manual_edit`。 白い線が付く音符。 `is_hand_edited` ではない) は、次の行に `手で直した音符` (`HAND_EDITED_TEXT`) を足す (f201)。 タイミングの自動の値で開始が動いた音符 (手で決めた音符は除く) は、次の行に動いた量 `タイミング +35 ms` (整数のミリ秒に四捨五入し、0 なら出さない) を足し (`timing_shift_text`。 f141)、母音の伸縮比が判定の範囲を外れた (`VowelStretch::out_of_range`) 音符は、最後の行に「伸び縮みが大きいため、不自然に聞こえることがあります」(`STRETCH_WARNING_HINT`。 左右と右端のドラッグの間の警告は、句点の付いた `STRETCH_WARNING_TEXT`) を足す (f117)。 最大 4 行。 高さの文は `元の高さ <元の音名> <ずれ>` で、補正の済みが真か、手で決めた高さ (`center.manual`) があるときは `→ <今の音名> <ずれ>` を足す (今の値は `Note::effective_center`)。 音名はシャープの英字とオクターブの番号 (`C4`、`C#4`)、ずれは `→` の前と後ろで同じ決まりで、小数 1 桁の符号付き。 絶対値が 5 セント未満なら書かない。 `Tooltip` の順位の層に待ち時間なしで描き (`App::show_vocal_editor`)、表示対象でないトラックの音符・音符の領域の外・ポップアップの下では出さない |
| チェック (補正に合った印) | `correction_result::shows_check`、`correction_result::checked_notes`、`vocal_editor_view::paint_check`、`theme::DONE_GREEN` | 補正をかけた後のトラックで、手で直した音符でなく、有効な中心音高と目標の高さ (`pitch_target_centers`。 表示対象のトラックの有効なキーと全音符の解析値から、補正と同じ規則で決める) の差が 5 セント以下の音符の本体の左端に描く、緑の開いた折れ線 3 点 (f072。 差を測る相手は f168 で改めた)。 半透明で重ねた音符には付けない。 本体の範囲で切って描く。 表示だけで当たり判定に入れない。 判定 (`shows_check`。 付ける音符の集合は `checked_notes`) と描画 (`paint_check`) は分ける |
| 補正の済み | `correction_result::correction_applied` | 「補正をかけた後のトラック」かの判定 (f072)。 `Document::auto_pitch` が `Some` で、表示対象のトラックに `center.auto` を持つ音符が 1 つ以上あるときに真。 ホバーの文の形とチェックを描くかを決める。 定義は design doc の `### 補正をかけた後の判定` |
| 手で直した音符 (チェックを付けない・補正の保留の印を付ける範囲) | `Note::is_hand_edited` | チェックを付けない音符と、補正の保留の印を付ける範囲を決める判定 (印を付けるのは、手で直した音符のうち、手で直した音高 (`center.manual`) を持たない音符だけ。 `is_hand_edited` は印を見ない)。 `center.manual` が値を持つ、`curve_override` が値を持つ、`modulation_scale` か `drift_scale` の有効値が 1.0 でない、`muted` が真のどれか。 `has_manual_edit` (手で直した線の範囲) と違い、開始位置・長さ、音量、境界の印だけでは偽 (vox-model)。 ホバーの文の `手で直した音符` の行は、この判定ではなく `has_manual_edit` に従う (f201) |
| 補正の保留の印 | `Note::pitch_correction_held` | 補正をかけた時点で手で直していて、手で直した音高 (`center.manual`) を持たない音符に、補正のコマンドだけが付ける印。 印のある間は `center.auto` を有効な中心音高に使わない (解析値のまま)。 印が真なら `center.auto` を持ち、`center.manual` を持たず、`is_hand_edited()` が真。 崩れる編集で同じ編集で外す。 `has_manual_edit` と `is_hand_edited` は印を見ない。 保存形式の版 6 から (vox-model) |
| 補正の保留の印を整える | `Note::settle_correction_hold` | 印が真で不変条件 (`center.auto` を持つ・`center.manual` を持たない・手で直した音符) を満たさなければ印を外す。 音符を書き換える共通の出口が通す。 `replace_notes` は、書き換えたトラックのすべての音符に通す (vox-model) |
| 有効な中心音高 | `Note::effective_center` | 音符の中心音高の有効値。 `center.manual` があればその値、なければ、印があれば `center.base`、印がなければ `center.auto`、それもなければ `center.base`。 レンダラー・キャッシュの鍵・描いたカーブ・画面は、中心音高をすべてこの関数で求める (`Layered::effective` を中心音高に使わない) (vox-model) |
| 左の列 (ボーカル編集) | `Layout::vocal_editor_keys` | 「ボーカル編集」の中身の左の列 (音高の目盛り。 トラック一覧と同じ幅。 高さは音符の領域の高さで、欄の部分は `Layout::loudness_graph_keys`)。 「ミキサー」のときと、トラック一覧を隠して幅が 0 のときは `None` |
| 選択状態 | `SelectionState` | 選んだトラック (`track`)、時間の範囲 (`time`。 `TimeSelection`)、選んだ音符 (`notes`。 `NoteSelection`) を 1 つにまとめた値。 vox-app がドキュメントの外の値として持ち (`VoxApp::selection`。 `crates/vox-app/src/selection.rs`)、Undo/Redo の対象にせず、保存しない。 補正の部分適用 (`selection`) とは別のもの。 以前の `VoxApp::selected_track` と `TimelineState::selection` はここに移した |
| 選んだ音符 | `NoteSelection` | ボーカル編集の表示対象のトラックの識別子 (`target`)、選んだ音符の識別子 (`NoteId`) の集合 (`ids`)、起点の音符 (`anchor`) を持つ値。 表示対象が変わると空になり、ドキュメントの版が変わると表示対象のトラックにない識別子を外す |
| 起点の音符 | `NoteSelection::anchor` | 最後にクリックまたは Ctrl+クリックした音符。 Shift+クリックで選ぶ範囲の始まりになる。 なければ `None`。 Shift+クリック、範囲のドラッグ、Ctrl+A では変えない |
| 拡大率 | `pixels_per_second` | タイムラインの 1 秒あたりのピクセル数 |
| 時間ルーラー | `tick_interval`、`tick_label`、`visible_ticks` | タイムラインの上端の 2 段の欄で、上の段が分・秒の目盛り、下の段が小節番号。 型はなく、目盛りの間隔 (`tick_interval`)・ラベル (`tick_label`)・表示する目盛りの一覧 (`visible_ticks`) を vox-app の `ruler.rs` の関数で求め、`timeline.rs` が描く。 「ショートカット一覧」のマウスの操作では `時間の目盛り` と書く |
| 再生位置 | `playhead` | 再生を始める位置、または再生中の位置 (出力時刻) |
| ページ送り | `PlaybackPaging`（vox-app の `playback_paging.rs`）、`PagingInput`、`TimelineState::paging`、`TimelineState::move_view_by_hand` | 再生中に再生位置が表示の外へ出たら、表示の横の位置を動かすこと（右端から出たら 1 画面分、飛んだ先と再生の始まりは左端）。 停止中と一時停止中、ボタンを押している間は動かさない。 「先読み」の「ページ」（ソースキャッシュの単位）とは別のもの |
| 休む（ページ送り） | `PlaybackPaging` の `resting`、`PlaybackPaging::is_resting` | 手で表示を動かして再生位置が見えなくなり、ページ送りを止めている状態。 再生位置が表示の中に入るか、再生を始め直すか、`再生位置へ戻る` を押すと解ける |
| 再生位置へ戻る | `PlaybackPaging::return_to_playhead`、`TimelineRects::return_button_rect`、`TimelineRects::return_button`、`Layout::return_button`、`VoxApp::show_return_button`、`ReturnButtonGuard`、`VoxApp::return_button_guard` | ページ送りを休んでいる間だけ、レーンの下端の中央に重ねて出すボタン。 押すと、再生位置が左端に来るように表示を動かして、休みを解く。 再生位置は変えない。 押して離した直後の 0.5 秒は、ボタンがあった所で始めた左と中の押しを `ReturnButtonGuard` が受け止めて、レーンに渡さない |
| 範囲選択 | `TimeSelection` | タイムライン上で選んだ時間の範囲。 時間ルーラーのドラッグで作り、両端をドラッグで直せる。 値が変わるのは離したとき (「範囲選択の帯」「範囲選択の端」)。 ループ再生がオンの間は、離すとループ範囲になり、範囲選択は残らない。 補正の部分適用 (`selection`) と、ループ範囲 (`loop_range`) とは別のもの |
| 範囲選択の帯 | `selection_band::paint_selection_band`、`ShownSelection`、`TimelineTools::shown_selection` | 時間ルーラーとタイムラインのレーンに描く、範囲選択の半透明の帯 (f180)。 ドラッグの間は、時間ルーラーの中に両端の縦線も描く。 `shown_selection` は描く範囲で、ドラッグの間は動かした後の範囲 |
| 範囲選択の端 | `RangeEdge`、`selection_edge_at`、`SelectionDrag`、`EDGE_GRAB_PX`、`TimelineTools::holds_edge` | 範囲選択の始め (`Start`) と終わり (`End`)。 時間ルーラーで端の近くを押してドラッグすると動く (f180)。 反対の端を越えると入れ替わり、長さ 0 で離すと範囲選択が消える。 ループ範囲の端が近い所では、ループ範囲の端が先 |
| 波形ピーク | `WaveformPeaks` | 波形を描くための、ブロックごとの最小値と最大値の多段ピラミッド (段 8 以上)。 拡大した描画のために、32 サンプルのブロックの段 (段 5、`ZOOMED_LEVEL`) を別に持つ |

元音源時刻と出力時刻は混同しやすい。値を受け渡すときは、どちらの時刻かが型か名前で分かるようにする。

## 解析

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| F0 推定器 | `F0Estimator` | F0 推定のトレイト。 モノラルの PCM とサンプルレートと `AnalysisProgress` を受け取り、`F0Track` を返す。 推定器を差し替えられるようにするための境界 |
| 2 つの層 | `Estimated<D, M>` | 判定値 (`detected`) と手の値 (`manual`) の組。 どちらもない場合がある。 有効な値は、手の値があればそれ、なければ判定値。 曲のテンポと曲のキーが使う。 音符の値の `Layered<T>` とは別のもの |
| 推定 | `Estimated::is_estimated` | 有効な値が判定したままであること。 判定値があり、手の値がない。 ツールバーとキーの選択では、値の後ろに `推定` を付ける (`114 BPM 推定`、`E major 推定`。 ガイドの ①-1 には付けない)。 キーは、同じキーを選び直すと手の値になり、`推定` が消える。 ガイドの ②-1 のキーの差の行も、自動の値を出しているときに `推定` を小さい文字で出す (`KeyDifferenceStep::Estimated`。 キーの差は `Estimated` 型を使わない) |
| 判定に使ったカラオケ | `Document::analyzed_karaoke` | 判定値を得たときに使ったカラオケ音源のトラックの `TrackId`。 そのトラックを削除しても残る |
| pYIN | `Pyin` | `F0Estimator` を実装する、確率的 YIN と HMM による F0 推定。 推定する音高の範囲は 55 Hz (A1) 以上 1760 Hz (A6) 以下 |
| 解析の進捗の口 | `AnalysisProgress` | 解析の進捗の報告とキャンセルの確認を受けるトレイト。 vox-analysis は vox-core に依存しないため、vox-core が実装する |
| ボーカルの解析 | `analyze_vocal` | モノラルの PCM・サンプルレート・推定器・`AnalysisProgress` を受け取り、`VocalAnalysisOutput` を返す関数。 キャンセルされたら結果を返さない |
| ボーカルの解析の出力 | `VocalAnalysisOutput` | `analyze_vocal` の結果。 解析のフレームの値 (`AnalysisFrames`) と、音符の列 (`AnalyzedNote`) |
| 解析の手法の版 | `METHOD_VERSION` | 解析の結果が変わる変更をするたびに 1 増やす整数 (`u32`)。 `AnalysisFrames` の解析の手法の版に入る。 初版は 1 |
| お手本の解析 | `analyze_reference_vocal`、`analyze_reference_vocal_with` | オリジナルボーカル (分離した歌声など) を音符に分ける vox-analysis の関数。 中央を残す「弱」をかけ、ボーカルの解析と同じ解析をする (音符はまとめない)。 結果は `VocalAnalysisOutput` で、キャンセルされたら結果を返さない。 `_with` は、数値 (`ReferenceSettings`) を指定して内訳 (`ReferenceDetails`。 「弱」をかけたかどうか) も返す測定用。 アプリでは解析のジョブがオリジナルボーカルに使う |
| お手本の解析の手法の版 | `REFERENCE_METHOD_VERSION` | お手本の解析の結果が変わる変更をするたびに 1 増やす整数 (`u32`)。 `AnalysisFrames` の解析の手法の版に入る。 ボーカルの解析の版 (`METHOD_VERSION`) と重ならないように、1,000,001 から数える。 `METHOD_VERSION` を上げる変更がお手本の結果も変えるなら、両方を上げる |
| 中央を残す「弱」 | `focus_center`、`CenterFocus` | ステレオの声から、左右で同じ成分を残してモノラルにする、お手本の解析の前処理。 左右に広がったコーラスが小さくなる。 `focus_center` は vox-analysis の内部の関数で公開しない。 `CenterFocus` は、かけたかどうか (`applied`) と、RMS の下がり方 (`drop_db`) |
| ピッチマークを求める関数 | `estimate_pitch_marks` | モノラルの PCM・サンプルレート・解析のフレームの値 (`AnalysisFrames`)・`AnalysisProgress` を受け取り、ピッチマーク (`SourceFrame` の列) を返す vox-analysis の関数。 有声の区間ごとに、F0 から決まる周期ごとにマークを置く。 最初は波形の正の極大の位置、2 つ目以降は直前の 1 周期の波形と形がいちばん揃う位置 (正規化相関が最大の位置。 隣り合う周期の間でそろった位置で、長い区間では端数ぶんずつ動く) に置く。 キャンセルされたら結果を返さない |
| ピッチマークの求め方の版 | `PITCH_MARK_METHOD_VERSION` | ピッチマークの求め方の結果が変わる変更をするたびに 1 増やす整数 (`u32`)。 `PitchMarks` とファイルに記録する。 初版は 1。 今の版は 2 (2 つ目以降のマークを正規化相関で置く) |
| 音符分割 | `segment_notes` | 有声のフレームを、発音の強さと HMM (ビタビ) で音符に分け、境界の規則 (しゃくりの結合、上から下がって入る音符の結合、フォールの結合、短い音符の吸収) で整める vox-analysis の内部の関数。 公開しない |
| 音程のずれの推定 | `estimate_tuning_offset` | トラックの有声のフレームの F0 から、音程の半音からのずれ (セント。 -50 を超え +50 以下。 向きが定まらなければ 0) を 1 つ推定する vox-analysis の内部の関数。 音符分割の HMM の音高の状態をずらすためだけに使い、結果には入れない。 公開しない。 使わない (0 にする) のは向きが定まらないときだけである。 補正の目標の音を選ぶ「歌全体のずれ」(`## 補正`) とは別のもので、入力 (こちらは有声のフレームの F0、あちらは音符の中心音高)、使いみち、使わない条件が違う |
| 発音の強さ | `onset_strength` | フレームごとの 0.0〜1.0 の値 (SuperFlux・音量の立ち上がり・有声化の変化の重み付きの和)。 音符分割の HMM には、強さが 0.5 以上で前後 6 フレームの中の最大のフレーム (発音位置の候補) だけがその強さで渡り、ほかのフレームは 0.0 になる。 HMM は、同じ音高の音符を区切る手がかりに使う vox-analysis の内部の値で、結果としては返さない。 歌声用で、カラオケの発音の強さ (`OnsetEnvelope`) とは別のもの |
| 発音の強さ (カラオケ) | `OnsetEnvelope`、`onset_envelope` | カラオケの打楽器と伴奏の鳴り始めを、4 ms 間隔の 0 以上の連続した値で持つ曲線と、それを求める vox-analysis の関数。 フレーム i の時刻 (`OnsetEnvelope::time_of`) は、入力の先頭を 0 秒とする i × 4 ms + 8 ms。 テンポと拍の判定が使い、歌い出しの探索 (f127) も使う。 歌声用の発音検出 (`onset_strength`) は、音符分割のためのもので、音符分割に渡すときは発音の候補でないフレームが 0 になるので、流用しない |
| テンポの判定 | `analyze_tempo` | モノラルの PCM (カラオケ)・サンプルレート・`AnalysisProgress` を受け取り、`TempoAnalysis` を返す vox-analysis の関数。 キャンセルされたら結果を返さない |
| テンポの判定の結果 | `TempoAnalysis` | `Detected(TempoSections)` (判定できた) か `Undetectable` (短すぎる、無音、拍の周期が際立たないなどで判定できない。 誤りではない) |
| キーの判定 | `analyze_key` | モノラルの PCM (カラオケ)・サンプルレート・`AnalysisProgress` を受け取り、`KeyAnalysis` を返す vox-analysis の関数。 キャンセルされたら結果を返さない |
| キーの判定の結果 | `KeyAnalysis` | `Detected([KeyCandidate; 3])` (判定できた。 相関の高い順の、違う 3 つのキー) か `Undetectable` (短すぎる、無音、音名の偏りがないで判定できない。 誤りではない) |
| キーの候補 | `KeyCandidate` | 判定したキーの 1 つ。 キー (`key: MusicalKey`) と、型との相関 (`correlation`。 −1 以上 1 以下) の組。 曲のキーの判定値 (`SongKey::detected`) は候補のキー 3 つを可能性の高い順に持ち、キーの一覧の見出し `推定` の下に出る (読み上げの名前は `推定 E major` の形) |
| 曲のキーの一覧で選ばれたもの | `toolbar::SongKeyChoice` (`Set`、`Reset`) | ツールバーのキーの一覧 (`toolbar::key_select`) で選ばれたもの。 `Set` はそのキー (`None` は「キーなし」) にし、`Reset` は `自動判定の値に戻す` (判定値と手の値の両方があるときだけ出る) |
| 歌い出しの位置の探索 | `search_alignment`、`AlignmentSearch` | カラオケの発音の強さの曲線と、ボーカルの音符の始まり・有声の区間の始まりの時刻の列 (カラオケの元音源時刻に直した秒) から、ボーカルを動かすと合う位置を求める vox-analysis の関数と、その結果。 結果は、合う位置があった (`Found`。 最良の位置 `best` とほかの候補 `others`) か、合う位置がない (`NotFound`)。 動かすかどうか (丸める前の大きさが 30 ms 以上) は `is_worth_moving` が決める。 呼ぶのは vox-core の歌い出しの探索のジョブ (`VocalAlignmentJob`) |
| 動かせる範囲 | `ShiftRange` | 歌い出しの位置の探索で、合う位置を探す、ボーカルを動かす量の範囲 (`earliest` と `latest`。 両端を含み、後ろへ動かす向きが正)。 前後 300 ms が `ShiftRange::FULL` |
| 得点と合い具合 | `AlignmentPeak::fit` | 得点は、ずらした位置での、音符の始まりでの曲線の値の平均と、有声の区間の始まりでの平均の和 (曲線は、カラオケの発音の強さの平方根をならして平均 0・標準偏差 1 にしたもの)。 合い具合は、得点を √(1/音符の始まりの数 + 1/有声の区間の始まりの数) で割った値で、4.5 以上なら合う (4.5 は、f128 が製品の処理で測って確定した値)。 `AlignmentPeak` は、得点の山の位置 (`shift`) と合い具合の組 |
| 合う位置がない | `NoAlignment` (`AlignmentSearch::NotFound`) | 歌い出しの位置の探索が合う位置を返さない理由。 `TooFewNotes` (音符の始まりが 20 個未満)、`NoVoicedStart` (有声の区間の始まりがない)、`FlatEnvelope` (曲線に変化がない)、`NoPeak` (範囲の中に山がない)、`LowFit` (最も高い山の合い具合が 4.5 未満。 その山を持つ)。 2 つ以上当てはまるときは、この並びで先のものを返す。 誤りではない |
| 歌い出しの位置の候補 | `AlignmentSearch::Found` の `others` | 最良の位置のほかの候補。 合い具合が 4.5 以上で、最良の位置とも互いとも 60 ms 以上離れた得点の山を、合い具合の高い順に最大 2 つ |
| 探索 (歌い出し) | `VocalAlignmentJob` (`JobKind::AlignVocal`)、`Session::start_vocal_alignment` | ボーカルのトラック 1 本の歌い出しの位置を探し、30 ms 以上ずれていれば開始位置を動かすジョブ。 自動の探索と、ユーザーが始める探索 (①-2 のボタン、「解析」>「歌い出しの位置を解析し直す」) がある |
| 待ち | `Session::vocal_alignment_waiting` | ボーカルの解析と使うカラオケの判定が済むのを待って、自動で探索する状態。 ボーカルの読み込みと、カラオケの読み込みで自動の判定を始めたときに入る |
| 試した結果 | `VocalAlignment`、`Session::vocal_alignment` | 探索で使ったカラオケ、元の位置、合う位置があったか、最良の位置とほかの候補。 版の外に持ち、プロジェクトの `vocal_alignments` に保存する |
| 元の位置 | `VocalAlignment::original`、`VocalPositionKind::Original` | 探索を始める前のボーカルの位置 (カラオケに対する相対の秒) |
| 候補 (①-2) | `VocalPosition`、`Session::vocal_positions` | ①-2 にボタンで並べる、元の位置、最良の位置、ほかの候補の位置。 「歌い出しの位置の候補」(`others`) に、元の位置と最良の位置を加えたもの |
| ①-2 の状態 | `guide::AlignmentStep`、`AlignmentRow`、`AlignmentHead`、`AlignmentAction`、`alignment_step` | ①-2 の歌い出しについて、表示対象と今の版から毎回決める値。 `AlignmentStep` はボタンと候補が操作するトラック (`target`。 表示対象)、探索が動いているか (`searching`。 行の有無によらない)、出す行 (`row`。 `None` は行を出さない) を持つ。 `AlignmentRow` は、候補の前か上に出すもの (`head`。 文か、候補の左の `歌い出し`)、候補 (`positions`)、ボタン (`button`。 `歌い出しを合わせる`・`もう一度試す`)、位置を手で決めているためのホバーを出すか (`kept_by_hand`) を持つ。 行は試した結果と今の位置から決める |
| モジュレーションを求める関数 | `modulation` | 音符のフレームの F0 − 中心音高 − ドリフト (セント) を返す vox-analysis の関数。 ドリフトのないフレームは値なし。 モジュレーションは保存しない (表示とテストだけが使う) |
| フレーズへのまとめ | `group_phrases` | 元音源時刻の順に並べた音符を、前の音符の終わりから次の音符の始まりまでが 100 ms 以上離れた位置で区切って、フレーズの塊の列に組み立てる関数。 vox-model に置く |
| 短時間フーリエ変換 | `Stft` | 窓をずらしながら FFT をかける vox-dsp の部品 |
| ハン窓 | `hann` | ハン窓の窓関数 (vox-dsp) |
| YIN の差分関数 | `YinDifference` | YIN の差分関数 d(τ) を FFT で求める vox-dsp の部品。 pYIN が F0 の候補を作るのに使う |
| 時間伸縮の関数 | `psola_stretch` | 音高と長さを 1 回の PSOLA で同時に変える vox-dsp の関数。 `StretchInput` を受け取り `StretchOutput` を返す。 周期の端数を 1 周期あたり 8 セント以内で吸収する。 `PsolaTimeRenderer` (f113) が使い、再生は時間を変える要素でこのレンダラーを通して使う |
| 時間伸縮の入力 | `StretchInput` | `psola_stretch` の入力。 元の信号 (`signal`)、ピッチマーク (`marks`)、出力のサンプルごとの元の位置 (`source_positions`) と移調の比 (`ratios`)、前の区間から持ち越した位相のずれ (`carry_in`) |
| 時間伸縮の出力 | `StretchOutput` | `psola_stretch` の出力。 伸縮したサンプル (`samples`)、次の区間へ持ち越す位相のずれ (`carry_out`)、各周期の補正の比 (`cycle_ratios`) |
| 持ち越す位相のずれ | `carry_in`・`carry_out` (`StretchInput`・`StretchOutput` の値) | 後ろの元のサンプルを何サンプル後ろへずらすと位相が合うか (符号つき、半周期以内)。 `carry_out` は区間の終わりで配りきれなかった周期の端数で、次の区間の `carry_in` に渡す。 後ろの元の信号を `round(carry_out)` だけ後ろへずらして続けると、継ぎ目の位相が合う |
| 間を削る関数 | `gap_shrink` | 最も静かな所を、頭と尻を残して等パワーのつなぎで重ね、短くする vox-dsp の関数。 出力の両端は元のサンプルのまま |
| 間を延ばす関数 | `gap_extend` | 最も静かな所の頭と尻の間に、素材から切り出した塊を (SplitMix64 で決めた並びで) 並べて延ばす vox-dsp の関数。 つなぎの長さと繰り返す長さは引数で受け、既定値を持たない |
| 時間を変える数値 | `TimeRenderParams` | 時間を変えるレンダリングの出力に効く数値 (vox-render)。 つなぎの長さ (`joint_ms`。 既定 5 ms)、間を延ばすときに繰り返す長さの下限・上限 (`repeat_min_ms`・`repeat_max_ms`。 既定 20・50 ms)。 既定値は `Default` の 1 か所に置き、関数は引数で受ける |
| 時間を変える計画 | `plan_time_segments` | フレーズの列・時間マップ・解析のフレームの値・音源の長さ・サンプルレートから、出力時刻 (開始位置補正を足す前) の `[0, N)` を隙間も重なりもなく覆う `TimePlannedSegment` の列を、出力時刻の順に作る vox-render の関数。 入力は `TimePlanInput`。 時間の編集がないときは `plan_segments` と同じ範囲・同じ中身になる。 再生の計画 (`SegmentPlanner`)、書き出し (`ExportContent::render`)、開発用の `shift_timing` が使う |
| 時間を変える計画の要素 | `TimePlannedSegment` | 出力の位置 (`output`、`OutputSpan`)、対応する元音源時刻の範囲 (`source`)、種類 (`kind`、`TimePlannedKind`) を持つ。 種類は、ずれつきの音源の参照 (`Source`)、今の `psola-1` の経路 (`Render { phrase, target }`。 書き出す範囲は `source`、目標のカーブを求める範囲は `target`)、時間を変えるレンダリング (`TimeRender { phrases, targets }`)、間の縮める・延ばす区分 1 つ (`Gap { region, material }`) |
| 時間を変えるレンダラー | `TimeVoiceRenderer` | 時間マップのとおりに伸縮・移動しながらフレーズの音を作る手法の境界 (vox-render のトレイト)。 `method()` と `render(&TimeRenderInput) -> TimeRenderedSegment`。 出力の長さが元の範囲と違うので、`VoiceRenderer` とは別にする |
| 時間を変える PSOLA のレンダラー | `PsolaTimeRenderer` | `TimeVoiceRenderer` の実装 (vox-render)。 手法の名前と版は `"psola-time-1"`。 音高の変化量が 0 で伸縮もない部分は元のサンプルをずらして写し、音高を変える所と伸縮する所だけを `psola_stretch` で作り直す。 周期の端数は持ち越して、つなぎの長さの、両端で傾きが 0 になる重み (二乗余弦) のクロスフェードで時間マップの位置へ戻す。 つなぎ以下の間で戻すときの長さは、つなぎの長さと「出力での間の長さ − 直前の子音とみなす部分」の小さい方 |
| 時間を変えるレンダリングの入力と結果 | `TimeRenderInput`、`TimeRenderedSegment` | `TimeVoiceRenderer::render` の入力 (音源、フレーズ、フレーズごとの目標の範囲、時間マップ、出力の位置、出力に対応する元音源時刻の範囲 `range`、解析のフレームの値、ピッチマーク、`TimeRenderParams`) と結果 (出力の位置とインターリーブのサンプル) |
| 間のレンダリング | `render_gap`、`GapRenderInput`、`GAP_METHOD` | 時間マップの「縮める」「延ばす」の区分の音を、`gap_shrink`・`gap_extend` で作る vox-render の関数と入力。 手法の名前と版は `GAP_METHOD` = `"gap-1"` |
| 時間を変えるレンダリングのキー | `TimeRenderKey` | `PsolaTimeRenderer` の結果の識別子 (vox-render)。 今の `RenderKey` の内容に、要素の範囲・フレーズごとの目標の範囲・出力の長さ・出力に効く数値と、時間マップのうち要素の出力に効く部分 (区分と音符の位置を範囲の始まりからの相対で表したもの) を加える。 `timing.manual` の有無は入れない |
| 間のレンダリングのキー | `GapKey` | `render_gap` の結果の識別子 (vox-render)。 音源、区分の元の範囲、広げた後の素材の範囲、出力の長さ、出力に効く数値、サンプルレート、手法の名前と版 |

## 補正

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| 補正率 | `amount` | 補正の強さ。内部は 0.0〜1.0、UI では 0〜100% と表示する |
| 拍へのクオンタイズ | `quantize` (`TimingLayers::quantize`) | 発音位置をカラオケのグリッドに寄せる補正。 補正の値 (自動の値) は `timing.quantize` に置き、開始位置は限界に収めた後の位置、長さは希望の長さである (保存形式の版 9 から)。 値は補正の計画が決め、補正のコマンドが書く (f139)。 画面では、ガイドの ①-3、「補正」メニュー、「詳細」の `自動補正` の欄から、お手本なしのピッチ補正と一緒にかける (f141)。 合わせる線は「細かさ」、かける割合は「タイミングの強さ」で選ぶ |
| オリジナル基準の補正 | `original` | ピッチ・タイミングをオリジナルボーカルに寄せる補正 |
| 起点 | `baseline` | オリジナル基準のタイミング補正の出発点。 クオンタイズの自動の値 (`timing.quantize`) があればその位置、なければ解析値 (`base`) の位置。 オリジナル基準の補正はまだない |
| 解析値・自動補正値・手動値 | `base`、`auto`、`manual` | 1つの値が持つ3つの層。有効値は手動 → 自動 → 解析の順に決まる (中心音高の有効値だけは、補正の保留の印を見る `Note::effective_center` で決める)。 `auto` は `Layered<T>` が持つ (保存形式の版 5 から)。 値を持つのは `Note::center` の `auto` だけで、`modulation_scale`・`drift_scale`・`gain_db` の `auto` は常に `None`。 `Note::has_manual_edit` は `auto` を見ない (補正だけの音符は手で直した音符ではない)。 `auto` を書くのは補正 (f061) で、それまでは常に `None` |
| キー | `MusicalKey` | 調。 主音 (`tonic`) と調 (`KeyMode`) の組で、フィールドは非公開。 名前 (`name`) は「主音の名前 + 半角の空白 + `major` か `minor`」(`C major`、`Db major`、`F# minor`)。 24 種の並び (`MusicalKey::ALL`) は、長調を主音の番号の順、続けて短調 (vox-model) |
| 曲のキー | `SongKey` (`Document::song_key`、`Document::key`) | 曲全体のキーの 2 つの層 (`Estimated<[MusicalKey; 3], KeyChoice>`)。 判定値は可能性の高い順の 3 つのキー。 `Document::key` は有効な値 (手の値、なければ判定値の 1 つ目) を返す。 ツールバーで選ぶ。 「曲のキーと同じ」のトラックがこのキーを使う |
| 手で選んだキー | `KeyChoice` (`NoKey`、`Key`) | 曲のキーの手の値と、トラックだけのキーの値。 「キーなし」も値として持つ |
| トラックのキー | `TrackKey` (`SameAsSong`、`Own`)、`Track::key` | 歌ってみたボーカルのトラックごとのキー。 「曲のキーと同じ」(既定) か、手で選んだキー (「キーなし」を含む)。 「詳細」の `キー` で選ぶ (`toolbar::track_key_select`)。 補正・チェック・知らせは、この値から決まる有効なキーを使う |
| 有効なキー (トラックの) | `TrackKey::effective` | トラックで実際に使うキー。 「曲のキーと同じ」なら `Document::key`、ほかは選んだキー。 `None` は「キーなし」。 お手本なしのピッチ補正、チェック、キーの知らせが使う |
| 主音 | `tonic` | キーの主音の番号。 0〜11 で、C を 0 とし半音ごとに 1 増やす。 12 以上は作れない (`MusicalKey::new` が `None`)。 黒鍵の名前は、長調が `Db`・`Eb`・`F#`・`Ab`・`Bb`、短調が `C#`・`Eb`・`F#`・`G#`・`Bb` |
| 調 | `KeyMode` | 長調 (`Major`) か短調 (`Minor`)。 保存形式では `"major"`・`"minor"` |
| キーなし | 有効なキーが `None` | 使うキーがない状態。 曲のキー (`Document::key`) では、未判定と手で選んだ「キーなし」(`KeyChoice::NoKey`) がある。 トラックのキーでも選べる (`Own(KeyChoice::NoKey)`)。 新規のドキュメントは未判定。 ツールバーのキーの選択には `キーなし` と出る (読み上げの名前は `キー`)。 未判定で一覧の `キーなし` を選ぶと、手で選んだ「キーなし」になる |
| 補正の記録 | `AutoPitchRecord` (`TrackCorrection`、`TimingRecord`) | 自動補正を行ったときの記録。 補正したトラックごとの項目 (`tracks: BTreeMap<TrackId, TrackCorrection>`) と、再解析で自動の値 (`center.auto` か `timing.quantize`) を消したか (`reanalyzed: bool`)。 項目は、補正したときの有効なキー (`key`) と、タイミングの記録 (`timing: Option<TimingRecord>`。 合わせたときのテンポの区切りと細かさ。 `自動` は 16 分) を持つ。 `timing` は、補正のコマンドが渡された書き方 (`TimingRecordChange`) で書き、渡されないトラックでは前の値を残す (書き方の規則は `docs/tech-spec.md` の `### タイミングの補正の計画`。 画面の補正は、計画が作ったコマンドで渡す)。 `Document::auto_pitch` が持つ (補正をかけていなければ `None`)。 全体の補正は記録を置き換え (音の高さを補正しない `PitchStrength::Off` の補正の後に、音の高さとタイミングの補正の値がどこにもなければ、記録を「なし」にする)、選んだ音符の補正と再解析は、そのトラックの記録がなければ足し、全体の取り消しは記録ごと消す。 選んだ音符の補正は、かける直前にそのトラックの音符が `center.auto` を 1 つも持たなければ、記録のキーを今の有効なキーに改める。 ガイドの ①-3 の知らせは、キーと `reanalyzed` (f062)、線とずれたかの判定は `timing` (f141) を使う |
| 補正の値を書く範囲 | (判定の関数なし) | お手本なしのピッチ補正が `center.auto` を書く音符。 範囲 (全体、選んだ音符) のすべての音符で、手で直した音符も含む (f080 で、以前の「補正の対象」の判定 `Note::is_pitch_correction_target` をやめた)。 手で直した音符は、補正の保留の印か手で直した音高で、音の高さを保つ |
| 解析し直しで補正の値を残す音符 | `Note::keeps_pitch_correction_on_reanalysis` | 音符の解析し直し (再解析) で `center.auto` を残す音符。 `curve_override` が値を持てば真 (vox-model)。 補正の取り消し (`ClearPitchCorrection`・`ClearPitchCorrectionOfNotes`) は、描いたカーブの音符も含めて消すので使わない |
| 目標の音 | `pitch_target_centers` (単独の音選びは `correction_target`) | お手本なしのピッチ補正が寄せる先の半音 (`100 × m` セント。 いつも標準の音高)。 単独で決める音符では、`center.base` から歌全体のずれを引いた高さに最も近い、キーの音階 (キーなしは 12 音すべて。 短調は自然短音階) の音で、ちょうど中間は高い方。 150 ms 以上の音符は、その高さに最も近い半音がキーになく差が 25 セント以内なら、その半音。 隣に従う音符には目標の音はなく、目標の高さ (次の行) だけがある。 `correction_target(base, key)` は、渡した高さに最も近いキーの音を返す関数で、ホバーの音名にも使う (vox-model) |
| 目標の高さ | `pitch_target_centers` | 補正率 100% でかけたときの中心音高 (`Cents`)。 単独で決める音符では目標の音と同じ。 隣に従う音符 (100 ms 以下で、直前か直後に、間が 50 ms 以下の 100 ms を超える音符があるもの) では `center.base + (相手の目標の高さ − 相手の center.base)` で、相手と同じ量だけ動くので、半音の上にないことがある。 トラックの全音符の `center.base` と `src`、サンプルレート、有効なキーだけから決まる。 補正のコマンドとチェックが使う。 `corrected_center(base, target, amount)` が、補正率で `base` から目標の高さへ近づけた値 (補正した中心音高) を求める (f168、vox-model) |
| 歌全体のずれ | `pitch_target` の中の `song_offset` (公開しない) | 歌が標準の音高から全体としてずれている量の推定 (セント)。 入力はトラックの 150 ms 以上の音符の中心音高と長さ (キーは上下の向きの選択に使う)。 使いみちは、目標の音を選ぶときに差し引くことだけで、寄せる先には足さない。 音符が 40 個未満、4 等分の推定と全体の推定の差が 20 セントを超える、向きが決まらない、のどれかなら使わない (0)。 「音程のずれの推定」(`estimate_tuning_offset`。 `## 解析`) は、有声のフレームの F0 から求め、音符を分けるためだけに使い、向きが定まらないときのほかはいつも使う |
| 補正の強さ | `CorrectionStrength` | ガイドの ①-3 で選ぶ 4 段階 (f062、f211)。 しない (`Off`、音の高さを補正せず前の補正を消す。 補正率 0% とは別)、弱 (`Weak`、0.5)、中 (`Normal`、0.8)、強 (`Strong`、1.0)。 `pitch()` が vox-core に渡す `PitchStrength` にする。 音の高さだけの割合で、項目の名前が同じ「タイミングの強さ」(30%・50%・80%) とは別の型・別の設定。 アプリの UI 状態で、起動時は `中`。 プロジェクトにもアプリの設定にも保存せず、ドキュメントの差し替えでも変えない。 「詳細」の `自動補正` の欄の補正率 (`correction_percent`、0〜100%、起動時 50%) とは別の値。 `補正する` と、「補正」メニューの `ボーカルを自動補正` が使う |
| タイミングの強さ | `TimingStrength`、`VoxApp::timing_strength`、`VoxApp::timing_percent`、`TimingSettings::strength` | タイミングの補正の割合 (f141)。 ガイドの ①-3 では `しない` (`Off`、0.0)・`弱` (`Weak`、0.3)・`中` (`Normal`、0.5)・`強` (`Strong`、0.8) の 4 段階で、起動時は `中`。 「詳細」の `自動補正` の欄では 0〜100% のスライダー (`timing_percent`、起動時 50%) で、①-3 とは別の値。 「補正の強さ」(音の高さ。 `弱` 50%・`中` 80%・`強` 100%) とは、項目の名前と既定が同じでも割合が違い、値を共有しない。 どれも保存せず、ドキュメントの差し替えでも変えない。 `しない` と 0% は、前のタイミングの補正を消す |
| 補正の結果の文 | `CorrectionResult`、`TimingOutcome`、`TimingCounts`、`auto_correction::timing_outcome`、`auto_correction::timing_sentences` | ガイドの ①-3 の `補正する`・`補正を取り消す` と、「補正」メニューの全体の補正・取り消しを押した後に出す結果 (f062、f141、f203)。 `summary` が短い文を返す。 補正 (`Applied { pitch, timing }`。 `pitch: Option<PitchCounts { notes, hand_edited }>` は音の高さを補正したときだけ `Some`) は `音の高さ <notes> 個、タイミング <K> 個を補正しました` (タイミングの数がなければ `音の高さ <notes> 個を補正しました`。 `pitch` がなければ `タイミング <K> 個を補正しました` で、タイミングの数もなければ `summary` は `None`。 f211)、取り消し (`Cleared { cleared, kept }`) は `<cleared> 個の補正を取り消しました`。 手で直したまま残した値は、`kept_hint` が文のホバーにする (高さは `hand_edited` (`pitch` がなければ 0) か `kept`、位置は手で動かした音符の数。 どちらも 0 なら出さない)。 補正の N (`notes`) は音の高さの補正の値を書いた音符の数、M (`hand_edited`) はそのうち補正をかける時点で手で直した音符の数。 取り消しの N (`cleared`) は補正の値 (音高かタイミングの自動の値) を消した音符の数、M (`kept`) は `center.auto` を持っていた音符のうち、印か `center.manual` を持っていた音符の数。 数は、入力中の欄を確定した後、コマンドを適用する前の、最後に commit した版で数える (`pitch_correction_counts`)。 `timing` は `TimingOutcome` (数の `corrected: Option<TimingCounts { moved, hand_placed }>` と、直し方の文の `fixes`)。 `fixes` (テンポがない、推定できない、推定できないトラックの行) は `fixes()` で読み、結果の文の下に出す。 「詳細」の選んだ音符の補正は、同じ値から `timing_sentences` が組み立てた文 (数の行と `fixes`。 強さが 0 なら空) を操作の文の行に出す。 結果は UI 状態 (`VoxApp::correction_result`) で、押すたびに替わり、Undo・Redo (履歴が実際に動いたとき) とドキュメントの差し替えで消える。 「詳細」の選んだ音符への操作とほかの編集では変えない |
| 「補正」メニューの全体の補正 | `CorrectionAction::{ApplyAll, ClearAll}` | 「補正」メニューの `ボーカルを自動補正` (`ApplyAll`) と `補正を取り消す` (`ClearAll`) (f062、f191)。 ガイドの ①-3 の `補正する`・`補正を取り消す` と同じ操作 (`VoxApp::run_correction`)・同じ有効の条件 (`ApplyAll` は `VoxApp::apply_correction_availability`、`ClearAll` は `VoxApp::clear_correction_availability`。 最後に commit した版の補正の数 (`VoxApp::correction_enabled`) に加えて、`ApplyAll` は補正の強さとタイミングの強さがどちらも `しない` のときも無効)・同じ結果の文で、補正の強さとタイミングの強さは ①-3 で選んでいる値、細かさは「詳細」の値。 選べる条件を満たさないときは無効にする。 閉じる処理の最中は実行しない |
| 補正の知らせ | `KEY_CHANGED_NOTICE`、`TIMING_OFF_NOTICE`、`REANALYZED_NOTICE`、`auto_correction::notices`、`TimingOffMemo` | ガイドの ①-3 の結果の文と直し方の文の下に出す 3 つの文 (f062、f141)。 `キーが変わりました。かけ直してください` (補正の記録があり、ドキュメントのトラックのうち、`AutoPitchRecord::tracks` の項目が持つキー (`TrackCorrection::key`) が今の有効なキーと違うものがある。 削除したトラックの記録と、`center.auto` を持つ音符のないトラックは見ない。 f211)、`テンポか開始位置が変わりました。かけ直してください` (タイミングの記録の線が今の線とずれた。 `Session::timing_is_off_the_lines`)、`解析し直しました。かけ直してください` (`AutoPitchRecord::reanalyzed` が真)。 どれも補正の記録がなければ出さず、当てはまるものをすべて、この順に並べる。 状態を持たず、毎フレーム、最後に commit した版の補正の記録から求める。 ただし、線のずれの判定 (`has_timing_off_the_lines`) は線を並べて比べるので、`TimingOffMemo` が版と結果を持ち、版が替わったときだけ判定し直す |
| 補正の数 | `PitchCorrectionCounts`、`pitch_correction_counts` | すべての歌ってみたボーカルのトラックの音符を数えた結果と、それを求める vox-core の関数。 `notes` (補正で `center.auto` を書く音符 = 範囲のすべての音符。 補正の結果の文の N)、`hand_edited` (そのうち `is_hand_edited` が真の音符。 補正の M)、`clearable` (`center.auto` か `timing.quantize` を持つ音符。 取り消しの N)、`clearable_kept` (`center.auto` を持つ音符のうち、印か `center.manual` を持つ音符。 取り消しの M) の 4 つの数を持つ。 補正率 0.0 で書いた `center.auto` も数える |
| タイミングの層 | `TimingLayers` | 音符の開始位置 (開始位置補正を足す前の時刻。 `TrackFrame` の値として持つが補正を含まない。 画面に置くときは、時間マップが解決した後の開始位置と長さに補正を足す) と長さを、解析値 (`base`)、クオンタイズ (`quantize`)、手動値 (`manual`) の層で持つ値。 有効値 (`TimingLayers::effective`) は手動 → クオンタイズ → 解析の順に決まる。 オリジナル基準 (`original`) の型は、その補正を設計するときに加える (手動とクオンタイズの間。 保存形式には `null` の鍵を置く) |
| 部分適用 | `selection` | 選んだ音符・フレーズだけに補正をかけること |

## オリジナルとの比較

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| 組 | `original_group`、`OriginalGroup` (`Song`、`Single`) | 一緒に動くオリジナルのトラックのまとまり。 同じ曲のオリジナル音源、分離の印のあるオリジナルボーカルとオリジナルカラオケ、`オリジナルと一緒に動かす` がオンの別に用意したボーカル (一番上の曲の組に入る)。 曲は原曲の音源のハッシュで表す。 オリジナル音源と、分離の印のあるものを「曲が決まるトラック」と呼ぶ。 保存せず、ドキュメントと音源の登録から毎回求める ([設計](superpowers/specs/2026-12-29-song-alignment-design.md) の `### 契約: 組`) |
| 組の開始位置 | `group_start` | 曲の組の基準になる開始位置 (秒)。 その曲のオリジナル音源のうち一番上のもの、なければ分離の印のあるもののうち一番上のものの開始位置 |
| オリジナルと一緒に動かす | `Track::follows_original`、`Command::SetFollowsOriginal` | 別に用意したボーカルを組と一緒に動かすかの設定。 既定はオン。 UI の文言は `オリジナルと一緒に動かす` |
| 曲の時間の対応 | `SongMap`、`SongMapPoint`、`Document::song_maps` | 原曲の時刻がカラオケの時間のどこに当たるかを表す、(原曲の元音源の秒, 対応した後の秒) の点の列。 曲ごとに高々 1 つで、合わせた相手のカラオケの音源のハッシュを持つ。 テンポが同じ曲では持たない。 音符を対応付ける「歌どうしの対応」とは別である |
| オリジナルの時刻の変換 | `original_to_output`、`output_to_original` | オリジナルのトラックの元音源時刻と出力時刻を、組の開始位置と曲の時間の対応を通して変換する vox-core の関数 |
| 位置と対応を入れる | `Command::AlignOriginals`、`place_originals`、`OriginalsPlacement`、`GroupPlacement`、`PlacementRefusal` | 組の開始位置、曲の時間の対応、別に用意したボーカルの組の中での位置を、1 回の操作で入れる。 手の印は変えない |
| 曲の位置合わせの試した結果 | `SongAlignmentRecord`、`SongAlignmentFound`、`Session::song_alignment`、`Session::set_song_alignment` | 曲の位置合わせを試した相手のカラオケ、反映する直前の相対の位置、合ったかどうかと合った位置。 版の外に曲ごとに 1 つ持ち、プロジェクトの `song_alignments` に保存する。 歌い出しの「試した結果」(`VocalAlignment`) とは別である |
| 曲の位置合わせ | `align_songs` | 原曲のミックスとカラオケの演奏を比べて、時間の対応を求める vox-analysis の関数。 相対の位置は「組の開始位置 − カラオケの開始位置」の秒 (組は、同じ曲のオリジナルのトラックのまとまり。 [設計](superpowers/specs/2026-12-29-song-alignment-design.md) の `### 契約: 組`)。 音符を対応付ける「歌どうしの対応」とは別である ([ADR 0060](adr/0060-song-alignment-method.md)) |
| 曲の位置合わせの結果 | `SongAlignment`、`AlignedSongs` | `Aligned(AlignedSongs)` (合った。 相対の位置 `position`、一部だけか `partial`、テンポの関係 `tempo`) か `NotAligned` (合わない。 誤りではない) |
| 一部だけ | `AlignedSongs::partial` | 合った範囲が、原曲かカラオケの鳴っている時間の 90% に満たないこと。 間奏を省いたカラオケや短い版で起きる |
| テンポの関係 | `SongTempo` | `Same` (1 つのずれで全体が 30 ms 以内に収まる) か `Different(Vec<TimePoint>)` (収まらない。 時間の対応の点の列を持つ) |
| 時間の対応の点 | `TimePoint` | 原曲の元音源の秒 (`source`) と、対応した後の秒 (`mapped`。 カラオケの秒 − 相対の位置) の対 |
| 曲の位置合わせの内訳 | `SongAlignmentDetails`、`CompetitorDetails`、`SongMismatch` | 測定用の値 (理由、音名の回転、速さの比の範囲、合う範囲、合う範囲の度合いの平均 `similarity`、競合の位置と度合いの差、直せた点の数)。 `SongMismatch` は「合わない」の理由 (`TooShort`、`Silent`、`NoCandidate`、`ShortMatch`、`LowSimilarity`、`Ambiguous`、`NoOnset`)。 `LowSimilarity` は、似ている度合いが下限に満たないこと (一部だけが合う続きは平均 0.65、曲の全体が合う続きは平均 × 範囲の秒が 15) |
| 1 拍 (曲の位置合わせ) | `beat_seconds` | 候補を同じ位置とみなすか、別の位置とみなすかを分ける秒。 カラオケの発音の強さから求め (半分の速さのほうが合うときは、テンポの判定と同じ確認で半分の速さにする)、0.4〜1.0 秒に収め、求められなければ 0.5 秒。 拍の線 (`GridBeat`) とは別である |
| 続き | `Chain` | 原曲の窓ごとの、カラオケで合う位置の候補を、窓の順に飛びなくつないだ列。 原曲の時間で長いものから最大 4 本を取り出す |
| 競合 | `Competitor` | 選んだ続きと同じ原曲の区間を、カラオケの 1 拍以上離れた位置に当てる別の続き。 重なる区間の度合いの和が、選んだ続きのほうが 10% 以上高くなければ、その続きは選ばない (残る続きがなければ「合わない」) |
| 頭合わせ | `align_original_vocal` | 別に用意したボーカルが原曲のどこに当たるかを求める vox-analysis の関数。 相互相関の一番高い山がはっきりしなければ、低い帯域と高い帯域の二乗和が同じ位置を指すことを確かめ、区間ごとの包絡のずれの中央値を位置にする。 相対の位置は「ボーカルの開始位置 − 組の開始位置」の秒 (組は、同じ曲のオリジナルのトラックのまとまり。 [設計](superpowers/specs/2026-12-29-song-alignment-design.md) の `### 契約: 組`) |
| 頭合わせの結果 | `VocalPlacement`、`VocalPlacementDetails`、`PlacementMethod`、`VocalMismatch` | `Placed(Seconds)` (合った) か `NotPlaced` (合わない。 誤りではない)。 内訳は、一番高い山と 2 番目の山の位置と高さの比、合った計算 (`PlacementMethod`。 `Waveform` は一番高い山、`Sections` は区間ごとの包絡のずれ)、「合わない」の理由 (`VocalMismatch`)、低い帯域の位置と比、高い帯域の位置、使えた区間の数 |
| お手本 | `reference` (`analyze_reference_vocal`、`VoxApp::reference_target`) | 歌ってみたボーカルと比べる相手にする、オリジナルボーカルの歌声とその音符。 UI の文言は「お手本」 |
| 使うお手本 | `used_reference_vocal` | 後の機能がお手本として読むオリジナルボーカル 1 本。 分離の印がない音源のトラックを先にし、同じ種類ではドキュメントの順で先頭を選ぶ。 ミュート、非表示、参照切れ、解析の有無は見ない。 保存せず、使うたびに求める |
| 歌どうしの対応 | `match_notes`、`NoteToMatch`、`OwnNoteToMatch`、`MatchRule`、`MatchedGroup`、`NoteMatching` | 自分の音符がお手本のどの音符に当たるかを決めることと、その vox-analysis の関数と型。 入力の音符は `NoteToMatch` (始まり、終わり、高さ)。 お手本の列は `Option<NoteToMatch>` で渡し、`None` は使えない音符 (使わない、隠れている)。 手の対応と結果の番号は、`None` も数えた位置である。 自分の音符は `OwnNoteToMatch` で、決め方の `MatchRule` (自動の `Automatic`、手の対応の `Manual`、対応させない `Excluded`) を持つ。 結果の `NoteMatching` は対応の組の列で、組の `MatchedGroup` は、自分の音符の番号の列、お手本の音符の番号の列、手の対応かどうかを持つ。 どの組にも入らない音符が「対応なし」。 アプリからはまだ呼ばない (f239) ([ADR 0068](adr/0068-note-matching.md)) |
| 手の対応 | `NoteMatches`、`NoteMatch`、`Track::note_matches` | ユーザーが手で決めた、自分の音符とお手本の音符の対応。 歌ってみたボーカルのトラックが持つ表で、1 行 (`NoteMatch`) は自分の音符 `note`、お手本のトラック `reference`、相手の音符の列 `partners`。 `partners` が空なら「対応させない」。 同じ (`note`, `reference`) は高々 1 行。 保存形式の版 14 から ([ADR 0071](adr/0071-manual-note-matches.md)) |
| 手の対応を決める、消す | `Command::SetNoteMatches`、`Command::ResetNoteMatches`、`NoteMatchTarget` (`Partners`、`Unmatched`) | 選んだ自分の音符の、使うお手本への手の対応の行を、渡した相手か「対応させない」にする、または消すコマンド |
| 手の対応を決められるかの判定 | `plan_note_matches`、`NoteMatchRefusal` (`Invalid`、`Unchanged`、`Crossed`) | `SetNoteMatches` を適用した版か、できない理由を返す vox-core の関数。 `Crossed` は、選んでいない音符の行と順番が入れ替わること |
| 手の対応の行にある音符 | `matched_notes` | 解析し直すときに、含むフレーズを残す音符。 そのトラックの表の音符と、どれかのトラックの表でそのトラックを指す行の相手。 今は効かない行も数える |
| キーの差の推定 | `estimate_transpose_semitones`、`estimate_transpose_semitones_with_details`、`TransposeNote`、`TransposeEstimate`、`TransposeRival`、`EffectiveRival` | お手本と自分の歌の音符の高さと長さから、移調量 (「自分の歌 − お手本」の半音の数。 −24〜＋24) を推定する vox-analysis の関数。 結果の `TransposeEstimate` は `Estimated` (移調量、自信があるか、迷う相手) か `TooFewNotes` (音符が少なくて推定できない。 誤りではない)。 `TransposeEstimate::Estimated` は、判定値と手の値の 2 つの層の型 `Estimated` とは別のもの。 `_with_details` は、候補のずれと中央値の差 (`TransposeDetails`、`TransposeCandidate`) も返す測定用。 迷う相手 (`rival`) は、自信がなく隣の半音との間で迷うときだけ付く、相手の値と割合 (%) で、vox-analysis では `TransposeRival`、vox-core の有効な値では `EffectiveRival` が持つ。 割合は歌の高さがどちらの値に近いかを表し、当たる確率ではない。 アプリは `Session::effective_transpose` が呼ぶ ([ADR 0066](adr/0066-key-difference-estimation.md)) |
| 移調量の有効な値 | `Session::effective_transpose`、`EffectiveTranspose` (`Manual`、`Estimated`) | 手の値があればそれ、なければ自動の値。 どちらもなければ `None`。 最後に確定した版から求め、使い回す (`TransposeMemo`) |
| キーの差の自動の値 | `EffectiveTranspose::Estimated` (`semitones`、`confident`、`rival`) | お手本と自分の歌の音符から推定した移調量と、自信があるか。 迷う相手があれば、その値と割合 (`EffectiveRival`) も持つ。 保存せず、編集履歴にも入れない ([ADR 0069](adr/0069-key-difference-storage.md))。 「自動の値」(音符の補正の値) とも、「判定値」(テンポとキーの推定値) とも別のもの |
| キーの差の手の値 | `Document::transpose_semitones`、`Document::with_transpose_semitones`、`EffectiveTranspose::Manual` | ガイドの ②-1 の `−` と `＋` で決めた移調量。 決めていなければ `None`。 ドキュメントに持ち、保存する (保存形式の版 12 から)。 「自動の値」(音符の補正の値) とも、「判定値」(テンポとキーの推定値) とも別のもの |
| 同期アンカー | `AlignmentAnchor` | ユーザーが置く「こことここが対応する」という固定点 |
| オニオンスキン | `OnionSkin` | オリジナルのピッチを歌ってみたのピッチに重ねて表示すること |
| ボーカル分離 | `separation` | オリジナル音源からボーカルを取り出す処理 |
| 分離のジョブ | `JobKind::SeparateVocals`、`SeparationJob` (vox-core の `separation_job.rs`) | オリジナル音源 1 つをボーカルとカラオケに分けるジョブの種類と定義。 使う直前のモデルの検証、分離、2 つの結果の配置の順に進める。 同時に動く分離は 1 つで、ステータス表示の行は `ボーカルを分離しています: <トラック名> <進捗>%` |
| 分離の操作と状態 | `Session::start_separation`、`Session::separation_status` (`SeparationStatus`) | 分離を始める操作と、動いている分離の状態 (対象のトラックと音源、進捗、CPU でやり直しているか) |
| 分離の失敗の原因 | `SeparationFailure`、`SessionEvent::SeparationFailed`、`separation_failed_message` | 分離が失敗した原因の型と、トラックの名前つきで知らせるイベントと、原因で「エラー」ウィンドウの文を選ぶ vox-app の関数。 キャンセルでは出ない |
| 分離の結果の反映 | `Command::ApplySeparation`、`apply_separation` | 分離したオリジナルボーカルとオリジナルカラオケを、1 回の操作でトラックにするコマンド。 前の結果があれば、そのトラックの音源だけを替える |
| 分離の反映で変わったボーカル | `separated_vocals`、`SeparatedVocal`、`VocalChange` (vox-core の内部) | 分離の結果の反映の前後の版を比べ、結果のボーカルを使うオリジナルボーカルを、加わった (`Added`)、音源が替わった (`Replaced`)、変わらない (`Unchanged`) に分ける。 お手本の解析を自動で始めるのに使う |
| 前の分離の結果 | `separated_tracks` | 音源の印の分離元が、対象のオリジナル音源の音源と同じトラック。 役割ごとに見る |
| 別に用意したオリジナルボーカル (別に用意したボーカル) | `is_prepared_original_vocal`、`has_prepared_original_vocal` | 分離で作ったものではない (印のない音源の) オリジナルボーカルのトラック。 あると分離を自動では始めない |
| 分離の対象 | `VoxApp::separation_target` | 手で始める分離と ②-1 の相手。 選んでいるトラックがオリジナル音源ならそのトラック、そうでなければトラック一覧で最も上のオリジナル音源 |
| 分離の待ち | `SeparationWait` (vox-app の `app/separation_flow.rs`) | モデルがそろうか GPU を調べ終わるのを待っている分離 |
| 分離に対応する Windows | `supports_separation`、`VoxApp::separation_supported` (vox-app の `separation_support.rs`) | Windows 11 と Windows 10 の 22H2 (メジャー番号が 10 以上で、ビルド番号が 19045 以上)。 版を得られないときは、対応するとみなす |
| 分離した音源の印 | `GeneratedFrom`、`Source::generated` | 分離で作った音源に付く印。分離元の音源のハッシュ (`from`) とモデルの識別子 (`model`) を持つ。音源の登録 (`SourceRegistry`) に付くので、「元に戻す」の対象ではない |
| 分離モデル | `SeparationModel`、`SEPARATION_MODELS` | ボーカル分離に使う学習済みモデル。 一覧の 1 行が 1 つで、識別子 (`id`)、ファイル、版、GPU の専用メモリの下限などを持つ。 UI の題と項目は「ボーカル分離のモデル」 |
| 蒸留版 | `melband-roformer-distilled-1` (設定の値は `distilled`) | 既定の分離モデル。 使える GPU がない PC でも使える |
| 本家版 | `melband-roformer-full-1` (設定の値は `full`) | 使える GPU が要る分離モデル |
| 使える GPU | `SeparationModel::gpu_is_sufficient`、`model_usability` | ソフトウェアで動くものを除いて専用メモリが最も大きい GPU の専用メモリが、そのモデルの下限以上であること。 モデルごとに決まる。 1 GB は 1,000,000,000 バイト |

## 画面

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| 上段 | `upper pane` | 画面の中央の左の上側。 トラック一覧とタイムラインを置く。 ウィンドウの高さを変えても高さを保つ (「上段の元の高さ」) |
| 下段 | `lower pane` | 画面の中央の左の下側。 「ボーカル編集」「ミキサー」のタブを置く。 上段との境界のドラッグで高さを変えられる。 高さは中央の左の列の高さから上段を引いた残りで、ウィンドウの高さを変えると下段が伸び縮みする (下段が 120 px になったら上段が縮む)。 上段の高さの記憶がないときの起動直後は列の高さの 0.6 倍 (`lower_pane::LOWER_PANE_DEFAULT_TENTHS` = 6.0 を掛けて 10 で割る。 f076。 上段が 120 px を下回るときは上段を 120 px にする) |
| 上段の元の高さ | `UpperPaneHeight` (`preferred`) | 上段が本来とる高さ (px)。 画面の上段の高さは、この値と中央の左の列の高さから毎回求める。 列が低くて上段が縮んでいる間も変わらない。 最初の 4:6 と境界のドラッグで決まる。 `UpperPaneHeight::planned` は、この値を決めず・書き換えずに、ある列の高さで出るはずの上段の高さを返す (縦の表示位置の置き直しが使う)。 プロジェクトには保存せず、配置の記憶が覚えて次の起動で与える (f173、#340) |
| パネルの境界の押し | `border_press` (`Borders`、`BorderPressPlugin`、`show`) (vox-app) | 右ペイン・下段・トラック一覧の境界の範囲の左ボタンの押し。 境界の操作だけを始め、下や近くの部品と自前の操作は始めない (f183) |
| 配置の記憶 | `layout_memory` (`PaneSizes`、`SavedLayout`、`load`、`save`、`WindowMemory`、`normal_geometry_or_place`、`file_path`、`warn_if_unreadable`)、`log_bridge::EframeStorageLog` (vox-app) | ウィンドウの位置・大きさ・最大化と、上段の元の高さ、トラック一覧と右ペインの幅を覚え、次の起動で戻すこと。 プロジェクトには保存せず、設定フォルダの `window_layout.ron` に置く。 `WindowMemory` は、最小化していない間のウィンドウの状態の写しを持つ (#340) |
| 行の縮小・展開 | `TimelineState::is_collapsed`・`toggle_collapsed`、`track_list::toggled_track`、`LANE_HEIGHT`・`COLLAPSED_LANE_HEIGHT` | トラック一覧の行と波形のレーンを、高さ 96 px (展開) と 44 px (縮小) で切り替えること (f209)。 行の最上段を押して切り替える。 時間の軸の拡大・縮小 (`ホイールの拡大・縮小` など) とは別のもの。 UI の状態で、保存せず、「元に戻す」の対象にしない |
| 種類の表記 | `track_list::kind_labels` | トラック一覧の行の最上段に出す英字の表記。 `KARAOKE`、`VOCAL nn` (歌ってみたボーカルだけを表示の順に数えた番号)、`ORIGINAL`、`ORIGINAL VOCAL`、`ORIGINAL KARAOKE`。 メニューの日本語の役割名 (`ROLE_LABELS`) とは別 |
| `MUTE`・`SOLO` | `theme::toggle_button` (`widgets.rs`)、`TrackListAction::SetMute`・`SetSolo` | トラック一覧の行の、ミュートとソロを切り替えるボタン。 「詳細」のチェックボックス「ミュート」「ソロ」と同じ値を変える |
| 音量の吹き出し | `volume_text`、`InspectorState::pressed_track_volume`、`VoxApp::track_volume_key`、`TrackVolumeSlider`、`Layout::track_volume_sliders` | トラック一覧の音量スライダーを押している間と、枠のあるこのスライダーで ← / → を押してから 1 秒間 (f212) だけ、今の音量を `-6.0 dB` の形で最前面に出す吹き出し (f209)。 見た目はツールチップと同じで、押す操作は受けない。 「詳細」の音量には出さない |
| 下段のタブ | `LowerTab` | 下段で表示するもの。 ボーカル編集 (`VocalEditor`) とミキサー (`MixerTab`) |
| ボーカル編集 | `VocalEditor` | 下段のタブの 1 つ。 音符とピッチカーブを表示・編集する。 横軸をタイムラインと共有する。 対象は選んだ歌ってみたボーカルのトラック |
| ミキサー (タブ) | `MixerTab` | 下段のタブの 1 つ。 トラックの出力を足し合わせる処理の `Mixer` とは別のもの |
| 右ペイン | `SidePane` | 画面の右の、「ガイド」と「詳細」を切り替える領域 |
| 右ペインの表示 | `SidePaneMode` | 右ペインの表示。 ガイド (`Guide`) と詳細 (`Detail`) |
| ガイド | `Guide` | 4 段階の手順で操作を案内する、右ペインの表示 |
| ガイドの段階 | `GuideStage` | ① 基本補正、② もっと補正、③ MIX、④ 書き出し |
| ガイドの手順 | `GuideStep`、`GuideStepKind` | 段階の中の 1 つの操作 (例: ①-2 歌ってみたボーカルを読み込む)。 描き方は番号でなく種類 (`GuideStep::kind`。 `LoadKaraoke`・`LoadCoverVocal`・`Correct`・`EditByHand`・`Export`・`LoadOriginal`・`Unavailable`) で決める |
| ガイドの ①-2 の状態 | `CoverVocalStep`、`cover_vocal_step` | 手順 2 のボタンの行の下に出す内容を決める状態と、それを表示対象のトラックと解析のジョブの有無から決める関数。 歌ってみたボーカルなし (`NoVocal`)、解析中 (`Analyzing { percent }`。 `percent` はそのジョブの進捗で、ステータス表示の行と同じ 0〜100 の整数。 `Session::analysis_percent` が読み、文は `音符に分けています… <percent>%`)、解析済み (`Analyzed { notes }`。 文は `音符数 <notes>`)、解析前 (`NotAnalyzed`。 `音符に分ける` だけを出す) |
| 音符に分ける | `CoverVocalStep::NotAnalyzed`、`GuideOutput::notes_analysis_requested`、`ReferenceStep::NotAnalyzed`、`GuideOutput::reference_analysis_requested`、`guide::notes_button` | ガイドの ①-2 と ②-1 の未解析のときのボタン (f198、f229)。 ①-2 は「解析」>「音符を解析し直す」と同じ操作 (`Session::start_analysis`) を表示対象に、②-1 は使うお手本に行う。 押せるかどうかと理由は、①-2 が `GuideView::notes_analysis`、②-1 が `OriginalStep` の `analyze` で持ち、`Session::can_start_analysis` が偽のときと閉じる処理の最中は押せない |
| ガイドの ②-1 の状態 | `OriginalStep`、`OriginalStepState`、`original_step` (vox-app の `guide_original_step.rs`) | ②-1 の `読み込む…` の下に出すもの (CPU でやり直し中、分離中、ダウンロード中、分離済み (対象の前の結果のオリジナルボーカルがある)、`ボーカルを分離する`、何もなし)、お手本の行 (次の行)、キーの差の行 (`key_difference`)、済みの印、ホバー、ボタンを押せるか |
| ②-1 のお手本の状態 | `ReferenceStep`、`reference_step` (vox-app の `guide_original_step.rs`) | ②-1 の分離の行の下に出す、使うお手本の状態。 オリジナルボーカルなし (`NoVocal`)、解析中 (`Analyzing { percent }`。 文は `お手本を音符に分けています… <percent>%`)、解析済み (`Analyzed { notes }`。 文は `お手本の音符数 <notes>`)、未解析 (`NotAnalyzed`。 `音符に分ける` を出す)。 音符の数え方は ①-2 と同じ (`guide::note_count`) |
| ②-1 のキーの差の行 | `KeyDifferenceStep`、`key_difference_step`、`KeyDifferencePress`、`show_key_difference`、`semitones_text` (vox-app の `guide_key_difference.rs`)、`GuideOutput::key_difference`、`VoxApp::press_key_difference` | ②-1 のお手本の行の下の、原曲とのキーの差の行。 状態は、出さない (`Hidden`)、手の値 (`Manual`)、自動の値 (`Estimated`)、推定できない (`Unknown`)。 押されたものは `Down` (`−`)、`Up` (`＋`)、`Reset` (`自動に戻す`)。 `semitones_text` は数字の書式 |
| ガイドの ①-1 の状態 | `KaraokeStep`、`karaoke_step` | 手順 1 の読み込みのボタンの下に出す内容を決める状態と、それを最後に commit した版と判定のジョブから決める関数 (f134)。 カラオケなし (`NoKaraoke`)、判定中 (`Analyzing { percent }`)、未判定 (`NotAnalyzed`。 `テンポとキーを判定する` だけを出す)、判定の結果 (`Result { lines }`。 テンポとキーの 1 行か 2 行。 直し方の文を含め、どの行も小さい文字) |
| ガイドの ①-4 | `guide::show` | ① の手順 4 「気になるところを手で直す」の、題の下に並べる内容 (f056)。 説明の文 (小さい文字。 折り返して全文を出し、ホバーで操作の詳しい説明を出す)、チェックボックス「半音に合わせる」(`snap_to_semitone` を読み書きする)、「拍に合わせる」(`snap_to_beat` を読み書きする)、合わせる単位の行 (`snap_unit` を読み書きする。 f179)、「揺れ」のスライダー (`show_scale_slider`) を上から並べる。 `guide::show` が返す `GuideOutput` の `modulation_slider` (「揺れ」のスライダーの当たり判定。 ガイドのスクロールの見えている範囲に切る。 ① を開いていないときは `None`。 開いていれば、全部が隠れていても `Some`) は、`SliderLayout::visible` を通して (全部が隠れていれば `None`) `Layout::modulation_slider` に入れ、「詳細」の「揺れ」と同じ押下の経路 (`press_scale_slider`) を共有する |
| ガイドの ①-1・①-3 | `guide::show`、`GuideView`、`CorrectionView`、`GuideOutput` | ① の手順 1 は、題の下にボタン `読み込む…` を置き、その下に ①-1 の状態 (`KaraokeStep`) の文を出し、未判定ならボタン `テンポとキーを判定する` だけを置く (f062、f130、f134)。 手順 3 は、題の下に、補正の強さ (`補正の強さ`)・タイミングの強さ (`タイミングの強さ`。 f141)・ボタン `補正する` と `補正を取り消す`・結果の文・直し方の文・知らせを置く。 `guide::show` の引数は `GuideView` (`cover`・`karaoke`・`karaoke_analysis`・`notes_analysis`・`alignment_availability`・`export`・`alignment` (①-2 の歌い出しの `AlignmentStep`)・`correction_done`・`load_enabled`・`snap_to_semitone`・`snap_to_beat`・`snap_unit`・`scale`・`correction`・`original` (②-1 の `OriginalStep`)) にまとめ、手順 3 に出す値は `CorrectionView` (`strength`・`timing_strength`・`apply`・`clear` (`Availability`)・`result` (`Option<&CorrectionResult>`)・`notices`)。 `GuideOutput` は、`load_requested` (①-2 の読み込みのボタンが押された)、`notes_analysis_requested` (①-2 の `音符に分ける` が押された。 f198)、`karaoke_load_requested` (①-1 の読み込みのボタンが押された。 役割はカラオケ音源)、`karaoke_analysis_requested` (①-1 の `テンポとキーを判定する` が押された)、`alignment_requested` (①-2 の `歌い出しを合わせる` か `もう一度試す` が押された)、`position_choice` (①-2 の今の位置でない候補が押されたときの開始位置補正)、`modulation_slider`、`correction` (押された補正の操作 `CorrectionRequest::{Apply, Clear}`。 `VoxApp::run_correction` で実行する)、`export_requested`・`open_export_folder` (④-1 の 2 つのボタンが押された)、`original_load_requested` (②-1 の `読み込む…` が押された。 役割はオリジナル音源)、`separation_requested` (②-1 の `ボーカルを分離する` が押された)、`reference_analysis_requested` (②-1 の `音符に分ける` が押された)、`key_difference` (②-1 のキーの差の行で押されたもの。 `VoxApp::press_key_difference` で実行する) を持つ |
| ガイドの ①-1・①-3 の済み | `karaoke_step_done`、`correction_step_done`、`GuideView::karaoke`・`correction_done`、`paint_step_marker` | 手順 1・3 に、番号の代わりに済みの印を出すかを決める 2 つの関数と、`guide::show` に渡すフィールド (f073)。 `karaoke_step_done` は、役割がカラオケ音源のトラックが 1 つ以上あるとき真。 ①-1 の済みの印は、これが真で、①-1 の状態が判定中 (`KaraokeStep::Analyzing`) でないときに出す (f134)。 `correction_step_done` は、補正の記録があり、解析結果を持つ歌ってみたボーカルのどれかに `center.auto` か `timing.quantize` を持つ音符が 1 つ以上あるとき真 (f211)。 どちらも最後に commit した版のドキュメントから求める。 `paint_step_marker` は手順 1〜3 が共有する描画で、済みなら済みの印、でなければ有効の色の番号を描く |
| 主なボタン | `theme::primary_button` (`widgets.rs`) | 橙 (`#FF9F45`) で塗り、文字を `#14161B` にするボタン (f189)。 確認のダイアログの左端のボタン (`保存する`、`一覧から消す`、`消して補正する`、`復旧する`。 元に戻せない `上書きする` は含めない)、ガイドの `補正する` と `MIX 音源を書き出す…`、書き出しの画面の `書き出す…`、「ボーカル分離のモデル」の `ダウンロード` に使う。 無効のときは、橙のまま薄くする |
| 起動の失敗のメッセージ | `messages::startup_failure_message`、`startup::show_startup_message`、`startup::FinishedRun` (vox-app) | 画面が出る前に起動が失敗したときに出す、OS のメッセージの画面 (f200)。 題は `Utattemix`、ボタンは `OK` だけで、文は今回のログのファイルがあればそのパスを含む。 `startup::finish` が、ログを書き終えた後に出す |
| 押せない理由 | `Availability` (vox-app の `availability.rs`)、`theme::hints` (`widgets.rs`) | 部品が押せるかどうかと、押せないときにホバーで出す文 (理由) をまとめた値 (f199)。 理由は 1 つだけで、押せるときは持たない。 `and_quiet` は、理由を出さない条件 (閉じる処理など) を重ねる。 `hints` は、押せるときに説明、押せないときに理由をホバーで出す |
| 揺れとふらつきの説明 | `scale_slider::MODULATION_HINT`、`scale_slider::DRIFT_HINT` | 「詳細」の「揺れ」「ふらつき」の名前のラベルのホバーで出す説明の文 (f076)。 `show_scale_slider` の引数 `hint` が真のときだけ出す (「詳細」は真、ガイドの ①-4 は偽)。 スライダーが無効のときも出す。 文は spec.md の `## ボーカル編集` と同じ |
| 済みの色 | `DONE_GREEN` | ガイドの手順の済みの印 (塗りの丸とチェック) の緑 (`#5FD38D`) |
| 役割の色 | `role color` | トラックの役割ごとに固定した色 |
| 表示対象 (ボーカル編集) | `vocal_editor_target` | ボーカル編集、ガイドの ①-2、「解析」>「音符を解析し直す」と「解析」>「歌い出しの位置を解析し直す」の対象になる 1 つの歌ってみたボーカルのトラックを決める規則。 選んでいるトラックが歌ってみたボーカルならそのトラック、そうでなければトラック一覧の表示順で最も上の歌ってみたボーカル。 なければ表示対象はない |
| テンポと拍子 (の画面) | `TempoWindow` (vox-app の `tempo_window.rs`)、`TempoWindow::open`、`ToolbarCommand::ToggleTempoWindow`、`VoxApp` の `tempo_window` | ツールバーの BPM か拍子を押すか、「解析」の `テンポと拍子…` を選ぶと開くウィンドウ (メニューから選ぶと、開いているときは閉じずに前に出す。 f191)。 再生位置の区切りの BPM・半分と 2 倍・拍子・小節の頭・区切りの追加と削除・判定値への戻しを手で行う (f132)。 開いているかは保存しない |
| キャッシュ設定 | `CacheSettingsWindow` | メニューの「設定」>「キャッシュ設定…」で開くウィンドウ。 キャッシュの使用量 (`計算中…`、`<小数 1 桁> GB`、`測れませんでした`) を表示し、上限 (1〜1000 GB) を入力して変える。 「オーディオ設定」のウィンドウとは別のもの |
| ボーカル分離のモデル | `SeparationModelsWindow` (vox-app の `separation_models_window.rs`) | メニューの「設定」>「ボーカル分離のモデル…」で開くウィンドウ。 分離モデルを選び、ダウンロードし、削除する。 分離を始めるときにモデルがなければ、分離を待つ形で開く |
| 使い方 | `UsageWindow` (vox-app の `usage_window.rs`)、`USAGE`、`UsageBlock` (`usage_text.rs`) | メニューの「ヘルプ」>「使い方」で開くウィンドウと、その全文。 全文は見出し (`Heading`)・段落 (`Paragraph`)・箇条書きの項目 (`Item`) の列 |
| ショートカット一覧 | `ShortcutWindow` (vox-app の `shortcut_window.rs`)、`MOUSE_ROWS` | メニューの「ヘルプ」>「ショートカット一覧」で開くウィンドウ。 キーの一覧はショートカットの表から作り、マウスの操作は固定の行 (`MOUSE_ROWS`) から出す |
| ライセンス表記 | `LicenseWindow` | メニューの「ヘルプ」>「ライセンス表記」で開くウィンドウ。 一覧の文書 (`THIRD-PARTY-NOTICES.txt`) を、そのまま出す |
| バージョン情報 | `VersionWindow` (vox-app の `version_window.rs`) | メニューの「ヘルプ」>「バージョン情報」で開くウィンドウ。 版、ライセンス、GitHub の場所と、人に見てもらうための 2 行 (アプリの版と Windows の版) を出す |
| ヘルプのウィンドウの枠 | `HelpFrame` (vox-app の `help_frame.rs`) | 使い方、ショートカット一覧、バージョン情報が共有する、開閉、枠、スクロールの部品 |
| 書き出しの設定画面 | `ExportWindow`、`ExportChoices`、`RangeChoice`、`BitDepth`、`ExportView` (vox-app の `export_window.rs`) | 「ファイル」>「MIX 音源を書き出す…」か ④-1 のボタンで開く、モーダルでないウィンドウ。 選んだ値 (`ExportChoices`) はアプリを閉じるまで覚え、保存しない |
| ④-1 の状態 | `ExportStep` (vox-app の `guide.rs`) | ガイドの ④-1 に出す値。 書き出しの進捗、終わった書き出しの結果の文 (最後の句点なし)、ボタンを押せるか。 進捗と結果は同時に出さない。 `GuideView::export` で渡し、ボタンが押されたことは `GuideOutput` の `export_requested` (`MIX 音源を書き出す…`) と `open_export_folder` (`フォルダを開く`) で返る |
| 書き出しの UI 状態 | `ExportFlow`、`PendingExport`、`ExportResult` (vox-app の `app/export_flow.rs`) | 設定画面、上書きの確認を出している書き出しと確認を出す順番を待っている書き出し (内容と書き出し先)、終わった書き出しの結果 (書き出し先と下げた量)。 保存しない |
| OS の機能 | `OsFeatures`、`SystemOsFeatures`、`WindowsVersion` (vox-app の `os_features.rs`) | 画面が使う OS の機能の口。 フォルダを開く (`open_folder`)、`https://` のリンクを開く (`open_link`)、文をコピーする (`copy_text`)、Windows の版を得る (`windows_version`)。 テストでは偽の実装に差し替える |

## 再生・書き出し

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| セグメント | `Segment` | 再生とレンダリングの単位。 フレーズを単位とし (時間の編集があるトラックでは、伸び縮みする間も 1 つの要素になる)、出力時刻の `[0, 音源のフレーム数)` を区切った要素 (`PlaybackSegment`) になる。 コード上の `Segment` は vox-render の型で、音源のサンプルをコピーせずに範囲 (`SourceRange`) だけを参照する (音源をそのまま参照する要素の実体)。 レンダリング結果は `RenderedSegment` |
| レンダリング | `render` | 編集内容から音声を作る処理 |
| ボーカルのレンダラー | `VoiceRenderer` | 1 つのフレーズのセグメントをレンダリングする手法の境界 (vox-render のトレイト)。 手法の名前と版 (`method()`。 レンダリング結果のキャッシュキーに入る) と、`PhraseRenderInput` から `RenderedSegment` を作る `render` を持つ。 ワーカープールのスレッドから呼べる (`Send + Sync`)。 実装を差し替えられるようにするための境界。 `PhraseRenderInput::target` は目標のピッチカーブを求める範囲で、のりしろを止めた要素では書き出す範囲 `range` より広い |
| PSOLA のレンダラー | `PsolaRenderer` | `VoiceRenderer` の唯一の実装 (vox-render)。 ピッチマークを基準に、編集値を持つフレーズの有声の区間を PSOLA (vox-dsp の `psola_shift_with_span`) で目標のピッチカーブへ変換し、無声・無音のサンプルと範囲の外は元のサンプルのままにする。 無音化した音符の範囲は 0 にする。 同じ入力からビット単位で同じ結果を返す。 手法の名前と版は `psola-1` ([ADR 0033](adr/0033-psola-behind-voice-renderer.md)) |
| のりしろ | `margin` | レンダリングの範囲を、フレーズの最初の音符の始まりより前と最後の音符の終わりより後ろへ広げた部分。 この部分は、元のサンプルとレンダリング結果を線形にクロスフェードし、範囲の端で元 100% になる。 長さは 20 ms と、隣のフレーズまでの間の半分の小さい方 (隣がなければ 20 ms)。 `plan_segments` が決める |
| 目標のピッチカーブ | `target_pitch_curve` | 解析のフレームごとの、変換後の音高 (セント)。 有声のフレームは「F0 + 変化量」、ほかは値なし。 変化量 (`pitch_shift_curve`) は、中心音高の有効値 + ドリフト × ドリフトの倍率の有効値 + モジュレーション × 揺れの倍率の有効値から F0 を引いた値で、同じ有声の区間で変化量が変わる境界の前後 50 ms 以内 (短い音符では音符の長さの半分以内) は線形につなぐ。 描いたカーブ (f055) を持つ音符では、描いた区間の目標を「中心音高の有効値 + 相対値」に置き換え、区間の端を 30 ms で区間の外の目標へつなぐ (`target_pitch_curve_in`・`pitch_shift_curve_in` と `drawn.rs`。 下の「描いた区間の目標」)。 `target_pitch_curve` と `pitch_shift_curve` は、範囲を `[0, frames.len() * hop)` にして `*_in` を呼ぶ |
| 描いた区間の目標 | `drawn.rs`、`target_pitch_curve_in`、`pitch_shift_curve_in`、`phrase_render_range` (vox-render) | 描いた区間を目標に当てる処理 (f055)。 f047 の式で区間の外の目標を求めた後、描いた区間、続く区間の中心の差、近い 2 つの区間の間の線形のつなぎ、区間の端の 30 ms のつなぎの順に当てる。 `target_pitch_curve_in`・`pitch_shift_curve_in` はレンダリングの範囲 (`SourceRange`) を受け、範囲の端の規則に使う。 `phrase_render_range` は、共有の `render_ranges` を使って 1 つずつ求める関数で、計画 (`PsolaRenderer` は `input.target` を渡す。 のりしろを止めないときは `input.range` と同じ) と表示の両方が同じ範囲の規則を使う |
| レンダリングの範囲の列 | `phrase_render_ranges` | 音を作り直す編集値 (`has_render_edit`) を持つ音符を含み、範囲が空でないすべてのフレーズの (番号, レンダリングの範囲) を元音源時刻の順に返す vox-render の関数 (vox-core が再公開する)。 `plan_segments` が `Render` にするフレーズと範囲の列と同じで、範囲の規則 (`candidate_range` と前のフレーズの終わりを引き継ぐ `cursor`) を `render_ranges` で共有する。 表示 (`curve_cents`) が 1 回の描画で 1 回だけ呼ぶ |
| 範囲の長さの目標のカーブ | `target_pitch_curve_window` | レンダリングの範囲のフレームだけの目標のピッチカーブを `FrameWindow<Option<Cents>>` で返す vox-render の関数 (vox-core が再公開する)。 値は `target_pitch_curve_in` の同じフレームとビット単位で同じで、配列の長さは範囲のフレーム数に比例する。 表示が、見えるフレーズだけをこれで計算する |
| フレームの窓 | `FrameWindow` | 解析のフレーム `first..first + values.len()` の値 (`first` は `values[0]` のフレーム番号、`values` はフレームごとの値)。 `target_pitch_curve_window` の結果の型 |
| セグメントの計画 | `plan_segments` | フレーズの列・音源の長さ (`FrameCount`)・サンプルレートから、音源の全体 `[0, 音源のフレーム数)` を隙間も重なりもなく覆う `PlannedSegment` の列を作る vox-render の関数。 `PlannedSegment::Source` は音源をそのまま参照する範囲、`PlannedSegment::Render` は `has_render_edit` が真の音符を含むフレーズと、そのフレーズ ± のりしろの範囲。 編集値を持つフレーズがないトラックは、音源の全体を参照する 1 つの範囲になる |
| 再生用の要素 | `PlaybackSegment` | `TrackPlayback` の列の 1 つの要素 (vox-engine)。 開始位置補正を足す前の出力時刻の範囲 (`span`: `OutputSpan`) と中身 (`content`) を持つ。 列は出力時刻の `[0, 音源のフレーム数)` を出力時刻の順に隙間も重なりもなく覆い、元音源時刻は飛んだり重なったりしてよい (空の音源の列だけ、長さ 0 の要素を 1 つ持つ)。 「同じ中身」は `same_content` で判定する (`Source` どうしは `出力の始まり − source_start` が等しいとき、`Rendered` どうしは同じレンダリング結果 (`Arc` が同じもの) で出力の始まりも同じとき。 f049 が新旧の比較に使う) |
| 要素の中身 | `SegmentContent` | `PlaybackSegment` の中身 (vox-engine)。 `Source { samples, source_start }` は音源の全体を指し (フレーム番号は元音源時刻)、`source_start` は要素の出力の始まりに当たる元音源時刻。 出力時刻 `t` では `t − 出力の始まり + source_start` のフレームを読み、音源の外は無音。 `Rendered` はレンダリング結果で、`span` の長さだけのサンプルを持ち、「出力時刻 − `span.start`」で読む |
| 音源を参照するセグメントの台帳 | `SourceSegments` | 音源の全体を参照するセグメント (`Segment`) を (音源のハッシュ, 範囲) ごとに 1 つ作って使い回す vox-core の部品。 `RenderCache` とは別で、容量に数えない |
| レンダリングのジョブ | `RenderJobs` | ワーカープールでレンダリングを動かし、結果をチャンネルで UI スレッドに返す vox-core の部品。 `JobKind` には入れず、ステータス表示に行を出さない。 世代 (`epoch`) を持ち、ドキュメントの差し替えの前のジョブの結果は使わない。 panic は `catch_unwind` で捕まえて失敗の結果にする |
| セグメントの列の計画 (再生側) | `SegmentPlanner` | 時間マップ (`resolve_time_map`) と時間を変える計画 (`plan_time_segments`) から、トラックごとの列 (`Arc<[PlaybackSegment]>`) を作る vox-core の部品。 使用中の結果、受けたばかりの結果、`RenderCache`、失敗の集合の順に結果を引き、なければ、ひと続きごとにまとめてジョブを出す。 待ちの要素は、切り替えの単位ごとに、できた順に新しい版の要素へ替え、できるまでその単位の直前の要素を鳴らし続ける ([ADR 0037](adr/0037-render-wait-per-switch-unit.md))。 解析のフレームの値かピッチマークがないときと、レンダリングに失敗したときは、ひと続きを元の位置の音源にする。 `Playback` が持つ |
| 再生の版番号 | `Playback::playback_version` | 再生側がドキュメントの変化 (`document_changed`) を受けるたびに 1 増える単調な番号。 コマンドの適用、トランザクションの更新と `revert_transaction_draft`、`discard_transaction`、Undo/Redo、ドキュメントの差し替えのすべてで振る。 レンダリング待ちの要素の新しさは、これで比べる (`VersionId` や履歴の位置では比べない)。 入力の版番号 (`input_version`) とは別。 `refresh` は増やさない |
| 切り替えの単位 | `switch_units` (`plan_elements.rs`) | 鳴らしている列と、ある版の計画の両方で要素の境になり、出力時刻と元音源時刻の対応も一致する位置で区切った範囲。 ふつうは 1 つのフレーズのセグメント (のりしろを含む) が 1 つの単位で、新旧で要素の範囲や対応がずれるとき (開始位置と長さの変更を含む) は、ずれた要素を含む範囲がまとめて 1 つの単位になる。 単位ごとに、できた順に新しい版の要素へ替える |
| 再生の計画の要素 | `PlanElement`、`PlanKind` (`plan_elements.rs`) | ある版の計画の要素。 再生と書き出し (`ExportContent::render`) が使う。 出力時刻の範囲 (`output`) と元音源時刻の範囲 (`source`) の両方を持つ。 種類は、音源の参照 (`Source`)、元の位置の音源の置き場 (`Fallback`。 失敗か、解析のフレームの値かピッチマークがない)、レンダリング (`Render`。 キーと作り方を持つ) |
| ひと続き | `runs`、`with_fallbacks` (`plan_elements.rs`) | 計画の要素を、対応のずれが 0 の境 (出力時刻 = 前の要素の元音源の終わり = 後ろの要素の元音源の始まり) で区切った 1 つ分。 時間の編集がないトラックでは要素 1 つがひと続き。 レンダリングのジョブはひと続きごとにまとめて出し、結果を出せないとき (`with_fallbacks`) はひと続きの全体を元の位置の音源の 1 要素にする |
| 再生の要素のキーと作り方 | `ElementKey`、`ElementWork`、`Renderers` (`render_work.rs`) | フレーズ、時間を変えるフレーズ、間の 3 種を、同じジョブとキャッシュで扱うための型。 `ElementKey` は `RenderKey`・`TimeRenderKey`・`GapKey` のどれかで、`ElementWork` は要素を作るのに要る値、`Renderers` は 3 種のレンダラー |
| 列の版つきの要素 | `ColumnElement` | `SegmentPlanner` が持つ、鳴らしている列の要素に、その要素を作った計画の版 (`version`) と、置き場の印 (`placeholder`) を加えたもの。 受け持つ元音源時刻の範囲 (`source`) も持つ。 置き換えられる条件は `version < V \|\| (version == V && (placeholder \|\| failed))` (`replaceable_by`。 `failed` は、替える先に失敗で元の位置に戻す要素があること) |
| 置き場 | `placeholder` | 結果を出せない間の、音源を参照する要素の印。 置き場を作った計画の版を持ち、同じ版のジョブの結果には替わるが、古い番号の版のジョブの結果には替わらない。 版 0 の置き場は、直前の列のないときの全体の置き場と、列を持たない直前の列から作った要素だけ |
| 動いているジョブとの重なり | `RenderJobs::overlaps_in_flight` | 同じ音源 (`SourceHash`) の動いているレンダリングのジョブの範囲のどれかが、指定の範囲と重なるか。 端が接するだけは重ならない。 音源が違えば、範囲が同じでも重ならない。 範囲が重なるジョブが動いているひと続きには、ジョブを 1 つも出さない |
| 比較対象 | `CompareTarget` (vox-core) | 「比較して聴く」で選ぶ、補正後と比べる音。 比較なし (`None`)、補正前 (`Uncorrected`)、オリジナル (`Original`。 Phase 4 まで選べない)。 UI の状態で、`Session::compare_target`・`set_compare_target` が読み書きする。 プロジェクトにもアプリの設定にも保存せず、Undo の履歴に入れない |
| 左右で比較 | `split_compare` | 左のチャンネルに比較対象、右に補正後を流す比較のオン・オフ。 オフなら重ねて流す。 比較なしのときも切り替えられ、出力には影響しない。 `Session::split_compare`・`set_split_compare` が読み書きする (`CompareTarget` と同じく UI の状態) |
| 比較の出力の形 | `CompareRoute` (vox-engine) | トラックごとの、比較の音の出し方。 比較なし (`Off`)、補正前を重ねる (`Overlay`)、左に補正前・右に補正後 (`Split`)。 UI の設定 (`CompareTarget`・`split_compare`) とトラックの役割から vox-core が決める。 `Original` は `Off` になる |
| 音の流れ | `StreamLayer` (vox-engine) | トラックが出す音の流れ。 補正後 (`Corrected`。 `TrackPlayback::segments`) と、補正前 (`Uncorrected`。 読み込んだ音源のまま。 `TrackPlayback::uncorrected`)。 流れごとに足し方 (`LayerRoute`) が決まり、リサンプルするトラックでは別のリサンプラーを持つ (`ResamplerBank` は、従来の鍵に流れ (`layer`) を加えて引く)。 補正前の流れは `CompareRoute` が `Off` でないときだけ鳴る (`TrackPlayback::has_layer`) |
| 足し方 | `LayerRoute` (vox-engine。 `mixer.rs`) | ミキサーが、1 つの流れのリサンプルの後の左右の値を、どのチャンネルへ足すかの規則。 トラックの `compare` と流れ (`StreamLayer`) から `LayerRoute::of` が決める。 `Stereo` は左右をそのまま (`Off`・`Overlay` と、`Split` でないすべて)、`Left` は左右の平均を左だけへ (`Split` の補正前)、`Right` は左右の平均を右だけへ (`Split` の補正後)。 `Stereo` は比較の機能の前と同じ足し算 |
| 書き出し | `export` | 音声ファイルとして出力すること。プロジェクトの保存（`save`）と区別する |
| 音が出るトラック | `audible_in` (vox-core の `audible.rs`) | ソロが 1 つでもあればソロでミュートでないトラック、なければミュートでないトラック。 再生の `rebuild` と書き出しで共有する。 書き出しは、先にオリジナルのトラックを除いた列 (`export_tracks`。 `audible.rs`) にこの規則を当て、このトラックだけを混ぜる (再生は、ほかのトラックも係数 0 で持つ) |
| トラックの計画 | `plan_track_elements`、`TrackPlanInput` (vox-core の `track_plan.rs`) | 解析結果を持つ歌ってみたボーカルのトラックの、計画の要素 (`PlanElement`) とキーを作る、状態を持たない関数と、その入力。 再生の `SegmentPlanner` と書き出しで共有し、同じ版の同じ入力からは同じキー・同じ要素になる |
| 書き出しの設定 | `ExportSettings`、`ExportFormat` (`Int16`・`Int24`・`Float32`)、`ExportChannels` (`Mono`・`Stereo`)、`RateChoice` | 書き出すファイルのレート、サンプルの形式、チャンネル。 ディザのオン・オフは整数の形式 (`Int16`・`Int24`) だけが持つ。 範囲は設定に含めず、秒で別に渡す (`None` は曲全体) |
| 書き出しの合わせるレート | `Session::export_match_rate`、`ExportMatchRate`、`ExportRateSource` | 「ボーカル音源に合わせる」のレートと、何に合わせたか。 ドキュメントの順 (読み込んだ順) で最初の歌ってみたボーカルの音源 (`CoverVocal`。 ミュートも見ない)、なければ、オリジナルのトラックを除いて音が出るトラックの、ドキュメントの順 (読み込んだ順) で最初の音源 (`FirstAudible`) |
| 書き出さない理由 | `ExportRefusal`、`Session::export_refusal` | 書き出しを断る理由。 `AlreadyRunning` → `OnlyOriginalTracks`・`NoAudibleTrack` (同じ所で調べる) → `MissingSources` → `TooManyTracks` → `EmptyRange` → `TooLarge` の順に調べ、最初に当たったもの |
| 書き出しの内容 | `PreparedExport`、`Session::prepare_export`。 中の版の写しは `ExportContent` (vox-core の内部) | 最後に確定した版と音源から写し取った、書き出すものと、書き出すファイルの内容、範囲、内容を決めた時点の音源の場所。 決めた後の編集やプロジェクトの差し替えで変わらない |
| 聴こえているオリジナル | `Session::has_audible_original` | すべてのトラックにミュートとソロの規則を当てて鳴る側に残り、参照切れでないオリジナルのトラックがあるか。 あるときは、書き出しの設定画面に `オリジナルは書き出されません` を出す |
| 解析の途中のトラック | `Session::analyzing_export_tracks` | オリジナルのトラックを除いて音が出るトラックのうち、音符の解析・テンポとキーの判定・歌い出しの探索のどれかが動いているもの。 書き出しは断らない |
| 書き出し専用の列 | `ExportAudio` (vox-core の `export_audio.rs`。 内部)、`ExportContent::render` | 書き出しの内容の足りない音を作ってそろえた、音が出るトラックの列。 再生中のスナップショット、比較の設定、待ちの間の置き場を使わない。 作れないときは元の音で代えず、`ExportAudioError` を返す |
| 書き出し用のミックス | `ExportMixer` (vox-engine の `export.rs`)、`ExportMix` (vox-core の内部)、`ExportAudio::mix` | 再生と同じ `Mixer::mix` と `ResamplerBank` をオーディオコールバックの外で動かし、範囲の音を区切り (`ExportBlock`) ごとに作る。 出力は 2 チャンネルの 32 bit float |
| 書き出しのジョブ | `JobKind::Export`、`ExportJob`、`Session::start_export`、`StartExportError` | 書き出し先のファイルがあるかを調べる (`ExistingDest::Ask` だけ) → 書き出し先が使用中の音源かを調べる → 足りない音を作る → 最大を測る (16・24 bit だけ) → 一時ファイルに書く → もう一度使用中かを調べて置き換える、を進めるバックグラウンドのジョブ。 同時に動くのは 1 つだけで、プロジェクトを差し替えても続ける。 始められない理由は、動いている (`AlreadyRunning`) と、書き出し先が使用中の音源と同じ絶対パス (`SourceInUse`)。 ほかの書き方で同じファイルを指す場所と、始めた後の使用中は、ジョブの失敗 (`ExportFailure::SourceInUse`) になる。 ステータス表示の行は `書き出しています: <ファイル名> <進捗>%` |
| 書き出し先のファイルの有無を調べるか | `ExistingDest` (`Ask`・`Overwrite`) | `Session::start_export` に渡す値。 `Ask` は、書き出し先のファイルがあるかをジョブが調べ、あるか、あるかを調べられなければ、書き出さずに上書きの確認が要ると知らせる (アプリが `.wav` を足したとき)。 `Overwrite` は調べない (OS の保存ダイアログが確かめた名前と、上書きの確認で `上書きする` を選んだ後) |
| 書き出しの完了と失敗 | `SessionEvent::ExportCompleted`・`ExportFailed` | 書き出しの結果の出来事。 完了は書き出し先と下げた量 (`attenuation_tenths_db`)、失敗は書き出し先と原因を持つ。 キャンセルではどちらも出ない (置き換えた後のキャンセルは完了になる) |
| 上書きの確認が要る出来事 | `SessionEvent::ExportOverwriteConfirmNeeded`、`Session::take_returned_export` | ジョブが、書き出し先にファイルがあるか、あるかを調べられないので、書き出さずに終わったときの出来事。 書き出し先を持つ。 使わなかった `PreparedExport` は `take_returned_export` で受け取る。 キャンセルでは出ない |
| 書き出しの失敗の原因 | `ExportFailure` | `MissingAnalysis`・`RenderFailed`・`SourceInUse`・`Write`・`Replace`・`Other` の 6 つ。 トラックの名前は内容を決めた時点のもの、位置は曲の頭からの時刻 |
| 使用中の音源のファイルの一覧 | `FilesInUse`、`ReadingGuard`、`FilesInUse::is_same_place`・`check_unused`・`lock_unless_used` (vox-core の `files_in_use.rs`) | 書き出し先に選べない (上書きしない) ファイルの一覧。 登録した音源の場所、読み込み・再リンクに成功した場所、読み込みの途中と読み込みを待つ場所を持ち、内容を決めた時点の場所も合わせて調べる。 読み込みの途中と読み込みを待つ場所の印が `ReadingGuard`。 UI スレッドは絶対パスの比較 (`is_same_place`) だけを行い、ジョブが、音を作る前 (`check_unused`) と置き換える前 (`lock_unless_used`) に場所を正規化して調べる |
| 場所の問い合わせ | `place_query` (vox-core の `place_query.rs`。 内部)、`PlaceQueries`、`QueryKind` | 応答しないことがある場所の操作 (書き出し先のファイルの有無、使用中の確認、一時ファイルの削除) を別のスレッド (`export-place-query`) で行う口。 呼んだ側は、キャンセルか上限の時間で待つのをやめ、スレッドを置き去りにする |
| 読み込み待ちの印 | `SourceFileHold`、`Session::hold_source_file` | ドロップして読み込みを待っているファイルを、書き出し先に選べないようにする印。 生きている間、ファイルは使用中で、捨てると外れる。 `DropQueue` がパスごとに持つ |
| 書き出しの範囲の切り詰め | `Session::clip_export_range` | 範囲を曲の終わりで切った秒を返す。 書き出しのレートのフレームで空なら `None`。 設定画面で範囲を選べるかと、表示する時刻を決める |
| ディザ | `Quantizer` (vox-dsp) の `dither` | 16・24 bit の整数にするとき、丸める前に足す、整数 1 つ分を単位とする ±1 の三角分布の乱数 (TPDF)。 ちょうど表せるサンプルには足さない。 固定の種と、ファイルの中のフレーム番号、チャンネルだけから決まる ([ADR 0048](adr/0048-export-mix-dither-wav.md)) |
| 下げる量 | `Attenuation` (vox-dsp)、`tenths_db` | 書き出す範囲の絶対値の最大が 1.0 より大きいときに、全体にかけて音量を下げる量。 0.1 dB 単位で、最大を 1.0 以下にする最も小さいもの。 1.0 以下なら下げない (`Attenuation::for_peak` が `None`)。 32 bit float の書き出しでは下げない |
| ちょうど表せる | (`Quantizer::quantize` の中の判定) | サンプルの値の 2^(N−1) 倍 (N は書き出しの整数のビット深度) がちょうど整数であること。 そのサンプルにはディザを足さない。 整数の範囲の中なら、読み直すと同じ値になる (+1.0 は範囲に収めるので、整数 1 つ分だけ小さくなる) |
| トランスポート | `Transport` | 再生・一時停止・停止・ループの操作と再生位置の表示 |
| ループ再生 | `looping` (`Transport::is_looping`)、`TransportCommand::SetLoop`、`Session::set_loop`、`Session::loop_requested`、`ToolbarCommand::SetLoop` | ツールバーと「再生」メニューのループ再生のオン・オフ。 オンにすると、選択範囲がループ範囲になる (「選択範囲をループ範囲にする」)。 `loop_requested` は直前の操作で決まったオン・オフで、出力の開き直しの最中も読める。 オフの間はループ範囲が効かず、曲の終わりで止まる。 オンで有効なループ範囲がなければ、曲の終わりで曲の頭へ戻る。 UI の状態で、プロジェクトに保存しない |
| ループ範囲 | `Playback::loop_range` (vox-core。 秒の正本。 `Option<(Seconds, Seconds)>`)、`Session::loop_range`・`set_loop_range`、`TransportState::loop_range`・`TransportCommand::SetLoopRange` (vox-engine。 出力のフレーム番号の [a, b))、`MIN_LOOP_RANGE_SECONDS` (長さの下限 0.1 秒) | 再生で繰り返す時間の範囲。 範囲選択 (`TimeSelection`) とは別の値。 プロジェクト・履歴・アプリの設定に入れず、保存しない。 新規・開く・復旧で消え、「元に戻す」「やり直す」では変わらない。 ループ再生をオンにしたときと、オンの間に範囲を選んだときは、選択範囲がループ範囲になる (「選択範囲をループ範囲にする」)。 画面では帯で見せ、両端をドラッグで直せる (「ループ範囲の帯」「ループ範囲の端」)。 [ADR 0049](adr/0049-loop-range.md) |
| ループ範囲の帯 | `loop_band::paint_loop_band`、`theme::LOOP_RANGE`、`TimelineTools::shown_loop_range` | 時間ルーラーとタイムラインのレーンに描く、ループ範囲の半透明の帯と両端の縦線 (f148)。 ループ再生がオフの間は薄くする。 `shown_loop_range` は描く範囲で、端のドラッグの間は動かした後の範囲 |
| ループ範囲の端 | `LoopEdge` (`RangeEdge` の別名)、`loop_edge_at`、`move_loop_edge`、`LoopEdgeDrag`、`EDGE_GRAB_PX`、`TimelineTools::holds_edge` | ループ範囲の始め (`Start`) と終わり (`End`)。 時間ルーラーで線の近くを押してドラッグすると動く (f148)。 反対の端から 0.1 秒の所、曲の頭、曲の終わりで止まる |
| ループ範囲を消す | `ToolbarCommand::ClearLoopRange`、`Session::set_loop_range` | 「再生」メニューの項目。 ループ範囲をなくす。 ループ再生のオンとオフは変えない |
| 有効なループ範囲 | `Transport::effective_loop_range` (vox-engine。 非公開) | ループ再生がオンで、始めが曲の終わり (`project_end`) より前にあるループ範囲。 終わりは曲の終わりで切って扱う。 `effective_loop_range` は、範囲選択の再生中にも `None` を返す (表の 1 行目が先に決まるので結果は同じ)。 これがないときの再生は今までのループになる。 曲が短くなって有効でなくなっても、範囲の値 (秒) は変わらない |
| 選択範囲をループ範囲にする | `Session::loop_selection`、`Session::can_loop_selection`、`ToolbarCommand::LoopSelection`、`timeline::loop_time_selection` | 選択範囲を曲の終わりで切って (0.1 秒より短くなるときはできない)、ループ範囲にし、ループ再生をオンにする。 再生中なら位置を飛ばさず、選択範囲の再生ならやめて今の位置から続け、再生していなければ再生位置を範囲の始めへ移す。 「再生」メニューの項目のほか、ループ再生をオンにする操作と、オンの間の範囲選択も同じことをする (`loop_time_selection`)。 この 2 つは、できないときも範囲選択を消す |
| 折り返した後の終わりの位置 | `Transport::wrap_limit`、`PrefetchTrigger::wrap_limit` | 折り返し先から再生を続けたときの終わりの位置。 先読みが、折り返した後の範囲を切るのに使う |
| オーディオ設定 | `AudioSettings` | 出力デバイス、サンプルレート、バッファサイズの設定 |
| オーディオ出力 | `AudioOutput` | 出力デバイスを抽象化したトレイト |
| 再生用スナップショット | `PlaybackSnapshot` | エンジンが再生に使う、トラックの一覧。 トラック (`TrackPlayback`) は、セグメントの列 (`Arc<[PlaybackSegment]>`) とミキサーの係数・入力の版番号を持つ |
| 再生中の切り替え | `LiveSwitch` (`Engine::switch`) | 再生中に新しいスナップショットを採用したとき、古いスナップショットも持って、新旧を 10 ms だけ混ぜる状態 (vox-engine。 リサンプルするトラックがあると、入力の窓が終わるまで続く)。 中身か係数が変わるものだけを線形に切り替え、同じ中身のフレームは新しいサンプルをそのまま出す。 切り替えの途中に届いたスナップショットは、今の切り替えが終わってから使う |
| 切り替えの長さ | `crossfade_frames` | 再生中の切り替えの長さ (フレーム数)。 サンプルレート ÷ 100 の切り捨て (10 ms)。 出力のレートと、リサンプルするトラックのレートの入力の窓の長さに使う |
| 切り替えが要るか | `TrackPlayback::needs_crossfade` | 新しいスナップショットのトラックが、古いスナップショットの組のトラックと比べて、係数が違うか、要素の列に中身の違う区間 (片方だけが覆う区間を含む) があるか。 偽のトラックは切り替えを要しない |
| フレームの同じ中身 | `TrackInput::same_content_at` | 出力時刻のフレームを覆う要素が、新旧で同じ中身か (`PlaybackSegment::same_content`)。 両方とも覆わなければ真、片方だけが覆えば偽。 同じなら、切り替えの間も新しいサンプルをそのまま出す |
| ミキサー | `Mixer` | トラックの出力を足し合わせる処理。 UI のタブの `MixerTab` とは別のもの |
| レンダリングキャッシュ | `RenderCache` | レンダリング結果 (`RenderedSegment`) をメモリに置く、容量上限つきの LRU (vox-render)。 上限は 256 MiB (`DEFAULT_RENDER_CACHE_BYTES`)。 容量は結果のサンプルのバイト数の合計で数え、上限を超える間、最も長く使われていない結果から外す。 音源を参照する要素は入れない。 キーの型は総称 (`RenderCache<K>`) で、vox-core は `ElementKey` を使い、3 種の結果を同じキャッシュに入れる。 ディスクのキャッシュはない ([ADR 0034](adr/0034-render-cache-in-memory-lru.md)) |
| レンダリングキャッシュのキー | `RenderKey` | レンダリング結果の識別子 (vox-render)。 音源のハッシュ、レンダリングの範囲、フレーズの各音符の元音源上の範囲とレンダリングに使う値 (中心音高の解析値と有効値、揺れの倍率とドリフトの倍率の有効値、無音化)、解析のフレームの値のハッシュ、ピッチマークのハッシュ、サンプルレート、`VoiceRenderer` の手法 (名前と版) を持つ値の構造体。 目標の範囲を分けたキーは `RenderKey::with_target`。 浮動小数点数は `to_bits()` で持ち、`-0.0` は `0.0` にそろえる。 音量・開始位置と長さ・`manual` の有無は入れない (有効値が同じなら同じキーになる) |
| 再生の開始位置 | `play_start` | 最後に再生を始めた位置 (出力のフレーム番号)。 「停止」で戻る先 |
| 入力の版番号 | `input_version` | トラックの入力が不連続になったことをエンジンに知らせる番号。 リサンプラーを作り直すかの判定に使う |
| リサンプラー | `Resampler` | トラックのサンプルレートを出力のサンプルレートに変換する、再生位置を持つ処理 (vox-engine)。 本体は `StreamResampler` |
| リサンプラーの本体 | `StreamResampler` | rubato を包み、入力のブロックを出力のブロックに変換する部品 (vox-dsp)。 遅延の分の出力を捨てる。 入力の値は ±65536 に収め、有限でない値 (NaN、±∞) は 0 にする |
| 予備のリサンプラー | `spare_resampler` | シークとループの折り返しで入れ替えるために、エンジンがトラックごとに持つ未使用のリサンプラー |
| 先読み | `prefetch` | 再生位置の先のソースキャッシュのページを、ワーカーが先に読んでおくこと |
| 回収スレッド | `reclaim thread` | オーディオコールバックが使い終えたスナップショットとリサンプラーを受け取って解放するスレッド |

## プロジェクト

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| プロジェクト | `Project` | 保存・読み込みの単位（フォルダ形式） |
| ドキュメント | `Document` | プロジェクトの編集状態を表す不変の値 |
| ソース | `Source` | 読み込んだ音源ファイル。読み取り専用 |
| コマンド | `Command` | ドキュメントを変更する操作の単位。Undo/Redo の単位でもある |
| ソースの登録簿 | `SourceRegistry` | セッションが持つ、ソースのハッシュからパス・サンプルレート・チャンネル数・フレーム数への対応。 ドキュメントの版の外にある |
| ソースキャッシュ | `PcmMap` | デコード済み PCM を置くキャッシュファイル (`.pcm`) の集まり。 アプリ全体のキャッシュのフォルダの `pcm\` に置く。 `PcmMap` は 1 つの `.pcm` をメモリマップした値 (vox-io の `cache.rs`) |
| キャッシュの上限 | `cache_limit_gb` (`Session::cache_limit_gb`) | アプリ全体のキャッシュのフォルダの容量の上限。 1〜1000 GB の整数で、既定は 10 GB。 `settings.json` の `cache_limit_gb` に保存する |
| キャッシュの使用量 | `CacheUsage` | キャッシュのフォルダの使用量の状態 (vox-core)。 測っている間の `Measuring`、測り終えた `Measured { bytes }`、求められなかった `Unavailable` の 3 つ。 `Session::cache_usage` が返す |
| キャッシュの掃除 | cache cleanup (`clean_cache`、スレッド `cache-cleanup`) | 使用量が上限を超えたとき、更新時刻の古い `.pcm` から消す処理。 24 時間を過ぎた `.pcm.tmp` も消す。 専用のバックグラウンドのスレッドで行う |
| 自分のロック | `InstanceLock` (vox-io の `instance_lock.rs`。 `Session` が持つ) | 起動したアプリが、キャッシュのフォルダの `instances\` に作る自分だけのロックのファイルと、その OS のファイルロック (排他)。 `Session::new` が最初の掃除の依頼より前に取って持ち続け、正常な終了で `Session::release_instance_lock` が外してファイルを消す。 異常終了では OS がロックを外す。 取れなくても起動と掃除は続く |
| ほかのアプリの判定 | `check_other_instances` (結果は `OtherInstances`) | 掃除が `.pcm` を消す前に、`instances\` の自分以外のロックのファイルにロックを試し、取れないもの (または調べられないもの) があれば、ほかのアプリが動いているとする判定。 動いていれば `.pcm` を消さない。 試しにロックが取れ、更新から 24 時間より長く経ったファイル (異常終了の跡) は消す |
| ロックのファイルのフォルダ | `instances\` (`INSTANCES_DIR`) | キャッシュのフォルダの下の、ロックのファイル (`<プロセス ID>-<起動の時刻のナノ秒>.lock`) を置くフォルダ。 `pcm\` の外にあるので、`.pcm`・`.pcm.tmp` の名前の規則に当たらない |
| 解析結果のファイル | `analysis` | プロジェクトのフォルダの中の、音の生成が依存する解析結果のファイル。 内容のハッシュで参照する変更不可のファイル |
| 中に置く音源 | `Source::generated` が `Some`、`sources\` (`SOURCES_DIR`) | アプリが作った (分離した) 音源。 プロジェクトと自動保存のセッションのフォルダの `sources\` に、内容のハッシュを名前にして置く。 ユーザーが読み込んだ音源は場所だけを覚え、置かない ([ADR 0059](adr/0059-project-sources-folder.md)) |
| 読む場所 | `Source::path` (`SourceRegistry`) | 音源のサンプルを用意するファイルの場所。 中に置く音源は、保存と自動保存で写した後に `sources\` のファイルへ替わる |
| 音源の掃除 | source cleanup (`SourceCleanup`、`run_cleanup`、`CleanupThread`、スレッド `source-cleanup`) | 保存と自動保存の成功の後に、`sources\` の使わなくなったファイルを消す処理。 「キャッシュの掃除」(`.pcm` を消す) とは別 |
| 掃除から守る印 | `SourceHolds`、`SourceHold` | 音源 (ハッシュ) と分離の一時ファイル (場所) を、掃除で消さないようにする印。 捨てると外れる |
| 分離の結果の受け口 | `GeneratedIntake`、`PlacedSource`、`AcceptedSource`、`Session::generated_intake`・`accept_placed` | 分離で作った WAV をセッションの `sources\` に置き、中に置く音源として登録する vox-core の内部の口 |
| 分離の一時ファイル | `SeparationFile`、`separation_file_name` | 分離の入力と出力の一時ファイル (`separation-<番号>.wav`)。 セッションの `sources\` に置き、登録している間は掃除しない |
| 解析のフレームの値を引く・加える | `Session::analysis_frames`、`Session::insert_analysis_frames` | セッションが持つ、解析のフレームの値 (`AnalysisFrames`) をハッシュから引く・加える操作。 引くのは `Option<Arc<AnalysisFrames>>` を返し、加えるのは `encode_analysis_frames` のバイト列の `analysis_hash` を返す (同じハッシュがあれば加えない)。 ソースの登録簿と同じく、ドキュメントの版の外にあり、Undo/Redo で変わらない |
| 解析のフレームの値の保持の場所 | `AnalysisStore` | セッションが持つ、ハッシュから `Arc<AnalysisFrames>` への対応 (vox-core の内部の型)。 手放すのはドキュメントを差し替える `install` (新規プロジェクト、開く、復旧) だけで、版を作るときと Undo/Redo では手放さない。 保存と自動保存には、編集履歴のどれかの版が参照するものだけを `Arc` の複製で渡す |
| 解析結果のファイルのバイト列の作成・読み取り・ハッシュ | `encode_analysis_frames`、`decode_analysis_frames`、`analysis_hash` | `AnalysisFrames` を `analysis\` のファイルのバイト列にする・バイト列から読む・バイト列のハッシュを求める vox-io の関数 |
| ピッチマークを引く・加える | `Session::pitch_marks`、`Session::insert_pitch_marks` | セッションが持つ、ピッチマークを (音源のハッシュ、解析のフレームの値のハッシュ) の組から引く・加える操作。 引くのは `Option<(Arc<PitchMarks>, PitchMarksHash)>` (`PitchMarks` とそのファイルのハッシュ) を返し、加えるのは `PitchMarksHash` を返す (同じ組があれば加えず、あるもののハッシュを返す)。 ドキュメントの版の外にあり、Undo/Redo で変わらない。 加えても版は増えず、「未保存の変更あり」にならない |
| ピッチマークの保持の場所 | `PitchMarkStore` | セッションが持つ、(音源のハッシュ、解析のフレームの値のハッシュ) の組から `PitchMarks` とそのファイルのハッシュへの対応 (vox-core の内部の型)。 手放すのはドキュメントを差し替える `install` だけで、版を作るときと Undo/Redo では手放さない。 保存と自動保存には、編集履歴のどれかの版が参照するものだけを `PitchMarksHash` の昇順で `Arc` の複製として渡す |
| ピッチマークのファイルのバイト列の作成・読み取り・ハッシュ・名前 | `encode_pitch_marks`、`decode_pitch_marks`、`pitch_marks_hash`、`pitch_marks_file_name` | `PitchMarks` を `analysis\` のファイル (マジック `VOXPMRK1`) のバイト列にする・バイト列から読む (壊れたファイルは `None`。 名前との一致は見ない)・バイト列のハッシュを求める・ハッシュから `<64 桁の小文字の 16 進>.bin` の名前を作る vox-io の関数 |
| ピッチマークだけを求めるジョブ | `JobKind::PitchMarks`、`PitchMarkJob` | ピッチマークのない (音源、解析のフレームの値) の組のピッチマークだけを、画面に出さずに求めるジョブの種類と定義。 定義は `PitchMarkJob`、本体のスレッド名の接頭辞は `pitch-mark-job`、ログの種類の名前は `pitch_marks`。 プロジェクトを開く・復旧・再リンクの後に自動で始まる。 `Session::jobs()` は返さず (ステータス表示に行がない)、失敗はログの警告だけで `SessionEvent` を出さない。 失敗した組は `pitch_marks_failed` に入れ、開き直すか再リンクするまで求め直さない |
| 保存先の同じ名前の解析結果のファイルの確かめ | `check_existing_analysis_file` | 保存と自動保存で、保存先の `analysis\` に同じ名前のものがあるとき、名前と中身が一致するか (`Matching`)・一致しないか (`Mismatched`)・読めないか (`Unreadable`) を決める vox-io の関数 (ない場合は `Absent`)。 解析結果のファイルとピッチマークのファイルで共用し、全バイトの blake3 を、名前のハッシュ (`&[u8; 32]` の期待値) と比べる。 一致すれば書かず、一致しなければ置き換え、読めなければ書かない |
| 解析結果のファイルの名前・フォルダ | `analysis_file_name`、`ANALYSIS_DIR` | ハッシュから `<64 桁の小文字の 16 進>.bin` の名前を作る vox-io の関数と、プロジェクトのフォルダの中の解析結果のファイルのフォルダの名前 (`analysis`) |
| 自動保存で解析結果のファイルを書く | `SessionDir::write_with_analysis` | 自動保存のセッションのフォルダの `analysis\` に解析結果のファイルを書いてから `history.bin`・`session.json`・`project.json` を書き、どの版も参照しないファイルを消す vox-io の操作。 `AutosaveSnapshot::analysis` (vox-core の内部) がワーカーに渡す解析結果を持つ |
| 解析のジョブ | `JobKind::Analyze` | 1 つの歌ってみたボーカルかオリジナルボーカルのトラックを解析するジョブの種類。 役割で計算を選ぶ (歌ってみたボーカルは `analyze_vocal` とピッチマーク、オリジナルボーカルは `analyze_reference_vocal`)。 定義は `AnalyzeJob`、本体のスレッド名の接頭辞は `analysis-job`、ログの種類の名前は `analyze`。 1 トラックにつき 1 つで、結果は 1 つの履歴として積む。 相手のトラックは `TrackId`、音源の内容のハッシュ (`SourceHash`)、役割の 3 つ (`AnalysisSubject`) が同じものに限る。 編集履歴のどの版にも相手のないジョブは、歌ってみたボーカルかオリジナルボーカルを加えて解析を新しく始めるときにキャンセルする |
| 解析の開始・動作中・開始できるか | `Session::start_analysis`、`Session::analysis_running`、`Session::can_start_analysis` | セッションの、トラックの解析のジョブを始める・動いているか (キャンセルを要求したジョブは数えない)・始める条件を満たすかを返す操作。 ジョブは、最後に commit した版のトラックと `TrackId`・`SourceHash`・役割が同じで、その役割が解析結果を持てるときだけ、そのトラックのものとみなす。 「解析」>「音符を解析し直す」と「お手本の音符を解析し直す」と自動の解析が `start_analysis` を使う |
| 解析結果を入れるコマンド | `Command::ApplyAnalysis` | 解析のジョブの結果 (解析のフレームの値のハッシュと音符) をトラックに入れるコマンド。 手で直した値を持つ音符か、手の対応の行にある音符 (`matched_notes`) を含むフレーズは残して合わせ、残すフレーズの描いたカーブを持たない音符の `center.auto` と、すべての音符の `timing.quantize` を消す (`merge_analysis`。 消したら補正の記録の `reanalyzed` を真にする。 ADR 0039)。 設定の変更ではない (`setting_target()` は `None`) |
| 音符の中心音高を設定するコマンド | `Command::SetNoteCenters` | `{ track, centers: Vec<(NoteId, Cents)> }`。 音符ごとに `center.manual` を値にする。 値は `center.base` から上下 1200 セントに寄せる。 有限でない値・ない音符・ないトラックを含むとき、歌ってみたボーカルでないか解析結果のないトラックのとき、すべての音符で値が変わらないときは何も変えない。 `setting_target()` が対象のトラックを返し、トランザクションで受ける (ドラッグ) |
| 音符の中心音高を元に戻すコマンド | `Command::ResetNoteCenters` | `{ track, notes: Vec<NoteId> }`。 音符の `center.manual` を `None` にする。 手動値のない音符は飛ばす。 `setting_target()` は `None` で、トランザクションで受けない (右クリックメニューの「音高を元に戻す」) |
| 分割・結合・発音位置のコマンドの自動の値 | `quantizes`、`settled` | `quantizes` は触った音符の `timing.quantize` に書く値。 内側の `None` は「自動の値なし」と決めたことで、項目がないこと (決めていない) と区別する。 `settled` は触らない音符のうち、置かれた位置とずれた自動の値を持つものの書き直し |
| 音符を分割するコマンド | `Command::SplitNote` | `{ track, note, at: SourceFrame, timings: Option<[OutputSpan; 2]>, quantizes: Option<[Option<OutputSpan>; 2]>, settled: Vec<(NoteId, Option<OutputSpan>)> }`。 音符を元音源時刻 `at` で 2 つに分ける。 前の音符は元の識別子、後ろの音符は `next_note_id` の識別子を持つ。 2 つとも元の音符の値を引き継ぎ、`boundaries_edited` が真になる。 `timings` は 2 つの `timing.manual` に書く値 (前、後ろの順)。 `src.start` < `at` < `src.end` でないとき、長さ 0 の値があるとき、値を渡さずに `timing.manual` を持つ音符を分けようとしたとき、ない音符・トラック、`quantizes` を渡さずに `timing.quantize` を持つ音符を分けようとしたとき、`settled` に不正な値があるとき、歌ってみたボーカルでないか解析結果のないトラックのときは何も変えない。 `setting_target()` は `None` で、トランザクションで受けない。 組み直しは `note_edit::split_note` |
| 音符を結合するコマンド | `Command::MergeNotes` | `{ track, notes: Vec<NoteId>, timings: Vec<(NoteId, OutputSpan)>, quantizes: Vec<(NoteId, Option<OutputSpan>)>, settled: Vec<(NoteId, Option<OutputSpan>)> }`。 `notes` の中の、接して並ぶ (前の `src.end` = 次の `src.start`) 音符の列を、1 つずつ 1 つの音符にまとめる。 先頭の音符の識別子と値を持ち、`confidence` は `src` の長さの重みの平均、`tags` は和集合、`boundaries_edited` は真になる。 `timings` は (列の先頭の識別子、まとめた音符の `timing.manual` に書く値) で、値を渡した列は丸ごとまとめ、値を渡さない列は `timing.manual` を持つ音符で切る。 `quantizes` は (まとめる範囲の先頭の識別子、まとめた音符の `timing.quantize` に書く値) で、自動の値を持つ音符を含む範囲の値がなければ、どの列もまとめない。 まとめる列がないとき、知らない識別子を含むとき、長さ 0 の値・同じ識別子の値の重複・列の先頭でない識別子の値があるとき、ない音符・トラックのとき、`settled` に不正な値があるとき、歌ってみたボーカルでないか解析結果のないトラックのときは何も変えない。 2 つのフレーズにまたがる列は、1 つのフレーズになる。 `setting_target()` は `None` で、トランザクションで受けない。 組み直しは `note_edit::merge_notes` |
| 音符の始まりを動かすコマンド | `Command::MoveNoteOnset` | `{ track, note, at: SourceFrame, timings: Vec<(NoteId, OutputSpan)>, quantizes: Vec<(NoteId, Option<OutputSpan>)>, settled: Vec<(NoteId, Option<OutputSpan>)> }`。 音符の始まりと、つながった前の音符の終わりを元音源時刻 `at` に動かす (f123)。 触る音符は `timing.base` を作り直して `boundaries_edited` を真にし、`src` から外れた描いたカーブを切る。 `timings` は触る音符の `timing.manual` に、`quantizes` は `timing.quantize` に書く値で、自動の値を持つ触る音符の値がなければ何も変えない。 `settled` は触らない音符の直す自動の値。 `settled` に不正な値があるときは何も変えない。 音高などのほかの値とフレーズの分け方は変えない。 `setting_target()` は対象のトラックで、トランザクションで受ける。 組み直しは `note_edit::move_note_start` |
| 音符を無音化するコマンド | `Command::SetNotesMuted` | `{ track, notes: Vec<NoteId>, muted: bool }`。 `notes` の音符の `muted` を `muted` にする。 無音にする (`muted` = 真) も、無音を解除する (`muted` = 偽) も、このコマンドで行う。 どの音符も変わらないとき、知らない識別子を含むとき、ない音符・トラックのとき、歌ってみたボーカルでないか解析結果のないトラックのときは何も変えない。 `setting_target()` は `None` で、トランザクションで受けない。 組み直しは `note_edit::set_notes_muted` |
| 音符の揺れ・ふらつきの倍率を設定するコマンド | `Command::SetNoteScale` | `{ track, kind: NoteScaleKind, notes: Vec<NoteId>, scale: f64 }`。 `notes` のすべての音符で、`kind` の倍率の `manual` を `scale` にする。 `scale` は 0.0 以上 2.0 (`NOTE_SCALE_MAX`) 以下に寄せ、`-0.0` は `0.0` にする。 1.0 のときは `manual` を `None` にする。 有限でない値・ない音符・ないトラックを含むとき、歌ってみたボーカルでないか解析結果のないトラックのとき、すべての音符で値が変わらないときは何も変えない。 `setting_target()` が対象のトラックを返し、トランザクションで受ける (スライダーのドラッグ) |
| 音符の開始位置と長さを書くコマンド | `Command::SetNoteTimings` | `{ track, timings: Vec<(NoteId, OutputSpan)> }`。 挙げた音符の `timing.manual` を渡した値にする (同じ音符が複数あれば後ろの値)。 限界の判定はしない。 長さ 0 の値・ない音符・ないトラックを含むとき、歌ってみたボーカルでないか解析結果のないトラックのとき、どの音符も変わらないときは何も変えない。 `setting_target()` が対象のトラックを返し、トランザクションで受ける (左右と右端のドラッグ)。 ← / → はトランザクションを使わず、1 回の押下ごとに適用する |
| 音符のタイミングを元に戻すコマンド | `Command::ResetNoteTimings` | `{ track, notes: Vec<NoteId> }`。 音符の `timing.manual` を消し、ほかの値は変えない。 どの音符も手の値を持たないとき、ない音符・ないトラックを含むとき、歌ってみたボーカルでないか解析結果のないトラックのときは何も変えない。 `setting_target()` は `None` で、トランザクションで受けない。 音符のメニューの「タイミングを元に戻す」が使う |
| 音符を解析値に戻すコマンド | `Command::ResetNotesToAnalysis` | `{ track, notes: Vec<NoteId>, quantizes: Vec<(NoteId, Option<OutputSpan>)> }`。 音高 (`center` の `manual` と `auto`)、補正の保留の印、揺れ・ふらつきの倍率、描いたカーブ、無音、`timing.manual`、`timing.quantize` を消し、解析した値に戻す。 `quantizes` は、ほかの音符に書く収め直した自動の値 (`None` は消す) で、`Session::plan_reset_to_analysis` が求める。 元音源の範囲、境界の印、音量、補正の記録は変えない。 どの音符も変わらないとき、ない音符・ないトラックを含むとき、歌ってみたボーカルでないか解析結果のないトラックのときは何も変えない。 `setting_target()` は `None` で、トランザクションで受けない。 「編集」メニューの「音符を解析値に戻す」が使う |
| キーを変えるコマンド | `Command::SetKey` | `{ key: Option<MusicalKey> }`。 曲のキーの手の値を `key` にした版を作る (`None` は「キーなし」)。 判定値は残す。 手の値と同じなら何もしない (有効な値と同じでも、手の値がなければ手の値を書く)。 音符・補正の記録・トラックの `Arc` は変えない。 トランザクションでは受けない。 ツールバーのキーの選択が実行する (入力中の欄は先に確定する) |
| BPM を変えるコマンド | `Command::SetTempoBpm` | `{ at: Seconds, bpm: f64, keep_beats: bool }`。 出力時刻 `at` を含む区切りの BPM を変え、テンポの手の値に書く。 `keep_beats` が偽なら BPM の入力 (20〜400 に収め、値が変われば判定のままの印を消す。 テンポがなければ区切りを 1 つ作る)、真なら半分・2 倍 (印を残し、テンポがないときと範囲の外では何もしない)。 トランザクションでは受けない |
| 小節の頭を置くコマンド | `Command::SetBarStart` | `{ at: Seconds }`。 `at` を含む区切りの小節の頭を `at` にする。 判定のままの印がある区切りでは 8 分音符の位置に吸い付く (使うカラオケが未判定の間は吸い付かない)。 トランザクションでは受けない |
| テンポの区切りを足すコマンド | `Command::AddTempoSection` | `{ at: Seconds }`。 `at` から始まる区切りを、`at` を含む区切りと同じ BPM と印で足す。 吸い付きは `SetBarStart` と同じ。 その時刻で区切りが始まっていれば何もしない。 トランザクションでは受けない |
| テンポの区切りを消すコマンド | `Command::RemoveTempoSection` | `{ at: Seconds }`。 `at` を含む区切りを消し、前の区切りを延ばす。 最初の区切りは消せない。 トランザクションでは受けない |
| テンポを判定値に戻すコマンド | `Command::ResetTempo` | テンポの手の値を消す。 拍子は変えない。 判定値か手の値がなければ何もしない。 トランザクションでは受けない |
| 拍子を変えるコマンド | `Command::SetTimeSignature` | `{ time_signature: TimeSignature }`。 曲全体の拍子を変える。 区切りは変えない。 トランザクションでは受けない |
| キーを判定値に戻すコマンド | `Command::ResetKey` | 曲のキーの手の値を消す。 判定値か手の値がなければ何もしない。 トランザクションでは受けない。 ツールバーのキーの一覧の `自動判定の値に戻す` が実行する (入力中の欄は先に確定する) |
| 判定の反映のコマンド | `Command::ApplyKaraokeAnalysis` | `{ track, source, tempo: Option<TempoSections>, key: Option<[MusicalKey; 3]> }`。 使うカラオケの判定の結果を、テンポとキーの判定値に 1 つの版で反映し、判定に使ったカラオケを `track` にする。 判定できなかったほうは、同じカラオケなら残し、カラオケが替わるなら消す。 手の値は変えない (替わるときは、手の値の区切りの判定のままの印を消す)。 使うカラオケでないか音源が違うとき、何も変わらないとき、両方とも判定できず消す判定値もないときは何もしない。 トランザクションでは受けない |
| キーの差を決めるコマンド | `Command::SetTransposeSemitones` | `{ semitones: i32 }`。 移調量の手の値を `semitones` にする。 手の値と同じときと、−24〜24 の外は何もしない。 自動の値と同じ数でも、手の値がなければ手の値を書く。 トランザクションでは受けない。 ガイドの ②-1 の `−` と `＋` が実行する (入力中の欄は先に確定する) |
| キーの差を自動に戻すコマンド | `Command::ResetTransposeSemitones` | 移調量の手の値を消す。 手の値がなければ何もしない。 トランザクションでは受けない。 ガイドの ②-1 の `自動に戻す` が実行する (入力中の欄は先に確定する) |
| トラックのキーを変えるコマンド | `Command::SetTrackKey` | `{ track, key: TrackKey }`。 歌ってみたボーカルのトラックのキーを変える。 ほかの役割のトラックでは何もしない。 トランザクションでは受けない。 「詳細」の `キー` の選択が実行する |
| 全体の補正のコマンド | `Command::ApplyPitchCorrection` | `{ pitch: PitchStrength, timings: Vec<(TrackId, TimingCorrection)> }`。 解析結果を持つすべての歌ってみたボーカルのトラックの、すべての音符の `center.auto` を、目標の高さ (`pitch_target_centers`。 トラックごとに、全音符とそのトラックの有効なキーから求める) と `pitch` の補正率で `corrected_center` が求めた値にする (補正率 0.0 でも `base` と同じ値を書く。 音源が登録簿にないトラックの音高は変えない)。 `timings` のタイミングの自動の値と記録も、同じ 1 回の書き換えで書く (渡さないトラックと音符は変えない。 長さ 0 の値、ない音符、対象でないトラック、重複があれば何も変えない)。 補正の保留の印は、手で直した音符で `center.manual` がなく印がなく `center.auto` がない音符に付け (印のある音符は付けたまま)、手で直した音符でない音符と `center.manual` を持つ音符には付けない。 前の補正の後に手を入れた音符 (手で直した音符で、`center.manual` も印もなく、`center.auto` がある) は、書き換える直前の有効な中心音高を `center.manual` に固定してから新しい値を書く。 補正の記録を、対象のトラックのそれぞれに今の有効なキーを持たせ、`reanalyzed` を偽にしたものに置き換える。 補正率は 0.0〜1.0 に寄せ、有限でなければ何もしない。 `pitch` が `PitchStrength::Off` なら、値を書かずにすべての音符の `center.auto` と印を消し (`center.manual` は書かない)、書いた後に `center.auto` と `timing.quantize` がどこにもなければ記録を「なし」にする。 トランザクションでは受けない |
| 全体の補正を消すコマンド | `Command::ClearPitchCorrection` | すべての歌ってみたボーカルのトラックの、すべての音符 (描いたカーブを持つ音符を含む) の `center.auto` と `timing.quantize` を `None` にして補正の保留の印を外し、補正の記録を `None` にする。 `center.manual` と `timing.manual` は残す。 トランザクションでは受けない |
| 選んだ音符の補正のコマンド | `Command::ApplyPitchCorrectionToNotes` | `{ track, notes: BTreeSet<NoteId>, amount: f64, timing: Option<TimingCorrection> }`。 `notes` のすべての音符の `center.auto` を、`track` の全音符と有効なキーから求めた目標の高さと `amount` で求めた値にする (選んでいない音符は、隣として参照するが変えない)。 補正の保留の印と `center.manual` の決め方は `ApplyPitchCorrection` と同じ。 補正の記録に `track` がなければ今の有効なキーで足す (記録が `None` なら `reanalyzed` を偽で作る)。 あるトラックのキーは、かける直前の `track` の音符に `center.auto` を持つものがあれば変えず、なければ今の有効なキーに改める。 `timing` は、自動の値 (`notes` にない音符のものも書ける) とタイミングの記録で、`None` ならどちらも変えない。 `notes` が空、ドキュメントにないトラック・音符を含む、トラックが歌ってみたボーカルでないか解析結果がない、音源が登録簿にない、`amount` が有限でないときは何もしない。 トランザクションでは受けない |
| 選んだ音符の補正を消すコマンド | `Command::ClearPitchCorrectionOfNotes` | `{ track, notes: BTreeSet<NoteId>, quantizes: Vec<(NoteId, Option<OutputSpan>)> }`。 `notes` のすべての音符 (描いたカーブを持つ音符を含む) の `center.auto` を `None` にして補正の保留の印を外す。 `center.manual` は残す。 タイミングの自動の値は `quantizes` の音符だけを書き換える (`notes` にない音符も書く)。 補正の記録は変えない。 `notes` が空、ドキュメントにないトラック・音符を含む、トラックが歌ってみたボーカルでないか解析結果がないときは何もしない。 トランザクションでは受けない |
| 音符のカーブを描くコマンド | `Command::DrawNoteCurve` | `{ track, note, points: Vec<(SourceFrame, Cents)> }`。 点は音高の絶対値 (セント) で、`center.base` ± 1200 セントに寄せ、有効な中心音高を引いた相対値にして持つ。 `points` に有限でない値が 1 つでもあれば (`src` の外の点も含めて調べる) 何も変えない。 次に音符の `src` の外の点を捨てて元音源時刻の順に並べ (同じ時刻は後の点)、2 点未満のときも、結果が元と変わらないときも何も変えない。 新しい区間を置き、押した音符自身の今の描いたカーブと、接する隣の音符の描いたカーブから、新しい区間の外 30 ms までの点を取り除く。 `setting_target()` が対象のトラックを返し、トランザクションで受ける (ドラッグ)。 組み直しは `note_edit::draw_note_curve` |
| 音符の描いたカーブを消すコマンド | `Command::ClearNoteCurves` | `{ track, notes: Vec<NoteId> }`。 `notes` の音符の `curve_override` を `None` にする。 どの音符も描いたカーブを持たないとき、知らない識別子・ないトラックを含むとき、歌ってみたボーカルでないか解析結果のないトラックのときは何も変えない。 `setting_target()` は `None` で、トランザクションで受けない (右クリックメニューの「描いたカーブを消す」) |
| 倍率の種類 | `NoteScaleKind` | `SetNoteScale` が変える倍率を選ぶ vox-core の列挙型。 `Modulation` は揺れ (`modulation_scale`)、`Drift` はふらつき (`drift_scale`) |
| 音符の組み直し | `note_edit` (`note_edit.rs`) | vox-core の、`SplitNote`・`MergeNotes`・`MoveNoteOnset`・`SetNotesMuted`・`DrawNoteCurve` が音符とフレーズを組み直す純粋な関数 (`split_note`・`merge_notes`・`move_note_start`・`set_notes_muted`・`draw_note_curve`) を置くモジュール。 変わらないフレーズは `Arc` を共有する |
| 分割 | `SplitNote`、`ShortcutAction::SplitNoteAtPointer`、`NoteMenuAction::SplitHere` | 1 つの音符を、元音源時刻の 1 点で 2 つにすること。 S (ポインターの位置) か、音符のメニューの「ここで分割」 (開いた位置) で行う。 位置は最も近い解析のフレームの境 (ホップの整数倍。 ちょうど中間は後ろ) に丸める (`round_to_hop`。 `split_point.rs`)。 適用するコマンドは分割の計画が返し、音符の端の聞こえる位置を保てない位置では分割できない。 分割しても音は変わらない (開始位置や長さを変えた音符と、伸び縮みしたりずれたりしている音符は、中の伸び縮みが変わることがある) |
| 分割の位置の丸め | `round_to_hop` (`split_point.rs`) | `SourceFrame` を、ホップの整数倍のうち最も近いものに丸める vox-app の関数。 ちょうど中間のときは後ろ (大きいほう) へ丸める |
| 結合 | `MergeNotes`、`ShortcutAction::MergeSelectedNotes`、`NoteMenuAction::Merge` | 接して並ぶ (間が 0 フレームの) 音符の列を 1 つの音符にまとめること。 J、音符のメニューの「結合」、「編集」メニューの「音符を結合」で行う。 適用するコマンドは結合の計画が返し、まとめられる列がないとき、結合すると後ろの手で決めた音符が値の位置から遠ざかるとき (その音符を選んでいるかどうかによらない)、曲の終わりとの間が 0 フレームで、まとめた音符自身を書く位置に置けないときなど、計画がコマンドを返さないときは、3 つとも無効。 後ろの 2 つのときは、理由の文を出す (結合できない理由の文) |
| 無音化 | `muted`、`SetNotesMuted`、`ShortcutAction::MuteSelectedNotes`、`NoteMenuAction::Mute` | 音符を無音にすること (音符を消さず、`muted` を真にする)。 Delete、音符のメニューの「無音にする」、「編集」メニューの「音符を無音化」で行う。 無音にするのは音符の範囲 (有声のフレーム) だけで、直前の子音は残す |
| 無音の解除 | `SetNotesMuted` (`muted` = 偽)、`NoteMenuAction::Unmute` | 無音にした音符を、元に戻すこと。 音符のメニューの「無音を解除」で行う |
| 後ろのつながった音符も選ぶ | `NoteMenuAction::SelectConnected`、`NoteSelection::connected_after`・`extend_connected` | 選んだ音符のそれぞれから、間が 1 フレーム以上ある所の手前まで、後ろにくっついている音符を選択に加える音符のメニューの項目 (f122)。 フレーズの境をまたぎ、起点は変えない。 加える音符がなければ無効。 ドキュメントを変えず、履歴を積まない |
| タイミングを元に戻す | `NoteMenuAction::ResetTiming`、`ResetNoteTimings` | 選んだ音符の開始位置と長さの手の値を消す音符のメニューの項目 (f122)。 どれかが手の値を持つときだけ有効で、Undo の 1 段になる |
| 音符を解析値に戻す | `EditAction::ResetNotesToAnalysis`、`ResetNotesToAnalysis` | 選んだ音符の値 (タイミングの自動の値を含む) を解析した値に戻す「編集」メニューの項目 (f122)。 どれかが変わるときだけ有効で、Undo の 1 段になる。 キーはない |
| 無音の音符の表示 | `MUTED_NOTE_COLOR`、`MUTED_NOTE_FILL_ALPHA`、`MUTED_CURVE_ALPHA` (`vocal_editor_view.rs`) | 無音の音符を薄く描く表示。 本体は灰色 `#8A8A8A` の alpha 89 の塗りと 1 px の灰色の実線の輪郭 (選んだときは 2 px の `SELECTED_NOTE_STROKE`)。 範囲のピッチカーブは `CURVE_COLOR` の alpha 77。 信頼度の低い音符でもあるときは、無音の表示を優先する |
| 目標のピッチカーブの塊 | `blocks`、`same_target_values` (`crates/vox-render/src/target.rs`) | 同じフレーズの中で接していて、`center.base`・`center.effective()`・`modulation_scale.effective()`・`drift_scale.effective()` がすべて等しい音符の列。 塊の中の音符の境界では変化量のつなぎをかけず、つなぎの幅・外側の有声の判定・基準の時刻は塊の端で決める。 分割しても目標が変わらないための仕組み |
| 無音の範囲 | `muted_ranges` (`crates/vox-render/src/renderer.rs`) | 接して並ぶ無音化した音符の列を 1 つにまとめた範囲。 外側の両端にだけ、フェード (`min(5 ms, 範囲の長さ / 2)`) を入れ、音符の境界にはフェードを入れない |
| 解析の失敗の通知 | `SessionEvent::AnalysisFailed` | 解析のジョブが失敗したことを、役割 (`role`)、トラックの名前 (`track_name`)、原因 (`failure`) つきで知らせるセッションのイベント。 vox-app は原因で文を、役割で案内するメニューの名前を選び、「エラー」ウィンドウの `### 解析のジョブ` に出す。 キャンセルでは出ない。 最後に commit した版に、ジョブと `TrackId`・`SourceHash`・役割が同じトラックがないときも出ない |
| 解析の失敗の原因 | `AnalysisFailure` | 解析のジョブとテンポとキーの判定のジョブが失敗した原因の型 (vox-core の `analyze_job.rs`)。 `SourceUnreadable` (音源のデータを読めない。 ジョブがデコード済み PCM を持たない)、`UnsupportedSampleRate { sample_rate }` (ソースのサンプルレートが 8000 Hz 以上 384000 Hz 以下の外)、`Internal` (それ以外。 ワーカープールを作れない、本体の panic、ジョブのスレッドを作れない) の 3 種。 ジョブの本体は PCM の有無、サンプルレートの範囲、ワーカープールの有無の順に確かめ、最初に当たった原因で失敗する。 `AnalyzeOutput::Failed` と `SessionEvent::AnalysisFailed` が運ぶ |
| 自動の解析の設定 | `SessionConfig::auto_analyze`、`SessionConfig::analysis_estimator` | `auto_analyze` は、読み込み・分離の結果の反映・プロジェクトを開く・復旧・再リンクの後に歌ってみたボーカルとオリジナルボーカルを自動で解析するか (ピッチマークだけを求めるジョブを自動で始めるかと、オリジナル音源の読み込みで分離を自動で始めるかも同じ設定で決まる。 既定は `true`。 テストは `false` にする)。 `analysis_estimator` は解析に使う F0 推定器の差し込み口 (既定の `None` は `Pyin`) |
| ワーカープール | `WorkerPool` | vox-core が持つ rayon のスレッドプール 1 つ (`worker_pool.rs`)。 `Session` と `Playback` が `Arc<WorkerPool>` で共有し、解析・テンポとキーの判定のジョブ・ピッチマークだけを求めるジョブ・レンダリング・書き出しの音を作る計算 (`ExportContent::render`) が使う。 ジョブの本体は 1 ジョブ 1 スレッドのまま動き、解析のフレームの計算やレンダリングのような重い計算だけをここに出す。 最初に要るとき (`get` の最初の呼び出し) に 1 回だけ作り、スレッドの数は `max(1, available_parallelism − 1)`、スレッドの名前は `analysis-pool-{index}` |
| 解析し直す | `reanalyze`、`AnalysisAction` | 「解析」>「音符を解析し直す」(歌ってみたボーカル) と「お手本の音符を解析し直す」(オリジナルボーカル。 `AnalysisAction::ReanalyzeReference`) の操作。 手で直した値を持つ音符か、手の対応の行にある音符を含むフレーズは分け直さず、残りの区間だけ新しく音符に分ける。 同じ「解析」メニューの `テンポとキーを解析し直す` (`AnalysisAction::ReanalyzeTempoAndKey`) は使うカラオケの判定を、`歌い出しの位置を解析し直す` (`AnalysisAction::ReanalyzeVocalPosition`) は表示対象のボーカルの探索を始める (音符は `AnalysisAction::ReanalyzeNotes`。 f191) |
| テンポとキーの判定のジョブ | `JobKind::AnalyzeKaraoke`、`KaraokeAnalysisJob` | 使うカラオケのテンポとキーを続けて判定するジョブ (f134)。 同時に動くのは 1 つ。 本体のスレッド名の接頭辞は `karaoke-analysis-job` |
| 判定の開始と状態 | `Session::start_karaoke_analysis`、`can_start_karaoke_analysis`、`karaoke_analysis_percent`、`karaoke_analysis_run` | セッションの、使うカラオケの判定を始める操作、始められるか、動いている判定の進捗、この起動で最後まで動いた結果を読む関数 |
| 最後まで動いた判定の結果 | `KaraokeAnalysisRun` | `Detected` (テンポとキーの少なくとも一方を判定できた) か `Undetectable` (どちらも判定できなかった)。 カラオケのトラックと音源の組ごとに、起動中だけ覚える |
| 判定の計算の差し込み口 | `KaraokeAnalyzer`、`SessionConfig::karaoke_analyzer` | 判定の計算のトレイトと、差し替えの設定 (既定の `None` は `analyze_tempo` の後に `analyze_key`)。 テストが、止める・決めた結果を返す実装を差し込む |
| 判定の失敗の通知 | `SessionEvent::KaraokeAnalysisFailed`、`karaoke_analysis_failed_message` | 判定のジョブが失敗したことを、カラオケのトラックの名前と原因 (`AnalysisFailure`) つきで知らせるセッションのイベントと、原因で「エラー」ウィンドウの文を選ぶ vox-app の関数。 「判定できない」とキャンセルでは出ない |
| ジョブ | `Job` | バックグラウンドで実行し、進捗の表示とキャンセルができる処理 |
| ジョブの定義 | `JobDefinition` | ジョブの種類ごとの定義。 種類、ステータス表示の行の名前、進捗の段階と重み、ワーカースレッドで動く本体、結果の型、panic したときとスレッドを作れなかったときの結果、結果を UI スレッドで反映する処理を持つ。 読み込み・プロジェクトを開く・再リンクの 3 種に加え、Phase 2 round 1 で解析 (`JobKind::Analyze`)、round 2 でピッチマークだけを求めるジョブ (`JobKind::PitchMarks`) を実装し、Phase 3 で書き出し (`JobKind::Export`) とテンポとキーの判定 (`JobKind::AnalyzeKaraoke`)、歌い出しの探索 (`JobKind::AlignVocal`) を加え、Phase 4 で GPU の調べ (`JobKind::ProbeGpu`)、分離モデルのダウンロード (`JobKind::DownloadModel`)、ボーカルの分離 (`JobKind::SeparateVocals`) を加えた。 キャンセルの後も結果を捨てない口 (`keeps_result_when_cancelled`) は、置き換えた後の書き出し、正式な名前にした後の分離モデルのダウンロード、使う直前の検証でモデルが壊れていた分離だけが使う |
| ジョブの口 | `JobContext` | ジョブの本体に渡す口。 段階の処理済みの割合の報告、キャンセルが要求されたかの確認、段階の追加を行う |
| トラック | `Track` | ドキュメントに置く、1 つのソースを参照する再生・編集の単位。 役割・名前などの設定を持つ |
| 読み込みのエラーの種類 | `NotFound`、`DecodeFailed`、`UnsupportedChannels`、`UnsupportedSampleRate`、`ReadFailed`、`CacheWriteFailed` | vox-io が返す読み込みのエラーの種類。 ユーザー向けの文は vox-app が組み立てる |
| トラックの識別子 | `TrackId` | ドキュメントの中でトラックを一意に指す整数。 ドキュメントごとに 1 から振る |
| インスペクター | `Inspector` | 右ペインの「詳細」に出す、選んだトラック (Phase 2 以降は音符も) の設定を表示・編集する部品 |
| 「詳細」の「音符」の欄 | `note_section` (`note_section.rs`) | 右ペインの「詳細」の、インスペクターの下に出す欄。 区切りの線、見出し「音符」、チェックボックス「半音に合わせる」、「拍に合わせる」(f142)、合わせる単位の行 (f179)、「揺れ」「ふらつき」のスライダー (f054)、チェックボックス「カーブを描く」 (f055)、チェックボックス「発音位置を直す」 (f123) を並べる。 高さ `NOTE_SECTION_HEIGHT` は 253 px。 「半音に合わせる」は選択に結びつかない設定なので、トラックや音符を選んでいないときも出す。 スライダーは、音符を選んでいないときは無効。 「カーブを描く」は、表示対象がない、または音符が 0 個のときは無効。 「発音位置を直す」は、それに加えて、解析のフレームの値がないときも無効 |
| 音符のメニュー | `VoxApp::note_menu`、`NoteMenuOpen`、`note_menu.rs` | 音符の本体を右クリックして開くポップアップ。 選んでいない音符なら、その音符だけを選んでから開く。 開いた位置と「開き直した」の印を `VoxApp::note_menu` が持つ。 項目は「ここで分割」「結合」 (f053)、「後ろのつながった音符も選ぶ」 (f122。 上の行)、「音高を元に戻す」 (f052)、「タイミングを元に戻す」 (f122。 上の行)、「描いたカーブを消す」 (f055。 `NoteMenuAction::ClearCurves`。 選んだ音符のどれかが描いたカーブを持つときだけ有効で、`ClearNoteCurves` を 1 回適用する。 「音高を元に戻す」と同じ組)、「無音にする」「無音を解除」 (f053)。 「ここで分割」の分割の位置は、開くとき (開き直すとき) に 1 回だけ決めて `NoteMenuOpen` に持つ |
| ショートカットの表 | `ShortcutTable` | キーの割り当てと、それが効く条件、メニューの表記、ショートカット一覧に出す表記 (`Shortcut::key_text`) と説明 (`ShortcutAction::description`) を 1 か所に集めた表 |
| 編集ツール | `EditTool` | 押す・動かす・離す・取り消しで行う 1 つの操作の定義。 クリックとドラッグを分ける距離の測り方と閾値、トランザクションを使うかを持ち、共通の状態機械 (`ToolMachine`) が動かす |
| ドロップの待ち行列 | `DropQueue` (`drop_queue.rs`) | ウィンドウにドロップした音声ファイルのパスを、並びの順に 1 つずつ歌ってみたボーカルの読み込みのジョブに渡す待ち行列。 始めたジョブが終わってから次を始める。 待っているパスには、読み込み待ちの印 (`SourceFileHold`) を持たせる |
| 重ねている間の文 | `drop_hint::show` (`drop_hint.rs`)、`VoxApp::accepts_drops` | ファイルをウィンドウに重ねている間だけ、画面の中央に出す文 `歌ってみたボーカルとして読み込みます` (f198)。 入力を受けず、ほかの部品を動かさない。 閉じる処理の最中とモーダルの間は出さない |
| 音量 | `volume_db` | トラックの音量 (dB) |
| パン | `pan` | トラックの左右の位置 (-1.0〜1.0) |
| フェードイン・フェードアウト | `fade_in`、`fade_out` | トラックの頭と終わりで音量を徐々に変える長さ (サンプル数) |
| ミュート・ソロ | `mute`、`solo` | トラックを鳴らさない・そのトラックだけを鳴らす設定 |
| 表示・非表示 | `visible` | タイムラインにトラックの波形を描くかどうか (レーンの段は残す) |
| 編集履歴 | `History` | Undo/Redo のためのドキュメントの版のスタック |
| トランザクション | `Transaction` | ドラッグなどの連続した変更を 1 つの履歴にまとめる単位 |
| トランザクションの仮の版を戻す | `Session::revert_transaction_draft` | トランザクションの仮の版を、始めたときの版 (基の版) に戻す。 トランザクションは続く。 ドラッグで動かした量が 0 に戻ったとき、手動値のない状態まで押す前に戻し、確定しても履歴を積まないために使う。 戻すときも再生の版番号を 1 つ振る |
| 表示設定 | `ViewSettings` | プロジェクトに保存する、拡大率・表示開始時刻・パネルの表示とサイズ。 トラック一覧と右ペインの幅は書くだけで、開くときには使わない (#340) |
| スキーマバージョン | `schema_version` | プロジェクトの保存形式の版 |
| 移行 | `migration` | 古い版の保存形式を新しい版に変える処理 |
| 参照切れ | `missing source` | プロジェクトが参照する音源のファイルがない、または内容が違う状態 |
| 再リンク | `relink` | 参照切れのソースに、内容が同じファイルのパスを結び付け直すこと |
| 自動保存 | `autosave` | 変更があれば一定間隔で、作業をアプリ全体の自動保存のフォルダに書くこと |
| 自動保存のセッション | `autosave_session` | アプリを起動してから終了するまでの 1 回の実行。 自動保存のフォルダの下に、自動保存のセッションごとにフォルダを作る。 vox-core の編集セッション (ソースの登録簿を持つもの) とは別のもの |
| 復旧 | `recovery` | 異常終了で残った自動保存から作業を開き直すこと |
| 最近使ったプロジェクト | `Session::recent_projects`・`remove_recent_project`・`clear_recent_projects`、`RecentProjects`・`RecentOp`・`RecentProjectsWriter`・`read_recent_projects`・`MAX_RECENT_PROJECTS`・`RECENT_PROJECTS_FILE` (vox-core の `recent_projects.rs`)、`FileAction::OpenRecent`・`ClearRecent`、`Operation::OpenRecent`、`recent_labels`・`elide_location` (vox-app の `recent_menu.rs`) | 「ファイル」メニューの「最近使ったプロジェクト」の一覧。 保存 (名前を付けて保存を含む) と開く (編集履歴なしを含む) の成功で先頭に加わる、新しい順 10 件のフォルダのパス。 同じプロジェクトは `folder_key` の規則で 1 件にまとめる。 設定フォルダの `recent_projects.json` に、ワーカーが「読み直す → 操作を当てる → 一時ファイル → リネーム」で書く。 自動保存・復旧では加えない ([ADR 0050](adr/0050-recent-projects.md)) |
| 最近使ったプロジェクトの項目の名前 | `recent_labels` (vox-app) | 一覧の項目の名前。 `<フォルダの名前>`。 同じ名前 (大文字と小文字を区別しない) が 2 つ以上あるときは、それらのすべてを `<フォルダの名前>（<場所>）` にする。 場所はフォルダの親のパスで、60 文字 (`MAX_LOCATION_CHARS`) を超えるときは `elide_location` が一部を `…` で省く |
| フォルダが見つからない | `OpenError::FolderNotFound` (vox-io)、`ProjectOpenFailure::FolderNotFound` (vox-core) | プロジェクトのフォルダそのものがない、開くジョブの失敗の種類。 `project.json` を読めず、フォルダの metadata が `NotFound` のときだけ。 フォルダはあるが `project.json` がない・壊れているときは `CannotOpen`。 復旧のジョブでは使わず、`RecoveryBroken` で知らせる |
| 見つからないときの確認 | `confirm_dialog::missing_recent_project`、`MissingRecentChoice` (`Remove`・`Keep`)、`Flow::missing_recent` (vox-app) | 一覧から開こうとしたフォルダが見つからないときに出す、`一覧から消す`・`残す` の確認。 Esc は `残す`。 モーダルで、「開く…」で選んだフォルダでは出さない |
| 切り替えの確認 | `Operation::Switch`、`messages::switch_question`、`VoxApp::advance_switch`、`Flow::discarded` (vox-app)、`Session::opening_name`・`can_replace_now`・`replace_now`・`edit_state`、`EditState` (vox-core) | プロジェクトを開き終えたとき、変更が残っていれば、切り替える前に出す `保存する`・`保存しない`・`キャンセル` の確認。 `キャンセル` と Esc は開くのをやめる。 変更が残っているとは、未保存の変更があり、開く前の確認で「保存しない」を選んだ時点の状態 (版と再リンクの回数) と違うこと |
| 読み直し | `Session::reload_opening` (vox-core の内部)、`OpenRequest`、`superseded_opens` | 開いている途中のプロジェクトと同じ場所への保存が成功したら、読んだ内容を捨てて、同じフォルダを開くジョブを初めから始め直すこと。 復旧では行わない |
| ログ | `logging` | アプリの動作の記録。 アプリ全体のログのフォルダ (`%LOCALAPPDATA%\Utattemix\logs\`) にファイルで残す。 ログの専用のスレッドが書き、上限は今回を含めて 10 個・1 ファイル 10 MiB |

## テスト

| 用語 | コード上の名前 | 意味 |
| --- | --- | --- |
| ヌルテスト | `null test` | 補正率 0%・未編集の区間が、元のサンプルとビット単位で同一に出力されることを確かめるテスト。 ファイルの読み込みからエンジンの出力までを通す (書き出しは、ファイルの読み込みから書き出した WAV を読み直すところまでを `export_job_tests.rs` の `x2_an_unedited_source_survives_to_the_file`・`x2_unedited_parts_survive_next_to_an_edit` で通す。 整数化の前のミックスは `export_mix_tests.rs` の `m7_unedited_parts_are_the_source`、整数化からファイルの往復は `tests/wav_export_roundtrip.rs` で確かめる) |
| 合成信号 | `synthetic signal` | テストとベンチマークのために、コードで生成する音 (正弦波、グライド、ビブラート、パルス列、乱数波形 (`noise`)、無音)。 クレートをまたいで共有する部品は vox-testkit にある |
| 倍音の音の合成 | `voice` | サンプルごとの音高 (セント) と振幅の関数から、位相を足し合わせて倍音を持つ音を作る vox-testkit の関数。 ビブラートやグライドや立ち上がりの合成に使う |
| 合成する音符 | `SynthNote` | `note_sequence` に並べる音符 1 つ (始まりと終わり (秒) と音高 (セント))。 vox-testkit にある |
| 音符の列の合成 | `note_sequence` | `SynthNote` の列を、8 倍音の音で並べた信号を作る vox-testkit の関数。 音符の始まりと終わりに 5 ms の余弦の上げ下げを入れ、接する音符は上げ下げを入れず位相を続けて音高だけを変える。 音符分割の精度のテストに使う |
| 移調の試聴のコマンド | `shift_vocal` | 手元の歌声のすべての音符を移調した WAV を書き出す開発用のコマンド (`cargo run --release -p vox-core --example shift_vocal`。 本体は `vox_core::dev::shift_vocal`)。 `--analysis <vocal\|reference>` で、歌ってみたボーカルの解析とお手本の解析を選ぶ (`AnalysisChoice`)。 アプリの画面には出ない。 使い方は [test-audio.md](test-audio.md) |
| タイミングの試聴のコマンド | `shift_timing` | 手元の歌声の音符を動かした WAV を書き出す開発用のコマンド (`cargo run --release -p vox-core --example shift_timing`。 本体は `vox_core::dev::shift_timing`)。 `list` で音符の一覧、`render` で変更 (`<番号>:<移動量 ms>:<長さの変化量 ms>[:<移調量 セント>]`) を反映した音と、解決した位置・間の伸び縮みの表を出す。 数値の引数 (`--consonant-max-ms`・`--quiet-range-db`・`--repeat-ms`・`--stretch-range`・`--short-gap-max-ms`) で、時間マップとレンダリングの数値を変えられる。 時間マップの数値を確定した試聴に使い、アプリの画面には出ない (f114) |
| タイミングの補正の測定のコマンド | `measure_timing_correction` | 位置の合った手元の歌声をずらしてから拍に合わせる補正をかけ、正解との外れを表にして出す開発用のコマンド (`cargo run --release -p vox-core --example measure_timing_correction`。 本体は `vox_core::dev::measure_timing_correction`)。 ファイルは書かない。 使い方は [test-audio.md](test-audio.md) |
| タイミングの補正の試聴のコマンド | `listen_timing_correction` | 手元の歌声に拍に合わせる補正をかけた WAV と、それをカラオケに重ねた WAV を書き出す開発用のコマンド (`cargo run --release -p vox-core --example listen_timing_correction`。 本体は `vox_core::dev::listen_timing_correction`)。 補正の前に、歌を測定のコマンドと同じ乱数でずらすこともできる。 数値の確定の後の試聴に使う (f140)。 使い方は [test-audio.md](test-audio.md) |
| お手本の解析の測定のコマンド | `measure_reference_vocal` | 分離する前のきれいな声を今の解析にかけた結果を正解とし、分離した声の今の解析・お手本の解析を、音符の数と F 値で比べて出し、中央を残す「弱」をかけたかと音量の差、頭を 0〜4 ms 切り落とした 5 回の合否も出す開発用のコマンド (`cargo run --release -p vox-core --example measure_reference_vocal`。 本体は `vox_core::dev::measure_reference_vocal`)。 ファイルは書かない。 使い方は [test-audio.md](test-audio.md) |
| キーの差の測定のコマンド | `measure_transpose` | お手本にする歌声と自分の歌を音符に分けてキーの差を推定し、結果と自信の有無、音符の数、上位のずれと点数、端数、中央値の差を出す開発用のコマンド (`cargo run --release -p vox-core --example measure_transpose`。 本体は `vox_core::dev::measure_transpose`)。 ファイルは書かない。 使い方は [test-audio.md](test-audio.md) |
| 歌どうしの対応の測定のコマンド | `measure_note_matching` | お手本にする歌声と自分の歌を音符に分けて対応を求め、使った移調量、音符と組と「対応なし」の数、計算の時間、自分の音符ごとの相手と時間の差と高さの差を出す開発用のコマンド (`cargo run --release -p vox-core --example measure_note_matching`。 本体は `vox_core::dev::measure_note_matching`)。 `--notes` は対応を計算せず音符の一覧だけを出す。 ファイルは書かない。 使い方は [test-audio.md](test-audio.md) |
