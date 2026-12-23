//! The requests of a connection of the network listener or of the page server, read byte by byte as the parser of Node 24 (llhttp, strict) reads them: what it
//! refuses is refused here, at the same limits. hyper takes heads that Node refuses, such as lines that end with a
//! line feed alone, and answers a broken one with other bytes.

use ksp_base::js;

/// The most bytes of the address and the headers of one request, names and values together, and of its trailers.
const HEAD_BYTES: usize = 16 * 1024;
/// The most headers.
const HEADERS: usize = 1000;
/// The most bytes of the extensions of one chunk.
const EXTENSION_BYTES: usize = 16 * 1024;

const METHODS: [&str; 35] = [
    "ACL",
    "BIND",
    "CHECKOUT",
    "CONNECT",
    "COPY",
    "DELETE",
    "GET",
    "HEAD",
    "LINK",
    "LOCK",
    "M-SEARCH",
    "MERGE",
    "MKACTIVITY",
    "MKCALENDAR",
    "MKCOL",
    "MOVE",
    "NOTIFY",
    "OPTIONS",
    "PATCH",
    "POST",
    "PROPFIND",
    "PROPPATCH",
    "PURGE",
    "PUT",
    "QUERY",
    "REBIND",
    "REPORT",
    "SEARCH",
    "SOURCE",
    "SUBSCRIBE",
    "TRACE",
    "UNBIND",
    "UNLINK",
    "UNLOCK",
    "UNSUBSCRIBE",
];

/// A request that is refused before anything of it counts, with the status that Node answers to a server without a
/// `clientError` handler. The page server has one, and answers 400 to each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bad {
    Request,
    /// The extensions of a chunk are too long.
    Extensions,
    /// The address and the headers are too long, or the headers too many.
    Head,
}

impl Bad {
    #[must_use]
    pub fn status(self) -> u16 {
        match self {
            Bad::Request => 400,
            Bad::Extensions => 413,
            Bad::Head => 431,
        }
    }
}

/// The head of a request: what the two servers look at. Of a header that comes twice the first counts, but for `Origin`
/// and `Expect`, whose values are joined with ", " as in Node.
#[derive(Default, Clone)]
pub struct Head {
    pub method: String,
    pub url: String,
    version: (u8, u8),
    pub origin: Option<String>,
    pub host: Option<String>,
    /// It holds the token: no Debug here.
    pub authorization: Option<String>,
    pub(crate) user_agent: Option<String>,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    expect: Option<String>,
    pub keep_alive: bool,
    chunked: bool,
}

/// What a request asks to be told before it sends its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    Nothing,
    Continue,
    Other,
}

impl Head {
    /// `/(?:^|\W)100-continue(?:$|\W)/i` of the header; HTTP/1.1 alone has it.
    #[must_use]
    pub fn expect(&self) -> Expect {
        const CONTINUE: &str = "100-continue";
        let Some(text) = self.expect.as_ref().filter(|_| self.version == (1, 1)) else {
            return Expect::Nothing;
        };
        let text = text.to_ascii_lowercase();
        let edge = |byte: Option<char>| byte.is_none_or(|c| !js::is_word(c));
        let whole = text.match_indices(CONTINUE).any(|(at, _)| {
            let (before, after) = text.split_at(at);
            edge(before.chars().next_back()) && edge(after.chars().nth(CONTINUE.len()))
        });
        if whole { Expect::Continue } else { Expect::Other }
    }
}

/// What came of a request.
pub enum Part {
    Head(Box<Head>),
    /// The last bytes that were used, this many, are of the body.
    Data(usize),
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Start,
    // After a request that closes the connection: nothing but empty lines may come.
    Closed,
    Method,
    BeforeUrl,
    Scheme,
    // The slashes after `scheme:` that are still to come.
    Slashes(u8),
    // The host of an address with a scheme; `true` just after an @.
    Server(bool),
    Url,
    BeforeVersion,
    Version,
    // The line feed that ends the first line, or the line of a header.
    LineEnd,
    FieldStart,
    Name,
    BeforeValue,
    Value,
    // The line feed that ends the head, or the trailers.
    FieldsEnd,
    Body(u64),
    // The body has a coding that ends nowhere.
    Unreadable,
    SizeStart,
    Size,
    ExtensionStart,
    ExtensionName,
    ExtensionValueStart,
    ExtensionValue,
    Quoted,
    Escaped,
    AfterQuoted,
    SizeEnd,
    Data(u64),
    DataEnd,
}

