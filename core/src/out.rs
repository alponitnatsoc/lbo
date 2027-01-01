//! What a front-end command prints. It is written at once, so that it keeps its place among what subprocesses print,
//! or collected when the view lays it out first. A reader that went away (`lbo status | head -1`) is not an error.

use std::io::{IsTerminal, Write};

use crate::as_typed;
use crate::rules::for_session;

pub struct Out {
    collected: Option<String>,
    terminal: bool,
    broken: bool,
    written: usize,
}

impl Out {
    /// How much was printed so far, in bytes.
    pub fn written(&self) -> usize {
        self.written
    }

    pub fn stdout() -> Out {
        Out { collected: None, terminal: std::io::stdout().is_terminal(), broken: false, written: 0 }
    }

    /// Keeps the text for `take`, as a pipe would get it.
    pub fn collect() -> Out {
        Out { collected: Some(String::new()), terminal: false, broken: false, written: 0 }
    }

    pub fn take(self) -> String {
        self.collected.unwrap_or_default()
    }

    /// `echo`: a line; in a terminal, a person reads `lbo` for `lbo.sh`.
    pub fn say(&mut self, line: impl AsRef<str>) {
        self.text(format!("{}\n", line.as_ref()));
    }

    /// Like `say`, for text that has its line ends already.
    pub fn text(&mut self, text: impl AsRef<str>) {
        if self.terminal {
            self.raw(as_typed(text.as_ref()));
        } else {
            self.raw(text);
        }
    }

    /// As it is (`printf`, `cat`, the output of jq).
    pub fn raw(&mut self, text: impl AsRef<str>) {
        match &mut self.collected {
            Some(collected) => collected.push_str(text.as_ref()),
            None => {
                let text = for_session(text.as_ref());
                self.written += text.len();
                let mut stdout = std::io::stdout();
                self.broken |= stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()).is_err();
            }
        }
    }

    /// `raw` for what may not be text, such as the end of a log.
    pub fn bytes(&mut self, bytes: &[u8]) {
        match &mut self.collected {
            Some(collected) => collected.push_str(&String::from_utf8_lossy(bytes)),
            None => {
                self.written += bytes.len();
                let mut stdout = std::io::stdout();
                self.broken |= stdout.write_all(bytes).and_then(|()| stdout.flush()).is_err();
            }
        }
    }

    pub fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// The reader has gone; a long-running command stops.
    pub fn broken(&self) -> bool {
        self.broken
    }
}
