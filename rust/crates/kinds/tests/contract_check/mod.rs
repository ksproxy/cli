//! `checkKind` of test/kind-contract.js, on the facts of a kind, so that a test can give it facts with a mistake.

use std::collections::{BTreeMap, BTreeSet};

use ksp_base::Object;
use ksp_base::checks::check_common;
use ksp_base::traits::{Detail, Kind, TunnelWay, ValidateCtx};
use serde_json::{Value, json};

/// What the check looks at. `hooks`: the functions of the trait that the kind writes itself, in the names of the
/// JavaScript; where a default body stands, the JavaScript leaves the hook out.
#[derive(Clone)]
pub struct Facts {
    pub key: &'static str,
    pub flag: Option<&'static str>,
    pub label: &'static str,
    pub word: &'static str,
    pub noun: &'static str,
    pub count_noun: &'static str,
    pub tool_name: &'static str,
    pub name_key: &'static str,
    pub detail_key: &'static str,
    pub detail: Detail,
    pub definition: Value,
    pub tool_bullet: &'static str,
    pub back_message: &'static str,
    pub cut_hint: Option<&'static str>,
    pub close: Option<(&'static str, u128)>,
    /// `audited_detail` gives something.
    pub audits: bool,
    /// `detail_text` gives something.
    pub tells: bool,
    pub brokered: bool,
    pub tunnel: TunnelWay,
    pub hooks: BTreeSet<&'static str>,
    pub sample_has_tunnel: bool,
}

/// Where each kind implements the trait: the file under rust/crates and the name after `Kind for `.
const SOURCES: [(&str, &str, &str); 15] = [
    ("ssh", "ssh/src/kind.rs", "SshKind"),
    ("kubernetes", "kube/src/kind.rs", "KubeKind"),
    ("local", "local/src/kind.rs", "LocalKind"),
    ("mcp", "mcpkind/src/kind.rs", "McpKind"),
    ("http", "http/src/http.rs", "Http"),
    ("command", "data/src/command.rs", "CommandKind"),
    ("elasticsearch", "http/src/service.rs", "Service"),
    ("rabbitmq", "http/src/service.rs", "Service"),
    ("redis", "data/src/redis/index.rs", "RedisKind"),
    ("postgres", "sql/src/engines/sql_service/kind.rs", "SqlService<K>"),
    ("mysql", "sql/src/engines/sql_service/kind.rs", "SqlService<K>"),
    ("sqlite", "sql/src/sqlite.rs", "Sqlite"),
    ("mongodb", "data/src/mongodb/index.rs", "MongodbKind"),
    ("kafka", "data/src/kafka/index.rs", "KafkaKind"),
    ("echo", "base/src/stand_ins.rs", "EchoKind"),
];

/// Functions of the trait that stand for a field of the JavaScript that is no function.
const FIELDS: [&str; 14] = [
    "names",
    "tool",
    "definition",
    "listed",
    "toolBullet",
    "backMessage",
    "cutHint",
    "sample",
    "brokered",
    "tunnelWay",
    "closeLimit",
    "hasWordPlaces",
    "auditedDetail",
    "detailText",
];

/// `opening_message` as the JavaScript writes it.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        match c {
            '_' => up = true,
            c if up => {
                out.push(c.to_ascii_uppercase());
                up = false;
            }
            c => out.push(c),
        }
    }
    out
}

/// The functions that the `impl` of a kind writes, read from its source, which `cargo fmt` keeps in one form: a
/// default body of the trait cannot be told from a written one in any other way. None for a stand-in.
pub fn hooks(key: &str) -> Option<BTreeSet<&'static str>> {
    let (_, file, name) = SOURCES.iter().find(|source| source.0 == key)?;
    let path = format!("{}/../{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).expect("the source of the kind");
    let mut lines = text.lines();
    let found = lines.any(|line| line.starts_with("impl") && line.contains(&format!("Kind for {name} ")));
    assert!(found, "{path}: no impl of Kind for {name}");
    let written: BTreeSet<&'static str> = lines
        .take_while(|line| *line != "}")
        .filter_map(|line| line.strip_prefix("    fn "))
        .map(|line| camel(line.split(['(', '<']).next().unwrap_or_default()))
        .filter(|name| !FIELDS.contains(&name.as_str()))
        .map(|name| &*name.leak())
        .collect();
    assert!(
        written.contains("decide") && written.contains("validate"),
        "{path}: {written:?}"
    );
    Some(written)
}

