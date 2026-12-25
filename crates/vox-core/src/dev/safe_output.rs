//! 試聴のコマンドが共有する、出力の安全の規則。 出力のファイルは、リポジトリのどの作業ツリーの中にも
//! 書かない (手元の音源から作った音を、誤ってコミットしないため)。 作業ツリーの判定は git を起動せず、
//! `.git` のファイルとフォルダを読んで行う。 入力のファイルは変更しない。

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, ErrorKind, Write};
use std::path::{Component, Path, PathBuf, Prefix};

use vox_io::{AudioFormat, DecodeError, DecodeSink, Decoder, DefaultDecoder, SinkError};

/// 入力と出力のパスを確かめて、実体のパス (入力、出力) を返す。
///
/// 次のときは何も書かずに `Err` (標準エラーに出す文) を返す: 入力を読めない、または `check_output` が拒む。
/// 出力の親のフォルダは作らない。
///
/// # Errors
///
/// 上のとき。
pub(crate) fn check_paths(
    input: &Path,
    output: &Path,
    workspace_root: &Path,
) -> Result<(PathBuf, PathBuf), String> {
    let input_resolved = input
        .canonicalize()
        .map_err(|error| format!("入力を読めません: {error}"))?;
    let output_resolved = check_output(
        output,
        std::slice::from_ref(&input_resolved),
        workspace_root,
    )
    .map_err(|refusal| match refusal {
        OutputRefusal::Folder(reason) => format!(
            "出力のフォルダを確認できません: {}: {reason}",
            output.display()
        ),
        OutputRefusal::Repository(reason) => format!(
            "リポジトリの作業ツリーを調べられません: {}: {reason}",
            workspace_root.display()
        ),
        OutputRefusal::SameAsInput => refusal.to_string(),
        OutputRefusal::Network | OutputRefusal::InsideRepository | OutputRefusal::Exists => {
            format!("{refusal}: {}", output.display())
        }
    })?;
    Ok((input_resolved, output_resolved))
}

/// 出力のファイルに書けない理由。 文にはパスを含まない。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OutputRefusal {
    /// 出力のフォルダを確認できない (理由)。
    Folder(String),
    /// ネットワークのパス (UNC)。
    Network,
    /// リポジトリの作業ツリーを調べられない (理由)。
    Repository(String),
    /// 作業ツリーの中。
    InsideRepository,
    /// 入力のどれかと同じ。
    SameAsInput,
    /// すでにある。
    Exists,
}

impl fmt::Display for OutputRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder(reason) => {
                write!(formatter, "出力のフォルダを確認できません: {reason}")
            }
            Self::Network => formatter.write_str("出力のファイルがネットワークのパス (UNC) です"),
            Self::Repository(reason) => write!(
                formatter,
                "リポジトリの作業ツリーを調べられません: {reason}"
            ),
            Self::InsideRepository => {
                formatter.write_str("出力のファイルがリポジトリの作業ツリーの中にあります")
            }
            Self::SameAsInput => formatter.write_str("出力のファイルが入力と同じです"),
            Self::Exists => formatter.write_str("出力のファイルがすでにあります"),
        }
    }
}

