//! src/secrets-cli.js: `ksproxy secrets`, what the store remembers, for the owner's terminal only. It lists names,
//! dates and a hint of each value, never a token of a login and never more of a value than its hint. A value is in no
//! text but its hint; an error of `--from-file` names the path only when a file was opened there, since a secret may
//! have been given in place of the path.

use std::sync::Arc;

use ksp_base::checks::{check_secret_variable, is_target_name};
use ksp_base::http::Fetch;
use ksp_base::paths::is_project_name;
use ksp_base::traits::{Boxed, OwnerTerminal, StoreRead, Typed};
use ksp_base::trust::{ReadError, read_limited_file};
use ksp_base::{js, text, time};
use ksp_mcpkind::browser_login::is_token_text;
use ksp_mcpkind::login::{LockOptions, with_login_lock};
use ksp_mcpkind::oauth_http::{AskOptions, NOT_HTTP, UNUSABLE, ask_json, login_url_problem, resource_of};
use ksp_secrets::secret_command::SECRET_MAX_BYTES;
use ksp_secrets::vault::{Item, Listed};
use ksp_secrets::vault_access::VaultAccess;
use serde_json::Value;

use crate::cli::Host;
use crate::visible::is_visible;

pub const SECRETS_USAGE: &str = "usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project";
pub const NOTHING_REMEMBERED: &str = "nothing is remembered";
pub const NOTHING_CHANGED: &str = "nothing changed";
pub const TOO_LONG: &str = "the value is longer than 64 KiB; nothing changed";
pub const NEEDS_TERMINAL: &str = "ksproxy secrets set needs a terminal";
pub const EMPTY_VALUE: &str = "the value is empty; nothing changed";

/// The shortest value whose hint shows characters of it: three of twelve are at most a quarter.
pub const HINT_MIN: usize = 12;

const NOT_READ: &str = "the remembered login cannot be read";
const NO_ADDRESS: &str = "it offers no revocation address";
const LOGIN_NAME_RULE: &str = "NAME: must be the name of a login, PROJECT/TARGET, as ksproxy secrets lists it";
const FROM_FILE: &str = "--from-file";

/// What the command asks of the store.
pub trait SecretStore: Send + Sync {
    /// True when something is at the place of the store.
    fn exists(&self) -> bool;
    fn list(&self) -> Boxed<'_, Result<Listed, String>>;
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead>;
    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>>;
    fn remove<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<bool, String>>;
    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>>;
}

impl SecretStore for VaultAccess {
    fn exists(&self) -> bool {
        VaultAccess::exists(self)
    }
    fn list(&self) -> Boxed<'_, Result<Listed, String>> {
        Box::pin(VaultAccess::list(self))
    }
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        Box::pin(VaultAccess::read(self, kind, name))
    }
    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>> {
        Box::pin(VaultAccess::write(self, kind, name, value))
    }
    fn remove<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<bool, String>> {
        Box::pin(VaultAccess::remove(self, kind, name))
    }
    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>> {
        Box::pin(VaultAccess::item_path(self, kind, name))
    }
}

/// `hintOf`: the first two characters, `***` and the last one, or `***` alone for a value of fewer than `HINT_MIN`
/// characters, or one that is no text. A character that is not a visible one is a `?`, so that the hint cannot change
/// the terminal.
pub fn hint_of(value: &Value) -> String {
    let chars: Vec<char> = value.as_str().unwrap_or_default().chars().collect();
    let (Some(first), Some(second), Some(last)) = (chars.first(), chars.get(1), chars.last()) else {
        return "***".into();
    };
    if chars.len() < HINT_MIN {
        return "***".into();
    }
    let shown = |sign: &char| if is_visible(*sign) { *sign } else { '?' };
    format!("{}{}***{}", shown(first), shown(second), shown(last))
}

/// `sizeOf`: in B below 1 KiB, else in KiB with one decimal.
pub fn size_of(value: &str) -> String {
    let bytes = value.len();
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        #[allow(clippy::cast_precision_loss)]
        let kib = bytes as f64 / 1024.0;
        format!("{} KiB", js::to_fixed1(kib))
    }
}

