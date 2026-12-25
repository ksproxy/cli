//! src/paths.js: the folders of ksproxy, the files in them, and the client programs.

use crate::Env;
use crate::js::{error_code, path, system_error};
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

/// The variable that names the project of a command.
pub const PROJECT_KEY: &str = "KSPROXY_PROJECT";
/// The message for a project name that breaks the rule.
pub const PROJECT_RULE: &str = "--project: a project name is 1 to 24 characters: lower-case letters, digits, \"-\" and \"_\", starting with a letter or a digit";
/// The name that means the default inventory wherever --project is taken: it is never the name of a project.
pub const PROJECT_DEFAULT: &str = "default";
/// The file of the review socket.
pub const REVIEW_SOCKET_NAME: &str = "review-sock";
/// The file of the call socket.
pub const CALL_SOCKET_NAME: &str = "call-sock";
/// The private socket of the owner's own commands to the running `ksproxy start`; the agent's side never uses it.
pub const CONTROL_SOCKET_NAME: &str = "ctl-sock";
/// The private socket of the ssh password helper to the running `ksproxy start`.
pub const ASK_SOCKET_NAME: &str = "ask-sock";

const SOCKET_LIMIT: usize = 100;
// OpenSSH binds a master socket at its control path plus a dot and 16 random characters, then renames it to the control
// path: those 17 bytes must fit as well.
const SSH_TEMPORARY_BYTES: usize = 17;
// ssh: an ssh target, tun: the tunnel of a kubernetes target, tnl: a shared connection of the service tunnels.
const SSH_MASTERS: [&str; 3] = ["ssh", "tun", "tnl"];

/// `process.platform` of the machine this runs on.
pub const PLATFORM: &str = if cfg!(target_os = "macos") { "darwin" } else { "linux" };

/// Whether file names of the platform differ only by case.
pub fn is_case_insensitive(platform: &str) -> bool {
    matches!(platform, "darwin" | "win32")
}

/// The folder under which macOS has the files of the disk a second time.
pub const DATA_VOLUME: &str = "/System/Volumes/Data";

/// macOS takes each of these from the start of a path before it looks: /.nofollow/PATH, /.resolve/N/PATH, and
/// /.vol/DEVICE/NUMBER, which names a file by its number. None of them is a folder.
pub const MAC_STARTS: [&str; 3] = ["/.nofollow", "/.resolve", "/.vol"];

/// On macOS the same file can be named with or without the leading /System/Volumes/Data.
pub fn drop_data_volume(p: &str, platform: &str) -> String {
    match p.strip_prefix(DATA_VOLUME) {
        Some("") if platform == "darwin" => "/".into(),
        Some(rest) if platform == "darwin" && rest.starts_with('/') => rest.into(),
        _ => p.into(),
    }
}

/// `os.homedir()`: HOME of this process when it is set and not empty, else the folder of the user in the system's list; an
/// error when there is neither, as in Node.
pub fn home_dir() -> Result<String, String> {
    let home = std::env::home_dir().filter(|dir| !dir.as_os_str().is_empty());
    home.map(|dir| dir.to_string_lossy().into_owned())
        .ok_or_else(|| "A system error occurred: uv_os_homedir returned ENOENT (no such file or directory)".into())
}

/// A leading `~` or `~/` as the home folder.
pub fn expand_home(p: &str) -> Result<String, String> {
    Ok(match p.strip_prefix("~/") {
        Some(rest) => path::join(&[&home_dir()?, rest]),
        None if p == "~" => home_dir()?,
        None => p.into(),
    })
}

/// The folder of the inventory.
pub fn config_dir(env: &Env) -> Result<String, String> {
    if let Some(dir) = set(env, "KSPROXY_CONFIG_DIR") {
        return Ok(dir.into());
    }
    Ok(match set(env, "XDG_CONFIG_HOME") {
        Some(dir) => path::join(&[dir, "ksproxy"]),
        None => path::join(&[&home_dir()?, ".config", "ksproxy"]),
    })
}

/// The rule of a project name: /^[a-z0-9][a-z0-9_-]{0,23}$/.
pub fn is_project_name(name: &str) -> bool {
    let lead = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let rest = name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    lead && rest && name.len() <= 24
}

