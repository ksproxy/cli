//! The run up to the wait for its stop: the checks before anything is touched, the choice, the opens, the reviews, the
//! call service, the session files and what goes on while the session runs.

use ksp_base::own::session_kinds;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, Weak};

use ksp_agent::agent_md::{connect_command, connect_hint, mcp_config};
use ksp_agent::mcp::SERVER_VERSION;
use ksp_agent::tools::{BrokerContext, answer_call};
use ksp_base::broker::{Answer, call_refusal};
use ksp_base::opening_line::{Exclusive, Opening};
use ksp_base::server_change::server_address_of;
use ksp_base::traits::{Boxed, Hook, Kind, LoginCtx, Opened, Reviewed, Say, Stop, Store};
use ksp_base::trust::{CaFile, apply_extra_cas, write_bundle};
use ksp_base::{Env, Object, audit, js, paths, session, started};
use ksp_inventory::doctor_folder::reap_doctor_folders;
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_inventory::inventory_access::{Checker, check_access, check_named};
use ksp_inventory::projects::{every_credential, every_secret_file, other_inventories, port_taken, used_ports};
use ksp_kube::routes::{Cluster, ClusterOf};
use ksp_secrets::secret_file::{PrivateFiles, remove_secret_files};
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_secrets::vault_access::VaultAccess;
use ksp_wire::broker::{self, CallServerOptions, start_call_server};
use ksp_wire::log_follow::{self, start_follower};
use ksp_wire::review::{REQUEST_TIMEOUT, ReviewOptions, ReviewTarget, start_review_server};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::finish::empty_directory;
use super::output::{lock, now};
use super::page::open_web_page;
use super::state::{Facts, Record, Refusal, Run, Slot, SlotState, down_entry, entry, kept_values, name_of};
use super::{Begin, targets_of_kind};
use crate::askpass::{AskpassWanted, open_askpass};
use crate::live::Which;
use crate::many::Turn;
use crate::open::{
    OpenRequest, OpenResult, Prepared, TargetContext, TunnelWanted, health_every, open_target, prepare_targets,
};
use crate::owner_ports::{OwnerPorts, PortsSetup};
use crate::routes::{
    Logins, RoutesSetup, check_route_sockets, clusters_of, open_first_servers, route_masters, routes_of,
};
use crate::rule_tester::{TargetOf, TestRouter, Tested};
use crate::screen_host::Connect;
use crate::table::StartTable;
use crate::targets::{Selection, choose_targets, chosen_names, picker, without_variables};

const KIND_FAILED: &str = "an error stopped the open of this kind";
const CONTROL_OFF: &str = "reconnect is off: the control socket could not be opened";
const CALLS_OFF_TEXT: &str = super::CALLS_OFF;

/// What one open of a slot is given.
pub(super) struct OpenWith {
    pub lookup: crate::open::Lookup,
    pub login: LoginCtx,
    pub reconnect: bool,
    /// The ports of the other files, when a reconnect read them again.
    pub ports: Option<Arc<ksp_inventory::projects::UsedPorts>>,
}

fn entries_of(run: &Run, at: usize, kind: &str, opened: &Arc<Opened>) -> Vec<Arc<Opened>> {
    lock(&run.slots)
        .iter()
        .enumerate()
        .filter(|(i, slot)| slot.kind.names().key == kind && (slot.state == SlotState::Open || *i == at))
        .filter_map(|(i, slot)| {
            if i == at {
                Some(opened.clone())
            } else {
                slot.entry.as_ref().map(|(opened, _)| opened.clone())
            }
        })
        .collect()
}

impl Run {
    /// `openOptions` and `openTarget` of the target of a slot: it gets a new stop and a new refusal. An opened target
    /// goes into the slot, which the caller makes open.
    pub(super) async fn open_slot(self: &Arc<Self>, at: usize, with: OpenWith) -> OpenResult {
        let Some(facts) = self.facts.get() else {
            return OpenResult::Late;
        };
        let (Some(masters), Some(private_files)) = (self.masters.get(), self.private_files.get()) else {
            return OpenResult::Late;
        };
        let Some((kind, target, route, prepared)) = lock(&self.slots).get(at).map(|slot| {
            (
                slot.kind.clone(),
                slot.target.clone(),
                slot.route.clone(),
                slot.prepared.clone(),
            )
        }) else {
            return OpenResult::Late;
        };
        let name = name_of(&target).to_owned();
        let label = kind.names().label;
        let refusal = Arc::new(Refusal {
            label,
            name: name.clone(),
            reason: std::sync::Mutex::default(),
            retired: std::sync::atomic::AtomicBool::new(false),
        });
        let say: Say = if with.reconnect {
            // Silent once a stop has begun: what an open says then is said after CLOSING.
            let (said, run) = (self.out.say_about(label, &name), Arc::downgrade(self));
            Arc::new(move |text: &str, output: bool| {
                if run.upgrade().is_some_and(|run| !run.is_stopping()) {
                    said(text, output);
                }
            })
        } else {
            self.out.say_about(label, &name)
        };
        let mut context = TargetContext::new(facts.env.clone(), facts.session_dir.clone(), self.stopped(), say);
        context.private_files = Some(private_files.clone());
        context.secret_files = facts.secret_files.clone();
        context.secret_files_problem = facts.secret_files_problem.clone();
        context.extra_ca_bundle = facts.extra_ca_bundle.clone();
        context.prepared = prepared;
        context.login = Some(with.login);
        context.askpass = lock(&self.askpass).as_ref().map(|askpass| askpass.askpass());
        context.on_refused = Some({
            let (run, refusal) = (Arc::downgrade(self), refusal.clone());
            Arc::new(move |reason: &str| {
                if let Some(run) = run.upgrade() {
                    run.refused(&refusal, reason);
                }
            }) as Hook
        });
        context.reconnect = with.reconnect;
        context.verbose = facts.verbose;
        context.in_screen = facts.in_screen;
        context.close_limits = self.limits.close.clone();
        context.tunnel_close = self.limits.tunnel_close;
        let lifecycle = |entry: Object| {
            if with.reconnect {
                self.reconnect_line(entry);
            } else {
                self.out.lifecycle(entry);
            }
        };
        let key = kind.names().key;
        let count = {
            let run = Arc::downgrade(self);
            move |opened: &Arc<Opened>| match run.upgrade() {
                Some(run) => entries_of(&run, at, key, opened),
                None => vec![opened.clone()],
            }
        };
        let opening = self.opening();
        // The old fields of the entry are said once, at the start, never at a reconnect.
        let old_fields = if with.reconnect {
            Vec::new()
        } else {
            facts.inventory.old_field_warnings(key, &name).to_vec()
        };
        let ports = with.ports;
        let mut request = OpenRequest::new(
            kind.clone(),
            &target,
            context,
            with.lookup,
            ports.as_deref().unwrap_or(&facts.ports),
            &lifecycle,
            self.stopped(),
        );
        request.tunnel = route.map(|route| TunnelWanted {
            route,
            masters: masters.clone(),
            step: self.limits.tunnel_step,
        });
        request.opening = Some(&opening);
        request.old_fields = &old_fields;
        request.count_entries = Some(&count);
        let result = open_target(request).await;
        if let OpenResult::Open(open) = &result {
            let entry = (open.opened().clone(), open.secrets().clone());
            if let Some(slot) = lock(&self.slots).get_mut(at) {
                slot.entry = Some(entry);
                slot.refusal = Some(refusal);
            }
        }
        result
    }

