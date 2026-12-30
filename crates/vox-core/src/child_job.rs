//! 子のプロセスを、呼び出しよりもアプリよりも長く残さない。

use std::ffi::OsString;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

/// 子を止めた後、終わるのを待つ上限。
const STOP_WAIT: Duration = Duration::from_secs(5);
const STOP_POLL: Duration = Duration::from_millis(10);

/// 子のプロセスと、それを入れたジョブ オブジェクト。 捨てると子を止め、終わるのを待つ。
pub(crate) struct ChildJob {
    child: Child,
    /// 閉じると中の子が止まる。 アプリが異常終了しても OS が閉じる。
    _job: Option<OwnedHandle>,
}

impl ChildJob {
    /// 標準入力を空に、標準出力と標準エラーをパイプにして起動する。 黒い窓を出さず、再生が途切れないように
    /// 優先度を下げる。
    pub(crate) fn spawn(program: &Path, args: &[OsString]) -> io::Result<ChildJob> {
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
            .spawn()?;
        // ジョブがなくても分離はできるので、続ける
        let job = kill_on_close_job(&child)
            .inspect_err(
                |error| tracing::warn!(error = %error, "no job object for the child process"),
            )
            .ok();
        Ok(ChildJob { child, _job: job })
    }

    /// 標準出力と標準エラー。 2 回目は `None`。
    pub(crate) fn take_output(&mut self) -> (Option<ChildStdout>, Option<ChildStderr>) {
        (self.child.stdout.take(), self.child.stderr.take())
    }

    /// 終わっていれば終了コード。
    pub(crate) fn exit_code(&mut self) -> io::Result<Option<u32>> {
        let status = self.child.try_wait()?;
        // Windows では終了コードがいつもある。 NTSTATUS は負の値で届くので、ビットのまま読む
        Ok(status.map(|status| status.code().unwrap_or(1) as u32))
    }
}

impl Drop for ChildJob {
    fn drop(&mut self) {
        // 終わった子には何も起きない
        let _ = self.child.kill();
        // `wait` は無期限に待つので使わない
        let deadline = Instant::now() + STOP_WAIT;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(STOP_POLL);
        }
    }
}

/// `child` を入れた、閉じると中のプロセスが止まるジョブ。
fn kill_on_close_job(child: &Child) -> io::Result<OwnedHandle> {
    // SAFETY: 安全の指定も名前もないジョブを作る。 ポインターは渡さない
    let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 作ったばかりで、ほかに持ち主のないハンドル
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` は指定する情報の種類の構造体で、大きさもその値。 呼び出しの間だけ読まれる
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: どちらのハンドルも、持ち主が生きているので有効
    let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
    if assigned == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}
