//! The recorded answers, and the cases of test/mcp-rules.test.js that they do not hold.

use super::*;
use ksp_base::answers::{self, Thrown};
use ksp_base::js;
use ksp_base::shared::MAX_JSON_DEPTH;
use serde_json::{Value, json};

fn object(value: &Value) -> Result<&Object, Thrown> {
    value.as_object().ok_or_else(|| "not an object".into())
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// The Map of indexTools as the answer files write it.
fn written(index: &Index) -> Value {
    let entries = index.iter().map(|(name, listed)| {
        let entry = match listed {
            Listed::Duplicate => json!({ "$": "symbol", "v": "listed twice" }),
            Listed::Tool { tool, properties } => {
                let properties = properties.as_ref().map(|names| json!({ "$": "set", "v": names }));
                json!({ "tool": tool, "properties": properties })
            }
        };
        json!([name, entry])
    });
    answers::collection("map", entries.collect())
}

/// The index that a recorded Map stands for.
fn read_index(value: &Value) -> Result<Index, Thrown> {
    let tools: Vec<Value> = answers::items(value, "map")
        .ok_or("no map")?
        .iter()
        .flat_map(|pair| {
            let entry = &pair[1];
            if entry["$"] == "symbol" {
                let tool = json!({ "name": pair[0] });
                return vec![tool.clone(), tool];
            }
            vec![entry["tool"].clone()]
        })
        .collect();
    Ok(index_tools(&tools))
}

#[test]
fn the_texts_and_the_index_answer_as_node() {
    answers::check("kinds.mcp.export", "cleanText", |a| {
        Ok(clean_text(a[0].as_str().ok_or("no text")?, &strings(&a[1])).into())
    });
    answers::check("kinds.mcp.export", "indexTools", |a| {
        Ok(written(&index_tools(a[0].as_array().ok_or("no list")?)))
    });
}

#[test]
fn the_export_answers_as_node() {
    answers::check("kinds.mcp.export", "exportTools", |a| {
        let got = export_tools(object(&a[0])?, &read_index(&a[1])?, &strings(&a[2]))?;
        let exported: Vec<Value> = got
            .exported
            .iter()
            .map(|item| json!({ "tool": item.tool, "definition": item.definition }))
            .collect();
        Ok(json!({ "exported": exported, "notes": got.notes }))
    });
}

#[test]
fn hidden_characters_are_those_of_node() {
    // The first and last of each run that the expression of Node 24 takes, and what is beside them.
    let runs: [(u32, u32); 23] = [
        (0x0, 0x8),
        (0xb, 0x1f),
        (0x7f, 0x9f),
        (0xad, 0xad),
        (0x600, 0x605),
        (0x61c, 0x61c),
        (0x6dd, 0x6dd),
        (0x70f, 0x70f),
        (0x890, 0x891),
        (0x8e2, 0x8e2),
        (0x180e, 0x180e),
        (0x200b, 0x200f),
        (0x2028, 0x202e),
        (0x2060, 0x2064),
        (0x2066, 0x206f),
        (0xfe00, 0xfe0f),
        (0xfeff, 0xfeff),
        (0xfff9, 0xfffb),
        (0x110bd, 0x110bd),
        (0x110cd, 0x110cd),
        (0x13430, 0x1343f),
        (0x1bca0, 0x1bca3),
        (0x1d173, 0x1d17a),
    ];
    let more: [(u32, u32); 3] = [(0xe0001, 0xe0001), (0xe0020, 0xe007f), (0xe0100, 0xe01ef)];
    let all: Vec<(u32, u32)> = runs.into_iter().chain(more).collect();
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        let expected = all.iter().any(|(from, to)| (*from..=*to).contains(&u32::from(c)));
        assert_eq!(is_hidden(c), expected, "{:x}", u32::from(c));
    }
}

fn tool_of(name: &str) -> Value {
    json!({ "name": name, "inputSchema": { "type": "object" } })
}

#[test]
fn a_target_exports_at_most_200_tools_in_the_order_of_the_rules() {
    let tools: Vec<Value> = (0..500).map(|i| tool_of(&format!("tool_{i}"))).collect();
    let mut allow: Vec<String> = (0..250).map(|i| format!("tool_{}", 249 - i)).collect();
    allow.push("tool_249".into());
    let target = json!({ "name": "t", "allow": allow, "arguments": {} });
    let got = export_tools(target.as_object().unwrap(), &index_tools(&tools), &[]).unwrap();
    assert_eq!(got.exported.len(), MAX_EXPORTED);
    assert_eq!(got.exported[0].tool, "tool_249");
    assert_eq!(
        got.notes,
        ["50 more tools that the rules name are not exported: a target exports at most 200"]
    );
}

