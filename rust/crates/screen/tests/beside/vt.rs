//! A terminal that shows what a program writes: the codes that `start` and its screen use, with the colours of each cell.

#[derive(Clone, Default, PartialEq)]
struct Cell {
    sign: Option<char>,
    // The codes of SGR since the last reset.
    look: String,
}

type Rows = Vec<Vec<Cell>>;

pub struct Vt {
    pub columns: usize,
    pub rows: usize,
    normal: Rows,
    full: Rows,
    /// What scrolled off the top of the normal screen.
    scrolled: Rows,
    pub alternate: bool,
    pub cursor_shown: bool,
    pub wrap: bool,
    pub paste: bool,
    /// Codes that this model does not know.
    pub unknown: Vec<String>,
    look: String,
    at: (usize, usize),
    saved: (usize, usize),
}

fn blank(columns: usize, rows: usize) -> Rows {
    vec![vec![Cell::default(); columns]; rows]
}

// The row as text, each change of the look written as «codes».
fn text_of(row: &[Cell]) -> String {
    let used = row.iter().rposition(|cell| *cell != Cell::default());
    let mut out = String::new();
    let mut look = "";
    for cell in &row[..used.map_or(0, |last| last + 1)] {
        if cell.look != look {
            look = &cell.look;
            out += &format!("«{look}»");
        }
        out.push(cell.sign.unwrap_or(' '));
    }
    out
}

impl Vt {
    pub fn new(columns: usize, rows: usize) -> Vt {
        Vt {
            columns,
            rows,
            normal: blank(columns, rows),
            full: blank(columns, rows),
            scrolled: Vec::new(),
            alternate: false,
            cursor_shown: true,
            wrap: true,
            paste: false,
            unknown: Vec::new(),
            look: String::new(),
            at: (0, 0),
            saved: (0, 0),
        }
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        for screen in [&mut self.normal, &mut self.full] {
            screen.resize(rows, vec![Cell::default(); columns]);
            screen.iter_mut().for_each(|row| row.resize(columns, Cell::default()));
        }
        self.columns = columns;
        self.rows = rows;
        let within = |(row, column): (usize, usize)| (row.min(rows - 1), column.min(columns - 1));
        self.at = within(self.at);
        self.saved = within(self.saved);
    }

    /// The screen that shows now.
    pub fn screen(&self) -> Vec<String> {
        let screen = if self.alternate { &self.full } else { &self.normal };
        screen.iter().map(|row| text_of(row)).collect()
    }

    /// All that the normal screen got, without the empty rows at its end.
    pub fn normal_text(&self) -> Vec<String> {
        let mut all: Vec<String> = self
            .scrolled
            .iter()
            .chain(&self.normal)
            .map(|row| text_of(row))
            .collect();
        while all.last().is_some_and(String::is_empty) {
            all.pop();
        }
        all
    }

    fn cells(&mut self) -> &mut Rows {
        if self.alternate {
            &mut self.full
        } else {
            &mut self.normal
        }
    }

    fn line_feed(&mut self) {
        if self.at.0 + 1 < self.rows {
            self.at.0 += 1;
            return;
        }
        let columns = self.columns;
        let top = self.cells().remove(0);
        if !self.alternate {
            self.scrolled.push(top);
        }
        self.cells().push(vec![Cell::default(); columns]);
    }

    fn put(&mut self, sign: char) {
        if self.at.1 >= self.columns {
            if self.wrap {
                self.at.1 = 0;
                self.line_feed();
            } else {
                self.at.1 = self.columns - 1;
            }
        }
        let (row, column) = self.at;
        let look = self.look.clone();
        self.cells()[row][column] = Cell { sign: Some(sign), look };
        self.at.1 += 1;
    }

    fn clear(&mut self, row: usize, from: usize) {
        self.cells()[row][from..].fill(Cell::default());
    }

    fn code(&mut self, params: &str, last: char) {
        let number = |text: &str| text.parse::<usize>().unwrap_or(1).max(1);
        match (params, last) {
            ("?1049", 'h') => {
                self.saved = self.at;
                self.full = blank(self.columns, self.rows);
                self.alternate = true;
            }
            ("?1049", 'l') => {
                self.at = self.saved;
                self.alternate = false;
            }
            ("?25", 'h' | 'l') => self.cursor_shown = last == 'h',
            ("?7", 'h' | 'l') => self.wrap = last == 'h',
            ("?2004", 'h' | 'l') => self.paste = last == 'h',
            ("" | "0", 'm') => self.look.clear(),
            (_, 'm') => {
                self.look += params;
                self.look.push(' ');
            }
            (_, 'H') => {
                let (row, column) = params.split_once(';').unwrap_or((params, "1"));
                self.at = (number(row).min(self.rows) - 1, number(column).min(self.columns) - 1);
            }
            (_, 'A') => self.at.0 = self.at.0.saturating_sub(number(params)),
            (_, 'B') => self.at.0 = (self.at.0 + number(params)).min(self.rows - 1),
            ("" | "0", 'K') => self.clear(self.at.0, self.at.1.min(self.columns)),
            ("2", 'K') => self.clear(self.at.0, 0),
            ("" | "0", 'J') => {
                self.clear(self.at.0, self.at.1.min(self.columns));
                for row in self.at.0 + 1..self.rows {
                    self.clear(row, 0);
                }
            }
            ("2", 'J') => (0..self.rows).for_each(|row| self.clear(row, 0)),
            ("3", 'J') => self.scrolled.clear(),
            _ => self.unknown.push(format!("ESC[{params}{last}")),
        }
    }

    pub fn play(&mut self, text: &str) {
        let mut signs = text.chars();
        while let Some(sign) = signs.next() {
            match sign {
                '\u{1b}' => {
                    if signs.next() != Some('[') {
                        self.unknown.push("ESC".to_owned());
                        continue;
                    }
                    let mut params = String::new();
                    for sign in signs.by_ref() {
                        if ('@'..='~').contains(&sign) {
                            self.code(&params, sign);
                            break;
                        }
                        params.push(sign);
                    }
                }
                '\r' => self.at.1 = 0,
                '\n' => self.line_feed(),
                '\u{8}' => self.at.1 = self.at.1.saturating_sub(1),
                '\u{7}' => {}
                sign => self.put(sign),
            }
        }
    }
}
