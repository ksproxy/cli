//! src/kinds/rabbitmq/index.js: the rabbitmq kind, the management HTTP API alone.

use crate::http::OVERRIDE_NAMES_NOTE;
use crate::service::{Endings, FixedItem, Service, Spec, first_refusal, plain_segment};
use ksp_base::http::matching::{Checked, METHOD_OVERRIDES};
use ksp_base::http::request::Request;
use ksp_base::http::rule::Split;
use ksp_base::traits::{Detail, Names, Tool};
use serde_json::{Value, json};

const ADMIN_AREAS: [&str; 12] = [
    "users",
    "permissions",
    "topic-permissions",
    "user-limits",
    "vhost-limits",
    "parameters",
    "global-parameters",
    "policies",
    "operator-policies",
    "vhosts",
    "auth",
    "reset",
];
const READ_METHODS: [&str; 2] = ["GET", "HEAD"];

/// Every fixed refusal of a rabbitmq request, in the order they are checked, each with the words it tests. Segments are
/// compared decoded and in lower case. A path whose first segment is not api is refused unless a rule names that segment,
/// and the root, which has no segment to name, always.
pub fn fixed_refusals(request: &Request) -> Vec<FixedItem> {
    let method = request.method.as_str();
    let plain: Vec<String> = request.segments.iter().map(|s| plain_segment(s)).collect();
    let not_api = "a path that does not start with /api";
    let Some(first) = plain.first() else {
        let mut closed = FixedItem::new(not_api, "not an api path", &[]);
        closed.closed = true;
        return vec![closed];
    };
    if first != "api" {
        return vec![FixedItem::new(not_api, "not an api path", &[1])];
    }
    let area = plain.get(1).map_or("", String::as_str);
    let last = plain.last().map_or("", String::as_str);
    let last_at = plain.len();
    let mut found = Vec::new();
    if area == "definitions" && method != "GET" {
        let what = format!("{method} on /api/definitions");
        found.push(FixedItem::new(what, "definitions write refused", &[0, 1, 2]));
    }
    if ADMIN_AREAS.contains(&area) && !READ_METHODS.contains(&method) {
        let what = format!("{method} on /api/{area}");
        found.push(FixedItem::new(what, "admin write refused", &[0, 1, 2]));
    }
    if area == "queues" && last == "get" {
        let words = [1, 2, last_at];
        found.push(FixedItem::new(
            "taking messages off a queue",
            "queue get refused",
            &words,
        ));
    }
    if area == "queues" && last == "contents" && method == "DELETE" {
        let words = [0, 1, 2, last_at];
        found.push(FixedItem::new("purging a queue", "queue purge refused", &words));
    }
    if area == "exchanges" && last == "publish" {
        let words = [1, 2, last_at];
        found.push(FixedItem::new("publishing a message", "publish refused", &words));
    }
    found
}

fn fixed_refusal(request: &Request, named: &[bool], endings: Option<&Split>) -> Option<Checked> {
    first_refusal(&fixed_refusals(request), "rabbitmq", named, endings)
}

fn sample() -> Value {
    json!({
        "name": "mq-prod",
        "url": "https://mq.internal.example.com:15671",
        "userEnv": "MQ_USER",
        "passwordEnv": "MQ_PASSWORD",
        "description": "management API, read only",
        "allow": ["GET /api/overview", "GET /api/queues/...", "GET /api/exchanges/...", "GET /api/nodes"],
    })
}

/// A user name in the answer is a good answer; the line says that it is there, never the name.
fn describe(body: &Value) -> Option<String> {
    let name = body.get("name")?.as_str()?;
    (!name.is_empty()).then(|| "the user is known".to_owned())
}

fn refused_note() -> String {
    "Only the management HTTP API is spoken. Refused: a path that does not start with `/api`, any method but GET or HEAD on users, permissions, topic-permissions, user-limits, vhost-limits, parameters, global-parameters, policies, operator-policies, vhosts, auth and reset, any method but GET on definitions, taking messages off a queue (a path under queues that ends in get), purging a queue (DELETE on a path under queues that ends in contents) and publishing (a path under exchanges that ends in publish).".to_owned()
}

/// The rabbitmq kind.
pub static RABBITMQ: Service = Service(&SPEC);

static SPEC: Spec = Spec {
    names: Names {
        key: "rabbitmq",
        flag: Some("mq"),
        label: "mq",
        word: "rabbitmq",
        noun: "rabbitmq target",
        count_noun: "rabbitmq target(s)",
    },
    tool: Tool {
        name: "rabbitmq_request",
        name_key: "target",
        detail_key: "request",
        detail: Detail::Object,
    },
    api_key: false,
    sample,
    example: "GET /api/queues",
    description: "Send one request to the management HTTP API of a RabbitMQ target the user opened. The user fixed the host and the credential; give the method and the path, and optionally a query and a JSON body. Each request is checked against the target's allowlist and logged.",
    bullet: "- `rabbitmq_request { target, method, path, query?, body?, timeout_seconds? }` - send one request to the management API of a RabbitMQ target.",
    title: "RabbitMQ target",
    refused_note,
    endings: Endings {
        key: |_| false,
        keys_text: "a rabbitmq target refuses no key of the body, so a rule takes no +key:",
        query_names: &METHOD_OVERRIDES,
        form_text: " and +query:NAME to name a query name",
    },
    endings_note: OVERRIDE_NAMES_NOTE,
    vhost_note: Some(
        "The default virtual host `/` is written as the one path segment `%2F`, for example `GET /api/queues/%2F/orders`; a rule names it as `%2F` too, and `*` and `...` match it. No other encoded slash is accepted.",
    ),
    fixed: fixed_refusal,
    doctor_path: "/api/whoami",
    doctor_describe: describe,
};