    /// The OPENING line of a target on the screen: its time is the time it is shown, never in the log file.
    pub(super) fn opening(&self) -> Opening {
        let out = self.out.clone();
        let exclusive: Arc<dyn Exclusive> = self.terminal.clone();
        Opening {
            show: Arc::new(move |entry: Value| {
                let mut full = Object::new();
                full.insert("ts".into(), now().into());
                full.extend(entry.as_object().cloned().unwrap_or_default());
                out.show(&full, Which::Stderr, None);
            }),
            ms: Some(self.limits.opening_ms),
            exclusive: Some(exclusive),
        }
    }

    pub(super) fn reconnect_line(&self, entry: Object) {
        if !self.quiet.load(Ordering::SeqCst) {
            self.out.lifecycle(entry);
        }
    }

    /// `ctx.login` with the store and the way an address is shown that are given.
    pub(super) fn login_ctx(&self, store: Arc<dyn Store>, facts: &Facts, open_browser: Hook) -> LoginCtx {
        LoginCtx {
            label: Some(facts.terminal_label.clone()),
            project: facts.project.clone(),
            browser: true,
            terminal: self.terminal.clone(),
            open_browser: Some(open_browser),
            show_address: None,
            store,
        }
    }

    // The slot at `at` and each later one of its kind are said to be skipped by the error of its open; one that is
    // open keeps its row.
    fn skip_kind(&self, at: usize, kind: &Arc<dyn Kind>) {
        let names: Vec<String> = lock(&self.slots)
            .iter()
            .enumerate()
            .skip(at)
            .filter(|(i, slot)| slot.kind.names().key == kind.names().key && (*i != at || slot.opened.is_none()))
            .map(|(_, slot)| slot.name().to_owned())
            .collect();
        for name in names {
            self.out
                .lifecycle(entry("target_skipped", kind.names().label, &name, KIND_FAILED));
        }
    }

    // The run ended by an error of its own: it is the reason, also after a stop, while CLOSING is not said yet.
    pub(super) async fn ended_by_error(self: &Arc<Self>, error: &str) -> i32 {
        if !self.closing_shown.load(Ordering::SeqCst) {
            *lock(&self.reason) = Some(format!("error: {error}"));
        }
        self.announce_closing();
        self.cleanup().await;
        self.announce_closed();
        1
    }

    // A stop of start_many that this run saw before its task did: the lines of the session that stops the others come
    // first, and the close reason is here once they are written.
    async fn hear_the_stop(self: &Arc<Self>) {
        let Some(mut told) = self.halted.clone() else {
            return;
        };
        // A signal stops this run by itself, and its own stop is heard then: listened for before the look, so that one
        // that completes meanwhile is not missed. A signal that has come is taken by the look itself.
        let mut own = self.stopped();
        self.is_stopping();
        if self.stopping.load(Ordering::SeqCst) || !*self.stop.borrow() {
            return;
        }
        // Not for ever: a session that stops the others and then hangs would keep every one of them open.
        tokio::select! {
            _ = told.changed() => {}
            _ = own.changed() => {}
            () = tokio::time::sleep(super::finish::SERVER_CLOSE) => {}
        }
        let reason = told.borrow().clone();
        self.request_stop(Some(reason.as_deref().unwrap_or(crate::many::ANOTHER_STOPPED)), false);
    }

    // The run ended by its own stop: the lines of the end, the clean-up, and the exit code.
    async fn ended_by_stop(self: &Arc<Self>) -> i32 {
        self.hear_the_stop().await;
        self.announce_closing();
        self.cleanup().await;
        self.announce_closed();
        0
    }
}

// What a lookup gave, once a stop that ended its question counts: the terminal of the projects of start_many only
// sends the signal, and the open that asked looks at the stop right after. The stop may be seen while another thread is
// still on its way through it, as the handler of Node is never seen half way: its value is waited for.
pub(super) async fn heard<T>(run: &Weak<Run>, got: T) -> T {
    if let Some(run) = run.upgrade()
        && run.is_stopping()
    {
        let mut stopped = run.stopped();
        stopped.wait_for(|stopped| *stopped).await.ok();
    }
    got
}

/// The browser opener of a login: it gets no credential variable.
pub(super) fn opener(bare: Env) -> Hook {
    Arc::new(move |address: &str| {
        ksp_mcpkind::browser_login::open_browser(address, &bare, paths::PLATFORM);
    })
}

// The extra CA files of the inventory and of `--extra-ca-file`.
fn ca_files(inventory: &Inventory, more: &[CaFile]) -> Vec<CaFile> {
    let listed = inventory.targets().get("extraCaFiles").and_then(Value::as_array);
    let listed = listed.into_iter().flatten().filter_map(|entry| {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(CaFile {
            written: text("written")?,
            path: text("path")?,
        })
    });
    listed.chain(more.iter().cloned()).collect()
}

pub(super) fn commands_of(inventory: &Inventory) -> std::collections::BTreeMap<String, Vec<String>> {
    let secrets = inventory.targets().get("secrets").and_then(Value::as_object);
    let entries = secrets.into_iter().flatten();
    entries
        .map(|(name, entry)| {
            let command = entry.get("command").and_then(Value::as_array);
            let words = command.into_iter().flatten().filter_map(Value::as_str);
            (name.clone(), words.map(str::to_owned).collect())
        })
        .collect()
}

// The state folder of this run, mode 0700; for a project the root and root/p are made private too.
fn ensure_state_dir(env: &Env, project: Option<&str>) -> Result<(), String> {
    let state = paths::state_dir(env)?;
    if project.is_some() {
        paths::ensure_dir(&paths::root_state_dir(env)?)?;
        paths::ensure_dir(&js::path::dirname(&state))?;
    }
    paths::ensure_dir(&state)
}

// The inventory, once who can change its files is checked; None once the refusal was said. It holds no checker over
// an await.
fn checked_inventory(
    run: &Arc<Run>,
    begin: &Begin,
    env: &Env,
    project: Option<&str>,
) -> Result<Option<Inventory>, String> {
    let checker = Checker::own();
    // Who can change the inventory is checked before anything else is read, asked or opened.
    if !begin.permissions_checked {
        let access = check_access(&[project], env, &checker)?;
        if let Some(lines) = access.refusal {
            lines.iter().for_each(|line| run.out.say(line));
            return Ok(None);
        }
    }
    let inventory = match load_inventory(&paths::inventory_path(env)?, &paths::init_command(env)?, &run.kinds) {
        Ok(inventory) => inventory,
        Err(error) => {
            run.out.say(&error.0);
            return Ok(None);
        }
    };
    // The files that the inventory names and that ksproxy trusts are held to the same rule.
    if let Some(lines) = check_named(&[&inventory], &checker).refusal {
        lines.iter().for_each(|line| run.out.say(line));
        return Ok(None);
    }
    Ok(Some(inventory))
}

