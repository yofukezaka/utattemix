//! ボーカルの解析結果 (音符、フレーズ、解析のフレームの値) のデータ型。
//!
//! 浮動小数点の値はすべて有限とする。 保存形式 (JSON) が有限でない値を持てないため、
//! 作る側がこれを守る。 この制約は型では強制しない (`AnalysisFrames::new` だけが検査する)。

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use crate::source::hex_digit;
use crate::{Cents, CurveOverride, FrameCount, SourceRange, TrackFrame};

/// トラックの中で一意な音符の識別子。 1 以上で、`VocalAnalysis::next_note_id` より小さい。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId(pub u64);

/// 解析値 (`base`)・自動補正値 (`auto`)・手動値 (`manual`) の層を持つ値。
/// 有効値は `manual` があればそれ、なければ `auto`、どちらもなければ `base`。
#[derive(Debug, Clone, PartialEq)]
pub struct Layered<T> {
    pub base: T,
    pub auto: Option<T>,
    pub manual: Option<T>,
}

impl<T: Copy> Layered<T> {
    /// 有効値。 `manual`、`auto`、`base` の順で、値を持つ最初のもの。
    pub fn effective(&self) -> T {
        self.manual.or(self.auto).unwrap_or(self.base)
    }
}

/// 出力上の範囲。 開始位置 (`TrackFrame`) と長さ (`FrameCount`)。 長さは 1 以上 (再生の列 (`PlaybackSegment`) の、
/// 空の音源の要素だけは 0)。
///
/// 音符の時刻 (`TimingLayers` の中の値) では、開始位置は開始位置補正を 0 としたときの出力時刻で、
/// トラックの開始位置補正を足していない (`TrackFrame` の値として持つ)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputSpan {
    pub start: TrackFrame,
    pub len: FrameCount,
}

/// 音符の出力上の位置と長さの層。 解析値 (`base`)・自動の値 (`quantize`)・手動値 (`manual`) を持つ。
/// 有効値は `manual` があればそれ、なければ `quantize`、どちらもなければ `base`。
/// `quantize` の開始位置は限界に収めた後の位置、長さは希望の長さ。
///
/// 開始位置は、開始位置補正を 0 としたときの出力時刻 (`TrackFrame` の値として持つが、開始位置補正を足して
/// いない)。 画面に置くときに、表示の時間の基準の開始位置補正を足す。 長さは補正に関係しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingLayers {
    pub base: OutputSpan,
    pub quantize: Option<OutputSpan>,
    pub manual: Option<OutputSpan>,
}

impl TimingLayers {
    /// 有効値。 `manual`、`quantize`、`base` の順で、値を持つ最初のもの。
    pub fn effective(&self) -> OutputSpan {
        self.manual.or(self.quantize).unwrap_or(self.base)
    }
}

/// 音符につける表現の種類。 `Ord` の順 (`Vibrato`、`Scoop`、`Fall`) で書き出す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExpressionTag {
    Vibrato,
    Scoop,
    Fall,
}

/// ボーカル編集で操作する音符。
///
/// `center`・`modulation_scale`・`drift_scale`・`gain_db` の `base` と `manual`、`confidence` は
/// すべて有限の値とし、`confidence` は 0.0 以上 1.0 以下とする。
/// `center` は解析値 (`base`)・自動補正値 (`auto`)・手動値 (`manual`) を持ち、分割・結合で `auto` も引き継ぐ。
/// `center.auto` は値を持つなら有限。 ほかの層 (`modulation_scale`・`drift_scale`・`gain_db`) の `auto` は常に `None`。
/// `has_manual_edit` は `auto` と `timing.quantize` を見ない (自動補正の値は手で直した値ではない)。
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: NoteId,
    /// 元音源上の範囲。 解析の後は、分割・結合と発音位置の修正 (始まりと、つながった前の音符の終わりを動かす) で変わる。
    pub src: SourceRange,
    pub center: Layered<Cents>,
    /// 揺れの倍率。 解析値 (`base`) は常に 1.0 (`pitch_shift_curve` と `has_render_edit` はこの決まりの下で一致する)。
    /// 解析は 1.0 を置き、`project.json` と `history.bin` の読み込みは 1.0 以外の有限の値を 1.0 にそろえる。
    pub modulation_scale: Layered<f64>,
    /// ドリフトの倍率。 解析値 (`base`) は常に 1.0 (`modulation_scale` と同じ)。
    pub drift_scale: Layered<f64>,
    pub gain_db: Layered<f64>,
    pub confidence: f64,
    pub tags: BTreeSet<ExpressionTag>,
    pub timing: TimingLayers,
    pub muted: bool,
    /// 手で描いたピッチカーブ。 なければ `None`。 点の相対値は有効な中心音高からで、`CurveOverride::new` にこの音符の `src` を
    /// 渡して作った値 (すべての点が `src` の中にある)。
    pub curve_override: Option<CurveOverride>,
    /// 分割・結合でできた音符と、発音位置の修正で始まりか終わりが動いた音符なら真。 `has_manual_edit` を真にして、
    /// 解析し直しで音符の識別子と境界を残す印。
    pub boundaries_edited: bool,
    /// 補正の保留の印。 お手本なしのピッチ補正が `center.auto` を書いた、手で直した音符 (`center.manual` を持たないもの) に付き、
    /// 印がある間は `center.auto` を有効な中心音高に使わない (`effective_center`)。 補正のコマンドだけが付ける。
    /// 印が真なら `center.auto` を持ち、`center.manual` を持たず、`is_hand_edited` が真 (崩れる編集は `settle_correction_hold` で印を外す)。
    /// `has_manual_edit` と `is_hand_edited` は印を見ない。
    pub pitch_correction_held: bool,
}

impl Note {
    /// 音符の有効な中心音高。 `center.manual` があればその値。 なければ、補正の保留の印があれば `center.base`、
    /// 印がなければ `center.auto`、それもなければ `center.base`。 レンダラー・キャッシュの鍵・描いたカーブ・画面は、
    /// 中心音高を必ずこの関数で求める (`Layered::effective` を中心音高に使わない)。
    pub fn effective_center(&self) -> Cents {
        if let Some(manual) = self.center.manual {
            return manual;
        }
        if self.pitch_correction_held {
            return self.center.base;
        }
        self.center.auto.unwrap_or(self.center.base)
    }

    /// 補正の保留の印の不変条件を整える。 印が真で、`center.auto` がない、`center.manual` がある、手で直した音符
    /// (`is_hand_edited`) でない、のどれかなら印を外す。 印が偽なら何もしない。 音符を変える編集の出口で呼ぶ。
    pub fn settle_correction_hold(&mut self) {
        if self.pitch_correction_held
            && (self.center.auto.is_none()
                || self.center.manual.is_some()
                || !self.is_hand_edited())
        {
            self.pitch_correction_held = false;
        }
    }

    /// 手で直した値を持つか。 `Layered` のどれかの `manual`、または `timing.manual` が値を持つか、
    /// `muted` が真か、描いたカーブ (`curve_override`) があるか、境界の印 (`boundaries_edited`) が真なら真。
    pub fn has_manual_edit(&self) -> bool {
        self.center.manual.is_some()
            || self.modulation_scale.manual.is_some()
            || self.drift_scale.manual.is_some()
            || self.gain_db.manual.is_some()
            || self.timing.manual.is_some()
            || self.muted
            || self.curve_override.is_some()
            || self.boundaries_edited
    }

    /// 音を作り直す編集値を持つか。 中心音高・揺れの倍率・ドリフトの倍率のどれかで有効値が解析値と
    /// 一致しないか、`muted` が真か、描いたカーブ (`curve_override`) があれば真。 値の一致は `f64` の `==` で判定する (許容差なし。
    /// `-0.0` と `0.0` は一致、NaN は不一致)。 音量と開始位置・長さは見ない。
    pub fn has_render_edit(&self) -> bool {
        self.effective_center() != self.center.base
            || self.modulation_scale.effective() != self.modulation_scale.base
            || self.drift_scale.effective() != self.drift_scale.base
            || self.muted
            || self.curve_override.is_some()
    }

    /// 「手で直した音符」とみなすか。 チェックを付けない音符 (f072) と、補正の保留の印 (f080) の範囲に使う。 合意要件 20 の 4 条件で、
    /// 中心音高の手動値 (`center.manual`、解析値と同じ値でも)、描いたカーブ (`curve_override`)、
    /// 揺れ・ドリフトの倍率の有効値が 1.0 でないこと、`muted` のどれかなら真。
    /// `has_manual_edit` (手で直した線の範囲) とは違い、開始位置・長さ (`timing.manual`)、音量 (`gain_db.manual`)、
    /// 境界の印 (`boundaries_edited`) だけでは偽になる。
    pub fn is_hand_edited(&self) -> bool {
        self.center.manual.is_some()
            || self.curve_override.is_some()
            || self.modulation_scale.effective() != 1.0
            || self.drift_scale.effective() != 1.0
            || self.muted
    }

