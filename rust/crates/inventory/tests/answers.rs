//! The recorded answers of the Node version (rust/answers/).

use ksp_base::answers::{self, Thrown};
use ksp_inventory::raw_inventory::{forward_items, places_of_forms, raw_items, repeated_key_problem};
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
