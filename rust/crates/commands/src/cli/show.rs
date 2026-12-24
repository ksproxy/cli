//! `ksproxy status`, `list` and `log`: what they show of the sessions, the inventory files and the logs.

use std::collections::HashSet;
use std::path::Path;

use ksp_agent::tools::target_state;
use ksp_base::audit::{log_options_for, rotated_logs};
use ksp_base::mcp_names::REFUSED_REASONS;
use ksp_base::own::kinds_of_session;
use ksp_base::paths::PROJECT_DEFAULT;
use ksp_base::projects::{LiveSession, live_sessions, project_file_names};
use ksp_base::traits::{Kind, Kinds};
use ksp_base::{Env, Object, js, paths, text};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_inventory::portforward::SECTION_KEY;
use ksp_wire::listen_status::listener_lines;
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, MAX_NAME, Named, PrinterOptions};
use ksp_wire::log_read::{RowOptions, Subject, last_call_summary, line_subjects, log_rows};
use serde_json::Value;

use super::args::{LogArgs, Taken};
use super::{Host, NO_INVENTORY};

// The state column: 6 characters wide, and a longer state (connecting, skipped) keeps one space after it.
fn state_cell(state: &str) -> String {
    if js::len(state) > 6 {
        format!("{state} ")
    } else {
        js::pad_end(state, 6, " ")
    }
}

// `${value}` of a field of a session file, which anyone can have edited: None where JavaScript throws.
fn written(value: Option<&Value>) -> Option<String> {
    value.map_or_else(|| Some("undefined".into()), js::try_to_text)
}

// The lines of one live session and whether each of its targets is up, or None when its file is malformed: a target
// whose state cannot be found, or whose state is not a text. Such a session is left out, as one that is not live. A
// selected target without a record is skipped: it has a line and does not change up.
async fn session_lines(kinds: &Kinds, live: &LiveSession) -> Result<Option<(Vec<String>, bool)>, String> {
    let LiveSession { project, session, env } = live;
    // With the kinds that the session file defines.
    let kinds = &kinds_of_session(kinds, session);
    let Some(session) = session.as_object() else {
        return Ok(None);
    };
    // The first line is made before the targets are looked at: a value with no text ends the command.
    let text = |key: &str| written(session.get(key)).ok_or("Cannot convert object to primitive value");
    let project = project
        .as_ref()
        .map_or_else(String::new, |name| format!("project {name}: "));
    let mut lines = vec![format!(
        "{project}session pid {}, started {}",
        text("pid")?,
        text("startedAt")?
    )];
    let mut up = true;
    let Some(subjects) = line_subjects(kinds, session) else {
        return Ok(None);
    };
    let label = |kind: Option<&dyn Kind>| js::pad_end(kind.map_or("--", |kind| kind.names().label), 6, " ");
    for subject in subjects {
        let target = match subject {
            Subject::Skipped(skipped) => {
                let label = label(kinds.by_key(skipped.kind));
                lines.push(format!("  {}{label}{}", state_cell("skipped"), skipped.name));
                continue;
            }
            Subject::Target(target) => target,
        };
        if target.is_null() {
            return Ok(None);
        }
        let Some(Value::String(state)) = target_state(kinds, target, env).await else {
            return Ok(None);
        };
        up &= state == "up";
        let label = label(
            target
                .get("kind")
                .and_then(Value::as_str)
                .and_then(|key| kinds.by_key(key)),
        );
        let reason = target.get("reason").and_then(Value::as_str);
        let refused = reason.filter(|reason| {
            state == "down" && target.get("state").is_some_and(|s| s == "down") && REFUSED_REASONS.contains(reason)
        });
        let Some(name) = written(target.get("name")) else {
            return Ok(None);
        };
        let why = refused.map_or_else(String::new, |reason| format!(": {reason}"));
        lines.push(format!("  {}{label}{name}{why}", state_cell(&state)));
    }
    lines.extend(last_call_summary(env)?);
    Ok(Some((lines, up)))
}

