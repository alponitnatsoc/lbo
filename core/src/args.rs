//! What lbo.sh passes: `--name value` options for the program, then `--`, then the words the user or agent typed.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::PathBuf;

use serde::de::DeserializeOwned;

use crate::Failure;
use crate::folders::Folders;
use crate::model;

pub struct Args {
    options: BTreeMap<String, String>,
    pub words: Vec<String>,
}

impl Args {
    /// For a command that the front end runs in this process.
    pub fn given(options: BTreeMap<String, String>, words: Vec<String>) -> Args {
        Args { options, words }
    }

    pub fn parse(mut given: impl Iterator<Item = String>) -> Result<Args, Failure> {
        let mut options = BTreeMap::new();
        while let Some(word) = given.next() {
            if word == "--" {
                break;
            }
            let (Some(name), Some(value)) = (word.strip_prefix("--"), given.next()) else {
                return Err(Failure::new(2, "lbo-core is called by lbo.sh; run: lbo help"));
            };
            options.insert(name.to_string(), value);
        }
        Ok(Args { options, words: given.collect() })
    }

    pub fn set(&mut self, name: &str, value: String) {
        self.options.insert(name.to_string(), value);
    }

    /// An option that is empty counts as not given: the shell passes what it found.
    pub fn option(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str).filter(|value| !value.is_empty())
    }

    /// Added to each refusal in an unattended session: what a person can do who is there after all. lbo.sh knows how it
    /// recognised the session, and says so in the option.
    pub fn way_out(&self) -> String {
        self.option("unattended").map_or(String::new(), |way| format!(". {way}"))
    }

    pub fn number(&self, name: &str) -> Result<Option<f64>, Failure> {
        let parse = |text: &str| text.parse().map_err(|_| Failure::new(1, format!("--{name}: '{text}' is not a number")));
        self.option(name).filter(|text| *text != "null").map(parse).transpose()
    }

    pub fn folders(&self) -> Result<Folders, Failure> {
        let folder = |name: &str| {
            let path = self.option(name).map(PathBuf::from);
            path.ok_or_else(|| Failure::new(2, format!("lbo-core needs --{name}; it is called by lbo.sh, run: lbo help")))
        };
        Ok(Folders { home: folder("home")?, project: folder("project")?, lane: folder("lane")?, root: folder("root")? })
    }

    /// The tier of a role, from `--tiers "worker=t2 verifier=t1 ..."`. The roles are defined in lbo.sh.
    pub fn tier(&self, role: &str) -> Result<&str, Failure> {
        let tiers = self.option("tiers").unwrap_or_default().split(' ').filter_map(|pair| pair.split_once('='));
        let found = tiers.filter(|(name, _)| *name == role).map(|(_, tier)| tier).next();
        found.ok_or_else(|| Failure::new(1, format!("unknown role: {role}")))
    }
}

/// JSON given as text, as the name of a file, or as "-" for standard input. Read it before taking the lock.
pub fn json_input<T: DeserializeOwned>(given: &str) -> Result<T, Failure> {
    if given.trim_start().starts_with(['{', '[']) {
        return model::parse(given.as_bytes(), "the JSON given");
    }
    if given != "-" {
        return model::read(&PathBuf::from(given));
    }
    model::parse(read_stdin()?.as_bytes(), "standard input")
}

pub fn read_stdin() -> Result<String, Failure> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).map_err(|e| Failure::new(1, format!("cannot read standard input: {e}")))?;
    Ok(text)
}

/// Text from a file, for a missing one nothing.
pub fn file_text(path: &std::path::Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}