/// 出力のパスを確かめて、実体のパスを返す。 何も作らない。
///
/// 次のときは `Err` を返す: 出力のフォルダを確認できない、出力のファイルがネットワークのパス (UNC)・
/// リポジトリの作業ツリーの中・入力のどれかと同じ・すでにある。
///
/// 前提: `inputs` は `canonicalize` 済みのパス。
///
/// # Errors
///
/// 上のとき。
pub(crate) fn check_output(
    output: &Path,
    inputs: &[PathBuf],
    workspace_root: &Path,
) -> Result<PathBuf, OutputRefusal> {
    let output_resolved = resolve_output(output).map_err(OutputRefusal::Folder)?;
    // `\\localhost\E$\...` のような UNC の別名は、`canonicalize` しても `\\?\UNC\...` のままで、ローカルの
    // パス (`\\?\E:\...`) と前方一致しない。 同じフォルダを指していても作業ツリーの中と判定できないので拒む
    if is_network_path(&output_resolved) {
        return Err(OutputRefusal::Network);
    }
    let folders = repository_folders(workspace_root).map_err(OutputRefusal::Repository)?;
    if folders
        .iter()
        .any(|folder| output_resolved.starts_with(folder))
    {
        return Err(OutputRefusal::InsideRepository);
    }
    if fs::symlink_metadata(&output_resolved).is_ok() {
        // 大文字小文字の違いや、シンボリックリンクを通した同じファイルは、実体のパスで比べる
        let existing = output_resolved.canonicalize().ok();
        if existing.is_some_and(|existing| inputs.contains(&existing)) {
            return Err(OutputRefusal::SameAsInput);
        }
        return Err(OutputRefusal::Exists);
    }
    Ok(output_resolved)
}

/// WAV のファイルを書けない理由。 文にはパスを含まない。
#[derive(Debug)]
pub(crate) enum WriteRefusal {
    /// WAV の大きさの上限を超える。
    TooLarge,
    /// ファイルがすでにある。
    Exists,
    /// ファイルを作れない。
    Create(std::io::Error),
    /// ファイルを書けない。
    Write(std::io::Error),
}

impl fmt::Display for WriteRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => formatter.write_str("出力が WAV の大きさの上限 (4 GiB) を超えます"),
            Self::Exists => formatter.write_str("出力のファイルがすでにあります"),
            Self::Create(error) => write!(formatter, "出力のファイルを作れません: {error}"),
            Self::Write(error) => write!(formatter, "出力のファイルを書けません: {error}"),
        }
    }
}

/// 32-bit float の WAV を、まだないファイルとして書く。 作った後に同じ名前のファイルができていても上書きしない
/// (`create_new`)。 書けなかったときは、作ったファイルを消す。
///
/// # Errors
///
/// 出力が WAV の大きさの上限 (4 GiB) を超える、ファイルがすでにある、ファイルを作れない・書けないとき。
pub(crate) fn create_wav(
    output_resolved: &Path,
    channels: u16,
    sample_rate: u32,
    samples: &[f32],
) -> Result<(), WriteRefusal> {
    let bytes = wav_f32_bytes(channels, sample_rate, samples).ok_or(WriteRefusal::TooLarge)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output_resolved)
        .map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                WriteRefusal::Exists
            } else {
                WriteRefusal::Create(error)
            }
        })?;
    if let Err(error) = file.write_all(&bytes).and_then(|()| file.flush()) {
        drop(file);
        let _ = fs::remove_file(output_resolved);
        return Err(WriteRefusal::Write(error));
    }
    Ok(())
}

/// `create_wav` で書き、書けなければ出力のパスを添えた文を返す。 `output_display` はエラーの文に出す、引数で
/// 渡されたままのパス。
///
/// # Errors
///
/// `create_wav` が返すとき。
pub(crate) fn write_new_wav(
    output_resolved: &Path,
    output_display: &Path,
    channels: u16,
    sample_rate: u32,
    samples: &[f32],
) -> Result<(), String> {
    let shown = output_display.display();
    create_wav(output_resolved, channels, sample_rate, samples).map_err(|refusal| match refusal {
        WriteRefusal::TooLarge => refusal.to_string(),
        WriteRefusal::Exists => format!("{refusal}: {shown}"),
        WriteRefusal::Create(error) => {
            format!("出力のファイルを作れません: {shown}: {error}")
        }
        WriteRefusal::Write(error) => {
            format!("出力のファイルを書けません: {shown}: {error}")
        }
    })
}