fn exported(name: &str, sizes: &[usize]) -> Vec<Exported> {
    let one = |(i, size): (usize, &usize)| Exported {
        tool: format!("t{i}"),
        definition: json!({ "name": format!("{name}__t{i}"), "description": "d".repeat(*size), "inputSchema": { "type": "object" } }),
    };
    sizes.iter().enumerate().map(one).collect()
}

#[test]
fn the_tools_file_holds_what_fits_the_budget_of_a_session() {
    let pid = json!(42);
    assert_eq!(tools_file_text(&[], &pid, &Value::Null, &|_| false), None);
    let lists = [
        exported("a", &[100, 100]),
        exported("b", &[]),
        exported("c", &[SESSION_BUDGET - 1000, 2000, 10]),
        exported("d", &[10]),
    ];
    let timeout = json!(30);
    let entry = |name: &'static str, i: usize| ToolsEntry {
        name,
        timeout_seconds: &timeout,
        exported: &lists[i],
        tool_names: &[],
    };
    let entries = [entry("a", 0), entry("b", 1), entry("c", 2), entry("d", 3)];
    let (text, cuts) = tools_file_text(&entries, &pid, &Value::Null, &|_| false).unwrap();
    assert!(text.ends_with("}\n"));
    let file = js::parse(&text).unwrap();
    assert_eq!(
        file.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["version", "pid", "processStartedAt", "tools"]
    );
    let shown: Vec<String> = file["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            format!(
                "{}:{}:{}:{}",
                t["target"].as_str().unwrap(),
                t["tool"].as_str().unwrap(),
                t["timeoutSeconds"],
                t["definition"]["name"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(shown, ["a:t0:30:a__t0", "a:t1:30:a__t1", "c:t0:30:c__t0"]);
    assert_eq!(cuts, [(2, 2), (3, 1)]);
}

#[test]
fn an_entry_that_keeps_its_list_is_counted_first_and_never_cut() {
    let big = exported("a", &[SESSION_BUDGET]);
    let small = exported("b", &[10, 10]);
    let timeout = json!(30);
    let names = ["t1".to_owned()];
    let entries = [
        ToolsEntry {
            name: "a",
            timeout_seconds: &timeout,
            exported: &big,
            tool_names: &[],
        },
        ToolsEntry {
            name: "b",
            timeout_seconds: &timeout,
            exported: &small,
            tool_names: &names,
        },
    ];
    let (given, cuts) = fit_tools(&entries, &|i| i == 1);
    let shown: Vec<(usize, &str)> = given.iter().map(|(i, item)| (*i, item.tool.as_str())).collect();
    assert_eq!(shown, [(1, "t1")]);
    assert_eq!(cuts, [(0, 1)]);
}

// What was half a surrogate pair in a line of the server is U+FFFD here. Node holds such a half for a hidden character
// and leaves the tool out, so a schema with U+FFFD in a key or a value stays out too.
#[test]
fn a_schema_with_a_replacement_character_is_not_exported() {
    let target = json!({ "name": "t", "allow": ["a", "b", "c"], "arguments": {} });
    let tool = |name: &str, schema: Value| json!({ "name": name, "inputSchema": schema });
    let tools = [
        tool("a", json!({ "type": "object", "properties": { "k\u{fffd}": {} } })),
        tool(
            "b",
            json!({ "type": "object", "properties": { "k": { "enum": ["\u{fffd}"] } } }),
        ),
        tool("c", json!({ "type": "object", "title": "\u{fffd}" })),
    ];
    let got = export_tools(target.as_object().unwrap(), &index_tools(&tools), &[]).unwrap();
    assert_eq!(
        got.exported.iter().map(|one| one.tool.as_str()).collect::<Vec<_>>(),
        ["c"]
    );
    assert_eq!(got.notes.len(), 2);
}

fn tool(name: &str, schema: Value) -> Value {
    json!({ "name": name, "inputSchema": schema })
}

/// The export of one tool `t` with this schema for a target that allows it.
fn one(target: Value, schema: Value, hidden: &[&str]) -> Export {
    let hidden: Vec<String> = hidden.iter().map(|value| (*value).to_owned()).collect();
    let by_name = index_tools(&[tool("t", schema)]);
    export_tools(target.as_object().expect("a target"), &by_name, &hidden).expect("an export")
}

fn allowing() -> Value {
    json!({ "name": "s", "allow": ["t"] })
}

#[test]
fn a_schema_with_oneof_anyof_or_allof_at_the_top_is_not_exported() {
    for key in ["oneOf", "anyOf", "allOf"] {
        let mut schema = json!({ "type": "object" });
        schema[key] = json!([]);
        let got = one(allowing(), schema, &[]);
        assert!(got.exported.is_empty(), "{key}");
        assert_eq!(
            got.notes,
            ["tool t is not exported: its input schema has oneOf, anyOf or allOf at the top"]
        );
    }
}

#[test]
fn a_secret_in_a_key_of_a_schema_is_hidden() {
    let schema = json!({ "type": "object", "properties": { "key-9f3c2a7b": { "type": "string" } } });
    let got = one(allowing(), schema, &["key-9f3c2a7b"]);
    let written = js::stringify(&got.exported[0].definition);
    assert!(
        !written.contains("9f3c2a7b") && written.contains("[hidden]"),
        "{written}"
    );
}

#[test]
fn a_pinned_argument_is_in_neither_properties_nor_required() {
    let target = json!({ "name": "s", "allow": ["t"], "arguments": { "site": "x" } });
    let schema = json!({
        "type": "object",
        "properties": { "site": {}, "key": {} },
        "required": ["site", "key"],
    });
    let got = one(target, schema, &[]);
    let schema = &got.exported[0].definition["inputSchema"];
    assert_eq!(schema["required"], json!(["key"]));
    assert_eq!(schema["properties"], json!({ "key": {} }));
}

#[test]
fn a_tool_that_two_rules_name_is_exported_once() {
    let target = json!({ "name": "s", "allow": ["t", { "tool": "t" }] });
    let got = one(target, json!({ "type": "object" }), &[]);
    assert_eq!((got.exported.len(), got.notes.len()), (1, 0));
}

#[test]
fn a_full_name_of_50_signs_is_exported_and_one_of_51_is_not() {
    for (length, exported) in [(47, 1), (48, 0)] {
        let name = "a".repeat(length);
        let by_name = index_tools(&[tool(&name, json!({ "type": "object" }))]);
        let target = json!({ "name": "s", "allow": [name] });
        let got = export_tools(target.as_object().unwrap(), &by_name, &[]).unwrap();
        assert_eq!(got.exported.len(), exported, "{length}");
    }
}

#[test]
fn the_size_of_a_schema_is_counted_in_bytes() {
    // 40,000 characters of two bytes each: under 64 KiB as characters, over it as bytes.
    let schema = json!({ "type": "object", "description": "é".repeat(40_000) });
    let got = one(allowing(), schema, &[]);
    assert_eq!(
        got.notes,
        ["tool t is not exported: its input schema is larger than 64 KiB"]
    );
}

#[test]
fn a_tool_whose_name_or_schema_the_agent_cannot_take_is_not_exported() {
    let mut deep = json!({ "type": "string" });
    for _ in 0..MAX_JSON_DEPTH {
        deep = json!({ "items": deep });
    }
    deep["type"] = "object".into();
    for (name, schema, reason) in [
        (
            "a.b",
            json!({ "type": "object" }),
            "its name holds characters other than letters, digits, _ and -".to_owned(),
        ),
        (
            "t",
            json!({ "type": "array" }),
            "its input schema does not have type \"object\" at the top".to_owned(),
        ),
        (
            "t",
            deep,
            format!("its input schema is nested more than {MAX_JSON_DEPTH} levels deep"),
        ),
    ] {
        let by_name = index_tools(&[json!({ "name": 5 }), tool(name, schema)]);
        let target = json!({ "name": "s", "allow": [name] });
        let got = export_tools(target.as_object().unwrap(), &by_name, &[]).unwrap();
        assert_eq!(got.notes, [format!("tool {name} is not exported: {reason}")]);
        assert_eq!(by_name.iter().count(), 1, "an entry without a text name is left out");
    }
}

#[test]
fn a_secret_number_written_with_a_fraction_hides_a_number_of_the_same_value() {
    let schema = json!({ "type": "object", "default": 123_456_789.5 });
    let got = one(allowing(), schema, &["123456789.50"]);
    assert_eq!(got.exported[0].definition["inputSchema"]["default"], "[hidden]");
}
