//! 分離のモデルのファイル。 `<root>\<モデルの識別子>\` に置き、受け取り、検証、削除をする。
//! 受け取り中は `<正式な名前>.<プロセス ID>.<連番>.part` とし、確かめに通ったものだけを正式な名前にする。

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use vox_model::{SeparationModel, SeparationModelFile};

use crate::fs_ops::FileOps;
use crate::progress::Flow;

/// 検証で一度に読む大きさ。
const CHECK_CHUNK_BYTES: u64 = 1024 * 1024;

const PART_SUFFIX: &str = ".part";

/// 受け取りかけの名前の連番。 プロセスの中で重ならない。
static NEXT_PART: AtomicU64 = AtomicU64::new(0);

/// モデルのファイルを置くフォルダ。
#[derive(Clone)]
pub struct ModelFiles {
    root: PathBuf,
    fs: Arc<dyn FileOps>,
}

/// 検証で開いている間、ほかからの削除を許すか。
#[derive(Clone, Copy)]
enum Removal {
    Allowed,
    Denied,
}

/// `check_file` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Valid,
    /// ないか、大きさか SHA-256 が違う。
    Invalid,
    Cancelled,
}

/// 受け取りの失敗。
#[derive(Debug)]
pub enum ReceiveError {
    Cancelled,
    /// 作れない、書けない、読み直せない、名前を変えられない。
    Write(io::Error),
    /// 大きさか SHA-256 が合わない。
    Corrupted,
}

/// 使う直前の検証の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelCheck {
    Valid,
    Cancelled,
    /// ファイルがないか、大きさか SHA-256 が合わなかったので、そのモデルのファイルを消した。
    Removed,
    /// 同じく合わなかったが、消せなかった。
    RemoveFailed,
    /// 読めなかった。 何も消していない。
    Unreadable,
}

impl ModelFiles {
    pub fn new(root: PathBuf, fs: Arc<dyn FileOps>) -> ModelFiles {
        ModelFiles { root, fs }
    }

    /// `<root>\<モデルの識別子>`
    pub fn model_dir(&self, model: &SeparationModel) -> PathBuf {
        self.root.join(model.id)
    }

    /// すべてのファイルがあり、大きさが合うか。 中身は読まない。
    pub fn is_complete(&self, model: &SeparationModel) -> bool {
        let dir = self.model_dir(model);
        model.files.iter().all(|file| {
            self.fs
                .metadata(&dir.join(file.name))
                .is_ok_and(|stamp| stamp.len == file.bytes)
        })
    }

    /// 1 つのファイルの大きさと SHA-256 を確かめる。 `flow` を 1 MiB ごとに呼ぶ。
    pub fn check_file(
        &self,
        model: &SeparationModel,
        file: &SeparationModelFile,
        flow: &mut dyn FnMut() -> Flow,
    ) -> io::Result<FileState> {
        let path = self.model_dir(model).join(file.name);
        self.check_path(&path, file, Removal::Allowed, &mut |_| flow())
    }

    /// 使う直前の検証。 `flow` には、確かめ終えたバイト数の合計を渡す。
    pub fn check_before_use(
        &self,
        model: &SeparationModel,
        flow: &mut dyn FnMut(u64) -> Flow,
    ) -> ModelCheck {
        let dir = self.model_dir(model);
        let mut verified = 0;
        for file in model.files {
            let before = verified;
            let path = dir.join(file.name);
            let mut report = |done| flow(before + done);
            match self.check_path(&path, file, Removal::Allowed, &mut report) {
                Ok(FileState::Valid) => verified += file.bytes,
                Ok(FileState::Cancelled) => return ModelCheck::Cancelled,
                Ok(FileState::Invalid) => {
                    return match self.remove(model) {
                        Ok(()) => ModelCheck::Removed,
                        Err(_) => ModelCheck::RemoveFailed,
                    };
                }
                Err(_) => return ModelCheck::Unreadable,
            }
        }
        ModelCheck::Valid
    }

    /// 受け取りを始める。 フォルダを作り、`.part` のファイルを作る。
    pub fn begin_file(
        &self,
        model: &SeparationModel,
        file: &'static SeparationModelFile,
    ) -> Result<IncomingFile, ReceiveError> {
        let dir = self.model_dir(model);
        self.fs.create_dir_all(&dir).map_err(ReceiveError::Write)?;
        let number = NEXT_PART.fetch_add(1, Ordering::Relaxed);
        let process = std::process::id();
        let part = dir.join(format!("{}.{process}.{number}{PART_SUFFIX}", file.name));
        let writer = self
            .fs
            .create_exclusive(&part)
            .map_err(ReceiveError::Write)?;
        Ok(IncomingFile {
            files: self.clone(),
            file,
            part,
            target: dir.join(file.name),
            writer: Some(writer),
            written: 0,
        })
    }

    /// 使われていない `.part` を消す。 消せないものは残す。
    pub fn remove_leftovers(&self, model: &SeparationModel) {
        let Ok(entries) = self.fs.list_dir(&self.model_dir(model)) else {
            return;
        };
        for path in entries.iter().filter(|path| is_part_of(model, path)) {
            // 書いている途中と検証の途中のものは、削除を共有せずに開いているので、消せずに残る
            let _ = self.fs.remove_file(path);
        }
    }

