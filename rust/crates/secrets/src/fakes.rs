//! The stand-ins of the keychain programs for the tests (tests/cases/fake-*.sh). No test reaches the real keychain.

use crate::temp::Temp;
use ksp_base::Env;
use std::fs;

/// A bus that is not there: the stand-in of secret-tool asks for none.
pub const BUS: &str = "unix:path=/nowhere/bus";

/// An environment with both programs pointed at the stand-ins, which keep their items in `temp`, and with a state folder
/// there.
pub fn env(temp: &Temp, more: &[(&str, &str)]) -> Env {
    let script = |name: &str| format!("{}/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut env = Env::new();
    for (name, value) in [
        ("PATH", std::env::var("PATH").expect("a PATH")),
        ("KSPROXY_STATE_DIR", temp.join("state")),
        ("KSPROXY_SECURITY", script("fake-security.sh")),
        ("KSPROXY_SECRET_TOOL", script("fake-secret-tool.sh")),
        ("FAKE_KEYCHAIN", temp.path().to_owned()),
    ] {
        env.insert(name.to_owned(), value);
    }
    env.extend(
        more.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    env
}

/// One line for each call of a stand-in: `program|argument|...|=standard input`.
pub fn log(temp: &Temp) -> Vec<String> {
    let text = fs::read_to_string(temp.join("log")).unwrap_or_default();
    text.lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The items: the name `SERVICE ACCOUNT` and the text of each.
pub fn items(temp: &Temp) -> Vec<(String, String)> {
    let Ok(found) = fs::read_dir(temp.join("items")) else {
        return Vec::new();
    };
    found
        .map(|entry| {
            let entry = entry.expect("an item");
            let text = fs::read_to_string(entry.path()).expect("its text");
            (entry.file_name().into_string().expect("its name"), text)
        })
        .collect()
}
