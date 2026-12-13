use super::Case;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Instant};

#[derive(Debug, Deserialize, Serialize, PartialEq, Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Deserialize, PartialEq)]
struct Target {
    state: String,
    rect: Option<Rect>,
}

#[derive(Debug, Deserialize)]
struct Hint {
    selector: Option<String>,
    rect: Rect,
}

#[derive(Debug, Deserialize)]
pub struct Observation {
    pub client_width: u32,
    pub scroll_width: u32,
    pub document_height: u32,
    pub viewport_height: u32,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub warnings: Vec<String>,
    pub environment: Value,
    targets: Vec<Target>,
    hint: Option<Hint>,
}

#[derive(Debug, Serialize)]
pub struct Finding {
    pub rule: &'static str,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rect: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub likely_contributor: Option<String>,
}

impl Observation {
    pub fn excess(&self) -> u32 {
        self.scroll_width.saturating_sub(self.client_width)
    }
    pub fn findings(&self, case: &Case) -> Vec<Finding> {
        let mut findings = vec![];
        if self.excess() > case.tolerance && case.allow_overflow.is_none() {
            findings.push(Finding {
                rule: "no-horizontal-overflow",
                reason: format!("document exceeds viewport by {} CSS px", self.excess()),
                selector: None,
                rect: self.hint.as_ref().map(|h| h.rect),
                likely_contributor: self.hint.as_ref().and_then(|h| h.selector.clone()),
            });
        }
        for (i, (selector, t)) in case
            .visible
            .iter()
            .chain(&case.inside)
            .zip(&self.targets)
            .enumerate()
        {
            let inside = i >= case.visible.len();
            if matches!(t.state.as_str(), "missing" | "hidden") || (inside && t.state != "inside") {
                findings.push(Finding {
                    rule: if inside { "inside" } else { "visible" },
                    reason: t.state.clone(),
                    selector: Some(selector.clone()),
                    rect: t.rect,
                    likely_contributor: None,
                })
            }
        }
        findings
    }
}

pub struct Probe {
    args: Value,
    pub observation: Option<Observation>,
    last: Instant,
    pub timings: BTreeMap<&'static str, u64>,
}
impl Probe {
    pub fn new(case: &Case, start: Instant) -> Self {
        Self {
            args: json!({"visible":case.visible,"inside":case.inside,"ready":case.ready,"masks":case.mask}),
            observation: None,
            last: start,
            timings: BTreeMap::new(),
        }
    }
    pub fn mark(&mut self, stage: &'static str) {
        let now = Instant::now();
        self.timings
            .insert(stage, now.duration_since(self.last).as_millis() as u64);
        self.last = now;
    }
    pub fn script(&self, stable: bool) -> Result<String> {
        let mut args = self.args.clone();
        args["stable"] = json!(stable);
        Ok(format!(
            "({})({})",
            include_str!("observe.js"),
            serde_json::to_string(&args)?
        ))
    }
    pub fn observe(&mut self, value: Value) -> Result<()> {
        let data: Observation = serde_json::from_value(value)?;
        ensure!(
            data.client_width > 0 && data.viewport_height > 0,
            "empty_document"
        );
        ensure!(
            data.warnings.iter().all(|s| s != "image_unavailable"),
            "image_unavailable"
        );
        self.observation = Some(data);
        Ok(())
    }
    pub fn validate(&self, value: Value) -> Result<()> {
        let a = self.observation.as_ref().context("missing_measurements")?;
        let b: Observation = serde_json::from_value(value)?;
        ensure!(
            a.client_width == b.client_width
                && a.scroll_width == b.scroll_width
                && a.document_height == b.document_height
                && a.viewport_height == b.viewport_height
                && a.scroll_x == b.scroll_x
                && a.scroll_y == b.scroll_y
                && a.environment == b.environment
                && a.targets == b.targets
                && a.warnings == b.warnings,
            "layout_unstable"
        );
        Ok(())
    }
}
