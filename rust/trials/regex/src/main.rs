//! Trial 0b: do regex(...) rules answer in Rust as in Node? See RESULT.md.
mod engine;
mod helper;
#[cfg(feature = "quickjs")]
mod quickjs;

use engine::Rule;
use helper::Helper;
use std::io::Write;
use std::time::{Duration, Instant};

pub const LIMIT: Duration = Duration::from_millis(100);

/// Reads the job files of tools/jobs.mjs: little-endian u32 counts, and texts as UTF-16 units.
struct Reader(Vec<u8>, usize);

impl Reader {
    fn done(&self) -> bool {
        self.1 >= self.0.len()
    }
    fn number(&mut self) -> usize {
        let at = self.1;
        self.1 += 4;
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap()) as usize
    }
    fn text(&mut self) -> Vec<u16> {
        let (len, at) = (self.number(), self.1);
        self.1 += len * 2;
        self.0[at..self.1]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect()
    }
    fn texts(&mut self) -> Vec<Vec<u16>> {
        (0..self.number()).map(|_| self.text()).collect()
    }
}

/// compare JOBS RESULTS: every pattern of a block with every text of it, through the helper.
fn compare(jobs: &str, results: &str, limit: Duration) {
    let mut jobs = Reader(std::fs::read(jobs).unwrap(), 0);
    let mut out = std::io::BufWriter::new(std::fs::File::create(results).unwrap());
    let mut helper = Helper::new(limit);
    while !jobs.done() {
        let (patterns, texts) = (jobs.texts(), jobs.texts());
        for pattern in &patterns {
            let (compiled, answers) = helper.many(pattern, &texts);
            out.write_all(&[compiled]).unwrap();
            for answer in answers {
                out.write_all(&answer.to_le_bytes()).unwrap();
            }
        }
    }
    out.flush().unwrap();
    eprintln!("helper started {} times", helper.starts);
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn median(mut times: Vec<Duration>) -> (Duration, Duration, Duration) {
    times.sort();
    (
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times[times.len() - 1],
    )
}

/// time: what a match, a refusal and the match after it cost through the helper.
fn time() {
    let mut helper = Helper::new(LIMIT);
    let (pattern, text) = (
        units("systemctl (status|restart) [a-z-]+"),
        units("systemctl restart nginx"),
    );
    let mut row = |name: &str, n: usize, work: &mut dyn FnMut(&mut Helper)| {
        let times = (0..n)
            .map(|_| {
                let at = Instant::now();
                work(&mut helper);
                at.elapsed()
            })
            .collect();
        let (mid, high, most) = median(times);
        println!("{name}: median {mid:?}, 99% {high:?}, most {most:?} ({n} times)");
    };
    row(
        "one match in this process, compiled each time",
        20000,
        &mut |_| {
            assert!(engine::answer(Rule::read(&pattern).as_ref(), &text) >= engine::MATCH);
        },
    );
    row("one match through the helper", 20000, &mut |h| {
        assert!(h.one(&pattern, &text) >= engine::MATCH)
    });
    row("a new helper with its first match", 200, &mut |h| {
        h.stop();
        assert!(h.one(&pattern, &text) >= engine::MATCH);
    });
    let mut long = vec![97u16; 999];
    long.push(33);
    for slow in ["(a+)+$", "(a*)*b", "(a|a)*b", "(?:a{1,1000}){1,1000}b"] {
        let source = units(slow);
        row(&format!("refusal of {slow}"), 20, &mut |h| {
            assert_eq!(h.one(&source, &long), engine::SLOW)
        });
        row(&format!("the match after {slow}"), 1, &mut |h| {
            assert!(h.one(&pattern, &text) >= engine::MATCH)
        });
        row(&format!("the next one after {slow}"), 1, &mut |h| {
            assert!(h.one(&pattern, &text) >= engine::MATCH)
        });
    }
}

/// steps: the same with a limit inside the engine, in this process. Needs the changed regress.
#[cfg(feature = "steps")]
fn steps() {
    let (pattern, text) = (
        units("systemctl (status|restart) [a-z-]+"),
        units("systemctl restart nginx"),
    );
    let quick = Rule::read(&pattern).unwrap();
    let mut long = vec![97u16; 999];
    long.push(33);
    for slow in [
        "(a+)+$",
        "(a*)*b",
        "(a|a)*b",
        "(?:a{1,1000}){1,1000}b",
        "(.*)*\\1b",
        "(?=(a+)+$)a",
    ] {
        let rule = Rule::read(&units(slow)).unwrap();
        for (name, count, until) in [
            ("time", u64::MAX, Some(LIMIT)),
            ("steps", 5_000_000 & !0xfff, None),
        ] {
            let (mid, _, most) = median(
                (0..20)
                    .map(|_| {
                        let at = Instant::now();
                        assert!(rule.within(&long, count, until.map(|d| at + d)).is_err());
                        at.elapsed()
                    })
                    .collect(),
            );
            println!("refusal of {slow} by {name}: median {mid:?}, most {most:?}");
        }
        assert!(matches!(
            quick.within(&text, u64::MAX, Some(Instant::now() + LIMIT)),
            Ok(Some(_))
        ));
    }
    let times = (0..20000)
        .map(|_| {
            let at = Instant::now();
            let rule = Rule::read(&pattern).unwrap();
            assert!(matches!(
                rule.within(&text, u64::MAX, Some(at + LIMIT)),
                Ok(Some(_))
            ));
            at.elapsed()
        })
        .collect();
    println!(
        "one match with a limit in this process, compiled each time: {:?} (median, 99%, most)",
        median(times)
    );
}

/// pike N: the other backend of regress, which works on UTF-8 only, on (a+)+$ and N characters.
fn pike(count: usize) {
    use regress::backends::{PikeVMExecutor, find};
    let re = regress::Regex::new("^(?:(a+)+$)$").unwrap();
    let text = format!("{}!", "a".repeat(count));
    let at = Instant::now();
    let found = find::<PikeVMExecutor>(&re, &text, 0).next();
    println!(
        "pikevm, (a+)+$ on {count} characters: {:?} in {:?}",
        found.map(|m| m.range()),
        at.elapsed()
    );
}

/// errors FILE: the text of regress for each pattern of the file, one on each line.
fn errors(file: &str) {
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let text = Rule::read(&units(line))
            .err()
            .unwrap_or_else(|| "(compiles)".into());
        println!("{line}\t{text}");
    }
}

