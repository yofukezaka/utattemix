//! 引数の読み取り。

use std::ffi::OsString;
use std::path::PathBuf;

use vox_model::{SeparationModel, SourceHash, separation_model};

use crate::layout::{ModelLayout, layout_for};
use crate::protocol::{Failure, FailureKind};

/// 呼び方。
pub(crate) enum Command {
    Probe,
    Separate(Request),
}

/// `--device` の値。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceChoice {
    Cpu,
    Gpu,
}

/// `separate` の引数。
pub(crate) struct Request {
    pub model: &'static SeparationModel,
    pub layout: &'static ModelLayout,
    pub model_dir: PathBuf,
    pub device: DeviceChoice,
    pub origin: SourceHash,
    pub input: PathBuf,
    pub vocals: PathBuf,
    pub instrumental: PathBuf,
}

/// `separate` の引数の名前。 どれも値を 1 つ取り、すべて要る。
const FLAGS: [&str; 7] = [
    "--model",
    "--model-dir",
    "--device",
    "--origin",
    "--input",
    "--vocals",
    "--instrumental",
];

fn usage(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Usage, message)
}

/// プログラムの名前を除いた引数を読む。
pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, Failure> {
    let command = args.next().ok_or_else(|| usage("no command"))?;
    match command.to_str() {
        Some("probe") => match args.next() {
            None => Ok(Command::Probe),
            Some(extra) => Err(usage(format!("unknown argument {extra:?}"))),
        },
        Some("separate") => parse_separate(args).map(Command::Separate),
        _ => Err(usage(format!("unknown command {command:?}"))),
    }
}

fn parse_separate(mut args: impl Iterator<Item = OsString>) -> Result<Request, Failure> {
    let mut values: [Option<OsString>; FLAGS.len()] = Default::default();
    while let Some(flag) = args.next() {
        let index = FLAGS
            .iter()
            .position(|name| flag == *name)
            .ok_or_else(|| usage(format!("unknown argument {flag:?}")))?;
        let value = args
            .next()
            .ok_or_else(|| usage(format!("{} has no value", FLAGS[index])))?;
        if values[index].replace(value).is_some() {
            return Err(usage(format!("{} is given twice", FLAGS[index])));
        }
    }
    if let Some(index) = values.iter().position(Option::is_none) {
        return Err(usage(format!("{} is missing", FLAGS[index])));
    }
    let [
        model,
        model_dir,
        device,
        origin,
        input,
        vocals,
        instrumental,
    ] = values.map(Option::unwrap_or_default);

    let (model, layout) = model
        .to_str()
        .and_then(separation_model)
        .and_then(|found| Some((found, layout_for(found.id)?)))
        .ok_or_else(|| usage(format!("unknown model {model:?}")))?;
    let device = match device.to_str() {
        Some("cpu") => DeviceChoice::Cpu,
        Some("gpu") => DeviceChoice::Gpu,
        _ => return Err(usage(format!("unknown device {device:?}"))),
    };
    if device == DeviceChoice::Cpu && !model.runs_on_cpu {
        return Err(usage(format!("{} does not run on the CPU", model.id)));
    }
    let origin = origin
        .to_str()
        .and_then(SourceHash::from_hex)
        .ok_or_else(|| usage(format!("--origin is not a source hash: {origin:?}")))?;

    Ok(Request {
        model,
        layout,
        model_dir: model_dir.into(),
        device,
        origin,
        input: input.into(),
        vocals: vocals.into(),
        instrumental: instrumental.into(),
    })
}
