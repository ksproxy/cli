//! The kind itself (src/kinds/ssh/index.js).

use crate::init::{INIT_CHECK_LIMIT, InitCheck, check_init_list, check_init_runs, init_input, parse_init, usable_init};
use crate::master::{
    CloseTimes, GivenUp, check_master, close_master, close_stale_sockets, exec_args, jump_prefix, ssh_config_text,
};
use crate::warnings::{NEEDS_INIT, rule_is_plain, rule_warnings};
use ksp_base::allowlist::{
    self, Allow, AllowError, Decision, Refusal, Refused, Trace, check_raw_ssh_command, describe_allow, is_regex_rule,
    is_safe_token, plain_words_refusal, split_command, trace_when_marking, with_at,
};
use ksp_base::checks::{
    Checked, InventoryError, SSH_CONNECTION_KEYS, check_allow, check_block, check_keys, check_review,
    known_hosts_files, ssh_connection,
};
use ksp_base::jumps::zsh_equals_word;
use ksp_base::login_texts::{key_alone_text, not_needed};
use ksp_base::refs::is_secret_ref;
use ksp_base::session::pid_of;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CloseLimit, CommandCtx, Decided, Detail, Kind, MasterOpen, Names, OpenCtx, OpenFailed,
    Opened, PasswordLogin, PlaceFile, RecordCtx, Secrets, SessionFile, Spawn, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, block, exec, js, paths, shared, spans};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

/// The kind `ssh`.
pub struct SshKind;

const NAMES: Names = Names {
    key: "ssh",
    flag: Some("ssh"),
    label: "ssh",
    word: "ssh",
    noun: "ssh server",
    count_noun: "server(s)",
};

const TOOL: Tool = Tool {
    name: "ssh_exec",
    name_key: "server",
    detail_key: "command",
    detail: Detail::Text,
};

/// The line of AGENT.md for a target whose rules may name a word that is not plain.
const NAMED_WORDS_LINE: &str = "- A word of a command that no rule writes out is plain: letters, digits and `_ @ % + = : , . / -`. Quotes, pipes, redirects and other shell syntax pass only in a word that a rule writes, at the place where it writes it; the words are sent joined by single spaces.";

fn refused(reason: impl Into<String>, short: impl Into<String>) -> Decision {
    Decision::Refused(Refused {
        reason: reason.into(),
        short: short.into(),
        ..Refused::default()
    })
}

/// A field inside a text, as a template of JavaScript writes it.
fn template(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".into(), js::to_text)
}

fn truthy<'a>(target: &'a Object, key: &str) -> Option<&'a Value> {
    target.get(key).filter(|value| js::is_truthy(value))
}

/// The block list of a target when it holds something (`block?.length > 0`).
fn some_block(target: &Object) -> Option<&Value> {
    target.get("block").filter(|block| match block {
        Value::Array(rules) => !rules.is_empty(),
        Value::String(text) => !text.is_empty(),
        _ => false,
    })
}

/// The items of a list as `join` of JavaScript writes them.
fn items(value: Option<&Value>) -> Vec<String> {
    let list = value.and_then(Value::as_array);
    let shown = |item: &Value| {
        if item.is_null() {
            String::new()
        } else {
            js::to_text(item)
        }
    };
    list.into_iter().flatten().map(shown).collect()
}

/// Where a command goes: through jumps, and into a shell that `init` opens.
#[derive(Clone, Copy)]
struct Way {
    jumped: bool,
    init: bool,
}

/// The built-in checks of a command for the words that no rule names: plain words, no first word with "-", and, with
/// jumps or init, no word that zsh may rewrite. With jumps and without init a word that is not plain is refused even
/// when a rule names it, as each server on the way reads the command.
fn command_refusal(words: &[String], named: &[bool], way: Way) -> Option<Refusal> {
    if let Some(plain) = plain_words_refusal(words, named) {
        return Some(plain);
    }
    if way.jumped
        && !way.init
        && let Some(at) = words.iter().position(|word| !is_safe_token(word))
    {
        return Some(with_at(Refusal::new(NEEDS_INIT, "needs init"), vec![at], None));
    }
    if !way.jumped && !way.init {
        return None;
    }
    let loose = |i: usize| named.get(i) != Some(&true);
    let mut places = words.iter().enumerate();
    let (at, _) = places.find(|(i, word)| loose(*i) && zsh_equals_word(word))?;
    let where_to = if way.jumped { "jumps" } else { "init" };
    let reason = format!("a word may not start with \"=\" or contain \"==\" or \":=\" on a target with {where_to}");
    Some(with_at(Refusal::new(reason, "unsafe \"=\" word"), vec![at], None))
}

