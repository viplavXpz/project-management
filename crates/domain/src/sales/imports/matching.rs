//! Is this row someone we already have? The order of the check is the rule: email, then phone,
//! then the Apollo id. Doubtful cases are not decided here: they wait for the sales lead.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::rows::MappedRow;

/// How a row was matched to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Email,
    Phone,
    Apollo,
}

/// Why a row waits for the sales lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewReason {
    /// The file says a different status from the one the person has.
    StatusWouldChange,
    /// The number is a known person's, but the name (or email) is someone else's.
    NameDiffersOnPhoneMatch,
    /// The row fits two or more people.
    MatchesTwoPeople,
    /// A number was written that is not a number.
    BadNumber,
}

impl ReviewReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewReason::StatusWouldChange => "status_would_change",
            ReviewReason::NameDiffersOnPhoneMatch => "name_differs_on_phone_match",
            ReviewReason::MatchesTwoPeople => "matches_two_people",
            ReviewReason::BadNumber => "bad_number",
        }
    }

    pub fn parse(s: &str) -> Option<ReviewReason> {
        [
            ReviewReason::StatusWouldChange,
            ReviewReason::NameDiffersOnPhoneMatch,
            ReviewReason::MatchesTwoPeople,
            ReviewReason::BadNumber,
        ]
        .into_iter()
        .find(|r| r.as_str() == s)
    }

    /// The reason in plain words, for the review queue.
    pub fn words(self) -> &'static str {
        match self {
            ReviewReason::StatusWouldChange => {
                "The file has a different status from the one this person has."
            }
            ReviewReason::NameDiffersOnPhoneMatch => {
                "This number belongs to someone with a different name."
            }
            ReviewReason::MatchesTwoPeople => "This row fits more than one person.",
            ReviewReason::BadNumber => "The phone number cannot be read as a number.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    New,
    Repeat { person: Uuid, by: By },
    Review(ReviewReason),
}

/// What a person already has that a row can be compared with or fill.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExistingPerson {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub status: String,
    pub owner_id: Option<Uuid>,
    pub company_id: Option<Uuid>,
    pub apollo_id: Option<String>,
    pub job_title: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub lead_date: Option<chrono::NaiveDate>,
    pub data_source: Option<String>,
    pub lead_category: Option<String>,
    pub list_id: Option<Uuid>,
    /// Valid numbers, international form.
    pub phones: Vec<String>,
    pub has_main_phone: bool,
}

/// The people a batch of rows can match, looked up by email, number and Apollo id.
#[derive(Debug, Clone, Default)]
pub struct LookupIndex {
    people: Vec<ExistingPerson>,
    by_email: HashMap<String, Vec<usize>>,
    by_phone: HashMap<String, Vec<usize>>,
    by_apollo: HashMap<String, Vec<usize>>,
}