/// The run from the checks of the files to the wait for the stop. The exit code, or what Node throws before any
/// target is opened; the caller cleans up after both.
pub(super) async fn run(run: &Arc<Run>, mut begin: Begin) -> Result<i32, String> {
    let kinds = run.kinds.clone();
    let mut env = begin.env.clone();
    let project = paths::project_of(&env)?.map(str::to_owned);
    let inventory = match checked_inventory(run, &begin, &env, project.as_deref())? {
        Some(inventory) => inventory,
        None => return Ok(1),
    };
    // The kinds of the inventory, those of ksproxy and its own, once it is loaded: the same objects for the whole run.
    let all_kinds = Arc::new(inventory.kinds(&kinds));
    // The credentials are read once, here, and the run goes on with an environment that no longer holds them.
    let credentials = inventory.credential_variables(&kinds);
    let mut held = Env::new();
    for name in &credentials {
        if let Some(value) = env.get(name) {
            held.insert(name.clone(), value.clone());
        }
    }
    env = without_variables(&env, &credentials);
    let session_dir = paths::session_dir(&env)?;
    let socket_dir = paths::socket_dir(&env)?;
    if let Some(live) = session::live_session(&session_dir, session::is_live) {
        let pid = live.get("pid").and_then(session::pid_of).unwrap_or_default();
        run.out.say(&format!(
            "a session is already running (pid {pid}); stop it with Ctrl-C in its terminal"
        ));
        return Ok(1);
    }
    // The extra CA files are trusted by the whole process before anything is touched.
    let trusted = match begin.trusted.take() {
        Some(trusted) => trusted,
        None => {
            let say = |line: &str| {
                run.out
                    .say(&format!("[trust] {}", ksp_base::text::sanitize_for_terminal(line)));
            };
            match apply_extra_cas(&ca_files(&inventory, &begin.extra_ca_files), &env, &say) {
                Ok(trusted) => trusted.map(Arc::new),
                Err(error) => {
                    run.out.say(&error.message);
                    return Ok(1);
                }
            }
        }
    };
    let _ = run.folders.set((session_dir.clone(), env.clone()));
    // What cannot be cleared is the error of the start, at the call that fails first.
    session::clear_session(&session_dir).map_err(|error| {
        let file = format!("{session_dir}/session.json");
        let found = std::fs::symlink_metadata(&file);
        let call = if found.is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
            "lstat"
        } else {
            "unlink"
        };
        js::system_error(&error, call, &[&file])
    })?;
    // The private files that a killed start left.
    remove_secret_files(&session_dir);
    // The programs that a killed ksproxy of any project left are ended first.
    let pid = i32::try_from(std::process::id()).unwrap_or_default();
    for line in started::end_leftovers(&env, pid, None).await {
        run.out.say(&line);
    }
    for line in reap_doctor_folders(&env, pid, &kinds).await? {
        run.out.say(&line);
    }
    // What a killed run left is cleaned in reverse list order.
    for kind in kinds.0.iter().rev() {
        for line in kind.reap_stale(&socket_dir, &env).await {
            run.out.say(&line);
        }
    }
    empty_directory(&socket_dir);

    // The page of --view: after the arguments and the inventory are accepted, before the picker and the first question.
    let tester = match &begin.shared_page {
        Some(shared) => shared.as_ref().map(|shared| {
            let send = shared.send.clone();
            let _ = run.page.set(Arc::new(move |line: &Value| send(line.clone())));
            shared.router.clone()
        }),
        None if begin.web => {
            let router = own_page(run, &env).await;
            // A stop during the wait ends the run as a stop at the picker does, with no question asked.
            if run.is_stopping() {
                run.out.say("nothing selected");
                return Ok(1);
            }
            Some(router)
        }
        None => None,
    };

    let chosen = {
        let picker = begin.picker.clone().or_else(|| {
            begin
                .input
                .is_tty()
                .then(|| picker(&begin.input, &begin.io, &begin.signals))
        });
        choose_targets(&kinds, &inventory, begin.all, &begin.named, picker.as_deref()).await
    };
    let selection: Selection = match chosen {
        Ok(selection) => selection,
        Err(error) => {
            run.out.say(&error);
            return Ok(1);
        }
    };
    let names = chosen_names(project.as_deref(), &selection);
    // The widths of the log lines: the names that start_many gave stay, else those of the targets chosen here.
    if !begin.names_given {
        run.out.set_names(&names);
    }
    if begin.tabled && run.out.table().is_none() {
        *lock(&run.out.table) = Some(StartTable::new(&names, std::slice::from_ref(&project), false));
    }
    if let Some(screen) = &run.screen {
        screen.targets(&names);
    }
    // Every other inventory file is read once, before any target opens.
    let inventories = other_inventories(&env)?;
    let found = every_secret_file(&inventory, &inventories, &kinds)?;
    // The files of --extra-ca-file come last: no local target may reach them either.
    let mut secret_files = found.files;
    secret_files.extend(begin.extra_ca_files.iter().map(|file| file.path.clone()));
    let ports = used_ports(&env, &inventories, &kinds)?;
    let mut all_credentials = begin.all_credentials.clone();
    all_credentials.extend(every_credential(&env, &inventories, &kinds)?);
    let bare = without_variables(&env, &all_credentials);
    let vault = match begin.vault.clone() {
        Some(vault) => vault,
        None => Arc::new(VaultAccess::new(bare.clone(), run.terminal.clone())?),
    };
    let private_files = Arc::new(
        PrivateFiles::new(&session_dir, bare.clone()).map_err(|error| js::system_error(&error, "uv_cwd", &[]))?,
    );
    let _ = run.private_files.set(private_files.clone());
    let sources = Arc::new(SecretSources::new(Sources {
        held: held.clone(),
        commands: commands_of(&inventory),
        command_env: bare.clone(),
        vault: vault.clone(),
        terminal: run.terminal.clone(),
        ask: true,
        label: begin.terminal_label.clone(),
        stop: Some(run.stopped()),
        say: Some({
            let out = run.out.clone();
            Arc::new(move |line: &str| out.say(line))
        }),
        commands_on_terminal: true,
        refs: inventory.references().to_vec(),
    }));
    let _ = run.sources.set(sources.clone());
    if selection.targets.is_empty() && selection.ports.is_empty() {
        run.out.say("nothing selected");
        return Ok(1);
    }

    // This project starts: the page hears of it before its first target, and its tests go to this start.
    run.tell_page(&json!({ "project": project }));
    if let Some(router) = tester.filter(|_| run.page.get().is_some()) {
        let registration = router.register(
            project.as_deref().unwrap_or(paths::PROJECT_DEFAULT),
            all_kinds.clone(),
            env.clone(),
            target_of(Arc::downgrade(run)),
        );
        let _ = run.tester.set(registration);
    }

    ensure_state_dir(&env, project.as_deref())?;
    paths::ensure_dir(&socket_dir)?;
    paths::ensure_dir(&session_dir)?;
    paths::ensure_dir(&paths::log_dir(&env)?)?;
    let audit_file = paths::audit_log_path(&env)?;
    *lock(&run.out.audit) = Some(audit_file.clone());
    audit::adopt_old_logs(&session_dir, &audit_file);
    empty_directory(&session_dir);
    audit::rotate_audit(&audit_file, run.limits.log_bytes, ksp_base::time::now_ms(), |_| {});
    // The rules of every target go into the rules history, which only shows them: a failed write is one WARN.
    if let Err(error) = ksp_web::rules_history::record_rules(&kinds, &env, &inventory, SERVER_VERSION) {
        run.out.say(&format!(
            "WARN could not write the rules history: {}",
            ksp_base::text::sanitize_for_terminal(&error)
        ));
    }
    // The bundle of the extra CAs for psql and mysql, written before any target opens.
    let extra_ca_bundle = write_bundle(&session_dir, trusted.as_deref())?;

    let prepared: Prepared = match prepare_targets(&all_kinds, &selection, &env) {
        Ok(prepared) => prepared,
        Err(error) => {
            run.out.say(&error);
            return Ok(1);
        }
    };
    let routes = routes_of(&kinds, &inventory, &selection);
    // The clusters that are open for the port forwards only.
    let own_clusters: BTreeSet<String> = routes
        .iter()
        .filter_map(|(_, route)| route.get("kubernetes").and_then(Value::as_str))
        .filter(|name| {
            !targets_of_kind(&selection, "kubernetes")
                .iter()
                .any(|target| name_of(target) == *name)
        })
        .map(str::to_owned)
        .collect();
    let facts = Facts {
        env: env.clone(),
        kinds: all_kinds.clone(),
        inventory,
        selection: selection.clone(),
        project: project.clone(),
        session_dir: session_dir.clone(),
        secret_files: secret_files.clone(),
        secret_files_problem: found.problem,
        extra_ca_bundle,
        ports,
        bare: bare.clone(),
        vault: vault.clone(),
        routes: routes.clone(),
        terminal_label: begin.terminal_label.clone(),
        verbose: begin.verbose,
        in_screen: run.screen.is_some(),
    };
    if run.facts.set(facts).is_err() {
        return Err("start ran twice".to_owned());
    }
    let Some(facts) = run.facts.get() else {
        return Err("start ran twice".to_owned());
    };

    // The saved passwords of the connections that start opens without a target of their own.
    let logins = Logins {
        lookup: Some({
            let (sources, run) = (sources.clone(), Arc::downgrade(run));
            Arc::new(move |name: &str, label: &str| {
                let (sources, run) = (sources.clone(), run.clone());
                let (name, label) = (name.to_owned(), label.to_owned());
                Box::pin(async move { heard(&run, sources.lookup(&name, &label).await).await }) as Boxed<'static, _>
            })
        }),
        remember: Some(sources.clone()),
        private_files: Some(private_files.clone()),
        askpass: {
            let run = Arc::downgrade(run);
            Arc::new(move || {
                let run = run.upgrade()?;
                let held = lock(&run.askpass);
                held.as_ref().map(|askpass| askpass.askpass())
            })
        },
        say: {
            let out = run.out.clone();
            Arc::new(move |line: &str, _: &str| out.say(line))
        },
        stopped: {
            let run = Arc::downgrade(run);
            Arc::new(move || run.upgrade().is_none_or(|run| run.is_stopping()))
        },
    };
    let masters = Arc::new(route_masters(RoutesSetup {
        env: env.clone(),
        session_dir: session_dir.clone(),
        logins: Some(Arc::new(logins)),
        routes: routes.clone(),
        cluster: cluster_of(Arc::downgrade(run)),
        stop: Some(run.stopped()),
        own_tunnel: false,
        start_ms: run.limits.forward_start_ms,
    }));
    let _ = run.masters.set(masters.clone());
    // The ports on this machine that the port forwards of this start hold, so that another project takes none.
    let mut forward_ports: Vec<i64> = selection
        .ports
        .iter()
        .filter_map(|port| port.local_port.map(i64::from))
        .collect();
    forward_ports.extend(own_clusters.iter().filter_map(|name| {
        let cluster = facts.inventory.forward_cluster(name)?;
        cluster.get("tunnel")?.get("localPort")?.as_i64()
    }));
    let mut seen = BTreeSet::new();
    forward_ports.retain(|port| seen.insert(*port));
    let owners = Arc::new(OwnerPorts::new(selection.ports.clone(), ports_setup(run, &masters)));
    let _ = run.owners.set(owners.clone());
    if let Err(error) = check_route_sockets(&routes, &masters) {
        run.out.say(&error);
        return Ok(1);
    }
    // One slot per selected target, in the order start opens them; each one is skipped until it opens.
    {
        let mut slots = lock(&run.slots);
        for (kind, target) in &selection.targets {
            let key = format!("{}:{}", kind.names().key, name_of(target));
            slots.push(Slot {
                route: routes.iter().find(|(of, _)| *of == key).map(|(_, route)| route.clone()),
                prepared: prepared.get(&key).cloned(),
                kind: kind.clone(),
                target: target.clone(),
                key,
                state: SlotState::Skipped,
                opened: None,
                entry: None,
                record: None,
                item: None,
                refusal: None,
                generation: 0,
                warnings: Vec::new(),
                earlier: Vec::new(),
                server: None,
            });
        }
    }

    match opened(run, &mut begin, held, forward_ports, &audit_file).await {
        Ok(code) => Ok(code),
        Err(error) => Ok(run.ended_by_error(&error).await),
    }
}