pub(super) async fn status(host: &Host, env: &Env) -> Result<i32, String> {
    let project = paths::project_of(env)?;
    let mut shown = Vec::new();
    for live in live_sessions(env) {
        if project.is_some() && live.project.as_deref() != project {
            continue;
        }
        shown.extend(session_lines(&host.kinds, &live).await?);
    }
    if shown.is_empty() {
        host.out(&format!("no session — run: {}", paths::start_command(env)?));
        return Ok(1);
    }
    for line in shown.iter().flat_map(|(lines, _)| lines) {
        host.out(line);
    }
    for line in listener_lines(env, jiff::Timestamp::now().as_millisecond()) {
        host.out(&line);
    }
    Ok(i32::from(!shown.iter().all(|(_, up)| *up)))
}

// The lines of one project: its name, then each kind that has targets (only, when it is given, is the one kind to show)
// with the names of its targets, then, when no kind is asked for, its port forwards. A project without any target or
// port forward shows (no targets) when no kind is asked for, and no line when one is.
fn project_lines(kinds: &Kinds, name: &str, inventory: &Inventory, only: Option<&str>) -> Vec<String> {
    let mut lines = vec![format!("project {name}")];
    for kind in kinds.iter() {
        let key = kind.names().key;
        if only.is_some_and(|only| only != key) {
            continue;
        }
        let targets = inventory.targets().get(key).and_then(Value::as_array);
        let Some(targets) = targets.filter(|targets| !targets.is_empty()) else {
            continue;
        };
        lines.push(format!("  {key}"));
        lines.extend(targets.iter().filter_map(|target| {
            let name = js::to_text(target.get("name")?);
            Some(format!("    {name}"))
        }));
    }
    // The port forwards, without a kind word only: by name, and the description of one that has it. Never where it
    // leads.
    if only.is_none() && !inventory.forwards().is_empty() {
        lines.push(format!("  {SECTION_KEY}"));
        lines.extend(inventory.forwards().iter().map(|forward| {
            if forward.description.is_empty() {
                format!("    {}", forward.name)
            } else {
                let description = text::sanitize_for_terminal(&forward.description);
                format!("    {} - {description}", forward.name)
            }
        }));
    }
    if lines.len() == 1 {
        if only.is_some() {
            return Vec::new();
        }
        lines.push("  (no targets)".into());
    }
    lines
}

