//! src/self.js and the variable of src/entry.js: ksproxy starts itself as a part of itself (the ssh password helper,
//! the page of `ksproxy start --view`), and `KSPROXY_PART` names that part.

use crate::Env;

/// The variable that names the part of ksproxy that a process is.
pub const PART_VARIABLE: &str = "KSPROXY_PART";

/// A part that a process of ksproxy can be in place of the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Page,
    Askpass,
}

impl Part {
    /// The value of the variable.
    pub fn value(self) -> &'static str {
        match self {
            Part::Page => "page",
            Part::Askpass => "askpass",
        }
    }
}

/// The part that this process is, taken out of `env` so that no process started from it gets the variable. None is the
/// command line.
pub fn take_part(env: &mut Env) -> Option<Part> {
    let value = env.remove(PART_VARIABLE)?;
    [Part::Page, Part::Askpass]
        .into_iter()
        .find(|part| part.value() == value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(part: Option<&str>) -> Env {
        let mut env = Env::from([("HOME".into(), "/h".into())]);
        env.extend(part.map(|p| (PART_VARIABLE.into(), p.into())));
        env
    }

    // test/self.test.js: runEntry inside a program file
    #[test]
    fn the_part_is_taken_out_of_env() {
        for (value, part) in [
            (Some("page"), Some(Part::Page)),
            (Some("askpass"), Some(Part::Askpass)),
            (Some("other"), None),
            (Some(""), None),
            (None, None),
        ] {
            let mut given = env(value);
            assert_eq!(take_part(&mut given), part, "{value:?}");
            assert_eq!(given, env(None));
        }
        assert_eq!([Part::Page.value(), Part::Askpass.value()], ["page", "askpass"]);
    }
}