    /// 上書き (手で直した値を消して補正し直す操作) で消す手の値を 1 つ以上持つか。 中心音高の手動値、描いたカーブ、
    /// 揺れの倍率の手の値、ふらつきの倍率の手の値、開始位置と長さの手の値 (`timing.manual`) のどれかなら真。
    /// `has_manual_edit` と違い、無音、境界の印、音量だけでは偽になる。 `is_hand_edited` と違い、開始位置と長さも数え、
    /// 無音は数えない。
    pub fn has_overwritable_edit(&self) -> bool {
        self.center.manual.is_some()
            || self.curve_override.is_some()
            || self.modulation_scale.manual.is_some()
            || self.drift_scale.manual.is_some()
            || self.timing.manual.is_some()
    }

    /// 解析し直し (`ApplyAnalysis`) で補正の値 (`center.auto`) を残す音符か。 `curve_override` が値を持つなら真。
    /// お手本なしのピッチ補正の取り消しはすべての音符の値を消すので、この関数を使わない。
    pub fn keeps_pitch_correction_on_reanalysis(&self) -> bool {
        self.curve_override.is_some()
    }
}

/// 1 つ以上の音符の列 (元音源時刻の順で重ならない)。 `Arc` で共有する単位。
#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    notes: Vec<Note>,
}

impl Phrase {
    /// 音符の列からフレーズを作る。 空の列、元音源時刻の順でない列、
    /// 前の音符の `src.end` が次の音符の `src.start` より大きい (重なる) 列は `None`。
    pub fn new(notes: Vec<Note>) -> Option<Phrase> {
        if notes.is_empty() {
            return None;
        }
        let in_order = notes
            .windows(2)
            .all(|pair| pair[0].src.end <= pair[1].src.start);
        in_order.then_some(Phrase { notes })
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// 中身がビット単位で同じか。 音符の列の長さと各音符のすべての項目が一致すれば真。
    /// `f64` は `to_bits` で比べるので、`-0.0` と `0.0` は違う中身で、NaN は同じビット列なら同じ中身。
    pub fn same_bits(&self, other: &Phrase) -> bool {
        self.notes.len() == other.notes.len()
            && self
                .notes
                .iter()
                .zip(&other.notes)
                .all(|(left, right)| note_same_bits(left, right))
    }

    /// 中身をビット単位で `state` に流す。 `same_bits` が真の 2 つは同じ列を流す。
    /// ハッシュは候補を絞るだけで、一致の判定は `same_bits` で行う。
    pub fn hash_bits<H: std::hash::Hasher>(&self, state: &mut H) {
        use std::hash::Hash;
        self.notes.len().hash(state);
        for note in &self.notes {
            note_hash_bits(note, state);
        }
    }
}

// `Note` と、その項目の型の比較・ハッシュは、構造体を項目ごとに分解して受け取る。
// 項目を足すと分解のパターンがコンパイルエラーになり、比較とハッシュの更新漏れに気づける。

fn f64_same_bits(left: f64, right: f64) -> bool {
    left.to_bits() == right.to_bits()
}

fn option_same_bits<T: Copy>(
    left: Option<T>,
    right: Option<T>,
    same: impl Fn(T, T) -> bool,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => same(left, right),
        _ => false,
    }
}

fn layered_same_bits<T: Copy>(
    left: &Layered<T>,
    right: &Layered<T>,
    same: impl Fn(T, T) -> bool + Copy,
) -> bool {
    let Layered { base, auto, manual } = left;
    let Layered {
        base: other_base,
        auto: other_auto,
        manual: other_manual,
    } = right;
    same(*base, *other_base)
        && option_same_bits(*auto, *other_auto, same)
        && option_same_bits(*manual, *other_manual, same)
}

fn cents_same_bits(left: Cents, right: Cents) -> bool {
    f64_same_bits(left.0, right.0)
}

fn span_same_bits(left: OutputSpan, right: OutputSpan) -> bool {
    let OutputSpan { start, len } = left;
    let OutputSpan {
        start: other_start,
        len: other_len,
    } = right;
    start == other_start && len == other_len
}

fn timing_same_bits(left: &TimingLayers, right: &TimingLayers) -> bool {
    let TimingLayers {
        base,
        quantize,
        manual,
    } = left;
    let TimingLayers {
        base: other_base,
        quantize: other_quantize,
        manual: other_manual,
    } = right;
    span_same_bits(*base, *other_base)
        && option_same_bits(*quantize, *other_quantize, span_same_bits)
        && option_same_bits(*manual, *other_manual, span_same_bits)
}

fn curve_same_bits(left: &CurveOverride, right: &CurveOverride) -> bool {
    let (left_spans, right_spans) = (left.spans(), right.spans());
    left_spans.len() == right_spans.len()
        && left_spans.iter().zip(right_spans).all(|(left, right)| {
            let (left_points, right_points) = (left.points(), right.points());
            left_points.len() == right_points.len()
                && left_points
                    .iter()
                    .zip(right_points)
                    .all(|(left, right)| left.0 == right.0 && cents_same_bits(left.1, right.1))
        })
}

fn note_same_bits(left: &Note, right: &Note) -> bool {
    let Note {
        id,
        src,
        center,
        modulation_scale,
        drift_scale,
        gain_db,
        confidence,
        tags,
        timing,
        muted,
        curve_override,
        boundaries_edited,
        pitch_correction_held,
    } = left;
    let Note {
        id: other_id,
        src: other_src,
        center: other_center,
        modulation_scale: other_modulation_scale,
        drift_scale: other_drift_scale,
        gain_db: other_gain_db,
        confidence: other_confidence,
        tags: other_tags,
        timing: other_timing,
        muted: other_muted,
        curve_override: other_curve_override,
        boundaries_edited: other_boundaries_edited,
        pitch_correction_held: other_pitch_correction_held,
    } = right;
    let SourceRange { start, end } = src;
    let SourceRange {
        start: other_start,
        end: other_end,
    } = other_src;
    let curve_matches = match (curve_override, other_curve_override) {
        (None, None) => true,
        (Some(left), Some(right)) => curve_same_bits(left, right),
        _ => false,
    };
    id == other_id
        && start == other_start
        && end == other_end
        && layered_same_bits(center, other_center, cents_same_bits)
        && layered_same_bits(modulation_scale, other_modulation_scale, f64_same_bits)
        && layered_same_bits(drift_scale, other_drift_scale, f64_same_bits)
        && layered_same_bits(gain_db, other_gain_db, f64_same_bits)
        && f64_same_bits(*confidence, *other_confidence)
        && tags == other_tags
        && timing_same_bits(timing, other_timing)
        && muted == other_muted
        && curve_matches
        && boundaries_edited == other_boundaries_edited
        && pitch_correction_held == other_pitch_correction_held
}

fn f64_hash_bits<H: std::hash::Hasher>(value: f64, state: &mut H) {
    use std::hash::Hash;
    value.to_bits().hash(state);
}

fn option_hash_bits<T: Copy, H: std::hash::Hasher>(
    value: Option<T>,
    state: &mut H,
    hash: impl Fn(T, &mut H),
) {
    use std::hash::Hash;
    match value {
        None => 0u8.hash(state),
        Some(value) => {
            1u8.hash(state);
            hash(value, state);
        }
    }
}

fn layered_hash_bits<T: Copy, H: std::hash::Hasher>(
    value: &Layered<T>,
    state: &mut H,
    hash: impl Fn(T, &mut H) + Copy,
) {
    let Layered { base, auto, manual } = value;
    hash(*base, state);
    option_hash_bits(*auto, state, hash);
    option_hash_bits(*manual, state, hash);
}

fn cents_hash_bits<H: std::hash::Hasher>(value: Cents, state: &mut H) {
    f64_hash_bits(value.0, state);
}

fn span_hash_bits<H: std::hash::Hasher>(value: OutputSpan, state: &mut H) {
    use std::hash::Hash;
    let OutputSpan { start, len } = value;
    start.hash(state);
    len.hash(state);
}

