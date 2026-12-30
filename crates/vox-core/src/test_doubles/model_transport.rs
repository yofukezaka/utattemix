//! 通信しない `ModelTransport` の偽物。 返事は、URL の最後のファイル名ごとに決める。 決めていないファイルには、
//! `separation::small_content` の中身を返す。

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read};
use std::sync::{Arc, Mutex};

use crate::model_transport::{ModelTransport, TransportError, TransportResponse};
use crate::test_doubles::separation::small_content;
use crate::test_doubles::stop::StopPoint;

/// 返事の決め方。
#[derive(Clone)]
pub enum Reply {
    /// 応答を受け取れない。
    Fail(TransportError),
    /// 成功の応答。 本文は `steps` の順に届く。
    Body {
        content_length: Option<u64>,
        steps: Vec<Step>,
    },
    /// 応答を返さずに panic する。
    Panic,
}

/// 本文の読み込みの 1 回。
#[derive(Clone)]
pub enum Step {
    Data(Vec<u8>),
    /// 読み込みが失敗する。
    Break,
    /// 再開するまで、読み込みが戻らない。
    Stop(StopPoint),
}

impl Reply {
    /// `data` を 1 回で返す。
    pub fn ok(data: &[u8]) -> Reply {
        Reply::steps(data.len() as u64, vec![Step::Data(data.to_vec())])
    }

    /// 大きさを `content_length` と名乗り、`steps` の順に返す。
    pub fn steps(content_length: u64, steps: Vec<Step>) -> Reply {
        Reply::Body {
            content_length: Some(content_length),
            steps,
        }
    }
}

#[derive(Default)]
pub struct FakeTransport {
    replies: Mutex<HashMap<String, Reply>>,
    /// 応答を返す前に止まるファイル。
    stops: Mutex<HashMap<String, StopPoint>>,
    requests: Mutex<Vec<String>>,
}

impl FakeTransport {
    pub fn new() -> Arc<FakeTransport> {
        Arc::default()
    }

    /// ファイル `name` への返事を決める。
    pub fn reply(&self, name: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(name.to_string(), reply);
    }

    /// ファイル `name` の応答を、`point` が再開するまで返さない。
    pub fn hold_response(&self, name: &str, point: StopPoint) {
        self.stops.lock().unwrap().insert(name.to_string(), point);
    }

    /// 決めた返事と止める指示を、すべて取り消す。
    pub fn reset(&self) {
        self.replies.lock().unwrap().clear();
        self.stops.lock().unwrap().clear();
    }

    /// 呼ばれた URL (呼ばれた順)。
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl ModelTransport for FakeTransport {
    fn get(&self, url: &str) -> Result<TransportResponse, TransportError> {
        self.requests.lock().unwrap().push(url.to_string());
        let name = url.rsplit('/').next().unwrap_or_default();
        let stop = self.stops.lock().unwrap().get(name).cloned();
        if let Some(point) = stop {
            point.stop();
        }
        let reply = self.replies.lock().unwrap().get(name).cloned();
        match reply.unwrap_or_else(|| Reply::ok(small_content(name))) {
            Reply::Fail(error) => Err(error),
            Reply::Body {
                content_length,
                steps,
            } => Ok(TransportResponse {
                content_length,
                body: Box::new(FakeBody {
                    steps: steps.into(),
                }),
            }),
            Reply::Panic => panic!("通信の panic (テスト)"),
        }
    }
}

struct FakeBody {
    steps: VecDeque<Step>,
}

impl Read for FakeBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while let Some(step) = self.steps.pop_front() {
            match step {
                Step::Data(mut data) => {
                    let taken = data.len().min(buffer.len());
                    buffer[..taken].copy_from_slice(&data[..taken]);
                    if taken < data.len() {
                        self.steps.push_front(Step::Data(data.split_off(taken)));
                    }
                    return Ok(taken);
                }
                Step::Break => return Err(io::Error::other("読み込みの失敗 (テスト)")),
                Step::Stop(point) => point.stop(),
            }
        }
        Ok(0)
    }
}
