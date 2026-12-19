//! キャッシュの掃除と使用量の測定。 消してよいのは `pcm\` の直下の `<ハッシュ>.pcm` と
//! `<ハッシュ>.<プロセス ID>-<ジョブ ID>.pcm.tmp` だけ (名前は `cache.rs` の `pcm_path`・`tmp_path` の形)。
//! ログは書かない (vox-io は tracing を持たないので、結果を `CleanupReport` で返す)。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use vox_model::SourceHash;

use crate::fs_ops::{EntryKind, FileOps};
use crate::instance_lock::check_other_instances;
use crate::pins::{PcmPins, Removal};

/// 一時ファイルを消す年齢の境。 これより大きく古いものだけ消す。
const TMP_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// `clean_cache` の結果。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CleanupReport {
    /// 消したファイル。
    pub removed: Vec<PathBuf>,
    /// 消そうとして失敗したファイル。 すでになかったもの (別のプロセスが先に消した) は入れない。
    pub failed: Vec<PathBuf>,
    /// 掃除の後の使用量 (バイト)。
    pub bytes_after: u64,
    /// ほかのアプリが動いていると判定した (動いている間は `.pcm` を消さない)。
    pub other_instances_running: bool,
    /// 異常終了で残ったロックのファイルのうち、消したもの。
    pub locks_removed: Vec<PathBuf>,
    /// 異常終了で残ったロックのファイルのうち、消そうとして失敗したもの。
    pub locks_failed: Vec<PathBuf>,
}

/// 消す候補のファイル。
struct Candidate {
    path: PathBuf,
    /// ファイル名 (更新時刻が同じときの順番に使う)。
    name: String,
    len: u64,
    modified: SystemTime,
}

/// キャッシュのフォルダをたどった結果。
#[derive(Default)]
struct Scan {
    /// キャッシュのフォルダ自身が (再解析ポイントでない) フォルダだった。
    cache_is_dir: bool,
    /// 数えたすべてのファイルの大きさの合計。
    total: u64,
    pcm_files: Vec<Candidate>,
    tmp_files: Vec<Candidate>,
}

/// キャッシュのフォルダを掃除する。 古い一時ファイルを消し、使用量が `limit_bytes` を超えている間、
/// 更新時刻の古い `.pcm` から消す。 `stop` が真になったら途中でやめる (そのときの結果は使わない)。
///
/// 一時ファイルを消した後、`.pcm` を消す前に、ほかのアプリが動いているかを 1 回調べる
/// (`own_lock` は自分のロックのファイルのパス。 `check_other_instances` を参照)。
/// 動いている (調べられない場合を含む) ときは `.pcm` を 1 つも消さない。 キャッシュのフォルダが
/// フォルダでないときは、調べずに何もしない。
pub fn clean_cache(
    cache_dir: &Path,
    limit_bytes: u64,
    now: SystemTime,
    fs: &dyn FileOps,
    pins: &PcmPins,
    stop: &AtomicBool,
    own_lock: Option<&Path>,
) -> CleanupReport {
    let mut report = CleanupReport::default();
    let scan = scan_cache(cache_dir, fs, stop);
    let mut total = scan.total;

    for tmp in &scan.tmp_files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // 更新時刻が `now` より後のもの (`duration_since` が失敗するもの) は消さない
        let is_old = now
            .duration_since(tmp.modified)
            .is_ok_and(|age| age > TMP_MAX_AGE);
        if !is_old {
            continue;
        }
        match fs.remove_file(&tmp.path) {
            Ok(()) => {
                total = total.saturating_sub(tmp.len);
                report.removed.push(tmp.path.clone());
            }
            // 別のプロセスが先に消した
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                total = total.saturating_sub(tmp.len);
            }
            Err(_) => report.failed.push(tmp.path.clone()),
        }
    }

    if scan.cache_is_dir && !stop.load(Ordering::Relaxed) {
        let others = check_other_instances(cache_dir, own_lock, now, fs);
        report.other_instances_running = others.running;
        report.locks_removed = others.removed;
        report.locks_failed = others.failed;
    }

    let mut pcm_files = scan.pcm_files;
    pcm_files.sort_by(|a, b| (a.modified, &a.name).cmp(&(b.modified, &b.name)));
    for pcm in &pcm_files {
        if report.other_instances_running || total <= limit_bytes || stop.load(Ordering::Relaxed) {
            break;
        }
        match pins.remove_unless_pinned(&pcm.path, fs) {
            Removal::Removed => {
                total = total.saturating_sub(pcm.len);
                report.removed.push(pcm.path.clone());
            }
            Removal::Gone => total = total.saturating_sub(pcm.len),
            Removal::Pinned => {}
            Removal::Failed => report.failed.push(pcm.path.clone()),
        }
    }

    report.bytes_after = total;
    report
}