// What the list shows of a value: its size when it holds a line break, as the content of a file does, else its hint.
fn shown_of(value: &Value) -> String {
    match value.as_str() {
        Some(text) if text.contains(['\r', '\n']) => size_of(text),
        _ => hint_of(value),
    }
}

// The day of the time written, in the local time of this machine.
fn local_day(written: &str) -> String {
    match time::date_ms(&written.into()) {
        Some(ms) => {
            let at = time::local(ms);
            format!("{}-{:02}-{:02}", at.year, at.month, at.day)
        }
        None => "NaN-NaN-NaN".into(),
    }
}

// The list line of a login: its address without query, and only when it is an http or https address.
fn login_line(item: &Item) -> String {
    let url = item.value.get("url").unwrap_or(&Value::Null);
    let place = match url.as_str() {
        Some(text) if login_url_problem(url).is_none() => format!(", {}", resource_of(text)),
        _ => String::new(),
    };
    format!("login {}{place}, remembered {}", item.name, local_day(&item.written))
}

struct Command<'a> {
    host: &'a Host,
    terminal: Arc<dyn OwnerTerminal>,
    vault: Arc<dyn SecretStore>,
}

impl Command<'_> {
    // Each remembered login, then each secret, with its hint or size (when standard output is a terminal) and the day
    // it was written; then the damaged files, which give exit 1.
    async fn list(&self) -> i32 {
        let listed = match self.vault.list().await {
            Ok(listed) => listed,
            Err(error) => return self.failed(&error),
        };
        let hints = self.host.io.stdout.is_tty();
        let mut shown = false;
        for item in &listed.items {
            let line = match item.kind.as_str() {
                "login" => login_line(item),
                "secret" => {
                    let value = if hints {
                        format!("{}, ", shown_of(&item.value))
                    } else {
                        String::new()
                    };
                    format!("secret {}, {value}remembered {}", item.name, local_day(&item.written))
                }
                _ => continue,
            };
            self.host.out(&line);
            shown = true;
        }
        if !shown {
            self.host.out(NOTHING_REMEMBERED);
        }
        for file in &listed.damaged {
            self.host.err(&format!("a damaged entry: vault/{file}"));
        }
        i32::from(!listed.damaged.is_empty())
    }

    fn failed(&self, message: &str) -> i32 {
        self.host.err(message);
        1
    }

    async fn remember(&self, name: &str, value: &str, shown: &str) -> i32 {
        if let Err(error) = self.vault.write("secret", name, &value.into()).await {
            return self.failed(&error);
        }
        self.host.err(&format!("remembered {name}, {shown}"));
        0
    }

    // The content of the file, read before the store is touched, and kept as it is. The file is never changed.
    async fn set_from_file(&self, name: &str, path: &str) -> i32 {
        let shown = text::sanitize_for_terminal(path);
        let limit = u64::try_from(SECRET_MAX_BYTES).unwrap_or(u64::MAX);
        let (place, problem) = match read_limited_file(path, false, limit) {
            Err(ReadError::File(problem)) => (shown, format!("the file {}", problem.0)),
            Err(ReadError::System(error, _)) => {
                let code = js::error_code(&error).unwrap_or("undefined");
                ("PATH".into(), format!("the file cannot be read ({code})"))
            }
            Ok(bytes) if bytes.is_empty() => (shown, "the file is empty".into()),
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(content) if !content.contains('\0') => {
                    let size = size_of(&content);
                    return self.remember(name, &content, &size).await;
                }
                _ => (shown, "the file holds a NUL character or text that is not UTF-8".into()),
            },
        };
        self.failed(&format!("{place}: {problem}; nothing changed"))
    }

    // One value for a name. With no terminal nothing is touched, also when the value is given: the command is for the
    // owner. Else an existing store is opened first, so that a locked one does not throw away a typed value, then the
    // value is asked, and written after the turn at the terminal ended, since the unlock takes one.
    async fn set(&self, name: &str, source: Source<'_>) -> i32 {
        if !self.terminal.can_ask() {
            return self.failed(NEEDS_TERMINAL);
        }
        match source {
            Source::File(path) => return self.set_from_file(name, path).await,
            Source::Given(value) => {
                if value.is_empty() {
                    return self.failed(EMPTY_VALUE);
                }
                if value.len() > SECRET_MAX_BYTES {
                    return self.failed(TOO_LONG);
                }
                return self.remember(name, value, &hint_of(&value.into())).await;
            }
            Source::Ask => {}
        }
        if self.vault.exists()
            && let Err(error) = self.vault.list().await
        {
            return self.failed(&error);
        }
        let prompt = format!("{name} (hidden, Enter to skip): ");
        let answer = {
            let mut turn = self.terminal.exclusive(false).await;
            turn.ask(&prompt, None).await
        };
        match answer {
            Typed::Cancelled => 1,
            Typed::TooLong => self.failed(TOO_LONG),
            Typed::Text(value) if value.is_empty() => {
                self.host.err(NOTHING_CHANGED);
                0
            }
            Typed::Text(value) => self.remember(name, &value, &hint_of(&value.as_str().into())).await,
        }
    }

    // The removal of one remembered value. The store is never made for it.
    async fn forget(&self, name: &str) -> i32 {
        match self.vault.remove("secret", name).await {
            Err(error) => self.failed(&error),
            Ok(false) => self.failed(&format!("{name} is not remembered")),
            Ok(true) => {
                self.host.out(&format!("forgot {name}"));
                0
            }
        }
    }

    // Tells the server of a login that it is over (RFC 7009): one POST to its stored revocation address. Gives None,
    // or why it was not told; never a token.
    async fn tell_server(&self, value: &Value) -> Option<&'static str> {
        let field = |key: &str| value.as_object().and_then(|login| login.get(key));
        // Only null says that there is no refresh token: a key that is left out is no usable one.
        let has_refresh = field("refreshToken") != Some(&Value::Null);
        let token = field(if has_refresh { "refreshToken" } else { "accessToken" });
        let token = token.and_then(Value::as_str).filter(|token| is_token_text(token));
        let client = field("clientId");
        let Some(token) = token.filter(|_| client.is_none_or(Value::is_string)) else {
            return Some(NOT_READ);
        };
        let address = field("revocationAddress").filter(|address| !address.is_null());
        let Some(address) = address else {
            return Some(NO_ADDRESS);
        };
        let Some(address) = address.as_str().filter(|_| login_url_problem(address).is_none()) else {
            return Some(NOT_HTTP);
        };
        let hint = if has_refresh { "refresh_token" } else { "access_token" };
        let mut form = vec![
            ("token".to_owned(), token.to_owned()),
            ("token_type_hint".to_owned(), hint.to_owned()),
        ];
        if let Some(client) = client.and_then(Value::as_str) {
            form.push(("client_id".to_owned(), client.to_owned()));
        }
        let fetch: &dyn Fetch = &*self.host.fetch;
        let options = AskOptions {
            method: "POST",
            form: Some(form),
            ..AskOptions::new(fetch)
        };
        match ask_json(address, options).await {
            Err(error) => Some(error.error),
            Ok(answer) => (!(200..300).contains(&answer.status)).then_some(UNUSABLE),
        }
    }

    // The login as read, None for a damaged one; the error is the exit code, once its text was said.
    async fn read_login(&self, name: &str) -> Result<Option<Value>, i32> {
        match self.vault.read("login", name).await {
            StoreRead::Value { value, .. } => Ok(Some(value)),
            StoreRead::Failed { damaged: true, .. } => Ok(None),
            StoreRead::Failed { error, .. } => Err(self.failed(&error)),
            StoreRead::Missing => Err(self.failed(&format!("{name} is not remembered"))),
        }
    }

    // Reads the login again, tells its server, and removes it, a damaged one too.
    async fn forget_read(&self, name: &str) -> i32 {
        let login = match self.read_login(name).await {
            Ok(login) => login,
            Err(code) => return code,
        };
        let reason = match login {
            Some(value) => self.tell_server(&value).await,
            None => Some(NOT_READ),
        };
        if let Some(reason) = reason {
            self.host
                .err(&format!("the server was not told that the login is over: {reason}"));
        }
        match self.vault.remove("login", name).await {
            Err(error) => self.failed(&error),
            Ok(false) => self.failed(&format!("{name} is not remembered")),
            Ok(true) => {
                self.host.out(&format!("forgot {name}"));
                0
            }
        }
    }

    // The removal of one remembered login. It runs under the lock of the login when that can be taken: a renewal that
    // is under way is waited for, and the server hears of the token that is current now. A lock that cannot be taken in
    // time, or a place that is not known, never keeps the owner from forgetting.
    async fn forget_login(&self, name: &str) -> i32 {
        if let Err(code) = self.read_login(name).await {
            return code;
        }
        let Ok(path) = self.vault.item_path("login", name).await else {
            return self.forget_read(name).await;
        };
        let limits = &self.host.lock_limits;
        let options = LockOptions {
            wait: limits.lock_wait,
            stale: limits.lock_stale,
            stop: None,
        };
        let locked = with_login_lock(&format!("{path}.lock"), &options, |_| self.forget_read(name)).await;
        match locked {
            Ok(code) => code,
            Err(_) => self.forget_read(name).await,
        }
    }
}

