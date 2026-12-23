//! The folders that are replaced in the output of a call, so that the agent does not see where they are.

use ksp_base::paths::{self, drop_data_volume};
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, js};
use serde_json::Value;

// The session targets; None where JavaScript throws as it reads `kind` of one.
fn targets_of(session: &Value) -> Option<&[Value]> {
    match session.get("targets") {
        None | Some(Value::Null) => Some(&[]),
        Some(Value::Array(list)) if !list.iter().any(Value::is_null) => Some(list),
        Some(_) => None,
    }
}

fn of_kind(targets: &[Value], key: &str) -> Vec<Object> {
    targets
        .iter()
        .filter_map(Value::as_object)
        .filter(|t| t.get("kind").is_some_and(|k| k == key))
        .cloned()
        .collect()
}

fn real(dir: &str) -> Option<String> {
    std::fs::canonicalize(dir).ok()?.to_str().map(str::to_owned)
}

// The spellings to hide with their labels, the longest first: the state folder, and the folders that the kinds give
// for their own targets, each as written and by its real path, each also without a leading /System/Volumes/Data.
fn folders(kinds: &Kinds, session: &Value, env: &Env, platform: &str) -> Option<Vec<(Vec<u16>, String)>> {
    let targets = targets_of(session)?;
    let mut hidden: Vec<(Vec<u16>, String)> = Vec::new();
    let mut hide = |dir: &str, label: &str| {
        for spelling in [Some(dir.to_owned()), real(dir)].into_iter().flatten() {
            for form in [spelling.clone(), drop_data_volume(&spelling, platform)] {
                let units: Vec<u16> = form.encode_utf16().collect();
                if units.len() > 1 {
                    hidden.push((units, label.to_owned()));
                }
            }
        }
    };
    hide(&paths::root_state_dir(env).ok()?, "<ksproxy>");
    for kind in kinds.iter() {
        for (dir, label) in kind.scrub_dirs(&of_kind(targets, kind.names().key)) {
            hide(&dir, &label);
        }
    }
    hidden.sort_by_key(|(units, _)| std::cmp::Reverse(units.len()));
    Some(hidden)
}

// A unit as a regular expression with the flag i and without u compares it: its upper case when that is one unit,
// unless that would make a character from 128 up into one below 128.
fn fold(unit: u16) -> u16 {
    let Some(c) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let upper: Vec<u16> = js::upper(c.encode_utf8(&mut [0; 4])).encode_utf16().collect();
    match upper[..] {
        [one] if !(unit >= 128 && one < 128) => one,
        _ => unit,
    }
}

fn folded(units: &[u16], insensitive: bool) -> Vec<u16> {
    if insensitive {
        units.iter().map(|&u| fold(u)).collect()
    } else {
        units.to_vec()
    }
}

fn is_word_unit(unit: u16) -> bool {
    u8::try_from(unit).is_ok_and(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Each place where a folder stands that no letter, digit or "_" follows, as its label: of the folders that fit at one
// place, the first of the list.
fn replace(text: &str, hidden: &[(Vec<u16>, String)], insensitive: bool) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let seen = folded(&units, insensitive);
    let needles: Vec<Vec<u16>> = hidden.iter().map(|(dir, _)| folded(dir, insensitive)).collect();
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    let mut at = 0;
    while let Some(&unit) = units.get(at) {
        let found = needles.iter().zip(hidden).find(|(needle, _)| {
            seen.get(at..).is_some_and(|rest| rest.starts_with(needle))
                && !units.get(at + needle.len()).copied().is_some_and(is_word_unit)
        });
        match found {
            Some((needle, (_, label))) => {
                out.extend(label.encode_utf16());
                at += needle.len();
            }
            None => {
                out.push(unit);
                at += 1;
            }
        }
    }
    String::from_utf16_lossy(&out)
}

/// The text with the folders of ksproxy and of the targets replaced by their labels. None where the JavaScript
/// throws, on a session that was edited.
pub fn scrub_output(
    kinds: &Kinds,
    text: &str,
    session: &Value,
    env: &Env,
    insensitive: bool,
    platform: &str,
) -> Option<String> {
    let hidden = folders(kinds, session, env, platform)?;
    let targets = targets_of(session)?;
    let mut out = if hidden.is_empty() {
        text.to_owned()
    } else {
        replace(text, &hidden, insensitive)
    };
    for kind in kinds.iter() {
        out = kind.scrub_text(out, &of_kind(targets, kind.names().key));
    }
    Some(out)
}

/// The text without its last piece when that piece is a proper start of a folder that `scrub_output` replaces: what
/// is left of a path that the end of a stream cut. Used on a stream that did not end on its own.
pub fn drop_cut_folder(
    kinds: &Kinds,
    text: &str,
    session: &Value,
    env: &Env,
    insensitive: bool,
    platform: &str,
) -> Option<String> {
    let values: Vec<Vec<u16>> = folders(kinds, session, env, platform)?
        .into_iter()
        .map(|(units, _)| units)
        .collect();
    let units: Vec<u16> = text.encode_utf16().collect();
    let longest = values.iter().map(Vec::len).max().unwrap_or(0);
    let needles: Vec<Vec<u16>> = values.iter().map(|v| folded(v, insensitive)).collect();
    let mut end = units.len();
    while end > 0 && units.get(end - 1) == Some(&0xfffd) {
        end -= 1;
    }
    for at in (end + 1).saturating_sub(longest)..end {
        let piece = folded(units.get(at..end)?, insensitive);
        if needles.iter().any(|v| v.len() > piece.len() && v.starts_with(&piece)) {
            return Some(String::from_utf16_lossy(units.get(..at)?));
        }
    }
    Some(text.to_owned())
}