/// 使用量 (キャッシュのフォルダの下のすべてのファイルの大きさの合計) を測る。 何も消さない。
pub fn measure_cache(cache_dir: &Path, fs: &dyn FileOps, stop: &AtomicBool) -> u64 {
    scan_cache(cache_dir, fs, stop).total
}

/// キャッシュのフォルダを再帰的にたどる。 フォルダ自身が `Dir` でなければ何も数えない。
/// 再解析ポイントと、`inspect`・`list_dir` が失敗したものは、たどらず数えず飛ばす。
fn scan_cache(cache_dir: &Path, fs: &dyn FileOps, stop: &AtomicBool) -> Scan {
    let mut scan = Scan::default();
    let is_dir = fs
        .inspect(cache_dir)
        .is_ok_and(|info| info.kind == EntryKind::Dir);
    if is_dir {
        scan.cache_is_dir = true;
        let pcm_dir = cache_dir.join("pcm");
        scan_dir(cache_dir, &pcm_dir, fs, stop, &mut scan);
    }
    scan
}

fn scan_dir(dir: &Path, pcm_dir: &Path, fs: &dyn FileOps, stop: &AtomicBool, scan: &mut Scan) {
    let Ok(children) = fs.list_dir(dir) else {
        return;
    };
    for child in children {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(info) = fs.inspect(&child) else {
            continue;
        };
        match info.kind {
            EntryKind::Reparse => {}
            EntryKind::Dir => scan_dir(&child, pcm_dir, fs, stop, scan),
            EntryKind::File => {
                scan.total += info.len;
                // 消す候補のパスは、保護のキーと同じ形 (`cache_dir\pcm\<ファイル名>`) で作る
                if dir == pcm_dir {
                    classify(&child, pcm_dir, info.len, info.modified, scan);
                }
            }
        }
    }
}

fn classify(child: &Path, pcm_dir: &Path, len: u64, modified: SystemTime, scan: &mut Scan) {
    let Some(name) = child.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let candidate = || Candidate {
        path: pcm_dir.join(name),
        name: name.to_string(),
        len,
        modified,
    };
    if is_pcm_name(name) {
        scan.pcm_files.push(candidate());
    } else if is_tmp_name(name) {
        scan.tmp_files.push(candidate());
    }
}

/// `<ハッシュ>.pcm` か (ハッシュは 64 桁の小文字の 16 進数)。
fn is_pcm_name(name: &str) -> bool {
    name.strip_suffix(".pcm")
        .is_some_and(|hash| SourceHash::from_hex(hash).is_some())
}

/// `<ハッシュ>.<10 進の数字の並び>-<10 進の数字の並び>.pcm.tmp` か。
fn is_tmp_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".pcm.tmp") else {
        return false;
    };
    let Some((hash, ids)) = stem.split_once('.') else {
        return false;
    };
    let Some((process_id, job_id)) = ids.split_once('-') else {
        return false;
    };
    SourceHash::from_hex(hash).is_some() && is_digits(process_id) && is_digits(job_id)
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}
