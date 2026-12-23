//! The recorded answers of the Node version (rust/answers/).

use ksp_base::answers::{self, Thrown};
use ksp_base::js;
use ksp_inventory::portforward::{cluster_to, hide_route, route_said};
use ksp_inventory::raw_inventory::{forward_items, places_of_forms, raw_items, repeated_key_problem};
use ksp_inventory::select::{State, parse_number_selection, reduce_key};
use serde_json::Value;

fn text(value: &Value) -> Result<&str, Thrown> {
    value.as_str().ok_or_else(|| "not text".into())
}

fn list(items: Vec<&Value>) -> Value {
    Value::Array(items.into_iter().cloned().collect())
}

#[test]
fn raw_inventory() {
    answers::check("raw-inventory", "rawItems", |a| {
        Ok(list(raw_items(&a[0], text(&a[1])?)))
    });
    answers::check("raw-inventory", "forwardItems", |a| {
        Ok(list(forward_items(&a[0], text(&a[1])?)))
    });
    answers::check("raw-inventory", "placesOfForms", |a| {
        let mut places: Vec<Value> = places_of_forms(&a[0]).into_iter().cloned().collect();
        if places.len() < 2 {
            places.push(answers::undefined());
        }
        Ok(places.into())
    });
    answers::check("raw-inventory", "repeatedKeyProblem", |a| {
        Ok(repeated_key_problem(text(&a[0])?).map_or(Value::Null, Value::from))
    });
}

#[test]
fn select() {
    answers::check("select", "parseNumberSelection", |a| {
        let count = a[1].as_u64().ok_or("no count")?;
        let picked = parse_number_selection(text(&a[0])?, usize::try_from(count).map_err(|_| "too many")?)?;
        Ok(picked.into())
    });
    answers::check("select", "reduceKey", |a| {
        let number = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or_default();
        let given = &a[0];
        let state = State {
            cursor: number(&given["cursor"]),
            selected: given["selected"].as_array().into_iter().flatten().map(number).collect(),
            count: number(&given["count"]),
            done: given["done"] == true,
            cancelled: given["cancelled"] == true,
        };
        let next = reduce_key(&state, text(&a[1])?);
        let mut out = given.clone();
        out["cursor"] = next.cursor.into();
        out["selected"] = next.selected.into();
        out["done"] = next.done.into();
        out["cancelled"] = next.cancelled.into();
        Ok(out)
    });
}

#[test]
fn portforward() {
    answers::check("portforward", "hideRoute", |a| {
        Ok(hide_route(&js::to_text(&a[0])).into())
    });
    answers::check("portforward", "routeSaid", |a| {
        let route = a[0].as_object().ok_or("no route")?;
        Ok(route_said(route, text(&a[1])?).into())
    });
    answers::check("portforward", "clusterTo", |a| {
        let place = cluster_to(&a[0]).map_err(Thrown::from)?;
        Ok(place.to_object().into())
    });
    answers::check("portforward", "clusterHost", |a| {
        Ok(format!("{}{}", ksp_base::checks::CLUSTER_HOST, text(&a[0])?).into())
    });
}
