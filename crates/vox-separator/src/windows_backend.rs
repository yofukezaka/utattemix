//! Windows の本物の GPU の一覧と推論。

use std::path::{Path, PathBuf};

use vox_model::SeparationModel;

use crate::adapter::Adapter;
use crate::backend::{Backend, Device, ModelRunner};
use crate::layout::ModelLayout;
use crate::onnx::Target;
use crate::protocol::{Failure, FailureKind};
use crate::{dxgi, model_files, onnx, runtime_files};

/// DLL のフォルダを決めて作る、本物の `Backend`。
pub struct WindowsBackend {
    dll_dir: PathBuf,
    /// DLL の探し方を絞れたか。
    restricted: Result<(), String>,
}

impl WindowsBackend {
    /// `dll_dir` は `onnxruntime.dll` と `dxcompiler.dll` のあるフォルダ。
    ///
    /// このプロセスが名前だけで読む DLL の探し方を絞り、壊れた DLL でダイアログを出さないようにも
    /// するので、DLL を読む前に作る。
    pub fn new(dll_dir: PathBuf) -> WindowsBackend {
        runtime_files::suppress_error_dialogs();
        WindowsBackend {
            dll_dir,
            restricted: runtime_files::restrict_search(),
        }
    }
}

impl Backend for WindowsBackend {
    fn check_runtime(&self) -> Result<(), String> {
        self.restricted.clone()?;
        // DLL の不足は GPU の失敗として現れるので、始めに読んでおく
        runtime_files::load(&self.dll_dir).map(runtime_files::Libraries::keep)
    }

    fn adapters(&self) -> Result<Vec<Adapter>, String> {
        dxgi::adapters()
    }

    fn open(
        &self,
        model: &'static SeparationModel,
        layout: &'static ModelLayout,
        model_dir: &Path,
        device: Device,
    ) -> Result<Box<dyn ModelRunner>, Failure> {
        let broken = |message: String| Failure::new(FailureKind::Model, message);
        // 欠けたモデルを GPU の失敗と取り違えないように、始めに確かめる
        model_files::check(model.files, model_dir).map_err(broken)?;
        let graph = model
            .files
            .iter()
            .find(|file| file.name.ends_with(".onnx"))
            .ok_or_else(|| broken(format!("{} has no .onnx file", model.id)))?;
        let target = match device {
            Device::Cpu => Target::Cpu,
            Device::Gpu(luid) => {
                let failed = |message: String| Failure::new(FailureKind::Gpu, message);
                let adapter_index = dxgi::adapter_index(luid)
                    .map_err(failed)?
                    .ok_or_else(|| failed("the GPU has no adapter index".to_owned()))?;
                Target::Gpu { adapter_index }
            }
        };
        let onnx_runtime = runtime_files::absolute_path(&self.dll_dir, runtime_files::ONNX_RUNTIME)
            .map_err(|message| Failure::new(FailureKind::Runtime, message))?;
        onnx::open(&onnx_runtime, &model_dir.join(graph.name), layout, target)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use vox_model::SeparationModelFile;
    use vox_testkit::TempDir;
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_FLAGS, LoadLibraryExW};
    use windows::core::PCWSTR;

    use super::*;
    use crate::adapter::Luid;
    use crate::layout::layout_for;

    /// 大きさを小さくした一覧。 本物の大きさのファイルは作れない。
    static SMALL: SeparationModel = SeparationModel {
        id: "melband-roformer-distilled-1",
        setting_name: "distilled",
        display_name: "蒸留版",
        size_label: "12 B",
        author: "",
        license: "",
        source: "",
        revision: "",
        min_gpu_bytes: 0,
        runs_on_cpu: true,
        files: &[
            SeparationModelFile {
                name: "graph.onnx",
                bytes: 4,
                sha256: "",
            },
            SeparationModelFile {
                name: "weights.data",
                bytes: 8,
                sha256: "",
            },
        ],
    };

