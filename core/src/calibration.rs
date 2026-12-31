//! How far the quota estimates are from what work really used. Only this file knows where that is kept (`calib` and
//! `telemetry` in board.json), so moving it later changes nothing else.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use crate::model::{Board, amount, number};

/// A factor per tier that every estimate is multiplied by.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Calibration(BTreeMap<String, Option<Number>>);

/// The last finished tasks: estimate against actual.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Telemetry(Vec<Record>);

#[derive(Serialize, Deserialize)]
struct Record {
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<Value>, // a count, or in older boards a list
    est: Option<Number>,
    actual: Option<Number>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

const KEPT: usize = 10;

fn factor(board: &Board, tier: &str) -> f64 {
    board.calib.0.get(tier).and_then(amount).unwrap_or(1.0)
}

/// The part of a 5-hour window a piece of work is expected to use, in percent.
pub fn estimate(board: &Board, tier: &str, files: usize, plan_scale: f64) -> f64 {
    let unit = match tier {
        "t1" => 1.0,
        "t3" => 5.0,
        _ => 4.0,
    };
    let more_files = files.saturating_sub(1) as f64;
    let percent = unit * (1.0 + 0.5 * more_files) * factor(board, tier) / plan_scale;
    (percent * 10.0).round() / 10.0
}

/// Records a finished task, and moves its tier's factor towards what was measured when there is a measurement.
pub fn record(board: &mut Board, task: &str, tier: &str, files: usize, est: f64, actual: Option<f64>) {
    let entry = Record {
        task: Some(task.to_string()),
        tier: Some(tier.to_string()),
        files: Some(files.into()),
        est: Some(number(est)),
        actual: actual.map(number),
        other: Map::new(),
    };
    let kept = &mut board.telemetry.0;
    kept.push(entry);
    kept.drain(..kept.len().saturating_sub(KEPT));
    if let Some(actual) = actual.filter(|_| est > 0.0) {
        let old = factor(board, tier);
        set(board, tier, 0.7 * old + 0.3 * old * (actual / est));
    }
}

/// After a real rate limit while the ledger still showed room: every estimate was too low by this much.
pub fn rescale(board: &mut Board, ledger_pct: f64) {
    for tier in ["t1", "t2", "t3"] {
        let raised = factor(board, tier) * 100.0 / ledger_pct;
        set(board, tier, raised);
    }
}

fn set(board: &mut Board, tier: &str, value: f64) {
    let value = (value.clamp(0.25, 4.0) * 1000.0).round() / 1000.0;
    board.calib.0.insert(tier.to_string(), Some(number(value)));
}
