//! 偽物の `Backend`。 動きは値で決める。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use vox_model::SeparationModel;
use vox_separator::adapter::{Adapter, Luid};
use vox_separator::backend::{Backend, Device, ModelRunner};
use vox_separator::layout::{ModelLayout, OutputMeaning};
use vox_separator::protocol::Failure;

/// 偽物のモデルが返す出力。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeOutput {
    /// 何も変えない。 ボーカルが原曲と同じになる。
    Identity,
    NotFinite,
    /// 入力より 1 つ短い。
    Short,
}

/// `open` が受け取った値。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub model: &'static str,
    pub layout: &'static str,
    pub model_dir: PathBuf,
    pub device: Device,
}

pub struct FakeBackend {
    pub runtime: Result<(), String>,
    pub adapters: Result<Vec<Adapter>, String>,
    pub open_failure: Option<Failure>,
    pub run_failure: Option<Failure>,
    pub output: FakeOutput,
    pub opened: RefCell<Vec<Opened>>,
    /// モデルを動かした回数。
    pub runs: Rc<Cell<usize>>,
}

/// どのモデルの下限も満たす GPU が 1 つあり、何も失敗しない。
impl Default for FakeBackend {
    fn default() -> FakeBackend {
        FakeBackend {
            runtime: Ok(()),
            adapters: Ok(vec![adapter("Fake GPU", 8_000_000_000, 1)]),
            open_failure: None,
            run_failure: None,
            output: FakeOutput::Identity,
            opened: RefCell::default(),
            runs: Rc::default(),
        }
    }
}

/// ソフトウェアではない GPU。
pub fn adapter(name: &str, dedicated_bytes: u64, luid_low: u32) -> Adapter {
    Adapter {
        name: name.to_owned(),
        vendor_id: 0x10de,
        device_id: 0x2684,
        luid: Luid {
            high: 0,
            low: luid_low,
        },
        dedicated_bytes,
        software_flag: false,
    }
}

impl Backend for FakeBackend {
    fn check_runtime(&self) -> Result<(), String> {
        self.runtime.clone()
    }

    fn adapters(&self) -> Result<Vec<Adapter>, String> {
        self.adapters.clone()
    }

    fn open(
        &self,
        model: &'static SeparationModel,
        layout: &'static ModelLayout,
        model_dir: &Path,
        device: Device,
    ) -> Result<Box<dyn ModelRunner>, Failure> {
        self.opened.borrow_mut().push(Opened {
            model: model.id,
            layout: layout.id,
            model_dir: model_dir.to_path_buf(),
            device,
        });
        if let Some(failure) = &self.open_failure {
            return Err(failure.clone());
        }
        Ok(Box::new(FakeRunner {
            meaning: layout.output,
            failure: self.run_failure.clone(),
            output: self.output,
            runs: Rc::clone(&self.runs),
        }))
    }
}

struct FakeRunner {
    meaning: OutputMeaning,
    failure: Option<Failure>,
    output: FakeOutput,
    runs: Rc<Cell<usize>>,
}

impl ModelRunner for FakeRunner {
    fn run(&mut self, input: Vec<f32>) -> Result<Vec<f32>, Failure> {
        self.runs.set(self.runs.get() + 1);
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        let length = input.len();
        Ok(match self.output {
            FakeOutput::Identity => match self.meaning {
                OutputMeaning::Mask => [1.0, 0.0].repeat(length / 2),
                OutputMeaning::Spectrum => input,
            },
            FakeOutput::NotFinite => vec![f32::NAN; length],
            FakeOutput::Short => vec![0.0; length - 1],
        })
    }
}