/// The parser of one connection.
#[derive(Clone)]
pub struct Parser {
    // The most bytes and the most headers of a head, and of the trailers.
    head_bytes: usize,
    headers: usize,
    at: At,
    head: Head,
    // The method, the version, or the name or value of a header, as far as it came.
    text: Vec<u8>,
    name: String,
    // The bytes and the fields that count toward the limits.
    bytes: usize,
    fields: usize,
    trailers: bool,
    size: u64,
    // Whether a Transfer-Encoding was there.
    coded: bool,
    // The keep-alive of the request that is read.
    close_said: bool,
    keep_said: bool,
}

// A character of a token (RFC 9110).
fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

// A character of the host of an address with a scheme.
fn is_server(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.!~*'()%;:&=+$,[]".contains(&byte)
}

// As Node reads the bytes of a head: each is one character.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

// As Node joins the values of a header that it keeps all of.
fn join(known: &mut Option<String>, value: &str) {
    match known {
        Some(known) => *known += &format!(", {value}"),
        none => *none = Some(value.into()),
    }
}

impl Default for Parser {
    fn default() -> Parser {
        Parser::new()
    }
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

impl Parser {
    /// With the limits of the network listener.
    #[must_use]
    pub fn new() -> Parser {
        Parser::with_limits(HEAD_BYTES, HEADERS)
    }

    /// With the limits of a server of Node: `head_bytes` is its `maxHeaderSize`, which the address and the headers must
    /// stay under, and `headers` its `maxHeadersCount`, the most headers. Node 24 refuses a request with more, it does
    /// not drop them.
    #[must_use]
    pub fn with_limits(head_bytes: usize, headers: usize) -> Parser {
        Parser {
            head_bytes,
            headers,
            at: At::Start,
            head: Head::default(),
            text: Vec::new(),
            name: String::new(),
            bytes: 0,
            fields: 0,
            trailers: false,
            size: 0,
            coded: false,
            close_said: false,
            keep_said: false,
        }
    }

    /// Whether no request has begun.
    #[must_use]
    pub fn at_rest(&self) -> bool {
        matches!(self.at, At::Start | At::Closed)
    }

    /// Reads on: how many bytes were used, and the part that they end, if any.
    ///
    /// # Errors
    /// What is wrong with the request; the connection is done for.
    pub fn next(&mut self, input: &[u8]) -> Result<(usize, Option<Part>), Bad> {
        // A body without bytes ends at once.
        if self.at == At::Body(0) {
            self.end();
            return Ok((0, Some(Part::End)));
        }
        if self.at == At::Unreadable {
            return Err(Bad::Request);
        }
        let mut used = 0;
        while let Some(rest) = input.get(used..).filter(|rest| !rest.is_empty()) {
            if let At::Body(left) | At::Data(left) = self.at
                && left > 0
            {
                let took = usize::try_from(left).unwrap_or(usize::MAX).min(rest.len());
                let left = left - took as u64;
                self.at = if matches!(self.at, At::Body(_)) {
                    At::Body(left)
                } else {
                    At::Data(left)
                };
                return Ok((used + took, Some(Part::Data(took))));
            }
            let byte = rest.first().copied().unwrap_or_default();
            used += 1;
            if let Some(part) = self.step(byte)? {
                return Ok((used, Some(part)));
            }
        }
        Ok((used, None))
    }