// Where the value of `set` comes from.
enum Source<'a> {
    Ask,
    Given(&'a str),
    File(&'a str),
}

// What the words after `set NAME` give, or None for a wrong form. --help or -h, as the value or as the path, asks for
// help. --from-file is never a value: alone, with =, before the name or after a value it is a mistyped form.
fn set_source<'a>(name: &str, words: &'a [String]) -> Option<Source<'a>> {
    let help = |word: &str| word == "--help" || word == "-h";
    if name.starts_with(FROM_FILE) {
        return None;
    }
    match words {
        [] => Some(Source::Ask),
        [first, path] if first == FROM_FILE => (!path.is_empty() && !help(path)).then_some(Source::File(path)),
        [first] => {
            let joined = first.strip_prefix(FROM_FILE).is_some_and(|rest| rest.starts_with('='));
            (first != FROM_FILE && !help(first) && !joined).then_some(Source::Given(first))
        }
        _ => None,
    }
}

/// `secretsCommand`: the words after `secrets`; the exit code.
pub(crate) async fn secrets_command(
    args: &[String],
    host: &Host,
    terminal: Arc<dyn OwnerTerminal>,
    vault: Arc<dyn SecretStore>,
) -> i32 {
    let command = Command { host, terminal, vault };
    let usage = |message: &str| host.usage_error(message);
    let (word, name, more) = match args {
        [] => return command.list().await,
        [word, name, more @ ..] => (word.as_str(), name.as_str(), more),
        _ => return usage(SECRETS_USAGE),
    };
    let source = match word {
        "set" => set_source(name, more),
        "forget" if more.is_empty() => Some(Source::Ask),
        _ => None,
    };
    let Some(source) = source else {
        return usage(SECRETS_USAGE);
    };
    let forget = word == "forget";
    // One slash makes the name of a login, PROJECT/TARGET, when both parts follow their rules.
    if forget && let Some((project, target)) = name.split_once('/') {
        if is_project_name(project) && is_target_name(target) {
            return command.forget_login(name).await;
        }
        // A word with a slash that is no login name is told as a mistyped login name.
        return usage(LOGIN_NAME_RULE);
    }
    // The text names the word NAME, never the name that was given, since a mistyped value could stand there.
    if let Err(error) = check_secret_variable(&name.into(), "NAME", "the secret") {
        return usage(&error.0);
    }
    if forget {
        command.forget(name).await
    } else {
        command.set(name, source).await
    }
}

/// The name after `set` when it follows the rule of secret names, else none (`nameOfSet`).
pub(crate) fn name_of_set(args: &[String]) -> Option<String> {
    match args {
        [word, name, ..] if word == "set" => check_secret_variable(&name.as_str().into(), "NAME", "the secret").ok(),
        _ => None,
    }
}
