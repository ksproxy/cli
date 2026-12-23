//! One call of the document reader of mongodb, the arguments as the JavaScript gets them.

use crate::common::{text, texts};
use ksp_base::answers::{self, Thrown};
use ksp_base::js;
use ksp_data::mongodb::document::{self, Judged};
use serde_json::{Value, json};

fn or_undefined(value: Option<Value>) -> Value {
    value.unwrap_or_else(answers::undefined)
}

fn judged_json(judged: &Judged) -> Value {
    json!({
        "words": judged.words,
        "name": judged.name,
        "at": judged.at,
        "view": or_undefined(judged.view.clone().map(Value::from)),
        "viewOfCreate": judged.view_of_create,
        "write": judged.write,
        "keys": judged.keys,
        "stages": judged.stages,
        "join": or_undefined(judged.join.clone().map(Value::from)),
        "joins": judged.join.is_some(),
    })
}

fn judged_of(value: &Value) -> Judged {
    let some = |key: &str| value[key].as_str().map(str::to_owned);
    Judged {
        words: texts(&value["words"]),
        name: some("name").unwrap_or_default(),
        at: usize::from(value["at"] == 1),
        view: some("view"),
        view_of_create: value["viewOfCreate"] == true,
        write: value["write"] == true,
        keys: texts(&value["keys"]),
        stages: texts(&value["stages"]),
        join: some("join"),
    }
}

/// A field that is `undefined` is one that the object does not have: JSON has no such value.
fn defined(value: &Value) -> Value {
    match value.as_object() {
        Some(object) => {
            let mut object = object.clone();
            object.retain(|_, value| !answers::is_undefined(value));
            object.into()
        }
        None => value.clone(),
    }
}

/// A function of document.js; `a` is changed where the JavaScript changes its argument.
pub fn document_call(function: &str, a: &mut [Value]) -> Result<Value, Thrown> {
    let first = a.first().cloned().unwrap_or(Value::Null);
    let second = a.get(1).cloned().unwrap_or(Value::Null);
    let thrown = |e: ksp_base::allowlist::AllowError| Thrown::with_short(e.message, e.short);
    Ok(match function {
        // A value that no JSON holds (a bigint, NaN, a function) is a marked object in the recording. No call can bring
        // one here.
        "readCommand"
            if !answers::is_undefined(&first["command"]) && js::stringify(&first["command"]).contains("\"$\":\"") =>
        {
            return Err(Thrown::with_short(
                "the command holds a value that is not JSON",
                "not JSON",
            ));
        }
        "readCommand" => document::read_command(&defined(&first)).map_err(thrown)?,
        "judgeCommand" => judged_json(&document::judge_command(&first).map_err(thrown)?),
        "closedRefusal" => {
            let named: Vec<bool> = a[2].as_array().into_iter().flatten().map(|v| v == true).collect();
            let refused = document::closed_refusal(
                &judged_of(&first),
                js::is_truthy(&second["writes"]),
                second["joins"] == true,
                &named,
                &texts(&a[3]),
            );
            refused.map_or(Value::Null, |r| {
                let mut out = json!({ "reason": r.reason, "short": r.short });
                if let Some(needs) = r.needs {
                    out["needs"] = needs.into();
                }
                out
            })
        }
        "boundCommand" => {
            document::bound_command(&mut a[0], second.as_u64().unwrap_or(0));
            a[0].clone()
        }
        "passwordParts" => json!(document::password_parts(text(&first))),
        "uriPieces" => document::uri_pieces(text(&first)).map_or(Value::Null, |p| {
            json!({
                "scheme": p.scheme, "auth": p.auth, "hosts": p.hosts, "path": p.path, "query": p.query,
                "fragment": p.fragment,
            })
        }),
        "serviceAddress" => match document::service_address(text(&first)) {
            Ok(address) => address.into(),
            Err(error) => json!({ "error": error }),
        },
        "throughTunnel" => document::through_tunnel(text(&first), text(&second))
            .ok_or("no scheme")?
            .into(),
        other => return Err(format!("no such call: {other}").into()),
    })
}
