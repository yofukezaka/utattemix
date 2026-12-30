//! モデルごとの入出力の名前と形。

/// STFT の窓の長さとホップ。 2 つのモデルで同じ。
pub(crate) const N_FFT: usize = 2048;
pub(crate) const HOP: usize = 441;
pub(crate) const BINS: usize = N_FFT / 2 + 1;

/// テンソルの軸の並び。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TensorOrder {
    /// [1, 2 × 周波数 + チャンネル, 時刻, 実虚]
    BinChannelFrame,
    /// [1, 左実・左虚・右実・右虚, 周波数, 時刻]
    ChannelPartBinFrame,
}

/// モデルの出力の意味。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMeaning {
    /// 入力のスペクトルに掛けるとボーカルになる複素数。
    Mask,
    /// ボーカルのスペクトルそのもの。
    Spectrum,
}

/// 1 つのモデルの入出力。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelLayout {
    pub id: &'static str,
    pub input_name: &'static str,
    pub output_name: &'static str,
    /// 1 区間のサンプル数。
    pub segment: usize,
    pub order: TensorOrder,
    pub output: OutputMeaning,
}

impl ModelLayout {
    /// 区間を進めるサンプル数 (区間の長さ ÷ 1.1 の切り捨て)。
    pub fn step(&self) -> usize {
        self.segment * 10 / 11
    }

    /// 区間の両端で重みを傾けるサンプル数 (区間の長さの 10% の切り捨て)。
    pub fn fade(&self) -> usize {
        self.segment / 10
    }

    /// 1 区間の時刻の数。
    pub fn frames(&self) -> usize {
        1 + self.segment / HOP
    }

    /// 入力と出力のテンソルの形。
    pub fn shape(&self) -> [i64; 4] {
        let frames = self.frames() as i64;
        match self.order {
            TensorOrder::BinChannelFrame => [1, 2 * BINS as i64, frames, 2],
            TensorOrder::ChannelPartBinFrame => [1, 4, BINS as i64, frames],
        }
    }

    /// (チャンネル, 周波数, 時刻) の (実部, 虚部) が、テンソルの何番目か。
    pub fn tensor_index(&self, channel: usize, bin: usize, frame: usize) -> (usize, usize) {
        let frames = self.frames();
        match self.order {
            TensorOrder::BinChannelFrame => {
                let real = ((2 * bin + channel) * frames + frame) * 2;
                (real, real + 1)
            }
            TensorOrder::ChannelPartBinFrame => {
                let plane = BINS * frames;
                let real = 2 * channel * plane + bin * frames + frame;
                (real, real + plane)
            }
        }
    }
}

/// モデルの一覧 (`vox_model::SEPARATION_MODELS`) の識別子ごとの入出力。
const LAYOUTS: &[ModelLayout] = &[
    ModelLayout {
        id: "melband-roformer-distilled-1",
        input_name: "stft_repr",
        output_name: "masks",
        segment: 484_659,
        order: TensorOrder::BinChannelFrame,
        output: OutputMeaning::Mask,
    },
    ModelLayout {
        id: "melband-roformer-full-1",
        input_name: "mix_spec",
        output_name: "stems_spec",
        segment: 352_800,
        order: TensorOrder::ChannelPartBinFrame,
        output: OutputMeaning::Spectrum,
    },
];

/// 識別子が一致するモデルの入出力。
pub fn layout_for(id: &str) -> Option<&'static ModelLayout> {
    LAYOUTS.iter().find(|layout| layout.id == id)
}
