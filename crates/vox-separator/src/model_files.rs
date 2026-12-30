//! モデルのファイルがそろっているかの確かめ。

use std::fs;
use std::path::Path;

use vox_model::SeparationModelFile;

/// `dir` に一覧のファイルがすべてあり、大きさが合うか。
pub(crate) fn check(files: &[SeparationModelFile], dir: &Path) -> Result<(), String> {
    for file in files {
        let path = dir.join(file.name);
        let len = fs::metadata(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?
            .len();
        if len != file.bytes {
            return Err(format!(
                "{} has {len} bytes instead of {}",
                path.display(),
                file.bytes
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use vox_testkit::TempDir;

    use super::*;

    const FILES: [SeparationModelFile; 2] = [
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
    ];

    fn folder(graph: Option<usize>, weights: Option<usize>) -> TempDir {
        let dir = TempDir::new("model-files");
        for (name, len) in [("graph.onnx", graph), ("weights.data", weights)] {
            if let Some(len) = len {
                fs::write(dir.path().join(name), vec![0; len]).expect("write a model file");
            }
        }
        dir
    }

    #[test]
    fn all_files_of_the_listed_sizes_pass() {
        let dir = folder(Some(4), Some(8));
        assert_eq!(check(&FILES, dir.path()), Ok(()));
    }

    #[test]
    fn a_missing_or_wrongly_sized_file_is_named() {
        let cases = [
            (None, Some(8), "graph.onnx"),
            (Some(4), None, "weights.data"),
            (Some(3), Some(8), "graph.onnx"),
            (Some(5), Some(8), "graph.onnx"),
            (Some(4), Some(7), "weights.data"),
            (Some(4), Some(9), "weights.data"),
        ];
        for (graph, weights, name) in cases {
            let dir = folder(graph, weights);
            let result = check(&FILES, dir.path());
            assert!(
                matches!(&result, Err(message) if message.contains(name)),
                "{graph:?} {weights:?}: {result:?}"
            );
        }
    }
}
