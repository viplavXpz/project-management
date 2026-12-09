//! The count report. Counts, ids and rep emails only: never a name, number or email of a lead.

use std::collections::BTreeMap;

use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct StepReport {
    pub name: String,
    /// Rows found in Twenty, soft-deleted ones included.
    pub read: u64,
    pub created: u64,
    pub updated: u64,
    pub unchanged: u64,
    /// Rows not copied, by named reason.
    pub skipped: BTreeMap<String, u64>,
    /// Things done that are worth a line but are not skips (a value mapped, a field with no home).
    pub notes: BTreeMap<String, u64>,
}

impl StepReport {
    pub fn new(name: &str) -> Self {
        StepReport {
            name: name.to_owned(),
            ..Default::default()
        }
    }
    pub fn skip(&mut self, reason: &str) {
        *self.skipped.entry(reason.to_owned()).or_default() += 1;
    }
    pub fn note(&mut self, what: &str) {
        self.note_n(what, 1);
    }
    pub fn note_n(&mut self, what: &str, n: u64) {
        if n > 0 {
            *self.notes.entry(what.to_owned()).or_default() += n;
        }
    }
    pub fn skipped_total(&self) -> u64 {
        self.skipped.values().sum()
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SplitCompany {
    pub company_twenty_id: String,
    /// (rep email, people at the company)
    pub owners: Vec<(String, u64)>,
    pub chosen: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Report {
    pub dry_run: bool,
    pub steps: Vec<StepReport>,
    pub split_companies: Vec<SplitCompany>,
    /// (rep email in Twenty with no sales account here, people left unassigned)
    pub unmatched_reps: Vec<(String, u64)>,
}

impl Report {
    pub fn step(&self, name: &str) -> Option<&StepReport> {
        self.steps.iter().find(|s| s.name == name)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        if self.dry_run {
            out.push_str("DRY RUN: nothing was written\n");
        }
        out.push_str(&format!(
            "{:<12} {:>8} {:>8} {:>8} {:>10} {:>8}\n",
            "step", "read", "created", "updated", "unchanged", "skipped"
        ));
        for s in &self.steps {
            out.push_str(&format!(
                "{:<12} {:>8} {:>8} {:>8} {:>10} {:>8}\n",
                s.name,
                s.read,
                s.created,
                s.updated,
                s.unchanged,
                s.skipped_total()
            ));
            for (reason, n) in &s.skipped {
                out.push_str(&format!("    skipped: {reason}: {n}\n"));
            }
            for (what, n) in &s.notes {
                out.push_str(&format!("    note: {what}: {n}\n"));
            }
        }
        out.push_str(&format!(
            "companies split between reps: {}\n",
            self.split_companies.len()
        ));
        for c in &self.split_companies {
            let owners: Vec<String> = c.owners.iter().map(|(e, n)| format!("{e} {n}")).collect();
            out.push_str(&format!(
                "    {}: {} -> {}\n",
                c.company_twenty_id,
                owners.join(", "),
                c.chosen.as_deref().unwrap_or("nobody")
            ));
        }
        out.push_str(&format!(
            "reps with no account here: {}\n",
            self.unmatched_reps.len()
        ));
        for (email, n) in &self.unmatched_reps {
            out.push_str(&format!("    {email}: {n} people left unassigned\n"));
        }
        out
    }
}