fn note_hash_bits<H: std::hash::Hasher>(note: &Note, state: &mut H) {
    use std::hash::Hash;
    let Note {
        id,
        src,
        center,
        modulation_scale,
        drift_scale,
        gain_db,
        confidence,
        tags,
        timing,
        muted,
        curve_override,
        boundaries_edited,
        pitch_correction_held,
    } = note;
    id.hash(state);
    let SourceRange { start, end } = src;
    start.hash(state);
    end.hash(state);
    layered_hash_bits(center, state, cents_hash_bits);
    layered_hash_bits(modulation_scale, state, f64_hash_bits);
    layered_hash_bits(drift_scale, state, f64_hash_bits);
    layered_hash_bits(gain_db, state, f64_hash_bits);
    f64_hash_bits(*confidence, state);
    tags.len().hash(state);
    for tag in tags {
        tag.hash(state);
    }
    let TimingLayers {
        base,
        quantize,
        manual,
    } = timing;
    span_hash_bits(*base, state);
    option_hash_bits(*quantize, state, span_hash_bits);
    option_hash_bits(*manual, state, span_hash_bits);
    muted.hash(state);
    match curve_override {
        None => 0u8.hash(state),
        Some(curve) => {
            1u8.hash(state);
            curve.spans().len().hash(state);
            for span in curve.spans() {
                span.points().len().hash(state);
                for (frame, relative) in span.points() {
                    frame.hash(state);
                    cents_hash_bits(*relative, state);
                }
            }
        }
    }
    boundaries_edited.hash(state);
    pitch_correction_held.hash(state);
}

/// 解析のフレームの値のファイルの内容のハッシュ (blake3 の 32 バイト)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnalysisHash(pub [u8; 32]);

impl fmt::Display for AnalysisHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl AnalysisHash {
    /// 64 桁の小文字 16 進数から作る。 桁数が違う、大文字を含む、16 進数でない文字を含む場合は `None`。
    pub fn from_hex(text: &str) -> Option<AnalysisHash> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = (hex_digit(bytes[2 * index])? << 4) | hex_digit(bytes[2 * index + 1])?;
        }
        Some(AnalysisHash(out))
    }
}

/// 歌ってみたボーカルのトラックが持つ解析結果。
#[derive(Debug, Clone, PartialEq)]
pub struct VocalAnalysis {
    /// 解析のフレームの値のファイルのハッシュ。
    pub frames: AnalysisHash,
    /// フレーズの列。 空でもよい (解析して音符が 0 個だったトラック)。
    pub phrases: Vec<Arc<Phrase>>,
    /// 次に振る音符の識別子 (再利用しない)。
    pub next_note_id: NoteId,
}

/// 解析のフレームの区別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameClass {
    Voiced,
    Unvoiced,
    Silence,
}

/// 解析のフレームごとの値 (列ごとに持つ)。 i 番目のフレームは元音源時刻 i × ホップ。
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisFrames {
    sample_rate: u32,
    hop: u32,
    method_version: u32,
    f0: Vec<Option<Cents>>,
    drift: Vec<Option<Cents>>,
    voiced_probability: Vec<f32>,
    loudness_db: Vec<f32>,
    class: Vec<FrameClass>,
}