// The page of a start of its own: its lines go to the rule tester of this run. A stop ends the wait for it.
async fn own_page(run: &Arc<Run>, env: &Env) -> TestRouter {
    let sent: Arc<std::sync::OnceLock<Arc<ksp_web::process::Page>>> = Arc::default();
    let router = {
        let sent = Arc::downgrade(&sent);
        TestRouter::new(
            run.kinds.clone(),
            Arc::new(move |line: Value| {
                if let Some(page) = sent.upgrade().and_then(|sent| sent.get().cloned()) {
                    page.send(&line);
                }
            }),
        )
    };
    let say = {
        let out = run.out.clone();
        Arc::new(move |line: &str| out.say(line))
    };
    let stopped = {
        let run = Arc::downgrade(run);
        Arc::new(move || run.upgrade().is_none_or(|run| run.is_stopping()))
    };
    let on_line = {
        let router = router.clone();
        // It decides, and a regex rule can take long.
        Arc::new(move |line: &Object| tokio::task::block_in_place(|| router.on_line(line)))
    };
    let on_address = {
        let screen = run.screen.clone();
        Arc::new(move |address: Option<&str>| {
            if let Some(screen) = &screen {
                screen.connect(match address {
                    Some(address) => Connect::Web(address.to_owned()),
                    None => Connect::WebEnded,
                });
            }
        })
    };
    if let Some(page) = open_web_page(env, say, stopped, Some(run.stopped()), on_line, on_address).await {
        let _ = sent.set(page.clone());
        // The run holds the page, and with it what sends to it: its end closes the page.
        let _ = run.page.set(Arc::new(move |line: &Value| {
            let _held = &sent;
            page.send(line);
        }));
    }
    router
}