/// The rules of the allow list up to the first item that is no text, and why the list ends there. Node walks the list
/// and fails at such an item, so a rule before it still allows.
fn rules_of(allow: &Value) -> (Allow, Option<String>) {
    match Allow::read(allow) {
        Ok(allow) => (allow, None),
        Err(why) => {
            let list = allow.as_array().map(Vec::as_slice).unwrap_or_default();
            let rules = list.iter().map_while(Value::as_str).map(str::to_owned).collect();
            (Allow::Rules(rules), Some(why))
        }
    }
}

/// A refusal of a reader, with the place of the character it refuses.
fn reader_refusal(error: AllowError) -> Decided {
    let trace = trace_when_marking(|| allowlist::reader_trace(&error));
    Decision::Refused(Refused {
        reason: error.message,
        short: error.short,
        trace,
        ..Refused::default()
    })
    .into()
}

fn not_usable(what: &str, env: &Env) -> Decided {
    let start = paths::start_command(env).unwrap_or_else(|_| "ksproxy start".into());
    refused(
        format!("this target's {what} not usable; ask the user to restart {start}"),
        format!("{} not usable", what.split(' ').next().unwrap_or(what)),
    )
    .into()
}

/// The order of the checks in here is the behaviour.
fn decide_ssh(target: &Object, input: &Value, env: &Env) -> Decided {
    let jumped = target.contains_key("jumps");
    let Some(prefix) = jump_prefix(target.get("jumps")) else {
        return not_usable("jumps are", env);
    };
    let Ok(init) = usable_init(target.get("init")) else {
        return not_usable("init is", env);
    };
    let way = Way {
        jumped,
        init: init.is_some(),
    };
    let allow = target.get("allow").unwrap_or(&Value::Null);
    let any = allow == "any";
    if any && (way.jumped || way.init) {
        let what = if way.jumped { "jumps" } else { "init" };
        let reason = format!("a target with {what} needs a list of rules, not \"any\"");
        return refused(reason, "allowlist is \"any\"").into();
    }
    let read = |command: &Value| {
        let command = command.as_str().ok_or_else(allowlist::not_text)?;
        if any {
            check_raw_ssh_command(command)?;
        }
        Ok((command.to_owned(), split_command(command)?))
    };
    let (command, words) = match read(input) {
        Ok(read) => read,
        Err(error) => return reader_refusal(error),
    };
    // The block list comes right after the words exist: a blocked command gets the block text, whatever else is wrong
    // with it. It sees a raw command cut on spaces and tabs, as the words of any other command.
    let blocked = match block::read_block(target.get("block")) {
        Ok(rules) => block::block_refusal(&words, &rules),
        Err(why) => Some(refused(why, "blocked")),
    };
    if let Some(blocked) = blocked {
        return blocked.into();
    }
    if any {
        let ruled = Decision::Allowed {
            rule: "any".into(),
            trace: trace_when_marking(|| Trace::new("any", None, Vec::new())),
        };
        return Decided {
            command: Some(command),
            ..ruled.into()
        };
    }
    let (allow, broken) = rules_of(allow);
    let ruled = allowlist::decide_named(&words, &allow, |words, named, _| command_refusal(words, named, way));
    if let (false, Some(why)) = (ruled.is_allowed(), broken) {
        return refused(why, "allowlist not usable").into();
    }
    let unmatched = matches!(&ruled, Decision::Refused(refused) if refused.unmatched);
    let mut decided: Decided = ruled.into();
    if decided.is_allowed() {
        decided.command = Some(words.join(" "));
    } else if unmatched {
        decided.argv = Some(words);
    } else {
        return decided;
    }
    decided.prefix = Some(prefix).filter(|prefix| !prefix.is_empty());
    decided
}

