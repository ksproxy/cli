//! src/kinds/elasticsearch/index.js: the elasticsearch kind, which also speaks OpenSearch.

use crate::service::{Endings, FixedItem, Service, Spec, code, first_refusal, plain_segment};
use ksp_base::http::matching::Checked;
use ksp_base::http::request::Request;
use ksp_base::http::rule::Split;
use ksp_base::traits::{Detail, Names, Tool};
use ksp_base::{js, text};
use serde_json::{Value, json};

#[rustfmt::skip]
const BANNED: [&str; 38] = [
    "_bulk", "_delete_by_query", "_update_by_query", "_reindex", "_scripts", "_snapshot", "_security", "_ingest", "_ilm",
    "_slm", "_license", "_xpack",
    // Elasticsearch 7: the older prefix of _transform.
    "_data_frame",
    // The ranking evaluation runs search templates held as Mustache text, which the scan of the body cannot read.
    "_rank_eval",
    // OpenSearch: its older prefix _opendistro whole, as _xpack, and the plugins that change the cluster, run code, send
    // data out or start jobs.
    "_opendistro", "_ism", "_sm", "_ml", "_sql", "_ppl", "_async_query", "_datasources", "_directquery", "_alerting",
    "_notifications", "_replication", "_rollup", "_transform", "_security_analytics", "_anomaly_detection",
    "_flow_framework", "_knn", "_reports", "_performanceanalyzer", "_ltr", "_search_relevance", "_remotestore", "_wlm",
];
/// A segment with a later segment, refused with any method: (segment, later segment, what, short).
#[rustfmt::skip]
const PAIRS: [(&str, &str, &str, &str); 6] = [
    ("_nodes", "shutdown", "shutting a node down", "node shutdown refused"),
    ("_nodes", "reload_secure_settings", "reloading secure settings", "secure settings reload refused"),
    ("_search", "pipeline", "search pipelines", "search pipeline refused"),
    ("_search", "template", "a search template, which holds the search as text that is not checked,", "search template refused"),
    ("_msearch", "template", "a multi search template, which holds the searches as text that is not checked,", "search template refused"),
    ("_plugins", "geospatial", "IP2Geo data sources", "ip2geo refused"),
];
/// The same with any method but GET, which then also tests the method.
#[rustfmt::skip]
const WRITE_PAIRS: [(&str, &str, &str, &str); 5] = [
    ("_cluster", "settings", "changing cluster settings", "cluster settings change refused"),
    ("_cluster", "reroute", "rerouting shards", "cluster reroute refused"),
    ("_cluster", "decommission", "decommissioning a zone", "cluster decommission refused"),
    ("_cluster", "routing", "changing the weights of shard routing", "cluster routing change refused"),
    ("_query", "settings", "changing the settings of the query plugin", "query settings change refused"),
];
/// The read-only ends, where a search reads with GET, HEAD and POST.
const SEARCH_ENDS: [&str; 3] = ["_search", "_count", "_msearch"];
/// Segments where only GET and HEAD read, wherever they stand in the path.
const READ_ONLY_SEGMENTS: [&str; 3] = ["_mapping", "_mappings", "_settings"];
/// A body key is refused when its lower-cased name holds "script", or is one of these.
const BODY_KEYS: [&str; 5] = [
    "runtime_mappings",
    "runtime",
    "remove_index",
    "search_pipeline",
    "wrapper",
];
/// Query names that Elasticsearch reads as the request body and its type, which would skip the body scan and +body.
const BODY_PARAMS: [&str; 2] = ["source", "source_content_type"];
/// `BODY_PARAMS`, then the method override names.
const QUERY_NAMES: [&str; 6] = [
    "source",
    "source_content_type",
    "_method",
    "x-http-method-override",
    "x-method-override",
    "x-http-method",
];
const MAX_BODY_DEPTH: usize = 32;

fn is_refused_key(name: &str) -> bool {
    let lower = js::lower(name);
    lower.contains("script") || BODY_KEYS.contains(&lower.as_str())
}

/// The refused keys found at any depth of a parsed body, in the order of the scan, and whether it nests more than
/// `MAX_BODY_DEPTH` levels; the scan stops there.
fn scan_body(root: Value) -> (Vec<String>, bool) {
    let mut keys = Vec::new();
    let mut pending = vec![(root, 1)];
    while let Some((value, depth)) = pending.pop() {
        if !value.is_object() && !value.is_array() {
            continue;
        }
        if depth > MAX_BODY_DEPTH {
            return (keys, true);
        }
        match value {
            Value::Array(items) => pending.extend(items.into_iter().map(|item| (item, depth + 1))),
            Value::Object(object) => {
                for (name, item) in js::object_order(object) {
                    if is_refused_key(&name) {
                        keys.push(name);
                    }
                    pending.push((item, depth + 1));
                }
            }
            _ => {}
        }
    }
    (keys, false)
}

