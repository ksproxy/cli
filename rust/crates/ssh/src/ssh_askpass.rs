//! src/ssh-askpass.js: the ssh password helper. ssh runs the program file `ssh-askpass` of the session folder
//! (`askpass` writes it) as its SSH_ASKPASS, and that file runs ksproxy as this part, with the pid of the asking ssh
//! and the text of the question. It asks `ksproxy start` over the socket of KSPROXY_ASK_SOCKET and prints the answer.
//! Without an argument it is the trial and ends with 0 at once. Any failure: no output and exit 1, and the program file
//! then ends the asking ssh, which would send an empty password.

use ksp_base::{Env, js};
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// The one line sent, with its line end. A longer question is sent as `{ token, pid, long: true }`.
pub const MAX_ASK_LINE_BYTES: usize = 4096;
/// ssh reads at most 1023 bytes of the answer.
pub const MAX_ANSWER_BYTES: usize = 1023;
/// The answer line: an answer of 1023 bytes, each one written as an escape of 6 bytes, still fits.
pub const MAX_REPLY_BYTES: usize = 8192;
/// The whole exchange, as long as the run of the ssh that asks.
pub const ASK_TIME_LIMIT: Duration = Duration::from_millis(120_000);

/// Whether ssh takes the text whole as one answer: at most 1023 bytes, without CR, LF and NUL.
pub fn fits_one_line(value: &str) -> bool {
    value.len() <= MAX_ANSWER_BYTES && !value.contains(['\r', '\n', '\0'])
}

/// The text up to the first line end of what was read, once that is there; an error when it is over `most` bytes, the
/// line end counted.
pub(crate) fn whole_line(read: &[u8], most: usize) -> Result<Option<String>, ()> {
    let end = read.iter().position(|byte| *byte == b'\n');
    // A byte that is no UTF-8 is read, and counted, as U+FFFD.
    let line = String::from_utf8_lossy(read.get(..end.unwrap_or(read.len())).unwrap_or_default());
    if line.len() + usize::from(end.is_some()) > most {
        return Err(());
    }
    Ok(end.map(|_| line.into_owned()))
}

/// The answer of one reply line, or None when the line is not exactly `{ "answer": TEXT }` with a text that fits.
fn answer_of(line: &str) -> Option<String> {
    let message = js::parse(line).ok()?;
    let answer = message.as_object().filter(|m| m.len() == 1)?.get("answer")?.as_str()?;
    fits_one_line(answer).then(|| answer.to_owned())
}

/// Sends the question and gives the answer, or None: no socket, a close before a whole line, a line that is too long or
/// broken, or no answer within `limit`.
pub async fn ask_once(socket: &str, token: &str, pid: f64, prompt: &str, limit: Duration) -> Option<String> {
    let pid = js::number(pid);
    let mut line = js::stringify(&json!({ "token": token, "pid": pid, "prompt": prompt }));
    if line.len() + 1 > MAX_ASK_LINE_BYTES {
        line = js::stringify(&json!({ "token": token, "pid": pid, "long": true }));
    }
    line.push('\n');
    let exchange = async {
        let mut stream = UnixStream::connect(socket).await.ok()?;
        stream.write_all(line.as_bytes()).await.ok()?;
        let mut read = Vec::new();
        loop {
            if stream.read_buf(&mut read).await.ok()? == 0 {
                return None;
            }
            if let Some(line) = whole_line(&read, MAX_REPLY_BYTES).ok()? {
                return answer_of(&line);
            }
        }
    };
    tokio::time::timeout(limit, exchange).await.ok()?
}

/// The helper as a program. `argv` is what the program file passes: nothing (the trial), or the pid of the asking ssh
/// and the question. `write` takes the output. Gives the exit code.
pub async fn main(argv: &[String], env: &Env, write: impl FnOnce(&str)) -> i32 {
    let (pid, prompt) = match argv {
        [] => return 0,
        [pid, prompt] => (pid, prompt),
        _ => return 1,
    };
    if pid.starts_with('0') || pid.is_empty() || !pid.chars().all(js::is_digit) {
        return 1;
    }
    let given = |name: &str| env.get(name).filter(|value| !value.is_empty());
    let (Some(socket), Some(token)) = (given("KSPROXY_ASK_SOCKET"), given("KSPROXY_ASK_TOKEN")) else {
        return 1;
    };
    // Digits alone are always a number.
    let pid = pid.parse().unwrap_or(f64::NAN);
    match ask_once(socket, token, pid, prompt, ASK_TIME_LIMIT).await {
        Some(answer) => {
            write(&format!("{answer}\n"));
            0
        }
        None => 1,
    }
}
