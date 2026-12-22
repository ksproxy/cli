//! Another maintained engine behind the same questions: QuickJS (C) through rquickjs, with its own way to stop.
use rquickjs::{Array, Context, Function, Runtime};
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    static ENGINE: (Runtime, Context) = {
        let runtime = Runtime::new().unwrap();
        runtime.set_max_stack_size(0);
        runtime.set_interrupt_handler(Some(Box::new(|| UNTIL.get().is_some_and(|at| Instant::now() >= at))));
        let context = Context::full(&runtime).unwrap();
        context.with(|js| js.eval::<(), _>(SOURCE).unwrap());
        (runtime, context)
    };
}

const SOURCE: &str = r#"
globalThis.text = (units) => { let s = ''; for (const u of units) s += String.fromCharCode(u); return s; };
globalThis.read = (units) => { const p = text(units); try { RegExp(p); RegExp(`^(?:${p})$`); return ''; } catch (e) { return e.message; } };
globalThis.find = (units, t) => {
  const m = RegExp(`^(?:${text(units)})$`, 'd').exec(text(t));
  return m === null ? [] : m.indices.flatMap((x) => x ?? [-1, -1]);
};
"#;

pub struct Rule(Vec<u16>);

impl Rule {
    pub fn read(source: &[u16]) -> Result<Rule, String> {
        UNTIL.set(None);
        let text: String = ENGINE.with(|(_, context)| {
            context.with(|js| {
                js.globals()
                    .get::<_, Function>("read")
                    .unwrap()
                    .call((source.to_vec(),))
                    .unwrap()
            })
        });
        if text.is_empty() {
            Ok(Rule(source.to_vec()))
        } else {
            Err(text)
        }
    }

    /// Err when the limit came first, or the engine gave up in another way.
    pub fn within(&self, text: &[u16], limit: Duration) -> Result<Option<Vec<i32>>, ()> {
        UNTIL.set(Some(Instant::now() + limit));
        ENGINE.with(|(_, context)| {
            context.with(|js| {
                let find: Function = js.globals().get("find").unwrap();
                let found: Array = find
                    .call((self.0.clone(), text.to_vec()))
                    .map_err(|_| drop(js.catch()))?;
                let places: Vec<i32> = found.iter().map(|n| n.unwrap()).collect();
                Ok(if places.is_empty() {
                    None
                } else {
                    Some(places)
                })
            })
        })
    }
}