/// The refusals of the segments, in the order of the path.
fn segment_refusals(method: &str, plain: &[String]) -> Vec<FixedItem> {
    let mut found = Vec::new();
    for (i, word) in plain.iter().enumerate() {
        if BANNED.contains(&word.as_str()) {
            found.push(FixedItem::new(word.clone(), format!("{word} refused"), &[i + 1]));
        }
        let later = |action: &str| -> Vec<usize> {
            let after = plain.iter().enumerate().skip(i + 1);
            after.filter(|(_, w)| *w == action).map(|(j, _)| j + 1).collect()
        };
        for (first, action, what, short) in PAIRS {
            if word == first {
                found.extend(
                    later(action)
                        .into_iter()
                        .map(|j| FixedItem::new(what, short, &[i + 1, j])),
                );
            }
        }
        for (first, action, what, short) in WRITE_PAIRS {
            if word == first && method != "GET" {
                found.extend(
                    later(action)
                        .into_iter()
                        .map(|j| FixedItem::new(what, short, &[0, i + 1, j])),
                );
            }
        }
    }
    found
}

/// Every fixed refusal of an elasticsearch request, in the order they are checked, each with the words it tests.
pub fn fixed_refusals(request: &Request) -> Vec<FixedItem> {
    let method = request.method.as_str();
    let plain: Vec<String> = request.segments.iter().map(|s| plain_segment(s)).collect();
    let mut found = segment_refusals(method, &plain);
    for (name, _) in &request.query {
        let lower = js::lower(name);
        if BODY_PARAMS.contains(&lower.as_str()) {
            let what = format!("the query name \"{lower}\"");
            let mut item = FixedItem::new(what, "body in query refused", &[]);
            item.query = Some(name.clone());
            found.push(item);
        }
    }
    let at_segments = |test: &dyn Fn(&str) -> bool| {
        let words = plain.iter().enumerate().filter(|(_, w)| test(w));
        words.map(|(i, w)| (w.clone(), i + 1)).collect::<Vec<_>>()
    };
    if method == "DELETE" {
        if plain.first().is_some_and(|w| w == "_all") {
            found.push(FixedItem::new("DELETE on _all", "delete of _all refused", &[0, 1]));
        }
        // The root has no segment to name, so no rule passes its DELETE.
        if plain.is_empty() {
            let mut closed = FixedItem::new("DELETE on an index", "index delete refused", &[]);
            closed.closed = true;
            found.push(closed);
        }
        if plain.len() == 1 {
            found.push(FixedItem::new("DELETE on an index", "index delete refused", &[0, 1]));
        }
        for (_, at) in at_segments(&|w| w == "_data_stream") {
            found.push(FixedItem::new(
                "DELETE on _data_stream",
                "data stream delete refused",
                &[0, at],
            ));
        }
    }
    if method != "GET" && method != "HEAD" {
        for (word, at) in at_segments(&|w| READ_ONLY_SEGMENTS.contains(&w)) {
            let what = format!("{method} on a path with a {word} segment");
            found.push(FixedItem::new(what, "read-only endpoint", &[0, at]));
        }
    }
    if let Some(last) = plain.last()
        && SEARCH_ENDS.contains(&last.as_str())
        && !["GET", "HEAD", "POST"].contains(&method)
    {
        let what = format!("{method} on a path that ends in {last}");
        found.push(FixedItem::new(what, "read-only endpoint", &[0, plain.len()]));
    }
    let Some(body) = &request.body else {
        return found;
    };
    // The body is the text that `read_request` made of an object, so it reads again.
    let (keys, deep) = scan_body(js::parse(body).unwrap_or(Value::Null));
    for key in keys {
        let lower = js::lower(&key);
        let (what, short) = match lower.as_str() {
            "remove_index" => (
                "a \"remove_index\" key in the body, which deletes an index,".to_owned(),
                "index delete refused",
            ),
            "search_pipeline" => (
                format!("a \"{key}\" key in the body, a search pipeline,"),
                "search pipeline refused",
            ),
            "wrapper" => (
                format!("a \"{key}\" key in the body, a query written as base64 text that is not checked,"),
                "wrapper query refused",
            ),
            _ => (
                format!("a \"{}\" key in the body", text::clip(&key, 64)),
                "script in body refused",
            ),
        };
        let mut item = FixedItem::new(what, short, &[]);
        item.key = Some(key);
        found.push(item);
    }
    if deep {
        let what = format!("a body nested more than {MAX_BODY_DEPTH} levels");
        let mut closed = FixedItem::new(what, "body too deep", &[]);
        closed.closed = true;
        found.push(closed);
    }
    found
}