/// The project of a command, or None. A present value that breaks the rule is an error, so that a mistake can never
/// fall back to the default session.
pub fn project_of(env: &Env) -> Result<Option<&str>, String> {
    let Some(name) = env.get(PROJECT_KEY).filter(|name| *name != PROJECT_DEFAULT) else {
        return Ok(None);
    };
    if is_project_name(name) {
        Ok(Some(name))
    } else {
        Err(PROJECT_RULE.into())
    }
}

/// A copy of `env` for one project, or for none: an inherited value is removed first, so only the flag chooses.
pub fn with_project(env: &Env, name: Option<&str>) -> Env {
    let mut out = env.clone();
    out.remove(PROJECT_KEY);
    if let Some(name) = name.filter(|&name| name != PROJECT_DEFAULT) {
        out.insert(PROJECT_KEY.into(), name.into());
    }
    out
}

/// The folder of the inventories of the projects.
pub fn projects_dir(env: &Env) -> Result<String, String> {
    Ok(path::join(&[&config_dir(env)?, "projects"]))
}

/// The inventory of this project, or the default one.
pub fn inventory_path(env: &Env) -> Result<String, String> {
    Ok(match project_of(env)? {
        None => path::join(&[&config_dir(env)?, "inventory.json"]),
        Some(project) => path::join(&[&projects_dir(env)?, &format!("{project}.json")]),
    })
}

/// The state folder of every project and of the default session; the guards use it, never `state_dir`.
pub fn root_state_dir(env: &Env) -> Result<String, String> {
    Ok(match set(env, "KSPROXY_STATE_DIR") {
        Some(dir) => dir.into(),
        None => path::join(&[&home_dir()?, ".ksproxy"]),
    })
}

/// The folder of the network listener and of its token: one for every project.
pub fn listen_dir(env: &Env) -> Result<String, String> {
    Ok(path::join(&[&root_state_dir(env)?, "listen"]))
}

/// The folder of the encrypted store: one for every project.
pub fn vault_dir(env: &Env) -> Result<String, String> {
    Ok(path::join(&[&root_state_dir(env)?, "vault"]))
}

/// Where this session keeps its files.
pub fn state_dir(env: &Env) -> Result<String, String> {
    if let Some(folder) = env.state_folder() {
        return Ok(folder.into());
    }
    Ok(match project_of(env)? {
        None => root_state_dir(env)?,
        Some(project) => path::join(&[&root_state_dir(env)?, "p", project]),
    })
}

/// `ksproxy init`, for this project.
pub fn init_command(env: &Env) -> Result<String, String> {
    for_project(env, "ksproxy init")
}

/// `ksproxy start`, for this project.
pub fn start_command(env: &Env) -> Result<String, String> {
    for_project(env, "ksproxy start")
}

/// `ksproxy check`, for this project.
pub fn check_command(env: &Env) -> Result<String, String> {
    for_project(env, "ksproxy check")
}

/// The folder of the running session.
pub fn session_dir(env: &Env) -> Result<String, String> {
    in_state(env, "session")
}

/// The folder of the logs.
pub fn log_dir(env: &Env) -> Result<String, String> {
    in_state(env, "logs")
}

/// The audit log.
pub fn audit_log_path(env: &Env) -> Result<String, String> {
    Ok(path::join(&[&log_dir(env)?, "audit.log"]))
}

/// The folder of the sockets.
pub fn socket_dir(env: &Env) -> Result<String, String> {
    in_state(env, "s")
}

/// The socket `<kind>-<name>`, or why its path is too long.
pub fn socket_path(kind: &str, name: &str, env: &Env) -> Result<String, String> {
    let socket = path::join(&[&socket_dir(env)?, &format!("{kind}-{name}")]);
    let limit = if SSH_MASTERS.contains(&kind) {
        SOCKET_LIMIT - SSH_TEMPORARY_BYTES
    } else {
        SOCKET_LIMIT
    };
    let length = socket.len();
    if length > limit {
        let shorter = if project_of(env)?.is_none() {
            ""
        } else {
            " or use a shorter project name"
        };
        return Err(format!(
            "socket path too long ({length} bytes, limit {limit}): {socket}; set KSPROXY_STATE_DIR to a shorter directory{shorter}"
        ));
    }
    Ok(socket)
}