impl LookupIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a person (or replace the one with the same id).
    pub fn add(&mut self, person: ExistingPerson) {
        if let Some(i) = self.people.iter().position(|p| p.id == person.id) {
            self.people[i] = person;
            self.reindex();
            return;
        }
        let i = self.people.len();
        Self::index_one(
            &mut self.by_email,
            &mut self.by_phone,
            &mut self.by_apollo,
            i,
            &person,
        );
        self.people.push(person);
    }

    fn reindex(&mut self) {
        self.by_email.clear();
        self.by_phone.clear();
        self.by_apollo.clear();
        for (i, p) in self.people.iter().enumerate() {
            Self::index_one(
                &mut self.by_email,
                &mut self.by_phone,
                &mut self.by_apollo,
                i,
                p,
            );
        }
    }

    fn index_one(
        by_email: &mut HashMap<String, Vec<usize>>,
        by_phone: &mut HashMap<String, Vec<usize>>,
        by_apollo: &mut HashMap<String, Vec<usize>>,
        i: usize,
        p: &ExistingPerson,
    ) {
        if let Some(e) = &p.email {
            by_email.entry(e.to_lowercase()).or_default().push(i);
        }
        for ph in &p.phones {
            by_phone.entry(ph.clone()).or_default().push(i);
        }
        if let Some(a) = &p.apollo_id {
            by_apollo.entry(a.clone()).or_default().push(i);
        }
    }

    pub fn person(&self, id: Uuid) -> Option<&ExistingPerson> {
        self.people.iter().find(|p| p.id == id)
    }

    pub fn len(&self) -> usize {
        self.people.len()
    }

    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    /// Everyone the row can be, in the order of the check (email, phone, Apollo id), each once,
    /// with how they were found first.
    pub fn candidates<'a>(&'a self, row: &MappedRow) -> Vec<(&'a ExistingPerson, By)> {
        let mut found: Vec<(&'a ExistingPerson, By)> = Vec::new();
        if let Some(e) = &row.email {
            self.collect(self.by_email.get(&e.to_lowercase()), By::Email, &mut found);
        }
        // Only the person's own number identifies them: a company's switchboard is shared.
        if let Some(ph) = &row.phone {
            self.collect(self.by_phone.get(ph), By::Phone, &mut found);
        }
        if let Some(a) = &row.apollo_id {
            self.collect(self.by_apollo.get(a), By::Apollo, &mut found);
        }
        found
    }

    fn collect<'a>(
        &'a self,
        idx: Option<&Vec<usize>>,
        by: By,
        found: &mut Vec<(&'a ExistingPerson, By)>,
    ) {
        for &i in idx.into_iter().flatten() {
            let p = &self.people[i];
            if !found.iter().any(|(q, _)| q.id == p.id) {
                found.push((p, by));
            }
        }
    }
}

/// The match of a row. Order: email, then phone, then Apollo id.
///
/// - several people: [`ReviewReason::MatchesTwoPeople`];
/// - one person found by phone alone, with another name or another email:
///   [`ReviewReason::NameDiffersOnPhoneMatch`];
/// - one person whose status the file would change: [`ReviewReason::StatusWouldChange`];
/// - nobody, and a number that is not a number: [`ReviewReason::BadNumber`];
/// - otherwise a repeat of that one person, or new.
pub fn decide(row: &MappedRow, index: &LookupIndex) -> Match {
    let found = index.candidates(row);
    match found.as_slice() {
        [] => {
            if row.has_bad_number_only() {
                Match::Review(ReviewReason::BadNumber)
            } else {
                Match::New
            }
        }
        [(p, by)] => {
            if *by == By::Phone && identity_doubtful(row, p) {
                return Match::Review(ReviewReason::NameDiffersOnPhoneMatch);
            }
            if status_would_change(row, p) {
                return Match::Review(ReviewReason::StatusWouldChange);
            }
            Match::Repeat {
                person: p.id,
                by: *by,
            }
        }
        _ => Match::Review(ReviewReason::MatchesTwoPeople),
    }
}

fn identity_doubtful(row: &MappedRow, p: &ExistingPerson) -> bool {
    let email_differs = matches!((&row.email, &p.email),
        (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b));
    let name_differs = row
        .name
        .as_deref()
        .is_some_and(|n| !names_agree(n, &p.name));
    email_differs || name_differs
}

fn status_would_change(row: &MappedRow, p: &ExistingPerson) -> bool {
    match row.status.as_deref() {
        // A row that says RE is a repeat by its own word; UNKNOWN says nothing. Neither changes
        // a status.
        None | Some("RE") | Some("UNKNOWN") => false,
        Some(s) => s != p.status,
    }
}

fn tokens(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The same person's name written two ways: one name's words are within the other's
/// (`Rahul Sharma` and `Rahul K Sharma`), or the first and last words are the same.
pub fn names_agree(a: &str, b: &str) -> bool {
    let (ta, tb) = (tokens(a), tokens(b));
    if ta.is_empty() || tb.is_empty() {
        return true;
    }
    let within = |x: &[String], y: &[String]| x.iter().all(|t| y.contains(t));
    within(&ta, &tb) || within(&tb, &ta) || (ta.first() == tb.first() && ta.last() == tb.last())
}

/// Why a row is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// No number at all (and the import was not told to keep such people).
    NoNumber,
    /// Nothing in the row that identifies anyone.
    Empty,
}

