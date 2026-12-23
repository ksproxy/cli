//! src/web/fields.js: what the web page, and the box of a target on the full screen, show of a target.

use ksp_base::Object;

/// A target as `fields_of` reads it: the `item` of src/web/data.js, without what these two do not read.
#[derive(Clone)]
pub struct Item {
    /// The key of the kind.
    pub kind: String,
    /// The validated target; None for an entry of a file that is not valid.
    pub target: Option<Object>,
    /// The entry as the file has it, when `target` is None.
    pub raw: Option<Object>,
    /// The name of the port forward that the target uses.
    pub forward: Option<String>,
}

/// One row of `fieldsOf`: a text, or `set`.
pub struct Field {
    pub name: String,
    pub value: String,
}

/// The rules of a target, each one whole as a line.
pub struct RuleLines {
    pub allow: Vec<String>,
    pub block: Vec<String>,
}

pub fn fields_of(item: &Item) -> Vec<Field> {
    todo!()
}

/// None for an entry of a file that is not valid.
pub fn rules_of(item: &Item) -> Option<RuleLines> {
    todo!()
}
