//! A loopback HTTP server whose every answer is made by the test, and a `Fetch` over plain TCP that asks 127.0.0.1
//! only, so that no test reaches another machine.

#![allow(dead_code)]

use ksp_base::traits::Boxed;
use ksp_mcpkind::fetch::{Chunks, Fetch, FetchError, FetchRequest, Reply};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

/// A request the server got.
#[derive(Clone)]
pub struct Got {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Got {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// One step of the writing of an answer.
pub enum Step {
    Write(Vec<u8>),
    Wait(Duration),
    /// Close the connection here.
    Close,
    /// Keep the connection open until the client closes it.
    Hold,
}

/// The whole answer: status, headers and a body with its length.
pub fn reply(status: u16, headers: &[(&str, &str)], body: &str) -> Vec<Step> {
    let mut head = head(status, headers);
    head.push_str(&format!("content-length: {}\r\n\r\n{body}", body.len()));
    vec![Step::Write(head.into_bytes())]
}

/// The status line and the headers, without the empty line; the connection closes after the answer.
pub fn head(status: u16, headers: &[(&str, &str)]) -> String {
    let mut head = format!("HTTP/1.1 {status} X\r\nconnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head
}

type Answer = Arc<dyn Fn(&Got, &mpsc::UnboundedSender<Step>) + Send + Sync>;

pub struct Server {
    pub base: String,
    got: Arc<Mutex<Vec<Got>>>,
    /// The requests whose connection the client closed before the answer was over.
    closed_early: Arc<Mutex<Vec<Got>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes.windows(needle.len()).position(|window| window == needle)
}

/// The head of a message, its lines, and what was read past it.
async fn read_head(stream: &mut TcpStream) -> Option<(Vec<String>, Vec<u8>)> {
    let mut read = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        if let Some(at) = find(&read, b"\r\n\r\n") {
            let lines = String::from_utf8_lossy(&read[..at])
                .split("\r\n")
                .map(str::to_owned)
                .collect();
            return Some((lines, read[at + 4..].to_vec()));
        }
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => read.extend_from_slice(&chunk[..n]),
        }
    }
}

fn headers_of(lines: &[String]) -> Vec<(String, String)> {
    let pairs = lines.iter().skip(1).filter_map(|line| line.split_once(':'));
    pairs
        .map(|(name, value)| (name.to_ascii_lowercase(), ksp_base::js::trim(value).to_owned()))
        .collect()
}

async fn serve(mut stream: TcpStream, answer: Answer, got: Arc<Mutex<Vec<Got>>>, closed_early: Arc<Mutex<Vec<Got>>>) {
    let Some((lines, mut body)) = read_head(&mut stream).await else {
        return;
    };
    let headers = headers_of(&lines);
    let length = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut chunk = [0; 4096];
    while body.len() < length {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    let mut first = lines[0].split(' ');
    let request = Got {
        method: first.next().unwrap_or_default().to_owned(),
        path: first.next().unwrap_or_default().to_owned(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    };
    got.lock().unwrap().push(request.clone());
    let (steps, mut todo) = mpsc::unbounded_channel();
    answer(&request, &steps);
    drop(steps);
    let (mut read, mut write) = stream.split();
    let writing = async {
        while let Some(step) = todo.recv().await {
            match step {
                Step::Write(bytes) => write.write_all(&bytes).await.ok()?,
                Step::Wait(time) => tokio::time::sleep(time).await,
                Step::Close => return Some(()),
                Step::Hold => std::future::pending().await,
            }
        }
        write.flush().await.ok()
    };
    let gone = async { while !matches!(read.read(&mut chunk).await, Ok(0) | Err(_)) {} };
    let over = tokio::select! {
        over = writing => over.is_some(),
        () = gone => false,
    };
    if !over {
        closed_early.lock().unwrap().push(request);
    }
}

impl Server {
    /// Listens on a free loopback port; `answer` says what to write for each request.
    pub async fn new(answer: impl Fn(&Got, &mpsc::UnboundedSender<Step>) + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let (got, closed_early) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let answer: Answer = Arc::new(answer);
        let (seen, early) = (got.clone(), closed_early.clone());
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, answer.clone(), seen.clone(), early.clone()));
            }
        });
        Server {
            base,
            got,
            closed_early,
            task,
        }
    }

    /// Closes the listener: nothing can connect again.
    pub async fn stop(&self) {
        self.task.abort();
        while !self.task.is_finished() {
            tokio::task::yield_now().await;
        }
    }

    pub fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    pub fn closed_early(&self) -> Vec<Got> {
        self.closed_early.lock().unwrap().clone()
    }
}