pub fn facts(kind: &dyn Kind) -> Facts {
    let names = kind.names();
    let tool = kind.tool();
    let call = json!({ "target": "x", "method": "GET", "path": "/", "tool": "x", "request": "x" });
    let recorded = call.as_object().expect("an object");
    let sample = kind.sample();
    Facts {
        key: names.key,
        flag: names.flag,
        label: names.label,
        word: names.word,
        noun: names.noun,
        count_noun: names.count_noun,
        tool_name: tool.name,
        name_key: tool.name_key,
        detail_key: tool.detail_key,
        detail: tool.detail,
        definition: kind.definition(),
        tool_bullet: kind.tool_bullet(),
        back_message: kind.back_message(),
        cut_hint: kind.cut_hint(),
        close: kind.close_limit().map(|c| (c.name, c.limit.as_millis())),
        audits: kind.audited_detail(&call).is_some(),
        tells: kind.detail_text(recorded).is_some(),
        brokered: kind.brokered(),
        tunnel: kind.tunnel_way(),
        hooks: hooks(names.key).unwrap_or_default(),
        sample_has_tunnel: sample.iter().any(|entry| entry.contains_key("tunnel")),
    }
}

const RESERVED_FLAGS: [&str; 4] = ["all", "verbose", "help", "version"];
const MAX_LABEL: usize = 4;
const BROKERED_ONLY: [&str; 12] = [
    "perform",
    "probe",
    "hiddenForms",
    "hiddenNow",
    "refusedReason",
    "shownSecrets",
    "userForms",
    "valueProblem",
    "tunnelTo",
    "tunnelProblem",
    "tunnelListener",
    "tunnelChecksCertificate",
];
const UNBROKERED_ONLY: [&str; 2] = ["command", "state"];