    /// Whether these bytes, which came with the end of a request, are wrong as the start of the next one: its head, and
    /// the line of its first chunk. Node reads that far before it hands on the first request.
    ///
    /// # Errors
    /// What is wrong with that start.
    pub fn look_ahead(&self, input: &[u8]) -> Result<(), Bad> {
        let mut parser = self.clone();
        let (used, _) = parser.next(input)?;
        for byte in input.get(used..).unwrap_or_default() {
            match parser.at {
                At::Unreadable => return Err(Bad::Request),
                At::SizeStart
                | At::Size
                | At::SizeEnd
                | At::ExtensionStart
                | At::ExtensionName
                | At::ExtensionValueStart
                | At::ExtensionValue
                | At::Quoted
                | At::Escaped
                | At::AfterQuoted => parser.step(*byte)?,
                _ => break,
            };
        }
        Ok(())
    }

    fn end(&mut self) {
        let closes = !self.keeps_alive();
        *self = Parser::with_limits(self.head_bytes, self.headers);
        if closes {
            self.at = At::Closed;
        }
    }

    fn keeps_alive(&self) -> bool {
        let (major, minor) = self.head.version;
        if major > 0 && minor > 0 {
            !self.close_said
        } else {
            self.keep_said
        }
    }

    // One more byte that counts toward the limit of the head.
    fn count(&mut self) -> Result<(), Bad> {
        self.bytes += 1;
        if self.bytes >= self.head_bytes {
            return Err(Bad::Head);
        }
        Ok(())
    }

    fn count_extension(&mut self) -> Result<(), Bad> {
        self.bytes += 1;
        if self.bytes > EXTENSION_BYTES {
            return Err(Bad::Extensions);
        }
        Ok(())
    }

    fn url(&mut self, byte: u8, at: At) -> Result<(), Bad> {
        self.count()?;
        self.head.url.push(char::from(byte));
        self.at = at;
        Ok(())
    }

    fn step(&mut self, byte: u8) -> Result<Option<Part>, Bad> {
        match self.at {
            At::Start | At::Closed if matches!(byte, b'\r' | b'\n') => {}
            At::Start | At::Method => self.method(byte)?,
            At::BeforeUrl => self.before_url(byte)?,
            At::Scheme => match byte {
                b':' => self.url(byte, At::Slashes(2))?,
                _ if byte.is_ascii_alphabetic() => self.url(byte, At::Scheme)?,
                _ => return Err(Bad::Request),
            },
            At::Slashes(left) => match (byte, left) {
                (b'/', 1) => self.url(byte, At::Server(false))?,
                (b'/', _) => self.url(byte, At::Slashes(left - 1))?,
                _ => return Err(Bad::Request),
            },
            At::Server(after_at) => match byte {
                b' ' | b'\r' | b'\n' => self.url_end(byte)?,
                b'/' | b'?' => self.url(byte, At::Url)?,
                b'@' if !after_at => self.url(byte, At::Server(true))?,
                _ if is_server(byte) => self.url(byte, At::Server(false))?,
                _ => return Err(Bad::Request),
            },
            At::Url => match byte {
                b' ' | b'\r' | b'\n' => self.url_end(byte)?,
                b'!'..=b'~' => self.url(byte, At::Url)?,
                _ => return Err(Bad::Request),
            },
            At::BeforeVersion if byte == b' ' => {}
            At::BeforeVersion | At::Version => self.version(byte)?,
            At::LineEnd => {
                self.expect(byte, b'\n')?;
                self.at = At::FieldStart;
            }
            At::FieldStart if byte == b'\r' => self.at = At::FieldsEnd,
            At::FieldStart | At::Name => self.name(byte)?,
            At::BeforeValue if is_blank(byte.into()) => {}
            At::BeforeValue | At::Value => self.value(byte)?,
            At::FieldsEnd => {
                self.expect(byte, b'\n')?;
                return self.fields_end().map(Some);
            }
            At::SizeStart | At::Size => self.chunk_size(byte)?,
            At::ExtensionStart
            | At::ExtensionName
            | At::ExtensionValueStart
            | At::ExtensionValue
            | At::Quoted
            | At::Escaped
            | At::AfterQuoted => self.extension(byte)?,
            At::SizeEnd => {
                self.expect(byte, b'\n')?;
                self.bytes = 0;
                self.trailers = self.size == 0;
                self.at = if self.trailers {
                    At::FieldStart
                } else {
                    At::Data(self.size)
                };
            }
            At::Data(_) => {
                self.expect(byte, b'\r')?;
                self.at = At::DataEnd;
            }
            At::DataEnd => {
                self.expect(byte, b'\n')?;
                self.at = At::SizeStart;
            }
            At::Closed | At::Body(_) | At::Unreadable => return Err(Bad::Request),
        }
        Ok(None)
    }

