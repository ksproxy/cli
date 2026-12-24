//! `ksproxy mcp`: the MCP server on standard input and output.

use std::os::fd::AsFd;
use std::sync::PoisonError;

use ksp_agent::all_projects::AllProjects;
use ksp_agent::mcp::{LIST_POLL, ListWatch, OneList, OneProject, serve};
use ksp_agent::mcp_all::serve_all;
use ksp_agent::session_tools::SessionStamp;
use ksp_agent::stdio::stop_signals;
use ksp_base::checks::InventoryError;
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, paths};
use ksp_inventory::inventory::load_inventory;
use ksp_wire::broker::Link;
use ksp_wire::listen_status::key_file;

use super::args::{ALL_PROJECTS, Taken};
use super::{Host, Stdio};

// Standard input and output of the process, as files: a read or a write waits on a thread of its own. They are copies
// of the descriptors, which close on exec, so that no program gets one more.
fn own_stdio() -> std::io::Result<Stdio> {
    let own = |descriptor: std::os::fd::BorrowedFd<'_>| -> std::io::Result<tokio::fs::File> {
        Ok(tokio::fs::File::from_std(descriptor.try_clone_to_owned()?.into()))
    };
    Ok(Stdio {
        input: Box::new(own(std::io::stdin().as_fd())?),
        output: Box::new(own(std::io::stdout().as_fd())?),
        signals: stop_signals()?,
    })
}

pub(super) async fn mcp(host: &Host, taken: &Taken, env: Env) -> Result<i32, String> {
    // mcp ignores a word that it does not know, but not a near miss of the flag: the agent would get one project only.
    if let Some(near) = taken.rest.iter().find(|word| word.starts_with("--all")) {
        return Ok(host.usage_error(&format!("unknown option: {near} (did you mean {ALL_PROJECTS}?)")));
    }
    let given = host.stdio.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Stdio {
        input,
        output,
        mut signals,
    } = match given {
        Some(stdio) => stdio,
        None => own_stdio().map_err(|error| error.to_string())?,
    };
    let kinds = &host.kinds;
    let loaded = host.kinds.clone();
    let load = move |file: &str| -> Result<(Kinds, Object), InventoryError> {
        load_inventory(file, "ksproxy init", &loaded).map(|i| (i.kinds(&loaded), i.targets().clone()))
    };
    // What a call says beside its answer goes to standard error.
    let say = |line: &str| {
        host.io.stderr.write(line).ok();
    };
    Ok(if taken.all_projects {
        let root = paths::with_project(&env, None);
        let all = AllProjects::new(kinds, &Link, &root, &load, &say, &key_file);
        serve_all(input, output, &all, &root, LIST_POLL, &mut signals).await
    } else {
        let project = OneProject {
            kinds,
            link: &Link,
            env: &env,
            load_inventory: &load,
            stderr: &say,
            key_file: &key_file,
            only: None,
        };
        let watch = ListWatch::new(OneList {
            kinds,
            env: &env,
            load_inventory: &load,
            session: SessionStamp::default(),
        });
        serve(input, output, &project, watch, LIST_POLL, &mut signals).await
    })
}
