//! src/raw-inventory.js: what is read of an inventory file before it is checked, the items of its lists and whether a
//! key stands twice. The only reader of a raw inventory: nothing here fails, whatever the JSON holds.

use ksp_base::json_place::repeated_key;
use ksp_base::text::clip;
use serde_json::Value;

// The most characters of a key in a message.
const MAX_KEY: usize = 64;

/// The places of a file where the two forms have their kinds: the top level and "targets" (`placesOfForms`). The second
/// is left out when the file has no "targets".
pub fn places_of_forms(raw: &Value) -> Vec<&Value> {
    std::iter::once(raw).chain(raw.get("targets")).collect()
}

// The top level and every value directly in it, so that the kinds are found under a misspelled "targets" too.
fn places(raw: &Value) -> impl Iterator<Item = &Value> {
    std::iter::once(raw).chain(raw.as_object().into_iter().flat_map(|object| object.values()))
}

// The "portforwards" of each of those places, also one under "targets", which is not valid.
fn forward_places(raw: &Value) -> impl Iterator<Item = &Value> {
    places(raw).filter_map(|place| place.get("portforwards"))
}

// Every place where a file may hold a list, each once.
fn every_place(raw: &Value) -> Vec<&Value> {
    let mut all: Vec<&Value> = places(raw).collect();
    for place in forward_places(raw) {
        if !all.iter().any(|known| std::ptr::eq(*known, place)) {
            all.push(place);
        }
    }
    all
}

// The items of the list that each of the places has under `key`, whatever they are.
fn items<'a>(places: impl IntoIterator<Item = &'a Value>, key: &str) -> Vec<&'a Value> {
    let lists = places
        .into_iter()
        .filter_map(|place| place.as_object()?.get(key)?.as_array());
    lists.flatten().collect()
}

/// The items that a file has under `key`, the key of a kind or `extraCaFiles`, at every place where it may hold a list,
/// the top level first (`rawItems`): the file may mix the two forms, misspell "targets" or put "portforwards" into it,
/// and what it names must still be kept from the targets of other projects.
pub fn raw_items<'a>(raw: &'a Value, key: &str) -> Vec<&'a Value> {
    if !raw.is_object() {
        return Vec::new();
    }
    items(every_place(raw), key)
}

/// `raw_items` at the places of the two forms alone, which holds no port forward: what the web page shows.
pub fn raw_items_of_forms<'a>(raw: &'a Value, key: &str) -> Vec<&'a Value> {
    if !raw.is_object() {
        return Vec::new();
    }
    items(places_of_forms(raw), key)
}

/// The items of the lists of the port forwards of the kind `key`, wherever "portforwards" stands (`forwardItems`).
pub fn forward_items<'a>(raw: &'a Value, key: &str) -> Vec<&'a Value> {
    if !raw.is_object() {
        return Vec::new();
    }
    items(forward_places(raw), key)
}

/// What is wrong with the text of an inventory file, valid JSON, in which a key stands twice at the top level or directly
/// in "targets" or "portforwards", or None. JSON keeps the last of two equal keys and says nothing, so what the first
/// held would be gone without a message. The text names the key and the place of the second, and no value.
pub fn repeated_key_problem(text: &str) -> Option<String> {
    let found = repeated_key(text, &["targets", "portforwards"])?;
    let within = found
        .parent
        .map_or_else(String::new, |parent| format!(" in \"{parent}\""));
    Some(format!(
        "\"{}\" is written twice{within}, again at line {}, column {}: put both into one",
        clip(&found.key, MAX_KEY),
        found.place.line,
        found.place.column
    ))
}

#[cfg(test)]
mod tests;