    fn expect(&self, byte: u8, wanted: u8) -> Result<(), Bad> {
        (byte == wanted).then_some(()).ok_or(Bad::Request)
    }

    fn method(&mut self, byte: u8) -> Result<(), Bad> {
        self.at = At::Method;
        if byte == b' ' {
            self.head.method = latin1(&std::mem::take(&mut self.text));
            self.at = At::BeforeUrl;
            return METHODS
                .contains(&self.head.method.as_str())
                .then_some(())
                .ok_or(Bad::Request);
        }
        self.text.push(byte);
        let begun = |method: &&str| method.as_bytes().starts_with(&self.text);
        METHODS.iter().any(begun).then_some(()).ok_or(Bad::Request)
    }

    fn before_url(&mut self, byte: u8) -> Result<(), Bad> {
        let at = match byte {
            b' ' => return Ok(()),
            // CONNECT names a host alone.
            _ if self.head.method == "CONNECT" => {
                self.at = At::Server(false);
                return self.step(byte).map(drop);
            }
            b'/' | b'*' => At::Url,
            _ if byte.is_ascii_alphabetic() => At::Scheme,
            _ => return Err(Bad::Request),
        };
        self.url(byte, at)
    }

    // A first line without a version is HTTP/0.9.
    fn url_end(&mut self, byte: u8) -> Result<(), Bad> {
        self.head.version = (0, 9);
        self.at = match byte {
            b' ' => At::BeforeVersion,
            b'\r' => At::LineEnd,
            _ => At::FieldStart,
        };
        Ok(())
    }

    fn version(&mut self, byte: u8) -> Result<(), Bad> {
        const VERSIONS: [(&[u8], (u8, u8)); 4] = [
            (b"HTTP/1.1", (1, 1)),
            (b"HTTP/1.0", (1, 0)),
            (b"HTTP/2.0", (2, 0)),
            (b"HTTP/0.9", (0, 9)),
        ];
        self.at = At::Version;
        if byte == b'\r' {
            let text = std::mem::take(&mut self.text);
            let found = VERSIONS.iter().find(|(name, _)| *name == text);
            self.head.version = found.ok_or(Bad::Request)?.1;
            self.at = At::LineEnd;
            return Ok(());
        }
        self.text.push(byte);
        let mut begun = VERSIONS.iter().filter(|(name, _)| name.starts_with(&self.text));
        begun.next().map(drop).ok_or(Bad::Request)
    }

    fn name(&mut self, byte: u8) -> Result<(), Bad> {
        if byte != b':' {
            if !is_token(byte) {
                return Err(Bad::Request);
            }
            self.at = At::Name;
            self.count()?;
            self.text.push(byte.to_ascii_lowercase());
            return Ok(());
        }
        self.name = latin1(&std::mem::take(&mut self.text));
        self.fields += 1;
        if self.name.is_empty() {
            return Err(Bad::Request);
        }
        if self.fields > self.headers {
            return Err(Bad::Head);
        }
        self.at = At::BeforeValue;
        Ok(())
    }

    fn value(&mut self, byte: u8) -> Result<(), Bad> {
        self.at = At::Value;
        match byte {
            b'\r' => {
                let value = latin1(&std::mem::take(&mut self.text));
                self.at = At::LineEnd;
                self.field(value.trim_end_matches(is_blank))
            }
            b'\t' | b' '..=b'~' | 0x80.. => {
                self.count()?;
                self.text.push(byte);
                Ok(())
            }
            _ => Err(Bad::Request),
        }
    }

