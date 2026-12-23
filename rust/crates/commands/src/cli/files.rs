//! `ksproxy init` and `ksproxy token`.

use std::collections::BTreeSet;
use std::path::Path;

use ksp_base::{Env, js, paths};
use ksp_inventory::inventory::sample_inventory;
use ksp_inventory::inventory_access::{Real, unwritable_text};
use ksp_inventory::projects::{other_inventories, used_ports};
use ksp_wire::token::{Revoke, State, revoke_token, token_lines, token_path, token_state};

use super::Host;

pub(super) fn init(host: &Host, env: &Env) -> Result<i32, String> {
    let file = paths::inventory_path(env)?;
    if Path::new(&file).exists() {
        host.out(&format!("already exists: {file}"));
        return Ok(0);
    }
    // The ports of the sample are ones that no other inventory file or live session uses.
    let used = used_ports(env, &other_inventories(env)?, &host.kinds)?.used;
    let taken: BTreeSet<u16> = used.iter().filter_map(|(port, _)| u16::try_from(*port).ok()).collect();
    let sample = sample_inventory(&host.kinds, &taken).into();
    let text = format!("{}\n", js::stringify_pretty(&sample));
    // A folder that is there is left as it is: it may be root's, which the owner chose so that the inventory needs
    // sudo to change. One that init makes is private, and the file in it too.
    let folder = js::path::dirname(&file);
    let written = if Path::new(&folder).exists() {
        Ok(())
    } else {
        paths::ensure_dir(&folder)
    }
    .and_then(|()| paths::write_file_atomic(&file, text.as_bytes(), || true));
    if let Err(error) = written {
        // Node removes its temporary file after a failed write, and where the folder is no folder it is that removal
        // that fails.
        let error = match error.strip_prefix("ENOTDIR") {
            Some(_) => error.replacen(", open '", ", lstat '", 1),
            None => error,
        };
        // The text of an error of the system begins with its code.
        let code = error.split_once(':').map(|(code, _)| code);
        let Some(said) = unwritable_text(&file, code, &Real) else {
            return Err(error);
        };
        host.err(&said);
        return Ok(1);
    }
    host.out(&format!(
        "wrote {file} — edit it, then run: {}",
        paths::start_command(env)?
    ));
    Ok(0)
}

const NEW_TOKEN_HINT: &str = "run expose with --new-token to replace it";

fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

// The token is the same for every project, so neither form takes --project, and any other word is a usage error. The
// token itself is never printed: the file holds only its digest.
pub(super) fn token(host: &Host, args: &[String], env: &Env) -> Result<i32, String> {
    let revoke = args.len() == 1 && args.first().is_some_and(|word| word == "revoke");
    if !args.is_empty() && !revoke {
        return Ok(
            host.usage_error("usage: ksproxy token [revoke]; the token serves every project, so it takes no --project")
        );
    }
    let unreadable = || -> Result<i32, String> {
        host.err(&format!(
            "cannot read {}: no request is let in while it cannot be read; {NEW_TOKEN_HINT}",
            token_path(env)?
        ));
        Ok(1)
    };
    if revoke {
        let said = match revoke_token(env, now())? {
            Revoke::Unreadable => return unreadable(),
            Revoke::None => "there is no token".to_owned(),
            Revoke::Revoked => format!("the token is revoked; {NEW_TOKEN_HINT}"),
            Revoke::Already => format!("the token was already revoked; {NEW_TOKEN_HINT}"),
        };
        host.out(&said);
        return Ok(0);
    }
    let state = token_state(env, now());
    match state.record() {
        Some(record) => {
            for line in token_lines(record, now()) {
                host.out(&line);
            }
        }
        None if matches!(state, State::Unreadable) => return unreadable(),
        None => host.out("no token yet: run ksproxy expose to make one"),
    }
    Ok(0)
}