/// 32-bit float の WAV (44 バイトの標準のヘッダー + リトルエンディアンのサンプル)。 `vox_testkit::wav_f32`
/// と同じバイト列 (テストが比べる)。 vox-testkit は `[dependencies]` に入れないので、ここに持つ。
/// 大きさの上限 (4 GiB) を超えるなら `None`。
fn wav_f32_bytes(channels: u16, sample_rate: u32, samples: &[f32]) -> Option<Vec<u8>> {
    let data_len = u32::try_from(samples.len() * 4)
        .ok()
        .filter(|len| len.checked_add(36).is_some())?;
    let block_align = channels.saturating_mul(4);
    let mut bytes = Vec::with_capacity(44 + samples.len() * 4);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(
        &sample_rate
            .saturating_mul(u32::from(block_align))
            .to_le_bytes(),
    );
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    Some(bytes)
}

/// デコードした PCM をメモリに集める受け手 (キャッシュのファイルは書かない)。
struct Collector {
    samples: Vec<f32>,
}

impl DecodeSink for Collector {
    fn format(&mut self, _format: AudioFormat) -> Result<(), SinkError> {
        Ok(())
    }

    fn samples(&mut self, interleaved: &[f32], _bytes_read: u64) -> Result<(), SinkError> {
        self.samples.extend_from_slice(interleaved);
        Ok(())
    }
}

/// 入力のファイルをデコードして、インターリーブの PCM と形式を返す。
pub(crate) fn read_input(path: &Path) -> Result<(Vec<f32>, AudioFormat), String> {
    let file = File::open(path).map_err(|error| format!("入力を読めません: {error}"))?;
    let len = file
        .metadata()
        .map_err(|error| format!("入力を読めません: {error}"))?
        .len();
    let mut reader = BufReader::new(file);
    let mut collector = Collector {
        samples: Vec::new(),
    };
    let format = DefaultDecoder
        .decode(&mut reader, len, &mut collector)
        .map_err(|error| {
            let reason = match error {
                DecodeError::Unsupported => "対応していない形式です".to_string(),
                DecodeError::Corrupt => "ファイルが壊れています".to_string(),
                DecodeError::Io(error) => error.to_string(),
                DecodeError::Sink(error) => error.to_string(),
            };
            format!("入力を読めません: {reason}")
        })?;
    Ok((collector.samples, format))
}

/// 出力のファイルが入る可能性のあるリポジトリのフォルダ (`canonicalize` 済み)。
///
/// - `workspace_root` 自身
/// - main のチェックアウト: `workspace_root/.git` がフォルダなら `workspace_root` 自身。 ファイルなら、その
///   `gitdir:` の先の `commondir` を辿った共通の `.git` の親
/// - 共通の `.git` の `worktrees/*/gitdir` に書かれた、各 worktree の `.git` の親
///
/// 作業ツリーが消えていて `canonicalize` できないフォルダは除く。 git は起動しない。
///
/// 前提: 共通の `.git` フォルダの親が main のチェックアウトである。 `git init --separate-git-dir` で `.git` を
/// 別の場所に置いた場合と、ベアリポジトリを共通の `.git` にした場合は、この前提が外れる (親のフォルダが
/// main のチェックアウトでない)。 そのときも `workspace_root` と `worktrees/*/gitdir` が指す worktree は
/// 禁止するが、main のチェックアウトは禁止しきれない。 本リポジトリの普通の `.git` フォルダの構成では外れない。
fn repository_folders(workspace_root: &Path) -> Result<Vec<PathBuf>, String> {
    let root = workspace_root
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let mut folders = vec![root.clone()];
    if let Some(common_git) = common_git_dir(&root) {
        if let Some(main_checkout) = common_git.parent() {
            folders.push(main_checkout.to_path_buf());
        }
        if let Ok(entries) = fs::read_dir(common_git.join("worktrees")) {
            for entry in entries.flatten() {
                let Ok(text) = fs::read_to_string(entry.path().join("gitdir")) else {
                    continue;
                };
                if let Some(worktree) = Path::new(text.trim()).parent() {
                    folders.push(worktree.to_path_buf());
                }
            }
        }
    }
    Ok(folders
        .into_iter()
        .filter_map(|folder| folder.canonicalize().ok())
        .collect())
}