/// folds RESULTS FROM TO FORM: for each unit of FROM..TO in place of the X of FORM, a hash of the units it matches.
fn folds(results: &str, from: u32, to: u32, form: &str) {
    let all: Vec<u16> = (0..=0xffff).collect();
    let mut out = Vec::new();
    for unit in from..to {
        let source = units(&form.replace('X', &format!("\\u{unit:04x}")));
        out.extend(engine::found(&source, &all).to_le_bytes());
    }
    std::fs::write(results, out).unwrap();
}

/// lasts PATTERN TEXT: how many milliseconds a match takes with no limit, the median of 5.
fn lasts(pattern: &str, text: &str) {
    let (pattern, text) = (units(pattern), units(text));
    #[cfg(feature = "quickjs")]
    let rule = quickjs::Rule::read(&pattern).unwrap();
    #[cfg(not(feature = "quickjs"))]
    let rule = Rule::read(&pattern).unwrap();
    let times = (0..5)
        .map(|_| {
            let at = Instant::now();
            #[cfg(feature = "quickjs")]
            rule.within(&text, Duration::from_secs(60)).unwrap();
            #[cfg(not(feature = "quickjs"))]
            rule.groups(&text);
            at.elapsed()
        })
        .collect();
    println!("{:.1}", median(times).0.as_secs_f64() * 1000.0);
}

/// one PATTERN TEXT: one answer, with the groups.
fn one(pattern: &str, text: &str) {
    match Rule::read(&units(pattern)) {
        Err(text) => println!("does not compile: {text}"),
        Ok(rule) => println!("{:?}", rule.groups(&units(text))),
    }
}

fn main() {
    // The proposal of the plan: the program starts itself as the helper.
    if std::env::var("KSPROXY_PART").as_deref() == Ok("match") {
        return helper::serve_on_large_stack();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["compare", jobs, results] => compare(jobs, results, LIMIT),
        ["compare", jobs, results, ms] => {
            compare(jobs, results, Duration::from_millis(ms.parse().unwrap()))
        }
        ["time"] => time(),
        #[cfg(feature = "steps")]
        ["steps"] => steps(),
        ["pike", count] => pike(count.parse().unwrap()),
        ["errors", file] => errors(file),
        ["folds", results, from, to, form] => {
            folds(results, from.parse().unwrap(), to.parse().unwrap(), form)
        }
        ["lasts", pattern, text] => lasts(pattern, text),
        ["one", pattern, text] => one(pattern, text),
        _ => panic!("compare, time, errors, folds, one"),
    }
}