// The record of an open target, as a call is decided on; else the state of the slot.
fn target_of(run: Weak<Run>) -> TargetOf {
    Arc::new(move |kind: &str, name: &str| {
        let run = run.upgrade()?;
        let slots = lock(&run.slots);
        let slot = slots.iter().find(|slot| slot.key == format!("{kind}:{name}"))?;
        Some(match (&slot.state, &slot.record) {
            (SlotState::Open, Some(record)) => Tested::Open(record.clone()),
            (SlotState::Open, None) => Tested::NotOpen("open".to_owned()),
            (SlotState::Connecting, _) => Tested::NotOpen("connecting".to_owned()),
            (SlotState::Skipped, _) => Tested::NotOpen("skipped".to_owned()),
        })
    })
}

fn cluster_of(run: Weak<Run>) -> ClusterOf {
    Arc::new(move |name: &str, again: bool| {
        let none = || Cluster {
            target: Object::new(),
            open: false,
            own: false,
            problem: None,
        };
        let Some(run) = run.upgrade() else {
            return none();
        };
        let slot = lock(&run.slots)
            .iter()
            .find(|slot| slot.kind.names().key == "kubernetes" && slot.name() == name)
            .map(|slot| (slot.target.clone(), slot.state == SlotState::Open));
        if let Some((target, open)) = slot {
            return Cluster {
                target,
                open,
                own: false,
                problem: None,
            };
        }
        let Some(facts) = run.facts.get() else {
            return none();
        };
        let Some(target) = facts.inventory.forward_cluster(name).cloned() else {
            return none();
        };
        let port = target
            .get("tunnel")
            .and_then(|t| t.get("localPort"))
            .and_then(Value::as_i64);
        // At a reconnect the ports of the other files and live sessions are read again, as for a kubernetes target.
        let fresh = (again && port.is_some())
            .then(|| other_inventories(&facts.env).and_then(|others| used_ports(&facts.env, &others, &run.kinds)))
            .and_then(Result::ok);
        let problem = port_taken(port, fresh.as_ref().unwrap_or(&facts.ports));
        Cluster {
            target,
            open: true,
            own: true,
            problem,
        }
    })
}

fn ports_setup(run: &Arc<Run>, masters: &Arc<crate::routes::Routes>) -> PortsSetup {
    let weak = Arc::downgrade(run);
    let lifecycle = {
        let run = weak.clone();
        Arc::new(move |entry: Object| {
            if let Some(run) = run.upgrade() {
                run.reconnect_line(entry);
            }
        })
    };
    let record = {
        let out = run.out.clone();
        Arc::new(move |entry: Object| drop(out.record(entry)))
    };
    let changed = {
        let run = weak.clone();
        Arc::new(move || {
            if let Some(run) = run.upgrade()
                && run.session_live.load(Ordering::SeqCst)
                && let Err(error) = run.write_session_files(&[])
            {
                run.out.say(&error);
            }
        })
    };
    // At a reconnect the ports of the other files and live sessions are read again, as for a kubernetes target.
    let taken = {
        let run = weak;
        Arc::new(move |port: u16, again: bool| {
            let run = run.upgrade();
            Box::pin(async move {
                let run = run?;
                let facts = run.facts.get()?;
                let fresh = again
                    .then(|| {
                        other_inventories(&facts.env).and_then(|others| used_ports(&facts.env, &others, &run.kinds))
                    })
                    .and_then(Result::ok);
                port_taken(Some(i64::from(port)), fresh.as_ref().unwrap_or(&facts.ports))
            }) as Boxed<'static, Option<String>>
        })
    };
    PortsSetup {
        masters: masters.clone(),
        lifecycle,
        record,
        changed,
        opening: Some(run.opening()),
        stop: run.stopped(),
        taken,
        gone: None,
    }
}

// The part of the run whose errors end it with CLOSING: from the opens to the wait for the stop.
async fn opened(
    run: &Arc<Run>,
    begin: &mut Begin,
    held: Env,
    forward_ports: Vec<i64>,
    audit_file: &str,
) -> Result<i32, String> {
    let (Some(facts), Some(masters), Some(owners), Some(sources)) =
        (run.facts.get(), run.masters.get(), run.owners.get(), run.sources.get())
    else {
        return Err("start is not ready".to_owned());
    };
    // The helper of the saved ssh passwords, only when a login of the run would use one.
    let askpass = open_askpass(AskpassWanted {
        env: &facts.env,
        session_dir: &facts.session_dir,
        terminal: run.terminal.clone(),
        selection: &facts.selection,
        routes: &facts.routes,
        clusters: &clusters_of(&facts.inventory, &facts.routes),
    })
    .await?;
    *lock(&run.askpass) = askpass.map(Arc::new);
    // The header of the table, before the first target opens: once for every project of start_many.
    if let Some(table) = run.out.table() {
        let shape = run.out.shape(Which::Stderr);
        if let Some(header) = table.header(usize::try_from(shape.width).ok()) {
            run.out.write(Which::Stderr, &format!("{header}\n"), true);
        }
    }
    // Node waits a few times between the header and the first OPENING row (the helper of the passwords, the turn at the
    // terminal), and the other projects of start_many go on meanwhile: one that fails at once says so before that row.
    tokio::task::yield_now().await;
    let chosen: Vec<Value> = lock(&run.slots)
        .iter()
        .map(|slot| Value::Object(slot.target.clone()))
        .collect();
    let chosen: Vec<&Value> = chosen.iter().collect();
    let forwards = facts.inventory.forwards().iter();
    let ports: Vec<_> = forwards
        .filter(|forward| facts.selection.ports.iter().any(|port| port.name == forward.name))
        .cloned()
        .collect();
    for text in facts.inventory.shared_old_field_warnings(&chosen, &ports) {
        run.out.say(&format!("WARN {text}"));
    }
    let count = lock(&run.slots).len();
    let mut first_servers = false;
    for at in 0..count {
        if run.is_stopping() {
            break;
        }
        let Some((kind, target, routed)) = lock(&run.slots)
            .get(at)
            .map(|slot| (slot.kind.clone(), slot.target.clone(), slot.route.is_some()))
        else {
            break;
        };
        // Before the first target with a route, every first server of this start, once.
        if routed && !first_servers {
            first_servers = true;
            let stopped = {
                let run = Arc::downgrade(run);
                move || run.upgrade().is_none_or(|run| run.is_stopping())
            };
            open_first_servers(&facts.routes, masters, &stopped).await;
            if run.is_stopping() {
                break;
            }
        }
        let name = name_of(&target).to_owned();
        let lookup: crate::open::Lookup = {
            let (sources, about, run) = (sources.clone(), name.clone(), Arc::downgrade(run));
            Arc::new(move |wanted: &str| {
                let (sources, run) = (sources.clone(), run.clone());
                let (wanted, about) = (wanted.to_owned(), about.clone());
                Box::pin(async move { heard(&run, sources.lookup(&wanted, &about).await).await }) as Boxed<'static, _>
            })
        };
        let login = run.login_ctx(
            facts.vault.clone(),
            facts,
            begin.open_browser.clone().unwrap_or_else(|| opener(facts.bare.clone())),
        );
        let with = OpenWith {
            lookup,
            login,
            reconnect: false,
            ports: None,
        };
        // A kind whose open panics: a SKIPPED row with a fixed text for this target and each later one of its kind, so
        // that each has its row and is counted; the error itself ends the run, and only CLOSING says it.
        let result = super::state::caught(Box::pin(run.open_slot(at, with))).await;
        let result = match result {
            Ok(result) => result,
            Err(panic) => {
                run.skip_kind(at, &kind);
                return Err(panic);
            }
        };
        match result {
            OpenResult::Late => break,
            OpenResult::Skipped { .. } => {}
            OpenResult::Open(open) => {
                let wanted = kind.secrets(&target).env;
                let used: Vec<String> = wanted
                    .into_iter()
                    .filter(|name| !open.unused_secrets().contains(name))
                    .collect();
                let server = server_of(&*kind, &target, open.secrets());
                if let Some(slot) = lock(&run.slots).get_mut(at) {
                    slot.state = SlotState::Open;
                    slot.server = server;
                    slot.opened = Some(*open);
                }
                // A typed value is remembered only now that its target opened, with UP or a WARN.
                sources.remember(&used).await;
            }
        }
    }

    // The ports of the owner, below the targets.
    let stopped = {
        let run = Arc::downgrade(run);
        move || run.upgrade().is_none_or(|run| run.is_stopping())
    };
    owners.open_all(&stopped).await;
    if run.is_stopping() {
        return Ok(run.ended_by_stop().await);
    }
    let open: Vec<usize> = {
        let slots = lock(&run.slots);
        (0..slots.len())
            .filter(|at| slots.get(*at).is_some_and(|slot| slot.state == SlotState::Open))
            .collect()
    };
    if open.is_empty() && owners.count() == 0 {
        run.out.say("nothing could be opened");
        return Ok(1);
    }
    reviews_and_session(run, begin, held, &open, forward_ports, audit_file).await
}