    // One header, or one trailer, which says nothing more but can still be wrong.
    fn field(&mut self, value: &str) -> Result<(), Bad> {
        let head = &mut self.head;
        // Of these the first one counts.
        let first = |known: &mut Option<String>| {
            known.get_or_insert_with(|| value.into());
        };
        let tokens = || {
            value
                .split(',')
                .map(|token| token.trim_matches(is_blank).to_ascii_lowercase())
        };
        match self.name.as_str() {
            "content-length" => {
                let digits = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
                if self.coded || head.content_length.is_some() || !digits {
                    return Err(Bad::Request);
                }
                head.content_length = Some(value.parse().map_err(|_| Bad::Request)?);
            }
            // `chunked` must be there once, as the last one. After another last one nothing can be read, but the head
            // counts, and its own checks come first.
            "transfer-encoding" => {
                let chunked = tokens().filter(|token| token == "chunked").count();
                let last = tokens().next_back().is_some_and(|token| token == "chunked");
                if head.chunked || head.content_length.is_some() || value.is_empty() || chunked > usize::from(last) {
                    return Err(Bad::Request);
                }
                self.coded = true;
                head.chunked = last;
            }
            "connection" | "proxy-connection" => {
                self.keep_said |= tokens().any(|token| token == "keep-alive");
                self.close_said |= tokens().any(|token| token.split(is_blank).next() == Some("close"));
            }
            _ if self.trailers => {}
            "host" => first(&mut head.host),
            "authorization" => first(&mut head.authorization),
            "user-agent" => first(&mut head.user_agent),
            "content-type" => first(&mut head.content_type),
            "origin" => join(&mut head.origin, value),
            "expect" => join(&mut head.expect, value),
            _ => {}
        }
        Ok(())
    }

    fn fields_end(&mut self) -> Result<Part, Bad> {
        if self.trailers {
            self.end();
            return Ok(Part::End);
        }
        (self.bytes, self.fields) = (0, 0);
        self.at = if self.head.chunked {
            At::SizeStart
        } else if self.coded {
            At::Unreadable
        } else {
            At::Body(self.head.content_length.unwrap_or_default())
        };
        let kept = Head {
            version: self.head.version,
            chunked: self.head.chunked,
            content_length: self.head.content_length,
            ..Head::default()
        };
        let mut head = std::mem::replace(&mut self.head, kept);
        head.keep_alive = self.keeps_alive();
        Ok(Part::Head(Box::new(head)))
    }

    fn chunk_size(&mut self, byte: u8) -> Result<(), Bad> {
        if self.at == At::SizeStart {
            self.size = 0;
        } else if byte == b'\r' {
            self.at = At::SizeEnd;
            return Ok(());
        } else if byte == b';' {
            self.at = At::ExtensionStart;
            self.bytes = 0;
            return Ok(());
        }
        let digit = char::from(byte).to_digit(16).ok_or(Bad::Request)?;
        let size = self.size.checked_mul(16).ok_or(Bad::Request)?;
        self.size = size + u64::from(digit);
        self.at = At::Size;
        Ok(())
    }

    // `;name`, `;name=value` or `;name="value"`, more than once. Node takes empty ones too, but not a `;` at the end.
    fn extension(&mut self, byte: u8) -> Result<(), Bad> {
        self.at = match (self.at, byte) {
            (At::Quoted, b'"') => At::AfterQuoted,
            (At::Quoted, b'\\') => At::Escaped,
            (At::Quoted | At::Escaped, b'\t' | b' '..=b'~' | 0x80..) => At::Quoted,
            (At::Quoted | At::Escaped, _) => return Err(Bad::Request),
            (_, b'\r') if self.at != At::ExtensionStart => At::SizeEnd,
            (_, b';') => At::ExtensionStart,
            (At::ExtensionStart | At::ExtensionName, b'=') => At::ExtensionValueStart,
            (At::ExtensionValueStart | At::ExtensionValue, b'"') => At::Quoted,
            (At::ExtensionStart | At::ExtensionName, _) if is_token(byte) => At::ExtensionName,
            (At::ExtensionValueStart | At::ExtensionValue, _) if is_token(byte) => At::ExtensionValue,
            _ => return Err(Bad::Request),
        };
        if matches!(self.at, At::SizeEnd | At::ExtensionStart | At::ExtensionValueStart) {
            return Ok(());
        }
        self.count_extension()
    }
}
