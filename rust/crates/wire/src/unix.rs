//! What the servers of this crate share, above all those on the sockets of a session (the servers of src/review.js, src/broker.js and src/control.js): a socket that
//! only the owner's user reaches, and the text of what came in pieces.

use ksp_base::js;
use ksp_base::traits::stopped;
use std::fs::{self, Permissions};
use std::future::poll_fn;
use std::io::{self, ErrorKind};
use std::os::unix::fs::PermissionsExt;
use std::pin::pin;
use std::sync::{Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

/// The most bytes of one read, as Node reads them.
pub const PIECE: usize = 65_536;
/// The most levels of a value that is sent: what `js::parse` of the other side reads.
pub const MAX_DEPTH: usize = 127;

/// A listener on a socket of mode 0600. Its drop removes the file, as the close of a server of Node does.
pub struct Private {
    listener: UnixListener,
    path: String,
}

impl Private {
    /// Listens on `path`. What is there is removed first: an old socket, a file, or a link itself, never what it leads
    /// to. The error is the text of Node's.
    pub fn listen(path: &str) -> Result<Private, String> {
        Private::listen_with(path, |path| fs::set_permissions(path, Permissions::from_mode(0o600)))
    }

    fn listen_with(path: &str, make_private: impl FnOnce(&str) -> io::Result<()>) -> Result<Private, String> {
        if let Err(error) = fs::remove_file(path)
            && error.kind() != ErrorKind::NotFound
        {
            // Linux says EISDIR for a folder, macOS EPERM.
            return Err(if fs::symlink_metadata(path).is_ok_and(|found| found.is_dir()) {
                format!("Path is a directory: rm returned EISDIR (is a directory) {path}")
            } else {
                js::system_error(&error, "rm", &[path])
            });
        }
        let listener = UnixListener::bind(path).map_err(|error| listen_error(&error, path))?;
        // From here on the drop removes the file.
        let listening = Private {
            listener,
            path: path.into(),
        };
        make_private(path).map_err(|error| js::system_error(&error, "chmod", &[path]))?;
        Ok(listening)
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        fs::remove_file(&self.path).ok();
    }
}

// `error.message` of a listen that failed. Node says EACCES for a folder that is not there, and a path that is too long
// never reaches the system here.
fn listen_error(error: &io::Error, path: &str) -> String {
    let number = match error.kind() {
        ErrorKind::NotFound => libc::EACCES,
        ErrorKind::InvalidInput => libc::EINVAL,
        _ => error.raw_os_error().unwrap_or(libc::EINVAL),
    };
    format!("listen {} {path}", system_text(number))
}

/// `EADDRINUSE: address already in use`: the code and the words of an error of the system.
pub fn system_text(number: i32) -> String {
    let text = js::system_error(&io::Error::from_raw_os_error(number), "", &[]);
    text.strip_suffix(", ").unwrap_or(&text).into()
}

/// The frame of a server on such a socket. Its drop ends it as `close` does, without waiting.
pub struct Server {
    end: watch::Sender<bool>,
    running: Mutex<Option<JoinHandle<()>>>,
}

impl Server {
    /// Takes connections and gives each to `serve`, on a task of its own, so that one that fails harms no other; one
    /// more than `most` at a time is closed unread. At the end `finish` gets the listener and the connections that are
    /// still open.
    pub fn start<S, F>(
        listening: Private,
        most: usize,
        serve: impl Fn(UnixStream) -> S + Send + 'static,
        finish: impl FnOnce(Private, JoinSet<()>) -> F + Send + 'static,
    ) -> Server
    where
        S: Future<Output = ()> + Send + 'static,
        F: Future<Output = ()> + Send + 'static,
    {
        let (end, ended) = watch::channel(false);
        let running = tokio::spawn(async move {
            let mut open = JoinSet::new();
            let mut ended = pin!(stopped(ended));
            loop {
                tokio::select! {
                    biased;
                    () = &mut ended => break,
                    // First, so that the place of one that ended is free for the next.
                    Some(_) = open.join_next() => {}
                    stream = accepted(&listening) => {
                        if open.len() < most {
                            open.spawn(serve(stream));
                        }
                    }
                }
            }
            finish(listening, open).await;
        });
        Server {
            end,
            running: Mutex::new(Some(running)),
        }
    }

    /// Ends the server and waits until `finish` is done.
    pub async fn close(&self) {
        self.end.send(true).ok();
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(running) = running {
            running.await.ok();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.end.send(true).ok();
    }
}

/// Ends our side and closes the connection, once all was written.
pub async fn hang_up(mut stream: UnixStream) {
    stream.shutdown().await.ok();
    // What is unread at the close would break the connection for a client that did not read its answer yet.
    let mut buffer = [0; 4096];
    while stream.try_read(&mut buffer).is_ok_and(|read| read > 0) {}
}

/// The next connection.
async fn accepted(listening: &Private) -> UnixStream {
    until_ok(|context| listening.listener.poll_accept(context)).await.0
}

/// The next connection of an accept. One that fails, as when no descriptor is left, is tried again a little later.
pub async fn until_ok<T>(mut accept: impl FnMut(&mut Context<'_>) -> Poll<io::Result<T>>) -> T {
    loop {
        match poll_fn(&mut accept).await {
            Ok(connection) => return connection,
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

/// Reads and drops what still comes, until the other side ends or the connection breaks.
pub async fn gone(reader: &mut (impl AsyncRead + Unpin)) {
    let mut buffer = [0; 1024];
    while reader.read(&mut buffer).await.is_ok_and(|read| read > 0) {}
}

/// The text of bytes that come in pieces, as `setEncoding('utf8')` gives it: a character cut between two pieces waits
/// for its end, and what is no UTF-8 is U+FFFD.
#[derive(Default)]
pub struct Decoder {
    rest: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, piece: &[u8]) -> String {
        self.rest.extend_from_slice(piece);
        let bytes = std::mem::take(&mut self.rest);
        let mut text = String::with_capacity(bytes.len());
        let mut chunks = bytes.utf8_chunks().peekable();
        while let Some(chunk) = chunks.next() {
            text.push_str(chunk.valid());
            let invalid = chunk.invalid();
            // The start of a character at the very end may still be completed.
            let open = chunks.peek().is_none() && std::str::from_utf8(invalid).is_err_and(|e| e.error_len().is_none());
            if open {
                self.rest = invalid.to_vec();
            } else if !invalid.is_empty() {
                text.push(char::REPLACEMENT_CHARACTER);
            }
        }
        text
    }

    /// The end of the stream: a character that never ended is one U+FFFD.
    pub fn end(&mut self) -> &'static str {
        if std::mem::take(&mut self.rest).is_empty() {
            ""
        } else {
            "\u{fffd}"
        }
    }
}

/// Why there is no line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoLine {
    TooLong,
    /// The stream ended or broke before its end.
    Ended,
}

/// What a connection sent so far that was not used yet.
#[derive(Default)]
pub struct Incoming {
    decoder: Decoder,
    pub text: String,
}

impl Incoming {
    /// Reads one more piece; false at the end of the stream.
    pub async fn more(&mut self, stream: &mut UnixStream, buffer: &mut [u8]) -> bool {
        let Ok(read @ 1..) = stream.read(buffer).await else {
            return false;
        };
        self.text += &self.decoder.push(buffer.get(..read).unwrap_or_default());
        true
    }

    /// The next line without its end, which is taken out. It has at most `most` bytes with its end, and `unended` while
    /// its end did not come.
    pub async fn line(
        &mut self,
        stream: &mut UnixStream,
        buffer: &mut [u8],
        most: usize,
        unended: usize,
    ) -> Result<String, NoLine> {
        let mut seen = 0;
        loop {
            let end = self
                .text
                .get(seen..)
                .and_then(|new| new.find('\n'))
                .map(|end| seen + end);
            seen = self.text.len();
            if end.map_or(seen > unended, |end| end + 1 > most) {
                return Err(NoLine::TooLong);
            }
            if let Some(end) = end {
                let rest = self.text.split_off(end + 1);
                let mut line = std::mem::replace(&mut self.text, rest);
                line.pop();
                return Ok(line);
            }
            if !self.more(stream, buffer).await {
                return Err(NoLine::Ended);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Dir, mode_of, names_in};

    #[tokio::test]
    async fn a_socket_is_private_and_goes_with_its_listener() {
        let dir = Dir::new("unix");
        let path = dir.path("s");
        let kept = dir.path("kept");
        fs::write(&kept, "mine").unwrap();
        let old = |i: usize| match i {
            0 => {}
            1 => fs::write(&path, "stale").unwrap(),
            2 => drop(std::os::unix::net::UnixListener::bind(&path).unwrap()),
            3 => std::os::unix::fs::symlink(&kept, &path).unwrap(),
            _ => std::os::unix::fs::symlink(dir.path("nothing"), &path).unwrap(),
        };
        for i in 0..5 {
            old(i);
            let listening = Private::listen(&path).unwrap();
            assert_eq!(mode_of(&path), 0o600);
            assert!(!fs::symlink_metadata(&path).unwrap().is_symlink());
            tokio::net::UnixStream::connect(&path).await.unwrap();
            drop(listening);
            assert_eq!(names_in(&dir.0), ["kept"]);
        }
        assert_eq!(fs::read_to_string(&kept).unwrap(), "mine");
    }

    #[tokio::test]
    async fn the_errors_are_those_of_node() {
        let dir = Dir::new("unix");
        let error = |path: &str| Private::listen(path).err().unwrap();
        let missing = dir.path("missing/s");
        assert_eq!(error(&missing), format!("listen EACCES: permission denied {missing}"));
        let long = dir.path(&"x".repeat(120));
        assert_eq!(error(&long), format!("listen EINVAL: invalid argument {long}"));
        let folder = dir.path("folder");
        fs::create_dir(&folder).unwrap();
        let text = format!("Path is a directory: rm returned EISDIR (is a directory) {folder}");
        assert_eq!(error(&folder), text);
        fs::write(dir.path("file"), "").unwrap();
        assert!(error(&dir.path("file/s")).contains("ENOTDIR"));
        assert_eq!(names_in(&dir.0), ["file", "folder"]);
        // Another start that listens there between the removal and the listen.
        let taken = listen_error(&io::Error::from_raw_os_error(libc::EADDRINUSE), "/s");
        assert_eq!(taken, "listen EADDRINUSE: address already in use /s");
    }

    #[tokio::test]
    async fn a_socket_that_cannot_be_made_private_is_closed() {
        let dir = Dir::new("unix");
        let path = dir.path("s");
        let refuse = |_: &str| Err(io::Error::from_raw_os_error(libc::EPERM));
        let error = Private::listen_with(&path, refuse).err().unwrap();
        assert_eq!(error, format!("EPERM: operation not permitted, chmod '{path}'"));
        assert!(names_in(&dir.0).is_empty());
    }

    #[tokio::test]
    async fn an_accept_that_fails_is_tried_again() {
        let mut tries = 0;
        let got = until_ok(|_| {
            tries += 1;
            Poll::Ready(if tries < 3 {
                Err(io::Error::from_raw_os_error(libc::EMFILE))
            } else {
                Ok(tries)
            })
        });
        assert_eq!(got.await, 3);
    }

    #[test]
    fn a_character_may_come_in_pieces() {
        let whole = "aé中\u{1F600}z\n".as_bytes();
        for cut in 0..=whole.len() {
            let mut decoder = Decoder::default();
            let text = decoder.push(&whole[..cut]) + &decoder.push(&whole[cut..]) + decoder.end();
            assert_eq!(text.as_bytes(), whole);
        }
        // Each byte alone gives the same as all at once, and a cut character at the end is one U+FFFD.
        for bytes in [
            &b"\xff\xe2\x82x\xf0\x9f\x98"[..],
            b"\xc3",
            b"\xed\xa0\x80\xc0\x80",
            b"\xf4\x90\x80\x80",
            b"",
        ] {
            let mut decoder = Decoder::default();
            let mut text: String = bytes.iter().map(|byte| decoder.push(&[*byte])).collect();
            text += decoder.end();
            assert_eq!(text, String::from_utf8_lossy(bytes));
        }
    }
}