/// What the server of a target with `uriEnv` is, only in memory.
pub(super) fn server_of(kind: &dyn Kind, target: &Object, secrets: &Env) -> Option<String> {
    let uri_env = target.get("uriEnv").and_then(Value::as_str);
    server_address_of(kind.names().key, uri_env, || kind.tunnel_to(target, secrets).ok())
}

/// One reviewed target, in the order of the reviews.
struct Reviewing {
    key: String,
    label: &'static str,
    name: String,
    reviewer: String,
    accept: String,
}

/// The line of a review and the entry of the review service for a reviewed target.
pub(super) fn review_entry(target: &Object, reviewer: &Value, key: Option<String>) -> ReviewTarget {
    let review = target.get("review").cloned().unwrap_or(Value::Null);
    let entry = json!({ "reviewer": reviewer, "review": review });
    ReviewTarget {
        entry: entry.as_object().cloned().unwrap_or_default(),
        key,
    }
}

/// `reviewer NAME, accepts A and B`.
pub(super) fn review_text(target: &Object) -> (String, String) {
    let review = target.get("review");
    let reviewer = review.and_then(|r| r.get("reviewer")).and_then(Value::as_str);
    let accept = review.and_then(|r| r.get("accept")).and_then(Value::as_array);
    let accept: Vec<&str> = accept.into_iter().flatten().filter_map(Value::as_str).collect();
    (reviewer.unwrap_or_default().to_owned(), accept.join(" and "))
}

async fn reviews_and_session(
    run: &Arc<Run>,
    begin: &mut Begin,
    held: Env,
    open: &[usize],
    forward_ports: Vec<i64>,
    audit_file: &str,
) -> Result<i32, String> {
    let (Some(facts), Some(sources), Some(owners), Some(masters)) =
        (run.facts.get(), run.sources.get(), run.owners.get(), run.masters.get())
    else {
        return Err("start is not ready".to_owned());
    };
    let slot_of = |at: usize| {
        lock(&run.slots)
            .get(at)
            .map(|slot| (slot.kind.clone(), slot.target.clone(), slot.key.clone()))
    };
    let mut reviewed: Vec<Reviewing> = Vec::new();
    let reviewers = facts.inventory.targets().get("reviewers");
    for at in open {
        let Some((kind, target, key)) = slot_of(*at) else {
            continue;
        };
        if !target.get("review").is_some_and(js::is_truthy) {
            continue;
        }
        let (reviewer, accept) = review_text(&target);
        let reviewer_entry = reviewers
            .and_then(|all| all.get(&reviewer))
            .cloned()
            .unwrap_or(Value::Null);
        let label = kind.names().label;
        let name = name_of(&target).to_owned();
        let mut secret = None;
        if let Some(key_env) = reviewer_entry.get("keyEnv").and_then(Value::as_str) {
            // Looked up once per name; nothing checks a key at start, so a typed one is remembered at once.
            let got = sources.lookup(key_env, &format!("the reviewer {reviewer}")).await;
            // A stop asked by the time of the answer: no other key is looked up, and no line shows that answer.
            if run.is_stopping() {
                break;
            }
            let kept = match &got {
                Ok(found) => Ok(found.value.clone()),
                Err(not) => Err(not.error.clone()),
            };
            lock(&run.reviewer_keys).insert(reviewer.clone(), kept);
            match got {
                Err(not) => {
                    let text = format!("review is off: {}", not.error);
                    run.out.lifecycle(entry("target_warn", label, &name, &text));
                    continue;
                }
                Ok(found) => {
                    sources.remember(&[key_env]).await;
                    if run.is_stopping() {
                        break;
                    }
                    secret = Some(found.value);
                }
            }
        }
        lock(&run.review_targets).insert(key.clone(), review_entry(&target, &reviewer_entry, secret));
        reviewed.push(Reviewing {
            key,
            label,
            name,
            reviewer,
            accept,
        });
    }
    // The page hears the sources of the secrets before they are cleared, and the names of the store once, after the
    // last project: null while the store is locked, never a question.
    if run.page.get().is_some() {
        for (kind, target) in &facts.selection.targets {
            let users = kind.secrets(target).users;
            lock(&run.user_names).extend(users);
        }
        let names: Vec<String> = lock(&run.user_names).iter().cloned().collect();
        run.tell_secrets(sources.origins(&names));
        // The names of the store once, after the last project: start_many does that for its sessions.
        if begin.shared_page.is_none() {
            let remembered = facts.vault.names_if_open().map(|names| {
                names
                    .into_iter()
                    .map(|one| json!({ "name": one.name, "since": one.since }))
                    .collect::<Vec<_>>()
            });
            run.tell_page(&json!({ "remembered": remembered }));
        }
    }
    // Only the secrets of the opened targets and the keys of their reviewers are kept, and for a reconnect the value
    // that a variable gave for a secret of each selected target: nothing that a command, the store or a question gave.
    {
        let mut connections: Vec<Object> = facts.routes.iter().map(|(_, route)| route.clone()).collect();
        connections.extend(clusters_of(&facts.inventory, &facts.routes).iter().map(|cluster| {
            let tunnel = cluster.get("tunnel").and_then(Value::as_object);
            tunnel.cloned().unwrap_or_default()
        }));
        let kept = kept_values(&facts.selection.targets, &held, &connections);
        *lock(&run.kept) = kept;
    }
    // The values of the variables are held no longer: a reconnect has what was kept of them.
    drop(held);
    sources.forget_held();
    sources.clear();
    if run.is_stopping() {
        return Ok(run.ended_by_stop().await);
    }
    if !reviewed.is_empty() {
        let started = match (&begin.fail_review, paths::review_socket_path(&facts.env)) {
            (Some(error), _) => Err(error.clone()),
            (None, Err(error)) => Err(error),
            (None, Ok(socket)) => start_review_server(ReviewOptions {
                kinds: &facts.kinds,
                socket: &socket,
                targets: run.review_targets.clone(),
                client: begin
                    .review_client
                    .clone()
                    .unwrap_or_else(|| Arc::new(ksp_base::http::send::NodeFetch)),
                request_timeout: REQUEST_TIMEOUT,
            }),
        };
        let ok = started.is_ok();
        if let Ok(server) = started {
            *lock(&run.review) = Some(Arc::new(server));
        }
        run.review_runs.store(ok, Ordering::SeqCst);
        if run.is_stopping() {
            return Ok(run.ended_by_stop().await);
        }
        if !ok {
            for one in &reviewed {
                let text = "review is off: could not start the review service";
                run.out.lifecycle(entry("target_warn", one.label, &one.name, text));
            }
            reviewed.clear();
            lock(&run.review_targets).clear();
        }
    }
    for one in &reviewed {
        let text = format!("reviewer {}, accepts {}", one.reviewer, one.accept);
        run.out.lifecycle(entry("target_review", one.label, &one.name, &text));
    }
    for at in open {
        let found = lock(&run.slots)
            .get(*at)
            .map(|slot| (slot.key.clone(), super::Recorded::of(slot)));
        let Some((key, Some(of))) = found else {
            continue;
        };
        let is_reviewed = reviewed.iter().any(|one| one.key == key);
        let record = super::record_of(facts, &of, is_reviewed);
        if let Some(slot) = lock(&run.slots).get_mut(*at) {
            slot.record = Some(record);
        }
    }
    session_part(run, begin, open, forward_ports, audit_file).await
}