impl AnalysisFrames {
    /// 列からフレームの値を作る。 次の場合は `None`。
    /// 列の長さが違う、`hop` が 0、`Voiced` のフレームが F0 を持たない、
    /// `Voiced` でないフレームが F0 を持つ、F0 かドリフトが有限でない、
    /// 有声確率が 0.0〜1.0 の外か NaN、音量が有限でない。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sample_rate: u32,
        hop: u32,
        method_version: u32,
        f0: Vec<Option<Cents>>,
        drift: Vec<Option<Cents>>,
        voiced_probability: Vec<f32>,
        loudness_db: Vec<f32>,
        class: Vec<FrameClass>,
    ) -> Option<AnalysisFrames> {
        let len = class.len();
        let same_length = f0.len() == len
            && drift.len() == len
            && voiced_probability.len() == len
            && loudness_db.len() == len;
        let f0_matches_class = f0
            .iter()
            .zip(&class)
            .all(|(value, class)| value.is_some() == (*class == FrameClass::Voiced));
        let f0_is_finite = f0.iter().flatten().all(|cents| cents.0.is_finite());
        let drift_is_finite = drift.iter().flatten().all(|cents| cents.0.is_finite());
        let probability_in_range = voiced_probability
            .iter()
            .all(|probability| (0.0..=1.0).contains(probability));
        let loudness_is_finite = loudness_db.iter().all(|loudness| loudness.is_finite());
        let valid = hop >= 1
            && same_length
            && f0_matches_class
            && f0_is_finite
            && drift_is_finite
            && probability_in_range
            && loudness_is_finite;
        valid.then_some(AnalysisFrames {
            sample_rate,
            hop,
            method_version,
            f0,
            drift,
            voiced_probability,
            loudness_db,
            class,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn hop(&self) -> u32 {
        self.hop
    }

    pub fn method_version(&self) -> u32 {
        self.method_version
    }

    pub fn f0(&self) -> &[Option<Cents>] {
        &self.f0
    }

    pub fn drift(&self) -> &[Option<Cents>] {
        &self.drift
    }

    pub fn voiced_probability(&self) -> &[f32] {
        &self.voiced_probability
    }

    pub fn loudness_db(&self) -> &[f32] {
        &self.loudness_db
    }

    pub fn class(&self) -> &[FrameClass] {
        &self.class
    }

    /// フレーム数。
    pub fn len(&self) -> usize {
        self.class.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 元音源時刻の順に並んだ音符の列をフレーズの塊に分ける。
/// 前の音符の `src.end` から次の音符の `src.start` までのフレーム数 × 10 が `sample_rate` 以上
/// (100 ms 以上離れている) なら次のフレーズにする。 空の列なら空を返す。
///
/// # Panics
///
/// 音符が元音源時刻の順でない、または重なる (前の `src.end` が次の `src.start` より大きい) とき。
pub fn group_phrases(notes: Vec<Note>, sample_rate: u32) -> Vec<Arc<Phrase>> {
    let mut phrases = Vec::new();
    let mut current: Vec<Note> = Vec::new();
    for note in notes {
        if let Some(previous) = current.last() {
            assert!(
                previous.src.end <= note.src.start,
                "group_phrases: 音符の src が元音源時刻の順でないか、重なっている ({:?} の後に {:?})",
                previous.src,
                note.src
            );
            let gap = note.src.start.0 - previous.src.end.0;
            if gap.saturating_mul(10) >= u64::from(sample_rate) {
                phrases.push(Arc::new(Phrase {
                    notes: std::mem::take(&mut current),
                }));
            }
        }
        current.push(note);
    }
    if !current.is_empty() {
        phrases.push(Arc::new(Phrase { notes: current }));
    }
    phrases
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::SourceFrame;

    /// `Some` であることを確かめて中身を返す。 `None` なら、呼び出し側の行でアサーションが失敗する。
    #[track_caller]
    pub(crate) fn expect_some<T>(value: Option<T>, what: &str) -> T {
        assert!(value.is_some());
        value.expect(what)
    }

    pub(crate) fn layered(base: f64) -> Layered<f64> {
        Layered {
            base,
            auto: None,
            manual: None,
        }
    }

    /// 音符 1。 id 1、`src` 4800..9600 (48000 Hz)。
    pub(crate) fn note1() -> Note {
        Note {
            id: NoteId(1),
            src: SourceRange {
                start: SourceFrame(4800),
                end: SourceFrame(9600),
            },
            center: Layered {
                base: Cents(6900.0),
                auto: None,
                manual: None,
            },
            modulation_scale: layered(1.0),
            drift_scale: layered(1.0),
            gain_db: layered(0.0),
            confidence: 0.75,
            tags: BTreeSet::from([ExpressionTag::Vibrato]),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(4800),
                    len: FrameCount(4800),
                },
                quantize: None,
                manual: None,
            },
            muted: false,
            curve_override: None,
            boundaries_edited: false,
            pitch_correction_held: false,
        }
    }

    /// 音符 2。 id 2、`src` 14400..19200、`center.manual` と `timing.manual` を持つ。
    pub(crate) fn note2() -> Note {
        Note {
            id: NoteId(2),
            src: SourceRange {
                start: SourceFrame(14400),
                end: SourceFrame(19200),
            },
            center: Layered {
                base: Cents(7100.0),
                auto: None,
                manual: Some(Cents(7000.0)),
            },
            confidence: 0.5,
            tags: BTreeSet::from([ExpressionTag::Scoop, ExpressionTag::Fall]),
            timing: TimingLayers {
                base: OutputSpan {
                    start: TrackFrame(14400),
                    len: FrameCount(4800),
                },
                quantize: None,
                manual: Some(OutputSpan {
                    start: TrackFrame(14000),
                    len: FrameCount(5000),
                }),
            },
            ..note1()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::{CurveSpan, SourceFrame};

    /// `src` を `start..end` にした音符 (id は `start` から決める)。
    fn note_at(start: u64, end: u64) -> Note {
        Note {
            id: NoteId(start + 1),
            src: SourceRange {
                start: SourceFrame(start),
                end: SourceFrame(end),
            },
            ..note1()
        }
    }

    fn phrase_sizes(phrases: &[Arc<Phrase>]) -> Vec<usize> {
        phrases.iter().map(|phrase| phrase.notes().len()).collect()
    }

    #[test]
    fn group_phrases_splits_at_exactly_100_ms() {
        // 44100 Hz: 間 4410 フレーム = 100 ms ちょうどで分かれ、4409 では分かれない。
        let split = group_phrases(vec![note_at(0, 4410), note_at(8820, 13230)], 44100);
        assert_eq!(phrase_sizes(&split), vec![1, 1]);
        let joined = group_phrases(vec![note_at(0, 4410), note_at(8819, 13230)], 44100);
        assert_eq!(phrase_sizes(&joined), vec![2]);
        // 48000 Hz: 間 4800 フレームで分かれ、4799 では分かれない。
        let split = group_phrases(vec![note_at(0, 4800), note_at(9600, 14400)], 48000);
        assert_eq!(phrase_sizes(&split), vec![1, 1]);
        let joined = group_phrases(vec![note_at(0, 4800), note_at(9599, 14400)], 48000);
        assert_eq!(phrase_sizes(&joined), vec![2]);
        // 空の列は空。
        assert!(group_phrases(Vec::new(), 48000).is_empty());
    }

    #[test]
    fn group_phrases_keeps_the_notes_in_order_across_phrases() {
        let notes = vec![
            note_at(0, 1000),
            note_at(1000, 2000),
            note_at(20000, 21000),
            note_at(21500, 22000),
        ];
        let phrases = group_phrases(notes.clone(), 48000);
        assert_eq!(phrase_sizes(&phrases), vec![2, 2]);
        let flattened: Vec<Note> = phrases
            .iter()
            .flat_map(|phrase| phrase.notes().to_vec())
            .collect();
        assert_eq!(flattened, notes);
    }

    /// `group_phrases` が panic したか。
    fn group_phrases_panics(notes: Vec<Note>) -> bool {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| group_phrases(notes, 48000)))
            .is_err()
    }

    #[test]
    fn group_phrases_panics_when_the_notes_overlap_or_are_out_of_order() {
        // 重なる (前の end が次の start より 1 大きい)
        assert!(group_phrases_panics(vec![
            note_at(0, 1000),
            note_at(999, 2000)
        ]));
        // 順でない
        assert!(group_phrases_panics(vec![
            note_at(50000, 51000),
            note_at(0, 1000)
        ]));
        // 接する (前の end == 次の start) 列は panic しない
        assert!(!group_phrases_panics(vec![
            note_at(0, 1000),
            note_at(1000, 2000)
        ]));
    }

    fn manual_variants() -> Vec<(&'static str, Note)> {
        let manual = Some(2.0);
        vec![
            (
                "center",
                Note {
                    center: Layered {
                        base: Cents(6900.0),
                        auto: None,
                        manual: Some(Cents(7000.0)),
                    },
                    ..note1()
                },
            ),
            (
                "modulation_scale",
                Note {
                    modulation_scale: Layered {
                        base: 1.0,
                        auto: None,
                        manual,
                    },
                    ..note1()
                },
            ),
            (
                "drift_scale",
                Note {
                    drift_scale: Layered {
                        base: 1.0,
                        auto: None,
                        manual,
                    },
                    ..note1()
                },
            ),
            (
                "gain_db",
                Note {
                    gain_db: Layered {
                        base: 0.0,
                        auto: None,
                        manual,
                    },
                    ..note1()
                },
            ),
            (
                "timing",
                Note {
                    timing: TimingLayers {
                        manual: Some(OutputSpan {
                            start: TrackFrame(1),
                            len: FrameCount(1),
                        }),
                        ..note1().timing
                    },
                    ..note1()
                },
            ),
            (
                "muted",
                Note {
                    muted: true,
                    ..note1()
                },
            ),
            (
                "curve_override",
                Note {
                    curve_override: Some(sample_curve()),
                    ..note1()
                },
            ),
            (
                "boundaries_edited",
                Note {
                    boundaries_edited: true,
                    ..note1()
                },
            ),
        ]
    }

    /// 音符 1 (`src` 4800..9600) の中に収まる、1 区間のカーブ。
    fn sample_curve() -> CurveOverride {
        let span = CurveSpan::new(vec![
            (SourceFrame(5000), Cents(0.0)),
            (SourceFrame(6000), Cents(-40.0)),
        ]);
        assert!(span.is_some());
        let curve = CurveOverride::new(
            vec![span.unwrap()],
            SourceRange {
                start: SourceFrame(4800),
                end: SourceFrame(9600),
            },
        );
        assert!(curve.is_some());
        curve.unwrap()
    }

    #[test]
    fn ns13_has_manual_edit_sees_curve_override_and_boundaries_edited() {
        let with_curve = Note {
            curve_override: Some(sample_curve()),
            ..note1()
        };
        assert!(
            with_curve.has_manual_edit(),
            "curve_override だけを持つ音符は真"
        );
        let with_mark = Note {
            boundaries_edited: true,
            ..note1()
        };
        assert!(
            with_mark.has_manual_edit(),
            "boundaries_edited だけが真の音符は真"
        );
        // どちらもなく、ほかの手で直した値もない音符は偽
        let neither = Note {
            curve_override: None,
            boundaries_edited: false,
            ..note1()
        };
        assert!(!neither.has_manual_edit());
    }

    #[test]
    fn has_manual_edit_is_true_for_each_single_manual_value_and_muted() {
        assert!(!note1().has_manual_edit());
        // 音符 2 (center と timing の manual を持つ) は真。
        assert!(note2().has_manual_edit());
        for (name, note) in manual_variants() {
            assert!(note.has_manual_edit(), "{name} だけを持つ音符は真");
        }
    }

    #[test]
    fn has_overwritable_edit_is_true_only_for_the_five_hand_values() {
        // 5 つの手の値のどれか 1 つなら真。 音量、無音、境界の印は、上書きで消さないので偽
        for (name, note) in manual_variants() {
            let kept = matches!(name, "gain_db" | "muted" | "boundaries_edited");
            assert_eq!(note.has_overwritable_edit(), !kept, "{name}");
        }
        let all = Note {
            center: Layered {
                base: Cents(6900.0),
                auto: None,
                manual: Some(Cents(7000.0)),
            },
            modulation_scale: Layered {
                base: 1.0,
                auto: None,
                manual: Some(0.5),
            },
            drift_scale: Layered {
                base: 1.0,
                auto: None,
                manual: Some(0.5),
            },
            curve_override: Some(sample_curve()),
            ..note2()
        };
        assert!(all.has_overwritable_edit(), "5 つとも");

        let auto_pitch = Note {
            center: Layered {
                base: Cents(6900.0),
                auto: Some(Cents(7000.0)),
                manual: None,
            },
            ..note1()
        };
        let auto_timing = Note {
            timing: TimingLayers {
                quantize: Some(OutputSpan {
                    start: TrackFrame(4900),
                    len: FrameCount(4800),
                }),
                ..note1().timing
            },
            ..note1()
        };
        for (name, note) in [
            ("手つかず", note1()),
            ("center.auto", auto_pitch),
            ("timing.quantize", auto_timing),
        ] {
            assert!(!note.has_overwritable_edit(), "{name} だけでは偽");
        }
    }

    #[test]
    fn is_hand_edited_follows_the_four_conditions_only() {
        assert!(!note1().is_hand_edited(), "手動値なしは偽");
        let center_same_as_base = Note {
            center: Layered {
                base: Cents(6900.0),
                auto: None,
                manual: Some(Cents(6900.0)),
            },
            ..note1()
        };
        assert!(
            center_same_as_base.is_hand_edited(),
            "center.manual は解析値と同じ値でも真"
        );
        let with_curve = Note {
            curve_override: Some(sample_curve()),
            ..note1()
        };
        assert!(with_curve.is_hand_edited(), "curve_override ありは真");
        let scale = |modulation: Option<f64>, drift: Option<f64>| Note {
            modulation_scale: Layered {
                base: 1.0,
                auto: None,
                manual: modulation,
            },
            drift_scale: Layered {
                base: 1.0,
                auto: None,
                manual: drift,
            },
            ..note1()
        };
        assert!(scale(Some(0.5), None).is_hand_edited(), "揺れ 50% は真");
        assert!(
            !scale(Some(1.0), None).is_hand_edited(),
            "揺れ 100% は境界の内側で偽"
        );
        assert!(
            scale(None, Some(1.5)).is_hand_edited(),
            "ドリフト 150% は真"
        );
        assert!(
            !scale(None, Some(1.0)).is_hand_edited(),
            "ドリフト 100% は境界の内側で偽"
        );
        let muted = Note {
            muted: true,
            ..note1()
        };
        assert!(muted.is_hand_edited(), "muted は真");
    }

    #[test]
    fn is_hand_edited_ignores_timing_boundaries_and_gain() {
        let timing_only = Note {
            timing: TimingLayers {
                base: note1().timing.base,
                quantize: None,
                manual: Some(OutputSpan {
                    start: TrackFrame(4900),
                    len: FrameCount(4800),
                }),
            },
            ..note1()
        };
        let boundaries_only = Note {
            boundaries_edited: true,
            ..note1()
        };
        let gain_only = Note {
            gain_db: Layered {
                base: 0.0,
                auto: None,
                manual: Some(-3.0),
            },
            ..note1()
        };
        for (name, note) in [
            ("timing", timing_only),
            ("boundaries_edited", boundaries_only),
            ("gain_db", gain_only),
        ] {
            assert!(
                note.has_manual_edit(),
                "{name} だけでも has_manual_edit は真"
            );
            assert!(
                !note.is_hand_edited(),
                "{name} だけでは手で直した音符ではない"
            );
        }
    }

    /// 中心音高・揺れの倍率・ドリフトの倍率の `manual` を、解析値 (6900 セント・1.0・1.0) に
    /// 対して指定した値にした音符。
    fn note_with_render_manuals(
        center: Option<f64>,
        modulation: Option<f64>,
        drift: Option<f64>,
    ) -> Note {
        Note {
            center: Layered {
                base: Cents(6900.0),
                auto: None,
                manual: center.map(Cents),
            },
            modulation_scale: Layered {
                base: 1.0,
                auto: None,
                manual: modulation,
            },
            drift_scale: Layered {
                base: 1.0,
                auto: None,
                manual: drift,
            },
            ..note1()
        }
    }

    fn next_up(value: f64) -> f64 {
        f64::from_bits(value.to_bits() + 1)
    }

    #[test]
    fn has_render_edit_is_true_for_each_differing_pitch_value_and_muted() {
        let cases = [
            ("center", note_with_render_manuals(Some(7000.0), None, None)),
            (
                "modulation_scale",
                note_with_render_manuals(None, Some(2.0), None),
            ),
            (
                "drift_scale",
                note_with_render_manuals(None, None, Some(0.5)),
            ),
            (
                "muted",
                Note {
                    muted: true,
                    ..note1()
                },
            ),
        ];
        for (name, note) in cases {
            assert!(note.has_render_edit(), "{name} だけを持つ音符は真");
        }
    }

    #[test]
    fn has_render_edit_is_false_for_gain_timing_and_unedited_notes() {
        assert!(!note1().has_render_edit(), "手で直した値のない音符は偽");
        let mut checked = 0;
        for (name, note) in manual_variants() {
            if name == "gain_db" || name == "timing" {
                assert!(!note.has_render_edit(), "{name} だけを持つ音符は偽");
                checked += 1;
            }
        }
        assert_eq!(checked, 2, "gain_db と timing の 2 件を確かめる");
    }

    #[test]
    fn cd8_has_render_edit_is_true_for_a_curve_override_only() {
        let with_curve = Note {
            curve_override: Some(sample_curve()),
            ..note1()
        };
        assert!(
            with_curve.has_render_edit(),
            "描いたカーブだけを持つ音符は真"
        );
        let without_curve = Note {
            curve_override: None,
            ..note1()
        };
        assert!(
            !without_curve.has_render_edit(),
            "描いたカーブのない音符は偽"
        );
    }

    #[test]
    fn has_render_edit_is_false_when_manual_equals_the_analyzed_value() {
        let same_center = note_with_render_manuals(Some(6900.0), None, None);
        let same_modulation = note_with_render_manuals(None, Some(1.0), None);
        let same_drift = note_with_render_manuals(None, None, Some(1.0));
        let all_same = note_with_render_manuals(Some(6900.0), Some(1.0), Some(1.0));
        for (name, note) in [
            ("center", same_center),
            ("modulation_scale", same_modulation),
            ("drift_scale", same_drift),
            ("3 つすべて", all_same),
        ] {
            assert!(
                note.has_manual_edit(),
                "{name}: manual は値を持つ (has_manual_edit は真)"
            );
            assert!(!note.has_render_edit(), "{name}: 解析値と同じ値なので偽");
        }
    }

    #[test]
    fn has_render_edit_is_true_for_a_one_ulp_difference() {
        assert_ne!(next_up(6900.0), 6900.0);
        let cases = [
            (
                "center",
                note_with_render_manuals(Some(next_up(6900.0)), None, None),
            ),
            (
                "modulation_scale",
                note_with_render_manuals(None, Some(next_up(1.0)), None),
            ),
            (
                "drift_scale",
                note_with_render_manuals(None, None, Some(next_up(1.0))),
            ),
        ];
        for (name, note) in cases {
            assert!(note.has_render_edit(), "{name}: 1 ULP 違いは真");
        }
    }

    #[test]
    fn has_render_edit_treats_negative_zero_as_equal_and_nan_as_different() {
        // 解析値 0.0 に manual -0.0 は一致で偽。
        let zero_base = |manual: f64| Note {
            center: Layered {
                base: Cents(0.0),
                auto: None,
                manual: Some(Cents(manual)),
            },
            modulation_scale: Layered {
                base: 0.0,
                auto: None,
                manual: Some(manual),
            },
            drift_scale: Layered {
                base: 0.0,
                auto: None,
                manual: Some(manual),
            },
            ..note1()
        };
        assert!(!zero_base(-0.0).has_render_edit());
        assert!(!zero_base(0.0).has_render_edit());
        // manual が NaN は不一致で真 (3 つの値のそれぞれで)。
        let nan = f64::NAN;
        assert!(note_with_render_manuals(Some(nan), None, None).has_render_edit());
        assert!(note_with_render_manuals(None, Some(nan), None).has_render_edit());
        assert!(note_with_render_manuals(None, None, Some(nan)).has_render_edit());
    }

    /// 解析値 6900、`center.auto` 6800 を持ち、無音 (手で直した音符) の音符。 `held` で印を決める。
    fn corrected_muted_note(held: bool) -> Note {
        Note {
            center: Layered {
                base: Cents(6900.0),
                auto: Some(Cents(6800.0)),
                manual: None,
            },
            muted: true,
            pitch_correction_held: held,
            ..note1()
        }
    }

    #[test]
    fn effective_center_follows_manual_then_hold_then_auto_then_base() {
        // manual あり: 印の有無にかかわらず manual。
        let manual = |held: bool| Note {
            center: Layered {
                base: Cents(6900.0),
                auto: Some(Cents(6800.0)),
                manual: Some(Cents(7000.0)),
            },
            pitch_correction_held: held,
            ..note1()
        };
        assert_eq!(manual(false).effective_center(), Cents(7000.0));
        assert_eq!(manual(true).effective_center(), Cents(7000.0));
        // 印あり (manual なし): auto があっても base。
        assert_eq!(corrected_muted_note(true).effective_center(), Cents(6900.0));
        // 印なしで auto あり: auto。
        assert_eq!(
            corrected_muted_note(false).effective_center(),
            Cents(6800.0)
        );
        // どれもなし: base。
        assert_eq!(note1().effective_center(), Cents(6900.0));
    }

    #[test]
    fn settle_correction_hold_drops_the_hold_when_an_invariant_breaks() {
        // 印が真で不変条件を満たせば残す。
        let mut kept = corrected_muted_note(true);
        kept.settle_correction_hold();
        assert!(kept.pitch_correction_held, "不変条件を満たせば残す");
        // (a) auto がない。
        let mut no_auto = corrected_muted_note(true);
        no_auto.center.auto = None;
        no_auto.settle_correction_hold();
        assert!(!no_auto.pitch_correction_held, "auto がなければ外す");
        // (b) manual がある。
        let mut with_manual = corrected_muted_note(true);
        with_manual.center.manual = Some(Cents(7000.0));
        with_manual.settle_correction_hold();
        assert!(!with_manual.pitch_correction_held, "manual があれば外す");
        // (c) 手で直した音符でない。
        let mut not_edited = corrected_muted_note(true);
        not_edited.muted = false;
        not_edited.settle_correction_hold();
        assert!(
            !not_edited.pitch_correction_held,
            "手で直していなければ外す"
        );
        // 印が偽なら何もしない (ほかの値も変えない)。
        let mut unheld = corrected_muted_note(false);
        let before = unheld.clone();
        unheld.settle_correction_hold();
        assert_eq!(unheld, before);
    }

    #[test]
    fn has_render_edit_uses_the_effective_center() {
        // 印のある音符は、auto が base と違っても中心の編集値なしと判定する。
        let mut only_center = Note {
            muted: false,
            ..corrected_muted_note(true)
        };
        // 手で直した値を持たない印付きの音符 (不変条件は崩れているが、判定の関数だけを見る)。
        assert!(!only_center.has_render_edit(), "印があれば auto を見ない");
        // 印がなければ auto が base と違うので真。
        only_center.pitch_correction_held = false;
        assert!(only_center.has_render_edit());
    }

    #[test]
    fn layered_and_timing_effective_values_prefer_manual() {
        assert_eq!(note1().center.effective(), Cents(6900.0));
        assert_eq!(note2().center.effective(), Cents(7000.0));
        assert_eq!(
            note1().timing.effective(),
            OutputSpan {
                start: TrackFrame(4800),
                len: FrameCount(4800)
            }
        );
        assert_eq!(
            note2().timing.effective(),
            OutputSpan {
                start: TrackFrame(14000),
                len: FrameCount(5000)
            }
        );
    }

    fn span(start: i64, len: u64) -> OutputSpan {
        OutputSpan {
            start: TrackFrame(start),
            len: FrameCount(len),
        }
    }

    #[test]
    fn timing_effective_follows_manual_quantize_base() {
        let base = span(4800, 4800);
        let quantize = span(5000, 4600);
        let manual = span(5200, 4400);
        let effective = |quantize, manual| {
            TimingLayers {
                base,
                quantize,
                manual,
            }
            .effective()
        };
        assert_eq!(effective(None, None), base);
        assert_eq!(effective(Some(quantize), None), quantize);
        assert_eq!(effective(None, Some(manual)), manual);
        assert_eq!(effective(Some(quantize), Some(manual)), manual);
    }

    #[test]
    fn quantize_only_is_not_a_manual_edit() {
        let quantize_only = Note {
            timing: TimingLayers {
                quantize: Some(span(5000, 4600)),
                ..note1().timing
            },
            ..note1()
        };
        assert!(!quantize_only.has_manual_edit());
        assert!(!quantize_only.is_hand_edited());
        assert!(!quantize_only.has_render_edit());
    }

    #[test]
    fn phrase_new_rejects_empty_unordered_and_overlapping() {
        assert_eq!(Phrase::new(Vec::new()), None);
        // 順でない
        assert_eq!(
            Phrase::new(vec![note_at(1000, 2000), note_at(0, 500)]),
            None
        );
        // 重なる (前の end が次の start より 1 大きい)
        assert_eq!(
            Phrase::new(vec![note_at(0, 1001), note_at(1000, 2000)]),
            None
        );
        // 接する (前の end == 次の start)
        assert!(Phrase::new(vec![note_at(0, 1000), note_at(1000, 2000)]).is_some());
        // 離れている
        assert!(Phrase::new(vec![note_at(0, 1000), note_at(1001, 2000)]).is_some());
        // 1 つだけ
        let single = expect_some(
            Phrase::new(vec![note_at(0, 1000)]),
            "1 つの音符はフレーズになる",
        );
        assert_eq!(single.notes().len(), 1);
    }

    /// F0、ドリフト、有声確率、音量、区別の列。
    type Columns = (
        Vec<Option<Cents>>,
        Vec<Option<Cents>>,
        Vec<f32>,
        Vec<f32>,
        Vec<FrameClass>,
    );

    fn valid_frame_columns() -> Columns {
        (
            vec![Some(Cents(6900.0)), None],
            vec![Some(Cents(1.5)), None],
            vec![0.9, 0.1],
            vec![-20.0, -60.0],
            vec![FrameClass::Voiced, FrameClass::Silence],
        )
    }

    fn frames_from(columns: Columns, hop: u32) -> Option<AnalysisFrames> {
        let (f0, drift, probability, loudness, class) = columns;
        AnalysisFrames::new(44100, hop, 1, f0, drift, probability, loudness, class)
    }

    #[test]
    fn analysis_frames_new_accepts_valid_columns_and_exposes_them() {
        let frames = expect_some(frames_from(valid_frame_columns(), 512), "正しい列");
        assert_eq!(frames.len(), 2);
        assert!(!frames.is_empty());
        assert_eq!(frames.sample_rate(), 44100);
        assert_eq!(frames.hop(), 512);
        assert_eq!(frames.method_version(), 1);
        assert_eq!(frames.f0(), &[Some(Cents(6900.0)), None]);
        assert_eq!(frames.drift(), &[Some(Cents(1.5)), None]);
        assert_eq!(frames.voiced_probability(), &[0.9, 0.1]);
        assert_eq!(frames.loudness_db(), &[-20.0, -60.0]);
        assert_eq!(frames.class(), &[FrameClass::Voiced, FrameClass::Silence]);
    }

    #[test]
    fn analysis_frames_new_checks_the_contract() {
        // 長さが違う列 (各列について)
        let mut short_f0 = valid_frame_columns();
        short_f0.0.pop();
        assert_eq!(frames_from(short_f0, 512), None);
        let mut short_drift = valid_frame_columns();
        short_drift.1.pop();
        assert_eq!(frames_from(short_drift, 512), None);
        let mut short_probability = valid_frame_columns();
        short_probability.2.pop();
        assert_eq!(frames_from(short_probability, 512), None);
        let mut short_loudness = valid_frame_columns();
        short_loudness.3.pop();
        assert_eq!(frames_from(short_loudness, 512), None);
        let mut short_class = valid_frame_columns();
        short_class.4.pop();
        assert_eq!(frames_from(short_class, 512), None);
        // hop 0 は不正、1 は正しい
        assert_eq!(frames_from(valid_frame_columns(), 0), None);
        assert!(frames_from(valid_frame_columns(), 1).is_some());
        // Voiced で F0 なし
        let mut voiced_without_f0 = valid_frame_columns();
        voiced_without_f0.0[0] = None;
        assert_eq!(frames_from(voiced_without_f0, 512), None);
        // Unvoiced で F0 あり
        let mut unvoiced_with_f0 = valid_frame_columns();
        unvoiced_with_f0.0[1] = Some(Cents(6900.0));
        unvoiced_with_f0.4[1] = FrameClass::Unvoiced;
        assert_eq!(frames_from(unvoiced_with_f0, 512), None);
        // Silence で F0 あり
        let mut silence_with_f0 = valid_frame_columns();
        silence_with_f0.0[1] = Some(Cents(6900.0));
        assert_eq!(frames_from(silence_with_f0, 512), None);
        // F0 とドリフトが有限でない
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut bad_f0 = valid_frame_columns();
            bad_f0.0[0] = Some(Cents(bad));
            assert_eq!(frames_from(bad_f0, 512), None, "F0 = {bad}");
            let mut bad_drift = valid_frame_columns();
            bad_drift.1[0] = Some(Cents(bad));
            assert_eq!(frames_from(bad_drift, 512), None, "ドリフト = {bad}");
        }
        // 有声確率: 範囲の外と NaN は不正、端の 0.0 と 1.0 は正しい
        for bad in [1.0001_f32, -0.0001, f32::NAN, f32::INFINITY] {
            let mut bad_probability = valid_frame_columns();
            bad_probability.2[0] = bad;
            assert_eq!(frames_from(bad_probability, 512), None, "有声確率 = {bad}");
        }
        for good in [0.0_f32, 1.0] {
            let mut good_probability = valid_frame_columns();
            good_probability.2[0] = good;
            assert!(
                frames_from(good_probability, 512).is_some(),
                "有声確率 = {good}"
            );
        }
        // 音量が有限でない
        for bad in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            let mut bad_loudness = valid_frame_columns();
            bad_loudness.3[1] = bad;
            assert_eq!(frames_from(bad_loudness, 512), None, "音量 = {bad}");
        }
    }

    #[test]
    fn analysis_frames_new_accepts_no_frames() {
        let frames = expect_some(
            AnalysisFrames::new(
                48000,
                512,
                1,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            "フレームが 0 個の列",
        );
        assert_eq!(frames.len(), 0);
        assert!(frames.is_empty());
    }

    #[test]
    fn analysis_hash_round_trips_lowercase_hex() {
        let text = "ab".repeat(32);
        let hash = expect_some(AnalysisHash::from_hex(&text), "64 桁の小文字 16 進");
        assert_eq!(hash, AnalysisHash([0xab; 32]));
        assert_eq!(hash.to_string(), text);
        assert_eq!(AnalysisHash::from_hex(&"a".repeat(63)), None);
        assert_eq!(
            AnalysisHash::from_hex(&format!("{}a", "ab".repeat(32))),
            None
        );
        assert_eq!(
            AnalysisHash::from_hex(&format!("{}g", "a".repeat(63))),
            None
        );
        assert_eq!(AnalysisHash::from_hex(&"AB".repeat(32)), None);
        let mut bytes = [0u8; 32];
        bytes[0] = 0x01;
        bytes[31] = 0xf0;
        assert_eq!(
            AnalysisHash(bytes).to_string(),
            "01000000000000000000000000000000000000000000000000000000000000f0"
        );
    }

    #[test]
    fn layered_effective_prefers_manual_then_auto_then_base() {
        let layer = |auto: Option<f64>, manual: Option<f64>| Layered {
            base: 100.0,
            auto,
            manual,
        };
        assert_eq!(layer(None, None).effective(), 100.0);
        assert_eq!(layer(Some(200.0), None).effective(), 200.0);
        assert_eq!(layer(None, Some(300.0)).effective(), 300.0);
        assert_eq!(layer(Some(200.0), Some(300.0)).effective(), 300.0);
    }

    #[test]
    fn auto_alone_is_not_a_manual_edit() {
        let auto_only = Note {
            center: Layered {
                base: Cents(6900.0),
                auto: Some(Cents(50.0)),
                manual: None,
            },
            ..note1()
        };
        assert!(
            !auto_only.has_manual_edit(),
            "auto だけの音符は手で直していない"
        );
        let with_manual = Note {
            center: Layered {
                base: Cents(6900.0),
                auto: Some(Cents(50.0)),
                manual: Some(Cents(0.0)),
            },
            ..note1()
        };
        assert!(with_manual.has_manual_edit());
        let muted = Note {
            muted: true,
            ..auto_only
        };
        assert!(muted.has_manual_edit());
    }

    #[test]
    fn keeps_on_clear_only_with_a_curve() {
        assert!(!note1().keeps_pitch_correction_on_reanalysis());
        let curve = Note {
            curve_override: Some(sample_curve()),
            ..note1()
        };
        assert!(curve.keeps_pitch_correction_on_reanalysis());
        // 手で音高を直した・無音でも、描いたカーブがなければ残さない
        let manual = Note {
            center: Layered {
                manual: Some(Cents(7000.0)),
                ..note1().center
            },
            ..note1()
        };
        assert!(!manual.keeps_pitch_correction_on_reanalysis());
        let muted = Note {
            muted: true,
            ..note1()
        };
        assert!(!muted.keeps_pitch_correction_on_reanalysis());
        // 手で直した上に描いたカーブがあれば残す
        let manual_with_curve = Note {
            curve_override: Some(sample_curve()),
            ..manual
        };
        assert!(manual_with_curve.keeps_pitch_correction_on_reanalysis());
    }

    /// 音符 1 (`src` 4800..9600) の中に収まる、1 区間のカーブ。 2 つ目の点の相対値を `relative` にする。
    fn curve_ending_at(relative: f64) -> CurveOverride {
        let span = CurveSpan::new(vec![
            (SourceFrame(5000), Cents(0.0)),
            (SourceFrame(6000), Cents(relative)),
        ]);
        assert!(span.is_some());
        let curve = CurveOverride::new(
            vec![span.unwrap()],
            SourceRange {
                start: SourceFrame(4800),
                end: SourceFrame(9600),
            },
        );
        assert!(curve.is_some());
        curve.unwrap()
    }

    /// 2 音符 (`curve_override` と `tags` を持つ) のフレーズ。 呼ぶたびに別の値として作る。
    fn rich_phrase() -> Phrase {
        let first = Note {
            curve_override: Some(curve_ending_at(-40.0)),
            ..note1()
        };
        let phrase = Phrase::new(vec![first, note2()]);
        assert!(phrase.is_some());
        phrase.unwrap()
    }

    /// 音符を 1 つ持つフレーズ。
    fn single_phrase(note: Note) -> Phrase {
        let phrase = Phrase::new(vec![note]);
        assert!(phrase.is_some());
        phrase.unwrap()
    }

    fn bits_hash(phrase: &Phrase) -> u64 {
        use std::hash::Hasher;
        let mut hasher = std::hash::DefaultHasher::new();
        phrase.hash_bits(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn same_bits_is_true_for_equal_phrases_and_their_hashes_match() {
        let left = rich_phrase();
        let right = rich_phrase();
        assert!(!std::ptr::eq(&left, &right));
        assert!(left.same_bits(&right));
        assert!(right.same_bits(&left));
        assert!(left.same_bits(&left));
        assert_eq!(bits_hash(&left), bits_hash(&right));
    }

    #[test]
    fn same_bits_is_false_when_one_value_differs() {
        fn with_gain(base: f64) -> Phrase {
            single_phrase(Note {
                gain_db: layered(base),
                ..note1()
            })
        }
        let base = single_phrase(note1());
        assert!(base.same_bits(&single_phrase(note1())));
        assert!(!with_gain(0.5).same_bits(&with_gain(0.25)));
        assert_ne!(bits_hash(&with_gain(0.5)), bits_hash(&with_gain(0.25)));

        let differing = [
            // center.auto の Some / None
            Note {
                center: Layered {
                    auto: Some(Cents(6950.0)),
                    ..note1().center
                },
                ..note1()
            },
            // tags の 1 つ
            Note {
                tags: BTreeSet::from([ExpressionTag::Scoop]),
                ..note1()
            },
            // timing.manual
            Note {
                timing: TimingLayers {
                    manual: Some(OutputSpan {
                        start: TrackFrame(4800),
                        len: FrameCount(4800),
                    }),
                    ..note1().timing
                },
                ..note1()
            },
            // pitch_correction_held
            Note {
                pitch_correction_held: true,
                ..note1()
            },
        ];
        for note in differing {
            let other = single_phrase(note);
            assert!(!base.same_bits(&other));
            assert!(!other.same_bits(&base));
            assert_ne!(bits_hash(&base), bits_hash(&other));
        }

        // curve_override の点の相対値 1 つ
        let curve_a = single_phrase(Note {
            curve_override: Some(curve_ending_at(-40.0)),
            ..note1()
        });
        let curve_b = single_phrase(Note {
            curve_override: Some(curve_ending_at(-41.0)),
            ..note1()
        });
        assert!(!curve_a.same_bits(&curve_b));
        assert_ne!(bits_hash(&curve_a), bits_hash(&curve_b));
        assert!(!curve_a.same_bits(&base));
        assert_ne!(bits_hash(&curve_a), bits_hash(&base));

        // 音符の数 (1 と 2)
        let one = single_phrase(note1());
        let two = Phrase::new(vec![note1(), note2()]);
        assert!(two.is_some());
        let two = two.unwrap();
        assert!(!one.same_bits(&two));
        assert!(!two.same_bits(&one));
        assert_ne!(bits_hash(&one), bits_hash(&two));
    }

    /// 区間ごとの (元音源時刻, 相対値) の列から作るカーブ。 音符 1 の `src` に収める。
    fn curve_of(spans: &[&[(u64, f64)]]) -> CurveOverride {
        let spans: Vec<CurveSpan> = spans
            .iter()
            .map(|points| {
                let span = CurveSpan::new(
                    points
                        .iter()
                        .map(|&(frame, cents)| (SourceFrame(frame), Cents(cents)))
                        .collect(),
                );
                assert!(span.is_some());
                span.unwrap()
            })
            .collect();
        let curve = CurveOverride::new(spans, note1().src);
        assert!(curve.is_some());
        curve.unwrap()
    }

    /// `Option` の項目がすべて `Some` の音符 1。 カーブは 2 区間。
    fn note_with_every_option() -> Note {
        Note {
            center: Layered {
                base: Cents(6900.0),
                auto: Some(Cents(6950.0)),
                manual: Some(Cents(7000.0)),
            },
            modulation_scale: Layered {
                base: 1.0,
                auto: Some(1.25),
                manual: Some(1.5),
            },
            drift_scale: Layered {
                base: 1.0,
                auto: Some(0.75),
                manual: Some(0.5),
            },
            gain_db: Layered {
                base: 0.0,
                auto: Some(-1.0),
                manual: Some(-2.0),
            },
            timing: TimingLayers {
                quantize: Some(OutputSpan {
                    start: TrackFrame(5000),
                    len: FrameCount(4600),
                }),
                manual: Some(OutputSpan {
                    start: TrackFrame(4900),
                    len: FrameCount(4700),
                }),
                ..note1().timing
            },
            curve_override: Some(curve_of(&[
                &[(5000, 0.0), (6000, -40.0)],
                &[(7000, 10.0), (8000, 20.0)],
            ])),
            ..note1()
        }
    }

    /// 項目名と、その 1 項目だけを変える関数の組。
    type FieldChange = (&'static str, fn(&mut Note));

    /// `changes` の関数はそれぞれ `base_note` の 1 項目だけを変える。 どの項目も `same_bits` と `hash_bits` が見ることと、
    /// 別に作った同じ中身どうしは一致することを確かめる。
    fn assert_every_change_is_seen(base_note: fn() -> Note, changes: &[FieldChange]) {
        let base = single_phrase(base_note());
        let same = single_phrase(base_note());
        assert!(base.same_bits(&same));
        assert!(same.same_bits(&base));
        assert_eq!(bits_hash(&base), bits_hash(&same));
        for &(field, change) in changes {
            let mut note = base_note();
            change(&mut note);
            let changed = single_phrase(note);
            assert!(!base.same_bits(&changed), "{field}");
            assert!(!changed.same_bits(&base), "{field}");
            assert_ne!(bits_hash(&base), bits_hash(&changed), "{field}");
        }
    }

    #[test]
    fn same_bits_and_hash_bits_see_every_note_field() {
        // `Option` がすべて `None` の音符 1 を基にする。 `Some` にする値は `base` と同じにして、有無の違いだけにする。
        let from_none: [FieldChange; 25] = [
            ("id", |note| note.id = NoteId(2)),
            ("src.start", |note| note.src.start = SourceFrame(4801)),
            ("src.end", |note| note.src.end = SourceFrame(9601)),
            ("confidence", |note| note.confidence = 0.5),
            ("tags", |note| {
                note.tags.insert(ExpressionTag::Scoop);
            }),
            ("muted", |note| note.muted = true),
            ("curve_override", |note| {
                note.curve_override = Some(sample_curve())
            }),
            ("boundaries_edited", |note| note.boundaries_edited = true),
            ("pitch_correction_held", |note| {
                note.pitch_correction_held = true
            }),
            ("center.base", |note| note.center.base = Cents(6901.0)),
            ("center.auto", |note| {
                note.center.auto = Some(note.center.base)
            }),
            ("center.manual", |note| {
                note.center.manual = Some(note.center.base)
            }),
            ("modulation_scale.base", |note| {
                note.modulation_scale.base = 2.0
            }),
            ("modulation_scale.auto", |note| {
                note.modulation_scale.auto = Some(note.modulation_scale.base)
            }),
            ("modulation_scale.manual", |note| {
                note.modulation_scale.manual = Some(note.modulation_scale.base)
            }),
            ("drift_scale.base", |note| note.drift_scale.base = 2.0),
            ("drift_scale.auto", |note| {
                note.drift_scale.auto = Some(note.drift_scale.base)
            }),
            ("drift_scale.manual", |note| {
                note.drift_scale.manual = Some(note.drift_scale.base)
            }),
            ("gain_db.base", |note| note.gain_db.base = 1.0),
            ("gain_db.auto", |note| {
                note.gain_db.auto = Some(note.gain_db.base)
            }),
            ("gain_db.manual", |note| {
                note.gain_db.manual = Some(note.gain_db.base)
            }),
            ("timing.base.start", |note| {
                note.timing.base.start = TrackFrame(4801)
            }),
            ("timing.base.len", |note| {
                note.timing.base.len = FrameCount(4801)
            }),
            ("timing.quantize", |note| {
                note.timing.quantize = Some(note.timing.base)
            }),
            ("timing.manual", |note| {
                note.timing.manual = Some(note.timing.base)
            }),
        ];
        assert_every_change_is_seen(note1, &from_none);

        // `Option` がすべて `Some` の音符を基にする。 `Some` どうしの値の違いを見る。
        let from_some: [FieldChange; 16] = [
            ("center.auto", |note| note.center.auto = Some(Cents(6951.0))),
            ("center.manual", |note| {
                note.center.manual = Some(Cents(7001.0))
            }),
            ("modulation_scale.auto", |note| {
                note.modulation_scale.auto = Some(1.3)
            }),
            ("modulation_scale.manual", |note| {
                note.modulation_scale.manual = Some(1.6)
            }),
            ("drift_scale.auto", |note| note.drift_scale.auto = Some(0.8)),
            ("drift_scale.manual", |note| {
                note.drift_scale.manual = Some(0.6)
            }),
            ("gain_db.auto", |note| note.gain_db.auto = Some(-1.5)),
            ("gain_db.manual", |note| note.gain_db.manual = Some(-2.5)),
            ("timing.quantize.start", |note| {
                note.timing.quantize = Some(OutputSpan {
                    start: TrackFrame(5001),
                    len: FrameCount(4600),
                })
            }),
            ("timing.quantize.len", |note| {
                note.timing.quantize = Some(OutputSpan {
                    start: TrackFrame(5000),
                    len: FrameCount(4601),
                })
            }),
            ("timing.manual.start", |note| {
                note.timing.manual = Some(OutputSpan {
                    start: TrackFrame(4901),
                    len: FrameCount(4700),
                })
            }),
            ("timing.manual.len", |note| {
                note.timing.manual = Some(OutputSpan {
                    start: TrackFrame(4900),
                    len: FrameCount(4701),
                })
            }),
            ("curve_override の点の時刻", |note| {
                note.curve_override = Some(curve_of(&[
                    &[(5000, 0.0), (6001, -40.0)],
                    &[(7000, 10.0), (8000, 20.0)],
                ]))
            }),
            ("curve_override の点の相対値", |note| {
                note.curve_override = Some(curve_of(&[
                    &[(5000, 0.0), (6000, -41.0)],
                    &[(7000, 10.0), (8000, 20.0)],
                ]))
            }),
            ("curve_override の区間の点の数", |note| {
                note.curve_override = Some(curve_of(&[
                    &[(5000, 0.0), (6000, -40.0), (6500, -20.0)],
                    &[(7000, 10.0), (8000, 20.0)],
                ]))
            }),
            ("curve_override の区間の数", |note| {
                note.curve_override = Some(curve_of(&[&[(5000, 0.0), (6000, -40.0)]]))
            }),
        ];
        assert_every_change_is_seen(note_with_every_option, &from_some);

        // 音符の数 (1 と 2)
        let one = single_phrase(note1());
        let two = Phrase::new(vec![note1(), note2()]);
        assert!(two.is_some());
        let two = two.unwrap();
        assert!(!one.same_bits(&two));
        assert!(!two.same_bits(&one));
        assert_ne!(bits_hash(&one), bits_hash(&two));
    }

    #[test]
    fn same_bits_and_hash_bits_distinguish_quantize_from_manual() {
        let with = |quantize, manual| {
            single_phrase(Note {
                timing: TimingLayers {
                    quantize,
                    manual,
                    ..note1().timing
                },
                ..note1()
            })
        };
        let first = Some(span(5000, 4600));
        let second = Some(span(5200, 4400));
        for (left, right) in [
            (with(first, None), with(None, first)),
            (with(first, second), with(second, first)),
        ] {
            assert!(!left.same_bits(&right));
            assert!(!right.same_bits(&left));
            assert_ne!(bits_hash(&left), bits_hash(&right));
        }
    }

    #[test]
    fn same_bits_treats_negative_zero_as_different() {
        let positive = single_phrase(Note {
            gain_db: layered(0.0),
            ..note1()
        });
        let negative = single_phrase(Note {
            gain_db: layered(-0.0),
            ..note1()
        });
        assert_eq!(positive, negative);
        assert!(!positive.same_bits(&negative));
        assert!(!negative.same_bits(&positive));
        assert_ne!(bits_hash(&positive), bits_hash(&negative));
    }
}