    /// 一覧にあるファイルと `.part` を消し、空になったフォルダも消す。 一覧のファイルが 1 つでも残れば Err。
    /// 途中で失敗しても、残りのファイルを消す。
    pub fn remove(&self, model: &SeparationModel) -> io::Result<()> {
        self.remove_leftovers(model);
        let dir = self.model_dir(model);
        let mut result = Ok(());
        for file in model.files {
            match self.fs.remove_file(&dir.join(file.name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => result = Err(error),
                _ => {}
            }
        }
        // 中身が残っていれば消せないので、そのままにする
        let _ = self.fs.remove_dir(&dir);
        result
    }

    /// `path` を `file` の大きさと SHA-256 と比べる。 `flow` には、読み終えたバイト数を渡す。
    fn check_path(
        &self,
        path: &Path,
        file: &SeparationModelFile,
        removal: Removal,
        flow: &mut dyn FnMut(u64) -> Flow,
    ) -> io::Result<FileState> {
        match self.hash_path(path, file, removal, flow) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(FileState::Invalid),
            result => result,
        }
    }

    fn hash_path(
        &self,
        path: &Path,
        file: &SeparationModelFile,
        removal: Removal,
        flow: &mut dyn FnMut(u64) -> Flow,
    ) -> io::Result<FileState> {
        // 大きさが違えば、中身を読むまでもない
        if self.fs.metadata(path)?.len != file.bytes {
            return Ok(FileState::Invalid);
        }
        let mut reader = match removal {
            Removal::Allowed => self.fs.open_read(path)?,
            Removal::Denied => self.fs.open_read_deny_delete(path)?,
        };
        let mut hasher = Sha256::new();
        let mut chunk = Vec::new();
        let mut done = 0;
        loop {
            chunk.clear();
            reader
                .by_ref()
                .take(CHECK_CHUNK_BYTES)
                .read_to_end(&mut chunk)?;
            if chunk.is_empty() {
                break;
            }
            hasher.update(&chunk);
            done += chunk.len() as u64;
            if flow(done) == Flow::Cancel {
                return Ok(FileState::Cancelled);
            }
        }
        let digest: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(if digest.eq_ignore_ascii_case(file.sha256) {
            FileState::Valid
        } else {
            FileState::Invalid
        })
    }
}

/// `path` が、`model` のどれかのファイルの受け取りかけか。
fn is_part_of(model: &SeparationModel, path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    name.ends_with(PART_SUFFIX)
        && model.files.iter().any(|file| {
            name.strip_prefix(file.name)
                .is_some_and(|rest| rest.starts_with('.'))
        })
}

/// 受け取り中のファイル。 `finish` が成功する前に捨てると、`.part` を消す。
pub struct IncomingFile {
    files: ModelFiles,
    file: &'static SeparationModelFile,
    part: PathBuf,
    target: PathBuf,
    writer: Option<Box<dyn Write + Send>>,
    written: u64,
}

impl IncomingFile {
    /// 決まった大きさを超えたら Corrupted。
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), ReceiveError> {
        self.written += bytes.len() as u64;
        if self.written > self.file.bytes {
            return Err(ReceiveError::Corrupted);
        }
        match &mut self.writer {
            Some(writer) => writer.write_all(bytes).map_err(ReceiveError::Write),
            None => Ok(()),
        }
    }

    /// 閉じて、大きさと、読み直した SHA-256 を確かめ、正式な名前にする。 `flow` を検証の 1 MiB ごとと、名前を変える直前に呼ぶ。
    pub fn finish(mut self, flow: &mut dyn FnMut() -> Flow) -> Result<(), ReceiveError> {
        if let Some(mut writer) = self.writer.take() {
            writer.flush().map_err(ReceiveError::Write)?;
        }
        // 名前を変える前にディスクに書き出す (`project.rs` と同じく、閉じてすぐ)
        self.files
            .fs
            .sync_all(&self.part)
            .map_err(ReceiveError::Write)?;
        // 書いたはずのものではなく、ディスクにあるものを確かめる。 別のアプリの後始末に消されないように開く
        let mut report = |_| flow();
        match self
            .files
            .check_path(&self.part, self.file, Removal::Denied, &mut report)
        {
            Ok(FileState::Valid) => {}
            Ok(FileState::Invalid) => return Err(ReceiveError::Corrupted),
            Ok(FileState::Cancelled) => return Err(ReceiveError::Cancelled),
            Err(error) => return Err(ReceiveError::Write(error)),
        }
        if flow() == Flow::Cancel {
            return Err(ReceiveError::Cancelled);
        }
        let Err(error) = self.files.fs.rename(&self.part, &self.target) else {
            return Ok(());
        };
        // 別のアプリが先に置いて使っていると、置き換えられない。 そこに正しいものがあれば成功とする
        let mut report = |_| flow();
        match self
            .files
            .check_path(&self.target, self.file, Removal::Allowed, &mut report)
        {
            Ok(FileState::Valid) => Ok(()),
            Ok(FileState::Cancelled) => Err(ReceiveError::Cancelled),
            _ => Err(ReceiveError::Write(error)),
        }
    }
}

impl Drop for IncomingFile {
    fn drop(&mut self) {
        // 開いたままでは消せないので、先に閉じる。 名前を変えた後は、`.part` はもうない
        self.writer = None;
        let _ = self.files.fs.remove_file(&self.part);
    }
}