/// The socket of the reviewer.
pub fn review_socket_path(env: &Env) -> Result<String, String> {
    socket_path("review", "sock", env)
}

/// The socket of the brokered calls.
pub fn call_socket_path(env: &Env) -> Result<String, String> {
    socket_path("call", "sock", env)
}

/// The socket of the owner commands.
pub fn control_socket_path(env: &Env) -> Result<String, String> {
    socket_path("ctl", "sock", env)
}

/// The socket of the password helper.
pub fn ask_socket_path(env: &Env) -> Result<String, String> {
    socket_path("ask", "sock", env)
}

/// The program that a variable names, else the program of that name.
fn program(env: &Env, key: &str, name: &str) -> String {
    set(env, key).unwrap_or(name).into()
}

/// `KSPROXY_SSH` or `ssh`.
pub fn ssh_bin(env: &Env) -> String {
    program(env, "KSPROXY_SSH", "ssh")
}

/// `KSPROXY_KUBECTL` or `kubectl`.
pub fn kubectl_bin(env: &Env) -> String {
    program(env, "KSPROXY_KUBECTL", "kubectl")
}

/// `KSPROXY_MONGOSH` or `mongosh`.
pub fn mongosh_bin(env: &Env) -> String {
    program(env, "KSPROXY_MONGOSH", "mongosh")
}

/// `KSPROXY_PSQL` or `psql`.
pub fn psql_bin(env: &Env) -> String {
    program(env, "KSPROXY_PSQL", "psql")
}

/// The cqlsh of Apache Cassandra.
pub fn cqlsh_bin(env: &Env) -> String {
    program(env, "KSPROXY_CQLSH", "cqlsh")
}

pub fn sqlcmd_bin(env: &Env) -> String {
    program(env, "KSPROXY_SQLCMD", "sqlcmd")
}

pub fn sqlplus_bin(env: &Env) -> String {
    program(env, "KSPROXY_SQLPLUS", "sqlplus")
}

/// `client` is the target's "client": mysql or mariadb.
pub fn mysql_bin(env: &Env, client: &str) -> String {
    program(env, "KSPROXY_MYSQL", client)
}

/// The sqlite3 of this machine; a file on a server is read by the sqlite3 of that server.
pub fn sqlite3_bin(env: &Env) -> String {
    program(env, "KSPROXY_SQLITE3", "sqlite3")
}

/// `KSPROXY_SECURITY` or `security` (macOS).
pub fn security_bin(env: &Env) -> String {
    program(env, "KSPROXY_SECURITY", "security")
}

/// `KSPROXY_SECRET_TOOL` or `secret-tool` (Linux).
pub fn secret_tool_bin(env: &Env) -> String {
    program(env, "KSPROXY_SECRET_TOOL", "secret-tool")
}

/// Makes the folder and the ones above it, and gives it mode 0700. The error is the finished text of Node's.
pub fn ensure_dir(dir: &str) -> Result<(), String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|error| {
            // A link that leads nowhere or to itself: Rust says that the name is taken, Node why it cannot be followed.
            let error = match fs::metadata(dir) {
                Err(follow) if error.kind() == io::ErrorKind::AlreadyExists => follow,
                _ => error,
            };
            system_error(&error, "mkdir", &[dir])
        })?;
    fs::set_permissions(dir, Permissions::from_mode(0o700)).map_err(|error| system_error(&error, "chmod", &[dir]))
}

/// `bytes` bytes of the random source of the system: for a key, a token or a name.
pub fn random_bytes(bytes: usize) -> io::Result<Vec<u8>> {
    let mut random = vec![0u8; bytes];
    getrandom::fill(&mut random).map_err(|error| {
        error
            .raw_os_error()
            .map_or_else(|| io::Error::other(error), io::Error::from_raw_os_error)
    })?;
    Ok(random)
}