/// The text that goes on the ssh command line: the first entry of `init` in place of the command when there is init,
/// after the prefix of the jumps when there is one.
fn sent_text(init: Option<&[String]>, command: &str, prefix: Option<&str>) -> String {
    let sent = init.and_then(<[String]>::first).map_or(command, String::as_str);
    prefix.map_or_else(|| sent.into(), |prefix| format!("{prefix} {sent}"))
}

/// The field `init`: the shape first, then "any", then the entries. The target keeps the clean list.
fn check_init(entry: &Object, allow: &Allow) -> Result<Option<Value>, String> {
    let Some(list) = entry.get("init") else {
        return Ok(None);
    };
    check_init_list(list)?;
    if matches!(allow, Allow::Any) {
        return Err("init: a target with init needs a list of rules, not \"any\"".into());
    }
    parse_init(list).map(|init| Some(init.into()))
}

/// Whether a rule of the list may name a word that is not plain. On a target with jumps and without init none may.
fn rules_may_name(target: &Object, rules: &[String]) -> bool {
    let jumped_only = target.contains_key("jumps") && !target.contains_key("init");
    !jumped_only && rules.iter().any(|rule| is_regex_rule(rule) || !rule_is_plain(rule))
}

/// The socket and the host of an open connection.
fn connection<'a>(socket: &'a Object, target: &'a Object) -> Option<(&'a str, &'a str)> {
    Some((socket.get("socket")?.as_str()?, target.get("host")?.as_str()?))
}

/// The allow list of a session target for its notes; an item of an edited session that is no text is listed too.
fn allow_of(target: &Object) -> Allow {
    match target.get("allow") {
        Some(Value::String(any)) if any == "any" => Allow::Any,
        list => Allow::Rules(items(list)),
    }
}