/// `^[a-z][a-z0-9-]*$`.
fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn check(kind: &Facts, list: &[Facts]) -> Result<(), String> {
    let at = |what: String| Err(format!("{}: {what}", kind.key));
    macro_rules! hold {
        ($ok:expr, $($what:tt)*) => {
            if !$ok {
                return at(format!($($what)*));
            }
        };
    }
    type Field = fn(&Facts) -> Option<&'static str>;
    let fields: [(&str, Field); 6] = [
        ("key", |f| Some(f.key)),
        ("flag", |f| f.flag),
        ("label", |f| Some(f.label)),
        ("word", |f| Some(f.word)),
        ("noun", |f| Some(f.noun)),
        ("countNoun", |f| Some(f.count_noun)),
    ];
    for (name, field) in fields {
        let Some(value) = field(kind) else { continue };
        hold!(!value.is_empty(), "{name} is empty");
        hold!(
            list.iter().filter(|f| field(f) == Some(value)).count() == 1,
            "{name} must be unique"
        );
    }
    hold!(is_name(kind.key), "key");
    hold!(kind.flag.is_none_or(is_name), "flag is no name");
    hold!(is_name(kind.label), "label");
    hold!(kind.label.len() <= MAX_LABEL, "label is at most {MAX_LABEL} characters");
    hold!(
        kind.flag.is_none_or(|f| !RESERVED_FLAGS.contains(&f)),
        "flag is an option of its own"
    );
    let cli = |f: &Facts| f.flag.unwrap_or(f.key);
    hold!(
        list.iter().filter(|f| cli(f) == cli(kind)).count() == 1,
        "{} names another kind on the command line",
        cli(kind)
    );
    let identifiers = |f: &Facts| [f.key, f.label, f.tool_name];
    for other in list.iter().filter(|f| f.key != kind.key) {
        for value in identifiers(kind) {
            hold!(
                !identifiers(other).contains(&value),
                "{value} is also a key, a label or a tool name of {}",
                other.key
            );
        }
    }

    let has = |name: &str| kind.hooks.contains(name);
    if kind.brokered {
        hold!(has("perform"), "perform");
        for name in UNBROKERED_ONLY {
            hold!(!has(name), "a brokered kind has no {name}");
        }
        match kind.tunnel {
            TunnelWay::Listener | TunnelWay::Streams => hold!(has("tunnelTo"), "tunnelTo"),
            TunnelWay::Runs => hold!(!has("tunnelTo"), "tunnelRuns and tunnelTo exclude each other"),
            TunnelWay::None => hold!(!has("tunnelTo"), "tunnel ways are only for a kind with tunnelTo"),
        }
        hold!(
            !has("tunnelChecksCertificate") || has("tunnelTo"),
            "tunnelChecksCertificate is only for a kind with tunnelTo"
        );
        hold!(
            !has("tunnelProblem") || kind.tunnel != TunnelWay::None,
            "tunnelProblem is only for a kind with tunnelTo or tunnelRuns"
        );
        hold!(!kind.sample_has_tunnel, "a sample has no tunnel");
    } else {
        // `command` has a default that only refuses; `state` has a default that answers, so a kind may leave it.
        hold!(has("command"), "command");
        for name in BROKERED_ONLY {
            hold!(!has(name), "{name} is only for a brokered kind");
        }
        hold!(
            kind.tunnel == TunnelWay::None,
            "a tunnel way is only for a brokered kind"
        );
    }
    hold!(!kind.back_message.is_empty(), "backMessage");
    hold!(kind.tool_bullet.contains(kind.tool_name), "toolBullet names the tool");
    hold!(
        kind.cut_hint.is_none_or(|h| !h.is_empty() && !h.contains('\n')),
        "cutHint is one line of text"
    );
    hold!(has("close") == kind.close.is_some(), "close and closeLimit go together");
    hold!(!has("onCloseTimeout") || has("close"), "onCloseTimeout needs close");
    if let Some((name, ms)) = kind.close {
        hold!(!name.is_empty(), "closeLimit");
        hold!(ms > 0, "closeMs");
    }

    hold!(kind.definition["name"] == kind.tool_name, "definition name");
    let argument = |name: &str| !kind.definition["inputSchema"]["properties"][name].is_null();
    hold!(argument(kind.name_key), "definition has the name argument");
    if matches!(kind.detail, Detail::Object) {
        hold!(
            !argument(kind.detail_key),
            "detailKey of an object call is not an argument"
        );
        hold!(kind.audits && kind.tells, "auditedDetail and detailText");
    } else {
        hold!(argument(kind.detail_key), "definition has the detail argument");
        hold!(
            !kind.audits && !kind.tells,
            "auditedDetail and detailText are only for an object call"
        );
    }
    Ok(())
}

/// The entries go through `check_common` and `validate`, as the core does, and give targets of this kind.
pub fn check_validate(kind: &dyn Kind, entries: &[Value]) -> Vec<Object> {
    let key = kind.names().key;
    assert!(
        !entries.is_empty(),
        "{key}: entries to validate: the sample, or the entries the test gives"
    );
    let mut seen = BTreeMap::new();
    let (reviewers, mut ports) = (Object::new(), BTreeSet::new());
    let mut targets = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let place = check_common(key, entry, i, &mut seen).unwrap_or_else(|e| panic!("{}", e.0));
        let entry = entry.as_object().expect("an object");
        let mut ctx = ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut ports,
        };
        let target = kind
            .validate(entry, &place, &mut ctx)
            .unwrap_or_else(|e| panic!("{}", e.0));
        assert_eq!(
            target.get("kind").and_then(Value::as_str),
            Some(key),
            "{key}: validate sets kind"
        );
        let shown = kind.shown_secrets(&target);
        let env = kind.secrets(&target).env;
        assert!(
            shown.iter().all(|name| env.contains(name)),
            "{key}: shownSecrets names variables of secrets"
        );
        targets.push(target);
    }
    targets
}