/// `root` の共通の `.git` フォルダ。 `root/.git` がフォルダならそれ自身、ファイルなら `gitdir:` の先の
/// `commondir` を辿った先 (`commondir` がなければ `<共通の .git>/worktrees/<名前>` の 2 つ上)。
fn common_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let text = fs::read_to_string(&dot_git).ok()?;
    let target = text.lines().find_map(|line| line.strip_prefix("gitdir:"))?;
    let git_dir = root.join(target.trim());
    let common = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => git_dir.join(text.trim()),
        Err(_) => git_dir.parent()?.parent()?.to_path_buf(),
    };
    common.canonicalize().ok()
}

/// `path` の接頭辞が UNC (`\\server\share\...` と `\\?\UNC\server\share\...`) か。 Windows 以外の
/// パスに接頭辞はなく、常に偽。
fn is_network_path(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
    )
}

/// `output` の置き場所を確かめて、`canonicalize` した親のフォルダにファイル名を足したパスを返す。 親のフォルダは
/// 作らない (なければエラー)。 エラーは理由だけで、パスを含まない。
fn resolve_output(output: &Path) -> Result<PathBuf, String> {
    let Some(file_name) = output.file_name() else {
        return Err("ファイル名がありません".to_string());
    };
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let parent = parent.canonicalize().map_err(|error| error.to_string())?;
    if !parent.is_dir() {
        return Err("フォルダではありません".to_string());
    }
    Ok(parent.join(file_name))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vox_testkit::{TempDir, wav_f32};

    use super::*;

    const RATE: u32 = 48_000;

    /// 一時フォルダの疑似のリポジトリ (`repo`: `.git` フォルダを持つ) と、その外の置き場所 (`outside`)。
    struct Folders {
        _root: TempDir,
        repo: PathBuf,
        outside: PathBuf,
    }

    fn folders() -> Folders {
        let root = TempDir::new("safe-output");
        let repo = root.path().join("repo");
        let outside = root.path().join("outside");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        Folders {
            _root: root,
            repo,
            outside,
        }
    }

    fn write_input(folders: &Folders) -> PathBuf {
        let input = folders.outside.join("in.wav");
        fs::write(&input, wav_f32(1, RATE, &[0.25; 100])).unwrap();
        input
    }

    #[test]
    fn a_new_output_outside_the_repository_is_accepted() {
        let folders = folders();
        let input = write_input(&folders);
        let output = folders.outside.join("out.wav");
        let (input_resolved, output_resolved) =
            check_paths(&input, &output, &folders.repo).expect("受け付ける");
        assert_eq!(input_resolved, input.canonicalize().unwrap());
        assert_eq!(
            output_resolved,
            folders.outside.canonicalize().unwrap().join("out.wav")
        );
    }

    #[test]
    fn an_output_inside_the_repository_is_rejected() {
        let folders = folders();
        let input = write_input(&folders);
        let output = folders.repo.join("out.wav");
        assert_eq!(
            check_paths(&input, &output, &folders.repo),
            Err(format!(
                "出力のファイルがリポジトリの作業ツリーの中にあります: {}",
                output.display()
            ))
        );
        assert!(!output.exists());
    }

    #[test]
    fn an_existing_output_is_rejected_and_left_unchanged() {
        let folders = folders();
        let input = write_input(&folders);
        let output = folders.outside.join("out.wav");
        fs::write(&output, b"existing").unwrap();
        assert_eq!(
            check_paths(&input, &output, &folders.repo),
            Err(format!(
                "出力のファイルがすでにあります: {}",
                output.display()
            ))
        );
        assert_eq!(fs::read(&output).unwrap(), b"existing");
    }

    #[test]
    fn an_output_that_is_the_input_is_rejected() {
        let folders = folders();
        let input = write_input(&folders);
        let before = fs::read(&input).unwrap();
        assert_eq!(
            check_paths(&input, &input, &folders.repo),
            Err("出力のファイルが入力と同じです".to_string())
        );
        assert_eq!(fs::read(&input).unwrap(), before);
    }

    #[test]
    fn an_output_folder_that_does_not_exist_is_rejected_without_creating_it() {
        let folders = folders();
        let input = write_input(&folders);
        let missing = folders.outside.join("no-such-folder");
        let output = missing.join("out.wav");
        let error = check_paths(&input, &output, &folders.repo).expect_err("拒む");
        assert!(
            error.starts_with("出力のフォルダを確認できません: "),
            "{error}"
        );
        assert!(!missing.exists());
    }

    #[test]
    fn an_unreadable_input_is_rejected() {
        let folders = folders();
        let missing = folders.outside.join("missing.wav");
        let output = folders.outside.join("out.wav");
        let error = check_paths(&missing, &output, &folders.repo).expect_err("拒む");
        assert!(error.starts_with("入力を読めません: "), "{error}");
    }

    #[test]
    fn a_refusal_names_the_reason_without_a_path() {
        let cases = [
            (
                OutputRefusal::Folder("理由".to_string()),
                "出力のフォルダを確認できません: 理由",
            ),
            (
                OutputRefusal::Network,
                "出力のファイルがネットワークのパス (UNC) です",
            ),
            (
                OutputRefusal::Repository("理由".to_string()),
                "リポジトリの作業ツリーを調べられません: 理由",
            ),
            (
                OutputRefusal::InsideRepository,
                "出力のファイルがリポジトリの作業ツリーの中にあります",
            ),
            (OutputRefusal::SameAsInput, "出力のファイルが入力と同じです"),
            (OutputRefusal::Exists, "出力のファイルがすでにあります"),
        ];
        for (refusal, text) in cases {
            assert_eq!(refusal.to_string(), text);
        }
    }

    #[test]
    fn check_output_compares_the_output_with_every_input() {
        let folders = folders();
        let first = write_input(&folders).canonicalize().unwrap();
        let second = folders.outside.join("second.wav");
        fs::write(&second, b"second").unwrap();
        let second = second.canonicalize().unwrap();
        let inputs = [first.clone(), second.clone()];
        let existing = folders.outside.join("existing.wav");
        fs::write(&existing, b"existing").unwrap();
        let check = |output: &Path| check_output(output, &inputs, &folders.repo);

        assert_eq!(check(&first), Err(OutputRefusal::SameAsInput));
        assert_eq!(check(&second), Err(OutputRefusal::SameAsInput));
        assert_eq!(check(&existing), Err(OutputRefusal::Exists));
        assert_eq!(
            check(&folders.repo.join("out.wav")),
            Err(OutputRefusal::InsideRepository)
        );
        let missing = check(&folders.outside.join("no-such-folder").join("out.wav"));
        assert!(
            matches!(missing, Err(OutputRefusal::Folder(_))),
            "{missing:?}"
        );
        assert_eq!(
            check(&folders.outside.join("out.wav")),
            Ok(folders.outside.canonicalize().unwrap().join("out.wav"))
        );
    }

    #[test]
    fn create_wav_refuses_without_naming_the_path() {
        let folders = folders();
        let existing = folders.outside.join("existing.wav");
        fs::write(&existing, b"existing").unwrap();
        let refused = create_wav(&existing, 1, RATE, &[0.5; 8]).map_err(|r| r.to_string());
        assert_eq!(refused, Err("出力のファイルがすでにあります".to_string()));
        assert_eq!(fs::read(&existing).unwrap(), b"existing");

        let missing = folders.outside.join("no-such-folder").join("out.wav");
        let refused = create_wav(&missing, 1, RATE, &[0.5; 8]).map_err(|r| r.to_string());
        let message = refused.err().unwrap_or_default();
        assert!(
            message.starts_with("出力のファイルを作れません: "),
            "{message}"
        );
        assert!(!message.contains("no-such-folder"), "{message}");

        let new = folders.outside.join("new.wav");
        assert!(create_wav(&new, 1, RATE, &[0.5; 8]).is_ok());
        assert_eq!(fs::read(&new).unwrap(), wav_f32(1, RATE, &[0.5; 8]));
    }

    /// `D:\a\b` を `\\localhost\D$\a\b` にする (管理共有の UNC の別名)。 ドライブ文字がなければ `None`。
    #[cfg(windows)]
    fn admin_share_alias(path: &Path) -> Option<PathBuf> {
        let text = path.to_str()?;
        let mut chars = text.chars();
        let drive = chars.next()?;
        (drive.is_ascii_alphabetic() && chars.next() == Some(':')).then(|| {
            PathBuf::from(format!(
                r"\\localhost\{}$\{}",
                drive.to_ascii_uppercase(),
                text[2..].trim_start_matches('\\')
            ))
        })
    }

    #[cfg(windows)]
    #[test]
    fn a_network_path_output_is_rejected() {
        let folders = folders();
        let input = write_input(&folders);
        let Some(alias) = admin_share_alias(&folders.outside) else {
            eprintln!("ドライブ文字のパスでないので、このテストを飛ばす");
            return;
        };
        // 管理共有に届かない環境 (共有が無効、権限がない) では飛ばす
        if !alias.is_dir() {
            eprintln!(
                "管理共有に届かないので、このテストを飛ばす: {}",
                alias.display()
            );
            return;
        }
        let output = alias.join("out.wav");
        assert_eq!(
            check_paths(&input, &output, &folders.repo),
            Err(format!(
                "出力のファイルがネットワークのパス (UNC) です: {}",
                output.display()
            ))
        );
        assert!(!folders.outside.join("out.wav").exists());
    }

    #[test]
    fn a_written_wav_reads_back_as_the_same_samples() {
        let folders = folders();
        let samples: Vec<f32> = (0..64).map(|n| (n as f32 * 0.37).sin() * 0.8).collect();
        let output = folders.outside.join("out.wav");
        write_new_wav(&output, &output, 2, RATE, &samples).expect("書ける");
        let (read, format) = read_input(&output).expect("読める");
        assert_eq!(format.channels, 2);
        assert_eq!(format.sample_rate, RATE);
        assert_eq!(read.len(), samples.len());
        let first_difference = read
            .iter()
            .zip(&samples)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first_difference, None);
    }

    #[test]
    fn writing_over_an_existing_file_is_rejected_and_leaves_it_unchanged() {
        let folders = folders();
        let output = folders.outside.join("out.wav");
        fs::write(&output, b"existing").unwrap();
        assert_eq!(
            write_new_wav(&output, &output, 1, RATE, &[0.5; 8]),
            Err(format!(
                "出力のファイルがすでにあります: {}",
                output.display()
            ))
        );
        assert_eq!(fs::read(&output).unwrap(), b"existing");
    }

    #[cfg(windows)]
    #[test]
    fn unc_prefixes_are_network_paths() {
        // 管理共有に届かなくても通る: パスの文字列だけで判定する
        for network in [
            r"\\?\UNC\localhost\E$\workspaces\out.wav",
            r"\\localhost\E$\workspaces\out.wav",
            r"\\server\share\out.wav",
            r"\\?\UNC\server\share",
        ] {
            assert!(is_network_path(Path::new(network)), "{network}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn local_prefixes_are_not_network_paths() {
        for local in [
            r"\\?\E:\workspaces\out.wav",
            r"E:\workspaces\out.wav",
            r"\\.\E:\out.wav",
            r"relative\out.wav",
            r"\rooted\out.wav",
        ] {
            assert!(!is_network_path(Path::new(local)), "{local}");
        }
    }

    #[test]
    fn paths_without_a_prefix_are_not_network_paths() {
        for local in ["out.wav", "sub/out.wav", "/rooted/out.wav", "../out.wav"] {
            assert!(!is_network_path(Path::new(local)), "{local}");
        }
    }
}