/// `bytes` random bytes of the system as hex, for the name of a file; not for a key or a token.
pub fn random_hex(bytes: usize) -> io::Result<String> {
    Ok(random_bytes(bytes)?.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes through a temporary file and a rename, mode 0600, so that a reader sees the old text or the new one. `keep`
/// is asked just before the rename: false removes the temporary file, leaves the file as it was and gives false. The
/// error is the finished text of Node's, with the step that failed and its file.
pub fn write_file_atomic(file: &str, text: &[u8], keep: impl FnOnce() -> bool) -> Result<bool, String> {
    let suffix = random_hex(6).map_err(|error| system_error(&error, "open", &["/dev/urandom"]))?;
    let temporary = format!("{file}.{}.{suffix}.tmp", std::process::id());
    let failed = |step: &'static str| {
        let temporary = temporary.clone();
        move |error: io::Error| system_error(&error, step, &[&temporary])
    };
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(failed("open"))?;
        out.write_all(text)
            .map_err(|error| system_error(&error, "write", &[]))?;
        out.set_permissions(Permissions::from_mode(0o600))
            .map_err(failed("chmod"))?;
        if !keep() {
            remove_forced(&temporary)?;
            return Ok(false);
        }
        fs::rename(&temporary, file).map_err(|error| system_error(&error, "rename", &[&temporary, file]))?;
        Ok(true)
    })();
    // Node removes the temporary file after any failure, and an error of that takes the place of the first one.
    written.map_err(|first| remove_forced(&temporary).err().unwrap_or(first))
}

// `fs.rmSync(file, { force: true })` of Node: a file that is not there is no error. It looks first, and an error of the
// look is named by it; one of the removal is named by no step.
fn remove_forced(file: &str) -> Result<(), String> {
    let gone = |error: &io::Error| error.kind() == io::ErrorKind::NotFound;
    match fs::symlink_metadata(file) {
        Err(error) if gone(&error) => Ok(()),
        Err(error) => Err(system_error(&error, "lstat", &[file])),
        Ok(_) => match fs::remove_file(file) {
            Err(error) if !gone(&error) => {
                let text = error.to_string();
                let what = text.split(" (os error").next().unwrap_or(&text);
                let code = error_code(&error).unwrap_or("EUNKNOWN");
                Err(format!("{code}, {what}: '{file}'"))
            }
            _ => Ok(()),
        },
    }
}

// A variable that is set and not empty.
fn set<'a>(env: &'a Env, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str).filter(|value| !value.is_empty())
}

fn for_project(env: &Env, command: &str) -> Result<String, String> {
    Ok(project_of(env)?.map_or_else(|| command.into(), |project| format!("{command} --project {project}")))
}