    /// どの GPU も指さない。
    const UNKNOWN_GPU: Device = Device::Gpu(Luid {
        high: -1,
        low: u32::MAX,
    });

    /// DLL のないフォルダで開いたときの失敗の種類。
    fn open_failure(files: &[(&str, usize)], device: Device) -> Option<FailureKind> {
        let dir = TempDir::new("open");
        for &(name, len) in files {
            fs::write(dir.path().join(name), vec![0; len]).expect("write a model file");
        }
        let backend = WindowsBackend::new(dir.path().to_owned());
        let layout = layout_for(SMALL.id).expect("layout");
        backend
            .open(&SMALL, layout, dir.path(), device)
            .err()
            .map(|failure| failure.kind)
    }

    /// 子のプロセスとして動かす印。
    const CHILD: &str = "VOX_SEPARATOR_DLL_SEARCH_CHILD";
    /// 現在のフォルダと PATH に置く、おとりの名前。
    const DECOYS: [&str; 2] = ["decoy-in-current-folder.dll", "decoy-on-path.dll"];

    /// フォルダを付けずに読めるか。 読めたら戻す。
    fn loads_by_name(name: &str) -> bool {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` は 0 で終わる。 読むのは OS の DLL の写しで、すぐに戻す
        unsafe {
            LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_FLAGS(0))
                .map(|module| FreeLibrary(module).expect("free"))
                .is_ok()
        }
    }

    /// DLL の探し方はプロセス全体に効き、戻せないので、子のプロセスで確かめる。
    #[test]
    fn a_dll_in_the_current_folder_or_on_the_path_is_not_loaded_by_name() {
        if std::env::var_os(CHILD).is_some() {
            // 現在のフォルダと PATH は、親が決めている
            for name in DECOYS {
                assert!(loads_by_name(name), "{name} is not in place");
            }
            let _backend = WindowsBackend::new(PathBuf::new());
            for name in DECOYS {
                assert!(!loads_by_name(name), "{name} was loaded");
            }
            return;
        }
        let current = TempDir::new("current-folder");
        let on_path = TempDir::new("on-path");
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        let dll = PathBuf::from(root).join("System32").join("version.dll");
        for (dir, name) in [&current, &on_path].into_iter().zip(DECOYS) {
            fs::copy(&dll, dir.path().join(name)).expect("copy a DLL");
        }
        let output = Command::new(std::env::current_exe().expect("the test executable"))
            .args([
                "--exact",
                "windows_backend::tests::a_dll_in_the_current_folder_or_on_the_path_is_not_loaded_by_name",
            ])
            .current_dir(current.path())
            .env("PATH", on_path.path())
            .env(CHILD, "1")
            .output()
            .expect("start the test executable");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        // 名前が違うと、何も実行せずに成功する
        assert!(stdout.contains("1 passed"), "{stdout}");
    }

    const COMPLETE: [(&str, usize); 2] = [("graph.onnx", 4), ("weights.data", 8)];

    #[test]
    fn incomplete_model_files_are_a_model_failure_on_either_device() {
        for device in [Device::Cpu, UNKNOWN_GPU] {
            for files in [
                &[("graph.onnx", 4)][..],
                &[("weights.data", 8)],
                &[("graph.onnx", 4), ("weights.data", 7)],
            ] {
                assert_eq!(
                    open_failure(files, device),
                    Some(FailureKind::Model),
                    "{device:?} {files:?}"
                );
            }
        }
    }

    #[test]
    fn a_gpu_that_cannot_be_numbered_is_a_gpu_failure() {
        assert_eq!(open_failure(&COMPLETE, UNKNOWN_GPU), Some(FailureKind::Gpu));
    }

    #[test]
    fn a_runtime_that_cannot_be_loaded_is_a_runtime_failure() {
        assert_eq!(
            open_failure(&COMPLETE, Device::Cpu),
            Some(FailureKind::Runtime)
        );
    }
}