impl SkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::NoNumber => "no_number",
            SkipReason::Empty => "empty",
        }
    }
}

/// What the writer does with a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Skip(SkipReason),
    /// Make a person; `no_number` marks one kept without a number (status NNF).
    Create {
        no_number: bool,
    },
    Merge {
        person: Uuid,
        by: By,
    },
    Review(ReviewReason),
}

/// [`decide`] plus the rows that never get that far.
pub fn plan(row: &MappedRow, index: &LookupIndex, keep_without_number: bool) -> Plan {
    if row.is_empty() {
        return Plan::Skip(SkipReason::Empty);
    }
    match decide(row, index) {
        Match::Review(r) => Plan::Review(r),
        Match::Repeat { person, by } => Plan::Merge { person, by },
        Match::New => {
            if row.main_phone().is_some() {
                Plan::Create { no_number: false }
            } else if keep_without_number {
                Plan::Create { no_number: true }
            } else {
                Plan::Skip(SkipReason::NoNumber)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(
        n: u128,
        name: &str,
        email: Option<&str>,
        phone: Option<&str>,
        status: &str,
    ) -> ExistingPerson {
        ExistingPerson {
            id: Uuid::from_u128(n),
            name: name.into(),
            email: email.map(Into::into),
            status: status.into(),
            phones: phone.into_iter().map(Into::into).collect(),
            ..Default::default()
        }
    }

    fn row(name: &str, email: Option<&str>, phone: Option<&str>) -> MappedRow {
        MappedRow {
            name: Some(name.into()),
            email: email.map(Into::into),
            phone: phone.map(Into::into),
            ..Default::default()
        }
    }

    fn index(people: Vec<ExistingPerson>) -> LookupIndex {
        let mut i = LookupIndex::new();
        for p in people {
            i.add(p);
        }
        i
    }

    #[test]
    fn nobody_known_is_new() {
        let i = index(vec![person(
            1,
            "Anita Rao",
            Some("a@x.example"),
            Some("+919876501234"),
            "UNKNOWN",
        )]);
        assert_eq!(
            decide(&row("Ravi", Some("r@x.example"), Some("+919876500000")), &i),
            Match::New
        );
    }

    #[test]
    fn email_comes_before_phone_before_apollo() {
        let mut a = person(1, "Anita Rao", Some("a@x.example"), None, "UNKNOWN");
        a.apollo_id = Some("ap1".into());
        let b = person(2, "Ravi Iyer", None, Some("+919876500000"), "UNKNOWN");
        let i = index(vec![a, b]);
        let by_email = row("Anita Rao", Some("A@X.example"), None);
        assert_eq!(
            decide(&by_email, &i),
            Match::Repeat {
                person: Uuid::from_u128(1),
                by: By::Email
            }
        );
        let by_phone = row("Ravi Iyer", None, Some("+919876500000"));
        assert_eq!(
            decide(&by_phone, &i),
            Match::Repeat {
                person: Uuid::from_u128(2),
                by: By::Phone
            }
        );
        let mut by_apollo = row("Anita Rao", None, None);
        by_apollo.apollo_id = Some("ap1".into());
        assert_eq!(
            decide(&by_apollo, &i),
            Match::Repeat {
                person: Uuid::from_u128(1),
                by: By::Apollo
            }
        );
    }

    #[test]
    fn two_people_go_to_review() {
        let i = index(vec![
            person(1, "Anita Rao", Some("a@x.example"), None, "UNKNOWN"),
            person(2, "Anita Rao", None, Some("+919876501234"), "UNKNOWN"),
        ]);
        let r = row("Anita Rao", Some("a@x.example"), Some("+919876501234"));
        assert_eq!(
            decide(&r, &i),
            Match::Review(ReviewReason::MatchesTwoPeople)
        );
    }

    #[test]
    fn another_name_on_a_phone_match_goes_to_review() {
        let i = index(vec![person(
            1,
            "Anita Rao",
            None,
            Some("+919876501234"),
            "UNKNOWN",
        )]);
        let other = row("Ravi Iyer", None, Some("+919876501234"));
        assert_eq!(
            decide(&other, &i),
            Match::Review(ReviewReason::NameDiffersOnPhoneMatch)
        );
        // The same name written another way is the same person.
        let same = row("Anita K Rao", None, Some("+919876501234"));
        assert!(matches!(
            decide(&same, &i),
            Match::Repeat { by: By::Phone, .. }
        ));
        // A phone match with another email is doubtful too.
        let j = index(vec![person(
            1,
            "Anita Rao",
            Some("a@x.example"),
            Some("+919876501234"),
            "UNKNOWN",
        )]);
        let mut e = row("Anita Rao", Some("other@x.example"), Some("+919876501234"));
        assert_eq!(
            decide(&e, &j),
            Match::Review(ReviewReason::NameDiffersOnPhoneMatch)
        );
        // But the same person by email, whatever the name, is a repeat.
        e.email = Some("a@x.example".into());
        e.name = Some("A. Rao".into());
        assert!(matches!(
            decide(&e, &j),
            Match::Repeat { by: By::Email, .. }
        ));
    }

    #[test]
    fn a_status_that_would_change_goes_to_review() {
        let i = index(vec![person(
            1,
            "Anita Rao",
            Some("a@x.example"),
            None,
            "CB",
        )]);
        let mut r = row("Anita Rao", Some("a@x.example"), None);
        r.status = Some("NI".into());
        assert_eq!(
            decide(&r, &i),
            Match::Review(ReviewReason::StatusWouldChange)
        );
        r.status = Some("CB".into());
        assert!(matches!(decide(&r, &i), Match::Repeat { .. }));
        r.status = Some("RE".into());
        assert!(matches!(decide(&r, &i), Match::Repeat { .. }));
        r.status = None;
        assert!(matches!(decide(&r, &i), Match::Repeat { .. }));
    }

    #[test]
    fn a_bad_number_with_nobody_known_goes_to_review() {
        let i = LookupIndex::new();
        let mut r = row("Anita", None, None);
        r.raw_phone = Some("12345".into());
        assert_eq!(decide(&r, &i), Match::Review(ReviewReason::BadNumber));
        // With a good company number the row is fine.
        r.corporate_phone = Some("+912040001234".into());
        assert_eq!(decide(&r, &i), Match::New);
    }

    #[test]
    fn the_plan_skips_empty_rows_and_rows_without_a_number() {
        let i = LookupIndex::new();
        assert_eq!(
            plan(&MappedRow::default(), &i, false),
            Plan::Skip(SkipReason::Empty)
        );
        let nameonly = row("Anita", Some("a@x.example"), None);
        assert_eq!(plan(&nameonly, &i, false), Plan::Skip(SkipReason::NoNumber));
        assert_eq!(plan(&nameonly, &i, true), Plan::Create { no_number: true });
        let full = row("Anita", None, Some("+919876501234"));
        assert_eq!(plan(&full, &i, false), Plan::Create { no_number: false });
    }

    #[test]
    fn a_person_added_to_the_index_is_found_by_the_next_row() {
        let mut i = LookupIndex::new();
        let r = row("Anita", Some("a@x.example"), Some("+919876501234"));
        assert_eq!(decide(&r, &i), Match::New);
        i.add(person(
            7,
            "Anita",
            Some("a@x.example"),
            Some("+919876501234"),
            "UNKNOWN",
        ));
        assert!(matches!(decide(&r, &i), Match::Repeat { .. }));
    }

    #[test]
    fn names() {
        assert!(names_agree("Rahul Sharma", "Rahul K Sharma"));
        assert!(names_agree("Rahul", "Rahul Sharma"));
        assert!(names_agree("RAHUL  SHARMA", "rahul sharma"));
        assert!(!names_agree("Rahul Sharma", "Anita Rao"));
        assert!(!names_agree("Rahul Sharma", "Rahul Verma"));
    }
}