// The start time of this process, which never changes: `ps` is asked once, not by each session of start_many in turn,
// which would hold up all of them.
fn own_start_time() -> Option<i64> {
    static OWN: OnceLock<i64> = OnceLock::new();
    if let Some(own) = OWN.get() {
        return Some(*own);
    }
    let own = session::process_start_time(i32::try_from(std::process::id()).ok()?)?;
    Some(*OWN.get_or_init(|| own))
}

async fn session_part(
    run: &Arc<Run>,
    begin: &mut Begin,
    open: &[usize],
    forward_ports: Vec<i64>,
    audit_file: &str,
) -> Result<i32, String> {
    let (Some(facts), Some(owners)) = (run.facts.get(), run.owners.get()) else {
        return Err("start is not ready".to_owned());
    };
    let project = facts.project.clone();
    let pid = std::process::id();
    let mut session = Object::new();
    session.insert("version".into(), 1.into());
    if let Some(project) = &project {
        session.insert("project".into(), project.clone().into());
    }
    session.insert("pid".into(), pid.into());
    session.insert("startedAt".into(), now().into());
    session.insert("callGo".into(), true.into());
    let (targets, selected): (Vec<Value>, Vec<Value>) = {
        let slots = lock(&run.slots);
        let targets = open
            .iter()
            .filter_map(|at| slots.get(*at)?.record.clone().map(Value::from))
            .collect();
        let selected = slots
            .iter()
            .map(|slot| json!({ "kind": slot.kind.names().key, "name": slot.name() }))
            .collect();
        (targets, selected)
    };
    // The names, labels and texts of the own kinds of the selection, for the readers of the session file.
    let own_kinds = session_kinds(&facts.kinds, &selected);
    session.insert("targets".into(), targets.into());
    session.insert("selected".into(), selected.into());
    if !facts.selection.ports.is_empty() {
        session.insert("forwards".into(), owners.list().into());
    }
    if !forward_ports.is_empty() {
        session.insert("forwardPorts".into(), forward_ports.into());
    }
    if let Some(own_kinds) = own_kinds {
        session.insert("kinds".into(), own_kinds);
    }
    if let Some(own) = own_start_time() {
        session.insert("processStartedAt".into(), own.into());
    }
    *lock(&run.record) = Some(Record {
        dir: facts.session_dir.clone(),
        session: session.clone(),
    });

    // The brokered targets as this run opened and recorded them: the only ones the call service acts on.
    {
        let slots = lock(&run.slots);
        let mut calls = lock(&run.calls);
        for slot in open
            .iter()
            .filter_map(|at| slots.get(*at))
            .filter(|slot| slot.kind.brokered())
        {
            if let Some(call) = Run::call_entry(slot) {
                calls.insert(slot.key.clone(), call);
            }
        }
    }
    let brokered = lock(&run.slots).iter().any(|slot| slot.kind.brokered());
    if brokered {
        let started = match (&begin.fail_calls, paths::call_socket_path(&facts.env)) {
            (Some(error), _) => Err(error.clone()),
            (None, Err(error)) => Err(error),
            (None, Ok(socket)) => start_call_server(CallServerOptions {
                socket: &socket,
                handle: call_handle(Arc::downgrade(run)),
                request_timeout: broker::REQUEST_TIMEOUT,
                go_margin: broker::GO_MARGIN,
            }),
        };
        let ok = started.is_ok();
        if let Ok(server) = started {
            *lock(&run.call_server) = Some(server);
        }
        if run.is_stopping() {
            return Ok(run.ended_by_stop().await);
        }
        if !ok {
            run.calls_off.store(true, Ordering::SeqCst);
            let targets: Vec<(&'static str, String)> = {
                let slots = lock(&run.slots);
                open.iter()
                    .filter_map(|at| slots.get(*at))
                    .filter(|slot| slot.kind.brokered())
                    .map(|slot| (slot.kind.names().label, slot.name().to_owned()))
                    .collect()
            };
            for (label, name) in targets {
                run.out.lifecycle(entry("target_warn", label, &name, CALLS_OFF_TEXT));
            }
        }
    }
    // The refusal of each open slot gets its record. A refusal kept until now makes its record down.
    {
        let mut slots = lock(&run.slots);
        for at in open {
            let Some(slot) = slots.get_mut(*at) else {
                continue;
            };
            if let (Some(record), Some(reason)) = (&mut slot.record, slot.refusal.as_ref().and_then(|r| r.reason())) {
                super::state::mark_refused(record, &reason);
            }
        }
    }

    let follow_from = std::fs::metadata(audit_file).map_or(0, |about| about.len());
    let ready = {
        let targets: Vec<Value> = {
            let slots = lock(&run.slots);
            open.iter()
                .filter_map(|at| slots.get(*at))
                .filter_map(|slot| {
                    let record = slot.record.as_ref()?;
                    Some(json!({
                        "kind": slot.kind.names().label,
                        "name": record.get("name"),
                        "state": record.get("state"),
                    }))
                })
                .collect()
        };
        let mut start = Object::new();
        start.insert("event".into(), "session_start".into());
        if let Some(project) = &project {
            start.insert("project".into(), project.clone().into());
        }
        start.insert("pid".into(), pid.into());
        let message = format!("{} targets, pid {pid}", targets.len());
        start.insert("targets".into(), targets.into());
        start.insert("message".into(), message.into());
        run.out.record(start)
    };

    let exe = std::env::current_exe().map_err(|error| js::system_error(&error, "readlink", &[]))?;
    let config = mcp_config(&exe.to_string_lossy(), None, project.as_deref(), false);
    let config = format!("{}\n", js::stringify_pretty(&config));
    // mcp.json, which never changes; then the session record, session.json last.
    paths::write_file_atomic(
        &js::path::join(&[&facts.session_dir, "mcp.json"]),
        config.as_bytes(),
        || true,
    )?;
    run.write_session_files(&facts.kinds.0)?;
    run.first_written.store(true, Ordering::SeqCst);
    run.out.done_with_table();
    // The summary of the table comes before the last lines. Only these lines wait: the session works meanwhile.
    let (release, released) = watch::channel(None::<(Object, Vec<Object>)>);
    // The wait for the table begins here, not when the task does: the table writes its summary at that call, before
    // any line that follows.
    let holder = run.clone();
    let turn = begin.last_lines.take();
    let mut finished: Boxed<'static, ()> = Box::pin(async move { holder.finish_table().await });
    let waits = {
        let mut at_once = std::task::Context::from_waker(std::task::Waker::noop());
        finished.as_mut().poll(&mut at_once).is_pending()
    };
    let finished = waits.then_some(finished);
    let last_lines = tokio::spawn(last_lines(
        (finished, turn),
        Arc::downgrade(run),
        run.stopped(),
        released,
        facts.session_dir.clone(),
        project.clone(),
        begin.several,
    ));

    let follower = {
        let weak = Arc::downgrade(run);
        start_follower(
            audit_file,
            move |entry: Value, _| {
                if let (Some(run), Some(entry)) = (weak.upgrade(), entry.as_object()) {
                    run.out.entry(entry);
                }
            },
            log_follow::From::Offset(follow_from),
            run.limits.follow,
            Some(run.limits.log_bytes),
        )
        .map_err(|error| js::system_error(&error, "watch", &[]))?
    };
    *lock(&run.follower) = Some(Arc::new(follower));
    run.start_health(health_every(&facts.env), facts.env.clone());
    // The session is live and the refusals kept from the open are taken in one step: a later one shows its own line.
    let kept: Vec<(&'static str, String, String)> = {
        let slots = lock(&run.slots);
        run.session_live.store(true, Ordering::SeqCst);
        open.iter()
            .filter_map(|at| slots.get(*at)?.refusal.as_ref())
            .filter_map(|r| Some((r.label, r.name.clone(), r.reason()?)))
            .collect()
    };
    // A record made down after the first write is written now.
    if run.stale.load(Ordering::SeqCst) {
        run.write_session_files(&[])?;
    }
    // Written to the log now; their DOWN lines are shown after the last lines.
    let kept_downs: Vec<Object> = kept
        .into_iter()
        .map(|(label, name, reason)| run.out.record(down_entry(label, &name, &reason)))
        .collect();
    release.send_replace(Some((ready, kept_downs)));

    // The control socket of the owner's reconnect requests, once the session is ready, and the screen.
    super::serve_reconnects(run, begin, CONTROL_OFF);
    last_lines.await.ok();
    // A start of its own opens the screen now; start_many opens it once every project is ready.
    if let Some(screen) = &run.screen {
        if !begin.several {
            screen.connect(Connect::Local(connect_command(project.as_deref(), false)));
        }
        if begin.every_ready.is_none() {
            screen.open()?;
        }
    }
    if let Some(ready) = &begin.ready {
        ready();
    }
    let mut stopped = run.stopped();
    let failed = async {
        match &run.screen {
            // A project of start_many: that one watches the screen it opened.
            Some(screen) if begin.every_ready.is_none() => screen.failed().await,
            _ => std::future::pending().await,
        }
    };
    let stop = async {
        stopped.wait_for(|stopped| *stopped).await.ok();
    };
    let words = tokio::select! {
        () = stop => None,
        words = failed => Some(words),
    };
    Ok(match words {
        None => run.ended_by_stop().await,
        Some(words) => run.ended_by_error(&words).await,
    })
}

