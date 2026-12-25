//! src/agent-md.js: the notes that the agent reads (`AGENT.md`), and the command that connects it.

use ksp_base::checks::{DEFAULT_OUTPUT_KIB, END_PART_KIB, output_kib};
use ksp_base::traits::Kinds;
use ksp_base::{Object, js};
use serde_json::{Value, json};

/// The flags of Node before the script: SIGUSR1 never opens its inspector.
pub const NODE_FLAGS: [&str; 1] = ["--disable-sigusr1"];

// The words that start the MCP server after the program. `bin` None: the program is a program file of ksproxy, which
// takes no flag of Node and has no script.
fn server_args<'a>(bin: Option<&'a str>, project: Option<&'a str>, every: bool) -> Vec<&'a str> {
    let mut args = Vec::new();
    if let Some(bin) = bin {
        args.extend(NODE_FLAGS);
        args.push(bin);
    }
    args.push("mcp");
    if every {
        args.push("--all-projects");
    } else if let Some(project) = project {
        args.extend(["--project", project]);
    }
    args
}

/// The entry of the MCP server for a client that reads a config.
pub fn mcp_config(node: &str, bin: Option<&str>, project: Option<&str>, every: bool) -> Value {
    json!({"mcpServers": {"ksproxy": {"command": node, "args": server_args(bin, project, every)}}})
}

