//! The recorded answers of the Node version for src/kinds/redis/words.js.

use ksp_base::allowlist::Refusal;
use ksp_base::answers::{self, Thrown};
use ksp_data::redis::words;
use serde_json::{Value, json};

mod common;
use common::{flags, text, texts};

fn refusal(found: Option<Refusal>) -> Value {
    let Some(found) = found else { return Value::Null };
    let mut out = json!({ "reason": found.reason, "short": found.short });
    if let Some(needs) = found.needs {
        out["needs"] = needs.into();
    }
    out
}

const WORDS: &str = "kinds.redis.words";

#[test]
fn words_answer_as_node() {
    answers::check(WORDS, "readCommand", |a| match words::read_command(&a[0]) {
        Ok(words) => Ok(json!(words)),
        Err(error) => Err(Thrown::with_short(error.message, error.short)),
    });
    answers::check(WORDS, "normalizeWords", |a| {
        Ok(json!(words::normalize_words(&texts(&a[0]))))
    });
    answers::check(WORDS, "wordsRefusal", |a| {
        let named = a.get(1).map(flags).unwrap_or_default();
        Ok(refusal(words::words_refusal(&texts(&a[0]), &named)))
    });
    answers::check(WORDS, "fixedRefusal", |a| {
        let named = a.get(1).map(flags).unwrap_or_default();
        Ok(refusal(words::fixed_refusal(&texts(&a[0]), &named)))
    });
    answers::check(WORDS, "commandRefusal", |a| {
        let named = a.get(2).map(flags).unwrap_or_default();
        Ok(refusal(words::command_refusal(&texts(&a[0]), &texts(&a[1]), &named)))
    });
    answers::check(WORDS, "matchCommandNamed", |a| {
        let way = a.get(2).and_then(Value::as_u64).unwrap_or(0);
        let way = usize::try_from(way).unwrap_or(usize::MAX);
        Ok(json!(words::match_command_named(&texts(&a[0]), text(&a[1]), way)))
    });
    answers::check(WORDS, "regexRuleCase", |a| {
        Ok(words::regex_rule_case(text(&a[0])).into())
    });
    answers::check(WORDS, "regexRuleWord", |a| {
        Ok(json!(words::regex_rule_word(text(&a[0]))))
    });
}
