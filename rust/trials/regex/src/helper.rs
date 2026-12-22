//! The helper process: the program starts itself with KSPROXY_PART=match, sends pattern and texts, and kills it when an
//! answer takes longer than the limit. A thread cannot be ended; a process can.
use crate::engine;
#[cfg(not(feature = "quickjs"))]
use crate::engine::Rule;
use std::io::{BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// After this many slow answers of one pattern in one block, the rest of the block is skipped.
const MOST_SLOW: usize = 6;

fn read_number(from: &mut impl Read) -> Option<u32> {
    let mut four = [0; 4];
    from.read_exact(&mut four).ok()?;
    Some(u32::from_le_bytes(four))
}

fn read_text(from: &mut impl Read) -> Option<Vec<u16>> {
    let mut bytes = vec![0; read_number(from)? as usize * 2];
    from.read_exact(&mut bytes).ok()?;
    Some(
        bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect(),
    )
}

fn put_text(to: &mut Vec<u8>, text: &[u16]) {
    to.extend((text.len() as u32).to_le_bytes());
    to.extend(text.iter().flat_map(|u| u.to_le_bytes()));
}

/// The compiler of regress calls itself for each group and each alternative, so the helper works on a large stack; only
/// the part that is used takes memory.
pub fn serve_on_large_stack() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(serve)
        .unwrap()
        .join()
        .unwrap();
}

/// The helper itself: a pattern, a count, the texts; one number back for whether it compiles, and one for each text.
fn serve() {
    let mut from = BufReader::new(std::io::stdin().lock());
    let mut to = std::io::stdout().lock();
    while let Some(source) = read_text(&mut from) {
        let count = read_number(&mut from).unwrap();
        let texts: Vec<_> = (0..count).map(|_| read_text(&mut from).unwrap()).collect();
        #[cfg(not(feature = "quickjs"))]
        let (compiled, answer) = {
            let rule = Rule::read(&source);
            (rule.is_ok(), move |text: &[u16]| {
                engine::answer(rule.as_ref(), text)
            })
        };
        #[cfg(feature = "quickjs")]
        let (compiled, answer) = {
            let rule = crate::quickjs::Rule::read(&source);
            (rule.is_ok(), move |text: &[u16]| match &rule {
                Err(_) => engine::NONE,
                // No kill: the engine ends the match itself. The parent still kills it a little later.
                Ok(rule) => match rule.within(text, std::time::Duration::from_millis(95)) {
                    Err(()) => engine::SLOW,
                    Ok(None) => engine::NO,
                    Ok(Some(places)) => engine::matched(places.into_iter().map(|n| n as u32)),
                },
            })
        };
        let mut send = |n: u32| {
            to.write_all(&n.to_le_bytes())
                .and_then(|()| to.flush())
                .is_ok()
        };
        if !send(compiled as u32) || !texts.iter().all(|text| send(answer(text))) {
            return;
        }
    }
}

struct Running {
    child: Child,
    input: ChildStdin,
    answers: Receiver<u32>,
}

pub struct Helper {
    running: Option<Running>,
    limit: Duration,
    pub starts: usize,
}

impl Helper {
    pub fn new(limit: Duration) -> Helper {
        Helper {
            running: None,
            limit,
            starts: 0,
        }
    }

    fn start(&mut self) -> &mut Running {
        if self.running.is_none() {
            self.starts += 1;
            let mut child = Command::new(std::env::current_exe().unwrap())
                .env("KSPROXY_PART", "match")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let input = child.stdin.take().unwrap();
            let mut output = BufReader::new(child.stdout.take().unwrap());
            let (sender, answers) = channel();
            std::thread::spawn(move || {
                while read_number(&mut output).is_some_and(|n| sender.send(n).is_ok()) {}
            });
            self.running = Some(Running {
                child,
                input,
                answers,
            });
        }
        self.running.as_mut().unwrap()
    }

    pub fn stop(&mut self) {
        if let Some(mut old) = self.running.take() {
            let _ = old.child.kill();
            let _ = old.child.wait();
        }
    }

    /// Whether the pattern compiles (2: the helper gave no answer to that), and the answer for each text.
    pub fn many(&mut self, pattern: &[u16], texts: &[Vec<u16>]) -> (u8, Vec<u32>) {
        let limit = self.limit;
        let mut answers = Vec::with_capacity(texts.len());
        let mut compiled = 2;
        let mut slow = 0;
        while answers.len() < texts.len() || compiled == 2 {
            let mut message = Vec::new();
            put_text(&mut message, pattern);
            message.extend(((texts.len() - answers.len()) as u32).to_le_bytes());
            texts[answers.len()..]
                .iter()
                .for_each(|text| put_text(&mut message, text));
            let running = self.start();
            let sent = running.input.write_all(&message);
            match running
                .answers
                .recv_timeout(limit)
                .ok()
                .filter(|_| sent.is_ok())
            {
                Some(n) => compiled = n as u8,
                // A compile that is too slow, or that ended the helper.
                None => {
                    self.stop();
                    answers.resize(texts.len(), engine::SLOW);
                    return (2, answers);
                }
            }
            while answers.len() < texts.len() {
                match self.running.as_ref().unwrap().answers.recv_timeout(limit) {
                    Ok(n) => answers.push(n),
                    Err(_) => {
                        self.stop();
                        answers.push(engine::SLOW);
                        slow += 1;
                        if slow == MOST_SLOW {
                            answers.resize(texts.len(), engine::SKIPPED);
                        }
                        break;
                    }
                }
            }
        }
        (compiled, answers)
    }

    pub fn one(&mut self, pattern: &[u16], text: &[u16]) -> u32 {
        self.many(pattern, &[text.to_vec()]).1[0]
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}
