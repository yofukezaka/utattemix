//! ドキュメントを変更するコマンド。 適用すると新しい版のドキュメントができる。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use vox_analysis::AnalyzedNote;
use vox_model::{
    AnalysisHash, Cents, Document, FrameCount, FrameOffset, KeyChoice, MusicalKey, Note, NoteId,
    NoteMatches, OutputSpan, PAN_MAX, PAN_MIN, Phrase, Seconds, SourceFrame, SourceHash,
    TempoSections, TimeSignature, TimingRecord, Track, TrackId, TrackKey, TrackRole,
    TransposeSemitones, VOLUME_DB_MAX, VOLUME_DB_MIN, VocalAnalysis,
};

use crate::analysis_result::merge_analysis;
use crate::note_edit;
use crate::note_matches::{
    NoteMatchTarget, matched_notes, merge_matches, plan_note_matches, reset_note_matches,
    split_matches,
};
use crate::original_group::{add_track, is_prepared_original_vocal, move_group, original_group};
use crate::originals_placement::{OriginalsPlacement, place_originals};
use crate::pitch_correction::{self, ManualEdits, PitchStrength};
use crate::registry::SourceRegistry;
use crate::separation_result;
use crate::tempo_edit;

/// 音符の倍率の種類。 `Modulation` は揺れ (`modulation_scale`)、`Drift` はふらつき (`drift_scale`)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteScaleKind {
    Modulation,
    Drift,
}

/// 音符の揺れ・ふらつきの倍率の上限 (200%)。 下限は 0.0。
pub const NOTE_SCALE_MAX: f64 = 2.0;

/// 補正のコマンドが書くタイミングの記録。
#[derive(Debug, Clone, PartialEq)]
pub enum TimingRecordChange {
    /// 変えない。
    Keep,
    /// 置き換える (`None` は「なし」にする)。
    Set(Option<TimingRecord>),
}

/// 1 つのトラックに書く、タイミングの補正の値。
#[derive(Debug, Clone, PartialEq)]
pub struct TimingCorrection {
    /// 書く自動の値 (`None` は消す)。 ここにない音符の値は変えない。
    pub quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    pub record: TimingRecordChange,
}

/// ドキュメントを変更する操作の単位 (Undo/Redo の単位でもある)。
///
/// 範囲の外の有限の値は、範囲の端にして適用する (移調量の手の値は除く)。 有限でない値、ドキュメントにないトラック、
/// 登録簿にないソースは、ドキュメントを変えない (`apply_to` が `None` を返す)。
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// トラックを一覧の末尾に加える。 読み込みの完了で使う最初のコマンド。
    ///
    /// 入る組 (`original_group`) の曲のトラックがすでにあれば、組の開始位置に加え、曲が決まるトラックには手の印を写す。
    /// なければ開始位置 0 で、曲が始まるときはその曲の前の対応を消す (`add_track`)。
    AddTrack {
        role: TrackRole,
        source: SourceHash,
        name: String,
    },
    RemoveTrack {
        track: TrackId,
    },
    /// 名前の変更。 空の文字列は受け付けない。
    SetName {
        track: TrackId,
        name: String,
    },
    /// 音量 (dB)。
    SetVolume {
        track: TrackId,
        db: f64,
    },
    /// パン (-1.0 = 左、1.0 = 右)。
    SetPan {
        track: TrackId,
        pan: f64,
    },
    /// フェードインの長さ (トラックのソースのサンプルレートでのサンプル数)。
    SetFadeIn {
        track: TrackId,
        samples: i64,
    },
    SetFadeOut {
        track: TrackId,
        samples: i64,
    },
    SetMute {
        track: TrackId,
        on: bool,
    },
    SetSolo {
        track: TrackId,
        on: bool,
    },
    SetVisible {
        track: TrackId,
        visible: bool,
    },
    /// 別に用意したボーカル (分離の印のないオリジナルボーカル) を、オリジナル音源と一緒に動かすか。 位置と手の印は
    /// 変えない。 別に用意したボーカル以外のトラックと、今と同じ値では、何も変えない。
    SetFollowsOriginal {
        track: TrackId,
        on: bool,
    },
    /// 開始位置補正 (トラックのソースのサンプルレートでのサンプル数)。 渡したトラックの値が変わらなければ、何も
    /// 変えない。 値が変わるときは、手の印を付ける。
    ///
    /// 歌ってみたボーカルとカラオケは、そのトラックだけを動かす。 手の印は、歌ってみたボーカルはそのトラックに、
    /// 使うカラオケはすべての歌ってみたボーカルに付ける。
    ///
    /// オリジナルのトラックは、組 (`original_group`) の全部を、秒で同じ量だけ動かす。 各トラックは自分のレートで
    /// 最も近いサンプルに丸め、組の 1 本が限度に当たる量で組の全部を止める。 組のどれかの音源が登録簿になければ、
    /// 何も変えない。 手の印は、組のオリジナル音源と分離の印のあるものの全部と、渡したトラックに付ける
    /// (丸めで位置が動かないトラックを含む)。
    SetOffset {
        track: TrackId,
        samples: FrameOffset,
    },
    /// 歌い出しの自動の移動 (f135)。 トラック `track` の開始位置補正だけを `offset` にする。 `SetOffset` と違い、
    /// 手の印は変えない。 `source` はトラックのソース (違えば拒む)。 値は開始位置補正の限度に収め、今と同じなら
    /// 何も変えない。
    AlignVocalOffset {
        track: TrackId,
        source: SourceHash,
        offset: FrameOffset,
    },
    /// ボーカルの解析の結果を、トラックの解析結果に反映する。 `source` はジョブを始めたときのトラックのソース
    /// (今のトラックのソースと違えば拒む)。 `frames` はセッションに加えた解析のフレームの値のハッシュ。
    /// 音符は、今の解析結果の、手で直した値を持つ音符か手の対応の行にある音符を含むフレーズを残して合わせる
    /// (解析し直す)。 手の対応の行は、このトラックの表の音符と、ほかのトラックの表でこのトラックを指す行の相手で、
    /// 今は効かない行も数える。 行は変えない。
    /// 残すフレーズでも、描いたカーブを持たない音符の補正の値 (`center.auto`) と、すべての音符のタイミングの自動の値
    /// (`timing.quantize`) は消す。 この 2 つの自動の値が 1 つでも消えたら、
    /// 補正の記録の `reanalyzed` を真にする。 記録にこのトラックがなければこのトラックの今の有効なキー (`TrackKey::effective`)
    /// で足し (記録がなければ、このトラックだけの記録を作る)、ほかのトラックのキーは変えない。
    ApplyAnalysis {
        track: TrackId,
        source: SourceHash,
        frames: AnalysisHash,
        notes: Vec<AnalyzedNote>,
    },
    /// 音符の中心音高の手動値を、音符ごとに設定する。 値は、音符の解析値から上下 1200 セントの範囲に収める。
    /// 有限でない値、ない音符の識別子が 1 つでもあれば、何も変えない。 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    SetNoteCenters {
        track: TrackId,
        centers: Vec<(NoteId, Cents)>,
    },
    /// 音符の中心音高の手動値を消し、解析値に戻す。 手動値のない音符は飛ばす。 ない音符の識別子が 1 つでもあれば、何も変えない。
    ResetNoteCenters {
        track: TrackId,
        notes: Vec<NoteId>,
    },
    /// 音符を元音源時刻 `at` で 2 つに分ける。 前の音符は元の識別子、後ろの音符は新しい識別子を持つ。
    /// 手の対応の行は、2 つの音符がどちらも同じものを持つ。
    /// `timings` は、できた 2 つの音符の開始位置と長さの手の値 (`timing.manual`) に書く値 (前、後ろの順)。
    /// `quantizes` は、できた 2 つの音符のタイミングの自動の値 (`timing.quantize`) に書く値 (前、後ろの順。 内側の
    /// `None` は自動の値なし)。
    /// `at` が音符の内側 (`src.start` < `at` < `src.end`) になければ、長さ 0 の値があれば、何も変えない。
    /// `timings` を渡さないときは開始位置・長さを手で変えた音符を、`quantizes` を渡さないときは自動の値を持つ
    /// 音符を分けない (値を黙って落とさないため)。
    /// `settled` は、触らない音符の `timing.quantize` に書く値 (`None` は自動の値なし)。 補正が書いた値と置かれる
    /// 位置がずれた音符を直すのに使う。 長さ 0 の値、同じ識別子の重複、ない音符、触る音符、自動の値を持たない音符への
    /// 値があるときは、何も変えない。 `MoveNoteOnset` と `MergeNotes` の `settled` も同じ。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    SplitNote {
        track: TrackId,
        note: NoteId,
        at: SourceFrame,
        timings: Option<[OutputSpan; 2]>,
        quantizes: Option<[Option<OutputSpan>; 2]>,
        settled: Vec<(NoteId, Option<OutputSpan>)>,
    },
    /// 音符 `note` の始まり (発音位置) を元音源時刻 `at` に動かす。 トラックの中で (フレーズをまたいで) すぐ前にあって
    /// `src.end` が `note` の `src.start` と等しい音符 (つながった前の音符) があれば、その終わりも `at` にする。
    /// 触る音符は `timing.base` を新しい `src` から作り直し、境界の印 (`boundaries_edited`) を真にする。 `src` から
    /// 外れた描いたカーブは分割と同じ規則で切り、広がった側には足さない。
    /// `timings` は、触る音符の `timing.manual` に書く値。 渡さない触る音符は手の値がないままにする。
    /// `quantizes` は、触る音符の `timing.quantize` に書く値 (`None` は自動の値なし)。 渡さない触る音符は自動の値が
    /// ないままにする。 自動の値を持つ触る音符の値を渡さないときは、何も変えない。
    /// `settled` は、触らない音符の `timing.quantize` に書く値 (`SplitNote` の `settled`)。
    /// ない音符、今の始まりと同じ `at`、`note` の `src.end` 以後の `at`、つながった前の音符の `src.start` 以前の `at`、
    /// 間のある前の音符の `src.end` より前の `at`、長さ 0 の値、同じ識別子の重複、触らない音符の値、手の値を持つ
    /// 触る音符に手の値がないときは、何も変えない。 解析のフレームの境かどうかと 1 フレームの長さは見ない (操作の計画が決める)。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    MoveNoteOnset {
        track: TrackId,
        note: NoteId,
        at: SourceFrame,
        timings: Vec<(NoteId, OutputSpan)>,
        quantizes: Vec<(NoteId, Option<OutputSpan>)>,
        settled: Vec<(NoteId, Option<OutputSpan>)>,
    },
    /// `notes` の中の、接して (間が 0 フレームで) 並ぶ音符の列を、先頭の音符の値で 1 つずつにまとめる。
    /// 手の対応の行は、まとめる範囲ごと、お手本のトラックごとに決める。 相手のある行があれば、その相手の和集合を
    /// 持つ。 なければ、範囲のすべての音符が「対応させない」のときだけ「対応させない」。 ほかは行なし。
    /// `timings` は (列の先頭の音符の識別子、まとめた音符の `timing.manual` に書く値)。 値を渡した列は丸ごとまとめる。
    /// 値を渡さない列は、開始位置・長さを手で変えた音符で切って、残りの 2 つ以上の列をまとめる。
    /// `quantizes` は (まとめる範囲の先頭の音符の識別子、まとめた音符の `timing.quantize` に書く値。 `None` は自動の
    /// 値なし)。 範囲のどれかの音符が自動の値を持つのに値を渡さないときは、どの列もまとめない。
    /// `settled` は、触らない音符の `timing.quantize` に書く値 (`SplitNote` の `settled`。 触る音符はまとめる範囲の音符)。
    /// まとめる列がない、ない音符の識別子が 1 つでもある、長さ 0 の値、同じ識別子の重複、`timings` の列の先頭でない
    /// 識別子の値か `quantizes` のまとめる範囲の先頭でない識別子の値があるときは、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    MergeNotes {
        track: TrackId,
        notes: Vec<NoteId>,
        timings: Vec<(NoteId, OutputSpan)>,
        quantizes: Vec<(NoteId, Option<OutputSpan>)>,
        settled: Vec<(NoteId, Option<OutputSpan>)>,
    },
    /// `notes` の音符の無音を `muted` にする。 どれも変わらない、またはない音符の識別子が 1 つでもあれば、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    SetNotesMuted {
        track: TrackId,
        notes: Vec<NoteId>,
        muted: bool,
    },
    /// `notes` のすべての音符の `kind` の倍率の手動値を `scale` にする。 `scale` は 0.0 以上 `NOTE_SCALE_MAX` 以下に寄せ、
    /// 1.0 のときは手動値を消す。 有限でない値、ない音符の識別子が 1 つでもあれば、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    SetNoteScale {
        track: TrackId,
        kind: NoteScaleKind,
        notes: Vec<NoteId>,
        scale: f64,
    },
    /// 音符 `note` の描いたカーブの一部を、`points` (元音源時刻と、音高の絶対値 (セント) の組の列) で置き換える。
    /// `src` の外の点は捨て、同じ時刻は後の点を残す。 各点の音高は、音符の解析値から上下 1200 セントの範囲に収め、
    /// 適用する版の有効な中心音高からの相対値にする。 新しい区間の前後 30 ms の範囲は、接する隣の音符を含めて、
    /// 今の描いたカーブの点を取り除く。 残りが 2 点未満、有限でない値を含む、ない音符、結果が変わらないときは、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    DrawNoteCurve {
        track: TrackId,
        note: NoteId,
        points: Vec<(SourceFrame, Cents)>,
    },
    /// `notes` の音符の描いたカーブを消す。 どれも描いたカーブを持たない、またはない音符の識別子が 1 つでもあれば、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    ClearNoteCurves {
        track: TrackId,
        notes: Vec<NoteId>,
    },
    /// `timings` の音符の開始位置と長さの手の値 (`timing.manual`) を、渡した値にする。 同じ音符が複数あれば後ろの値を使う。
    /// 値は限界に収めずにそのまま書く (収めるのは、書く前は操作の計画、書いた後は時間マップ)。 長さ 0 の値、ない音符の
    /// 識別子が 1 つでもある、どの音符も変わらないときは、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    SetNoteTimings {
        track: TrackId,
        timings: Vec<(NoteId, OutputSpan)>,
    },
    /// `notes` の音符の開始位置と長さの手の値 (`timing.manual`) を消す。 ほかの値は変えない。
    /// どの音符も手の値を持たない、またはない音符の識別子が 1 つでもあれば、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    ResetNoteTimings {
        track: TrackId,
        notes: Vec<NoteId>,
    },
    /// `notes` の音符を解析した値に戻す。 中心音高の手動値と補正の値、補正の保留の印、揺れ・ふらつきの倍率、描いたカーブ、
    /// 無音、開始位置と長さの手の値と自動の値を消す。 元音源の範囲、境界の印 (`boundaries_edited`)、音量、補正の記録は
    /// 変えない。
    /// `quantizes` は、`notes` を戻すと置かれる位置が変わる、選んでいない音符に書く自動の値 (`timing.quantize`。 `None` は
    /// 消す)。 `notes` の音符への値は無視し、同じ音符が複数あれば後ろの値を使う。 コマンドは解析のフレームの値を
    /// 受け取らないので、作る側が求めて渡す (`Session::plan_reset_to_analysis`)。
    /// 長さ 0 の値かない音符の識別子が `notes`・`quantizes` に 1 つでもある、どの音符も変わらないときは、何も変えない。
    /// 歌ってみたボーカルの、解析結果のあるトラックだけが対象。
    ResetNotesToAnalysis {
        track: TrackId,
        notes: Vec<NoteId>,
        quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    },
    /// ドキュメントのキーの手の値を `key` にする (`None` は手で選んだ「キーなし」)。 手の値と同じなら、何も変えない。
    /// 有効なキーと同じでも、手の値がなければ手の値にする (「推定」が消える)。
    /// 判定値と、補正の記録 (`auto_pitch`)、トラック・音符は変えない。
    SetKey {
        key: Option<MusicalKey>,
    },
    /// お手本なしのピッチ補正。 解析結果を持つすべての歌ってみたボーカルのトラックの、範囲のすべての音符の `center.auto` を、
    /// 目標の高さ (そのトラックの全音符と有効なキー `TrackKey::effective` から `pitch_target_centers` が求める) と `pitch` の
    /// 補正率で求めた値にする。 音源が登録簿にないトラックは音高を変えない (`timings` で渡されたタイミングの値は書き、補正の記録の
    /// 対象にも入れる)。 手で直した音符
    /// (`Note::is_hand_edited`) は、補正の保留の印 (`Note::pitch_correction_held`) か `center.manual` で画面と音を保つ。
    /// `center.manual` も印も持たず `center.auto` を持つ手で直した音符 (前の補正の後に手を入れた音符) は、書き換える直前の
    /// 有効な中心音高を `center.manual` に固定してから書く。
    /// 補正の記録を、対象のトラック (解析結果を持つ歌ってみたボーカル) のそれぞれに今の有効なキーを持たせ、`reanalyzed` を偽にした
    /// ものに置き換える。 補正率は 0.0 以上 1.0 以下に寄せ、有限でなければ何も変えない。
    /// `pitch` が `PitchStrength::Off` のときは、`center.auto` を書かず、対象のすべての音符の `center.auto` と補正の保留の印を
    /// 消す (音源が登録簿にないトラックも消す。 `center.manual` は書かない)。 書いた後に、解析結果を持つ歌ってみたボーカルの
    /// どこにも `center.auto` と `timing.quantize` がなければ、補正の記録を `None` にする。
    /// 解析結果を持ち 1 つ以上の音符を持つ歌ってみたボーカルのトラックがなければ、何も変えない。
    ///
    /// `timings` は、トラックごとに書くタイミングの自動の値 (`timing.quantize`) と記録 (`TimingCorrection`)。 値は限界の判定を
    /// せずにそのまま書く (`SetNoteTimings` と同じく、値を求めるのは呼び出し元)。 渡さないトラックと音符の自動の値は変えず、
    /// タイミングの記録は `Keep` と渡さないトラックでは前のものを引き継ぐ。 長さ 0 の値、ドキュメントにない音符、対象でない
    /// トラック、トラックか音符の重複が 1 つでもあれば、何も変えない。
    ApplyPitchCorrection {
        pitch: PitchStrength,
        timings: Vec<(TrackId, TimingCorrection)>,
    },
    /// すべての歌ってみたボーカルのトラックの、すべての音符 (描いたカーブを持つ音符を含む) の `center.auto` と `timing.quantize` を
    /// `None` にし、補正の保留の印を外す。 `center.manual` と `timing.manual` は残す。 補正の記録を `None` にする。
    ClearPitchCorrection,
    /// トラック `track` の `notes` の `center.auto` を、`ApplyPitchCorrection` と同じ目標の高さと `amount` で求めた値にする
    /// (目標の高さは選んでいない音符も見て求める。 印と `center.manual` の決め方も同じ)。
    /// 補正の記録に `track` がなければ今の有効なキーで足し (記録が `None` なら、`track` だけを持ち `reanalyzed` が偽の記録を
    /// 作る)、`reanalyzed` は変えない。 あるトラックのキーは、かける直前 (上書きでは手の値を消す前) の `track` の音符に
    /// `center.auto` を持つものがあれば変えず、1 つもなければ今の有効なキーに改める。 `amount` は 0.0 以上 1.0 以下に寄せ、
    /// 有限でなければ何も変えない。
    /// `notes` が空、ドキュメントにない音符を含む、トラックが歌ってみたボーカルでないか解析結果がない、音源が登録簿にないときは、
    /// 何も変えない。
    ///
    /// `timing` は、書くタイミングの自動の値と記録。 値は `notes` にない音符のものも書く。 `None` は自動の値もタイミングの記録も
    /// 変えない。 長さ 0 の値、ドキュメントにない音符、音符の重複が 1 つでもあれば、何も変えない。
    ApplyPitchCorrectionToNotes {
        track: TrackId,
        notes: BTreeSet<NoteId>,
        amount: f64,
        timing: Option<TimingCorrection>,
    },
    /// トラック `track` の `notes` の `center.auto` を `None` にし、補正の保留の印を外す (描いたカーブを持つ音符を含む。
    /// `center.manual` は残す)。 補正の記録は変えない。
    /// タイミングの自動の値は、`quantizes` に渡した音符だけを書き換える (`notes` にない音符も書く。 消す値は呼び出し元が決める)。
    /// `notes` が空、ドキュメントにない音符を含む、トラックが歌ってみたボーカルでないか解析結果がないとき、`quantizes` に長さ 0 の
    /// 値、ドキュメントにない音符、音符の重複があるときは、何も変えない。
    ClearPitchCorrectionOfNotes {
        track: TrackId,
        notes: BTreeSet<NoteId>,
        quantizes: Vec<(NoteId, Option<OutputSpan>)>,
    },
    /// 手で直した値の上書き (全体)。 `ApplyPitchCorrection` と同じことを、対象の音符の手の値を消してから、1 つの履歴で
    /// 行う。 消すのは、`center.manual`、`modulation_scale.manual`、`drift_scale.manual`、`curve_override`、
    /// `timing.manual`、前の補正の `center.auto` と補正の保留の印で、無音、`timing.quantize` (`timings` が書き換える分を
    /// 除く)、`src`、境界の印、音量は残す。 消した後の版で書くので、無音でない音符に印は付かない。
    /// 音源が登録簿にないトラックは補正できないので、手の値も消さない。 `timings` は、呼び出し元が手の値を消した後の版で
    /// 求めた値を渡す (`Session::plan_overwrite`)。 拒む条件は `ApplyPitchCorrection` と同じで、拒むときは手の値も消さない。
    /// `PitchStrength::Off` では、音源が登録簿にないトラックは何も変えず (渡されたタイミングの値も書かない)、記録の項目も
    /// 前のものを残す。 対象のトラックの音源がどれも登録簿になければ、何も変えない。
    OverwriteManualEdits {
        pitch: PitchStrength,
        timings: Vec<(TrackId, TimingCorrection)>,
    },
    /// 手で直した値の上書き (選んだ音符)。 `ApplyPitchCorrectionToNotes` と同じことを、`notes` の音符の手の値を
    /// `OverwriteManualEdits` と同じく消してから行う。 `notes` にない音符の手の値は変えない。 `timing` は、手の値を
    /// 消した後の版で求めた値を渡す (`Session::plan_overwrite_of_notes`)。 拒む条件は `ApplyPitchCorrectionToNotes` と同じ。
    OverwriteManualEditsOfNotes {
        track: TrackId,
        notes: BTreeSet<NoteId>,
        amount: f64,
        timing: TimingCorrection,
    },
    /// 出力時刻 `at` を含む区切りの BPM を `bpm` にする (テンポがなければ、小節の頭が起点にある区切りを 1 つ作る)。
    /// `keep_beats` が偽なら BPM の入力で、`bpm` を入力できる範囲の端に収め、値が変わる区切りは「判定のまま」の印を消す。
    /// 真なら半分・2 倍で、印を残し、テンポがないときと範囲の外のときは何も変えない。
    /// テンポの操作は、有効な区切りの列を写して変え、手の値に書く。 `at`・`bpm` が有限でなければ何も変えない。
    SetTempoBpm {
        at: Seconds,
        bpm: f64,
        keep_beats: bool,
    },
    /// 出力時刻 `at` を含む区切りの小節の頭を `at` にする。 「判定のまま」の区切りでは、8 分音符の位置に吸い付く。
    SetBarStart {
        at: Seconds,
    },
    /// 出力時刻 `at` から始まる区切りを、`at` を含む区切りと同じ BPM と印で足す (始まりと小節の頭は同じ時刻)。
    /// 吸い付きは `SetBarStart` と同じ。 その時刻で既に区切りが始まっていれば何も変えない。
    AddTempoSection {
        at: Seconds,
    },
    /// 出力時刻 `at` を含む区切りを消し、前の区切りを延ばす。 最初の区切りは消せない。
    RemoveTempoSection {
        at: Seconds,
    },
    /// テンポの手の値を消し、判定値に戻す。 拍子は変えない。 判定値か手の値がなければ何も変えない。
    ResetTempo,
    /// 曲全体の拍子。 区切りは変えない。
    SetTimeSignature {
        time_signature: TimeSignature,
    },
    /// 曲のキーの手の値を消し、判定値に戻す。 判定値か手の値がなければ何も変えない。
    ResetKey,
    /// 移調量の手の値を `semitones` にする。 手の値と同じときと、範囲 (`TransposeSemitones`) の外は、何も変えない
    /// (範囲の端にはしない)。 自動の値と同じ数でも、手の値がなければ手の値にする。
    SetTransposeSemitones {
        semitones: i32,
    },
    /// 移調量の手の値を消す。 手の値がなければ何も変えない。
    ResetTransposeSemitones,
    /// カラオケの判定の結果を判定値に反映する。 `track` は使うカラオケで、`source` はジョブを始めたときのソース
    /// (違えば拒む)。 `tempo`・`key` は判定できなければ `None` で、同じカラオケの判定し直しなら前の値を残し、
    /// 判定に使ったカラオケが替わるなら消す。 替わるときは、手の値の区切りの「判定のまま」の印も消す。
    ApplyKaraokeAnalysis {
        track: TrackId,
        source: SourceHash,
        tempo: Option<TempoSections>,
        key: Option<[MusicalKey; 3]>,
    },
    /// 歌ってみたボーカルのトラックのキーを `key` にする。
    SetTrackKey {
        track: TrackId,
        key: TrackKey,
    },
    /// 分離の結果を反映する。 `track` と `source` は分離を始めたときのオリジナル音源のトラックと音源で、組が版になければ
    /// 拒む。 役割ごとに、前の結果のトラックは音源だけを替え (位置も手の印も変えない)、なければトラックを加える。 加える
    /// トラックの開始位置と手の印は、読み込みで加えるときと同じ規則 (`AddTrack`) で、2 本とも反映の前の版で決める。
    ApplySeparation {
        track: TrackId,
        source: SourceHash,
        vocals: SourceHash,
        instrumental: SourceHash,
    },
    /// 曲の組の開始位置と曲の時間の対応を、まとめて入れる (`place_originals`)。 入れられないときは何も変えない
    /// (理由は、適用の前に `place_originals` で分かる)。 手の印は変えない。
    AlignOriginals {
        placement: OriginalsPlacement,
    },
    /// 歌ってみたボーカルの選んだ音符の、使うお手本への手の対応の行を `target` にする。 お手本は、適用のときの
    /// `used_reference_vocal` で決まる。 決められないときは何も変えない (理由は、適用の前に `plan_note_matches` で分かる)。
    SetNoteMatches {
        track: TrackId,
        notes: Vec<NoteId>,
        target: NoteMatchTarget,
    },
    /// 歌ってみたボーカルの選んだ音符の、使うお手本への手の対応の行を消す。 ない音符が 1 つでもあれば何も変えない。
    ResetNoteMatches {
        track: TrackId,
        notes: Vec<NoteId>,
    },
}

impl Command {
    /// 設定を変えるコマンドの対象のトラック。 トラックの追加と削除、解析の反映、音符の中心音高を元に戻す、
    /// 音符の分割・結合・無音化、描いたカーブを消す、キーの変更、お手本なしのピッチ補正の 4 つのコマンドと上書きの 2 つのコマンド、
    /// テンポの 5 つのコマンド、拍子の選択、キーを判定値に戻す、移調量の手の値の 2 つのコマンド、判定の反映、
    /// トラックのキーの変更、開始位置と長さを戻す・音符を解析値に戻すコマンドと、歌い出しの自動の移動
    /// (`AlignVocalOffset`)、分離の結果の反映 (`ApplySeparation`)、位置と対応を入れる (`AlignOriginals`)、
    /// 手の対応の 2 つのコマンドは `None` (トランザクションが受けない)。
    pub(crate) fn setting_target(&self) -> Option<TrackId> {
        match self {
            Command::AddTrack { .. }
            | Command::RemoveTrack { .. }
            | Command::ApplyAnalysis { .. }
            | Command::ResetNoteCenters { .. }
            | Command::SplitNote { .. }
            | Command::MergeNotes { .. }
            | Command::SetNotesMuted { .. }
            | Command::ClearNoteCurves { .. }
            | Command::SetKey { .. }
            | Command::ApplyPitchCorrection { .. }
            | Command::ClearPitchCorrection
            | Command::ApplyPitchCorrectionToNotes { .. }
            | Command::ClearPitchCorrectionOfNotes { .. }
            | Command::OverwriteManualEdits { .. }
            | Command::OverwriteManualEditsOfNotes { .. }
            | Command::SetTempoBpm { .. }
            | Command::SetBarStart { .. }
            | Command::AddTempoSection { .. }
            | Command::RemoveTempoSection { .. }
            | Command::ResetTempo
            | Command::SetTimeSignature { .. }
            | Command::ResetKey
            | Command::SetTransposeSemitones { .. }
            | Command::ResetTransposeSemitones
            | Command::ApplyKaraokeAnalysis { .. }
            | Command::SetTrackKey { .. }
            | Command::AlignVocalOffset { .. }
            | Command::ResetNoteTimings { .. }
            | Command::ResetNotesToAnalysis { .. }
            | Command::ApplySeparation { .. }
            | Command::AlignOriginals { .. }
            | Command::SetNoteMatches { .. }
            | Command::ResetNoteMatches { .. } => None,
            Command::SetName { track, .. }
            | Command::SetVolume { track, .. }
            | Command::SetPan { track, .. }
            | Command::SetFadeIn { track, .. }
            | Command::SetFadeOut { track, .. }
            | Command::SetMute { track, .. }
            | Command::SetSolo { track, .. }
            | Command::SetVisible { track, .. }
            | Command::SetFollowsOriginal { track, .. }
            | Command::SetOffset { track, .. }
            | Command::SetNoteCenters { track, .. }
            | Command::SetNoteScale { track, .. }
            | Command::DrawNoteCurve { track, .. }
            | Command::MoveNoteOnset { track, .. }
            | Command::SetNoteTimings { track, .. } => Some(*track),
        }
    }

    /// このコマンドで版が変わったときに、ステータス表示の歌い出しの結果の行を消すか。 ユーザーの操作は消し、
    /// 読み込みと、解析・判定・探索・分離・位置合わせの反映では残す。 手の対応の 2 つのコマンドは、歌い出しと
    /// 位置合わせに関係しないので残す。 種類を足したら、どちらかをここで決める (すべての種類を並べる)。
    pub(crate) fn clears_alignment_reports(&self) -> bool {
        match self {
            Command::AddTrack { .. }
            | Command::ApplyAnalysis { .. }
            | Command::ApplyKaraokeAnalysis { .. }
            | Command::AlignVocalOffset { .. }
            | Command::ApplySeparation { .. }
            | Command::AlignOriginals { .. }
            | Command::SetNoteMatches { .. }
            | Command::ResetNoteMatches { .. } => false,
            Command::RemoveTrack { .. }
            | Command::SetName { .. }
            | Command::SetVolume { .. }
            | Command::SetPan { .. }
            | Command::SetFadeIn { .. }
            | Command::SetFadeOut { .. }
            | Command::SetMute { .. }
            | Command::SetSolo { .. }
            | Command::SetVisible { .. }
            | Command::SetFollowsOriginal { .. }
            | Command::SetOffset { .. }
            | Command::SetNoteCenters { .. }
            | Command::ResetNoteCenters { .. }
            | Command::SplitNote { .. }
            | Command::MoveNoteOnset { .. }
            | Command::MergeNotes { .. }
            | Command::SetNotesMuted { .. }
            | Command::SetNoteScale { .. }
            | Command::DrawNoteCurve { .. }
            | Command::ClearNoteCurves { .. }
            | Command::SetNoteTimings { .. }
            | Command::ResetNoteTimings { .. }
            | Command::ResetNotesToAnalysis { .. }
            | Command::SetKey { .. }
            | Command::ApplyPitchCorrection { .. }
            | Command::ClearPitchCorrection
            | Command::ApplyPitchCorrectionToNotes { .. }
            | Command::ClearPitchCorrectionOfNotes { .. }
            | Command::OverwriteManualEdits { .. }
            | Command::OverwriteManualEditsOfNotes { .. }
            | Command::SetTempoBpm { .. }
            | Command::SetBarStart { .. }
            | Command::AddTempoSection { .. }
            | Command::RemoveTempoSection { .. }
            | Command::ResetTempo
            | Command::SetTimeSignature { .. }
            | Command::ResetKey
            | Command::SetTransposeSemitones { .. }
            | Command::ResetTransposeSemitones
            | Command::SetTrackKey { .. } => true,
        }
    }

