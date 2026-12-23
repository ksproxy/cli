//! src/session-tools.js: the tools that the MCP servers of a live session give the agent, from `mcp-tools.json`, which
//! `ksproxy start` writes. The file is used only when it has the shape start writes and the pid and start time of the
//! live session. Anything wrong gives no tools.

use ksp_base::checks::is_target_name;
use ksp_base::js;
use ksp_base::mcp_names::{MAX_NAME, SESSION_BUDGET, TOOLS_FILE};
use ksp_base::session::{self, SESSION_FILE};
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

/// The largest file that is read.
pub const MAX_TOOLS_FILE_BYTES: usize = 4 * SESSION_BUDGET;

/// One tool of the file.
pub struct SessionTool {
    pub target: String,
    pub tool: String,
    pub timeout_seconds: u64,
    /// `{ name, description, inputSchema }`.
    pub definition: Value,
}

// The text of a regular file of at most `max` bytes. It is opened without waiting, so a named pipe never blocks, and
// its size is that of the file opened, so a file replaced meanwhile is never read past `max`.
fn read_small(file: &str, max: usize) -> Option<String> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(file)
        .ok()?;
    let found = opened.metadata().ok()?;
    if !found.is_file() || found.len() > u64::try_from(max).ok()? {
        return None;
    }
    let mut bytes = Vec::new();
    opened.take(found.len()).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

// `===` of two values of different files: an object or a list equals none.
fn strictly(a: &Value, b: &Value) -> bool {
    !a.is_object() && !a.is_array() && a == b
}

// One entry as start writes it.
fn valid(entry: &Value) -> Option<SessionTool> {
    let definition = entry.get("definition")?.as_object()?;
    let target = entry.get("target")?.as_str().filter(|t| is_target_name(t))?;
    let tool = entry.get("tool")?.as_str()?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let seconds = entry
        .get("timeoutSeconds")?
        .as_u64()
        .filter(|s| (1..=600).contains(s))?;
    let name = format!("{target}__{tool}");
    let description = definition.get("description")?.as_str()?;
    let schema = definition.get("inputSchema")?;
    let good = !tool.is_empty()
        && tool.bytes().all(plain)
        && definition.get("name")?.as_str()? == name
        && js::len(&name) <= MAX_NAME
        && schema.is_object()
        && schema.get("type").is_some_and(|t| t == "object");
    good.then(|| SessionTool {
        target: target.to_owned(),
        tool: tool.to_owned(),
        timeout_seconds: seconds,
        definition: json!({"name": name, "description": description, "inputSchema": schema}),
    })
}

/// The tools of the file in `dir` for the live session read from the same folder, in the order of the file.
pub fn read_session_tools(dir: &str, session: &Value) -> Vec<SessionTool> {
    let read = || {
        let text = read_small(&js::path::join(&[dir, TOOLS_FILE]), MAX_TOOLS_FILE_BYTES)?;
        // Start wrote it: half of a surrogate pair in a description does not lose the file.
        let file = js::parse_lossy(&text).ok()?;
        let started = session.get("processStartedAt").unwrap_or(&Value::Null);
        let own = file.get("version")? == 1
            && match (file.get("pid"), session.get("pid")) {
                (Some(a), Some(b)) => strictly(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
            && file.get("processStartedAt").is_some_and(|at| strictly(at, started));
        let tools = file.get("tools")?.as_array().filter(|_| own)?;
        tools.iter().map(valid).collect::<Option<Vec<_>>>()
    };
    read().unwrap_or_default()
}

// The inode, the size and the two times of a file or a folder, or null when there is none.
pub(crate) fn file_stamp(file: &str) -> std::io::Result<Value> {
    match std::fs::metadata(file) {
        Ok(found) => Ok(json!([
            found.ino(),
            found.size(),
            [found.mtime(), found.mtime_nsec()],
            [found.ctime(), found.ctime_nsec()]
        ])),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(Value::Null),
        Err(error) => Err(error),
    }
}

/// A text that changes when `session.json` or `mcp-tools.json` in `dir` is written, appears or goes, and when the
/// process `pid` starts or stops being.
pub fn tools_stamp(dir: &str, pid: Option<i32>) -> std::io::Result<String> {
    let session = file_stamp(&js::path::join(&[dir, SESSION_FILE]))?;
    let tools = file_stamp(&js::path::join(&[dir, TOOLS_FILE]))?;
    let alive = pid.is_some_and(session::pid_alive);
    Ok(js::stringify(&json!([session, tools, alive])))
}

/// `sessionStamp`: the stamp of one session folder, with the pid that its `session.json` has. The file is read only
/// when the stamp is not the one of the last time.
#[derive(Default)]
pub struct SessionStamp {
    pid: Option<i32>,
    last: Option<String>,
}

impl SessionStamp {
    pub fn stamp(&mut self, dir: &str) -> std::io::Result<String> {
        let now = tools_stamp(dir, self.pid)?;
        if self.last.as_ref() == Some(&now) {
            return Ok(now);
        }
        self.pid = session::read_session(dir).and_then(|s| s.get("pid").and_then(session::pid_of));
        let now = tools_stamp(dir, self.pid)?;
        self.last = Some(now.clone());
        Ok(now)
    }
}
