//! What `onActivity` of the engine is told, one report for each request that ksproxy sends, for the owner's terminal
//! only. No outcome holds a text of the server.

/// Why a request is sent a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// The initialize of a session renewal.
    Renew,
    /// A request sent once more.
    Resend,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReportKind {
    Answered,
    Tools(usize),
    /// The code of the error, when it is a whole number.
    Rpc(Option<f64>),
    /// The status is the one of the report.
    Http,
    /// The limit in milliseconds that ran out.
    Timeout(u64),
    CutOff,
    TooLarge,
    NotJson,
    /// With the fixed reason, when there is one.
    Unreachable(Option<String>),
    None,
}

#[derive(Clone, PartialEq)]
pub struct Report {
    /// The method, or DELETE.
    pub step: String,
    /// The name of the tool of a tools/call, as the server wrote it.
    pub tool: Option<String>,
    pub again: Option<Again>,
    /// None over stdio, and where nothing responded.
    pub status: Option<u16>,
    pub ms: u64,
    pub outcome: ReportKind,
}

// The name of a tool is the server's: it can repeat a secret.
impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Report {{ step: {:?}, status: {:?}, ms: {} }}",
            self.step, self.status, self.ms
        )
    }
}