/// `ksproxy list`: the targets that the inventory files define, by project and kind, read from the files alone. The
/// given project, or the default and every project file.
pub(super) fn list(host: &Host, taken: &Taken, env: &Env) -> Result<i32, String> {
    let kinds = &host.kinds;
    if let Some(option) = taken.rest.iter().find(|word| word.starts_with('-')) {
        return Ok(host.usage_error(&format!("unknown option: {option}")));
    }
    if taken.rest.len() > 1 {
        return Ok(host.usage_error("list takes at most one kind"));
    }
    // The key of a kind, or the word that check takes. A word that is no kind of ksproxy is looked up in each inventory
    // that loads, which may define it.
    let word = taken.rest.first();
    let named = |kinds: &Kinds| {
        let word = word?;
        let kind = kinds.by_key(word).or_else(|| kinds.by_cli_name(word))?;
        Some(kind.names().key.to_owned())
    };
    let only = named(kinds);
    let unknown = || host.usage_error(&format!("unknown kind: {}", word.map_or("", String::as_str)));
    let mut found = word.is_none() || only.is_some();
    let (sources, problem) = if taken.named {
        (vec![taken.project().map(str::to_owned)], None)
    } else {
        let found = project_file_names(env);
        let default = Path::new(&paths::inventory_path(env)?).exists().then_some(None);
        let sources = default.into_iter().chain(found.names.into_iter().map(Some));
        (sources.collect(), found.problem)
    };
    if sources.is_empty() && problem.is_none() {
        if !found {
            return Ok(unknown());
        }
        host.err(NO_INVENTORY);
        return Ok(1);
    }
    let mut failed = problem.is_some();
    if let Some(problem) = &problem {
        host.err(problem);
    }
    let mut shown = false;
    for project in &sources {
        let own = paths::with_project(env, project.as_deref());
        let name = project.as_deref().unwrap_or(PROJECT_DEFAULT);
        match load_inventory(&paths::inventory_path(&own)?, &paths::init_command(&own)?, kinds) {
            Ok(inventory) => {
                let kinds = &inventory.kinds(kinds);
                // A kind of this inventory, when the word is none of ksproxy: a project that does not have it shows
                // nothing.
                let kind = only.clone().or_else(|| named(kinds));
                if word.is_some() && kind.is_none() {
                    continue;
                }
                found = true;
                let lines = project_lines(kinds, name, &inventory, kind.as_deref());
                shown |= !lines.is_empty();
                for line in lines {
                    host.out(&line);
                }
            }
            Err(error) => {
                let project = if taken.named {
                    String::new()
                } else {
                    format!("project {name}: ")
                };
                host.err(&format!("{project}{}", error.0));
                failed = true;
            }
        }
    }
    if !found && !failed {
        return Ok(unknown());
    }
    if let Some(word) = word
        && !shown
        && !failed
    {
        host.out(&format!("no {} targets", only.as_ref().unwrap_or(word)));
    }
    Ok(i32::from(failed))
}

// The rows are chosen first (the newest files are read only while -n needs more), then the width of the name column is
// set from the targets of the rows that are shown, then the lines are built.
pub(super) fn log(host: &Host, args: LogArgs, env: &Env) -> Result<i32, String> {
    let file = paths::audit_log_path(env)?;
    let folder = paths::log_dir(env)?;
    let older = rotated_logs(&folder);
    if !Path::new(&file).exists() && older.is_empty() {
        host.out("no log yet");
        return Ok(0);
    }
    let project = paths::project_of(env)?;
    let mut printer = LogPrinter::new(
        &host.kinds,
        PrinterOptions {
            format: args.format.unwrap_or(Format::Default),
            project,
            several: false,
            verbose: true,
            max_name: MAX_NAME,
            rule_text: Some((host.rule_lookup)(host.kinds.clone(), env)),
        },
    );
    let options = RowOptions {
        denied: args.denied,
        from: args.from.as_deref(),
        json: args.json,
    };
    // The files are read newest first, so the end of a call is read before its call_start in an older file.
    let mut ended = HashSet::new();
    let mut rows = log_rows(&file, options, &printer, &mut ended);
    for name in older {
        if rows.len() >= args.count {
            break;
        }
        let mut earlier = log_rows(&js::path::join(&[&folder, &name]), options, &printer, &mut ended);
        earlier.append(&mut rows);
        rows = earlier;
    }
    let shown: &[(Object, String)] = rows.get(rows.len().saturating_sub(args.count)..).unwrap_or_default();
    printer.set_names(shown.iter().map(|(entry, _)| Named::Target {
        project,
        target: entry.get("target").and_then(Value::as_str).unwrap_or_default(),
    }));
    let tty = host.io.stdout.is_tty();
    let look = log_options_for(tty, host.io.stdout.columns(), env);
    // The id column of the call, on a terminal only, as start does.
    let show_id = tty && env.get("TERM").is_none_or(|term| term != "dumb");
    // The newest entry first; --json in the same order.
    for (entry, raw) in shown.iter().rev() {
        let how = LineOptions {
            width: Some(look.width),
            color: look.color,
            name: None,
            show_id,
        };
        if args.json {
            host.out(&text::sanitize_for_terminal(raw));
        } else if let Some(line) = printer.line(entry, how) {
            host.out(&line);
        }
    }
    Ok(0)
}
