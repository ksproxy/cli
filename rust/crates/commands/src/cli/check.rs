//! `ksproxy check`.

use std::path::Path;

use ksp_agent::tools::{ReviewRoute, review_route};
use ksp_base::allowlist::Decision;
use ksp_base::checks::target_warnings;
use ksp_base::traits::ForCheckCtx;
use ksp_base::{Env, js, paths};
use ksp_inventory::inventory::load_inventory;
use ksp_inventory::projects::{every_secret_file, other_inventories};
use serde_json::Value;

use super::{Host, PROJECT_USAGE, check_kinds};

pub(super) fn check(host: &Host, args: &[String], env: &Env) -> Result<i32, String> {
    // The flag of a kind, or the key of a kind without a flag. A word that is no kind of ksproxy is looked up in the
    // inventory, which may define it.
    let wrong_kind = || Ok(host.usage_error(&usage_of_check(host)));
    let Some((kind_word, after)) = args.split_first() else {
        return wrong_kind();
    };
    let Some((name, rest)) = after.split_first().filter(|(_, rest)| !rest.is_empty()) else {
        return wrong_kind();
    };
    // With no inventory file, no word but a kind of ksproxy can be one.
    if host.kinds.by_cli_name(kind_word).is_none() && !Path::new(&paths::inventory_path(env)?).exists() {
        return wrong_kind();
    }
    // A target name never starts with a dash: the flag was written after the kind.
    if name.starts_with("--project") {
        return Ok(host.usage_error(
            "--project must come before the kind: ksproxy check --project NAME <kind> <name> <command...>",
        ));
    }
    let loaded = load_inventory(&paths::inventory_path(env)?, &paths::init_command(env)?, &host.kinds);
    let inventory = match loaded {
        Ok(inventory) => inventory,
        Err(error) => {
            host.err(&error.0);
            return Ok(2);
        }
    };
    let own = inventory.kinds(&host.kinds);
    let Some(kind) = own.by_cli_name(kind_word) else {
        return wrong_kind();
    };
    let key = kind.names().key;
    let list: Vec<_> = inventory
        .targets()
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .collect();
    let named = |target: &ksp_base::Object| target.get("name").map_or_else(String::new, js::to_text);
    let Some(target) = list.iter().find(|target| named(target) == *name) else {
        let known: Vec<String> = list.iter().map(|target| named(target)).collect();
        let known = if known.is_empty() {
            "none".into()
        } else {
            known.join(", ")
        };
        host.err(&format!("unknown {kind_word} target \"{name}\"; known: {known}"));
        return Ok(2);
    };
    for warning in target_warnings(kind.rule_warnings(target), target) {
        host.err(&format!("WARNING: {key} \"{}\": {warning}", named(target)));
    }
    for warning in inventory.forward_warnings() {
        host.err(&format!("WARNING: {warning}"));
    }
    // The files of every inventory file, as start protects them, and the route of a target with a tunnel.
    let secret = every_secret_file(&inventory, &other_inventories(env)?, &host.kinds)?;
    let context = ForCheckCtx {
        env,
        secret_files: &secret.files,
        secret_files_problem: secret.problem.as_deref(),
        route: inventory.route(key, name),
    };
    let prepared = match kind.for_check(target, &context) {
        Ok(prepared) => prepared,
        Err(refusal) => {
            host.out(&format!("DENIED: {refusal}"));
            return Ok(1);
        }
    };
    let input = kind.check_input(rest);
    // The rules can take long (`regex(...)`).
    let decided = tokio::task::block_in_place(|| kind.decide(&prepared, &input, env));
    let refused = match &decided.ruled {
        Decision::Allowed { rule, .. } => {
            host.out(&format!("ALLOWED by rule: {rule}"));
            for line in kind.check_extra(target, &decided) {
                host.out(&line);
            }
            return Ok(0);
        }
        Decision::Refused(refused) => refused,
    };
    let route = review_route(
        kind,
        false,
        refused.unmatched,
        decided.not_reviewed.as_deref(),
        decided.argv.as_deref(),
        target.contains_key("review"),
    );
    let note = match route {
        Some(ReviewRoute::Argv(_)) => {
            let reviewer = target.get("review").and_then(|review| review.get("reviewer"));
            host.out(&format!(
                "NOT ON THE ALLOWLIST: a running session asks reviewer \"{}\"",
                reviewer.map_or_else(|| "undefined".into(), js::to_text)
            ));
            return Ok(1);
        }
        Some(ReviewRoute::Note(note)) => format!(". {note}"),
        None => String::new(),
    };
    host.out(&format!("DENIED: {}{note}", refused.reason));
    Ok(1)
}

fn usage_of_check(host: &Host) -> String {
    let kinds = check_kinds(&host.kinds);
    format!("usage: ksproxy check {PROJECT_USAGE} {kinds} <name> <command...>")
}
