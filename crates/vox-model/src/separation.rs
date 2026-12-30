//! ボーカル分離のモデルの一覧と、使える GPU の判定。
//!
//! アプリと vox-separator の両方が同じ一覧を見るので、どちらからも依存できるここに置く。

/// モデルを構成する 1 つのファイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeparationModelFile {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// 分離のモデル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeparationModel {
    pub id: &'static str,
    pub setting_name: &'static str,
    pub display_name: &'static str,
    pub size_label: &'static str,
    pub author: &'static str,
    pub license: &'static str,
    /// `huggingface.co/<配布元>`
    pub source: &'static str,
    pub revision: &'static str,
    pub min_gpu_bytes: u64,
    pub runs_on_cpu: bool,
    pub files: &'static [SeparationModelFile],
}

impl SeparationModel {
    /// GPU の専用メモリが、このモデルの下限以上か。
    pub fn gpu_is_sufficient(&self, dedicated_bytes: u64) -> bool {
        dedicated_bytes >= self.min_gpu_bytes
    }
}

/// モデルの一覧。 先頭が既定。
pub const SEPARATION_MODELS: &[SeparationModel] = &[
    SeparationModel {
        id: "melband-roformer-distilled-1",
        setting_name: "distilled",
        display_name: "蒸留版",
        size_label: "219 MB",
        author: "musetric",
        license: "Apache-2.0",
        source: "huggingface.co/musetric/mel-band-roformer-duality-student-onnx",
        revision: "741b477ba585290d0a5ca6310ad44230be544c62",
        min_gpu_bytes: 3_000_000_000,
        runs_on_cpu: true,
        files: &[
            SeparationModelFile {
                name: "duality_student_core_t1100.onnx",
                bytes: 5_539_495,
                sha256: "0198c50e408bf040522aa1b12042628e3218c61c958f06fdc9bb1aad9465a594",
            },
            SeparationModelFile {
                name: "duality_student_core_t1100.onnx.data",
                bytes: 213_244_940,
                sha256: "d7bea7fae93748cbc210208b8b9728dc274e1cc9e0bdad852ad08294ee1c335b",
            },
        ],
    },
    SeparationModel {
        id: "melband-roformer-full-1",
        setting_name: "full",
        display_name: "本家版",
        size_label: "464 MB",
        author: "Kimberley Jensen（ONNX への変換は audiojs）",
        license: "MIT",
        source: "huggingface.co/audiojs/mel-roformer",
        revision: "c1aba02c00a0bee852d6754fe6ede8164f90a4b3",
        min_gpu_bytes: 6_000_000_000,
        runs_on_cpu: false,
        files: &[SeparationModelFile {
            name: "mel-roformer.fp16.onnx",
            bytes: 464_050_097,
            sha256: "adcbbb826f12453fbb86652b503242d565a9c81cdef1bca2fe0e54752eba91ef",
        }],
    },
];

/// 識別子が一致するモデル。
pub fn separation_model(id: &str) -> Option<&'static SeparationModel> {
    SEPARATION_MODELS.iter().find(|model| model.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_matches_the_design_doc() {
        let expected = [
            SeparationModel {
                id: "melband-roformer-distilled-1",
                setting_name: "distilled",
                display_name: "蒸留版",
                size_label: "219 MB",
                author: "musetric",
                license: "Apache-2.0",
                source: "huggingface.co/musetric/mel-band-roformer-duality-student-onnx",
                revision: "741b477ba585290d0a5ca6310ad44230be544c62",
                min_gpu_bytes: 3_000_000_000,
                runs_on_cpu: true,
                files: &[
                    SeparationModelFile {
                        name: "duality_student_core_t1100.onnx",
                        bytes: 5_539_495,
                        sha256: "0198c50e408bf040522aa1b12042628e3218c61c958f06fdc9bb1aad9465a594",
                    },
                    SeparationModelFile {
                        name: "duality_student_core_t1100.onnx.data",
                        bytes: 213_244_940,
                        sha256: "d7bea7fae93748cbc210208b8b9728dc274e1cc9e0bdad852ad08294ee1c335b",
                    },
                ],
            },
            SeparationModel {
                id: "melband-roformer-full-1",
                setting_name: "full",
                display_name: "本家版",
                size_label: "464 MB",
                author: "Kimberley Jensen（ONNX への変換は audiojs）",
                license: "MIT",
                source: "huggingface.co/audiojs/mel-roformer",
                revision: "c1aba02c00a0bee852d6754fe6ede8164f90a4b3",
                min_gpu_bytes: 6_000_000_000,
                runs_on_cpu: false,
                files: &[SeparationModelFile {
                    name: "mel-roformer.fp16.onnx",
                    bytes: 464_050_097,
                    sha256: "adcbbb826f12453fbb86652b503242d565a9c81cdef1bca2fe0e54752eba91ef",
                }],
            },
        ];
        assert_eq!(SEPARATION_MODELS, expected.as_slice());
    }

    #[test]
    fn the_gpu_limit_is_inclusive() {
        let sufficient =
            |id: &str, bytes: u64| separation_model(id).map(|model| model.gpu_is_sufficient(bytes));
        let distilled = "melband-roformer-distilled-1";
        assert_eq!(sufficient(distilled, 2_999_999_999), Some(false));
        assert_eq!(sufficient(distilled, 3_000_000_000), Some(true));
        assert_eq!(sufficient(distilled, 0), Some(false));
        let full = "melband-roformer-full-1";
        assert_eq!(sufficient(full, 5_999_999_999), Some(false));
        assert_eq!(sufficient(full, 6_000_000_000), Some(true));
        assert_eq!(sufficient(full, 0), Some(false));
    }

    #[test]
    fn an_unknown_id_is_not_found() {
        assert_eq!(separation_model("melband-roformer-distilled-2"), None);
        assert_eq!(separation_model("distilled"), None);
        assert_eq!(separation_model(""), None);
    }
}
