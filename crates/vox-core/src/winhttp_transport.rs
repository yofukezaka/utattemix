//! WinHTTP で分離のモデルを受け取る (f225、docs/adr/0062)。 `unsafe` はここだけ。
//! TLS、証明書の確かめ、プロキシは Windows の既定に任せる。 証明書のエラーを無視する指定はしない。

use std::ffi::c_void;
use std::io::{self, Read};
use std::ptr::{NonNull, null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_INVALID_SERVER_RESPONSE, ERROR_WINHTTP_REDIRECT_FAILED,
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
use windows_sys::core::BOOL;

use crate::model_transport::{ModelTransport, TransportError, TransportResponse};

/// サーバーに名乗る名前。 使う人の情報は入れない。
const AGENT: &str = "Utattemix";
/// 名前の解決、接続、送信を待つ上限。
const TIMEOUT_MS: i32 = 30_000;
/// 受信を待つ上限 (1 回の読み込みごと)。
const RECEIVE_TIMEOUT_MS: i32 = 60_000;

/// Windows の通信の機能を使う `ModelTransport`。
pub struct WinHttpTransport;

/// 応答の番号の読み方。 401 は、Hugging Face がないリポジトリに返す。
fn status_result(status: u32) -> Result<(), TransportError> {
    match status {
        200 => Ok(()),
        401 | 404 | 410 => Err(TransportError::NotFound),
        _ => Err(TransportError::BadResponse),
    }
}

impl ModelTransport for WinHttpTransport {
    fn get(&self, url: &str) -> Result<TransportResponse, TransportError> {
        let rest = url
            .strip_prefix("https://")
            .ok_or(TransportError::BadResponse)?;
        let (host, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
        let request = Request::send(host, path)?;
        let status = request.status()?;
        status_result(status).inspect_err(|_| {
            tracing::warn!(status, "unexpected response");
        })?;
        Ok(TransportResponse {
            content_length: request.content_length(),
            body: Box::new(request),
        })
    }
}

/// 閉じるまで持つ WinHTTP のハンドル。
struct Handle(NonNull<c_void>);

// SAFETY: WinHTTP のハンドルは作ったスレッドに結び付かない。 持ち主は 1 つで、同時に 2 つのスレッドからは使わない
unsafe impl Send for Handle {}

impl Handle {
    /// 作る関数が返した値を受ける。 null は失敗。
    fn new(raw: *mut c_void, operation: &'static str) -> Result<Handle, TransportError> {
        NonNull::new(raw)
            .map(Handle)
            .ok_or_else(|| failed(operation))
    }

    fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// 値が DWORD の指定をする。
    fn set_option(&self, option: u32, value: u32) -> Result<(), TransportError> {
        // SAFETY: ハンドルは開いていて、値は呼び出しの間だけ読まれる 4 バイト
        let done = unsafe {
            WinHttpSetOption(
                self.raw(),
                option,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            )
        };
        check(done, "set option")
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: 開くのに成功したハンドルを、1 回だけ閉じる
        unsafe { WinHttpCloseHandle(self.raw()) };
    }
}

/// `WinHttpReceiveResponse` の失敗の番号の読み方。
fn receive_error(code: Option<i32>) -> TransportError {
    match code.and_then(|code| u32::try_from(code).ok()) {
        Some(ERROR_WINHTTP_REDIRECT_FAILED | ERROR_WINHTTP_INVALID_SERVER_RESPONSE) => {
            TransportError::BadResponse
        }
        _ => TransportError::Connection,
    }
}

/// 失敗した呼び出しの直後に呼び、原因を残す。
fn failed(operation: &'static str) -> TransportError {
    log_failure(operation);
    TransportError::Connection
}

/// 失敗した呼び出しの直後に呼び、原因を残して返す。 エラー番号は、ほかの API を呼ぶ前に取る。
fn log_failure(operation: &'static str) -> io::Error {
    let error = io::Error::last_os_error();
    tracing::warn!(operation = %operation, error = %error, "winhttp failed");
    error
}

fn check(done: BOOL, operation: &'static str) -> Result<(), TransportError> {
    if done == 0 {
        return Err(failed(operation));
    }
    Ok(())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// 送った要求。 フィールドの順に閉じる (子のハンドルが先)。
struct Request {
    request: Handle,
    _connect: Handle,
    _session: Handle,
}

impl Request {
    /// `GET` を HTTPS で送り、応答のヘッダーを受け取る。 指定に失敗したら送らない。
    fn send(host: &str, path: &str) -> Result<Request, TransportError> {
        let agent = wide(AGENT);
        let host = wide(host);
        let verb = wide("GET");
        let path = wide(path);
        // SAFETY: 文字列は 0 で終わり、呼び出しの間生きている。 プロキシの名前は指定しないので null
        let session = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            )
        };
        let session = Handle::new(session, "open")?;
        // SAFETY: ハンドルは開いている
        let done = unsafe {
            WinHttpSetTimeouts(
                session.raw(),
                TIMEOUT_MS,
                TIMEOUT_MS,
                TIMEOUT_MS,
                RECEIVE_TIMEOUT_MS,
            )
        };
        check(done, "set timeouts")?;
        // SAFETY: ハンドルは開いていて、文字列は 0 で終わる
        let connect =
            unsafe { WinHttpConnect(session.raw(), host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
        let connect = Handle::new(connect, "connect")?;
        // SAFETY: ハンドルは開いていて、文字列は 0 で終わる。 版、参照元、受け取る型は指定しないので null
        let request = unsafe {
            WinHttpOpenRequest(
                connect.raw(),
                verb.as_ptr(),
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        let request = Handle::new(request, "open request")?;
        request.set_option(
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
        )?;
        request.set_option(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES)?;
        request.set_option(
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        )?;
        // SAFETY: ハンドルは開いている。 追加のヘッダーも本文もないので null と 0
        let done = unsafe { WinHttpSendRequest(request.raw(), null(), 0, null(), 0, 0, 0) };
        check(done, "send request")?;
        // SAFETY: ハンドルは開いている。 予約の引数は null
        let done = unsafe { WinHttpReceiveResponse(request.raw(), null_mut()) };
        if done == 0 {
            let error = log_failure("receive response");
            return Err(receive_error(error.raw_os_error()));
        }
        Ok(Request {
            request,
            _connect: connect,
            _session: session,
        })
    }

    fn status(&self) -> Result<u32, TransportError> {
        let mut status = 0u32;
        let mut length = size_of::<u32>() as u32;
        // SAFETY: 数値として受け取る指定で、`status` は `length` バイトの書き込み先
        let done = unsafe {
            WinHttpQueryHeaders(
                self.request.raw(),
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut length,
                null_mut(),
            )
        };
        check(done, "query status")?;
        Ok(status)
    }

    /// `Content-Length`。 数値の指定は 32 bit なので、文字列で読む。
    fn content_length(&self) -> Option<u64> {
        let mut text = [0u16; 32];
        let mut length = size_of_val(&text) as u32;
        // SAFETY: `text` は `length` バイトの書き込み先
        let done = unsafe {
            WinHttpQueryHeaders(
                self.request.raw(),
                WINHTTP_QUERY_CONTENT_LENGTH,
                null(),
                text.as_mut_ptr().cast(),
                &mut length,
                null_mut(),
            )
        };
        if done == 0 {
            return None;
        }
        // 成功すると、`length` は終端を除くバイト数
        let text = text.get(..length as usize / 2)?;
        String::from_utf16_lossy(text).trim().parse().ok()
    }
}

/// 応答の本文。
impl Read for Request {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let wanted = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let mut length = 0;
        // SAFETY: `buffer` は `wanted` バイト以上の書き込み先
        let done = unsafe {
            WinHttpReadData(
                self.request.raw(),
                buffer.as_mut_ptr().cast(),
                wanted,
                &mut length,
            )
        };
        if done == 0 {
            let error = io::Error::last_os_error();
            tracing::warn!(error = %error, "winhttp read failed");
            return Err(error);
        }
        Ok(length as usize)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vox_io::{Flow, ModelFiles, RealFileOps};
    use vox_model::SEPARATION_MODELS;

    use super::*;
    use crate::model_download_job::file_url;
    use crate::test_support::TempDir;

    #[test]
    fn winhttp_reads_the_status_of_the_response() {
        assert_eq!(status_result(200), Ok(()));
        for status in [401, 404, 410] {
            assert_eq!(
                status_result(status),
                Err(TransportError::NotFound),
                "{status}"
            );
        }
        for status in [199, 201, 206, 301, 302, 400, 403, 429, 500, 503] {
            assert_eq!(
                status_result(status),
                Err(TransportError::BadResponse),
                "{status}"
            );
        }
    }

    #[test]
    fn winhttp_reads_the_error_number_of_a_failed_response() {
        let table = [
            // リダイレクトに失敗した
            (12156, TransportError::BadResponse),
            // 応答が壊れている
            (12152, TransportError::BadResponse),
            // 名前を解決できない
            (12007, TransportError::Connection),
            // 時間切れ
            (12002, TransportError::Connection),
            // 証明書
            (12175, TransportError::Connection),
        ];
        for (code, expected) in table {
            assert_eq!(receive_error(Some(code)), expected, "{code}");
        }
    }

    #[test]
    fn winhttp_refuses_a_url_that_is_not_https_without_connecting() {
        for url in ["http://huggingface.co/x", "ftp://x/y"] {
            assert_eq!(
                WinHttpTransport.get(url).err(),
                Some(TransportError::BadResponse),
                "{url}"
            );
        }
    }

    /// 本物の通信で、証明書の確かめが効くことと、モデルを受け取れることを確かめる。 手元でだけ動かす。
    #[test]
    #[ignore = "本物の通信をする"]
    fn winhttp_checks_certificates_and_receives_a_model_file() {
        for url in [
            "https://expired.badssl.com/",
            "https://wrong.host.badssl.com/",
            "https://self-signed.badssl.com/",
            "https://untrusted-root.badssl.com/",
        ] {
            let result = WinHttpTransport.get(url).err();
            println!("{url} -> {result:?}");
            assert_eq!(result, Some(TransportError::Connection), "{url}");
        }

        // 蒸留版の小さい方のファイル。 転送先からの受け取りになる
        let model = &SEPARATION_MODELS[0];
        let file = &model.files[0];
        assert_eq!(file.name, "duality_student_core_t1100.onnx");
        let url = file_url(model, file);
        let mut response = WinHttpTransport.get(&url).expect("受け取りを始められる");
        println!("{url} -> content_length {:?}", response.content_length);
        assert_eq!(response.content_length, Some(5_539_495));
        let tmp = TempDir::new("winhttp-real");
        let files = ModelFiles::new(tmp.path().to_path_buf(), Arc::new(RealFileOps));
        let mut incoming = files.begin_file(model, file).expect("書ける");
        let mut buffer = vec![0; 64 * 1024];
        let mut received = 0;
        loop {
            let length = response.body.read(&mut buffer).expect("読める");
            if length == 0 {
                break;
            }
            incoming.write(&buffer[..length]).expect("大きさを超えない");
            received += length;
        }
        println!("received {received} bytes");
        assert_eq!(received, 5_539_495);
        // 大きさと SHA-256 が合わなければ失敗する
        incoming
            .finish(&mut || Flow::Continue)
            .expect("大きさと SHA-256 が合う");
        println!("size and sha256 match {}", file.sha256);
    }
}
