//! Column headers and the mapping from columns to what they hold.

use serde::{Deserialize, Serialize};

/// What a column can hold. The first 23 are the old sheet's columns; `FirstName`, `LastName` and
/// `ApolloId` are for exports that split a name or carry Apollo's own id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    LeadDate,
    DataSource,
    LeadCategory,
    Location,
    Segment,
    SubSegment,
    CompanyName,
    Name,
    JobTitle,
    Phone,
    CorporatePhone,
    Email,
    LinkedinUrl,
    Website,
    CallDate,
    LatestCallDate,
    FollowUpDate,
    Status,
    Remarks,
    MeetingDate,
    MeetingTime,
    MeetingRemarks,
    Assignee,
    FirstName,
    LastName,
    ApolloId,
}

impl Target {
    pub const ALL: [Target; 26] = [
        Target::LeadDate,
        Target::DataSource,
        Target::LeadCategory,
        Target::Location,
        Target::Segment,
        Target::SubSegment,
        Target::CompanyName,
        Target::Name,
        Target::JobTitle,
        Target::Phone,
        Target::CorporatePhone,
        Target::Email,
        Target::LinkedinUrl,
        Target::Website,
        Target::CallDate,
        Target::LatestCallDate,
        Target::FollowUpDate,
        Target::Status,
        Target::Remarks,
        Target::MeetingDate,
        Target::MeetingTime,
        Target::MeetingRemarks,
        Target::Assignee,
        Target::FirstName,
        Target::LastName,
        Target::ApolloId,
    ];

    /// The old sheet's column label (what the sheet calls it).
    pub fn sheet_label(self) -> &'static str {
        match self {
            Target::LeadDate => "Date",
            Target::DataSource => "Data Source",
            Target::LeadCategory => "Lead Category",
            Target::Location => "Location",
            Target::Segment => "Segment",
            Target::SubSegment => "SubSegment",
            Target::CompanyName => "Company name",
            Target::Name => "KDM Name",
            Target::JobTitle => "Designation",
            Target::Phone => "Contact No",
            Target::CorporatePhone => "Corporate Ph no",
            Target::Email => "Email Id",
            Target::LinkedinUrl => "KDM LinkedIn Profile",
            Target::Website => "Co Website",
            Target::CallDate => "Call Date",
            Target::LatestCallDate => "Latest Call Date",
            Target::FollowUpDate => "Follow Up Date",
            Target::Status => "Status",
            Target::Remarks => "SDR Remarks",
            Target::MeetingDate => "Meeting Date",
            Target::MeetingTime => "Meeting Time",
            Target::MeetingRemarks => "Meeting Remarks",
            Target::Assignee => "Assignee",
            Target::FirstName => "First name",
            Target::LastName => "Last name",
            Target::ApolloId => "Apollo id",
        }
    }
}

/// A header with case and spacing ignored.
pub fn normalize_header(header: &str) -> String {
    header
        .trim_start_matches('\u{feff}')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Headers the old sheets carry that mean nothing to a person's record.
fn is_hidden(normalized: &str) -> bool {
    matches!(normalized, "mbfromimport" | "mb from import")
}

/// Other names for the same thing: Apollo's own exports and common spreadsheet wording.
const ALIASES: &[(&str, Target)] = &[
    ("lead cat", Target::LeadCategory),
    ("sub segment", Target::SubSegment),
    ("email", Target::Email),
    ("e-mail", Target::Email),
    ("email address", Target::Email),
    ("first name", Target::FirstName),
    ("last name", Target::LastName),
    ("kdm name / first name", Target::FirstName),
    ("kdm name / last name", Target::LastName),
    ("name", Target::Name),
    ("full name", Target::Name),
    ("title", Target::JobTitle),
    ("job title", Target::JobTitle),
    ("mobile phone", Target::Phone),
    ("mobile", Target::Phone),
    ("mobile no", Target::Phone),
    ("mobile no.", Target::Phone),
    ("mobile number", Target::Phone),
    ("phone", Target::Phone),
    ("phone number", Target::Phone),
    ("contact number", Target::Phone),
    ("corporate phone", Target::CorporatePhone),
    ("company phone", Target::CorporatePhone),
    ("company name", Target::CompanyName),
    ("company", Target::CompanyName),
    ("organization", Target::CompanyName),
    ("organisation", Target::CompanyName),
    ("website", Target::Website),
    ("person linkedin url", Target::LinkedinUrl),
    ("linkedin", Target::LinkedinUrl),
    ("linkedin url", Target::LinkedinUrl),
    ("city", Target::Location),
    // A Country column is read as the location: the person's country is taken from its last part.
    ("country", Target::Location),
    ("country/region", Target::Location),
    ("source", Target::DataSource),
    ("apollo contact id", Target::ApolloId),
    ("apollo record id", Target::ApolloId),
    ("apollo person id", Target::ApolloId),
    ("remarks", Target::Remarks),
];

/// The target a header names by itself: the old sheet's 23 labels, then the aliases. Case and
/// spacing do not matter (`" kdm  NAME "` is `Name`).
pub fn preset(header: &str) -> Option<Target> {
    let n = normalize_header(header);
    if is_hidden(&n) {
        return None;
    }
    exact(&n).or_else(|| alias(&n))
}

fn exact(normalized: &str) -> Option<Target> {
    Target::ALL
        .iter()
        .copied()
        .find(|t| normalize_header(t.sheet_label()) == normalized)
}

fn alias(normalized: &str) -> Option<Target> {
    ALIASES
        .iter()
        .find(|(h, _)| *h == normalized)
        .map(|(_, t)| *t)
}

/// What each column holds, in the file's column order. `None`: ignored.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mapping(pub Vec<Option<Target>>);

impl Mapping {
    /// The cell of `target` in `cells`, the last column mapped to it.
    pub fn cell<'a>(&self, cells: &'a [String], target: Target) -> Option<&'a str> {
        self.0
            .iter()
            .enumerate()
            .rev()
            .find(|(_, t)| **t == Some(target))
            .and_then(|(i, _)| cells.get(i))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }

    pub fn has(&self, target: Target) -> bool {
        self.0.contains(&Some(target))
    }

    /// Why the mapping cannot start an import, in plain words (the web shows it too).
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for t in Target::ALL {
            if self.0.iter().filter(|x| **x == Some(t)).count() > 1 {
                out.push(format!(
                    "More than one column is set as {}.",
                    t.sheet_label()
                ));
            }
        }
        let has_name = self.has(Target::Name) || self.has(Target::FirstName);
        if !has_name {
            out.push("Choose the column that holds the name.".into());
        }
        let has_contact = self.has(Target::Phone)
            || self.has(Target::CorporatePhone)
            || self.has(Target::Email)
            || self.has(Target::ApolloId);
        if !has_contact {
            out.push("Choose a phone or email column.".into());
        }
        out
    }
}

