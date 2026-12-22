//! Stand-ins for the traits, for the tests of one part alone: here, the names and tools of the 14 kinds of
//! src/kinds/index.js, with the log text of those whose call is an object.

use crate::Object;
use crate::js;
use crate::traits::{Kind, Kinds, Names, Tool};
use serde_json::Value;

type Detail = fn(&Object) -> String;

struct StandIn {
    names: &'static Names,
    tool: &'static Tool,
    detail: Option<Detail>,
}

impl Kind for StandIn {
    fn names(&self) -> &'static Names {
        self.names
    }

    fn tool(&self) -> &'static Tool {
        self.tool
    }

    fn detail_text(&self, recorded: &Object) -> Option<String> {
        self.detail.map(|detail| detail(recorded))
    }
}

macro_rules! kind {
    ($key:literal, $label:literal, $tool:literal, $detail_key:literal, $is_array:literal, $detail:expr) => {
        Box::new(StandIn {
            names: &Names {
                key: $key,
                flag: None,
                label: $label,
                word: $key,
                noun: $key,
                count_noun: $key,
            },
            tool: &Tool {
                name: $tool,
                name_key: "target",
                detail_key: $detail_key,
                detail_is_array: $is_array,
            },
            detail: $detail,
        })
    };
}

fn text<'a>(recorded: &'a Object, key: &str) -> Option<&'a str> {
    recorded.get(key).and_then(Value::as_str)
}

fn request(recorded: &Object) -> String {
    let (Some(method), Some(path)) = (text(recorded, "method"), text(recorded, "path")) else {
        return "(invalid)".into();
    };
    let query = text(recorded, "query")
        .filter(|q| !q.is_empty())
        .map_or_else(String::new, |q| format!("?{q}"));
    let body = if recorded.get("body") == Some(&Value::Bool(true)) {
        " +body"
    } else {
        ""
    };
    format!("{method} {path}{query}{body}")
}

fn command(recorded: &Object) -> String {
    let Some(command) = text(recorded, "command") else {
        return "(invalid)".into();
    };
    text(recorded, "collection").map_or_else(|| command.into(), |collection| format!("{command} {collection}"))
}

// The arguments as they are written; the mcp part sorts and cuts them.
fn tool_call(recorded: &Object) -> String {
    let Some(tool) = text(recorded, "tool") else {
        return "(invalid)".into();
    };
    let arguments = recorded
        .get("arguments")
        .filter(|a| a.as_object().is_some_and(|a| !a.is_empty()));
    arguments.map_or_else(
        || tool.into(),
        |arguments| format!("{tool} {}", js::stringify(arguments)),
    )
}

/// The kinds in the order of src/kinds/index.js.
pub fn kinds() -> Kinds {
    Kinds(vec![
        kind!("ssh", "ssh", "ssh_exec", "command", false, None),
        kind!("kubernetes", "kube", "kubectl", "args", true, None),
        kind!("local", "loc", "local_exec", "command", false, None),
        kind!(
            "http",
            "http",
            "http_request",
            "request",
            false,
            Some(request as Detail)
        ),
        kind!("command", "cmd", "command_exec", "command", false, None),
        kind!(
            "elasticsearch",
            "es",
            "elasticsearch_request",
            "request",
            false,
            Some(request as Detail)
        ),
        kind!(
            "rabbitmq",
            "mq",
            "rabbitmq_request",
            "request",
            false,
            Some(request as Detail)
        ),
        kind!("redis", "rds", "redis_command", "command", false, None),
        kind!("postgres", "pg", "postgres_query", "query", false, None),
        kind!("mysql", "my", "mysql_query", "query", false, None),
        kind!("sqlite", "sqlt", "sqlite_query", "query", false, None),
        kind!(
            "mongodb",
            "mgo",
            "mongodb_command",
            "request",
            false,
            Some(command as Detail)
        ),
        kind!("kafka", "kfk", "kafka_exec", "command", false, None),
        kind!("mcp", "mcp", "mcp_call", "request", false, Some(tool_call as Detail)),
    ])
}