async fn last_lines(
    // The wait for the table, and the turn of these lines among those of the other sessions.
    (finished, mut turn): (Option<Boxed<'static, ()>>, Turn),
    run: Weak<Run>,
    mut stopped: Stop,
    mut released: watch::Receiver<Option<(Object, Vec<Object>)>>,
    session_dir: String,
    project: Option<String>,
    several: bool,
) {
    if let Some(finished) = finished {
        // It holds the run, and goes with this block.
        tokio::select! {
            () = finished => {}
            _ = stopped.wait_for(|stopped| *stopped) => {}
        }
    }
    let Ok(said) = released.wait_for(Option::is_some).await.map(|said| said.clone()) else {
        return;
    };
    turn.come().await;
    let (Some(run), Some((ready, downs))) = (run.upgrade(), said) else {
        return;
    };
    if run.is_stopping() {
        return;
    }
    let mut lines = vec![format!("Session folder: {session_dir}")];
    // start_many says one hint for all its projects.
    if !several {
        lines.push(connect_hint(project.as_deref(), false));
    }
    lines.extend(["", "Leave this running. Ctrl-C closes every connection.", ""].map(str::to_owned));
    run.out.out(&lines.join("\n"));
    run.out.show(&ready, Which::Stdout, None);
    for down in &downs {
        run.out.show(down, Which::Stderr, None);
    }
}

/// The handler of the call socket: it only hands the call to `answer_call`.
fn call_handle(run: Weak<Run>) -> broker::Handle {
    Arc::new(move |request: Value, signal: Stop| {
        let run = run.upgrade();
        Box::pin(async move {
            let failed = || call_refusal(ksp_base::broker::call_failed::FAILED, None);
            let Some(run) = run else {
                return failed();
            };
            let Some(facts) = run.facts.get() else {
                return failed();
            };
            let session = run.session();
            let server = lock(&run.review).clone();
            let review = move |subject: Value| {
                let server = server.clone();
                Box::pin(async move {
                    match server {
                        Some(server) => server.ask(&subject).await,
                        None => Reviewed::Not {
                            short: "review failed".to_owned(),
                        },
                    }
                }) as Boxed<'static, Reviewed>
            };
            let out = run.out.clone();
            let stderr = move |text: &str| out.write(Which::Stderr, text, false);
            let context = BrokerContext {
                kinds: &facts.kinds,
                session: &session,
                env: &facts.env,
                signal,
                review: &review,
                stderr: &stderr,
                platform: paths::PLATFORM,
                key_file: &ksp_wire::listen_status::key_file,
            };
            let answer: Answer = answer_call(&request, |key| run.open_state(key), &context).await;
            answer
        }) as Boxed<'static, Answer>
    })
}