/// Suggest a mapping for a header row: exact sheet labels first, then aliases; a target is used
/// once (the first column that names it), so a second "Email" stays unmapped.
pub fn suggest_mapping(headers: &[String]) -> Mapping {
    let mut out: Vec<Option<Target>> = vec![None; headers.len()];
    let mut used: Vec<Target> = Vec::new();
    let normalized: Vec<String> = headers.iter().map(|h| normalize_header(h)).collect();
    for pass in 0..2 {
        for (i, n) in normalized.iter().enumerate() {
            if out[i].is_some() || is_hidden(n) {
                continue;
            }
            let found = if pass == 0 { exact(n) } else { alias(n) };
            if let Some(t) = found
                && !used.contains(&t)
            {
                used.push(t);
                out[i] = Some(t);
            }
        }
    }
    Mapping(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_23_old_labels_map_by_themselves() {
        let labels = [
            ("Date", Target::LeadDate),
            ("Data Source", Target::DataSource),
            ("Lead Category", Target::LeadCategory),
            ("Location", Target::Location),
            ("Segment", Target::Segment),
            ("SubSegment", Target::SubSegment),
            ("Company name", Target::CompanyName),
            ("KDM Name", Target::Name),
            ("Designation", Target::JobTitle),
            ("Contact No", Target::Phone),
            ("Corporate Ph no", Target::CorporatePhone),
            ("Email Id", Target::Email),
            ("KDM LinkedIn Profile", Target::LinkedinUrl),
            ("Co Website", Target::Website),
            ("Call Date", Target::CallDate),
            ("Latest Call Date", Target::LatestCallDate),
            ("Follow Up Date", Target::FollowUpDate),
            ("Status", Target::Status),
            ("SDR Remarks", Target::Remarks),
            ("Meeting Date", Target::MeetingDate),
            ("Meeting Time", Target::MeetingTime),
            ("Meeting Remarks", Target::MeetingRemarks),
            ("Assignee", Target::Assignee),
        ];
        assert_eq!(labels.len(), 23);
        for (label, target) in labels {
            assert_eq!(preset(label), Some(target), "{label}");
        }
    }

    #[test]
    fn case_and_spacing_do_not_matter() {
        assert_eq!(preset("  kdm   NAME "), Some(Target::Name));
        assert_eq!(preset("CONTACT NO"), Some(Target::Phone));
        assert_eq!(preset("\u{feff}Email Id"), Some(Target::Email));
    }

    #[test]
    fn apollo_export_headers_and_unknown_ones() {
        assert_eq!(preset("Person Linkedin Url"), Some(Target::LinkedinUrl));
        assert_eq!(preset("Mobile Phone"), Some(Target::Phone));
        assert_eq!(preset("Apollo Contact Id"), Some(Target::ApolloId));
        assert_eq!(preset("MBFromImport"), None, "hidden sheet column");
        assert_eq!(preset("Favourite colour"), None);
    }

    #[test]
    fn a_target_is_used_once_and_exact_labels_win() {
        let h: Vec<String> = ["Email", "Email Id", "Title", "Designation"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let m = suggest_mapping(&h);
        assert_eq!(m.0[1], Some(Target::Email), "the exact label wins");
        assert_eq!(m.0[0], None);
        assert_eq!(m.0[3], Some(Target::JobTitle));
        assert_eq!(m.0[2], None);
    }

    #[test]
    fn a_mapping_needs_a_name_and_a_way_to_reach_them() {
        let m = Mapping(vec![Some(Target::Name), Some(Target::Email)]);
        assert!(m.problems().is_empty());
        let m = Mapping(vec![Some(Target::Name), None]);
        assert_eq!(m.problems(), vec!["Choose a phone or email column."]);
        let m = Mapping(vec![Some(Target::Phone), None]);
        assert_eq!(m.problems(), vec!["Choose the column that holds the name."]);
        let m = Mapping(vec![
            Some(Target::Name),
            Some(Target::Name),
            Some(Target::Phone),
        ]);
        assert_eq!(
            m.problems(),
            vec!["More than one column is set as KDM Name."]
        );
    }

    #[test]
    fn a_cell_is_found_by_target() {
        let m = Mapping(vec![Some(Target::Name), None, Some(Target::Email)]);
        let cells: Vec<String> = vec![" Anita ".into(), "x".into(), "".into()];
        assert_eq!(m.cell(&cells, Target::Name), Some("Anita"));
        assert_eq!(m.cell(&cells, Target::Email), None);
        assert_eq!(m.cell(&cells, Target::Phone), None);
    }
}
