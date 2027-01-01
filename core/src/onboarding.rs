//! The user's onboarding choices. Source and agent files are only inspected by the CLI.
use serde::{Deserialize, Serialize};

use crate::Failure;
use crate::args::{self, Args};
use crate::folders::Folders;
use crate::model::{self, Backlog, Board, ProjectMap};
use crate::store::{Change, Store};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Survey {
    Pending,
    Audit,
    Incremental,
    New,
    ExistingState,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Instructions {
    Pending,
    Keep,
    Review,
}

#[derive(Deserialize, Serialize)]
struct Onboarding {
    survey: Survey,
    instructions: Instructions,
    instruction_paths: Vec<String>,
}

pub fn require_baseline(folders: &Folders) -> Result<(), Failure> {
    if folders.map().is_file() {
        return Ok(());
    }
    let choice: Option<Onboarding> = model::read_if_there(&folders.project.join("onboarding.json"))?;
    if choice.is_some_and(|choice| matches!(choice.survey, Survey::Audit)) {
        return Err(Failure::new(1, "this project chose a baseline audit. In Claude: /lbo audit. In Codex: $lbo audit. To adopt as you work: lbo init --incremental"));
    }
    Ok(())
}

pub fn record(folders: &Folders, args: &Args) -> Result<(), Failure> {
    let [given] = args.words.as_slice() else {
        return Err(Failure::new(2, "use lbo init to record onboarding choices"));
    };
    let choice: Onboarding = args::json_input(given)?;
    let path = folders.project.join("onboarding.json");
    let store = Store::open(folders)?;
    // Refuse damaged or incompatible state before recording an adoption.
    Board::read(folders)?;
    Backlog::read(folders)?;
    model::read_if_there::<ProjectMap>(&folders.map())?;
    model::read_if_there::<Onboarding>(&path)?;
    store.save(Change::default().json(path, &choice)?)
}