impl Kind for SshKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "ssh_exec",
            "description": "Run one command on an open ssh server. The command is checked against that server's allowlist.",
            "inputSchema": {
                "type": "object",
                "required": ["server", "command"],
                "additionalProperties": false,
                "properties": {
                    "server": { "type": "string", "description": "Target name from list_targets" },
                    "command": { "type": "string", "description": "Command to run on the server" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `ssh_exec { server, command, timeout_seconds? }` - run one command on an ssh server."
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("tail -n 200, head -n 200, grep -m 50 PATTERN, or wc -l first")
    }

    fn sample(&self) -> Vec<Object> {
        let entry = json!({
            "name": "web1",
            "host": "web1.example.com",
            "description": "production web box",
            "allow": ["systemctl status *", "journalctl -u myapp ...", "df -h"],
        });
        entry.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let own = ["init", "description", "allow", "block", "review"];
        let keys: Vec<&str> = ["name"].into_iter().chain(SSH_CONNECTION_KEYS).chain(own).collect();
        check_keys(entry, &keys, place)?;
        let connection = ssh_connection(entry, place)?;
        let allow = check_allow(entry, place, true, false)?;
        let block = check_block(entry, place)?;
        if connection.contains_key("jumps") && matches!(allow, Allow::Any) {
            return Err(InventoryError(format!(
                "{place}: jumps: a target with jumps needs a list of rules, not \"any\""
            )));
        }
        let mut target = Object::new();
        target.insert("kind".into(), "ssh".into());
        if let Some(name) = entry.get("name") {
            target.insert("name".into(), name.clone());
        }
        target.extend(connection);
        if let Some(init) = check_init(entry, &allow).map_err(|why| InventoryError(format!("{place}: {why}")))? {
            target.insert("init".into(), init);
        }
        let description = entry.get("description").filter(|d| !d.is_null());
        target.insert("description".into(), description.cloned().unwrap_or_else(|| "".into()));
        let rules = match &allow {
            Allow::Any => json!("any"),
            Allow::Rules(rules) => json!(rules),
        };
        target.insert("allow".into(), rules);
        target.insert("block".into(), json!(block));
        target.extend(check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }

    /// The variable of the saved password, when the entry has one. With an identity file too, a reconnect, or a start
    /// that cannot ask, may go without it: the key alone is then tried, since a key that works must not fail for want
    /// of a password it does not need. A key file from a source is looked up with them, and never optional.
    fn secrets(&self, target: &Object) -> Secrets {
        let file = target.get("identityFile");
        let password = target.get("passwordEnv").and_then(Value::as_str);
        let key = file.filter(|file| is_secret_ref(file)).and_then(Value::as_str);
        Secrets {
            env: password.into_iter().chain(key).map(str::to_owned).collect(),
            optional_at_reconnect: password
                .filter(|_| file.is_some())
                .into_iter()
                .map(str::to_owned)
                .collect(),
            ..Secrets::default()
        }
    }

    fn password_way(&self, target: &Object) -> Option<Object> {
        target.contains_key("passwordEnv").then(|| target.clone())
    }

    /// The key file and the known hosts files of `options`, which no local target may reach. The entries of another
    /// inventory file come here as they are written.
    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        let files = entries.iter().flat_map(|entry| {
            let key = entry.get("identityFile").and_then(Value::as_str).map(str::to_owned);
            let hosts = entry.get("options").map(known_hosts_files).unwrap_or_default();
            key.into_iter().chain(hosts)
        });
        files.collect()
    }

    fn prepare(&self, targets: &[Object], env: &Env) -> Result<BTreeMap<String, Value>, String> {
        let sockets = targets.iter().map(|target| {
            let name = template(target, "name");
            let socket = paths::socket_path("ssh", &name, env)?;
            Ok((name, socket.into()))
        });
        sockets.collect()
    }

    /// The open starts an ssh that can ask its own question on the terminal (a host key, a passphrase).
    fn ssh_may_ask(&self, _: &Object) -> bool {
        true
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        let host = template(target, "host");
        match truthy(target, "jumps").and_then(Value::as_array).map(Vec::len) {
            None => host,
            Some(1) => format!("{host}, then 1 jump"),
            Some(count) => format!("{host}, then {count} jumps"),
        }
    }

    /// The extras keep the socket and the pid of the connection for `close`. The key and the settings go to the ssh that
    /// logs in only: `record` does not carry them.
    ///
    /// At a reconnect the stop goes to that ssh, so that it ends at once, and it can ask no question; at the begin of
    /// `start` and in `doctor` neither. With a saved password the login goes through the helper, with the stop always.
    /// At a reconnect a target with an identity file whose value was not found opens with the key alone, also at a start
    /// that cannot ask; when that fails, the text says why the password was not given.
    ///
    /// A target with init then sends one echo through init, with the stop always, as that ssh does not run in the
    /// terminal; when it fails the connection is closed again and the target does not open.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let text = |key: &str| target.get(key).and_then(Value::as_str);
            let socket = ctx.prepared.and_then(Value::as_str);
            let socket = socket.ok_or_else(|| "no socket for this target".to_owned())?;
            let host = text("host").ok_or_else(|| "this target has no host".to_owned())?;
            let init = usable_init(target.get("init"))?;
            let prefix = jump_prefix(target.get("jumps")).ok_or_else(|| "jumps not usable".to_owned())?;
            // A key file from a source is written to its private file for the ssh that logs in; start removes it with
            // the target.
            let placed = match target.get("identityFile").filter(|file| is_secret_ref(file)) {
                Some(reference) => {
                    let file = PlaceFile {
                        target: text("name").unwrap_or_default(),
                        key: "identityFile",
                        value: reference.as_str().unwrap_or_default(),
                        secrets: ctx.secrets,
                        stop: None,
                    };
                    Some(ctx.files.place(file).await?)
                }
                None => None,
            };
            let password = text("passwordEnv");
            let missing = password.and_then(|name| ctx.missing_secrets?.get(name));
            let login = password.zip(ctx.askpass).filter(|_| missing.is_none());
            let login = login.map(|(name, askpass)| PasswordLogin {
                askpass,
                way: target,
                value: ctx.secrets.get(name).map_or("", String::as_str),
                reconnect: ctx.reconnect,
            });
            let batch = login.is_none() && (ctx.reconnect || missing.is_some());
            let options = items(target.get("options"));
            let files = ctx.files.clone();
            let open = MasterOpen {
                socket,
                host,
                extra: &[],
                identity_file: placed.as_deref().or(text("identityFile")),
                options: &options,
                stop: (batch || login.is_some()).then(|| ctx.stop.clone()),
                batch,
                login,
                hide: Arc::new(move |text: &str| files.hide(text)),
            };
            let master = ctx
                .ssh
                .open_master(open, ctx.env)
                .await
                .map_err(|failed| match missing {
                    Some(missing) => OpenFailed::from(key_alone_text(&failed.error, missing)),
                    None => failed,
                })?;
            if let Some(init) = init {
                let check = InitCheck {
                    socket,
                    host,
                    prefix: &prefix,
                    init: &init,
                    stop: Some(ctx.stop.clone()),
                    limit: INIT_CHECK_LIMIT,
                };
                let given_up = {
                    let (ssh, env, pid) = (ctx.ssh.clone(), ctx.env.clone(), master.pid);
                    let (socket, host) = (socket.to_owned(), host.to_owned());
                    GivenUp::then(async move { ssh.close_master(&socket, &host, pid, &env).await })
                };
                let checked = check_init_runs(check, ctx.env).await;
                given_up.never();
                if let Err(why) = checked {
                    ctx.ssh.close_master(socket, host, master.pid, ctx.env).await;
                    return Err(why.into());
                }
            }
            let mut extras = Object::new();
            extras.insert("socket".into(), socket.into());
            extras.insert("pid".into(), json!(master.pid));
            let unused = !master.unused_secrets.is_empty();
            Ok(Opened {
                target: target.clone(),
                extras,
                warn: password.filter(|_| unused).map(not_needed),
                unused_secrets: master.unused_secrets,
                ..Opened::default()
            })
        })
    }

    /// Closes every socket that a killed run left in the socket folder, the tunnels of clusters included.
    fn reap_stale<'a>(&'a self, socket_dir: &'a str, env: &'a Env) -> Boxed<'a, Vec<String>> {
        Box::pin(async move {
            close_stale_sockets(socket_dir, env).await;
            Vec::new()
        })
    }

    /// The connection that `open` made is still alive. Nothing runs on the server here; the check of init runs in
    /// `open`.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            let ok = match connection(&ctx.opened.extras, &ctx.opened.target) {
                Some((socket, host)) => check_master(socket, host, ctx.env).await,
                None => false,
            };
            Checkup {
                ok,
                detail: if ok { "connected" } else { "the connection is gone" }.into(),
                way_out: None,
            }
        })
    }

    fn state<'a>(&'a self, target: &'a Object, env: &'a Env) -> Boxed<'a, String> {
        Box::pin(async move {
            let up = match connection(target, target) {
                Some((socket, host)) => check_master(socket, host, env).await,
                None => false,
            };
            if up { "up" } else { "down" }.into()
        })
    }

    fn close<'a>(&'a self, opened: &'a Opened, env: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            if let Some((socket, host)) = connection(&opened.extras, &opened.target) {
                let pid = opened.extras.get("pid").and_then(pid_of);
                close_master(socket, host, pid, env, CloseTimes::default()).await;
            }
        })
    }

    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "sshCloseMs",
            limit: Duration::from_millis(15_000),
        })
    }

    /// The key and the settings of the login are not in the record.
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "ssh".into());
        let fields = [
            ("name", target.get("name")),
            ("description", target.get("description")),
            ("allow", target.get("allow")),
            ("block", some_block(target)),
            ("host", target.get("host")),
            ("jumps", truthy(target, "jumps")),
            ("init", truthy(target, "init")),
            ("socket", opened.extras.get("socket")),
            ("state", Some(&json!("up"))),
            ("review", ctx.reviewed.then_some(&json!(true))),
        ];
        for (key, value) in fields {
            if let Some(value) = value {
                record.insert(key.into(), value.clone());
            }
        }
        record
    }

    fn session_files(&self, opened: &[&Opened], _: &Env) -> Vec<SessionFile> {
        let hosts: Vec<_> = opened
            .iter()
            .map(|o| (template(&o.target, "name"), template(&o.extras, "socket")))
            .collect();
        vec![SessionFile {
            name: "ssh_config".into(),
            text: ssh_config_text(hosts.iter().map(|(name, socket)| (name.as_str(), socket.as_str()))),
        }]
    }

    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "connection lost".into()
    }

    fn back_message(&self) -> &'static str {
        "connection is back"
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        decide_ssh(target, input, env)
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<spans::Places> {
        input.as_str().map(spans::command_places)
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let block = block::read_block(target.get("block")).unwrap_or_default();
        let jumped_only = target.contains_key("jumps") && !target.contains_key("init");
        Some(rule_warnings(&allow_of(target), &block, jumped_only))
    }

    /// The words reach a login shell on the server. Only a command that no rule matched comes here, and its words are
    /// all plain, so only an assignment and the words that zsh may rewrite remain.
    fn words_not_for_review(&self, argv: &[String]) -> Option<String> {
        let why = if argv.iter().any(|word| word.starts_with('=')) {
            "a word starts with \"=\", which the server's shell may expand"
        } else if argv.iter().any(|word| zsh_equals_word(word)) {
            "a word contains \"==\" or \":=\", which the server's shell may rewrite"
        } else if argv.first().is_some_and(|word| word.contains('=')) {
            "the first word sets an environment variable on the server"
        } else {
            return None;
        };
        Some(why.into())
    }

    /// With `init` the first entry goes on the command line and the agent's command on standard input. A target whose
    /// `init` is not usable was refused by `decide`.
    fn command(&self, target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> {
        let init = usable_init(target.get("init"))?;
        let name = target
            .get("name")
            .and_then(Value::as_str)
            .ok_or("a target without a name")?;
        let command = decided.command.as_deref().ok_or("no command to run")?;
        let sent = sent_text(init.as_deref(), command, decided.prefix.as_deref());
        Ok(Spawn {
            program: paths::ssh_bin(ctx.env),
            args: exec_args(&js::path::join(&[ctx.dir, "ssh_config"]), name, &sent),
            env: exec::minimal_env(ctx.env, &Env::new(), true),
            cwd: None,
            input: init.map(|init| init_input(&init, command).into_bytes()),
        })
    }

    fn check_extra(&self, target: &Object, decided: &Decided) -> Vec<String> {
        let name = template(target, "name");
        let command = decided.command.as_deref().unwrap_or_default();
        let prefix = decided.prefix.as_deref();
        match usable_init(target.get("init")) {
            Ok(Some(init)) => vec![
                format!("sent to {name}: {}", sent_text(Some(&init), command, prefix)),
                format!(
                    "on its standard input: {}",
                    init_input(&init, command).trim_end_matches('\n')
                ),
            ],
            _ if prefix.is_some() => vec![format!("sent to {name}: {}", sent_text(None, command, prefix))],
            _ => Vec::new(),
        }
    }

    fn agent_section(&self, target: &Object) -> String {
        let name = template(target, "name");
        let description = truthy(target, "description")
            .map(|text| format!(" - {}", js::to_text(text)))
            .unwrap_or_default();
        let allow = allow_of(target);
        let mut lines = vec![
            format!("### ssh server `{name}`{description}"),
            String::new(),
            format!("- Tool: `ssh_exec` with `server: \"{name}\"`"),
            format!("- Allowed commands: {}", describe_allow(&allow)),
        ];
        let blocked = items(target.get("block"));
        if !blocked.is_empty() {
            lines.push(format!(
                "- Blocked commands: {} (refused whatever is allowed, and never sent to a reviewer)",
                block::describe_block(&blocked)
            ));
        }
        if let Allow::Rules(rules) = &allow {
            let words = if rules_may_name(target, rules) {
                NAMED_WORDS_LINE
            } else {
                "- A command is plain words only: letters, digits and `_ @ % + = : , . / -`. No quotes, pipes, redirects, variables or other shell syntax."
            };
            lines.push(words.into());
            lines.push("- `*` in a rule matches exactly one argument that does not start with `-`; `...` matches any remaining arguments.".into());
        }
        if target.contains_key("jumps") {
            lines.push("- This server is reached through a further ssh step that the user set up; your command runs on the final server.".into());
        }
        if target.contains_key("init") {
            lines.push("- Your command runs in a shell that the user set up for this server: it may run as another user or start in another folder.".into());
        }
        if target.get("review") == Some(&Value::Bool(true)) {
            lines.push(shared::REVIEWED.into());
        }
        lines.join("\n")
    }
}