fn in_state(env: &Env, name: &str) -> Result<String, String> {
    Ok(path::join(&[&state_dir(env)?, name]))
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use crate::answers::{self, Thrown, is_undefined, undefined};
    use serde_json::Value;
    use std::os::unix::fs::PermissionsExt;

    // A value that is no text, which only a test of JavaScript can put into an environment, is a broken name here.
    fn env(value: &Value) -> Env {
        let object = value.as_object().cloned().unwrap_or_default();
        object
            .into_iter()
            .filter(|(_, v)| !is_undefined(v))
            .map(|(k, v)| (k, v.as_str().map_or_else(|| "?".into(), Into::into)))
            .collect()
    }

    fn text(value: &Value) -> Result<&str, Thrown> {
        value.as_str().ok_or_else(|| "not text".into())
    }

    #[test]
    fn functions_of_env_answer_as_node() {
        type One = fn(&Env) -> Result<String, String>;
        let all: [(&str, One); 32] = [
            ("askSocketPath", ask_socket_path),
            ("auditLogPath", audit_log_path),
            ("callSocketPath", call_socket_path),
            ("checkCommand", check_command),
            ("configDir", config_dir),
            ("controlSocketPath", control_socket_path),
            ("initCommand", init_command),
            ("inventoryPath", inventory_path),
            ("kubectlBin", |e| Ok(kubectl_bin(e))),
            ("listenDir", listen_dir),
            ("logDir", log_dir),
            ("mongoshBin", |e| Ok(mongosh_bin(e))),
            ("projectsDir", projects_dir),
            ("reviewSocketPath", review_socket_path),
            ("rootStateDir", root_state_dir),
            ("sessionDir", session_dir),
            ("socketDir", socket_dir),
            ("sshBin", |e| Ok(ssh_bin(e))),
            ("startCommand", start_command),
            ("stateDir", state_dir),
            ("vaultDir", vault_dir),
            ("psqlBin", |e| Ok(psql_bin(e))),
            ("cqlshBin", |e| Ok(cqlsh_bin(e))),
            ("sqlcmdBin", |e| Ok(sqlcmd_bin(e))),
            ("sqlplusBin", |e| Ok(sqlplus_bin(e))),
            ("sqlite3Bin", |e| Ok(sqlite3_bin(e))),
            ("securityBin", |e| Ok(security_bin(e))),
            ("secretToolBin", |e| Ok(secret_tool_bin(e))),
            ("sshBin", |e| Ok(ssh_bin(e))),
            ("kubectlBin", |e| Ok(kubectl_bin(e))),
            ("configDir", config_dir),
            ("logDir", log_dir),
        ];
        for (name, port) in all {
            answers::check("paths", name, |a| {
                let env = env(a.first().unwrap_or(&Value::Null));
                port(&env).map(Into::into).map_err(Into::into)
            });
        }
        answers::check("paths", "mysqlBin", |a| {
            let client = a.get(1).and_then(Value::as_str).unwrap_or("mysql");
            Ok(mysql_bin(&env(a.first().unwrap_or(&Value::Null)), client).into())
        });
    }

    #[test]
    fn other_functions_answer_as_node() {
        answers::check("paths", "projectOf", |a| {
            Ok(project_of(&env(a.first().unwrap_or(&Value::Null)))?.map_or(Value::Null, Into::into))
        });
        answers::check("paths", "withProject", |a| {
            let out = with_project(&env(&a[0]), a[1].as_str());
            // The keys in the order they had; the project last.
            let mut kept: crate::Object = a[0].as_object().cloned().unwrap_or_default();
            kept.shift_remove(PROJECT_KEY);
            if let Some(name) = out.get(PROJECT_KEY) {
                kept.insert(PROJECT_KEY.into(), name.as_str().into());
            }
            assert_eq!(out, env(&Value::Object(kept.clone())));
            Ok(kept.into())
        });
        answers::check("paths", "socketPath", |a| {
            Ok(socket_path(text(&a[0])?, text(&a[1])?, &env(&a[2]))?.into())
        });
        answers::check("paths", "isCaseInsensitive", |a| {
            // Without an argument it is the platform of the recording, Linux.
            Ok(is_case_insensitive(a.first().and_then(Value::as_str).unwrap_or("linux")).into())
        });
        answers::check("paths", "expandHome", |a| Ok(expand_home(text(&a[0])?)?.into()));
        // ensureDir and writeFileAtomic were recorded in folders that are gone; the tests below try them.
        assert_eq!(undefined(), serde_json::json!({"$": "undefined"}));
    }

    #[test]
    fn home_and_data_volume() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(home_dir().unwrap(), home);
        assert_eq!(expand_home("~").unwrap(), home);
        assert_eq!(expand_home("~/a").unwrap(), format!("{home}/a"));
        assert_eq!(expand_home("/x").unwrap(), "/x");
        assert_eq!(expand_home("~x").unwrap(), "~x");
        assert_eq!(config_dir(&Env::new()).unwrap(), format!("{home}/.config/ksproxy"));
        assert_eq!(state_dir(&Env::new()).unwrap(), format!("{home}/.ksproxy"));
        assert_eq!(log_dir(&Env::new()).unwrap(), format!("{home}/.ksproxy/logs"));
        for (p, darwin) in [
            ("/System/Volumes/Data/Users/a", "/Users/a"),
            ("/System/Volumes/Data", "/"),
            ("/System/Volumes/Database", "/System/Volumes/Database"),
            ("/Users/a", "/Users/a"),
        ] {
            assert_eq!(drop_data_volume(p, "darwin"), darwin);
            assert_eq!(drop_data_volume(p, "linux"), p);
        }
    }

    #[test]
    fn a_state_folder_of_a_run_moves_the_session_only() {
        let env = Env::from([("KSPROXY_STATE_DIR".into(), "/s".into())]).with_state_folder("/t");
        assert_eq!(state_dir(&env).unwrap(), "/t");
        assert_eq!(socket_dir(&env).unwrap(), "/t/s");
        assert_eq!(root_state_dir(&env).unwrap(), "/s");
        assert_eq!(listen_dir(&env).unwrap(), "/s/listen");
        assert_eq!(with_project(&env, Some("shop")).state_folder(), Some("/t"));
    }

    #[test]
    fn a_socket_path_that_is_too_long_says_so() {
        let long = Env::from([("KSPROXY_STATE_DIR".into(), format!("/{}", "x".repeat(120)))]);
        assert!(socket_path("ssh", "web1", &long).unwrap_err().contains("too long"));
        assert!(
            ask_socket_path(&long)
                .unwrap_err()
                .ends_with("set KSPROXY_STATE_DIR to a shorter directory")
        );
        let mut in_project = long.clone();
        in_project.insert(PROJECT_KEY.into(), "shop".into());
        assert!(
            control_socket_path(&in_project)
                .unwrap_err()
                .ends_with("or use a shorter project name")
        );
    }

    fn folder(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("ksp-paths-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_str().unwrap().to_owned()
    }

    fn names(dir: &str) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    fn mode(file: &str) -> u32 {
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn ensure_dir_makes_the_folders_with_mode_0700() {
        let dir = folder("ensure") + "/a/b";
        ensure_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn ensure_dir_on_a_link_to_itself_says_eloop() {
        let dir = folder("loop");
        let link = format!("{dir}/self");
        std::os::unix::fs::symlink(&link, &link).unwrap();
        assert!(ensure_dir(&link).unwrap_err().starts_with("ELOOP: "));
        let gone = format!("{dir}/gone");
        std::os::unix::fs::symlink(format!("{dir}/none"), &gone).unwrap();
        assert!(ensure_dir(&gone).unwrap_err().starts_with("ENOENT: "));
    }

    // test/paths.test.js and test/paths-extra.test.js: writeFileAtomic
    #[test]
    fn write_file_atomic_replaces_and_leaves_no_temporary_file() {
        let dir = folder("write");
        let file = format!("{dir}/ok.txt");
        for text in ["one", "two"] {
            assert!(write_file_atomic(&file, text.as_bytes(), || true).unwrap());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
            assert_eq!(mode(&file), 0o600);
            assert_eq!(names(&dir), ["ok.txt"]);
        }
        let mut temporary = 0;
        let kept = write_file_atomic(&file, b"three", || {
            temporary = names(&dir).iter().filter(|n| n.ends_with(".tmp")).count();
            false
        });
        assert!(!kept.unwrap());
        assert_eq!(temporary, 1, "keep is asked once the temporary file is written");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(names(&dir), ["ok.txt"]);
        let missing = write_file_atomic(&format!("{dir}/missing/file.txt"), b"x", || true).unwrap_err();
        assert!(missing.starts_with("ENOENT"));
        assert_eq!(names(&dir), ["ok.txt"]);
    }

    #[test]
    fn the_name_of_a_project_has_a_rule() {
        for name in ["a", "shop_1-x", "default", &"a".repeat(24)] {
            assert!(is_project_name(name), "{name}");
        }
        for name in ["", "-a", "_a", "Shop", "a b", "a.b", "é", &"a".repeat(25)] {
            assert!(!is_project_name(name), "{name}");
        }
    }

    #[test]
    fn a_folder_or_file_that_cannot_be_made_says_which_step_failed() {
        let dir = folder("errors");
        std::os::unix::fs::symlink("/nonexistent/y", format!("{dir}/link")).unwrap();
        assert_eq!(
            ensure_dir(&format!("{dir}/link")).unwrap_err(),
            format!("ENOENT: no such file or directory, mkdir '{dir}/link'")
        );
        std::fs::write(format!("{dir}/file"), "").unwrap();
        assert_eq!(
            ensure_dir(&format!("{dir}/file")).unwrap_err(),
            format!("EEXIST: file already exists, mkdir '{dir}/file'")
        );
        let missing = write_file_atomic(&format!("{dir}/no/f"), b"x", || true).unwrap_err();
        assert!(
            missing.starts_with(&format!("ENOENT: no such file or directory, open '{dir}/no/f."))
                && missing.ends_with(".tmp'"),
            "{missing}"
        );
        std::fs::create_dir(format!("{dir}/folder")).unwrap();
        let renamed = write_file_atomic(&format!("{dir}/folder"), b"x", || true).unwrap_err();
        assert!(
            renamed.contains(", rename '") && renamed.ends_with(&format!("' -> '{dir}/folder'")),
            "{renamed}"
        );
    }

    // Node removes the temporary file after any failure. Where it cannot even look for it, that error is the one that
    // the write gives, in place of the first. The texts are those of Node 24 and 26.
    #[test]
    fn a_temporary_file_that_cannot_be_looked_for_gives_the_error() {
        let dir = folder("cleanup");
        std::fs::write(format!("{dir}/file"), "").unwrap();
        std::os::unix::fs::symlink("loop", format!("{dir}/loop")).unwrap();
        let said = |file: String, keep: &dyn Fn() -> bool, start: &str| {
            let error = write_file_atomic(&file, b"x", keep).unwrap_err();
            let start = format!("{start} '{file}.{}.", std::process::id());
            assert!(error.starts_with(&start) && error.ends_with(".tmp'"), "{file}: {error}");
        };
        let long = "n".repeat(250);
        for (file, start) in [
            (format!("{dir}/file/x"), "ENOTDIR: not a directory, lstat"),
            (format!("{dir}/file/y/x"), "ENOTDIR: not a directory, lstat"),
            (
                format!("{dir}/loop/x"),
                "ELOOP: too many symbolic links encountered, lstat",
            ),
            (format!("{dir}/{long}"), "ENAMETOOLONG: name too long, lstat"),
            (
                format!("{dir}/{}/x", "m".repeat(300)),
                "ENAMETOOLONG: name too long, lstat",
            ),
            // A temporary file that is not there is no error of its own: the first one stands.
            (format!("{dir}/none/x"), "ENOENT: no such file or directory, open"),
        ] {
            said(file, &|| true, start);
        }
        // The folder becomes a file once the temporary file is written, whether it is kept or not.
        for keep in [true, false] {
            let inner = format!("{dir}/swapped-{keep}");
            std::fs::create_dir(&inner).unwrap();
            let swap = || {
                std::fs::rename(&inner, format!("{inner}.moved")).unwrap();
                std::fs::write(&inner, "").unwrap();
                keep
            };
            said(format!("{inner}/x"), &swap, "ENOTDIR: not a directory, lstat");
        }
    }

    // What is there and cannot be removed: Node names no step. Only for a user whom a folder can refuse.
    #[test]
    fn a_temporary_file_that_cannot_be_removed_gives_the_error() {
        // SAFETY: geteuid only reads.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = folder("locked");
        for keep in [true, false] {
            let inner = format!("{dir}/{keep}");
            std::fs::create_dir(&inner).unwrap();
            let lock = || {
                std::fs::set_permissions(&inner, Permissions::from_mode(0o500)).unwrap();
                keep
            };
            let error = write_file_atomic(&format!("{inner}/x"), b"x", lock).unwrap_err();
            std::fs::set_permissions(&inner, Permissions::from_mode(0o700)).unwrap();
            let start = format!("EACCES, Permission denied: '{inner}/x.{}.", std::process::id());
            assert!(error.starts_with(&start) && error.ends_with(".tmp'"), "{keep}: {error}");
        }
    }

    #[test]
    fn random_bytes_are_of_the_asked_length_and_differ() {
        for length in [0, 1, 32, 256, 257, 1000] {
            assert_eq!(random_bytes(length).unwrap().len(), length);
        }
        assert_ne!(random_bytes(32).unwrap(), random_bytes(32).unwrap());
    }
}
