//! F0 推定器のトレイトと、その結果 `F0Track`。

use vox_model::{Cents, FrameCount};

/// 解析の進捗の報告と、キャンセルの確認を受ける口。
///
/// 呼び出し側 (解析のジョブ) が実装する。 推定器は呼び出し側のスレッドからだけ呼ぶ
/// (並列の計算の中からは呼ばない)。
pub trait AnalysisProgress {
    /// 処理済みの割合を報告する。 `fraction` は 0.0 以上 1.0 以下で、報告のたびに減らない。
    fn report(&self, fraction: f64);

    /// キャンセルが要求されたか。 `true` になったら、推定器は結果を返さずに終わる。
    fn is_cancelled(&self) -> bool;
}

/// F0 推定器。 差し替えられるように、使う側はトレイトとして受け取る (`&dyn F0Estimator`)。
pub trait F0Estimator {
    /// モノラルの PCM (32-bit float) の F0 を推定する。
    ///
    /// `sample_rate` は 8000 Hz 以上 384000 Hz 以下。 推定する音高の範囲は推定器ごとに決める (`Pyin` は 55 Hz 以上 1760 Hz 以下)。
    /// 進捗は `progress` に報告し、キャンセルが要求されたら `None` を返す (部分的な結果は返さない)。
    /// 同じ入力からは、並列の計算に使うスレッドの数によらず、ビット単位で同じ `F0Track` を返す。
    fn estimate(
        &self,
        pcm: &[f32],
        sample_rate: u32,
        progress: &dyn AnalysisProgress,
    ) -> Option<F0Track>;
}

/// 解析のフレーム 1 つ分の値。
///
/// 有声かどうかは `f0` が持つかどうかで決まる (`is_voiced`)。 F0 と有声の判定が食い違う値は作れない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct F0Frame {
    /// F0 (音高。 セント)。 有声のフレームだけが持ち、有声のフレームは必ず持つ。 値は有限である。
    pub f0: Option<Cents>,
    /// 有声である確率。 0.0 以上 1.0 以下で、NaN でない。 有声でないフレームも持つ。
    pub voiced_probability: f64,
}

impl F0Frame {
    /// 有声と判定したフレームか (`f0` を持つか)。
    pub fn is_voiced(&self) -> bool {
        self.f0.is_some()
    }
}

/// F0 推定の結果。
///
/// i 番目のフレーム (`frames()[i]`) は、元音源時刻 `i × hop` (音源のサンプルレートで数えたフレーム) に当たる。
///
/// 値の範囲の契約 (推定器が守り、使う側が前提にしてよい):
/// - `hop` は 1 以上。
/// - F0 は有声のフレームだけが持ち、有限である。
/// - 有声確率は 0.0 以上 1.0 以下で、NaN でない。
/// - 全サンプルが 0 の区間でも、有限でない値を作らない。
#[derive(Debug, Clone, PartialEq)]
pub struct F0Track {
    hop: FrameCount,
    frames: Vec<F0Frame>,
}

impl F0Track {
    /// ホップと、フレームごとの値から作る。
    ///
    /// # Panics
    ///
    /// `hop` が 0 のとき。
    pub fn new(hop: FrameCount, frames: Vec<F0Frame>) -> F0Track {
        assert!(hop.0 >= 1, "hop は 1 以上にしてください");
        F0Track { hop, frames }
    }

    /// フレームの間隔 (音源のサンプルレートで数えたフレーム数。 1 以上)。
    pub fn hop(&self) -> FrameCount {
        self.hop
    }

    /// フレームごとの値。 i 番目は元音源時刻 `i × hop` に当たる。
    pub fn frames(&self) -> &[F0Frame] {
        &self.frames
    }

    /// フレームの数。
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// フレームがないか。
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}
