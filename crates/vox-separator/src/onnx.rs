//! ONNX Runtime のセッションと推論。

use std::path::Path;

use ort::ErrorCode;
use ort::environment::Environment;
use ort::ep::{ArbitrarilyConfigurableExecutionProvider, CPU, WebGPU};
use ort::session::Session;
use ort::value::Tensor;

use crate::backend::ModelRunner;
use crate::layout::ModelLayout;
use crate::protocol::{Failure, FailureKind};

/// 推論する先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Cpu,
    Gpu { adapter_index: u32 },
}

/// `onnx_runtime` を読み、`model` のセッションを `target` に作る。
pub(crate) fn open(
    onnx_runtime: &Path,
    model: &Path,
    layout: &'static ModelLayout,
    target: Target,
) -> Result<Box<dyn ModelRunner>, Failure> {
    let environment = environment(onnx_runtime).map_err(|message| {
        Failure::new(
            FailureKind::Runtime,
            format!("cannot start ONNX Runtime: {message}"),
        )
    })?;
    let session = session(&environment, model, target).map_err(|error| {
        Failure::new(
            session_failure_kind(error.code(), target),
            format!(
                "cannot load {}: {:?}: {error}",
                model.display(),
                error.code()
            ),
        )
    })?;
    Ok(Box::new(Runner {
        session,
        layout,
        failure_kind: run_failure_kind(target),
    }))
}

/// DLL を読んで環境を作る。 使用状況の送信は切る。
fn environment(onnx_runtime: &Path) -> Result<Environment, String> {
    ort::init_from(onnx_runtime)
        .map_err(|error| error.to_string())?
        .with_telemetry(false)
        .build()
        .map_err(|error| error.to_string())
}

/// 設定は、時間とメモリを測ったときのもの (ADR 0058)。
fn session(environment: &Environment, model: &Path, target: Target) -> ort::Result<Session> {
    let cpu = CPU::default().with_arena_allocator(false).build();
    let builder = Session::builder(environment)?.with_memory_pattern(false)?;
    let mut builder = match target {
        Target::Cpu => builder.with_execution_providers([cpu])?,
        Target::Gpu { adapter_index } => {
            let webgpu = WebGPU::default()
                .with_arbitrary_config("adapterIndex", adapter_index)
                .with_arbitrary_config("dawnBackendType", "D3D12")
                .with_arbitrary_config("powerPreference", "high-performance")
                .build()
                // 付けないと、登録の失敗で黙って CPU に替わる
                .error_on_failure();
            // 一部のノードだけが CPU に回るのも失敗にする
            builder
                .with_execution_providers([webgpu, cpu])?
                .with_disable_cpu_fallback()?
        }
    };
    builder.commit_from_file(model)
}

/// セッションを作れなかったときの失敗の種類。
fn session_failure_kind(code: ErrorCode, target: Target) -> FailureKind {
    let broken_model = matches!(
        code,
        ErrorCode::NoSuchFile
            | ErrorCode::NoModel
            | ErrorCode::InvalidProtobuf
            | ErrorCode::InvalidGraph
    );
    match target {
        Target::Gpu { .. } if !broken_model => FailureKind::Gpu,
        _ => FailureKind::Model,
    }
}

/// 推論できなかったときの失敗の種類。
fn run_failure_kind(target: Target) -> FailureKind {
    match target {
        Target::Cpu => FailureKind::Other,
        Target::Gpu { .. } => FailureKind::Gpu,
    }
}

struct Runner {
    session: Session,
    layout: &'static ModelLayout,
    failure_kind: FailureKind,
}

impl Runner {
    fn infer(&mut self, input: Vec<f32>) -> ort::Result<Vec<f32>> {
        let shape = self.layout.shape();
        let tensor = Tensor::from_array((shape.to_vec(), input))?;
        let outputs = self
            .session
            .run(ort::inputs![self.layout.input_name => tensor])?;
        let output = outputs.get(self.layout.output_name).ok_or_else(|| {
            ort::Error::new(format!("there is no output {}", self.layout.output_name))
        })?;
        let (actual, data) = output.try_extract_tensor::<f32>()?;
        if **actual != shape {
            return Err(ort::Error::new(format!(
                "unexpected output shape {actual:?}"
            )));
        }
        Ok(data.to_vec())
    }
}

impl ModelRunner for Runner {
    fn run(&mut self, input: Vec<f32>) -> Result<Vec<f32>, Failure> {
        self.infer(input)
            .map_err(|error| Failure::new(self.failure_kind, format!("inference failed: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPU: Target = Target::Gpu { adapter_index: 0 };

    #[test]
    fn a_broken_model_is_told_apart_from_a_gpu_failure() {
        for code in [
            ErrorCode::NoSuchFile,
            ErrorCode::NoModel,
            ErrorCode::InvalidProtobuf,
            ErrorCode::InvalidGraph,
        ] {
            assert_eq!(
                session_failure_kind(code, GPU),
                FailureKind::Model,
                "{code:?}"
            );
        }
        for code in [
            ErrorCode::GenericFailure,
            ErrorCode::InvalidArgument,
            ErrorCode::EngineError,
            ErrorCode::RuntimeException,
            ErrorCode::ExecutionProviderFailure,
            ErrorCode::NotImplemented,
            ErrorCode::DeviceReset,
        ] {
            assert_eq!(
                session_failure_kind(code, GPU),
                FailureKind::Gpu,
                "{code:?}"
            );
        }
    }

    #[test]
    fn a_session_failure_on_the_cpu_is_a_model_failure() {
        for code in [
            ErrorCode::InvalidProtobuf,
            ErrorCode::GenericFailure,
            ErrorCode::RuntimeException,
        ] {
            assert_eq!(
                session_failure_kind(code, Target::Cpu),
                FailureKind::Model,
                "{code:?}"
            );
        }
    }

    #[test]
    fn an_inference_failure_depends_on_the_device() {
        assert_eq!(run_failure_kind(GPU), FailureKind::Gpu);
        assert_eq!(run_failure_kind(Target::Cpu), FailureKind::Other);
    }
}