    /// `doc` にコマンドを適用した新しい版を返す。 `doc` は変わらない。
    /// ドキュメントが変わらない場合 (拒んだ場合と、同じ値の設定) は `None`。
    pub fn apply_to(&self, doc: &Document, registry: &SourceRegistry) -> Option<Document> {
        match self {
            Command::AddTrack { role, source, name } => {
                if name.is_empty() || registry.get(source).is_none() {
                    return None;
                }
                add_track(doc, doc, registry, *role, *source, name.clone())
            }
            Command::RemoveTrack { track } => doc.with_track_removed(*track, |target| {
                tempo_edit::track_offset_seconds(target, registry)
            }),
            Command::SetName { track, name } => {
                if name.is_empty() {
                    return None;
                }
                change(doc, *track, |t| t.name = name.clone())
            }
            Command::SetVolume { track, db } => {
                if !db.is_finite() {
                    return None;
                }
                let db = normalize_zero(db.clamp(VOLUME_DB_MIN, VOLUME_DB_MAX));
                change(doc, *track, |t| t.volume_db = db)
            }
            Command::SetPan { track, pan } => {
                if !pan.is_finite() {
                    return None;
                }
                let pan = normalize_zero(pan.clamp(PAN_MIN, PAN_MAX));
                change(doc, *track, |t| t.pan = pan)
            }
            Command::SetFadeIn { track, samples } => {
                let frames = track_frames(doc, registry, *track)?;
                let samples = clamp_fade(*samples, frames);
                change(doc, *track, |t| t.fade_in = samples)
            }
            Command::SetFadeOut { track, samples } => {
                let frames = track_frames(doc, registry, *track)?;
                let samples = clamp_fade(*samples, frames);
                change(doc, *track, |t| t.fade_out = samples)
            }
            Command::SetMute { track, on } => change(doc, *track, |t| t.mute = *on),
            Command::SetSolo { track, on } => change(doc, *track, |t| t.solo = *on),
            Command::SetVisible { track, visible } => change(doc, *track, |t| t.visible = *visible),
            Command::SetOffset { track, samples } => set_offset(doc, registry, *track, *samples),
            Command::AlignOriginals { placement } => place_originals(doc, registry, placement).ok(),
            Command::SetNoteMatches {
                track,
                notes,
                target,
            } => plan_note_matches(doc, registry, *track, notes, target).ok(),
            Command::ResetNoteMatches { track, notes } => {
                reset_note_matches(doc, registry, *track, notes)
            }
            Command::SetFollowsOriginal { track, on } => {
                let target = doc.tracks().iter().find(|t| t.id == *track)?;
                if !is_prepared_original_vocal(target, registry) {
                    return None;
                }
                change(doc, *track, |t| t.follows_original = *on)
            }
            Command::AlignVocalOffset {
                track,
                source,
                offset,
            } => {
                let target = doc.tracks().iter().find(|t| t.id == *track)?;
                if target.source != *source {
                    return None;
                }
                let limit = offset_limit(doc, registry, *track)?;
                let offset = (*offset).clamp(FrameOffset(-limit.0), limit);
                change(doc, *track, |t| t.offset = offset)
            }
            Command::ApplyAnalysis {
                track,
                source,
                frames,
                notes,
            } => {
                let target = doc.tracks().iter().find(|t| t.id == *track)?;
                if target.source != *source {
                    return None;
                }
                let sample_rate = registry.get(source)?.sample_rate;
                let merged = merge_analysis(
                    target.analysis.as_ref(),
                    notes,
                    *frames,
                    sample_rate,
                    &matched_notes(doc, *track),
                );
                let replaced = doc.with_track_analysis(*track, Some(merged.analysis))?;
                if merged.cleared_auto == 0 {
                    return Some(replaced);
                }
                // 自動の値 (音高の補正の値、タイミングの自動の値) が消えたので、記録に再解析の印を付ける
                // (このトラックの項目がなければ、今の有効なキーで足す)
                let mut record = pitch_correction::record_including(&replaced, *track);
                record.reanalyzed = true;
                Some(replaced.with_auto_pitch(Some(record)))
            }
            Command::SetNoteCenters { track, centers } => set_note_centers(doc, *track, centers),
            Command::ResetNoteCenters { track, notes } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                let notes = selected_note_set(analysis, notes)?;
                replace_note_centers(doc, *track, analysis, &notes, |note| {
                    count_note_id_visit();
                    if notes.contains(&note.id) {
                        None
                    } else {
                        note.center.manual
                    }
                })
            }
            Command::SplitNote {
                track,
                note,
                at,
                timings,
                quantizes,
                settled,
            } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                // サンプルレートは使わない。 トラックの音源が登録簿になければ、何もしない
                track_sample_rate(doc, registry, *track)?;
                let back = analysis.next_note_id;
                let edited =
                    note_edit::split_note(analysis, *note, *at, *timings, *quantizes, settled)?;
                replace_analysis_and_matches(doc, *track, edited, |matches| {
                    split_matches(matches, *note, back)
                })
            }
            Command::MoveNoteOnset {
                track,
                note,
                at,
                timings,
                quantizes,
                settled,
            } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                // サンプルレートは使わない。 トラックの音源が登録簿になければ、何もしない
                track_sample_rate(doc, registry, *track)?;
                let edited =
                    note_edit::move_note_start(analysis, *note, *at, timings, quantizes, settled)?;
                doc.with_track_analysis(*track, Some(edited))
            }
            Command::MergeNotes {
                track,
                notes,
                timings,
                quantizes,
                settled,
            } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                let notes = selected_note_set(analysis, notes)?;
                // サンプルレートは使わない。 トラックの音源が登録簿になければ、何もしない
                track_sample_rate(doc, registry, *track)?;
                let merged = note_edit::merge_notes(analysis, &notes, timings, quantizes, settled)?;
                replace_analysis_and_matches(doc, *track, merged.analysis, |matches| {
                    merge_matches(matches, &merged.groups)
                })
            }
            Command::SetNotesMuted {
                track,
                notes,
                muted,
            } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                let notes = selected_note_set(analysis, notes)?;
                let edited = note_edit::set_notes_muted(analysis, &notes, *muted)?;
                doc.with_track_analysis(*track, Some(edited))
            }
            Command::SetNoteScale {
                track,
                kind,
                notes,
                scale,
            } => set_note_scale(doc, *track, *kind, notes, *scale),
            Command::DrawNoteCurve {
                track,
                note,
                points,
            } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                if !has_note(analysis, *note) {
                    return None;
                }
                let sample_rate = track_sample_rate(doc, registry, *track)?;
                let edited = note_edit::draw_note_curve(analysis, *note, points, sample_rate)?;
                doc.with_track_analysis(*track, Some(edited))
            }
            Command::ClearNoteCurves { track, notes } => {
                let analysis = cover_vocal_analysis(doc, *track)?;
                let notes = selected_note_set(analysis, notes)?;
                replace_notes(doc, *track, analysis, NoteTargets::Only(&notes), |note| {
                    count_note_id_visit();
                    if notes.contains(&note.id) {
                        note.curve_override = None;
                    }
                })
            }
            Command::SetNoteTimings { track, timings } => set_note_timings(doc, *track, timings),
            Command::ResetNoteTimings { track, notes } => {
                edit_selected_notes(doc, *track, notes, |note| note.timing.manual = None)
            }
            Command::ResetNotesToAnalysis {
                track,
                notes,
                quantizes,
            } => reset_notes_to_analysis(doc, *track, notes, quantizes),
            Command::SetKey { key } => {
                if doc.song_key().manual == Some(KeyChoice::from(*key)) {
                    return None;
                }
                Some(doc.with_key(*key))
            }
            Command::ApplyPitchCorrection { pitch, timings } => {
                pitch_correction::apply_to_all(doc, registry, *pitch, timings, ManualEdits::Keep)
            }
            Command::ClearPitchCorrection => pitch_correction::clear_all(doc),
            Command::ApplyPitchCorrectionToNotes {
                track,
                notes,
                amount,
                timing,
            } => pitch_correction::apply_to_notes(
                doc,
                registry,
                *track,
                notes,
                *amount,
                timing.as_ref(),
                ManualEdits::Keep,
            ),
            Command::ClearPitchCorrectionOfNotes {
                track,
                notes,
                quantizes,
            } => pitch_correction::clear_notes(doc, *track, notes, quantizes),
            Command::OverwriteManualEdits { pitch, timings } => {
                pitch_correction::apply_to_all(doc, registry, *pitch, timings, ManualEdits::Clear)
            }
            Command::OverwriteManualEditsOfNotes {
                track,
                notes,
                amount,
                timing,
            } => pitch_correction::apply_to_notes(
                doc,
                registry,
                *track,
                notes,
                *amount,
                Some(timing),
                ManualEdits::Clear,
            ),
            Command::SetTempoBpm {
                at,
                bpm,
                keep_beats,
            } => tempo_edit::set_tempo_bpm(doc, registry, *at, *bpm, *keep_beats),
            Command::SetBarStart { at } => tempo_edit::set_bar_start(doc, registry, *at),
            Command::AddTempoSection { at } => tempo_edit::add_tempo_section(doc, registry, *at),
            Command::RemoveTempoSection { at } => {
                tempo_edit::remove_tempo_section(doc, registry, *at)
            }
            Command::ResetTempo => tempo_edit::reset_tempo(doc),
            Command::SetTimeSignature { time_signature } => {
                tempo_edit::set_time_signature(doc, *time_signature)
            }
            Command::ResetKey => tempo_edit::reset_key(doc),
            Command::SetTransposeSemitones { semitones } => {
                let semitones = TransposeSemitones::new(*semitones)?;
                if doc.transpose_semitones() == Some(semitones) {
                    return None;
                }
                Some(doc.with_transpose_semitones(Some(semitones)))
            }
            Command::ResetTransposeSemitones => {
                doc.transpose_semitones()?;
                Some(doc.with_transpose_semitones(None))
            }
            Command::ApplyKaraokeAnalysis {
                track,
                source,
                tempo,
                key,
            } => tempo_edit::apply_karaoke_analysis(doc, *track, *source, tempo.as_ref(), *key),
            Command::SetTrackKey { track, key } => {
                let target = doc.tracks().iter().find(|t| t.id == *track)?;
                if target.role != TrackRole::CoverVocal {
                    return None;
                }
                change(doc, *track, |t| t.key = *key)
            }
            Command::ApplySeparation {
                track,
                source,
                vocals,
                instrumental,
            } => separation_result::apply_separation(
                doc,
                registry,
                *track,
                *source,
                *vocals,
                *instrumental,
            ),
        }
    }
}

/// 識別子 `id` のトラックの音源のサンプルレート。 トラックがない、またはソースが登録簿になければ `None`。
pub(crate) fn track_sample_rate(
    doc: &Document,
    registry: &SourceRegistry,
    id: TrackId,
) -> Option<u32> {
    let track = doc.tracks().iter().find(|track| track.id == id)?;
    Some(registry.get(&track.source)?.sample_rate)
}

/// 音符の中心音高の手動値は、音符の解析値から上下にこの幅 (セント) の範囲に収める。
pub(crate) const NOTE_CENTER_RANGE_CENTS: f64 = 1200.0;

/// 識別子 `id` のトラックの解析結果。 トラックが歌ってみたボーカルでない、または解析結果がなければ `None`。
pub(crate) fn cover_vocal_analysis(doc: &Document, id: TrackId) -> Option<&VocalAnalysis> {
    let track = doc.tracks().iter().find(|track| track.id == id)?;
    if track.role != TrackRole::CoverVocal {
        return None;
    }
    track.analysis.as_ref()
}