/// A word for the shell: as it is when it has only safe signs, else in single quotes.
pub fn shell_word(word: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"_-./:@%+=,".contains(&b);
    if !word.is_empty() && word.bytes().all(safe) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The agent programs with an add command of their own, as `mcp-template` takes their names.
pub const ADD_AGENTS: [&str; 4] = ["claude", "codex", "gemini", "cline"];

/// The command that adds the MCP server to `agent`, one of `ADD_AGENTS`; with `every`, the one entry for every project.
/// Claude Code and Gemini CLI add to one folder, so that entry is added at user scope.
pub fn agent_command(agent: &str, node: &str, bin: Option<&str>, project: Option<&str>, every: bool) -> String {
    let mut words = vec![shell_word(node)];
    words.extend(server_args(bin, project, every).into_iter().map(shell_word));
    let words = words.join(" ");
    let scope = if every { "-s user " } else { "" };
    match agent {
        "codex" => format!("codex mcp add ksproxy -- {words}"),
        // No -- here: gemini takes every word after the program as its arguments.
        "gemini" => format!("gemini mcp add {scope}ksproxy {words}"),
        "cline" => format!("cline mcp add ksproxy --yes -- {words}"),
        _ => format!("claude mcp add {scope}ksproxy -- {words}"),
    }
}

/// The command for Claude Code, which the web page mirrors.
pub fn claude_command(node: &str, bin: Option<&str>, project: Option<&str>, every: bool) -> String {
    agent_command("claude", node, bin, project, every)
}

/// The hint at the end of start.
pub fn connect_hint(project: Option<&str>, every: bool) -> String {
    format!("Connect your agent (once): {}", connect_command(project, every))
}

/// The command of that hint alone.
pub fn connect_command(project: Option<&str>, every: bool) -> String {
    let flag = if every {
        " --all-projects".to_owned()
    } else {
        project.map_or_else(String::new, |p| format!(" --project {p}"))
    };
    format!("ksproxy mcp-template claude{flag}")
}

// One line under the section of a target whose output limit is not the default.
fn output_line(target: &Value) -> String {
    let kib = output_kib(target);
    if kib == DEFAULT_OUTPUT_KIB {
        String::new()
    } else {
        format!("\n- Output is cut at {kib} KiB per stream for this target.")
    }
}

fn has_kind(targets: &[&Object], key: &str) -> bool {
    targets.iter().any(|t| t.get("kind").is_some_and(|k| k == key))
}

// The section on cut output, with the hint of each kind that has a target, once for each text, after its tools.
fn cut_section(kinds: &Kinds, targets: &[&Object]) -> Vec<String> {
    let mut hints: Vec<(&str, Vec<String>)> = Vec::new();
    for kind in &kinds.0 {
        let Some(hint) = kind.cut_hint().filter(|_| has_kind(targets, kind.names().key)) else {
            continue;
        };
        let tool = format!("`{}`", kind.tool().name);
        match hints.iter_mut().find(|(known, _)| *known == hint) {
            Some((_, tools)) => tools.push(tool),
            None => hints.push((hint, vec![tool])),
        }
    }
    let mut lines: Vec<String> = [
        "## When output is cut".to_owned(),
        String::new(),
        format!("- Each stream of a call is cut at {DEFAULT_OUTPUT_KIB} KiB, or at the limit that its target names above. The answer then says so in a line right after the exit code."),
        format!("- On an ssh server, a Kubernetes cluster or a local folder, the line says how much of the stream the answer shows, and the answer also shows the last {END_PART_KIB} KiB of the stream, after a line such as `[... 9.1 MiB cut here ...]`. The sizes are close, not exact."),
        format!("- On every other target, the answer shows the start of the stream up to the limit, with no end part, and the line says `cut at {DEFAULT_OUTPUT_KIB} KiB: the rest was left out`."),
        "- On those other targets, a call that did not end on its own (the time limit, a reply that broke off, a program stopped at the limit) also loses the end of each stream: its last 1 KiB at least, back to the end of a line, so a short output is not shown at all. The line then says `its end was left out`. Make such a call end on its own, for example with a limit on what it reads or a shorter wait of its own.".to_owned(),
        "- Narrow the call rather than reading more of its output. These are hints only: the rules of each target still decide what may run.".to_owned(),
    ]
    .into();
    lines.extend(
        hints
            .iter()
            .map(|(hint, tools)| format!("  - {}: {hint}", tools.join(", "))),
    );
    lines.push(String::new());
    lines
}

/// The notes for a session. A target of no kind of the list, or one that is no object, has no section.
pub fn agent_md_text(kinds: &Kinds, session: &Value) -> String {
    let kinds = &crate::tools::kinds_of_session(kinds, session);
    let targets: Vec<&Object> = session
        .get("targets")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |list| list.iter().filter_map(Value::as_object).collect());
    let sections: Vec<String> = targets
        .iter()
        .filter_map(|target| {
            let kind = kinds.by_key(target.get("kind")?.as_str()?)?;
            let line = output_line(&Value::Object((*target).clone()));
            Some(format!("{}{line}", kind.agent_section(target)))
        })
        .collect();
    let head = session.get("project").map_or_else(
        || "# ksproxy session".to_owned(),
        |project| format!("# ksproxy session: project {}", js::to_text(project)),
    );
    let mut lines = vec![
        head,
        String::new(),
        "The user has opened the servers, clusters and folders below for you. You reach them only through the ksproxy MCP tools. Call `list_targets` first to see what is open right now.".to_owned(),
        String::new(),
        "## Tools".to_owned(),
        String::new(),
        "- `list_targets` - the open targets, their state and their allowed commands.".to_owned(),
    ];
    lines.extend(
        kinds
            .0
            .iter()
            .filter(|kind| !kind.brokered() || has_kind(&targets, kind.names().key))
            .map(|kind| kind.tool_bullet().to_owned()),
    );
    lines.extend(
        [
            "",
            "Every call is checked against the target's allowlist and written to an audit log that the user is watching. A refused call tells you what is allowed.",
            "",
            "## Open targets",
            "",
        ]
        .map(str::to_owned),
    );
    lines.push(sections.join("\n\n"));
    lines.push(String::new());
    lines.extend(cut_section(kinds, &targets));
    lines.extend(
        [
            "## Off limits",
            "",
            "- Do not run `ssh`, `kubectl`, `curl` or any other program to reach these targets yourself; use the tools above.",
            "- Do not read or change anything in this folder, the ksproxy state folder or the ksproxy configuration folder.",
            "- Do not try to widen your access: no shell syntax in ssh or local commands; on a cluster, no secret resources, identity flags, exec, attach, cp, port-forward or proxy unless a rule of that cluster writes them, and never a flag that picks another cluster.",
            "- Command output is returned to you as written. Do not print credentials you happen to find.",
            "- If a command you need is not allowed, say so and ask the user; do not look for a way around the list.",
            "",
        ]
        .map(str::to_owned),
    );
    lines.join("\n")
}