fn fixed_refusal(request: &Request, named: &[bool], endings: Option<&Split>) -> Option<Checked> {
    first_refusal(&fixed_refusals(request), "elasticsearch", named, endings)
}

fn sample() -> Value {
    json!({
        "name": "es-logs",
        "url": "https://es.internal.example.com:9200",
        "userEnv": "ES_USER",
        "passwordEnv": "ES_PASSWORD",
        "description": "logs, read only",
        "allow": ["GET /_cluster/health", "GET /_cat/...", "GET /logs-*/_search", "POST /*/_search +body", "GET /*/_mapping"],
    })
}

/// /^[a-z]{1,16}$/ of the status of the health report.
fn describe(body: &Value) -> Option<String> {
    let status = body.get("status")?.as_str()?;
    let plain = (1..=16).contains(&status.len()) && status.bytes().all(|b| b.is_ascii_lowercase());
    plain.then(|| format!("cluster {status}"))
}

/// A list written with commas, its last two joined by or.
fn or(text: &str) -> String {
    match text.rsplit_once(", ") {
        Some((before, last)) => format!("{before} or {last}"),
        None => text.to_owned(),
    }
}

/// The pairs of a list for the notes, each segment with its later ones.
fn pairs_text(pairs: &[(&str, &str, &str, &str)]) -> String {
    let mut firsts: Vec<&str> = Vec::new();
    for (first, ..) in pairs {
        if !firsts.contains(first) {
            firsts.push(first);
        }
    }
    let texts = firsts.iter().map(|first| {
        let actions: Vec<&str> = pairs.iter().filter(|p| p.0 == *first).map(|p| p.1).collect();
        format!("`{first}` with {}", or(&code(&actions)))
    });
    texts.collect::<Vec<_>>().join(", ")
}

fn refused_note() -> String {
    format!(
        "Refused: any path with a {} segment, {}; with any method but GET: {}; DELETE on an index, on `_all` or on a path with a `_data_stream` segment, any method but GET, HEAD or POST on a path that ends in `_search`, `_count` or `_msearch`, any method but GET or HEAD on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it, a body with a key whose name holds `script` in any letter case, or a key `runtime_mappings`, `runtime`, `remove_index`, `search_pipeline` or `wrapper`, and the query names `source` and `source_content_type`, which carry a request body.",
        or(&code(&BANNED)),
        pairs_text(&PAIRS),
        pairs_text(&WRITE_PAIRS)
    )
}

/// The elasticsearch kind.
pub static ELASTICSEARCH: Service = Service(&SPEC);

static SPEC: Spec = Spec {
    names: Names {
        key: "elasticsearch",
        flag: Some("es"),
        label: "es",
        word: "elasticsearch",
        noun: "elasticsearch target",
        count_noun: "elasticsearch target(s)",
    },
    tool: Tool {
        name: "elasticsearch_request",
        name_key: "target",
        detail_key: "request",
        detail: Detail::Object,
    },
    api_key: true,
    sample,
    example: "GET /_cat/indices",
    description: "Send one request to an Elasticsearch target the user opened. The user fixed the host and the credential; give the method and the path, and optionally a query and a JSON body. Each request is checked against the target's allowlist and logged.",
    bullet: "- `elasticsearch_request { target, method, path, query?, body?, timeout_seconds? }` - send one request to an Elasticsearch target.",
    title: "Elasticsearch target",
    refused_note,
    endings: Endings {
        key: is_refused_key,
        keys_text: "a rule may name a key of the body that holds script in any letter case, or remove_index, runtime, runtime_mappings, search_pipeline or wrapper",
        query_names: &QUERY_NAMES,
        form_text: ", +key:NAME to name a key of the body and +query:NAME to name a query name",
    },
    endings_note: "`+key:NAME` names a key of the body that holds `script` in any letter case, or `remove_index`, `runtime`, `runtime_mappings`, `search_pipeline` or `wrapper`, and `+query:NAME` the query name `source`, `source_content_type` or a method override name, each refused otherwise. A rule with `+query:source` lets a whole request body through the query, and that body is not checked for those keys.",
    vhost_note: None,
    fixed: fixed_refusal,
    doctor_path: "/_cluster/health",
    doctor_describe: describe,
};