#[cfg(test)]
thread_local! {
    pub(crate) static NOTE_ID_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 識別子を 1 回見たことを数える (テストのときだけ)。
#[inline]
pub(crate) fn count_note_id_visit() {
    #[cfg(test)]
    NOTE_ID_VISITS.with(|visits| visits.set(visits.get() + 1));
}

/// 解析結果に、識別子 `note_id` の音符があるか。
pub(crate) fn has_note(analysis: &VocalAnalysis, note_id: NoteId) -> bool {
    analysis.phrases.iter().any(|phrase| {
        phrase.notes().iter().any(|note| {
            count_note_id_visit();
            note.id == note_id
        })
    })
}

/// 解析結果の全音符の識別子を 1 回たどって、`notes` がすべてあるかを確かめ、`notes` の識別子の集合を返す。
/// 1 つでもない識別子があれば `None`。 同じ識別子が重なれば 1 つになる。 `notes` が空なら空の集合を返す。
/// 計算は O(`notes` の数 + 全音符数)。
pub(crate) fn selected_note_set(
    analysis: &VocalAnalysis,
    notes: &[NoteId],
) -> Option<HashSet<NoteId>> {
    let mut all = HashSet::new();
    for phrase in &analysis.phrases {
        for note in phrase.notes() {
            count_note_id_visit();
            all.insert(note.id);
        }
    }
    let mut selected = HashSet::with_capacity(notes.len());
    for note_id in notes {
        count_note_id_visit();
        if !all.contains(note_id) {
            return None;
        }
        selected.insert(*note_id);
    }
    Some(selected)
}

/// `SetNoteCenters` の適用。 値と音符の識別子を先に全部検査し、1 つでも不正なら `None`。
fn set_note_centers(doc: &Document, id: TrackId, centers: &[(NoteId, Cents)]) -> Option<Document> {
    let analysis = cover_vocal_analysis(doc, id)?;
    if centers.iter().any(|(_, value)| !value.0.is_finite()) {
        return None;
    }
    let note_ids: Vec<NoteId> = centers.iter().map(|(note_id, _)| *note_id).collect();
    let targets = selected_note_set(analysis, &note_ids)?;
    // 同じ音符が複数あれば、後ろの値を使う (後ろの値で上書きする)。 以降は表だけを引く
    let centers: HashMap<NoteId, Cents> = centers.iter().copied().collect();
    replace_note_centers(doc, id, analysis, &targets, |note| {
        count_note_id_visit();
        let Some(value) = centers.get(&note.id) else {
            return note.center.manual;
        };
        let base = note.center.base.0;
        let clamped = value.0.clamp(
            base - NOTE_CENTER_RANGE_CENTS,
            base + NOTE_CENTER_RANGE_CENTS,
        );
        Some(Cents(normalize_zero(clamped)))
    })
}

/// `SetNoteScale` の適用。 値と音符の識別子を先に全部検査し、1 つでも不正なら `None`。
fn set_note_scale(
    doc: &Document,
    id: TrackId,
    kind: NoteScaleKind,
    targets: &[NoteId],
    scale: f64,
) -> Option<Document> {
    let analysis = cover_vocal_analysis(doc, id)?;
    if !scale.is_finite() {
        return None;
    }
    let targets = selected_note_set(analysis, targets)?;
    let clamped = normalize_zero(scale.clamp(0.0, NOTE_SCALE_MAX));
    // 100% は手動値を持たない (`Some(1.0)` を持たない)
    let manual = if clamped == 1.0 { None } else { Some(clamped) };
    replace_notes(doc, id, analysis, NoteTargets::Only(&targets), |note| {
        count_note_id_visit();
        if !targets.contains(&note.id) {
            return;
        }
        match kind {
            NoteScaleKind::Modulation => note.modulation_scale.manual = manual,
            NoteScaleKind::Drift => note.drift_scale.manual = manual,
        }
    })
}

/// `SetNoteTimings` の適用。 値と音符の識別子を先に全部検査し、1 つでも不正なら `None`。
fn set_note_timings(
    doc: &Document,
    id: TrackId,
    timings: &[(NoteId, OutputSpan)],
) -> Option<Document> {
    let analysis = cover_vocal_analysis(doc, id)?;
    if timings.iter().any(|(_, span)| span.len.0 == 0) {
        return None;
    }
    let note_ids: Vec<NoteId> = timings.iter().map(|(note_id, _)| *note_id).collect();
    let targets = selected_note_set(analysis, &note_ids)?;
    // 同じ音符が複数あれば、後ろの値を使う
    let timings: HashMap<NoteId, OutputSpan> = timings.iter().copied().collect();
    replace_notes(doc, id, analysis, NoteTargets::Only(&targets), |note| {
        count_note_id_visit();
        if let Some(span) = timings.get(&note.id) {
            note.timing.manual = Some(*span);
        }
    })
}

/// `ResetNotesToAnalysis` の適用。 値と音符の識別子を先に全部検査し、1 つでも不正なら `None`。
fn reset_notes_to_analysis(
    doc: &Document,
    id: TrackId,
    notes: &[NoteId],
    quantizes: &[(NoteId, Option<OutputSpan>)],
) -> Option<Document> {
    let analysis = cover_vocal_analysis(doc, id)?;
    if quantizes
        .iter()
        .any(|(_, value)| value.is_some_and(|span| span.len.0 == 0))
    {
        return None;
    }
    let listed: Vec<NoteId> = notes
        .iter()
        .copied()
        .chain(quantizes.iter().map(|(note_id, _)| *note_id))
        .collect();
    let targets = selected_note_set(analysis, &listed)?;
    let selected: HashSet<NoteId> = notes.iter().copied().collect();
    let quantizes: HashMap<NoteId, Option<OutputSpan>> = quantizes.iter().copied().collect();
    replace_notes(doc, id, analysis, NoteTargets::Only(&targets), |note| {
        count_note_id_visit();
        if selected.contains(&note.id) {
            note_edit::reset_to_analysis(note);
        } else if let Some(value) = quantizes.get(&note.id) {
            note.timing.quantize = *value;
        }
    })
}

/// `notes` の音符に `edit` を施した新しい版を返す。 トラックが歌ってみたボーカルでないか解析結果がない、ない音符の
/// 識別子が 1 つでもある、どの音符も変わらないときは `None`。 `edit` は音符の元音源の範囲を変えないこと。
fn edit_selected_notes(
    doc: &Document,
    id: TrackId,
    notes: &[NoteId],
    edit: impl Fn(&mut Note),
) -> Option<Document> {
    let analysis = cover_vocal_analysis(doc, id)?;
    let notes = selected_note_set(analysis, notes)?;
    replace_notes(doc, id, analysis, NoteTargets::Only(&notes), |note| {
        count_note_id_visit();
        if notes.contains(&note.id) {
            edit(note);
        }
    })
}

/// 各音符の中心音高の手動値を `new_manual` が返す値にした新しい版を返す。 手動値が変わる音符を含むフレーズだけ
/// 新しい `Arc` にする。 1 つも変わらなければ `None`。
fn replace_note_centers(
    doc: &Document,
    id: TrackId,
    analysis: &VocalAnalysis,
    targets: &HashSet<NoteId>,
    new_manual: impl Fn(&Note) -> Option<Cents>,
) -> Option<Document> {
    replace_notes(doc, id, analysis, NoteTargets::Only(targets), |note| {
        note.center.manual = new_manual(note);
    })
}

/// `replace_notes` の対象。
#[derive(Clone, Copy)]
pub(crate) enum NoteTargets<'a> {
    /// すべての音符。
    All,
    /// 集合の音符だけ。 `edit` は集合にない音符を変えない。
    Only(&'a HashSet<NoteId>),
}

#[cfg(test)]
thread_local! {
    pub(crate) static NOTE_SEQUENCE_CLONES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `replace_notes` がフレーズの音符の列を複製したことを数える (テストのときだけ)。
#[inline]
fn count_note_sequence_clone() {
    #[cfg(test)]
    NOTE_SEQUENCE_CLONES.with(|clones| clones.set(clones.get() + 1));
}

/// 各音符に `edit` を施した新しい版を返す。 `edit` で値が変わる音符を含むフレーズだけ新しい `Arc` にする
/// (音符の元音源の範囲を変えない編集に限る)。 1 つも変わらなければ `None`。
/// 音符を変えるコマンドの共通の出口で、`edit` の後に `Note::settle_correction_hold` を通す (補正の保留の印の不変条件を保つ)。
///
/// `targets` が `NoteTargets::Only` のときは、どの音符も集合にないフレーズは、音符の列を複製せずに前の `Arc` をそのまま使う。
/// そのため `edit` は集合にない音符を変えてはならず、集合にない音符は補正の保留の印の不変条件を満たしていなければならない
/// (`edit` と `settle_correction_hold` を施しても変わらない)。 debug のビルドでは、飛ばしたフレーズの音符にこれらを写しに施して確かめる。
pub(crate) fn replace_notes(
    doc: &Document,
    id: TrackId,
    analysis: &VocalAnalysis,
    targets: NoteTargets<'_>,
    edit: impl Fn(&mut Note),
) -> Option<Document> {
    let mut changed = false;
    let phrases = analysis
        .phrases
        .iter()
        .map(|phrase| {
            if let NoteTargets::Only(set) = targets
                && !phrase.notes().iter().any(|note| set.contains(&note.id))
            {
                #[cfg(debug_assertions)]
                debug_assert_untouched(phrase, &edit);
                return Arc::clone(phrase);
            }
            count_note_sequence_clone();
            let mut notes = phrase.notes().to_vec();
            let mut phrase_changed = false;
            for note in &mut notes {
                let before = note.clone();
                edit(note);
                // 手で直した状態が変わって、補正の保留の印の不変条件が崩れたら、同じ編集で印を外す
                note.settle_correction_hold();
                if *note != before {
                    phrase_changed = true;
                }
            }
            if !phrase_changed {
                return Arc::clone(phrase);
            }
            changed = true;
            Arc::new(
                Phrase::new(notes)
                    .expect("音符の元音源の範囲は変えないので、フレーズの条件を満たす"),
            )
        })
        .collect();
    if !changed {
        return None;
    }
    doc.with_track_analysis(
        id,
        Some(VocalAnalysis {
            phrases,
            ..analysis.clone()
        }),
    )
}

/// `NoteTargets::Only` で飛ばしたフレーズの各音符に、`edit` と `settle_correction_hold` を写しに施して、値が変わらないことを確かめる
/// (debug のビルドだけ)。
#[cfg(debug_assertions)]
fn debug_assert_untouched(phrase: &Phrase, edit: &impl Fn(&mut Note)) {
    for note in phrase.notes() {
        let mut copy = note.clone();
        edit(&mut copy);
        copy.settle_correction_hold();
        debug_assert!(
            copy == *note,
            "NoteTargets::Only で飛ばしたフレーズの音符 {:?} が変わる。 edit が対象でない音符を変えたか、補正の保留の印の不変条件が崩れている",
            note.id
        );
    }
}

/// `-0.0` を `0.0` にする (0.0 と同じ値として扱う)。
fn normalize_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

/// 識別子 `id` のトラックに `edit` を施した新しい版を返す。 トラックがない、または変わらなければ `None`。
pub(crate) fn change(
    doc: &Document,
    id: TrackId,
    edit: impl FnOnce(&mut Track),
) -> Option<Document> {
    let old = doc.tracks().iter().find(|track| track.id == id)?;
    let mut new = (**old).clone();
    edit(&mut new);
    if new == **old {
        return None;
    }
    doc.with_track_replaced(new)
}

/// トラック `id` の解析結果を `analysis` に、手の対応の表を `matches` が返す表にした版。 そのトラックがなければ `None`。
fn replace_analysis_and_matches(
    doc: &Document,
    id: TrackId,
    analysis: VocalAnalysis,
    matches: impl FnOnce(&NoteMatches) -> NoteMatches,
) -> Option<Document> {
    let old = doc.tracks().iter().find(|track| track.id == id)?;
    let mut new = (**old).clone();
    new.note_matches = matches(&new.note_matches);
    new.analysis = Some(analysis);
    doc.with_track_replaced(new)
}

/// 開始位置補正を手で変える。 オリジナルのトラックは組の全部を動かす (`move_group`)。 ほかは、範囲に収めた後の値が
/// 今と同じなら何も変えない (`None`)。
/// 値が変わるときは、歌ってみたボーカルならそのトラックに、使うカラオケならすべての歌ってみたボーカルに手の印を付ける
/// (ボーカルとの位置の関係を手で決めたことになる)。
fn set_offset(
    doc: &Document,
    registry: &SourceRegistry,
    id: TrackId,
    samples: FrameOffset,
) -> Option<Document> {
    let limit = offset_limit(doc, registry, id)?;
    let target = doc.tracks().iter().find(|track| track.id == id)?;
    if let Some(group) = original_group(doc, registry, target) {
        return move_group(doc, registry, group, target, samples);
    }
    let samples = samples.clamp(FrameOffset(-limit.0), limit);
    if target.offset == samples {
        return None;
    }
    // 音符の時刻は開始位置補正を足す前の時刻なので、音符 (解析結果) は触らない
    let mut next = change(doc, id, |t| {
        t.offset = samples;
        t.offset_by_hand |= t.role == TrackRole::CoverVocal;
    })?;
    if doc.used_karaoke().is_some_and(|karaoke| karaoke.id == id) {
        let unmarked: Vec<TrackId> = next
            .tracks()
            .iter()
            .filter(|track| track.role == TrackRole::CoverVocal && !track.offset_by_hand)
            .map(|track| track.id)
            .collect();
        for vocal in unmarked {
            next = change(&next, vocal, |t| t.offset_by_hand = true)?;
        }
    }
    Some(next)
}

/// トラックのソースのフレーム数。 トラックがない、またはソースが登録簿になければ `None`。
fn track_frames(doc: &Document, registry: &SourceRegistry, id: TrackId) -> Option<FrameCount> {
    let track = doc.tracks().iter().find(|track| track.id == id)?;
    registry.get(&track.source).map(|source| source.frames)
}

/// トラックの開始位置補正の上限 (サンプル数)。 トラックがない、またはソースが登録簿になければ `None`。
fn offset_limit(doc: &Document, registry: &SourceRegistry, id: TrackId) -> Option<FrameOffset> {
    let track = doc.tracks().iter().find(|track| track.id == id)?;
    let source = registry.get(&track.source)?;
    Some(FrameOffset::limit(source.sample_rate))
}

/// フェードの長さを 0 以上 `frames` 以下にする。
fn clamp_fade(samples: i64, frames: FrameCount) -> FrameCount {
    FrameCount(u64::try_from(samples).map_or(0, |samples| samples.min(frames.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestRegistry, base_note, example_analysis, key_of, registry_with};
    use crate::{
        AutoPitchRecord, BeatResolution, KeyMode, Seconds, TempoOrigin, TempoSection,
        TempoSections, TimingRecord, TrackCorrection,
    };

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    const T1: TrackId = TrackId(1);

    /// ハッシュ 1 のソース (`rate` Hz、`frames` フレーム) を持つトラック 1 つ (識別子 1) の登録簿とドキュメント。
    fn setup(label: &str, rate: u32, frames: u64) -> (TestRegistry, Document) {
        let reg = registry_with(label, &[(1, rate, frames)]);
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        (reg, doc)
    }

    /// 適用した結果 (`None` ならアサーションで落とす)。
    fn applied(command: &Command, doc: &Document, reg: &TestRegistry) -> Document {
        let result = command.apply_to(doc, &reg.registry);
        assert!(result.is_some(), "{command:?} はドキュメントを変える");
        result.unwrap()
    }

    fn only_track(doc: &Document) -> Track {
        assert_eq!(doc.tracks().len(), 1);
        (*doc.tracks()[0]).clone()
    }

    fn volume_after(db: f64) -> f64 {
        let (reg, doc) = setup("volume", 48000, 10);
        let command = Command::SetVolume { track: T1, db };
        only_track(&applied(&command, &doc, &reg)).volume_db
    }

    fn pan_after(pan: f64) -> f64 {
        let (reg, doc) = setup("pan", 48000, 10);
        let command = Command::SetPan { track: T1, pan };
        only_track(&applied(&command, &doc, &reg)).pan
    }

    // ---- AddTrack ----

    #[test]
    fn add_track_appends_a_track_with_the_next_id_and_leaves_the_old_version_unchanged() {
        let reg = registry_with("add1", &[(7, 48000, 10)]);
        let old = Document::new();
        let command = Command::AddTrack {
            role: TrackRole::CoverVocal,
            source: hash(7),
            name: "song".to_string(),
        };
        let new = applied(&command, &old, &reg);
        assert_eq!(new.tracks().len(), 1);
        assert_eq!(new.tracks()[0].id, TrackId(1));
        assert_eq!(new.tracks()[0].role, TrackRole::CoverVocal);
        assert_eq!(new.tracks()[0].source, hash(7));
        assert_eq!(new.tracks()[0].name, "song");
        assert_eq!(new.next_track_id(), TrackId(2));
        assert!(old.tracks().is_empty());
        assert_eq!(old.next_track_id(), TrackId(1));
    }

    #[test]
    fn add_track_twice_appends_in_order() {
        let reg = registry_with("add2", &[(1, 48000, 10)]);
        let first = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: hash(1),
            name: "a".to_string(),
        };
        let second = Command::AddTrack {
            role: TrackRole::OriginalMix,
            source: hash(1),
            name: "b".to_string(),
        };
        let doc = applied(&second, &applied(&first, &Document::new(), &reg), &reg);
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(doc.tracks()[1].id, TrackId(2));
    }

    #[test]
    fn h13_c_add_track_with_an_unregistered_hash_is_none() {
        let (reg, doc) = setup("h13c", 48000, 10);
        let command = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: SourceHash([0; 32]),
            name: "ghost".to_string(),
        };
        assert_eq!(command.apply_to(&doc, &reg.registry), None);
        assert_eq!(doc.tracks().len(), 1);
    }

    #[test]
    fn add_track_with_an_empty_name_is_none() {
        let reg = registry_with("addempty", &[(1, 48000, 10)]);
        let command = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: hash(1),
            name: String::new(),
        };
        assert_eq!(command.apply_to(&Document::new(), &reg.registry), None);
    }

    // ---- RemoveTrack ----

    #[test]
    fn remove_track_drops_the_track() {
        let (reg, doc) = setup("remove", 48000, 10);
        let new = applied(&Command::RemoveTrack { track: T1 }, &doc, &reg);
        assert!(new.tracks().is_empty());
        assert_eq!(doc.tracks().len(), 1);
    }

    #[test]
    fn m4_removing_the_origin_karaoke_fixes_the_origin_at_its_offset_seconds() {
        let reg = registry_with("removeorigin", &[(1, 44100, 10)]);
        let doc = Document::new().with_track_added(TrackRole::Karaoke, hash(1), "k".to_string());
        let moved = applied(
            &Command::SetOffset {
                track: T1,
                samples: FrameOffset(22050),
            },
            &doc,
            &reg,
        );
        let new = applied(&Command::RemoveTrack { track: T1 }, &moved, &reg);
        // 22050 フレーム / 44100 Hz
        assert_eq!(new.tempo().origin, TempoOrigin::Fixed(Seconds(0.5)));
    }

    #[test]
    fn h13_b_remove_track_with_an_unknown_id_is_none() {
        let (reg, doc) = setup("h13b", 48000, 10);
        let command = Command::RemoveTrack { track: TrackId(2) };
        assert_eq!(command.apply_to(&doc, &reg.registry), None);
    }

    // ---- 範囲 (G2、G4、H17) ----

    #[test]
    fn g2_volume_outside_the_range_is_clamped_to_the_nearest_end() {
        assert_eq!(volume_after(-60.5), -60.0);
        assert_eq!(volume_after(6.5), 6.0);
        // 範囲の端と、その内側は変えない
        assert_eq!(volume_after(-60.0), -60.0);
        assert_eq!(volume_after(6.0), 6.0);
        assert_eq!(volume_after(-59.9), -59.9);
        assert_eq!(volume_after(5.9), 5.9);
    }

    #[test]
    fn g4_pan_outside_the_range_is_clamped_to_the_nearest_end() {
        assert_eq!(pan_after(1.5), 1.0);
        assert_eq!(pan_after(-1.5), -1.0);
        assert_eq!(pan_after(1.0), 1.0);
        assert_eq!(pan_after(-1.0), -1.0);
        assert_eq!(pan_after(0.99), 0.99);
        assert_eq!(pan_after(-0.99), -0.99);
    }

    fn fade_in_after(samples: i64) -> u64 {
        let (reg, doc) = setup("fade", 48000, 10);
        let command = Command::SetFadeIn { track: T1, samples };
        // 変わらない値 (0) を設定しても `None` にならないよう、先に 5 にしておく
        let base = applied(
            &Command::SetFadeIn {
                track: T1,
                samples: 5,
            },
            &doc,
            &reg,
        );
        only_track(&applied(&command, &base, &reg)).fade_in.0
    }

    #[test]
    fn h17_fade_in_is_clamped_between_zero_and_the_track_frames() {
        assert_eq!(fade_in_after(10), 10); // (a) 上限ちょうど
        assert_eq!(fade_in_after(11), 10); // (b) 上限にする
        assert_eq!(fade_in_after(0), 0); // (c)
        assert_eq!(fade_in_after(-1), 0); // (d) 下限にする
        assert_eq!(fade_in_after(9), 9);
        assert_eq!(fade_in_after(1), 1);
        assert_eq!(fade_in_after(i64::MAX), 10);
        assert_eq!(fade_in_after(i64::MIN), 0);
    }

    #[test]
    fn fade_out_is_clamped_between_zero_and_the_track_frames() {
        let (reg, doc) = setup("fadeout", 48000, 10);
        let base = applied(
            &Command::SetFadeOut {
                track: T1,
                samples: 5,
            },
            &doc,
            &reg,
        );
        let after = |samples: i64| {
            let command = Command::SetFadeOut { track: T1, samples };
            only_track(&applied(&command, &base, &reg)).fade_out.0
        };
        assert_eq!(after(10), 10);
        assert_eq!(after(11), 10);
        assert_eq!(after(0), 0);
        assert_eq!(after(-1), 0);
    }

    fn offset_after(rate: u32, samples: i64) -> i64 {
        let (reg, doc) = setup("offset", rate, 10);
        let command = Command::SetOffset {
            track: T1,
            samples: FrameOffset(samples),
        };
        only_track(&applied(&command, &doc, &reg)).offset.0
    }

    #[test]
    fn h17_offset_is_clamped_to_plus_minus_3600_seconds_of_samples() {
        assert_eq!(offset_after(48000, 172_800_000), 172_800_000); // (e) 上限ちょうど
        assert_eq!(offset_after(48000, 172_800_001), 172_800_000); // (f)
        assert_eq!(offset_after(48000, -172_800_000), -172_800_000); // (g) 下限ちょうど
        assert_eq!(offset_after(48000, -172_800_001), -172_800_000); // (h)
        assert_eq!(offset_after(48000, 441), 441);
        assert_eq!(offset_after(48000, -441), -441);
        // 上限はソースのサンプルレートで決まる
        assert_eq!(offset_after(44100, i64::MAX), 158_760_000);
        assert_eq!(offset_after(44100, i64::MIN), -158_760_000);
    }

    #[test]
    fn fade_and_offset_of_a_track_whose_source_is_not_registered_are_none() {
        // トラックのソース (ハッシュ 1) が登録簿にない
        let reg = registry_with("noreg", &[(2, 48000, 10)]);
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        for command in [
            Command::SetFadeIn {
                track: T1,
                samples: 3,
            },
            Command::SetFadeOut {
                track: T1,
                samples: 3,
            },
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(3),
            },
        ] {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    // ---- SetOffset と手の印 (f124 M9) ----

    /// 識別子の順に、歌ってみたボーカル、カラオケ (使うカラオケ)、歌ってみたボーカル、2 つ目のカラオケ、
    /// オリジナル楽曲、オリジナルボーカル、オリジナルカラオケ。
    const MARK_ROLES: [TrackRole; 7] = [
        TrackRole::CoverVocal,
        TrackRole::Karaoke,
        TrackRole::CoverVocal,
        TrackRole::Karaoke,
        TrackRole::OriginalMix,
        TrackRole::OriginalVocal,
        TrackRole::OriginalKaraoke,
    ];
    const VOCAL: TrackId = TrackId(1);
    const USED_KARAOKE: TrackId = TrackId(2);
    const OTHER_VOCAL: TrackId = TrackId(3);

    /// `MARK_ROLES` のトラックを持つドキュメント (ソースはすべて `source`)。
    fn mark_document(source: SourceHash) -> Document {
        MARK_ROLES.iter().fold(Document::new(), |doc, role| {
            doc.with_track_added(*role, source, "t".to_string())
        })
    }

    /// `mark_document` を持つ、履歴が空のセッション。 ソースは 48000 Hz。
    /// 戻り値は、分けて受けたときにセッション (メモリマップを持つ) が一時フォルダより先に解放される順。
    fn mark_session(label: &str) -> (crate::test_support::TempDir, crate::Session) {
        let tmp = crate::test_support::TempDir::new(label);
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        session.reset_for_test(mark_document(source));
        (tmp, session)
    }

    fn offset_of(track: TrackId, samples: i64) -> Command {
        Command::SetOffset {
            track,
            samples: FrameOffset(samples),
        }
    }

    /// トラックの順の、手の印。
    fn marks(doc: &Document) -> Vec<bool> {
        doc.tracks().iter().map(|t| t.offset_by_hand).collect()
    }

    /// トラックの順の、開始位置補正。
    fn offsets(doc: &Document) -> Vec<i64> {
        doc.tracks().iter().map(|t| t.offset.0).collect()
    }

    #[test]
    fn m9_a_vocal_offset_change_marks_only_that_vocal_and_one_undo_takes_both_back() {
        let (_tmp, mut session) = mark_session("m9-vocal");
        // 同じ値 (0) は何も変えない
        assert!(!session.apply(offset_of(VOCAL, 0)));
        assert_eq!(marks(session.document()), [false; 7]);
        assert_eq!(session.history_len(), 0);

        assert!(session.apply(offset_of(VOCAL, 1)));
        assert_eq!(offsets(session.document()), [1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            marks(session.document()),
            [true, false, false, false, false, false, false]
        );
        assert_eq!(session.history_len(), 1);

        assert!(session.undo());
        assert_eq!(offsets(session.document()), [0; 7]);
        assert_eq!(marks(session.document()), [false; 7]);
        assert_eq!(session.history_len(), 0);
    }

    #[test]
    fn m9_the_used_karaoke_offset_change_marks_every_cover_vocal_in_one_history() {
        let (_tmp, mut session) = mark_session("m9-karaoke");
        assert!(session.apply(offset_of(USED_KARAOKE, 1)));
        assert_eq!(offsets(session.document()), [0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(
            marks(session.document()),
            [true, false, true, false, false, false, false]
        );
        assert_eq!(session.history_len(), 1);

        assert!(session.undo());
        assert_eq!(offsets(session.document()), [0; 7]);
        assert_eq!(marks(session.document()), [false; 7]);
        assert_eq!(session.history_len(), 0);
    }

    #[test]
    fn m9_the_used_karaoke_offset_changes_when_some_or_all_vocals_are_already_marked() {
        let (_tmp, mut session) = mark_session("m9-marked");
        assert!(session.apply(offset_of(VOCAL, 1)));
        assert!(session.apply(offset_of(USED_KARAOKE, 1)));
        assert_eq!(offsets(session.document()), [1, 1, 0, 0, 0, 0, 0]);
        assert_eq!(
            marks(session.document()),
            [true, false, true, false, false, false, false]
        );

        assert!(session.apply(offset_of(USED_KARAOKE, 2)));
        assert_eq!(offsets(session.document()), [1, 2, 0, 0, 0, 0, 0]);
        assert_eq!(
            marks(session.document()),
            [true, false, true, false, false, false, false]
        );
        assert_eq!(session.history_len(), 3);
    }

    #[test]
    fn m9_the_other_karaoke_marks_nothing() {
        let reg = registry_with("m9-others", &[(1, 48000, 10)]);
        let doc = mark_document(hash(1));
        let new = applied(&offset_of(TrackId(4), 1), &doc, &reg);
        assert_eq!(marks(&new), [false; 7]);
    }

    #[test]
    fn m9_a_mark_stays_when_the_offset_returns_to_zero() {
        let reg = registry_with("m9-stays", &[(1, 48000, 10)]);
        let doc = mark_document(hash(1));
        let moved = applied(&offset_of(OTHER_VOCAL, 1), &doc, &reg);
        let back = applied(&offset_of(OTHER_VOCAL, 0), &moved, &reg);
        assert_eq!(offsets(&back), [0; 7]);
        assert_eq!(
            marks(&back),
            [false, false, true, false, false, false, false]
        );
    }

    #[test]
    fn m9_an_offset_held_at_the_end_of_the_range_marks_nothing() {
        let reg = registry_with("m9-limit", &[(1, 48000, 10)]);
        // 印のないまま、`track` の開始位置補正だけを `samples` にしたドキュメント
        let unmarked_at = |track: TrackId, samples: i64| {
            let doc = mark_document(hash(1));
            let mut moved = (**doc.tracks().iter().find(|t| t.id == track).unwrap()).clone();
            moved.offset = FrameOffset(samples);
            doc.with_track_replaced(moved).unwrap()
        };
        // 48000 Hz の上限は 3600 秒 = 172800000 サンプル
        for (track, end, beyond) in [
            (VOCAL, 172_800_000, 172_800_001),
            (VOCAL, -172_800_000, -172_800_001),
            (USED_KARAOKE, 172_800_000, 172_800_001),
        ] {
            assert_eq!(
                offset_of(track, beyond).apply_to(&unmarked_at(track, end), &reg.registry),
                None,
                "{track:?} {beyond}"
            );
        }
        // 端の 1 つ手前からは値が変わるので、印が付く
        let near = unmarked_at(VOCAL, 172_799_999);
        let at_end = applied(&offset_of(VOCAL, 172_800_001), &near, &reg);
        assert_eq!(offsets(&at_end)[0], 172_800_000);
        assert!(marks(&at_end)[0]);
    }

    // ---- 拒む値 (H11、H13) ----

    #[test]
    fn h11_non_finite_volume_and_pan_are_none() {
        let (reg, doc) = setup("h11", 48000, 10);
        for db in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let command = Command::SetVolume { track: T1, db };
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{db}");
        }
        for pan in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let command = Command::SetPan { track: T1, pan };
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{pan}");
        }
    }

    #[test]
    fn empty_name_is_none_and_non_empty_name_is_applied() {
        let (reg, doc) = setup("name", 48000, 10);
        let empty = Command::SetName {
            track: T1,
            name: String::new(),
        };
        assert_eq!(empty.apply_to(&doc, &reg.registry), None);
        let one = Command::SetName {
            track: T1,
            name: "b".to_string(),
        };
        assert_eq!(only_track(&applied(&one, &doc, &reg)).name, "b");
    }

    #[test]
    fn h13_a_every_setting_command_for_an_unknown_track_is_none() {
        let (reg, doc) = setup("h13a", 48000, 10);
        let ghost = TrackId(2);
        let commands = [
            Command::SetName {
                track: ghost,
                name: "x".to_string(),
            },
            Command::SetVolume {
                track: ghost,
                db: -6.0,
            },
            Command::SetPan {
                track: ghost,
                pan: 0.5,
            },
            Command::SetFadeIn {
                track: ghost,
                samples: 3,
            },
            Command::SetFadeOut {
                track: ghost,
                samples: 3,
            },
            Command::SetMute {
                track: ghost,
                on: true,
            },
            Command::SetSolo {
                track: ghost,
                on: true,
            },
            Command::SetVisible {
                track: ghost,
                visible: false,
            },
            Command::SetOffset {
                track: ghost,
                samples: FrameOffset(441),
            },
            Command::SetNoteCenters {
                track: ghost,
                centers: vec![(NoteId(1), Cents(6500.0))],
            },
            Command::ResetNoteCenters {
                track: ghost,
                notes: vec![NoteId(1)],
            },
            Command::SplitNote {
                track: ghost,
                note: NoteId(1),
                at: SourceFrame(2400),
                timings: None,
                quantizes: None,
                settled: Vec::new(),
            },
            Command::MoveNoteOnset {
                track: ghost,
                note: NoteId(1),
                at: SourceFrame(2400),
                timings: Vec::new(),
                quantizes: Vec::new(),
                settled: Vec::new(),
            },
            Command::MergeNotes {
                track: ghost,
                notes: vec![NoteId(1), NoteId(2)],
                timings: Vec::new(),
                quantizes: Vec::new(),
                settled: Vec::new(),
            },
            Command::SetNotesMuted {
                track: ghost,
                notes: vec![NoteId(1)],
                muted: true,
            },
            Command::SetNoteTimings {
                track: ghost,
                timings: vec![(NoteId(1), timing_span(0, 1))],
            },
            Command::ResetNoteTimings {
                track: ghost,
                notes: vec![NoteId(1)],
            },
            Command::ResetNotesToAnalysis {
                track: ghost,
                notes: vec![NoteId(1)],
                quantizes: Vec::new(),
            },
        ];
        for command in commands {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
        // 識別子 1 のトラックは既定のまま
        let track = only_track(&doc);
        assert_eq!(track.volume_db, 0.0);
        assert_eq!(track.offset, FrameOffset(0));
    }

    // ---- 同じ値は変えない / 各設定の適用 ----

    #[test]
    fn setting_the_current_value_is_none_for_every_setting() {
        let (reg, doc) = setup("same", 48000, 10);
        let commands = [
            Command::SetName {
                track: T1,
                name: "a".to_string(),
            },
            Command::SetVolume { track: T1, db: 0.0 },
            Command::SetPan {
                track: T1,
                pan: 0.0,
            },
            Command::SetFadeIn {
                track: T1,
                samples: 0,
            },
            Command::SetFadeOut {
                track: T1,
                samples: 0,
            },
            Command::SetMute {
                track: T1,
                on: false,
            },
            Command::SetSolo {
                track: T1,
                on: false,
            },
            Command::SetVisible {
                track: T1,
                visible: true,
            },
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(0),
            },
        ];
        for command in commands {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    #[test]
    fn a_value_clamped_to_the_current_value_is_none() {
        // 音量が上限の 6.0 のとき、6.5 は 6.0 に切り詰められて変わらない
        let (reg, doc) = setup("clampsame", 48000, 10);
        let at_max = applied(&Command::SetVolume { track: T1, db: 6.0 }, &doc, &reg);
        let over = Command::SetVolume { track: T1, db: 6.5 };
        assert_eq!(over.apply_to(&at_max, &reg.registry), None);
    }

    #[test]
    fn each_setting_command_changes_only_its_setting() {
        let (reg, doc) = setup("each", 48000, 10);
        let base = only_track(&doc);
        let cases: [(Command, Track); 9] = [
            (
                Command::SetName {
                    track: T1,
                    name: "b".to_string(),
                },
                Track {
                    name: "b".to_string(),
                    ..base.clone()
                },
            ),
            (
                Command::SetVolume {
                    track: T1,
                    db: -6.0,
                },
                Track {
                    volume_db: -6.0,
                    ..base.clone()
                },
            ),
            (
                Command::SetPan {
                    track: T1,
                    pan: 0.5,
                },
                Track {
                    pan: 0.5,
                    ..base.clone()
                },
            ),
            (
                Command::SetFadeIn {
                    track: T1,
                    samples: 4,
                },
                Track {
                    fade_in: FrameCount(4),
                    ..base.clone()
                },
            ),
            (
                Command::SetFadeOut {
                    track: T1,
                    samples: 4,
                },
                Track {
                    fade_out: FrameCount(4),
                    ..base.clone()
                },
            ),
            (
                Command::SetMute {
                    track: T1,
                    on: true,
                },
                Track {
                    mute: true,
                    ..base.clone()
                },
            ),
            (
                Command::SetSolo {
                    track: T1,
                    on: true,
                },
                Track {
                    solo: true,
                    ..base.clone()
                },
            ),
            (
                Command::SetVisible {
                    track: T1,
                    visible: false,
                },
                Track {
                    visible: false,
                    ..base.clone()
                },
            ),
            (
                Command::SetOffset {
                    track: T1,
                    samples: FrameOffset(441),
                },
                Track {
                    offset: FrameOffset(441),
                    offset_by_hand: true,
                    ..base.clone()
                },
            ),
        ];
        for (command, expected) in cases {
            let new = applied(&command, &doc, &reg);
            assert_eq!(only_track(&new), expected, "{command:?}");
            assert_eq!(new.next_track_id(), doc.next_track_id());
        }
    }

    #[test]
    fn a_setting_command_keeps_the_other_tracks_shared_and_the_old_version_unchanged() {
        let reg = registry_with("share", &[(1, 48000, 10)]);
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "a".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(1), "b".to_string());
        let command = Command::SetMute {
            track: TrackId(2),
            on: true,
        };
        let new = applied(&command, &doc, &reg);
        assert!(std::sync::Arc::ptr_eq(&doc.tracks()[0], &new.tracks()[0]));
        assert!(new.tracks()[1].mute);
        assert!(!doc.tracks()[1].mute);
    }

    // ---- -0.0 (H15 (o) のコマンドの部分) ----

    #[test]
    fn h15_o_negative_zero_is_the_same_as_zero_for_volume_and_pan() {
        let (reg, doc) = setup("h15o", 48000, 10);
        let volume = Command::SetVolume {
            track: T1,
            db: -0.0,
        };
        assert_eq!(volume.apply_to(&doc, &reg.registry), None);
        let pan = Command::SetPan {
            track: T1,
            pan: -0.0,
        };
        assert_eq!(pan.apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn negative_zero_is_stored_as_positive_zero() {
        let (reg, doc) = setup("negzero", 48000, 10);
        let louder = applied(
            &Command::SetVolume {
                track: T1,
                db: -6.0,
            },
            &doc,
            &reg,
        );
        let panned = applied(
            &Command::SetPan {
                track: T1,
                pan: 0.5,
            },
            &louder,
            &reg,
        );
        let volume = Command::SetVolume {
            track: T1,
            db: -0.0,
        };
        let pan = Command::SetPan {
            track: T1,
            pan: -0.0,
        };
        let after = applied(&pan, &applied(&volume, &panned, &reg), &reg);
        let track = only_track(&after);
        assert_eq!(track.volume_db.to_bits(), 0x0000_0000_0000_0000);
        assert_eq!(track.pan.to_bits(), 0x0000_0000_0000_0000);
    }

    #[test]
    fn a_tiny_negative_value_is_kept_as_is() {
        // -0.0 だけを 0.0 にする。 -1e-300 は 0.0 にしない
        assert_eq!(volume_after(-1e-300), -1e-300);
    }

    // ---- SetOffset と音符 (f029 V10) ----

    /// 解析結果 (2 つの音符) を持つ、48000 Hz・48000 フレームのソースのトラック 1 つの登録簿とドキュメント。
    fn vocal_setup(label: &str) -> (TestRegistry, Document) {
        let (reg, doc) = setup(label, 48000, 48000);
        let with_analysis = doc.with_track_analysis(T1, Some(example_analysis()));
        assert!(with_analysis.is_some());
        (reg, with_analysis.unwrap())
    }

    /// `(音符 1 の timing.base.start、音符 2 の timing.base.start、音符 2 の timing.manual.start)`。
    fn note_starts(doc: &Document) -> (i64, i64, i64) {
        let track = only_track(doc);
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some());
        let phrases = &analysis.unwrap().phrases;
        assert_eq!(phrases.len(), 2);
        let first = &phrases[0].notes()[0];
        let second = &phrases[1].notes()[0];
        assert!(second.timing.manual.is_some());
        (
            first.timing.base.start.0,
            second.timing.base.start.0,
            second.timing.manual.unwrap().start.0,
        )
    }

    /// 音符の `src` (音符 1 の開始と終了、音符 2 の開始と終了)。
    fn note_sources(doc: &Document) -> [u64; 4] {
        let track = only_track(doc);
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some());
        let phrases = &analysis.unwrap().phrases;
        let first = &phrases[0].notes()[0].src;
        let second = &phrases[1].notes()[0].src;
        [first.start.0, first.end.0, second.start.0, second.end.0]
    }

    fn set_offset(samples: i64) -> Command {
        Command::SetOffset {
            track: T1,
            samples: FrameOffset(samples),
        }
    }

    /// トラックの解析結果のフレーズの `Arc` の列。
    fn track_phrases(doc: &Document) -> Vec<Arc<Phrase>> {
        let analysis = only_track(doc).analysis;
        assert!(analysis.is_some());
        analysis.unwrap().phrases
    }

    #[test]
    fn set_offset_changes_the_offset_and_the_hand_mark_and_keeps_the_notes_and_the_phrase_arcs() {
        let (reg, doc) = vocal_setup("shift");
        let before = track_phrases(&doc);
        for (samples, expected_offset) in [(1000, 1000), (-500, -500)] {
            let new = applied(&set_offset(samples), &doc, &reg);
            assert_eq!(only_track(&new).offset, FrameOffset(expected_offset));
            assert_eq!(note_starts(&new), (4800, 14400, 14000));
            assert_eq!(note_sources(&new), [4800, 9600, 14400, 19200]);
            let after = track_phrases(&new);
            assert_eq!(after.len(), 2);
            for (old, new) in before.iter().zip(&after) {
                assert!(Arc::ptr_eq(old, new));
            }
        }
    }

    #[test]
    fn set_offset_to_the_same_value_makes_no_version() {
        let (reg, doc) = vocal_setup("shiftsame");
        assert_eq!(set_offset(0).apply_to(&doc, &reg.registry), None);
        let at_1000 = applied(&set_offset(1000), &doc, &reg);
        assert_eq!(set_offset(1000).apply_to(&at_1000, &reg.registry), None);
        let at_minus_500 = applied(&set_offset(-500), &doc, &reg);
        assert_eq!(
            set_offset(-500).apply_to(&at_minus_500, &reg.registry),
            None
        );
    }

    #[test]
    fn set_offset_of_a_track_without_analysis_changes_the_offset_and_the_hand_mark() {
        let (reg, doc) = setup("shiftplain", 48000, 48000);
        let new = applied(&set_offset(-500), &doc, &reg);
        assert_eq!(only_track(&new).offset, FrameOffset(-500));
        assert!(only_track(&new).analysis.is_none());
        let back = applied(&set_offset(0), &new, &reg);
        assert_eq!(only_track(&back).offset, FrameOffset(0));
    }

    #[test]
    fn set_offset_keeps_the_notes_through_repeated_changes() {
        let (reg, doc) = vocal_setup("shiftdiff");
        let before = track_phrases(&doc);
        let mut current = doc;
        for samples in [1000, 400, 0, -700] {
            current = applied(&set_offset(samples), &current, &reg);
            assert_eq!(only_track(&current).offset, FrameOffset(samples));
            assert_eq!(note_starts(&current), (4800, 14400, 14000));
            for (old, new) in before.iter().zip(&track_phrases(&current)) {
                assert!(Arc::ptr_eq(old, new));
            }
        }
    }

    #[test]
    fn set_offset_beyond_the_limit_clamps_the_offset_and_keeps_the_notes() {
        let (reg, doc) = vocal_setup("shiftclamp");
        // 上限は 172_800_000。 上限の外を指定すると上限に切り詰める
        let over = applied(&set_offset(172_900_000), &doc, &reg);
        assert_eq!(only_track(&over).offset, FrameOffset(172_800_000));
        assert_eq!(note_starts(&over), (4800, 14400, 14000));
        let under = applied(&set_offset(-172_900_000), &doc, &reg);
        assert_eq!(only_track(&under).offset, FrameOffset(-172_800_000));
        assert_eq!(note_starts(&under), (4800, 14400, 14000));
        // 上限の手前から上限の外を指定すると上限になる。 上限のときの同じ値は版を作らない
        let near = applied(&set_offset(172_799_000), &doc, &reg);
        let clamped = applied(&set_offset(172_900_000), &near, &reg);
        assert_eq!(only_track(&clamped).offset, FrameOffset(172_800_000));
        assert_eq!(note_starts(&clamped), (4800, 14400, 14000));
        assert_eq!(
            set_offset(172_900_000).apply_to(&clamped, &reg.registry),
            None
        );
    }

    #[test]
    fn apply_analysis_note_timing_ignores_the_track_offset() {
        // 解析結果を持たないトラックでも、新しい音符の時刻は `src` の始まりと長さで、開始位置補正
        // (1000、−500) を含まない
        let notes = vec![analyzed(5000, 9000), analyzed(15000, 16000)];
        let (reg, doc) = setup("applyoffset", 48000, 48000);
        let with_offset = applied(&set_offset(1000), &doc, &reg);
        let at_zero = applied(&apply_analysis(T1, hash(1), notes.clone()), &doc, &reg);
        let at_1000 = applied(
            &apply_analysis(T1, hash(1), notes.clone()),
            &with_offset,
            &reg,
        );
        let starts = |doc: &Document| -> Vec<(i64, u64)> {
            track_phrases(doc)
                .iter()
                .flat_map(|phrase| phrase.notes().to_vec())
                .map(|note| (note.timing.base.start.0, note.timing.base.len.0))
                .collect()
        };
        assert_eq!(starts(&at_zero), [(5000, 4000), (15000, 1000)]);
        assert_eq!(starts(&at_1000), [(5000, 4000), (15000, 1000)]);
        assert_eq!(only_track(&at_1000).offset, FrameOffset(1000));
        assert_eq!(note_ids(&at_1000), note_ids(&at_zero));
        assert_eq!(at_1000.auto_pitch(), at_zero.auto_pitch());
        let with_negative_offset = applied(&set_offset(-500), &doc, &reg);
        let at_minus_500 = applied(
            &apply_analysis(T1, hash(1), notes),
            &with_negative_offset,
            &reg,
        );
        assert_eq!(starts(&at_minus_500), [(5000, 4000), (15000, 1000)]);
        assert_eq!(only_track(&at_minus_500).offset, FrameOffset(-500));

        // 補正の記録を持つ解析結果から始める。 音符 1 は補正の値だけを持ち (手の値はない)、再解析で置き換わる
        let (reg, doc) = vocal_setup("applyrecord");
        let mut analysis = example_analysis();
        let mut notes = analysis.phrases[0].notes().to_vec();
        notes[0].center.auto = Some(Cents(6800.0));
        let phrase = Phrase::new(notes);
        assert!(phrase.is_some());
        analysis.phrases[0] = Arc::new(phrase.unwrap());
        let with_record = doc.with_track_analysis(T1, Some(analysis));
        assert!(with_record.is_some());
        // タイミングの記録は、解析し直しで変わらない
        let timing = TimingRecord::new(
            TempoSections::new(vec![TempoSection {
                start: None,
                bpm: 120.0,
                bar_start: Seconds(0.0),
                on_detected_beats: false,
            }])
            .expect("区切り"),
            BeatResolution::Eighth,
        );
        let doc = with_record.unwrap().with_auto_pitch(Some(AutoPitchRecord {
            tracks: [(
                T1,
                TrackCorrection {
                    key: Some(key_of(0, KeyMode::Major)),
                    timing: Some(timing.clone()),
                },
            )]
            .into(),
            reanalyzed: false,
        }));
        let with_offset = applied(&set_offset(1000), &doc, &reg);
        let command = apply_analysis(T1, hash(1), vec![analyzed(5000, 9000)]);
        let recorded_at_zero = applied(&command, &doc, &reg);
        let recorded_at_1000 = applied(&command, &with_offset, &reg);
        let expected = Some(AutoPitchRecord {
            tracks: [(
                T1,
                TrackCorrection {
                    key: Some(key_of(0, KeyMode::Major)),
                    timing: Some(timing.clone()),
                },
            )]
            .into(),
            reanalyzed: true,
        });
        assert_eq!(recorded_at_zero.auto_pitch(), expected.as_ref());
        assert_eq!(recorded_at_1000.auto_pitch(), expected.as_ref());
    }

    #[test]
    fn apply_analysis_keeps_the_kept_phrase_and_adds_the_new_notes_without_the_offset() {
        let (reg, doc) = vocal_setup("applykept");
        let doc = applied(&set_offset(1000), &doc, &reg);
        let old_phrases = track_phrases(&doc);
        let command = apply_analysis(
            T1,
            hash(1),
            vec![analyzed(5000, 9000), analyzed(15000, 16000)],
        );
        let new = applied(&command, &doc, &reg);
        let new_phrases = track_phrases(&new);
        // 音符 2 のフレーズは同じ Arc で残り、時刻は変わらない
        assert!(Arc::ptr_eq(&new_phrases[1], &old_phrases[1]));
        let kept = &new_phrases[1].notes()[0];
        assert_eq!(kept.timing.base.start.0, 14400);
        assert_eq!(kept.timing.manual.map(|span| span.start.0), Some(14000));
        // 新しい音符 (識別子 3) の時刻は `src` の始まりと長さで、開始位置補正を含まない
        let added = &new_phrases[0].notes()[0];
        assert_eq!(added.id, NoteId(3));
        assert_eq!(added.timing.base.start.0, 5000);
        assert_eq!(added.timing.base.len, FrameCount(4000));
    }

    // ---- ApplyAnalysis (f032) ----

    fn analyzed(start: u64, end: u64) -> AnalyzedNote {
        AnalyzedNote {
            src: vox_model::SourceRange {
                start: vox_model::SourceFrame(start),
                end: vox_model::SourceFrame(end),
            },
            center: vox_model::Cents(6000.0),
            confidence: 0.75,
            tags: std::collections::BTreeSet::new(),
        }
    }

    fn apply_analysis(track: TrackId, source: SourceHash, notes: Vec<AnalyzedNote>) -> Command {
        Command::ApplyAnalysis {
            track,
            source,
            frames: AnalysisHash([0xcd; 32]),
            notes,
        }
    }

    /// 全フレーズの音符の識別子。
    fn note_ids(doc: &Document) -> Vec<u64> {
        let track = only_track(doc);
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some());
        analysis
            .unwrap()
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter().map(|note| note.id.0))
            .collect()
    }

    #[test]
    fn apply_analysis_rejects_a_missing_track_or_a_different_source() {
        let (reg, doc) = setup("applyreject", 48000, 48000);
        let notes = vec![analyzed(0, 4800)];
        // ドキュメントにないトラック
        let ghost = apply_analysis(TrackId(2), hash(1), notes.clone());
        assert_eq!(ghost.apply_to(&doc, &reg.registry), None);
        // トラックのソース (ハッシュ 1) と違うソース
        let other = apply_analysis(T1, hash(2), notes.clone());
        assert_eq!(other.apply_to(&doc, &reg.registry), None);
        // 一致すれば、解析結果を置く
        let ok = apply_analysis(T1, hash(1), notes);
        let new = applied(&ok, &doc, &reg);
        assert_eq!(note_ids(&new), [1]);
        assert_eq!(
            only_track(&new).analysis.unwrap().frames,
            AnalysisHash([0xcd; 32])
        );
        assert!(only_track(&doc).analysis.is_none());
    }

    #[test]
    fn apply_analysis_to_a_source_missing_from_the_registry_is_none() {
        // トラックのソース (ハッシュ 1) が登録簿にない
        let reg = registry_with("applynoreg", &[(2, 48000, 48000)]);
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        let command = apply_analysis(T1, hash(1), vec![analyzed(0, 4800)]);
        assert_eq!(command.apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn apply_analysis_merges_against_the_current_version() {
        // vocal_setup の解析結果: 音符 1 (4800..9600、手で直していない)、音符 2 (14400..19200、手で直した)
        let (reg, doc) = vocal_setup("applymerge");
        let command = apply_analysis(
            T1,
            hash(1),
            vec![analyzed(5000, 9000), analyzed(15000, 16000)],
        );
        let new = applied(&command, &doc, &reg);
        let old_phrases = only_track(&doc).analysis.unwrap().phrases;
        let new_phrases = only_track(&new).analysis.unwrap().phrases;
        // 音符 2 のフレーズは同じ Arc で残り、重なる新しい音符 (15000..16000) は捨てる
        assert_eq!(new_phrases.len(), 2);
        assert!(std::sync::Arc::ptr_eq(&new_phrases[1], &old_phrases[1]));
        assert_eq!(note_ids(&new), [3, 2]);

        // 手で直していない版では、同じコマンドで何も残らない
        let mut plain_note2 = old_phrases[1].notes()[0].clone();
        plain_note2.center.manual = None;
        plain_note2.timing.manual = None;
        let plain = vox_model::Phrase::new(vec![plain_note2]);
        assert!(plain.is_some());
        let mut analysis = only_track(&doc).analysis.unwrap();
        analysis.phrases[1] = std::sync::Arc::new(plain.unwrap());
        let plain_doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(plain_doc.is_some());
        let replaced = applied(&command, &plain_doc.unwrap(), &reg);
        let replaced_phrases = only_track(&replaced).analysis.unwrap().phrases;
        assert_eq!(replaced_phrases.len(), 2);
        assert!(
            replaced_phrases
                .iter()
                .all(|phrase| !std::sync::Arc::ptr_eq(phrase, &old_phrases[1]))
        );
        assert_eq!(note_ids(&replaced), [3, 4]);
    }

    #[test]
    fn set_volume_does_not_touch_notes() {
        let (reg, doc) = vocal_setup("shiftvolume");
        let louder = applied(
            &Command::SetVolume {
                track: T1,
                db: -6.0,
            },
            &doc,
            &reg,
        );
        let before = only_track(&doc).analysis.unwrap();
        let after = only_track(&louder).analysis.unwrap();
        assert_eq!(before.phrases.len(), 2);
        for (old, new) in before.phrases.iter().zip(&after.phrases) {
            assert!(std::sync::Arc::ptr_eq(old, new));
        }
    }

    // ---- SetNoteCenters・ResetNoteCenters (f052 PM1・PM2) ----

    fn pm_note(id: u64, start: u64, end: u64, base: f64) -> Note {
        let basic = base_note(id, start, end);
        Note {
            center: vox_model::Layered {
                base: Cents(base),
                ..basic.center
            },
            confidence: 0.75,
            ..basic
        }
    }

    /// フレーズ 1 (音符 1・2。 `base` は 6000・6200) とフレーズ 2 (音符 3。 `base` は 6400) の解析結果。 音符のそれぞれに
    /// `edit` を当てる。
    #[track_caller]
    fn three_note_analysis(edit: impl Fn(&mut Note)) -> VocalAnalysis {
        let mut notes = [
            pm_note(1, 0, 4800, 6000.0),
            pm_note(2, 4800, 9600, 6200.0),
            pm_note(3, 14400, 19200, 6400.0),
        ];
        notes.iter_mut().for_each(edit);
        let [first, second, third] = notes;
        let phrase1 = Phrase::new(vec![first, second]);
        let phrase2 = Phrase::new(vec![third]);
        assert!(phrase1.is_some() && phrase2.is_some());
        VocalAnalysis {
            frames: AnalysisHash([0xab; 32]),
            phrases: vec![Arc::new(phrase1.unwrap()), Arc::new(phrase2.unwrap())],
            next_note_id: NoteId(4),
        }
    }

    /// `three_note_analysis` の音符に、中心音高の手動値を音符ごとに指定した解析結果。 指定のない音符は `None`。
    #[track_caller]
    fn pm_analysis(manual: &[(u64, f64)]) -> VocalAnalysis {
        three_note_analysis(|note| {
            if let Some((_, value)) = manual.iter().find(|(id, _)| *id == note.id.0) {
                note.center.manual = Some(Cents(*value));
            }
        })
    }

    /// 歌ってみたボーカル (トラック 1。 解析結果は `pm_analysis(manual)`) とカラオケ (トラック 2) のドキュメント。
    fn pm_setup(label: &str, manual: &[(u64, f64)]) -> (TestRegistry, Document) {
        let (reg, doc) = setup(label, 48000, 48000);
        let doc = doc.with_track_added(TrackRole::Karaoke, hash(1), "k".to_string());
        let doc = doc.with_track_analysis(T1, Some(pm_analysis(manual)));
        assert!(doc.is_some());
        (reg, doc.unwrap())
    }

    fn set_centers(centers: &[(u64, f64)]) -> Command {
        Command::SetNoteCenters {
            track: T1,
            centers: centers
                .iter()
                .map(|(id, value)| (NoteId(*id), Cents(*value)))
                .collect(),
        }
    }

    fn reset_centers(notes: &[u64]) -> Command {
        Command::ResetNoteCenters {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
        }
    }

    /// トラック 1 の音符 `id` の `center.manual`。
    #[track_caller]
    fn manual_of(doc: &Document, id: u64) -> Option<Cents> {
        note_of(doc, id).center.manual
    }

    /// トラック 1 のフレーズの `Arc` の列。
    fn phrase_arcs(doc: &Document) -> Vec<Arc<Phrase>> {
        let track = doc.tracks().iter().find(|track| track.id == T1);
        assert!(track.is_some());
        let analysis = track.unwrap().analysis.as_ref();
        assert!(analysis.is_some());
        analysis.unwrap().phrases.clone()
    }

    #[test]
    fn pm1_the_center_is_kept_within_1200_cents_and_clamped_beyond() {
        let (reg, doc) = pm_setup("pm1clamp", &[]);
        // 音符 1 の base は 6000。 上下 1200 の範囲は 4800..7200
        for (given, expected) in [
            (7200.0, 7200.0),
            (7201.0, 7200.0),
            (4800.0, 4800.0),
            (4799.0, 4800.0),
            (6500.0, 6500.0),
        ] {
            let new = applied(&set_centers(&[(1, given)]), &doc, &reg);
            assert_eq!(manual_of(&new, 1), Some(Cents(expected)), "{given}");
        }
        // 範囲の基準は、音符ごとの base (音符 2 の base は 6200 で、範囲は 5000..7400)
        let second = applied(&set_centers(&[(2, 4900.0), (3, 7700.0)]), &doc, &reg);
        assert_eq!(manual_of(&second, 2), Some(Cents(5000.0)));
        assert_eq!(manual_of(&second, 3), Some(Cents(7600.0)));
    }

    #[test]
    fn pm1_a_non_finite_value_an_unknown_note_or_track_changes_nothing() {
        let (reg, doc) = pm_setup("pm1none", &[]);
        let karaoke = TrackId(2);
        let none_of = |command: Command, target: &Document| {
            assert_eq!(command.apply_to(target, &reg.registry), None, "{command:?}");
        };
        // ほかの値が正しくても、1 つでも有限でなければ何も変えない
        none_of(set_centers(&[(1, 6500.0), (2, f64::NAN)]), &doc);
        none_of(set_centers(&[(1, f64::INFINITY)]), &doc);
        none_of(set_centers(&[(1, f64::NEG_INFINITY)]), &doc);
        // ない音符の識別子が 1 つでもあれば、何も変えない
        none_of(set_centers(&[(1, 6500.0), (99, 6500.0)]), &doc);
        // ないトラック
        none_of(
            Command::SetNoteCenters {
                track: TrackId(9),
                centers: vec![(NoteId(1), Cents(6500.0))],
            },
            &doc,
        );
        // カラオケのトラック (解析結果を持たせても受け付けない)
        let with_karaoke_analysis = doc.with_track_analysis(karaoke, Some(pm_analysis(&[])));
        assert!(with_karaoke_analysis.is_some());
        none_of(
            Command::SetNoteCenters {
                track: karaoke,
                centers: vec![(NoteId(1), Cents(6500.0))],
            },
            &with_karaoke_analysis.unwrap(),
        );
        // 解析結果のない歌ってみたボーカル
        let without_analysis = doc.with_track_analysis(T1, None);
        assert!(without_analysis.is_some());
        none_of(set_centers(&[(1, 6500.0)]), &without_analysis.unwrap());
    }

    #[test]
    fn pm1_the_same_value_is_none() {
        let (reg, doc) = pm_setup("pm1same", &[]);
        let at_7000 = applied(&set_centers(&[(1, 7000.0)]), &doc, &reg);
        assert_eq!(
            set_centers(&[(1, 7000.0)]).apply_to(&at_7000, &reg.registry),
            None
        );
        // 範囲の外の値は、範囲の端にしてから比べる (7500 は 7200 になり、すでに 7200 なら変わらない)
        let at_7200 = applied(&set_centers(&[(1, 7200.0)]), &doc, &reg);
        assert_eq!(
            set_centers(&[(1, 7500.0)]).apply_to(&at_7200, &reg.registry),
            None
        );
        // manual が None の音符に base と同じ値を与えると、manual が Some になる
        assert_eq!(manual_of(&doc, 1), None);
        let at_base = applied(&set_centers(&[(1, 6000.0)]), &doc, &reg);
        assert_eq!(manual_of(&at_base, 1), Some(Cents(6000.0)));
    }

    #[test]
    fn pm1_only_the_changed_phrase_gets_a_new_arc() {
        let (reg, doc) = pm_setup("pm1arc", &[]);
        let new = applied(&set_centers(&[(3, 6500.0)]), &doc, &reg);
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert_eq!(new_phrases.len(), 2);
        assert!(Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(!Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
        // ほかのトラックの Arc<Track> は同じ
        assert!(Arc::ptr_eq(&doc.tracks()[1], &new.tracks()[1]));
        // 音符 1 だけを変えると、フレーズ 1 だけが新しくなる
        let first = applied(&set_centers(&[(1, 6500.0)]), &doc, &reg);
        assert!(!Arc::ptr_eq(&old_phrases[0], &phrase_arcs(&first)[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &phrase_arcs(&first)[1]));
    }

    #[test]
    fn pm1_negative_zero_is_stored_as_zero() {
        let reg = registry_with("pm1zero", &[(1, 48000, 48000)]);
        let mut analysis = pm_analysis(&[]);
        let zero_note = pm_note(1, 0, 4800, 0.0);
        let phrase = Phrase::new(vec![zero_note]);
        assert!(phrase.is_some());
        analysis.phrases = vec![Arc::new(phrase.unwrap())];
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(doc.is_some());
        let new = set_centers(&[(1, -0.0)]).apply_to(&doc.unwrap(), &reg.registry);
        assert!(new.is_some());
        let stored = manual_of(&new.unwrap(), 1);
        assert!(stored.is_some());
        assert!(stored.unwrap().0.is_sign_positive());
    }

    #[test]
    fn pm1_set_note_centers_is_accepted_by_a_transaction() {
        let tmp = crate::test_support::TempDir::new("pm1tx");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(pm_analysis(&[])));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());

        assert!(session.begin_transaction());
        session.update_transaction(set_centers(&[(1, 6500.0)]));
        assert_eq!(
            manual_of(session.document(), 1),
            Some(Cents(6500.0)),
            "仮の版には反映する"
        );
        assert_eq!(manual_of(session.committed_document(), 1), None);
        // 元に戻すコマンドは、トランザクションが受けない
        let before = (**session.document()).clone();
        session.update_transaction(reset_centers(&[1]));
        assert_eq!(**session.document(), before);
        assert_eq!(manual_of(session.document(), 1), Some(Cents(6500.0)));
    }

    #[test]
    fn pm2_reset_clears_only_the_notes_with_manual() {
        let (reg, doc) = pm_setup("pm2reset", &[(1, 6500.0), (3, 6900.0)]);
        let new = applied(&reset_centers(&[1, 2, 3]), &doc, &reg);
        assert_eq!(manual_of(&new, 1), None);
        assert_eq!(manual_of(&new, 2), None);
        assert_eq!(manual_of(&new, 3), None);
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(!Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
        // 選んでいない音符の手動値は残る
        let only_first = applied(&reset_centers(&[1]), &doc, &reg);
        assert_eq!(manual_of(&only_first, 1), None);
        assert_eq!(manual_of(&only_first, 3), Some(Cents(6900.0)));
        assert!(Arc::ptr_eq(&old_phrases[1], &phrase_arcs(&only_first)[1]));
        // どの音符も manual を持たないときは None
        let (reg, plain) = pm_setup("pm2plain", &[]);
        assert_eq!(
            reset_centers(&[1, 2, 3]).apply_to(&plain, &reg.registry),
            None
        );
        // ない音符の識別子だけでも None
        assert_eq!(reset_centers(&[99]).apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn pm2_reset_with_an_unknown_note_changes_nothing() {
        let (reg, doc) = pm_setup("pm2unknown", &[(1, 6500.0), (3, 6900.0)]);
        // 手動値を持つ音符 1 があっても、ない音符 99 が混ざれば何も変えない
        assert_eq!(reset_centers(&[1, 99]).apply_to(&doc, &reg.registry), None);
        assert_eq!(reset_centers(&[99, 1]).apply_to(&doc, &reg.registry), None);
        // ない音符を除けば、音符 1 の手動値は消える
        let new = applied(&reset_centers(&[1]), &doc, &reg);
        assert_eq!(manual_of(&new, 1), None);
    }

    #[test]
    fn pm1_the_later_of_two_values_for_the_same_note_wins() {
        let (reg, doc) = pm_setup("pm1later", &[]);
        let new = applied(
            &set_centers(&[(1, 6100.0), (2, 6300.0), (1, 5900.0)]),
            &doc,
            &reg,
        );
        assert_eq!(manual_of(&new, 1), Some(Cents(5900.0)));
        assert_eq!(manual_of(&new, 2), Some(Cents(6300.0)));
        assert_eq!(manual_of(&new, 3), None);
        // ない音符が混ざれば何も変えない
        assert_eq!(
            set_centers(&[(1, 6100.0), (9, 6000.0)]).apply_to(&doc, &reg.registry),
            None
        );
        assert_eq!(
            set_centers(&[(1, f64::INFINITY)]).apply_to(&doc, &reg.registry),
            None
        );
    }

    #[test]
    fn pm2_reset_with_duplicated_ids_and_one_manual_note() {
        let (reg, doc) = pm_setup("pm2dup", &[(1, 6100.0), (3, 6900.0)]);
        let new = applied(&reset_centers(&[1, 1, 2]), &doc, &reg);
        assert_eq!(manual_of(&new, 1), None);
        // 選んでいない音符の手動値は残る
        assert_eq!(manual_of(&new, 3), Some(Cents(6900.0)));
        // 手動値を持つ音符が 0 個なら変わらない
        let (reg, plain) = pm_setup("pm2zero", &[]);
        assert_eq!(reset_centers(&[1, 2]).apply_to(&plain, &reg.registry), None);
    }

    // ---- 一括コマンドの計算量 (f089 B6) ----

    /// 1 つのフレーズに、識別子 1〜`count`、長さ 10 フレームで隙間なく並ぶ音符を持つ解析結果。
    /// `manual` が `Some` なら、全音符の中心音高の手動値をその値にする。
    fn bulk_analysis(count: u64, manual: Option<f64>) -> VocalAnalysis {
        let notes: Vec<Note> = (1..=count)
            .map(|id| {
                let mut note = pm_note(id, (id - 1) * 10, id * 10, 6000.0);
                note.center.manual = manual.map(Cents);
                note
            })
            .collect();
        sm_analysis(vec![notes], count + 1)
    }

    #[test]
    fn bulk_note_commands_visit_ids_in_proportion_to_the_sum() {
        let selected: Vec<NoteId> = (1..=1000).map(NoteId).collect();
        let (reg, plain) = sm_setup("bulk6", bulk_analysis(2000, None));
        let (manual_reg, with_manual) = sm_setup("bulk6manual", bulk_analysis(2000, Some(6100.0)));
        let mut timed = bulk_analysis(2000, None);
        for phrase in &mut timed.phrases {
            let mut notes = phrase.notes().to_vec();
            for note in &mut notes {
                note.timing.manual = Some(note.timing.base);
            }
            *phrase = Arc::new(Phrase::new(notes).unwrap());
        }
        let (timed_reg, with_timing) = sm_setup("bulk6timing", timed);
        let cases = [
            (
                "SetNoteScale",
                Command::SetNoteScale {
                    track: T1,
                    kind: NoteScaleKind::Modulation,
                    notes: selected.clone(),
                    scale: 0.5,
                },
                &plain,
                &reg,
            ),
            (
                "SetNotesMuted",
                Command::SetNotesMuted {
                    track: T1,
                    notes: selected.clone(),
                    muted: true,
                },
                &plain,
                &reg,
            ),
            (
                "SetNoteCenters",
                Command::SetNoteCenters {
                    track: T1,
                    centers: selected.iter().map(|id| (*id, Cents(6100.0))).collect(),
                },
                &plain,
                &reg,
            ),
            (
                "ResetNoteCenters",
                Command::ResetNoteCenters {
                    track: T1,
                    notes: selected.clone(),
                },
                &with_manual,
                &manual_reg,
            ),
            (
                "MergeNotes",
                Command::MergeNotes {
                    track: T1,
                    notes: selected.clone(),
                    timings: Vec::new(),
                    quantizes: Vec::new(),
                    settled: Vec::new(),
                },
                &plain,
                &reg,
            ),
            (
                "SetNoteTimings",
                Command::SetNoteTimings {
                    track: T1,
                    timings: selected
                        .iter()
                        .map(|id| (*id, timing_span(0, 10)))
                        .collect(),
                },
                &plain,
                &reg,
            ),
            (
                "ResetNoteTimings",
                Command::ResetNoteTimings {
                    track: T1,
                    notes: selected.clone(),
                },
                &with_timing,
                &timed_reg,
            ),
            (
                "ResetNotesToAnalysis",
                Command::ResetNotesToAnalysis {
                    track: T1,
                    notes: selected.clone(),
                    quantizes: Vec::new(),
                },
                &with_manual,
                &manual_reg,
            ),
        ];
        for (name, command, doc, reg) in cases {
            NOTE_ID_VISITS.with(|visits| visits.set(0));
            let applied = command.apply_to(doc, &reg.registry);
            let visits = NOTE_ID_VISITS.with(|visits| visits.get());
            assert!(applied.is_some(), "{name}");
            // 4 × (選んだ数 1000 + 全音符数 2000)。 積は 2,000,000。
            // 対象かの判定は 1 回の判定で 1 と数える。 判定が O(1) であることは `HashSet`/`HashMap` の型で保証する
            assert!(visits <= 12000, "{name}: 識別子を見た回数 {visits}");
        }
    }

    // ---- SplitNote・MergeNotes・SetNotesMuted (f053 SM1・SM5〜SM7・SM11) ----

    /// 音符の列 (フレーズごと) と `next_note_id` から作った解析結果。
    fn sm_analysis(phrases: Vec<Vec<Note>>, next: u64) -> VocalAnalysis {
        let phrases = phrases
            .into_iter()
            .map(|notes| {
                let phrase = Phrase::new(notes);
                assert!(phrase.is_some());
                Arc::new(phrase.unwrap())
            })
            .collect();
        VocalAnalysis {
            frames: AnalysisHash([0xab; 32]),
            phrases,
            next_note_id: NoteId(next),
        }
    }

    /// 歌ってみたボーカル (トラック 1。 解析結果は `analysis`) とカラオケ (トラック 2) のドキュメント。
    fn sm_setup(label: &str, analysis: VocalAnalysis) -> (TestRegistry, Document) {
        let (reg, doc) = setup(label, 48000, 48000);
        let doc = doc.with_track_added(TrackRole::Karaoke, hash(1), "k".to_string());
        let doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(doc.is_some());
        (reg, doc.unwrap())
    }

    /// 音符 1 (0..4800)・2 (4800..9600) がフレーズ 1、3 (14400..19200) がフレーズ 2、`next_note_id` = 4 の解析結果。
    fn sm_standard() -> VocalAnalysis {
        pm_analysis(&[])
    }

    #[track_caller]
    fn sm_analysis_of(doc: &Document) -> VocalAnalysis {
        let track = doc.tracks().iter().find(|track| track.id == T1);
        assert!(track.is_some());
        let analysis = track.unwrap().analysis.clone();
        assert!(analysis.is_some());
        analysis.unwrap()
    }

    /// フレーズごとの音符の識別子。
    fn sm_layout(doc: &Document) -> Vec<Vec<u64>> {
        sm_analysis_of(doc)
            .phrases
            .iter()
            .map(|phrase| phrase.notes().iter().map(|note| note.id.0).collect())
            .collect()
    }

    /// トラック 1 の音符 `id`。
    #[track_caller]
    fn note_of(doc: &Document, id: u64) -> Note {
        let found = sm_analysis_of(doc)
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .find(|note| note.id == NoteId(id));
        assert!(found.is_some(), "音符 {id}");
        found.unwrap()
    }

    fn range(start: u64, end: u64) -> vox_model::SourceRange {
        vox_model::SourceRange {
            start: vox_model::SourceFrame(start),
            end: vox_model::SourceFrame(end),
        }
    }

    fn span_of(start: u64, len: u64) -> vox_model::OutputSpan {
        vox_model::OutputSpan {
            start: vox_model::TrackFrame(start as i64),
            len: FrameCount(len),
        }
    }

    fn split(at: u64) -> Command {
        split_note(1, at)
    }

    fn split_note(note: u64, at: u64) -> Command {
        Command::SplitNote {
            track: T1,
            note: NoteId(note),
            at: SourceFrame(at),
            timings: None,
            quantizes: None,
            settled: Vec::new(),
        }
    }

    fn merge(notes: &[u64]) -> Command {
        Command::MergeNotes {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            timings: Vec::new(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        }
    }

    fn mute(notes: &[u64], muted: bool) -> Command {
        Command::SetNotesMuted {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            muted,
        }
    }

    /// 描いたカーブの区間 (点は (元音源時刻, 相対値))。
    fn curve_of(spans: &[&[(u64, f64)]], src: vox_model::SourceRange) -> vox_model::CurveOverride {
        let spans = spans
            .iter()
            .map(|points| {
                let span = vox_model::CurveSpan::new(
                    points
                        .iter()
                        .map(|(frame, cents)| (SourceFrame(*frame), Cents(*cents)))
                        .collect(),
                );
                assert!(span.is_some());
                span.unwrap()
            })
            .collect();
        let curve = vox_model::CurveOverride::new(spans, src);
        assert!(curve.is_some());
        curve.unwrap()
    }

    /// 音符の描いたカーブの、区間ごとの点。
    fn curve_points(note: &Note) -> Vec<Vec<(u64, f64)>> {
        note.curve_override
            .as_ref()
            .map(|curve| {
                curve
                    .spans()
                    .iter()
                    .map(|span| {
                        span.points()
                            .iter()
                            .map(|(frame, cents)| (frame.0, cents.0))
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 区間ごとの点の時刻が等しく、値の差が 1e-9 セント以下であること。
    #[track_caller]
    fn assert_curve_points(actual: &[Vec<(u64, f64)>], expected: &[&[(u64, f64)]]) {
        assert_eq!(actual.len(), expected.len(), "区間の数 {actual:?}");
        for (actual_span, expected_span) in actual.iter().zip(expected) {
            assert_eq!(actual_span.len(), expected_span.len(), "{actual_span:?}");
            for ((frame, cents), (expected_frame, expected_cents)) in
                actual_span.iter().zip(*expected_span)
            {
                assert_eq!(frame, expected_frame);
                assert!(
                    (cents - expected_cents).abs() <= 1e-9,
                    "{frame}: {cents} と {expected_cents}"
                );
            }
        }
    }

    #[test]
    fn sm1_split_note_makes_two_notes_with_the_original_values() {
        let mut analysis = sm_standard();
        let mut first = analysis.phrases[0].notes()[0].clone();
        first.center.manual = Some(Cents(6100.0));
        // 補正の値 (f061)。 分けた 2 つとも同じ値を持つ
        first.center.auto = Some(Cents(6020.0));
        first.modulation_scale.manual = Some(0.5);
        first.muted = true;
        first.tags = std::collections::BTreeSet::from([vox_model::ExpressionTag::Vibrato]);
        let second = analysis.phrases[0].notes()[1].clone();
        analysis.phrases[0] = Arc::new(Phrase::new(vec![first, second]).unwrap());
        let (reg, doc) = sm_setup("sm1split", analysis);
        let new = applied(&split(2400), &doc, &reg);

        assert_eq!(sm_layout(&new), vec![vec![1, 4, 2], vec![3]]);
        assert_eq!(sm_analysis_of(&new).next_note_id, NoteId(5));
        let front = note_of(&new, 1);
        let back = note_of(&new, 4);
        assert_eq!(front.src, range(0, 2400));
        assert_eq!(front.timing.base, span_of(0, 2400));
        assert_eq!(back.src, range(2400, 4800));
        assert_eq!(back.timing.base, span_of(2400, 2400));
        for note in [&front, &back] {
            assert_eq!(note.center.base, Cents(6000.0));
            assert_eq!(note.center.manual, Some(Cents(6100.0)));
            assert_eq!(note.center.auto, Some(Cents(6020.0)));
            assert_eq!(note.modulation_scale.manual, Some(0.5));
            assert_eq!(note.drift_scale.manual, None);
            assert_eq!(note.gain_db.manual, None);
            assert_eq!(note.confidence, 0.75);
            assert_eq!(
                note.tags,
                std::collections::BTreeSet::from([vox_model::ExpressionTag::Vibrato])
            );
            assert!(note.muted);
            assert!(note.boundaries_edited);
            assert_eq!(note.timing.manual, None);
            assert_eq!(note.curve_override, None);
        }
        // 分けた音符を含むフレーズだけ新しくなり、元のドキュメントは変わらない
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
        assert_eq!(sm_layout(&doc), vec![vec![1, 2], vec![3]]);
        assert_eq!(sm_analysis_of(&doc).next_note_id, NoteId(4));
    }

    #[test]
    fn sm1_split_at_the_edges_is_none() {
        let (reg, doc) = sm_setup("sm1edges", sm_standard());
        // 音符 1 は 0..4800
        assert_eq!(split(0).apply_to(&doc, &reg.registry), None);
        assert_eq!(split(4800).apply_to(&doc, &reg.registry), None);
        assert_eq!(split(5000).apply_to(&doc, &reg.registry), None);
        let near_start = applied(&split(1), &doc, &reg);
        assert_eq!(note_of(&near_start, 1).src, range(0, 1));
        assert_eq!(note_of(&near_start, 4).src, range(1, 4800));
        let near_end = applied(&split(4799), &doc, &reg);
        assert_eq!(note_of(&near_end, 1).src, range(0, 4799));
        assert_eq!(note_of(&near_end, 4).src, range(4799, 4800));
    }

    #[test]
    fn sm1_split_a_note_with_timing_manual_is_none() {
        let mut analysis = sm_standard();
        let mut first = analysis.phrases[0].notes()[0].clone();
        first.timing.manual = Some(span_of(10, 4800));
        let second = analysis.phrases[0].notes()[1].clone();
        analysis.phrases[0] = Arc::new(Phrase::new(vec![first, second]).unwrap());
        let (reg, doc) = sm_setup("sm1timing", analysis);
        assert_eq!(split(2400).apply_to(&doc, &reg.registry), None);
        // 音符 2 は手で変えていないので分けられる
        assert!(split_note(2, 7200).apply_to(&doc, &reg.registry).is_some());
    }

    #[test]
    fn sm1_split_moves_curve_points_to_each_side() {
        let mut analysis = sm_standard();
        let mut first = analysis.phrases[0].notes()[0].clone();
        first.curve_override = Some(curve_of(
            &[
                &[(500, 0.0), (600, 5.0)],
                &[(1000, 10.0), (3000, 30.0)],
                &[(3500, 1.0), (3600, 2.0)],
            ],
            first.src,
        ));
        let second = analysis.phrases[0].notes()[1].clone();
        analysis.phrases[0] = Arc::new(Phrase::new(vec![first, second]).unwrap());
        let (reg, doc) = sm_setup("sm1curve", analysis);
        let new = applied(&split(2000), &doc, &reg);

        assert_curve_points(
            &curve_points(&note_of(&new, 1)),
            &[&[(500, 0.0), (600, 5.0)], &[(1000, 10.0), (1999, 19.99)]],
        );
        assert_curve_points(
            &curve_points(&note_of(&new, 4)),
            &[&[(2000, 20.0), (3000, 30.0)], &[(3500, 1.0), (3600, 2.0)]],
        );
    }

    #[test]
    fn sm1_split_gives_a_curve_only_to_the_side_that_has_points() {
        let mut analysis = sm_standard();
        let mut first = analysis.phrases[0].notes()[0].clone();
        first.curve_override = Some(curve_of(&[&[(3000, 1.0), (3500, 2.0)]], first.src));
        let second = analysis.phrases[0].notes()[1].clone();
        analysis.phrases[0] = Arc::new(Phrase::new(vec![first, second]).unwrap());
        let (reg, doc) = sm_setup("sm1oneside", analysis);
        let new = applied(&split(2000), &doc, &reg);
        assert_eq!(note_of(&new, 1).curve_override, None);
        assert_curve_points(
            &curve_points(&note_of(&new, 4)),
            &[&[(3000, 1.0), (3500, 2.0)]],
        );
    }

    #[test]
    fn sm1_split_drops_a_side_left_with_one_point() {
        let mut analysis = sm_standard();
        let mut first = analysis.phrases[0].notes()[0].clone();
        first.curve_override = Some(curve_of(&[&[(1000, 0.0), (2000, 10.0)]], first.src));
        let second = analysis.phrases[0].notes()[1].clone();
        analysis.phrases[0] = Arc::new(Phrase::new(vec![first, second]).unwrap());
        let (reg, doc) = sm_setup("sm1onepoint", analysis);
        let new = applied(&split(1001), &doc, &reg);
        // 前: 加える位置 1000 に元の点があるので加えず、点が 1 つの区間は捨てる
        assert_eq!(note_of(&new, 1).curve_override, None);
        assert_curve_points(
            &curve_points(&note_of(&new, 4)),
            &[&[(1001, 0.01), (2000, 10.0)]],
        );
    }

    #[test]
    fn sm5_merge_three_adjacent_notes_takes_the_first_values() {
        let mut first = pm_note(1, 0, 4800, 6000.0);
        first.confidence = 0.9;
        first.tags = std::collections::BTreeSet::from([vox_model::ExpressionTag::Vibrato]);
        first.center.manual = Some(Cents(6100.0));
        // 補正の値 (f061)。 結合した音符は先頭の値を持つ
        first.center.auto = Some(Cents(6020.0));
        first.modulation_scale.manual = Some(0.5);
        first.drift_scale.manual = Some(0.25);
        first.gain_db.manual = Some(-3.0);
        first.muted = true;
        first.curve_override = Some(curve_of(&[&[(100, 1.0), (200, 2.0)]], first.src));
        let mut second = pm_note(2, 4800, 9600, 6200.0);
        second.confidence = 0.3;
        second.tags = std::collections::BTreeSet::from([vox_model::ExpressionTag::Scoop]);
        second.center.manual = Some(Cents(7000.0));
        second.center.auto = Some(Cents(6180.0));
        let mut third = pm_note(5, 9600, 12000, 6400.0);
        third.confidence = 0.6;
        let other = pm_note(3, 20000, 24000, 6400.0);
        let analysis = sm_analysis(vec![vec![first, second, third], vec![other]], 6);
        let (reg, doc) = sm_setup("sm5three", analysis);
        let new = applied(&merge(&[1, 2, 5]), &doc, &reg);

        assert_eq!(sm_layout(&new), vec![vec![1], vec![3]]);
        assert_eq!(sm_analysis_of(&new).next_note_id, NoteId(6));
        let merged = note_of(&new, 1);
        assert_eq!(merged.src, range(0, 12000));
        assert_eq!(merged.timing.base, span_of(0, 12000));
        assert_eq!(merged.center.base, Cents(6000.0));
        assert_eq!(merged.center.manual, Some(Cents(6100.0)));
        assert_eq!(merged.center.auto, Some(Cents(6020.0)));
        assert_eq!(merged.modulation_scale.manual, Some(0.5));
        assert_eq!(merged.drift_scale.manual, Some(0.25));
        assert_eq!(merged.gain_db.manual, Some(-3.0));
        assert!(merged.muted);
        assert_curve_points(&curve_points(&merged), &[&[(100, 1.0), (200, 2.0)]]);
        assert!(
            (merged.confidence - 0.6).abs() <= 1e-12,
            "{}",
            merged.confidence
        );
        assert_eq!(
            merged.tags,
            std::collections::BTreeSet::from([
                vox_model::ExpressionTag::Vibrato,
                vox_model::ExpressionTag::Scoop
            ])
        );
        assert!(merged.boundaries_edited);
        assert_eq!(merged.timing.manual, None);
        // 結合に関わらなかったフレーズの Arc は同じ
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[1], &phrase_arcs(&new)[1]));
    }

    #[test]
    fn sm5_merge_across_two_phrases_makes_one_phrase() {
        let analysis = sm_analysis(
            vec![
                vec![pm_note(1, 0, 4800, 6000.0), pm_note(2, 4800, 9600, 6200.0)],
                vec![
                    pm_note(3, 9600, 14400, 6400.0),
                    pm_note(4, 19200, 24000, 6400.0),
                ],
                vec![pm_note(5, 30000, 33600, 6400.0)],
            ],
            6,
        );
        let (reg, doc) = sm_setup("sm5phrases", analysis);
        let new = applied(&merge(&[2, 3]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1, 2, 4], vec![5]]);
        assert_eq!(note_of(&new, 2).src, range(4800, 14400));
        assert_eq!(note_of(&new, 2).timing.base, span_of(4800, 9600));
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[2], &phrase_arcs(&new)[1]));
        // 3 つの音符を選べば、3 つが 1 つになり、フレーズの残りの音符はそのまま残る
        let all_three = applied(&merge(&[1, 2, 3]), &doc, &reg);
        assert_eq!(sm_layout(&all_three), vec![vec![1, 4], vec![5]]);
        assert_eq!(note_of(&all_three, 1).src, range(0, 14400));
    }

    #[test]
    fn sm6_merge_with_a_one_frame_gap_is_none() {
        let with_gap = sm_analysis(
            vec![vec![
                pm_note(2, 4800, 9600, 6200.0),
                pm_note(3, 9601, 12000, 6400.0),
            ]],
            4,
        );
        let (reg, doc) = sm_setup("sm6gap", with_gap);
        assert_eq!(merge(&[2, 3]).apply_to(&doc, &reg.registry), None);
        let touching = sm_analysis(
            vec![vec![
                pm_note(2, 4800, 9600, 6200.0),
                pm_note(3, 9600, 12000, 6400.0),
            ]],
            4,
        );
        let (reg, doc) = sm_setup("sm6touch", touching);
        let new = applied(&merge(&[2, 3]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![2]]);
        assert_eq!(note_of(&new, 2).src, range(4800, 12000));
    }

    #[test]
    fn sm6_merge_skipping_an_unselected_note_is_none() {
        let analysis = sm_analysis(
            vec![vec![
                pm_note(1, 0, 4800, 6000.0),
                pm_note(2, 4800, 9600, 6200.0),
                pm_note(3, 9600, 14400, 6400.0),
            ]],
            4,
        );
        let (reg, doc) = sm_setup("sm6skip", analysis);
        assert_eq!(merge(&[1, 3]).apply_to(&doc, &reg.registry), None);
        // 1 つだけ選んでも、まとめる列はない
        assert_eq!(merge(&[2]).apply_to(&doc, &reg.registry), None);
        assert_eq!(merge(&[]).apply_to(&doc, &reg.registry), None);
        let new = applied(&merge(&[1, 2, 3]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1]]);
        // 順序や重複は結果に影響しない
        let shuffled = applied(&merge(&[3, 1, 2, 2]), &doc, &reg);
        assert_eq!(shuffled, new);
    }

    #[test]
    fn sm6_timing_manual_breaks_a_run() {
        let build = |manual_on: Option<u64>| {
            let notes = [(1, 0, 4800), (2, 4800, 9600), (3, 9600, 14400)]
                .into_iter()
                .map(|(id, start, end)| {
                    let mut note = pm_note(id, start, end, 6000.0);
                    if manual_on == Some(id) {
                        note.timing.manual = Some(span_of(start + 1, end - start));
                    }
                    note
                })
                .collect();
            sm_analysis(vec![notes], 4)
        };
        let (reg, doc) = sm_setup("sm6manual", build(Some(2)));
        assert_eq!(merge(&[1, 2, 3]).apply_to(&doc, &reg.registry), None);
        let (reg, doc) = sm_setup("sm6nomanual", build(None));
        let new = applied(&merge(&[1, 2, 3]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1]]);
        // 端の音符だけが持つなら、残りの 2 つはまとまる
        let (reg, doc) = sm_setup("sm6edge", build(Some(3)));
        let new = applied(&merge(&[1, 2, 3]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1, 3]]);
        assert_eq!(note_of(&new, 1).src, range(0, 9600));
        assert_eq!(note_of(&new, 3).timing.manual, Some(span_of(9601, 4800)));
    }

    #[test]
    fn sm1_split_and_merge_timing_ignores_the_track_offset() {
        let (reg, doc) = sm_setup("sm1offset", sm_standard());
        // 補正 0 のときの結果
        let split_at_zero = applied(&split(2400), &doc, &reg);
        assert_eq!(note_of(&split_at_zero, 1).timing.base, span_of(0, 2400));
        assert_eq!(note_of(&split_at_zero, 4).timing.base, span_of(2400, 2400));
        let merged_at_zero = applied(&merge(&[1, 2]), &doc, &reg);
        assert_eq!(note_of(&merged_at_zero, 1).timing.base, span_of(0, 9600));
        // 補正が正でも、できた音符の値は補正 0 のときと同じ
        let doc = applied(&set_offset(1000), &doc, &reg);
        let split_doc = applied(&split(2400), &doc, &reg);
        assert_eq!(note_of(&split_doc, 1).timing.base, span_of(0, 2400));
        assert_eq!(note_of(&split_doc, 4).timing.base, span_of(2400, 2400));
        let merged = applied(&merge(&[1, 2]), &doc, &reg);
        assert_eq!(note_of(&merged, 1).timing.base, span_of(0, 9600));
        // 補正が負でも同じ
        let doc = applied(&set_offset(-500), &doc, &reg);
        let split_doc = applied(&split(2400), &doc, &reg);
        assert_eq!(note_of(&split_doc, 1).timing.base, span_of(0, 2400));
        assert_eq!(note_of(&split_doc, 4).timing.base, span_of(2400, 2400));
        let merged = applied(&merge(&[1, 2]), &doc, &reg);
        assert_eq!(note_of(&merged, 1).timing.base, span_of(0, 9600));
    }

    #[test]
    fn sm_split_merge_and_draw_curve_of_a_source_missing_from_the_registry_are_none() {
        let (reg, doc) = sm_setup("smnoreg", sm_standard());
        // トラックのソース (ハッシュ 1) が登録簿にない
        let without_source = registry_with("smnoregempty", &[(2, 48000, 48000)]);
        for command in [
            split(2400),
            merge(&[1, 2]),
            draw(1, &[(1000, 6050.0), (2000, 6100.0)]),
        ] {
            assert_eq!(
                command.apply_to(&doc, &without_source.registry),
                None,
                "{command:?}"
            );
            // 音源が登録簿にあれば、同じドキュメントで同じ操作が効く
            assert!(
                command.apply_to(&doc, &reg.registry).is_some(),
                "{command:?}"
            );
        }
    }

    #[test]
    fn sm7_set_notes_muted_mutes_the_given_notes() {
        let (reg, doc) = sm_setup("sm7mute", sm_standard());
        let new = applied(&mute(&[1, 3], true), &doc, &reg);
        assert!(note_of(&new, 1).muted);
        assert!(!note_of(&new, 2).muted);
        assert!(note_of(&new, 3).muted);
        assert_eq!(sm_layout(&new), vec![vec![1, 2], vec![3]]);
        // 変わらないフレーズの Arc は同じ
        let only_third = applied(&mute(&[3], true), &doc, &reg);
        assert!(Arc::ptr_eq(
            &phrase_arcs(&doc)[0],
            &phrase_arcs(&only_third)[0]
        ));
        assert!(!Arc::ptr_eq(
            &phrase_arcs(&doc)[1],
            &phrase_arcs(&only_third)[1]
        ));
        // すでに無音の音符が混ざっていても、ほかの音符は変わる
        let mixed = applied(&mute(&[1, 2], true), &new, &reg);
        assert!(note_of(&mixed, 2).muted);
        // 解除する
        let unmuted = applied(&mute(&[1, 3], false), &new, &reg);
        assert!(!note_of(&unmuted, 1).muted);
        assert!(!note_of(&unmuted, 3).muted);
        assert_eq!(unmuted, doc);
    }

    #[test]
    fn sm7_set_notes_muted_with_no_change_is_none() {
        let (reg, doc) = sm_setup("sm7none", sm_standard());
        // 無音でない音符を解除しても変わらない
        assert_eq!(mute(&[1, 2, 3], false).apply_to(&doc, &reg.registry), None);
        let muted = applied(&mute(&[1], true), &doc, &reg);
        assert_eq!(mute(&[1], true).apply_to(&muted, &reg.registry), None);
        assert_eq!(mute(&[], true).apply_to(&doc, &reg.registry), None);
        // ない音符の識別子が混ざれば、ほかが正しくても何も変えない
        assert_eq!(mute(&[2, 99], true).apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn sm7_duplicated_ids_and_one_changed_note() {
        let (reg, doc) = sm_setup("sm7dup", sm_standard());
        let new = applied(&mute(&[2, 2], true), &doc, &reg);
        assert!(!note_of(&new, 1).muted);
        assert!(note_of(&new, 2).muted);
        assert!(!note_of(&new, 3).muted);
        // 変わる音符が 0 個
        assert_eq!(mute(&[2], true).apply_to(&new, &reg.registry), None);
        // ない識別子
        assert_eq!(mute(&[2, 9], false).apply_to(&new, &reg.registry), None);
    }

    #[test]
    fn sm_three_commands_are_not_accepted_by_a_transaction() {
        let tmp = crate::test_support::TempDir::new("smtx");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(sm_standard()));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());

        assert!(session.begin_transaction());
        let before = (**session.document()).clone();
        for command in [split(2400), merge(&[1, 2]), mute(&[1], true)] {
            session.update_transaction(command.clone());
            assert_eq!(**session.document(), before, "{command:?}");
        }
        for command in [split(2400), merge(&[1, 2]), mute(&[1], true)] {
            assert_eq!(command.setting_target(), None, "{command:?}");
        }
    }

    #[test]
    fn sm_unknown_track_note_or_karaoke_is_none() {
        let (reg, doc) = sm_setup("smunknown", sm_standard());
        let karaoke = TrackId(2);
        let none_of = |command: Command, target: &Document| {
            assert_eq!(command.apply_to(target, &reg.registry), None, "{command:?}");
        };
        let on_track = |track: TrackId| {
            [
                Command::SplitNote {
                    track,
                    note: NoteId(1),
                    at: SourceFrame(2400),
                    timings: None,
                    quantizes: None,
                    settled: Vec::new(),
                },
                Command::MergeNotes {
                    track,
                    notes: vec![NoteId(1), NoteId(2)],
                    timings: Vec::new(),
                    quantizes: Vec::new(),
                    settled: Vec::new(),
                },
                Command::SetNotesMuted {
                    track,
                    notes: vec![NoteId(1)],
                    muted: true,
                },
            ]
        };
        // ないトラック
        for command in on_track(TrackId(9)) {
            none_of(command, &doc);
        }
        // カラオケのトラック (解析結果を持たせても受け付けない)
        let with_karaoke_analysis = doc.with_track_analysis(karaoke, Some(sm_standard()));
        assert!(with_karaoke_analysis.is_some());
        let with_karaoke_analysis = with_karaoke_analysis.unwrap();
        for command in on_track(karaoke) {
            none_of(command, &with_karaoke_analysis);
        }
        // 解析結果のない歌ってみたボーカル
        let without_analysis = doc.with_track_analysis(T1, None);
        assert!(without_analysis.is_some());
        let without_analysis = without_analysis.unwrap();
        for command in on_track(T1) {
            none_of(command, &without_analysis);
        }
        // ない音符
        none_of(split_note(99, 2400), &doc);
        none_of(merge(&[1, 99]), &doc);
        none_of(merge(&[99, 1, 2]), &doc);
        none_of(mute(&[1, 99], true), &doc);
    }

    #[test]
    fn sm5_merge_handles_several_runs_at_once() {
        let analysis = sm_analysis(
            vec![
                vec![pm_note(1, 0, 4800, 6000.0), pm_note(2, 4800, 9600, 6200.0)],
                vec![pm_note(3, 20000, 24000, 6400.0)],
                vec![
                    pm_note(4, 30000, 34800, 6000.0),
                    pm_note(5, 34800, 39600, 6200.0),
                ],
            ],
            6,
        );
        let (reg, doc) = sm_setup("sm5runs", analysis);
        let new = applied(&merge(&[1, 2, 4, 5]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1], vec![3], vec![4]]);
        assert_eq!(note_of(&new, 1).src, range(0, 9600));
        assert_eq!(note_of(&new, 4).src, range(30000, 39600));
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[1], &phrase_arcs(&new)[1]));
        // 片方の列だけを選べば、もう片方は変わらない
        let one = applied(&merge(&[4, 5]), &doc, &reg);
        assert_eq!(sm_layout(&one), vec![vec![1, 2], vec![3], vec![4]]);
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[0], &phrase_arcs(&one)[0]));
    }

    /// 読み込んだソースを持つセッションに、歌ってみたボーカルのトラック (解析結果は `analysis`) だけのドキュメントを置く。
    fn sm_session(
        label: &str,
        analysis: VocalAnalysis,
    ) -> (crate::test_support::TempDir, crate::Session) {
        let tmp = crate::test_support::TempDir::new(label);
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());
        (tmp, session)
    }

    #[test]
    fn sm11_undo_and_redo_restore_ids_and_next_note_id() {
        // 結合は 2 つのフレーズにまたがる (フレーズの並びも元に戻る)
        let across = sm_analysis(
            vec![
                vec![pm_note(1, 0, 4800, 6000.0), pm_note(2, 4800, 9600, 6200.0)],
                vec![pm_note(3, 9600, 14400, 6400.0)],
            ],
            4,
        );
        let mut muted_analysis = sm_standard();
        let mut muted_note = muted_analysis.phrases[0].notes()[0].clone();
        muted_note.muted = true;
        let second = muted_analysis.phrases[0].notes()[1].clone();
        muted_analysis.phrases[0] = Arc::new(Phrase::new(vec![muted_note, second]).unwrap());
        let cases = [
            ("sm11split", sm_standard(), split(2400)),
            ("sm11merge", across, merge(&[2, 3])),
            ("sm11mute", sm_standard(), mute(&[1, 3], true)),
            ("sm11unmute", muted_analysis, mute(&[1], false)),
        ];
        for (label, analysis, command) in cases {
            let (_tmp, mut session) = sm_session(label, analysis);
            let before = (**session.document()).clone();
            assert!(session.apply(command.clone()), "{command:?}");
            let after = (**session.document()).clone();
            assert_ne!(after, before, "{command:?}");
            assert!(session.undo(), "{command:?}");
            assert_eq!(**session.document(), before, "{command:?} の Undo");
            assert_eq!(
                sm_analysis_of(session.document()).next_note_id,
                sm_analysis_of(&before).next_note_id
            );
            assert!(!session.undo(), "履歴は 1 段だけ増える: {command:?}");
            assert!(session.redo(), "{command:?}");
            assert_eq!(**session.document(), after, "{command:?} の Redo");
        }
    }

    #[test]
    fn sm5_one_application_of_several_runs_is_one_history_step() {
        let analysis = sm_analysis(
            vec![
                vec![pm_note(1, 0, 4800, 6000.0), pm_note(2, 4800, 9600, 6200.0)],
                vec![pm_note(3, 20000, 24000, 6400.0)],
                vec![
                    pm_note(4, 30000, 34800, 6000.0),
                    pm_note(5, 34800, 39600, 6200.0),
                ],
            ],
            6,
        );
        let (_tmp, mut session) = sm_session("sm5step", analysis);
        let before = (**session.document()).clone();
        assert!(session.apply(merge(&[1, 2, 4, 5])));
        assert_eq!(
            sm_layout(session.document()),
            vec![vec![1], vec![3], vec![4]]
        );
        assert!(session.undo());
        assert_eq!(**session.document(), before);
        assert!(!session.undo());
    }

    #[test]
    fn sm5_merge_with_duplicated_ids_is_the_same_as_once() {
        let (reg, doc) = sm_setup("sm5dup", sm_standard());
        let new = applied(&merge(&[1, 2, 2, 1]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1], vec![3]]);
        // ない識別子
        assert_eq!(merge(&[1, 2, 9]).apply_to(&doc, &reg.registry), None);
        // まとめる列が 0 個 (音符 1 と 3 は接していない)
        assert_eq!(merge(&[1, 3]).apply_to(&doc, &reg.registry), None);
    }

    // ---- 書く値を持つ SplitNote・MergeNotes (f120) ----

    fn split_with(note: u64, at: u64, timings: [vox_model::OutputSpan; 2]) -> Command {
        Command::SplitNote {
            track: T1,
            note: NoteId(note),
            at: SourceFrame(at),
            timings: Some(timings),
            quantizes: None,
            settled: Vec::new(),
        }
    }

    fn merge_with(notes: &[u64], timings: &[(u64, vox_model::OutputSpan)]) -> Command {
        Command::MergeNotes {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            timings: timings
                .iter()
                .map(|(id, span)| (NoteId(*id), *span))
                .collect(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        }
    }

    /// 接して並ぶ音符の列 (識別子、元音源の始まりと終わり、手の値を持つか) を 1 つのフレーズにする。
    fn timed_phrase(notes: &[(u64, u64, u64, bool)]) -> Vec<Note> {
        notes
            .iter()
            .map(|&(id, start, end, manual)| {
                let mut note = pm_note(id, start, end, 6000.0);
                if manual {
                    note.timing.manual = Some(span_of(start + 1, end - start));
                }
                note
            })
            .collect()
    }

    #[test]
    fn m_split_writes_the_given_timings() {
        // 値のほかの引き継ぎを確かめるため、手で直した値を持つ音符を分ける
        let build = |manual: Option<vox_model::OutputSpan>| {
            let mut analysis = sm_standard();
            let mut first = analysis.phrases[0].notes()[0].clone();
            first.center.manual = Some(Cents(6100.0));
            first.modulation_scale.manual = Some(0.5);
            first.muted = true;
            first.timing.manual = manual;
            first.curve_override = Some(curve_of(&[&[(500, 0.0), (3000, 25.0)]], first.src));
            let second = analysis.phrases[0].notes()[1].clone();
            analysis.phrases[0] = Arc::new(Phrase::new(vec![first, second]).unwrap());
            analysis
        };
        let timings = [span_of(100, 150), span_of(250, 250)];

        // 値を渡さない分割の結果 (手の値を持たない音符) に、渡した値だけを足したものと一致する
        let (reg, plain) = sm_setup("msplitplain", build(None));
        let mut expected = sm_analysis_of(&applied(&split(2400), &plain, &reg));
        let mut notes = expected.phrases[0].notes().to_vec();
        notes[0].timing.manual = Some(timings[0]);
        notes[1].timing.manual = Some(timings[1]);
        expected.phrases[0] = Arc::new(Phrase::new(notes).unwrap());

        let (reg, doc) = sm_setup("msplitmanual", build(Some(span_of(100, 400))));
        let new = applied(&split_with(1, 2400, timings), &doc, &reg);
        assert_eq!(sm_analysis_of(&new), expected);
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[1], &phrase_arcs(&new)[1]));

        // 手の値を持たない音符にも、渡した値を書く
        let (reg, doc) = sm_setup("msplitauto", build(None));
        let new = applied(&split_with(1, 2400, timings), &doc, &reg);
        assert_eq!(sm_analysis_of(&new), expected);
    }

    #[test]
    fn m_split_with_an_empty_timing_changes_nothing() {
        let (reg, doc) = sm_setup("msplitempty", sm_standard());
        let empty_front = split_with(1, 2400, [span_of(0, 0), span_of(2400, 2400)]);
        assert_eq!(empty_front.apply_to(&doc, &reg.registry), None);
        let empty_back = split_with(1, 2400, [span_of(0, 2400), span_of(2400, 0)]);
        assert_eq!(empty_back.apply_to(&doc, &reg.registry), None);
        // 長さ 1 は書ける
        let shortest = split_with(1, 2400, [span_of(0, 1), span_of(1, 1)]);
        assert!(shortest.apply_to(&doc, &reg.registry).is_some());
        // 値を渡しても、分ける位置が音符の内側でなければ分けない
        let at_the_edge = split_with(1, 4800, [span_of(0, 2400), span_of(2400, 2400)]);
        assert_eq!(at_the_edge.apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn m_merge_with_a_timing_joins_a_run_across_manual_notes() {
        let cases = [
            ("mmergemid", [false, true, false]),
            ("mmergehead", [true, false, false]),
            ("mmergetail", [false, false, true]),
        ];
        for (label, manual) in cases {
            let analysis = sm_analysis(
                vec![timed_phrase(&[
                    (1, 0, 4800, manual[0]),
                    (2, 4800, 9600, manual[1]),
                    (3, 9600, 14400, manual[2]),
                ])],
                4,
            );
            let (reg, doc) = sm_setup(label, analysis);
            let value = span_of(10, 14000);
            let new = applied(&merge_with(&[1, 2, 3], &[(1, value)]), &doc, &reg);
            assert_eq!(sm_layout(&new), vec![vec![1]], "{label}");
            let merged = note_of(&new, 1);
            assert_eq!(merged.src, range(0, 14400), "{label}");
            assert_eq!(merged.timing.base, span_of(0, 14400), "{label}");
            assert_eq!(merged.timing.manual, Some(value), "{label}");
        }

        // 値を渡さなければ、手の値を持つ音符で列が切れて、まとめる列が残らない
        let analysis = sm_analysis(
            vec![timed_phrase(&[
                (1, 0, 4800, false),
                (2, 4800, 9600, true),
                (3, 9600, 14400, false),
            ])],
            4,
        );
        let (reg, doc) = sm_setup("mmergenovalue", analysis);
        assert_eq!(merge(&[1, 2, 3]).apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn m_merge_mixes_runs_with_and_without_timings() {
        let analysis = sm_analysis(
            vec![
                // 値を渡す列は 2 つのフレーズにまたがる
                timed_phrase(&[(1, 0, 4800, false), (2, 4800, 9600, true)]),
                timed_phrase(&[(3, 9600, 14400, false)]),
                // 値を渡さない列
                timed_phrase(&[(4, 20000, 24000, false), (5, 24000, 28000, false)]),
                // 値を渡さない列は、手の値を持つ音符 7 の後ろの 2 つだけがまとまる
                timed_phrase(&[
                    (6, 30000, 31000, false),
                    (7, 31000, 32000, true),
                    (8, 32000, 33000, false),
                    (9, 33000, 34000, false),
                ]),
                timed_phrase(&[(10, 40000, 44000, false)]),
            ],
            11,
        );
        let (reg, doc) = sm_setup("mmergemix", analysis);
        let value = span_of(5, 14000);
        let command = merge_with(&[1, 2, 3, 4, 5, 6, 7, 8, 9], &[(1, value)]);
        let new = applied(&command, &doc, &reg);
        assert_eq!(
            sm_layout(&new),
            vec![vec![1], vec![4], vec![6, 7, 8], vec![10]]
        );
        assert_eq!(note_of(&new, 1).src, range(0, 14400));
        assert_eq!(note_of(&new, 1).timing.manual, Some(value));
        assert_eq!(note_of(&new, 4).src, range(20000, 28000));
        assert_eq!(note_of(&new, 4).timing.manual, None);
        assert_eq!(note_of(&new, 7).timing.manual, Some(span_of(31001, 1000)));
        assert_eq!(note_of(&new, 8).src, range(32000, 34000));
        assert_eq!(note_of(&new, 8).timing.manual, None);
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[4], &phrase_arcs(&new)[3]));
    }

    #[test]
    fn m_merge_with_a_timing_for_a_note_that_does_not_head_a_run_changes_nothing() {
        // 値を無視すればまとまる選択にする
        let analysis = sm_analysis(
            vec![timed_phrase(&[
                (1, 0, 4800, false),
                (2, 4800, 9600, false),
                (3, 9600, 14400, false),
                (4, 20000, 24000, false),
            ])],
            5,
        );
        let (reg, doc) = sm_setup("mmergebad", analysis);
        let value = span_of(0, 14400);
        let cases: [(&str, &[(u64, vox_model::OutputSpan)]); 7] = [
            ("列の 2 番目", &[(2, value)]),
            ("列の最後", &[(3, value)]),
            ("選んでいない音符", &[(4, value)]),
            ("ない音符", &[(99, value)]),
            ("長さ 0", &[(1, span_of(0, 0))]),
            ("同じ識別子の重複", &[(1, value), (1, value)]),
            ("正しい値と、先頭でない識別子", &[(1, value), (2, value)]),
        ];
        for (name, timings) in cases {
            let command = merge_with(&[1, 2, 3], timings);
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{name}");
        }
        // 正しい値だけならまとまる
        let new = applied(&merge_with(&[1, 2, 3], &[(1, value)]), &doc, &reg);
        assert_eq!(sm_layout(&new), vec![vec![1, 4]]);
    }

    // ---- SetNoteScale (f054 VA1・VA2・VA6) ----

    /// `three_note_analysis` の音符に、揺れとふらつきの倍率の手動値を音符ごとに指定した解析結果。 指定のない音符は
    /// `None`。
    #[track_caller]
    fn sc_analysis(modulation: &[(u64, f64)], drift: &[(u64, f64)]) -> VocalAnalysis {
        three_note_analysis(|note| {
            if let Some((_, value)) = modulation.iter().find(|(id, _)| *id == note.id.0) {
                note.modulation_scale.manual = Some(*value);
            }
            if let Some((_, value)) = drift.iter().find(|(id, _)| *id == note.id.0) {
                note.drift_scale.manual = Some(*value);
            }
        })
    }

    /// 歌ってみたボーカル (トラック 1。 解析結果は `sc_analysis(modulation, drift)`) とカラオケ (トラック 2) のドキュメント。
    fn sc_setup(
        label: &str,
        modulation: &[(u64, f64)],
        drift: &[(u64, f64)],
    ) -> (TestRegistry, Document) {
        let (reg, doc) = setup(label, 48000, 48000);
        let doc = doc.with_track_added(TrackRole::Karaoke, hash(1), "k".to_string());
        let doc = doc.with_track_analysis(T1, Some(sc_analysis(modulation, drift)));
        assert!(doc.is_some());
        (reg, doc.unwrap())
    }

    fn set_scale(kind: NoteScaleKind, notes: &[u64], scale: f64) -> Command {
        Command::SetNoteScale {
            track: T1,
            kind,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            scale,
        }
    }

    #[track_caller]
    fn modulation_manual(doc: &Document, id: u64) -> Option<f64> {
        note_of(doc, id).modulation_scale.manual
    }

    #[track_caller]
    fn drift_manual(doc: &Document, id: u64) -> Option<f64> {
        note_of(doc, id).drift_scale.manual
    }

    #[test]
    fn va1_scale_is_clamped_and_one_clears_manual() {
        let (reg, doc) = sc_setup("va1clamp", &[], &[]);
        for (given, expected) in [
            (0.0, Some(0.0)),
            (-0.01, Some(0.0)),
            (2.0, Some(2.0)),
            (2.01, Some(2.0)),
            (1.5, Some(1.5)),
        ] {
            let new = applied(
                &set_scale(NoteScaleKind::Modulation, &[1], given),
                &doc,
                &reg,
            );
            assert_eq!(modulation_manual(&new, 1), expected, "入力 {given}");
        }
        // 1.0 は manual を None に戻す。 先に 1.5 にしておく
        let raised = applied(&set_scale(NoteScaleKind::Modulation, &[1], 1.5), &doc, &reg);
        assert_eq!(modulation_manual(&raised, 1), Some(1.5));
        let back = applied(
            &set_scale(NoteScaleKind::Modulation, &[1], 1.0),
            &raised,
            &reg,
        );
        assert_eq!(modulation_manual(&back, 1), None);
        // 1.0 のすぐ外側は manual に持つ
        let near = applied(
            &set_scale(NoteScaleKind::Modulation, &[1], 1.01),
            &doc,
            &reg,
        );
        assert_eq!(modulation_manual(&near, 1), Some(1.01));
        let below = applied(
            &set_scale(NoteScaleKind::Modulation, &[1], 0.99),
            &doc,
            &reg,
        );
        assert_eq!(modulation_manual(&below, 1), Some(0.99));
        // ふらつきも同じに寄せる
        let drift = applied(&set_scale(NoteScaleKind::Drift, &[1], 2.01), &doc, &reg);
        assert_eq!(drift_manual(&drift, 1), Some(2.0));
        let drift = applied(&set_scale(NoteScaleKind::Drift, &[1], -0.01), &doc, &reg);
        assert_eq!(drift_manual(&drift, 1), Some(0.0));
    }

    #[test]
    fn va1_negative_zero_is_stored_as_zero() {
        let (reg, doc) = sc_setup("va1negzero", &[], &[]);
        for kind in [NoteScaleKind::Modulation, NoteScaleKind::Drift] {
            let new = applied(&set_scale(kind, &[1], -0.0), &doc, &reg);
            let note = note_of(&new, 1);
            let layered = match kind {
                NoteScaleKind::Modulation => note.modulation_scale,
                NoteScaleKind::Drift => note.drift_scale,
            };
            assert_eq!(layered.manual, Some(0.0));
            assert!(!layered.manual.unwrap().is_sign_negative());
        }
    }

    #[test]
    fn va1_only_the_given_kind_changes() {
        let (reg, doc) = sc_setup("va1kind", &[], &[]);
        let modulated = applied(&set_scale(NoteScaleKind::Modulation, &[1], 0.5), &doc, &reg);
        assert_eq!(modulation_manual(&modulated, 1), Some(0.5));
        assert_eq!(drift_manual(&modulated, 1), None);
        let drifted = applied(&set_scale(NoteScaleKind::Drift, &[1], 0.5), &doc, &reg);
        assert_eq!(drift_manual(&drifted, 1), Some(0.5));
        assert_eq!(modulation_manual(&drifted, 1), None);
        // 揺れを変えたフレーズで、ふらつきの手動値は保たれる (音符 1 も、同じフレーズの音符 2 も)
        let (reg, doc) = sc_setup("va1keep", &[(2, 1.3)], &[(1, 0.4), (2, 1.7)]);
        let new = applied(&set_scale(NoteScaleKind::Modulation, &[1], 0.5), &doc, &reg);
        assert_eq!(modulation_manual(&new, 1), Some(0.5));
        assert_eq!(modulation_manual(&new, 2), Some(1.3));
        assert_eq!(drift_manual(&new, 1), Some(0.4));
        assert_eq!(drift_manual(&new, 2), Some(1.7));
        // ふらつきを変えたときの、揺れの手動値
        let new = applied(&set_scale(NoteScaleKind::Drift, &[2], 0.9), &doc, &reg);
        assert_eq!(drift_manual(&new, 2), Some(0.9));
        assert_eq!(drift_manual(&new, 1), Some(0.4));
        assert_eq!(modulation_manual(&new, 2), Some(1.3));
    }

    #[test]
    fn va1_rejects_non_finite_and_unknown_notes() {
        let (reg, doc) = sc_setup("va1reject", &[], &[]);
        let none = |command: Command| command.apply_to(&doc, &reg.registry);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(none(set_scale(NoteScaleKind::Modulation, &[1], bad)), None);
            assert_eq!(none(set_scale(NoteScaleKind::Drift, &[1], bad)), None);
        }
        // ない音符が 1 つでも混ざれば、あるほうの音符も変えない
        assert_eq!(
            none(set_scale(NoteScaleKind::Modulation, &[1, 99], 0.5)),
            None
        );
        assert_eq!(none(set_scale(NoteScaleKind::Drift, &[99, 1], 0.5)), None);
        // ないトラック
        let missing = Command::SetNoteScale {
            track: TrackId(9),
            kind: NoteScaleKind::Modulation,
            notes: vec![NoteId(1)],
            scale: 0.5,
        };
        assert_eq!(none(missing), None);
        // カラオケのトラック
        let karaoke = Command::SetNoteScale {
            track: TrackId(2),
            kind: NoteScaleKind::Modulation,
            notes: vec![NoteId(1)],
            scale: 0.5,
        };
        assert_eq!(none(karaoke), None);
        // 解析結果のないトラック
        let (reg, plain) = setup("va1plain", 48000, 48000);
        assert_eq!(
            set_scale(NoteScaleKind::Modulation, &[1], 0.5).apply_to(&plain, &reg.registry),
            None
        );
    }

    #[test]
    fn va1_duplicated_ids_are_the_same_as_once() {
        let (reg, doc) = sc_setup("va1dup", &[], &[]);
        let modulated = applied(
            &set_scale(NoteScaleKind::Modulation, &[1, 1, 3], 0.5),
            &doc,
            &reg,
        );
        let once = applied(
            &set_scale(NoteScaleKind::Modulation, &[1, 3], 0.5),
            &doc,
            &reg,
        );
        assert_eq!(modulated, once);
        assert_eq!(modulation_manual(&modulated, 1), Some(0.5));
        assert_eq!(modulation_manual(&modulated, 2), None);
        assert_eq!(modulation_manual(&modulated, 3), Some(0.5));
        let drifted = applied(&set_scale(NoteScaleKind::Drift, &[2, 2], 1.5), &doc, &reg);
        assert_eq!(
            drifted,
            applied(&set_scale(NoteScaleKind::Drift, &[2], 1.5), &doc, &reg)
        );
        assert_eq!(drift_manual(&drifted, 2), Some(1.5));
        // ない識別子と有限でない値は何も変えない
        assert_eq!(
            set_scale(NoteScaleKind::Modulation, &[1, 9], 0.5).apply_to(&doc, &reg.registry),
            None
        );
        assert_eq!(
            set_scale(NoteScaleKind::Modulation, &[1], f64::NAN).apply_to(&doc, &reg.registry),
            None
        );
    }

    #[test]
    fn va1_returns_none_when_nothing_changes() {
        let (reg, doc) = sc_setup("va1same", &[(1, 1.5)], &[(1, 1.5)]);
        assert_eq!(
            set_scale(NoteScaleKind::Modulation, &[1], 1.5).apply_to(&doc, &reg.registry),
            None
        );
        assert_eq!(
            set_scale(NoteScaleKind::Drift, &[1], 1.5).apply_to(&doc, &reg.registry),
            None
        );
        // manual が None の音符に 1.0 を適用しても変わらない
        assert_eq!(
            set_scale(NoteScaleKind::Modulation, &[2], 1.0).apply_to(&doc, &reg.registry),
            None
        );
        assert_eq!(
            set_scale(NoteScaleKind::Drift, &[2, 3], 1.0).apply_to(&doc, &reg.registry),
            None
        );
        // 範囲の外の値は、寄せた後の値が今と同じなら変わらない
        let (reg, at_max) = sc_setup("va1samemax", &[(1, 2.0)], &[]);
        assert_eq!(
            set_scale(NoteScaleKind::Modulation, &[1], 2.5).apply_to(&at_max, &reg.registry),
            None
        );
    }

    #[test]
    fn va1_sets_all_given_notes_to_the_same_value() {
        let (reg, doc) = sc_setup("va1all", &[(1, 0.5), (3, 1.8)], &[]);
        let new = applied(
            &set_scale(NoteScaleKind::Modulation, &[1, 2, 3], 1.2),
            &doc,
            &reg,
        );
        for id in [1, 2, 3] {
            assert_eq!(modulation_manual(&new, id), Some(1.2), "音符 {id}");
        }
    }

    #[test]
    fn va1_unchanged_phrases_share_their_arc() {
        let (reg, doc) = sc_setup("va1arc", &[], &[]);
        let new = applied(&set_scale(NoteScaleKind::Modulation, &[1], 0.5), &doc, &reg);
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
    }

    #[test]
    fn va1_is_accepted_by_a_transaction() {
        let command = set_scale(NoteScaleKind::Modulation, &[1], 0.5);
        assert_eq!(command.setting_target(), Some(T1));

        let tmp = crate::test_support::TempDir::new("va1tx");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(sc_analysis(&[], &[])));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());

        let before = session.history_len();
        assert!(session.begin_transaction());
        session.update_transaction(set_scale(NoteScaleKind::Modulation, &[1], 0.5));
        assert_eq!(modulation_manual(session.document(), 1), Some(0.5));
        assert_eq!(modulation_manual(session.committed_document(), 1), None);
        session.update_transaction(set_scale(NoteScaleKind::Modulation, &[1], 0.7));
        assert_eq!(modulation_manual(session.document(), 1), Some(0.7));
        assert!(session.commit_transaction());
        assert_eq!(session.history_len(), before + 1);
        assert_eq!(modulation_manual(session.document(), 1), Some(0.7));
        assert!(session.undo());
        assert_eq!(modulation_manual(session.document(), 1), None);
        assert_eq!(session.history_len(), before);
    }

    #[test]
    fn update_transaction_from_base_ignores_the_path_through_100_percent() {
        // 音符 1 は揺れの手動値 50% だけを手で直した値に持ち、補正の値と補正の保留の印がある
        let mut analysis = sc_analysis(&[(1, 0.5)], &[]);
        let mut first = analysis.phrases[0].notes().to_vec();
        first[0].center.auto = Some(Cents(5900.0));
        first[0].pitch_correction_held = true;
        let rebuilt = Phrase::new(first);
        assert!(rebuilt.is_some());
        analysis.phrases[0] = Arc::new(rebuilt.unwrap());

        let tmp = crate::test_support::TempDir::new("fromBase");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());
        let before = session.history_len();

        // 50% → 100% → 150% の経路で動かしても、150% の結果は 50% → 150% と同じ (印が残る)
        assert!(session.begin_transaction());
        session.update_transaction_from_base(set_scale(NoteScaleKind::Modulation, &[1], 1.0));
        assert!(!note_of(session.document(), 1).pitch_correction_held);
        session.update_transaction_from_base(set_scale(NoteScaleKind::Modulation, &[1], 1.5));
        let drafted = note_of(session.document(), 1);
        assert_eq!(drafted.modulation_scale.manual, Some(1.5));
        assert!(drafted.pitch_correction_held);
        assert_eq!(drafted.effective_center(), Cents(6000.0));

        // 基の版と同じ値に戻すと、仮の版も基の版に戻り、履歴を積まない
        session.update_transaction_from_base(set_scale(NoteScaleKind::Modulation, &[1], 0.5));
        assert_eq!(session.document(), session.committed_document());
        assert!(!session.commit_transaction());
        assert_eq!(session.history_len(), before);
    }

    #[test]
    fn va6_zero_scale_matches_the_scaled_fixture() {
        // psola_quality.rs の R3 は、`scaled(note, 0.0, 1.0)` / `scaled(note, 1.0, 0.0)` の音符
        // (`manual` が `Some(0.0)`) で、変換後の F0 が目標に従うことを確かめている
        let (reg, doc) = sc_setup("va6zero", &[], &[]);
        let modulated = applied(&set_scale(NoteScaleKind::Modulation, &[1], 0.0), &doc, &reg);
        let note = note_of(&modulated, 1);
        assert_eq!(
            note.modulation_scale,
            vox_model::Layered {
                base: 1.0,
                auto: None,
                manual: Some(0.0)
            }
        );
        assert_eq!(note.drift_scale.manual, None);
        let drifted = applied(&set_scale(NoteScaleKind::Drift, &[1], 0.0), &doc, &reg);
        let note = note_of(&drifted, 1);
        assert_eq!(
            note.drift_scale,
            vox_model::Layered {
                base: 1.0,
                auto: None,
                manual: Some(0.0)
            }
        );
        assert_eq!(note.modulation_scale.manual, None);
    }

    #[test]
    fn va2_back_to_one_leaves_no_manual_edit() {
        let (reg, doc) = sc_setup("va2back", &[], &[]);
        let raised = applied(&set_scale(NoteScaleKind::Drift, &[1], 1.5), &doc, &reg);
        assert!(note_of(&raised, 1).has_manual_edit());
        let back = applied(&set_scale(NoteScaleKind::Drift, &[1], 1.0), &raised, &reg);
        assert!(!note_of(&back, 1).has_manual_edit());
        // ほかに中心音高の手動値がある音符は、倍率を 1.0 に戻しても手で直した値が残る
        let (reg, doc) = sc_setup("va2center", &[], &[]);
        let with_center = applied(&set_centers(&[(1, 6500.0)]), &doc, &reg);
        let raised = applied(
            &set_scale(NoteScaleKind::Modulation, &[1], 1.5),
            &with_center,
            &reg,
        );
        let back = applied(
            &set_scale(NoteScaleKind::Modulation, &[1], 1.0),
            &raised,
            &reg,
        );
        assert!(note_of(&back, 1).has_manual_edit());
        assert_eq!(note_of(&back, 1).modulation_scale.manual, None);
    }

    // ---- DrawNoteCurve・ClearNoteCurves (f055 CD1・CD2) ----

    /// 点 (元音源時刻, 音高の絶対値) の列。
    fn abs_points(points: &[(u64, f64)]) -> Vec<(SourceFrame, Cents)> {
        points
            .iter()
            .map(|(frame, cents)| (SourceFrame(*frame), Cents(*cents)))
            .collect()
    }

    fn draw(note: u64, points: &[(u64, f64)]) -> Command {
        Command::DrawNoteCurve {
            track: T1,
            note: NoteId(note),
            points: abs_points(points),
        }
    }

    fn clear_curves(notes: &[u64]) -> Command {
        Command::ClearNoteCurves {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
        }
    }

    /// `pm_note` に描いたカーブ (区間ごとの (元音源時刻, 相対値)) を載せた音符。
    fn cd_note(id: u64, start: u64, end: u64, spans: &[&[(u64, f64)]]) -> Note {
        let mut note = pm_note(id, start, end, 6000.0);
        if !spans.is_empty() {
            note.curve_override = Some(curve_of(spans, note.src));
        }
        note
    }

    /// 音符 `id` の描いたカーブの、区間ごとの点。
    #[track_caller]
    fn curve_of_note(doc: &Document, id: u64) -> Vec<Vec<(u64, f64)>> {
        curve_points(&note_of(doc, id))
    }

    /// すべての音符の描いたカーブが、`CurveOverride::new` で作り直せる (不変条件を満たす)。
    #[track_caller]
    fn assert_curve_invariants(doc: &Document) {
        for phrase in &sm_analysis_of(doc).phrases {
            for note in phrase.notes() {
                let Some(curve) = &note.curve_override else {
                    continue;
                };
                let spans: Vec<vox_model::CurveSpan> = curve
                    .spans()
                    .iter()
                    .map(|span| vox_model::CurveSpan::new(span.points().to_vec()))
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default();
                assert_eq!(spans.len(), curve.spans().len(), "音符 {}", note.id.0);
                assert!(
                    vox_model::CurveOverride::new(spans, note.src).is_some(),
                    "音符 {}",
                    note.id.0
                );
            }
        }
    }

    #[test]
    fn cd1_points_are_relative_to_the_effective_center_and_clamped() {
        // 音符 1 の中心音高は、解析値 6000、手動値 6100 (有効値 6100)
        let (reg, doc) = pm_setup("cd1center", &[(1, 6100.0)]);
        let command = draw(
            1,
            &[(100, 7200.0), (200, 7201.0), (300, 4800.0), (400, 4799.0)],
        );
        let new = applied(&command, &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[&[(100, 1100.0), (200, 1100.0), (300, -1300.0), (400, -1300.0)]],
        );
        // 手動値のない音符は、解析値からの相対値になる (音符 2 の解析値は 6200)
        let on_second = draw(2, &[(5000, 6200.0), (5100, 7400.0), (5200, 7401.0)]);
        let new = applied(&on_second, &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 2),
            &[&[(5000, 0.0), (5100, 1200.0), (5200, 1200.0)]],
        );
    }

    #[test]
    fn cd1_points_use_the_center_of_the_version_it_is_applied_to() {
        let (reg, doc) = pm_setup("cd1version", &[]);
        let command = draw(1, &[(100, 6100.0), (200, 6200.0)]);
        let before = applied(&command, &doc, &reg);
        assert_curve_points(&curve_of_note(&before, 1), &[&[(100, 100.0), (200, 200.0)]]);
        // 中心音高を動かした版に重ねて適用すると、その版の有効値からの相対値になる
        let moved = applied(&set_centers(&[(1, 6500.0)]), &doc, &reg);
        let after = applied(&command, &moved, &reg);
        assert_curve_points(
            &curve_of_note(&after, 1),
            &[&[(100, -400.0), (200, -300.0)]],
        );
    }

    #[test]
    fn cd1_points_outside_src_are_dropped_and_two_are_required() {
        // 音符 2 は 4800..9600、解析値は 6200
        let (reg, doc) = pm_setup("cd1src", &[]);
        let none_of = |points: &[(u64, f64)]| {
            assert_eq!(draw(2, points).apply_to(&doc, &reg.registry), None);
        };
        // src の外の 2 点を捨てると、残りは 1 点
        none_of(&[(4799, 6200.0), (4800, 6200.0), (9600, 6200.0)]);
        none_of(&[(4800, 6200.0)]);
        none_of(&[]);
        none_of(&[(4799, 6200.0), (9600, 6200.0)]);
        // src の端は残り、外は捨てる
        let new = applied(
            &draw(
                2,
                &[
                    (4799, 6300.0),
                    (4800, 6210.0),
                    (9599, 6220.0),
                    (9600, 6400.0),
                ],
            ),
            &doc,
            &reg,
        );
        assert_curve_points(&curve_of_note(&new, 2), &[&[(4800, 10.0), (9599, 20.0)]]);
        // 2 点なら成立する
        assert!(
            draw(2, &[(5000, 6200.0), (5001, 6200.0)])
                .apply_to(&doc, &reg.registry)
                .is_some()
        );
        // 同じ時刻は後の点を残し、時刻の順に並べる
        let new = applied(
            &draw(2, &[(5100, 6200.0), (5000, 6300.0), (5000, 6250.0)]),
            &doc,
            &reg,
        );
        assert_curve_points(&curve_of_note(&new, 2), &[&[(5000, 50.0), (5100, 0.0)]]);
        // 有限でない値を含めば (src の外の点でも) 何も変えない
        none_of(&[(5000, f64::NAN), (5100, 6200.0), (5200, 6200.0)]);
        none_of(&[(5000, 6200.0), (5100, f64::INFINITY), (5200, 6200.0)]);
        none_of(&[(4000, f64::NAN), (5000, 6200.0), (5100, 6200.0)]);
        // ない音符、ないトラック、解析結果のないトラック
        assert_eq!(
            draw(99, &[(5000, 6200.0), (5100, 6200.0)]).apply_to(&doc, &reg.registry),
            None
        );
        let unknown_track = Command::DrawNoteCurve {
            track: TrackId(9),
            note: NoteId(2),
            points: abs_points(&[(5000, 6200.0), (5100, 6200.0)]),
        };
        assert_eq!(unknown_track.apply_to(&doc, &reg.registry), None);
        let without_analysis = doc.with_track_analysis(T1, None);
        assert!(without_analysis.is_some());
        assert_eq!(
            draw(2, &[(5000, 6200.0), (5100, 6200.0)])
                .apply_to(&without_analysis.unwrap(), &reg.registry),
            None
        );
    }

    #[test]
    fn cd1_drawing_the_same_curve_again_is_none() {
        let (reg, doc) = pm_setup("cd1same", &[]);
        let command = draw(1, &[(100, 6100.0), (200, 6200.0)]);
        let new = applied(&command, &doc, &reg);
        assert_eq!(command.apply_to(&new, &reg.registry), None);
    }

    /// 音符 1 (0..20000) の描いたカーブが `spans` のドキュメント。 48 kHz なので 30 ms は 1440 サンプル。
    fn cd_single_note_setup(label: &str, spans: &[&[(u64, f64)]]) -> (TestRegistry, Document) {
        sm_setup(
            label,
            sm_analysis(vec![vec![cd_note(1, 0, 20000, spans)]], 2),
        )
    }

    /// 新しい区間 [10000, 12000] (相対値は 50・100・50)。 取り除く範囲は [8560, 13440]。
    fn draw_ten_to_twelve() -> Command {
        draw(1, &[(10000, 6050.0), (11000, 6100.0), (12000, 6050.0)])
    }

    #[test]
    fn cd1_old_points_within_30ms_are_cut() {
        let new_span: &[(u64, f64)] = &[(10000, 50.0), (11000, 100.0), (12000, 50.0)];
        let (reg, doc) = cd_single_note_setup(
            "cd1cut",
            &[
                &[(8000, 0.0), (9000, 100.0)],
                &[(13000, 0.0), (14000, 100.0)],
            ],
        );
        let new = applied(&draw_ten_to_twelve(), &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[
                // 8560 の手前の 8559 に、補間の点を持って切れる
                &[(8000, 0.0), (8559, 55.9)],
                new_span,
                // 13440 の後ろの 13441 から始まる
                &[(13441, 44.1), (14000, 100.0)],
            ],
        );
        assert_curve_invariants(&new);

        // 取り除く範囲の外の区間 ([8000, 8559]) は変わらない
        let (reg, doc) = cd_single_note_setup("cd1outside", &[&[(8000, 0.0), (8559, 10.0)]]);
        let new = applied(&draw_ten_to_twelve(), &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[&[(8000, 0.0), (8559, 10.0)], new_span],
        );

        // 8560 は取り除く範囲の端なので取り除く。 8559 に線形補間の点を加える
        let (reg, doc) = cd_single_note_setup("cd1edgeleft", &[&[(8000, 0.0), (8560, 10.0)]]);
        let new = applied(&draw_ten_to_twelve(), &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[&[(8000, 0.0), (8559, 9.982142857142858)], new_span],
        );

        // 13440 も取り除く範囲の端。 13441 から始まる
        let (reg, doc) = cd_single_note_setup("cd1edgeright", &[&[(13440, 0.0), (14000, 56.0)]]);
        let new = applied(&draw_ten_to_twelve(), &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[new_span, &[(13441, 0.1), (14000, 56.0)]],
        );

        // 取り除く範囲に丸ごと入る区間は捨てる。 13441 は残る
        let (reg, doc) = cd_single_note_setup(
            "cd1inside",
            &[&[(10500, 0.0), (11500, 5.0)], &[(13441, 7.0), (13500, 8.0)]],
        );
        let new = applied(&draw_ten_to_twelve(), &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[new_span, &[(13441, 7.0), (13500, 8.0)]],
        );

        // 取り除く範囲の両側にまたがる 1 つの区間は、前と後ろの 2 つに切れる
        let (reg, doc) = cd_single_note_setup("cd1both", &[&[(8000, 0.0), (14000, 60.0)]]);
        let new = applied(&draw_ten_to_twelve(), &doc, &reg);
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[
                &[(8000, 0.0), (8559, 5.59)],
                new_span,
                &[(13441, 54.41), (14000, 60.0)],
            ],
        );
    }

    /// フレーズ A (音符 1: 0..6000、音符 2: 6000..8000)、フレーズ B (音符 3: `third_start`..14000、無音)。
    /// 音符 3 の描いたカーブは `third_spans`、音符 1 のものは `first_spans`。
    fn cd_neighbours_setup(
        label: &str,
        third_start: u64,
        first_spans: &[&[(u64, f64)]],
        third_spans: &[&[(u64, f64)]],
    ) -> (TestRegistry, Document) {
        let mut third = cd_note(3, third_start, 14000, third_spans);
        third.muted = true;
        sm_setup(
            label,
            sm_analysis(
                vec![
                    vec![
                        cd_note(1, 0, 6000, first_spans),
                        cd_note(2, 6000, 8000, &[]),
                    ],
                    vec![third],
                ],
                4,
            ),
        )
    }

    /// 音符 2 (6000..8000) の [6500, 7500] を描く。 取り除く範囲は [5060, 8940]。
    fn draw_second() -> Command {
        draw(2, &[(6500, 6000.0), (7500, 6100.0)])
    }

    #[test]
    fn cd1_touching_neighbours_are_trimmed_and_others_are_not() {
        let (reg, doc) = cd_neighbours_setup(
            "cd1touch",
            8000,
            &[&[(1000, 1.0), (2000, 2.0)], &[(4000, 10.0), (5900, 20.0)]],
            &[
                &[(8100, 30.0), (8600, 35.0)],
                &[(8700, 30.0), (9700, 40.0)],
                &[(12000, 0.0), (13000, 3.0)],
            ],
        );
        let new = applied(&draw_second(), &doc, &reg);
        // 前の音符: 5060 の手前で切れる。 5900 の側は 1 点になるので捨てる
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[
                &[(1000, 1.0), (2000, 2.0)],
                &[(4000, 10.0), (5059, 15.573684210526316)],
            ],
        );
        assert_curve_points(&curve_of_note(&new, 2), &[&[(6500, 0.0), (7500, 100.0)]]);
        // 無音で別のフレーズの、後ろの音符: 8940 の後ろで切れる
        assert_curve_points(
            &curve_of_note(&new, 3),
            &[
                &[(8941, 32.41), (9700, 40.0)],
                &[(12000, 0.0), (13000, 3.0)],
            ],
        );
        assert!(note_of(&new, 3).muted);
        assert_eq!(
            sm_layout(&new),
            vec![vec![1, 2], vec![3]],
            "音符の並びは変わらない"
        );
        assert_curve_invariants(&new);
    }

    #[test]
    fn cd1_a_note_one_frame_away_is_not_trimmed() {
        // 音符 3 は 8001 から始まり、音符 2 (… 8000) と 1 フレーム離れる
        let third: &[&[(u64, f64)]] = &[&[(8100, 30.0), (8600, 35.0)]];
        let (reg, doc) =
            cd_neighbours_setup("cd1gap", 8001, &[&[(4000, 10.0), (5900, 20.0)]], third);
        let new = applied(&draw_second(), &doc, &reg);
        assert_curve_points(&curve_of_note(&new, 3), third);
        // 前の音符は接するので、5060 から後ろが取り除かれる
        assert_curve_points(
            &curve_of_note(&new, 1),
            &[&[(4000, 10.0), (5059, 15.573684210526316)]],
        );
        // 変わらない音符のフレーズは Arc を共有する
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
    }

    #[test]
    fn cd1_a_previous_note_one_frame_away_is_not_trimmed() {
        // 音符 1 は 0..5999 で、音符 2 (6000..) と 1 フレーム離れる。 点は取り除く範囲 (5060 以降) にもある
        let first: &[&[(u64, f64)]] = &[&[(4000, 10.0), (5900, 20.0)]];
        let analysis = sm_analysis(
            vec![vec![
                cd_note(1, 0, 5999, first),
                cd_note(2, 6000, 8000, &[]),
            ]],
            3,
        );
        let (reg, doc) = sm_setup("cd1prevgap", analysis);
        let new = applied(&draw_second(), &doc, &reg);
        assert_curve_points(&curve_of_note(&new, 1), first);
        assert_curve_points(&curve_of_note(&new, 2), &[&[(6500, 0.0), (7500, 100.0)]]);
    }

    #[test]
    fn cd1_a_neighbour_with_no_span_left_has_no_curve() {
        let (reg, doc) = cd_neighbours_setup(
            "cd1gone",
            8000,
            &[&[(5100, 10.0), (5900, 20.0)]],
            &[&[(8100, 30.0), (8600, 35.0)]],
        );
        let new = applied(&draw_second(), &doc, &reg);
        assert_eq!(note_of(&new, 1).curve_override, None);
        assert_eq!(note_of(&new, 3).curve_override, None);
        assert!(note_of(&new, 2).curve_override.is_some());
        // 描いたカーブ以外は変わらない
        let mut expected = note_of(&doc, 3);
        expected.curve_override = None;
        assert_eq!(note_of(&new, 3), expected);
    }

    #[test]
    fn cd1_a_curve_on_the_far_side_of_the_note_is_not_touched() {
        // 接する隣の音符でも、取り除く範囲の外の点は変わらない
        let first: &[&[(u64, f64)]] = &[&[(1000, 1.0), (2000, 2.0)]];
        let third: &[&[(u64, f64)]] = &[&[(12000, 0.0), (13000, 3.0)]];
        let (reg, doc) = cd_neighbours_setup("cd1far", 8000, first, third);
        let new = applied(&draw_second(), &doc, &reg);
        assert_curve_points(&curve_of_note(&new, 1), first);
        assert_curve_points(&curve_of_note(&new, 3), third);
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
    }

    #[test]
    fn cd1_result_keeps_curve_override_invariants() {
        let (reg, doc) = cd_neighbours_setup(
            "cd1invariant",
            8000,
            &[&[(100, 1.0), (200, 2.0)], &[(4000, 10.0), (5900, 20.0)]],
            &[&[(8100, 30.0), (8600, 35.0)], &[(8700, 30.0), (9700, 40.0)]],
        );
        // 1 回目 (音符 2 の前半)、2 回目 (音符 2 の後半と接する音符 3 の近く)
        let first = applied(&draw(2, &[(6500, 6200.0), (6600, 6300.0)]), &doc, &reg);
        assert_curve_invariants(&first);
        let second = applied(&draw(2, &[(7400, 6200.0), (7999, 6300.0)]), &first, &reg);
        assert_curve_invariants(&second);
        let third = applied(&draw(2, &[(6000, 6200.0), (7999, 6300.0)]), &second, &reg);
        assert_curve_invariants(&third);
        assert_curve_points(
            &curve_of_note(&third, 2),
            &[&[(6000, 200.0), (7999, 300.0)]],
        );
        // 描き直した区間が最初と最後の点だけを持つ最小の場合
        // 取り除く範囲の始まり (0 − 1440) は 0 に丸まり、音符 1 の今の区間 [100, 200] と [4000, 5900] はすべて消える
        let minimal = applied(&draw(1, &[(0, 6000.0), (5999, 6000.0)]), &doc, &reg);
        assert_curve_invariants(&minimal);
        assert_curve_points(&curve_of_note(&minimal, 1), &[&[(0, 0.0), (5999, 0.0)]]);
    }

    #[test]
    fn cd1_draw_note_curve_is_accepted_by_a_transaction() {
        let tmp = crate::test_support::TempDir::new("cd1tx");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let analysis = sm_analysis(vec![vec![cd_note(1, 0, 20000, &[])]], 2);
        let doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());

        let narrow = draw(1, &[(10000, 6050.0), (11000, 6100.0)]);
        let wide = draw(1, &[(10000, 6050.0), (11000, 6100.0), (12000, 6050.0)]);
        assert_eq!(narrow.setting_target(), Some(T1));
        let before = session.history_len();
        assert!(session.begin_transaction());
        session.update_transaction(narrow);
        assert_curve_points(
            &curve_of_note(session.document(), 1),
            &[&[(10000, 50.0), (11000, 100.0)]],
        );
        assert!(curve_of_note(session.committed_document(), 1).is_empty());
        // 区間を広げて同じ範囲を置き換え直しても、区間は 1 つのまま
        session.update_transaction(wide);
        assert_curve_points(
            &curve_of_note(session.document(), 1),
            &[&[(10000, 50.0), (11000, 100.0), (12000, 50.0)]],
        );
        assert!(session.commit_transaction());
        assert_eq!(session.history_len(), before + 1);
        assert_curve_points(
            &curve_of_note(session.document(), 1),
            &[&[(10000, 50.0), (11000, 100.0), (12000, 50.0)]],
        );
        assert!(session.undo());
        assert!(curve_of_note(session.document(), 1).is_empty());
        assert_eq!(session.history_len(), before);
    }

    #[test]
    fn cd1_widening_a_drawing_in_a_transaction_matches_one_application_to_the_base() {
        let tmp = crate::test_support::TempDir::new("cd1widen");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 1000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let spans: &[&[(u64, f64)]] = &[
            &[(8000, 0.0), (9000, 100.0)],
            &[(13000, 0.0), (14000, 100.0)],
        ];
        let analysis = sm_analysis(vec![vec![cd_note(1, 0, 20000, spans)]], 2);
        let doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(doc.is_some());
        session.reset_for_test(doc.unwrap());
        let base = Arc::clone(session.document());

        // 狭い区間 [10000, 11000] (取り除く範囲 [8560, 12440]) で切ってから、左右へ広げる
        let narrow = draw(1, &[(10000, 6050.0), (11000, 6100.0)]);
        let wide = draw(
            1,
            &[
                (9500, 6050.0),
                (10000, 6000.0),
                (11000, 6100.0),
                (12500, 6050.0),
            ],
        );
        assert!(session.begin_transaction());
        session.update_transaction(narrow);
        assert_curve_points(
            &curve_of_note(session.document(), 1),
            &[
                &[(8000, 0.0), (8559, 55.9)],
                &[(10000, 50.0), (11000, 100.0)],
                &[(13000, 0.0), (14000, 100.0)],
            ],
        );
        session.update_transaction(wide.clone());
        assert!(session.commit_transaction());

        let direct = wide.apply_to(&base, session.registry());
        assert!(direct.is_some());
        let expected = curve_of_note(&direct.unwrap(), 1);
        let expected_refs: Vec<&[(u64, f64)]> = expected.iter().map(Vec::as_slice).collect();
        assert_curve_points(&curve_of_note(session.document(), 1), &expected_refs);
        // 取り除く範囲 [8060, 13940] の端は、基の区間を直接切った値
        assert_curve_points(
            &curve_of_note(session.document(), 1),
            &[
                &[(8000, 0.0), (8059, 5.9)],
                &[(9500, 50.0), (10000, 0.0), (11000, 100.0), (12500, 50.0)],
                &[(13941, 94.1), (14000, 100.0)],
            ],
        );
    }

    #[test]
    fn cd2_clear_note_curves_clears_and_returns_none_without_curves() {
        let mut analysis = sm_standard();
        for (phrase_index, note_index, spans) in [
            (0usize, 0usize, vec![(100u64, 1.0), (200, 2.0)]),
            (0, 1, vec![(5000, 3.0), (5100, 4.0)]),
        ] {
            let mut notes = analysis.phrases[phrase_index].notes().to_vec();
            notes[note_index].curve_override =
                Some(curve_of(&[spans.as_slice()], notes[note_index].src));
            analysis.phrases[phrase_index] = Arc::new(Phrase::new(notes).unwrap());
        }
        let (reg, doc) = sm_setup("cd2", analysis);
        assert_eq!(clear_curves(&[1]).setting_target(), None);

        // 選んだ音符だけ消える
        let new = applied(&clear_curves(&[1]), &doc, &reg);
        assert_eq!(note_of(&new, 1).curve_override, None);
        assert!(note_of(&new, 2).curve_override.is_some());
        let mut expected = note_of(&doc, 1);
        expected.curve_override = None;
        assert_eq!(note_of(&new, 1), expected);
        // 描いたカーブのない音符 3 を含んでも、ほかの音符は消える
        let new = applied(&clear_curves(&[1, 2, 3]), &doc, &reg);
        for id in [1, 2, 3] {
            assert_eq!(note_of(&new, id).curve_override, None, "音符 {id}");
        }
        // 触れないフレーズは Arc を共有する
        let old_phrases = phrase_arcs(&doc);
        let new_phrases = phrase_arcs(&new);
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));

        // どれも描いたカーブを持たなければ何も変えない
        assert_eq!(clear_curves(&[3]).apply_to(&doc, &reg.registry), None);
        assert_eq!(clear_curves(&[]).apply_to(&doc, &reg.registry), None);
        assert_eq!(clear_curves(&[1]).apply_to(&new, &reg.registry), None);
        // ない音符が混ざれば何も変えない
        assert_eq!(clear_curves(&[1, 99]).apply_to(&doc, &reg.registry), None);
        // ないトラック
        let unknown_track = Command::ClearNoteCurves {
            track: TrackId(9),
            notes: vec![NoteId(1)],
        };
        assert_eq!(unknown_track.apply_to(&doc, &reg.registry), None);
    }

    // ---- SetKey (f060 KA4) ----

    fn a_minor() -> MusicalKey {
        key_of(9, KeyMode::Minor)
    }

    #[test]
    fn set_key_changes_only_the_key() {
        let (reg, doc) = sm_setup("setkey", sm_standard());
        let record = AutoPitchRecord {
            tracks: [(
                T1,
                TrackCorrection {
                    key: Some(key_of(0, KeyMode::Major)),
                    timing: None,
                },
            )]
            .into(),
            reanalyzed: true,
        };
        let doc = doc.with_auto_pitch(Some(record.clone()));
        assert_eq!(doc.key(), None);

        let new = applied(
            &Command::SetKey {
                key: Some(a_minor()),
            },
            &doc,
            &reg,
        );

        assert_eq!(new.key(), Some(a_minor()));
        assert_eq!(new.auto_pitch(), Some(&record));
        assert_eq!(doc.key(), None);
        assert_eq!(new.tracks().len(), 2);
        for (old_track, new_track) in doc.tracks().iter().zip(new.tracks()) {
            assert!(Arc::ptr_eq(old_track, new_track));
        }
        assert_eq!(new.next_track_id(), doc.next_track_id());
        // キーなしにも戻せる
        let cleared = applied(&Command::SetKey { key: None }, &new, &reg);
        assert_eq!(cleared.key(), None);
    }

    #[test]
    fn set_key_to_the_same_key_is_none() {
        let (reg, doc) = sm_setup("setkeysame", sm_standard());
        // 未判定の「キーなし」は、手で選んだ値になる。 手の値と同じ「キーなし」は何も変えない
        let none = Command::SetKey { key: None };
        let chosen_none = applied(&none, &doc, &reg);
        assert_eq!(chosen_none.song_key().manual, Some(KeyChoice::NoKey));
        assert_eq!(none.apply_to(&chosen_none, &reg.registry), None);

        let set = Command::SetKey {
            key: Some(a_minor()),
        };
        let with_key = applied(&set, &doc, &reg);
        assert_eq!(set.apply_to(&with_key, &reg.registry), None);
        // 長調と短調、主音の違いは別のキー
        let a_major = Command::SetKey {
            key: Some(key_of(9, KeyMode::Major)),
        };
        assert!(a_major.apply_to(&with_key, &reg.registry).is_some());
        let c_minor = Command::SetKey {
            key: Some(key_of(0, KeyMode::Minor)),
        };
        assert!(c_minor.apply_to(&with_key, &reg.registry).is_some());
    }

    #[test]
    fn set_key_is_not_a_setting_target() {
        assert_eq!(
            Command::SetKey {
                key: Some(a_minor())
            }
            .setting_target(),
            None
        );
        assert_eq!(Command::SetKey { key: None }.setting_target(), None);
    }

    // ---- SetNoteTimings・ResetNoteTimings・ResetNotesToAnalysis (f119 P10・P11・P14) ----

    fn set_timings(timings: &[(u64, i64, u64)]) -> Command {
        Command::SetNoteTimings {
            track: T1,
            timings: timings
                .iter()
                .map(|&(id, start, len)| (NoteId(id), timing_span(start, len)))
                .collect(),
        }
    }

    fn reset_timings(notes: &[u64]) -> Command {
        Command::ResetNoteTimings {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
        }
    }

    fn reset_to_analysis(notes: &[u64]) -> Command {
        Command::ResetNotesToAnalysis {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            quantizes: Vec::new(),
        }
    }

    fn timing_span(start: i64, len: u64) -> vox_model::OutputSpan {
        vox_model::OutputSpan {
            start: vox_model::TrackFrame(start),
            len: FrameCount(len),
        }
    }

    /// トラック 1 を使うコマンドが拒まれる文書の組 (カラオケのトラックに解析結果がある版、解析結果のない版) と、
    /// ないトラック・カラオケ・解析結果なしで、`on_track` のコマンドがドキュメントを変えないことを確かめる。
    #[track_caller]
    fn assert_only_an_analyzed_cover_vocal_is_accepted(
        doc: &Document,
        reg: &TestRegistry,
        on_track: impl Fn(TrackId) -> Command,
    ) {
        assert!(on_track(T1).apply_to(doc, &reg.registry).is_some());
        assert_eq!(on_track(TrackId(9)).apply_to(doc, &reg.registry), None);
        let karaoke = TrackId(2);
        let analysis = sm_analysis_of(doc);
        let with_karaoke = doc.with_track_analysis(karaoke, Some(analysis)).unwrap();
        assert_eq!(
            on_track(karaoke).apply_to(&with_karaoke, &reg.registry),
            None
        );
        let without = doc.with_track_analysis(T1, None).unwrap();
        assert_eq!(on_track(T1).apply_to(&without, &reg.registry), None);
    }

    #[test]
    fn p14_set_note_timings_writes_the_values_only_to_the_listed_notes() {
        let (reg, doc) = sm_setup("p14set", sm_standard());
        // 2 つの値は重なるが、そのまま書く
        let new = applied(&set_timings(&[(1, 100, 5000), (2, 200, 4900)]), &doc, &reg);

        for (id, start, len) in [(1, 100, 5000), (2, 200, 4900)] {
            let mut expected = note_of(&doc, id);
            expected.timing.manual = Some(timing_span(start, len));
            assert_eq!(note_of(&new, id), expected, "音符 {id}");
        }
        assert_eq!(note_of(&new, 3), note_of(&doc, 3));
        let (old_phrases, new_phrases) = (phrase_arcs(&doc), phrase_arcs(&new));
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
    }

    #[test]
    fn p14_set_note_timings_writes_values_outside_the_limits_as_given() {
        let (reg, doc) = sm_setup("p14raw", sm_standard());
        // 曲の頭より前、長さ 1、音源 (48000 フレーム) の外
        let new = applied(
            &set_timings(&[(1, -1_000_000, 1), (3, 10_000_000, 9_000_000)]),
            &doc,
            &reg,
        );
        assert_eq!(
            note_of(&new, 1).timing.manual,
            Some(timing_span(-1_000_000, 1))
        );
        assert_eq!(
            note_of(&new, 3).timing.manual,
            Some(timing_span(10_000_000, 9_000_000))
        );
        // 同じ音符が 2 回あれば、後ろの値
        let twice = applied(&set_timings(&[(1, 100, 4800), (1, 200, 4900)]), &doc, &reg);
        assert_eq!(
            note_of(&twice, 1).timing.manual,
            Some(timing_span(200, 4900))
        );
    }

    #[test]
    fn p14_set_note_timings_that_is_refused_changes_nothing() {
        let (reg, doc) = sm_setup("p14none", sm_standard());
        assert_only_an_analyzed_cover_vocal_is_accepted(&doc, &reg, |track| {
            Command::SetNoteTimings {
                track,
                timings: vec![(NoteId(1), timing_span(100, 4800))],
            }
        });
        let none_of = |command: Command, target: &Document| {
            assert_eq!(command.apply_to(target, &reg.registry), None, "{command:?}");
        };
        // ない音符・長さ 0 が 1 つでも混ざれば、ほかが正しくても何も変えない
        none_of(set_timings(&[(1, 100, 4800), (99, 100, 4800)]), &doc);
        none_of(set_timings(&[(1, 100, 4800), (2, 200, 0)]), &doc);
        // 長さ 0 の値は、同じ音符の後ろの値で打ち消しても受け付けない
        none_of(set_timings(&[(1, 100, 0), (1, 100, 4800)]), &doc);
        none_of(set_timings(&[]), &doc);
        let written = applied(&set_timings(&[(1, 100, 4800)]), &doc, &reg);
        none_of(set_timings(&[(1, 100, 4800)]), &written);
    }

    #[test]
    fn p14_set_note_timings_in_a_transaction_is_one_history() {
        let tmp = crate::test_support::TempDir::new("p14tx");
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(sm_standard())).unwrap();
        session.reset_for_test(doc);
        let manual =
            |session: &crate::Session, id: u64| note_of(session.document(), id).timing.manual;
        assert_eq!(set_timings(&[(1, 100, 4800)]).setting_target(), Some(T1));

        assert!(session.begin_transaction());
        session.update_transaction(set_timings(&[(1, 100, 4800), (2, 5000, 4800)]));
        assert_eq!(manual(&session, 1), Some(timing_span(100, 4800)));
        session.update_transaction(set_timings(&[(1, 300, 4900), (2, 5300, 4700)]));
        // 戻すコマンドは、トランザクションが受けない
        for command in [reset_timings(&[1]), reset_to_analysis(&[1])] {
            assert_eq!(command.setting_target(), None, "{command:?}");
            session.update_transaction(command);
        }
        assert!(session.commit_transaction());

        assert_eq!(session.history_len(), 1);
        assert_eq!(manual(&session, 1), Some(timing_span(300, 4900)));
        assert_eq!(manual(&session, 2), Some(timing_span(5300, 4700)));
        assert!(session.undo());
        assert_eq!(manual(&session, 1), None);
        assert_eq!(manual(&session, 2), None);
    }

    #[test]
    fn p10_reset_note_timings_clears_only_the_selected_manual_values() {
        let analysis = three_note_analysis(|note| {
            if note.id != NoteId(2) {
                note.timing.manual = Some(timing_span(note.src.start.0 as i64 + 10, 4000));
            }
            if note.id == NoteId(1) {
                note.center.manual = Some(Cents(6100.0));
                note.muted = true;
            }
        });
        let (reg, doc) = sm_setup("p10reset", analysis);
        // 値を持たない音符 2 が混ざる選択
        let new = applied(&reset_timings(&[1, 2]), &doc, &reg);

        let mut expected = note_of(&doc, 1);
        expected.timing.manual = None;
        assert_eq!(note_of(&new, 1), expected);
        assert_eq!(note_of(&new, 2), note_of(&doc, 2));
        assert_eq!(
            note_of(&new, 3).timing.manual,
            Some(timing_span(14_410, 4000))
        );
        let (old_phrases, new_phrases) = (phrase_arcs(&doc), phrase_arcs(&new));
        assert!(!Arc::ptr_eq(&old_phrases[0], &new_phrases[0]));
        assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
    }

    #[test]
    fn p10_reset_note_timings_that_is_refused_changes_nothing() {
        let analysis = three_note_analysis(|note| {
            if note.id == NoteId(1) {
                note.timing.manual = Some(timing_span(100, 4800));
            }
        });
        let (reg, doc) = sm_setup("p10none", analysis);
        assert_only_an_analyzed_cover_vocal_is_accepted(&doc, &reg, |track| {
            Command::ResetNoteTimings {
                track,
                notes: vec![NoteId(1)],
            }
        });
        for command in [
            reset_timings(&[1, 99]),
            reset_timings(&[]),
            // 手の値を持つ音符がない
            reset_timings(&[2, 3]),
        ] {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    /// (値の種類, その値を持たせる編集)。
    type NamedEdit = (&'static str, fn(&mut Note));

    /// 解析値に戻すコマンドが消す値を 1 種類ずつ持たせる編集。
    fn analysis_reset_edits() -> [NamedEdit; 8] {
        [
            ("center.manual", |note| {
                note.center.manual = Some(Cents(6100.0))
            }),
            ("center.auto", |note| note.center.auto = Some(Cents(6050.0))),
            ("modulation_scale", |note| {
                note.modulation_scale.manual = Some(0.5)
            }),
            ("drift_scale", |note| note.drift_scale.manual = Some(1.5)),
            ("curve_override", |note| {
                note.curve_override = Some(curve_of(&[&[(100, 1.0), (200, 2.0)]], note.src))
            }),
            ("muted", |note| note.muted = true),
            ("timing.manual", |note| {
                note.timing.manual = Some(timing_span(100, 4000))
            }),
            ("timing.quantize", |note| {
                note.timing.quantize = Some(timing_span(100, 4000))
            }),
        ]
    }

    #[test]
    fn p11_reset_to_analysis_clears_a_single_value_of_each_kind() {
        for (name, edit) in analysis_reset_edits() {
            let analysis = three_note_analysis(|note| {
                if note.id == NoteId(1) {
                    edit(note);
                }
            });
            let (reg, doc) = sm_setup("p11one", analysis);
            let new = applied(&reset_to_analysis(&[1]), &doc, &reg);
            assert_eq!(note_of(&new, 1), pm_note(1, 0, 4800, 6000.0), "{name}");
        }
    }

    #[test]
    fn p11_reset_to_analysis_clears_every_value_and_keeps_the_rest() {
        let analysis = three_note_analysis(|note| match note.id.0 {
            // すべての値を持つ音符
            1 => {
                for (_, edit) in analysis_reset_edits() {
                    edit(note);
                }
                note.gain_db.manual = Some(-3.0);
                note.boundaries_edited = true;
            }
            // 補正の保留の印を持つ音符
            2 => {
                note.center.auto = Some(Cents(6210.0));
                note.muted = true;
                note.pitch_correction_held = true;
            }
            // 選ばない音符
            _ => note.muted = true,
        });
        let (reg, doc) = sm_setup("p11all", analysis);
        let record = AutoPitchRecord {
            tracks: [(
                T1,
                TrackCorrection {
                    key: Some(a_minor()),
                    timing: None,
                },
            )]
            .into_iter()
            .collect(),
            reanalyzed: false,
        };
        let doc = doc.with_auto_pitch(Some(record.clone()));
        assert_eq!(crate::pitch_correction_counts(&doc).clearable, 2);

        let new = applied(&reset_to_analysis(&[1, 2]), &doc, &reg);

        let mut first = pm_note(1, 0, 4800, 6000.0);
        first.gain_db.manual = Some(-3.0);
        first.boundaries_edited = true;
        assert_eq!(note_of(&new, 1), first);
        assert_eq!(note_of(&new, 2), pm_note(2, 4800, 9600, 6200.0));
        assert_eq!(note_of(&new, 3), note_of(&doc, 3));
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[1], &phrase_arcs(&new)[1]));
        assert_eq!(new.auto_pitch(), Some(&record), "補正の記録は変えない");
        // 補正の値を持つ音符がなくなる (ガイドの ①-3 の済みの印は、記録があり、かつこの音符があるときに付く)
        assert_eq!(crate::pitch_correction_counts(&new).clearable, 0);
    }

    #[test]
    fn p11_reset_to_analysis_that_is_refused_changes_nothing() {
        let analysis = three_note_analysis(|note| match note.id.0 {
            1 => note.muted = true,
            // 戻す値でないものだけを持つ
            2 => {
                note.gain_db.manual = Some(-3.0);
                note.boundaries_edited = true;
            }
            _ => {}
        });
        let (reg, doc) = sm_setup("p11none", analysis);
        assert_only_an_analyzed_cover_vocal_is_accepted(&doc, &reg, |track| {
            Command::ResetNotesToAnalysis {
                track,
                notes: vec![NoteId(1)],
                quantizes: Vec::new(),
            }
        });
        for command in [
            reset_to_analysis(&[1, 99]),
            reset_to_analysis(&[]),
            reset_to_analysis(&[2, 3]),
        ] {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    fn reset_with_quantizes(notes: &[u64], quantizes: &[(u64, Option<(i64, u64)>)]) -> Command {
        Command::ResetNotesToAnalysis {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            quantizes: quantizes
                .iter()
                .map(|&(id, value)| {
                    (
                        NoteId(id),
                        value.map(|(start, len)| timing_span(start, len)),
                    )
                })
                .collect(),
        }
    }

    /// 音符 1〜3 がどれも自動の値を持つ解析結果。
    fn quantized_analysis() -> VocalAnalysis {
        three_note_analysis(|note| {
            note.timing.quantize = Some(timing_span(note.src.start.0 as i64 + 10, 4000));
        })
    }

    #[test]
    fn n8_reset_to_analysis_writes_the_quantizes_only_to_unselected_notes() {
        let (reg, doc) = sm_setup("n8write", quantized_analysis());
        // 選んだ音符 1 への値は無視する。 音符 2 は書き直し、音符 3 は消す
        let command = reset_with_quantizes(
            &[1],
            &[(1, Some((7, 7))), (2, Some((4900, 4100))), (3, None)],
        );
        let new = applied(&command, &doc, &reg);

        for (id, value) in [(1, None), (2, Some(timing_span(4900, 4100))), (3, None)] {
            let mut expected = note_of(&doc, id);
            expected.timing.quantize = value;
            assert_eq!(note_of(&new, id), expected, "音符 {id}");
        }

        // 同じ音符が 2 回あれば、後ろの値
        let twice = reset_with_quantizes(&[1], &[(2, Some((1, 1))), (2, Some((4900, 4100)))]);
        assert_eq!(
            note_of(&applied(&twice, &doc, &reg), 2).timing.quantize,
            Some(timing_span(4900, 4100))
        );
        // 値のないフレーズは、前の `Arc` のまま
        let only_first = applied(&reset_with_quantizes(&[1], &[]), &doc, &reg);
        assert!(Arc::ptr_eq(
            &phrase_arcs(&doc)[1],
            &phrase_arcs(&only_first)[1]
        ));
    }

    #[test]
    fn n8_reset_to_analysis_with_an_unknown_note_or_a_zero_length_changes_nothing() {
        let (reg, doc) = sm_setup("n8none", quantized_analysis());
        for command in [
            reset_with_quantizes(&[1], &[(99, Some((100, 100)))]),
            reset_with_quantizes(&[1], &[(99, None)]),
            reset_with_quantizes(&[1], &[(2, Some((100, 0)))]),
            // 無視する選んだ音符の値でも、長さ 0 は拒む
            reset_with_quantizes(&[1], &[(1, Some((100, 0)))]),
            reset_with_quantizes(&[1], &[(2, Some((100, 0))), (2, Some((100, 100)))]),
        ] {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    #[test]
    fn n9_reanalysis_marks_the_record_only_when_a_quantize_is_cleared() {
        let record = AutoPitchRecord {
            tracks: [(
                T1,
                TrackCorrection {
                    key: Some(a_minor()),
                    timing: None,
                },
            )]
            .into_iter()
            .collect(),
            reanalyzed: false,
        };
        for (quantized, reanalyzed) in [(false, false), (true, true)] {
            // 手の値で残るフレーズ。 補正の値はない
            let analysis = three_note_analysis(|note| {
                note.timing.manual = Some(timing_span(100, 4000));
                if quantized && note.id == NoteId(2) {
                    note.timing.quantize = Some(timing_span(200, 4000));
                }
            });
            let (reg, doc) = sm_setup("n9mark", analysis);
            let doc = doc.with_auto_pitch(Some(record.clone()));

            let new = applied(&apply_analysis(T1, hash(1), Vec::new()), &doc, &reg);

            let note = note_of(&new, 2);
            assert_eq!(note.timing.quantize, None);
            assert_eq!(note.timing.manual, Some(timing_span(100, 4000)));
            assert_eq!(
                new.auto_pitch().map(|record| record.reanalyzed),
                Some(reanalyzed),
                "自動の値 {quantized}"
            );
        }
    }

    #[test]
    fn p10_p11_the_two_reset_commands_work_without_the_analysis_frames() {
        let tmp = crate::test_support::TempDir::new("p10frames");
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        let analysis = three_note_analysis(|note| {
            note.timing.manual = Some(timing_span(100, 4800));
            note.muted = true;
        });
        let frames = analysis.frames;
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(analysis)).unwrap();
        session.reset_for_test(doc);
        assert!(session.analysis_frames(&frames).is_none());

        assert!(session.apply(reset_timings(&[1])));
        assert_eq!(note_of(session.document(), 1).timing.manual, None);
        // 音源の登録もフレームの値もなくても、コマンドは作れる。 書く自動の値はない
        let planned = session.plan_reset_to_analysis(T1, &[NoteId(2)]);
        assert_eq!(planned, Some(reset_to_analysis(&[2])));
        assert_eq!(
            session.plan_reset_to_analysis(TrackId(9), &[NoteId(2)]),
            None
        );
        assert!(session.apply(reset_to_analysis(&[2])));
        assert_eq!(
            note_of(session.document(), 2),
            pm_note(2, 4800, 9600, 6200.0)
        );
    }

    // ---- 自動の値を運ぶ SplitNote・MergeNotes・MoveNoteOnset (f138 U7・U8) ----

    /// 自動の値 (開始位置, 長さ)。
    type Quantize = Option<(i64, u64)>;

    fn quantize_span(value: Quantize) -> Option<vox_model::OutputSpan> {
        value.map(|(start, len)| timing_span(start, len))
    }

    fn split_quantized(at: u64, quantizes: Option<[Quantize; 2]>) -> Command {
        Command::SplitNote {
            track: T1,
            note: NoteId(1),
            at: SourceFrame(at),
            timings: None,
            quantizes: quantizes.map(|values| values.map(quantize_span)),
            settled: Vec::new(),
        }
    }

    fn onset_quantized(note: u64, at: u64, quantizes: &[(u64, Quantize)]) -> Command {
        Command::MoveNoteOnset {
            track: T1,
            note: NoteId(note),
            at: SourceFrame(at),
            timings: Vec::new(),
            quantizes: quantizes
                .iter()
                .map(|&(id, value)| (NoteId(id), quantize_span(value)))
                .collect(),
            settled: Vec::new(),
        }
    }

    fn merge_quantized(notes: &[u64], quantizes: &[(u64, Quantize)]) -> Command {
        Command::MergeNotes {
            track: T1,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            timings: Vec::new(),
            quantizes: quantizes
                .iter()
                .map(|&(id, value)| (NoteId(id), quantize_span(value)))
                .collect(),
            settled: Vec::new(),
        }
    }

    /// `command` の手の値を `values` (音符の識別子, 開始位置, 長さ) にする。 分割は前、後ろの順の 2 つを使う。
    fn with_timings(mut command: Command, values: &[(u64, i64, u64)]) -> Command {
        let spans = values
            .iter()
            .map(|&(id, start, len)| (NoteId(id), timing_span(start, len)));
        match &mut command {
            Command::SplitNote { timings, .. } => {
                *timings = Some([
                    timing_span(values[0].1, values[0].2),
                    timing_span(values[1].1, values[1].2),
                ]);
            }
            Command::MoveNoteOnset { timings, .. } | Command::MergeNotes { timings, .. } => {
                *timings = spans.collect();
            }
            other => panic!("違うコマンド: {other:?}"),
        }
        command
    }

    /// 音符の自動の値の既定の値。
    fn own_quantize(start: u64, end: u64) -> Quantize {
        Some((start as i64 + 10, end - start))
    }

    /// 1 つのフレーズに接して並ぶ音符 1 (1000..2000)・2 (2000..3000)・3 (3000..4000)、次のフレーズに離れた音符 4
    /// (5000..6000) と 5 (6000..7000)。 `quantized` の音符は自動の値を持ち、`manual` の音符は手の値を持つ。
    fn quantize_analysis(quantized: &[u64], manual: &[u64]) -> VocalAnalysis {
        let note = |id: u64, start: u64, end: u64| {
            let mut note = pm_note(id, start, end, 6000.0);
            if quantized.contains(&id) {
                note.timing.quantize = quantize_span(own_quantize(start, end));
            }
            if manual.contains(&id) {
                note.timing.manual = Some(timing_span(start as i64 + 1, end - start));
            }
            note
        };
        sm_analysis(
            vec![
                vec![
                    note(1, 1000, 2000),
                    note(2, 2000, 3000),
                    note(3, 3000, 4000),
                ],
                vec![note(4, 5000, 6000), note(5, 6000, 7000)],
            ],
            6,
        )
    }

    #[track_caller]
    fn quantize_of(doc: &Document, id: u64) -> Option<vox_model::OutputSpan> {
        note_of(doc, id).timing.quantize
    }

    #[test]
    fn u8_the_edit_writes_the_given_quantizes() {
        let value = Some((111, 222));
        let other = Some((333, 444));
        // 自動の値を持つ音符にも、持たない音符にも、渡した値を書く
        for (label, quantized) in [("u8plain", &[][..]), ("u8quantized", &[1, 2, 3, 4, 5])] {
            let (reg, doc) = sm_setup(label, quantize_analysis(quantized, &[]));

            for values in [[value, other], [value, None], [None, other], [None, None]] {
                let new = applied(&split_quantized(1400, Some(values)), &doc, &reg);
                assert_eq!(
                    [quantize_of(&new, 1), quantize_of(&new, 6)],
                    values.map(quantize_span),
                    "分割 {values:?}"
                );
                assert_eq!(quantize_of(&new, 2), quantize_of(&doc, 2));
                assert_eq!(note_of(&new, 1).timing.manual, None);
                assert_eq!(note_of(&new, 6).timing.manual, None);

                let command = onset_quantized(2, 2400, &[(1, values[0]), (2, values[1])]);
                let new = applied(&command, &doc, &reg);
                assert_eq!(
                    [quantize_of(&new, 1), quantize_of(&new, 2)],
                    values.map(quantize_span),
                    "発音位置 {values:?}"
                );
                assert_eq!(quantize_of(&new, 3), quantize_of(&doc, 3));
                assert_eq!(note_of(&new, 1).timing.manual, None);
                assert_eq!(note_of(&new, 2).timing.manual, None);
            }

            for given in [value, None] {
                let command = merge_quantized(&[1, 2, 3, 4, 5], &[(1, given), (4, other)]);
                let new = applied(&command, &doc, &reg);
                assert_eq!(sm_layout(&new), [vec![1], vec![4]]);
                assert_eq!(quantize_of(&new, 1), quantize_span(given), "結合 {given:?}");
                assert_eq!(quantize_of(&new, 4), quantize_span(other));
                assert_eq!(note_of(&new, 1).timing.manual, None);
                assert_eq!(note_of(&new, 4).timing.manual, None);
            }

            // 手の値は `timings` だけで決まる
            let split = with_timings(
                split_quantized(1400, Some([value, None])),
                &[(1, 100, 150), (6, 250, 250)],
            );
            let new = applied(&split, &doc, &reg);
            assert_eq!(note_of(&new, 1).timing.manual, Some(timing_span(100, 150)));
            assert_eq!(note_of(&new, 6).timing.manual, Some(timing_span(250, 250)));
            assert_eq!(quantize_of(&new, 1), quantize_span(value));
            assert_eq!(quantize_of(&new, 6), None);

            let onset = with_timings(
                onset_quantized(2, 2400, &[(1, None), (2, other)]),
                &[(2, 500, 700)],
            );
            let new = applied(&onset, &doc, &reg);
            assert_eq!(note_of(&new, 1).timing.manual, None);
            assert_eq!(note_of(&new, 2).timing.manual, Some(timing_span(500, 700)));
            assert_eq!(quantize_of(&new, 1), None);
            assert_eq!(quantize_of(&new, 2), quantize_span(other));

            let merge = with_timings(merge_quantized(&[1, 2, 3], &[(1, value)]), &[(1, 500, 700)]);
            let new = applied(&merge, &doc, &reg);
            assert_eq!(note_of(&new, 1).timing.manual, Some(timing_span(500, 700)));
            assert_eq!(quantize_of(&new, 1), quantize_span(value));
        }

        // 手の値を持つ音符で切った列は、切った後の範囲の先頭の音符に書く
        let (reg, doc) = sm_setup("u8pieces", quantize_analysis(&[4, 5], &[3]));
        let command = merge_quantized(&[1, 2, 3, 4, 5], &[(1, value), (4, other)]);
        let new = applied(&command, &doc, &reg);
        assert_eq!(sm_layout(&new), [vec![1, 3], vec![4]]);
        assert_eq!(quantize_of(&new, 1), quantize_span(value));
        assert_eq!(quantize_of(&new, 4), quantize_span(other));
    }

    #[test]
    fn u7_an_edit_without_quantizes_is_refused_on_a_quantized_note() {
        let value = Some((111, 222));
        let refused = |label: &str, quantized: &[u64], command: Command| {
            let (reg, doc) = sm_setup(label, quantize_analysis(quantized, &[]));
            assert_eq!(
                command.apply_to(&doc, &reg.registry),
                None,
                "{label}: {command:?}"
            );
        };
        let accepted = |label: &str, quantized: &[u64], command: Command| {
            let (reg, doc) = sm_setup(label, quantize_analysis(quantized, &[]));
            assert!(
                command.apply_to(&doc, &reg.registry).is_some(),
                "{label}: {command:?}"
            );
        };

        // 分割。 手の値を渡しても、自動の値は別に要る
        refused("u7split", &[1], split_quantized(1400, None));
        refused(
            "u7splittimed",
            &[1],
            with_timings(split_quantized(1400, None), &[(1, 100, 150), (6, 250, 250)]),
        );
        accepted(
            "u7splitgiven",
            &[1],
            split_quantized(1400, Some([None, None])),
        );

        // 発音位置。 押した音符と、つながった前の音符のどちらも要る
        let onset = |values: &[(u64, Quantize)]| onset_quantized(2, 2400, values);
        refused("u7pressed", &[2], onset(&[]));
        refused("u7pressedfrontonly", &[2], onset(&[(1, value)]));
        refused("u7front", &[1], onset(&[]));
        refused("u7frontpressedonly", &[1], onset(&[(2, value)]));
        refused("u7bothfront", &[1, 2], onset(&[(1, value)]));
        refused("u7bothpressed", &[1, 2], onset(&[(2, value)]));
        refused(
            "u7onsettimed",
            &[2],
            with_timings(onset(&[]), &[(2, 500, 700)]),
        );
        accepted("u7pressedgiven", &[2], onset(&[(2, None)]));
        accepted("u7frontgiven", &[1], onset(&[(1, None)]));
        accepted("u7bothgiven", &[1, 2], onset(&[(1, None), (2, value)]));

        // 結合。 まとめる範囲のどの音符の自動の値でも、値が要る
        for (label, id) in [("u7mergehead", 1), ("u7mergemid", 2), ("u7mergetail", 3)] {
            refused(label, &[id], merge_quantized(&[1, 2, 3], &[]));
            accepted(label, &[id], merge_quantized(&[1, 2, 3], &[(1, None)]));
        }
        refused(
            "u7mergetimed",
            &[2],
            with_timings(merge_quantized(&[1, 2, 3], &[]), &[(1, 500, 700)]),
        );
        // 2 つの列の片方の値だけでは、全体を拒む
        let both = |values: &[(u64, Quantize)]| merge_quantized(&[1, 2, 3, 4, 5], values);
        refused("u7firstrun", &[1, 4], both(&[(1, value)]));
        refused("u7secondrun", &[1, 4], both(&[(4, value)]));
        refused("u7secondtail", &[2, 5], both(&[(1, value)]));
        accepted("u7bothruns", &[1, 4], both(&[(1, value), (4, None)]));
    }

    #[test]
    fn an_edit_away_from_quantized_notes_needs_no_quantizes() {
        // (ラベル, 自動の値を持つ、触らない音符, 手の値を持つ音符, コマンド)
        let cases: [(&str, u64, &[u64], Command); 5] = [
            ("awaysplit", 2, &[], split_quantized(1400, None)),
            ("awayonset", 3, &[], onset_quantized(2, 2400, &[])),
            // 間のある前の音符は触らない
            ("awayapart", 3, &[], onset_quantized(4, 5100, &[])),
            ("awaymerge", 4, &[], merge_quantized(&[1, 2, 3], &[])),
            // 手の値を持つ音符で切った列の、まとめない音符
            ("awaycut", 3, &[3], merge_quantized(&[1, 2, 3, 4, 5], &[])),
        ];
        for (label, quantized, manual, command) in cases {
            let (reg, plain) = sm_setup(label, quantize_analysis(&[], manual));
            let plain_new = applied(&command, &plain, &reg);
            let (reg, doc) = sm_setup(label, quantize_analysis(&[quantized], manual));
            let new = applied(&command, &doc, &reg);

            let kept = quantize_of(&doc, quantized);
            assert!(kept.is_some(), "{label}");
            assert_eq!(quantize_of(&new, quantized), kept, "{label}");
            // ほかは、自動の値がないドキュメントに当てた結果と同じ
            let mut expected = sm_analysis_of(&plain_new);
            for phrase in &mut expected.phrases {
                let mut notes = phrase.notes().to_vec();
                for note in notes.iter_mut().filter(|note| note.id.0 == quantized) {
                    note.timing.quantize = kept;
                }
                *phrase = Arc::new(Phrase::new(notes).unwrap());
            }
            assert_eq!(sm_analysis_of(&new), expected, "{label}");
        }
    }

    #[test]
    fn quantizes_with_a_bad_value_or_note_are_refused() {
        let (reg, doc) = sm_setup("qbad", quantize_analysis(&[], &[]));
        let value = Some((100, 1));
        let empty = Some((100, 0));
        let apply = |command: Command| command.apply_to(&doc, &reg.registry);
        // 長さ 1 は書ける
        assert!(apply(split_quantized(1400, Some([value, value]))).is_some());
        assert!(apply(onset_quantized(2, 2400, &[(1, value), (2, value)])).is_some());
        assert!(apply(merge_quantized(&[1, 2, 3, 4, 5], &[(1, value), (4, value)])).is_some());

        let cases = [
            (
                "分割の前の長さ 0",
                split_quantized(1400, Some([empty, None])),
            ),
            (
                "分割の後ろの長さ 0",
                split_quantized(1400, Some([None, empty])),
            ),
            ("発音位置の長さ 0", onset_quantized(2, 2400, &[(2, empty)])),
            (
                "発音位置の同じ識別子",
                onset_quantized(2, 2400, &[(2, value), (2, value)]),
            ),
            (
                "発音位置の触らない音符",
                onset_quantized(2, 2400, &[(3, None)]),
            ),
            (
                "発音位置のない音符",
                onset_quantized(2, 2400, &[(99, None)]),
            ),
            (
                "発音位置の間のある前の音符",
                onset_quantized(4, 5100, &[(3, None)]),
            ),
            ("結合の長さ 0", merge_quantized(&[1, 2, 3], &[(1, empty)])),
            (
                "結合の同じ識別子",
                merge_quantized(&[1, 2, 3], &[(1, value), (1, value)]),
            ),
            (
                "結合の先頭でない音符",
                merge_quantized(&[1, 2, 3], &[(2, None)]),
            ),
            (
                "結合の触らない音符",
                merge_quantized(&[1, 2, 3], &[(4, None)]),
            ),
            ("結合のない音符", merge_quantized(&[1, 2, 3], &[(99, None)])),
        ];
        for (label, command) in cases {
            assert_eq!(apply(command), None, "{label}");
        }

        // 手の値を渡さない結合は、手の値を持つ音符 3 で列を切り、[1, 2] と [4, 5] をまとめる。 音符 3 は
        // まとめる範囲の先頭でないので、自動の値を渡せない
        let (reg, doc) = sm_setup("qbadcut", quantize_analysis(&[], &[3]));
        let apply = |quantizes: &[(u64, Quantize)]| {
            merge_quantized(&[1, 2, 3, 4, 5], quantizes).apply_to(&doc, &reg.registry)
        };
        assert!(apply(&[(1, value), (4, value)]).is_some());
        assert_eq!(apply(&[(3, value)]), None, "切った列の手の値を持つ音符");
    }

    /// `command` の触らない音符の自動の値 (`settled`) を `values` にする。
    fn with_settled(mut command: Command, values: &[(u64, Quantize)]) -> Command {
        let values = values
            .iter()
            .map(|&(id, value)| (NoteId(id), quantize_span(value)))
            .collect();
        match &mut command {
            Command::SplitNote { settled, .. }
            | Command::MoveNoteOnset { settled, .. }
            | Command::MergeNotes { settled, .. } => *settled = values,
            other => panic!("違うコマンド: {other:?}"),
        }
        command
    }

    #[test]
    fn the_edit_writes_the_settled_quantizes_of_untouched_notes() {
        let (reg, doc) = sm_setup("qsettle", quantize_analysis(&[1, 3, 4, 5], &[]));
        let value = Some((111, 222));
        let settled: [(u64, Quantize); 2] = [(4, Some((333, 444))), (5, None)];
        let cases = [
            ("分割", split_quantized(1400, Some([value, value]))),
            (
                "発音位置",
                onset_quantized(2, 2400, &[(1, value), (2, value)]),
            ),
            ("結合", merge_quantized(&[1, 2, 3], &[(1, value)])),
        ];
        for (label, command) in cases {
            let without = applied(&command, &doc, &reg);
            let new = applied(&with_settled(command, &settled), &doc, &reg);
            for (id, expected) in settled {
                let expected = quantize_span(expected);
                assert_eq!(quantize_of(&new, id), expected, "{label}、音符 {id}");
                // 自動の値のほかは変えない
                let mut note = note_of(&new, id);
                note.timing.quantize = quantize_of(&doc, id);
                assert_eq!(note, note_of(&without, id), "{label}、音符 {id}");
            }
        }

        // つながっていない前の音符は触らないので、値を渡せる
        let apart = with_settled(
            onset_quantized(4, 5100, &[(4, value)]),
            &[(3, Some((333, 444)))],
        );
        let new = applied(&apart, &doc, &reg);
        assert_eq!(quantize_of(&new, 3), quantize_span(Some((333, 444))));
        // 手の値で切った列の、まとめない音符にも渡せる
        let (reg, doc) = sm_setup("qsettlecut", quantize_analysis(&[3], &[3]));
        let cut = with_settled(merge_quantized(&[1, 2, 3, 4, 5], &[]), &[(3, None)]);
        assert_eq!(quantize_of(&applied(&cut, &doc, &reg), 3), None);
    }

    #[test]
    fn settled_with_a_bad_value_or_note_is_refused() {
        let (reg, doc) = sm_setup("qsettlebad", quantize_analysis(&[1, 2, 3, 4], &[]));
        let value = Some((100, 1));
        let apply = |command: Command| command.apply_to(&doc, &reg.registry);
        // (操作, 触る音符のコマンド, 触る音符の識別子)
        let commands = [
            ("分割", split_quantized(1400, Some([value, value])), vec![1]),
            (
                "発音位置",
                onset_quantized(2, 2400, &[(1, value), (2, value)]),
                vec![1, 2],
            ),
            (
                "結合",
                merge_quantized(&[1, 2, 3], &[(1, value)]),
                vec![1, 2, 3],
            ),
        ];
        for (label, command, touched) in commands {
            let settled = |values: &[(u64, Quantize)]| apply(with_settled(command.clone(), values));
            assert!(settled(&[(4, value)]).is_some(), "{label}");
            assert_eq!(settled(&[(4, Some((100, 0)))]), None, "{label}、長さ 0");
            assert_eq!(settled(&[(4, value), (4, value)]), None, "{label}、重複");
            // 6 は、分割でできる後ろの音符の識別子
            for id in [6, 99] {
                assert_eq!(settled(&[(id, None)]), None, "{label}、ない音符 {id}");
            }
            for id in touched {
                assert_eq!(settled(&[(id, value)]), None, "{label}、触る音符 {id}");
            }
            assert_eq!(settled(&[(5, value)]), None, "{label}、自動の値のない音符");
            assert_eq!(settled(&[(5, None)]), None, "{label}、自動の値のない音符");
        }
    }

    // ---- MoveNoteOnset (f123 O5・O6・O10〜O13) ----

    fn move_onset(note: u64, at: u64) -> Command {
        move_onset_with(note, at, &[])
    }

    /// `timings` は (音符の識別子, 開始位置, 長さ)。
    fn move_onset_with(note: u64, at: u64, timings: &[(u64, i64, u64)]) -> Command {
        Command::MoveNoteOnset {
            track: T1,
            note: NoteId(note),
            at: SourceFrame(at),
            timings: timings
                .iter()
                .map(|(id, start, len)| (NoteId(*id), timing_span(*start, *len)))
                .collect(),
            quantizes: Vec::new(),
            settled: Vec::new(),
        }
    }

    /// フレーズ 1 に接する音符 1 (1000..2000) と 2 (2000..3000)、フレーズ 2 に音符 3 (5000..6000)。
    /// `edit` で音符 1・2 を変える。
    fn onset_analysis(edit: impl Fn(&mut Note)) -> VocalAnalysis {
        let mut pair = vec![
            pm_note(1, 1000, 2000, 6000.0),
            pm_note(2, 2000, 3000, 6200.0),
        ];
        pair.iter_mut().for_each(edit);
        sm_analysis(vec![pair, vec![pm_note(3, 5000, 6000, 6400.0)]], 4)
    }

    /// `note` の `src` と解析値のタイミングが `start..end` で、境界の印が `marked`。
    #[track_caller]
    fn assert_note_bounds(note: &Note, start: u64, end: u64, marked: bool) {
        assert_eq!(note.src, range(start, end), "src");
        assert_eq!(note.timing.base, span_of(start, end - start), "timing.base");
        assert_eq!(note.boundaries_edited, marked, "境界の印");
    }

    #[test]
    fn o5_move_note_onset_moves_the_start_and_the_end_of_the_joined_previous_note() {
        let (reg, doc) = sm_setup("o5joined", onset_analysis(|_| {}));
        for at in [2400, 1700] {
            let new = applied(&move_onset(2, at), &doc, &reg);
            assert_note_bounds(&note_of(&new, 1), 1000, at, true);
            assert_note_bounds(&note_of(&new, 2), at, 3000, true);
            assert_eq!(note_of(&new, 1).timing.manual, None);
            assert_eq!(note_of(&new, 2).timing.manual, None);
            // 触らない音符のフレーズは共有する
            let (old_phrases, new_phrases) = (phrase_arcs(&doc), phrase_arcs(&new));
            assert!(Arc::ptr_eq(&old_phrases[1], &new_phrases[1]));
            assert_eq!(sm_layout(&new), [vec![1, 2], vec![3]]);
            assert_eq!(sm_analysis_of(&new).next_note_id, NoteId(4));
        }
    }

    #[test]
    fn o6_move_note_onset_does_not_change_a_previous_note_after_a_gap() {
        let analysis = sm_analysis(
            vec![
                vec![pm_note(1, 1000, 2000, 6000.0)],
                vec![pm_note(2, 2100, 3000, 6200.0)],
            ],
            3,
        );
        let (reg, doc) = sm_setup("o6gap", analysis);
        for at in [2000, 2050, 2400] {
            let new = applied(&move_onset(2, at), &doc, &reg);
            assert_note_bounds(&note_of(&new, 2), at, 3000, true);
            assert!(Arc::ptr_eq(&phrase_arcs(&doc)[0], &phrase_arcs(&new)[0]));
        }
        // 前の音符の終わりより前と、前の音符の始まりの位置は、何も変えない
        for at in [1999, 1000] {
            assert_eq!(
                move_onset(2, at).apply_to(&doc, &reg.registry),
                None,
                "{at}"
            );
        }

        // 同じフレーズの中の間のある前の音符も変えない
        let analysis = sm_analysis(
            vec![vec![
                pm_note(1, 1000, 2000, 6000.0),
                pm_note(2, 2100, 3000, 6200.0),
            ]],
            3,
        );
        let (reg, doc) = sm_setup("o6gapsame", analysis);
        let new = applied(&move_onset(2, 2000), &doc, &reg);
        assert_eq!(note_of(&new, 1), note_of(&doc, 1));
        assert_note_bounds(&note_of(&new, 2), 2000, 3000, true);
        assert_eq!(move_onset(2, 1999).apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn o13_move_note_onset_changes_a_joined_previous_note_in_another_phrase() {
        let analysis = sm_analysis(
            vec![
                vec![pm_note(1, 1000, 2000, 6000.0)],
                vec![pm_note(2, 2000, 3000, 6200.0)],
                vec![pm_note(3, 5000, 6000, 6400.0)],
            ],
            4,
        );
        let (reg, doc) = sm_setup("o13phrases", analysis);
        // 後ろへも前へも、前のフレーズの音符の終わりが一緒に動く
        for at in [2400, 1700] {
            let new = applied(&move_onset(2, at), &doc, &reg);
            assert_note_bounds(&note_of(&new, 1), 1000, at, true);
            assert_note_bounds(&note_of(&new, 2), at, 3000, true);
            assert_eq!(sm_layout(&new), [vec![1], vec![2], vec![3]]);
            assert!(Arc::ptr_eq(&phrase_arcs(&doc)[2], &phrase_arcs(&new)[2]));
        }
        // 前のフレーズの音符に渡した値も書く
        let both = applied(
            &move_onset_with(2, 2400, &[(1, 500, 700), (2, 1200, 800)]),
            &doc,
            &reg,
        );
        assert_eq!(note_of(&both, 1).timing.manual, Some(timing_span(500, 700)));
        assert_eq!(
            note_of(&both, 2).timing.manual,
            Some(timing_span(1200, 800))
        );
    }

    #[test]
    fn move_note_onset_can_join_notes_of_two_phrases_so_that_they_merge() {
        let analysis = sm_analysis(
            vec![
                vec![pm_note(1, 1000, 2000, 6000.0)],
                vec![pm_note(2, 2100, 3000, 6200.0)],
                vec![pm_note(3, 5000, 6000, 6400.0)],
            ],
            4,
        );
        let (reg, doc) = sm_setup("onsetmerge", analysis);
        assert_eq!(
            merge(&[1, 2]).apply_to(&doc, &reg.registry),
            None,
            "間があるうちは結合できない"
        );
        let joined = applied(&move_onset(2, 2000), &doc, &reg);
        let merged = applied(&merge(&[1, 2]), &joined, &reg);
        assert_eq!(sm_layout(&merged), [vec![1], vec![3]]);
        assert_note_bounds(&note_of(&merged, 1), 1000, 3000, true);
        assert!(Arc::ptr_eq(&phrase_arcs(&doc)[2], &phrase_arcs(&merged)[1]));
    }

    #[test]
    fn o10_move_note_onset_keeps_the_pitch_and_the_other_values() {
        let analysis = onset_analysis(|note| {
            note.center.auto = Some(Cents(6020.0));
            note.center.manual = Some(Cents(6100.0));
            note.modulation_scale.manual = Some(0.5);
            note.drift_scale.manual = Some(1.5);
            note.gain_db.manual = Some(-3.0);
            note.muted = true;
            note.confidence = 0.25;
            note.tags = BTreeSet::from([vox_model::ExpressionTag::Vibrato]);
        });
        let (reg, doc) = sm_setup("o10values", analysis);
        let new = applied(&move_onset(2, 2400), &doc, &reg);

        for (id, start, end) in [(1, 1000, 2400), (2, 2400, 3000)] {
            let mut expected = note_of(&doc, id);
            expected.src = range(start, end);
            expected.timing.base = span_of(start, end - start);
            expected.boundaries_edited = true;
            assert_eq!(note_of(&new, id), expected, "音符 {id}");
        }
        assert_eq!(sm_analysis_of(&new).frames, sm_analysis_of(&doc).frames);
    }

    #[test]
    fn o11_move_note_onset_writes_the_timing_values_to_the_touched_notes() {
        let (reg, doc) = sm_setup("o11values", onset_analysis(|_| {}));
        let both = applied(
            &move_onset_with(2, 2400, &[(1, 500, 700), (2, 1200, 800)]),
            &doc,
            &reg,
        );
        assert_eq!(note_of(&both, 1).timing.manual, Some(timing_span(500, 700)));
        assert_eq!(
            note_of(&both, 2).timing.manual,
            Some(timing_span(1200, 800))
        );
        let one = applied(&move_onset_with(2, 2400, &[(2, 1200, 800)]), &doc, &reg);
        assert_eq!(note_of(&one, 1).timing.manual, None);
        assert_eq!(note_of(&one, 2).timing.manual, Some(timing_span(1200, 800)));
    }

    #[test]
    fn o6_move_note_onset_refuses_the_positions_outside_the_two_notes() {
        let (reg, doc) = sm_setup("o6refuse", onset_analysis(|_| {}));
        let apply = |command: Command| command.apply_to(&doc, &reg.registry);

        assert_eq!(apply(move_onset(9, 2400)), None, "ない音符");
        assert_eq!(apply(move_onset(2, 2000)), None, "今の始まり");
        // その音符の終わりの手前まで
        let last = applied(&move_onset(2, 2999), &doc, &reg);
        assert_note_bounds(&note_of(&last, 2), 2999, 3000, true);
        assert_eq!(apply(move_onset(2, 3000)), None);
        assert_eq!(apply(move_onset(2, 3001)), None);
        // つながった前の音符の始まりより後ろまで
        let first = applied(&move_onset(2, 1001), &doc, &reg);
        assert_note_bounds(&note_of(&first, 1), 1000, 1001, true);
        assert_eq!(apply(move_onset(2, 1000)), None);
        assert_eq!(apply(move_onset(2, 999)), None);
        // 前の音符がなければ、0 まで動かせる
        let head = applied(&move_onset(1, 0), &doc, &reg);
        assert_note_bounds(&note_of(&head, 1), 0, 2000, true);
        assert_eq!(note_of(&head, 2), note_of(&doc, 2));
        assert!(apply(move_onset(1, 1999)).is_some());
        assert_eq!(apply(move_onset(1, 2000)), None);

        assert_only_an_analyzed_cover_vocal_is_accepted(&doc, &reg, |track| {
            Command::MoveNoteOnset {
                track,
                note: NoteId(2),
                at: SourceFrame(2400),
                timings: Vec::new(),
                quantizes: Vec::new(),
                settled: Vec::new(),
            }
        });
    }

    #[test]
    fn o11_move_note_onset_refuses_wrong_timing_values() {
        let (reg, doc) = sm_setup("o11refuse", onset_analysis(|_| {}));
        let apply = |command: Command| command.apply_to(&doc, &reg.registry);
        assert!(apply(move_onset_with(2, 2400, &[(2, 100, 1)])).is_some());
        assert_eq!(
            apply(move_onset_with(2, 2400, &[(2, 100, 0)])),
            None,
            "長さ 0"
        );
        assert_eq!(
            apply(move_onset_with(2, 2400, &[(2, 100, 1), (2, 100, 1)])),
            None,
            "同じ識別子の重複"
        );
        assert_eq!(
            apply(move_onset_with(2, 2400, &[(3, 100, 1)])),
            None,
            "触らない音符"
        );
        assert_eq!(
            apply(move_onset_with(2, 2400, &[(99, 100, 1)])),
            None,
            "ない音符"
        );
        // 間のある前の音符は触らない音符
        let analysis = sm_analysis(
            vec![vec![
                pm_note(1, 1000, 2000, 6000.0),
                pm_note(2, 2100, 3000, 6200.0),
            ]],
            3,
        );
        let (reg, gapped) = sm_setup("o11gap", analysis);
        assert_eq!(
            move_onset_with(2, 2400, &[(1, 100, 1)]).apply_to(&gapped, &reg.registry),
            None
        );
    }

    #[test]
    fn o11_move_note_onset_needs_a_value_for_every_touched_note_with_a_manual_value() {
        // 押した音符が手の値を持つ
        let analysis = onset_analysis(|note| {
            if note.id == NoteId(2) {
                note.timing.manual = Some(timing_span(2000, 1000));
            }
        });
        let (reg, doc) = sm_setup("o11manual2", analysis);
        let apply = |command: Command| command.apply_to(&doc, &reg.registry);
        assert_eq!(apply(move_onset(2, 2400)), None);
        assert_eq!(apply(move_onset_with(2, 2400, &[(1, 1000, 1000)])), None);
        assert!(apply(move_onset_with(2, 2400, &[(2, 2000, 1000)])).is_some());

        // つながった前の音符が手の値を持つ
        let analysis = onset_analysis(|note| {
            if note.id == NoteId(1) {
                note.timing.manual = Some(timing_span(1000, 1000));
            }
        });
        let (reg, doc) = sm_setup("o11manual1", analysis);
        let apply = |command: Command| command.apply_to(&doc, &reg.registry);
        assert_eq!(apply(move_onset(2, 2400)), None);
        assert_eq!(apply(move_onset_with(2, 2400, &[(2, 2000, 1000)])), None);
        assert!(apply(move_onset_with(2, 2400, &[(1, 1000, 1000)])).is_some());

        // 間のある前の音符の手の値は、値を渡さなくてよい (変えない)
        let mut first = pm_note(1, 1000, 2000, 6000.0);
        first.timing.manual = Some(timing_span(1000, 1000));
        let analysis = sm_analysis(vec![vec![first, pm_note(2, 2100, 3000, 6200.0)]], 3);
        let (reg, doc) = sm_setup("o11manualgap", analysis);
        let new = applied(&move_onset(2, 2400), &doc, &reg);
        assert_eq!(note_of(&new, 1), note_of(&doc, 1));
    }

    /// 音符 1 (1000..2000) と 2 (2000..3000) が接し、それぞれ 1 区間の描いたカーブを持つ解析結果。
    fn onset_curves(first: &[(u64, f64)], second: &[(u64, f64)]) -> VocalAnalysis {
        onset_analysis(|note| {
            let points = if note.id == NoteId(1) { first } else { second };
            note.curve_override = Some(curve_of(&[points], note.src));
        })
    }

    /// 描いたカーブの 1 区間の点 (元音源時刻, 相対値)。
    type Points = &'static [(u64, f64)];

    #[test]
    fn o12_move_note_onset_cuts_the_curve_outside_the_new_range() {
        let first: Points = &[(1500, 0.0), (1900, 40.0)];
        // 後ろへ動かす: 押した音符のカーブの 2400 より前を切る。 前の音符のカーブは、広がっても足さない
        let cases: [(Points, Points); 3] = [
            // 点が新しい境ちょうど
            (
                &[(2100, 0.0), (2400, 30.0), (2800, 70.0)],
                &[(2400, 30.0), (2800, 70.0)],
            ),
            // 点が新しい境の 1 フレーム前 (2399 は切る側で、境には 2399 と 2500 の間の値を加える)
            (
                &[(2100, 0.0), (2399, 10.0), (2500, 111.0)],
                &[(2400, 11.0), (2500, 111.0)],
            ),
            // またぐ区間には、境に補間の点を加える
            (&[(2200, 0.0), (2600, 40.0)], &[(2400, 20.0), (2600, 40.0)]),
        ];
        for (second, expected) in cases {
            let (reg, doc) = sm_setup("o12back", onset_curves(first, second));
            let new = applied(&move_onset(2, 2400), &doc, &reg);
            assert_curve_points(&curve_points(&note_of(&new, 2)), &[expected]);
            assert_curve_points(&curve_points(&note_of(&new, 1)), &[first]);
        }

        // 前へ動かす: 前の音符のカーブの 1700 以後を切る。 押した音符のカーブは、広がっても足さない
        let second: Points = &[(2200, 0.0), (2600, 40.0)];
        let cases: [(Points, Points); 3] = [
            // 点が新しい境ちょうど (1700 は切る側で、1699 に 1500 と 1700 の間の値を加える)
            (
                &[(1500, 0.0), (1700, 20.0), (1900, 40.0)],
                &[(1500, 0.0), (1699, 19.9)],
            ),
            // 点が新しい境の 1 フレーム前
            (
                &[(1500, 0.0), (1699, 10.0), (1900, 40.0)],
                &[(1500, 0.0), (1699, 10.0)],
            ),
            (&[(1500, 0.0), (1900, 40.0)], &[(1500, 0.0), (1699, 19.9)]),
        ];
        for (first, expected) in cases {
            let (reg, doc) = sm_setup("o12forth", onset_curves(first, second));
            let new = applied(&move_onset(2, 1700), &doc, &reg);
            assert_curve_points(&curve_points(&note_of(&new, 1)), &[expected]);
            assert_curve_points(&curve_points(&note_of(&new, 2)), &[second]);
        }
    }

    #[test]
    fn o12_move_note_onset_releases_the_held_correction_when_the_curve_is_gone() {
        let held = |mut analysis: VocalAnalysis| {
            let mut notes = analysis.phrases[0].notes().to_vec();
            for note in &mut notes {
                note.center.auto = Some(Cents(6300.0));
                note.pitch_correction_held = true;
            }
            analysis.phrases[0] = Arc::new(Phrase::new(notes).unwrap());
            analysis
        };
        // 後ろへ動かすと、押した音符のカーブがすべて消える
        let analysis = held(onset_curves(
            &[(1500, 0.0), (1900, 40.0)],
            &[(2000, 0.0), (2100, 10.0)],
        ));
        let (reg, doc) = sm_setup("o12held2", analysis);
        let new = applied(&move_onset(2, 2400), &doc, &reg);
        assert_eq!(note_of(&new, 2).curve_override, None);
        assert!(!note_of(&new, 2).pitch_correction_held);
        // カーブが残る前の音符の印は残る
        assert!(note_of(&new, 1).pitch_correction_held);

        // 前へ動かすと、前の音符のカーブがすべて消える
        let analysis = held(onset_curves(
            &[(1800, 0.0), (1900, 10.0)],
            &[(2200, 0.0), (2600, 40.0)],
        ));
        let (reg, doc) = sm_setup("o12held1", analysis);
        let new = applied(&move_onset(2, 1700), &doc, &reg);
        assert_eq!(note_of(&new, 1).curve_override, None);
        assert!(!note_of(&new, 1).pitch_correction_held);
        assert!(note_of(&new, 2).pitch_correction_held);
    }

    #[test]
    fn o14_move_note_onset_is_reapplied_to_the_base_in_a_transaction() {
        assert_eq!(move_onset(2, 2400).setting_target(), Some(T1));
        let tmp = crate::test_support::TempDir::new("o14tx");
        let path = tmp.write(
            "source.wav",
            &vox_testkit::wav_pcm16(1, 48000, &[0i16; 48000]),
        );
        let mut session = crate::Session::new(crate::test_support::config(tmp.cache_dir()));
        crate::test_support::load_and_wait(&mut session, TrackRole::CoverVocal, &path);
        let source = session.document().tracks()[0].source;
        let mut analysis = onset_curves(&[(1500, 0.0), (1900, 40.0)], &[(2000, 0.0), (2100, 10.0)]);
        let mut notes = analysis.phrases[0].notes().to_vec();
        notes[1].center.auto = Some(Cents(6300.0));
        notes[1].pitch_correction_held = true;
        analysis.phrases[0] = Arc::new(Phrase::new(notes).unwrap());
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, source, "a".to_string());
        let doc = doc.with_track_analysis(T1, Some(analysis));
        session.reset_for_test(doc.unwrap());
        let base = (**session.document()).clone();

        assert!(session.begin_transaction());
        session.update_transaction_from_base(move_onset(2, 2400));
        assert_eq!(note_of(session.document(), 2).curve_override, None);
        assert!(!note_of(session.document(), 2).pitch_correction_held);
        // 当て直すので、前の版で切ったカーブと外れた印が戻る
        session.update_transaction_from_base(move_onset(2, 1700));
        assert_curve_points(
            &curve_points(&note_of(session.document(), 2)),
            &[&[(2000, 0.0), (2100, 10.0)]],
        );
        assert!(note_of(session.document(), 2).pitch_correction_held);
        assert_curve_points(
            &curve_points(&note_of(session.document(), 1)),
            &[&[(1500, 0.0), (1699, 19.9)]],
        );
        session.revert_transaction_draft();
        assert_eq!(**session.document(), base);
        assert!(!session.commit_transaction());
        assert_eq!(session.history_len(), 0);

        assert!(session.begin_transaction());
        session.update_transaction_from_base(move_onset(2, 2400));
        session.update_transaction_from_base(move_onset(2, 1700));
        assert!(session.commit_transaction());
        assert_eq!(session.history_len(), 1);
        assert_note_bounds(&note_of(session.document(), 2), 1700, 3000, true);
        assert!(session.undo());
        assert_eq!(**session.document(), base);
    }
}