/// `fetch` over plain TCP to 127.0.0.1; any other address is out of reach. Every address asked is kept.
#[derive(Default)]
pub struct Loopback {
    pub asked: Mutex<Vec<String>>,
}

enum Framing {
    Length(usize),
    Chunked,
    Close,
    Done,
}

struct Body {
    stream: TcpStream,
    read: Vec<u8>,
    framing: Framing,
}

impl Body {
    /// More bytes into `read`; false at the end of the connection.
    async fn more(&mut self) -> Result<bool, FetchError> {
        let mut chunk = [0; 65536];
        match self.stream.read(&mut chunk).await {
            Ok(0) => Ok(false),
            Ok(n) => {
                self.read.extend_from_slice(&chunk[..n]);
                Ok(true)
            }
            Err(_) => Err(FetchError::default()),
        }
    }

    async fn piece(&mut self) -> Result<Option<Vec<u8>>, FetchError> {
        let cut = || FetchError {
            reason: Some("the connection was closed by the other side"),
        };
        match self.framing {
            Framing::Done => Ok(None),
            Framing::Close => {
                if self.read.is_empty() && !self.more().await? {
                    return Ok(None);
                }
                Ok(Some(std::mem::take(&mut self.read)))
            }
            Framing::Length(0) => Ok(None),
            Framing::Length(left) => {
                if self.read.is_empty() && !self.more().await? {
                    return Err(cut());
                }
                let take = left.min(self.read.len());
                self.framing = Framing::Length(left - take);
                Ok(Some(self.read.drain(..take).collect()))
            }
            Framing::Chunked => loop {
                if let Some(at) = find(&self.read, b"\r\n") {
                    let size = usize::from_str_radix(&String::from_utf8_lossy(&self.read[..at]), 16);
                    let size = size.map_err(|_| cut())?;
                    if size == 0 {
                        self.framing = Framing::Done;
                        return Ok(None);
                    }
                    if self.read.len() >= at + 2 + size + 2 {
                        let piece = self.read[at + 2..at + 2 + size].to_vec();
                        self.read.drain(..at + 2 + size + 2);
                        return Ok(Some(piece));
                    }
                }
                if !self.more().await? {
                    return Err(cut());
                }
            },
        }
    }
}

impl Chunks for Body {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(self.piece())
    }
}

impl Loopback {
    async fn ask(&self, request: FetchRequest<'_>) -> Result<Reply, FetchError> {
        self.asked.lock().unwrap().push(request.url.to_owned());
        let rest = request.url.strip_prefix("http://").ok_or_else(FetchError::default)?;
        let (authority, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
        if !authority.starts_with("127.0.0.1:") {
            return Err(FetchError::default());
        }
        let path = path.split('#').next().unwrap_or("/");
        let stream = TcpStream::connect(authority).await;
        let mut stream = stream.map_err(|_| FetchError {
            reason: Some("the connection was refused"),
        })?;
        let mut head = format!(
            "{} {path} HTTP/1.1\r\nhost: {authority}\r\nconnection: close\r\n",
            request.method
        );
        for (name, value) in request.headers {
            // What fetch cannot put in a header fails the request before anything is sent.
            if value
                .chars()
                .any(|c| matches!(c, '\r' | '\n' | '\0') || u32::from(c) > 255)
            {
                return Err(FetchError::default());
            }
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some(body) = request.body {
            head.push_str(&format!("content-length: {}\r\n", body.len()));
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(request.body.unwrap_or_default());
        let closed = || FetchError {
            reason: Some("the connection was closed by the other side"),
        };
        stream.write_all(&bytes).await.map_err(|_| closed())?;
        let (lines, read) = read_head(&mut stream).await.ok_or_else(closed)?;
        let status = lines[0]
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(closed)?;
        let headers = headers_of(&lines);
        let value = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        let framing = if matches!(status, 204 | 304) {
            Framing::Done
        } else if value("transfer-encoding") == Some("chunked") {
            Framing::Chunked
        } else {
            value("content-length")
                .and_then(|v| v.parse().ok())
                .map_or(Framing::Close, Framing::Length)
        };
        Ok(Reply {
            status,
            headers,
            body: Box::new(Body { stream, read, framing }),
        })
    }
}

impl Fetch for Loopback {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        Box::pin(self.ask(request))
    }
}
