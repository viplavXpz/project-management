//! Is this row someone we already have? The order of the check is the rule: email, LinkedIn,
//! Apollo ids, then phone; a name at the same company only when nothing else knows the row.
//! Doubtful cases are not decided here: they wait for the sales lead.
//!
//! Every key is normalised first ([`super::keys`]): `Anita.Rao@googlemail.com` is
//! `anitarao@gmail.com`, `in.linkedin.com/in/anita-rao/` is `in/anita-rao`. A shared mailbox
//! (`info@`) only counts when the names agree: two people can read one inbox.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::keys::{email_key, is_role_email, linkedin_key, person_name_key};
use super::merge::{company_moved, name_key};
use super::rows::MappedRow;
use super::types::Decision;

/// How a row was matched to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Email,
    Phone,
    Apollo,
    Linkedin,
    ApolloPerson,
    /// The same name at the same company, for a row with nothing else that says who it is.
    NameAtCompany,
    /// The sales lead decided this row in an earlier import.
    Remembered,
}

impl By {
    /// How a merged row is stored (`sales_import_rows.reason`) and counted.
    pub fn as_str(self) -> &'static str {
        match self {
            By::Email => "by_email",
            By::Phone => "by_phone",
            By::Apollo => "by_apollo",
            By::Linkedin => "by_linkedin",
            By::ApolloPerson => "by_apollo_person",
            By::NameAtCompany => "by_name_at_company",
            By::Remembered => "remembered",
        }
    }

    /// "by email", for the summary.
    pub fn words(self) -> &'static str {
        match self {
            By::Email => "by email",
            By::Phone => "by phone number",
            By::Apollo | By::ApolloPerson => "by Apollo id",
            By::Linkedin => "by LinkedIn",
            By::NameAtCompany => "by name at the same company",
            By::Remembered => "as you decided before",
        }
    }

    pub fn parse(s: &str) -> Option<By> {
        [
            By::Email,
            By::Phone,
            By::Apollo,
            By::Linkedin,
            By::ApolloPerson,
            By::NameAtCompany,
            By::Remembered,
        ]
        .into_iter()
        .find(|b| b.as_str() == s)
    }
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
    /// An email was written that is not an email.
    BadEmail,
    /// Someone of the same name at the same company is here, with other details.
    SameNameAtCompany,
    /// Saving the row failed (the row is kept; nothing of it was written).
    CreateFailed,
    /// The person (found by their email, LinkedIn or Apollo id) is at another company in the file.
    MovedCompany,
    /// The person signs in to the portal for one of the studio's clients.
    ClientContact,
}

impl ReviewReason {
    pub const ALL: [ReviewReason; 9] = [
        ReviewReason::StatusWouldChange,
        ReviewReason::NameDiffersOnPhoneMatch,
        ReviewReason::MatchesTwoPeople,
        ReviewReason::BadNumber,
        ReviewReason::BadEmail,
        ReviewReason::SameNameAtCompany,
        ReviewReason::CreateFailed,
        ReviewReason::MovedCompany,
        ReviewReason::ClientContact,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ReviewReason::StatusWouldChange => "status_would_change",
            ReviewReason::NameDiffersOnPhoneMatch => "name_differs_on_phone_match",
            ReviewReason::MatchesTwoPeople => "matches_two_people",
            ReviewReason::BadNumber => "bad_number",
            ReviewReason::BadEmail => "bad_email",
            ReviewReason::SameNameAtCompany => "same_name_at_company",
            ReviewReason::CreateFailed => "create_failed",
            ReviewReason::MovedCompany => "moved_company",
            ReviewReason::ClientContact => "client_contact",
        }
    }

    pub fn parse(s: &str) -> Option<ReviewReason> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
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
            ReviewReason::BadEmail => {
                "The email cannot be read as an email address. It is left out whatever you choose."
            }
            ReviewReason::SameNameAtCompany => {
                "Someone with this name at the same company is already here, with other details."
            }
            ReviewReason::CreateFailed => {
                "This row could not be saved. Nothing of it was written; add it by hand or leave it out."
            }
            ReviewReason::MovedCompany => "The file has this person at another company.",
            ReviewReason::ClientContact => "This person is a client's contact.",
        }
    }

    /// Short words for a count ("3 bad emails").
    pub fn short(self) -> &'static str {
        match self {
            ReviewReason::StatusWouldChange => "a different status",
            ReviewReason::NameDiffersOnPhoneMatch => "a number with another name",
            ReviewReason::MatchesTwoPeople => "fits two leads",
            ReviewReason::BadNumber => "a number that is not a number",
            ReviewReason::BadEmail => "an email that is not an email",
            ReviewReason::SameNameAtCompany => "same name at the same company",
            ReviewReason::CreateFailed => "could not be saved",
            ReviewReason::MovedCompany => "moved to another company",
            ReviewReason::ClientContact => "a client's contact",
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
    /// The company's name (for "the same name at the same company").
    pub company_name: Option<String>,
    pub company_website: Option<String>,
    pub apollo_id: Option<String>,
    pub apollo_person_id: Option<String>,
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
    /// Fields a rep changed by hand (`email`, `job_title`, `phones`...): never filled back.
    pub hand_edited: Vec<String>,
    /// Numbers a rep deleted: never added back.
    pub removed_phones: Vec<String>,
}

/// The name-and-company key of a person or row, when both are there.
fn name_company_key(name: Option<&str>, company: Option<&str>) -> Option<String> {
    let n = person_name_key(name?);
    let c = name_key(company?);
    (!n.is_empty() && !c.is_empty()).then(|| format!("{n}|{c}"))
}

/// The row's normalised email, unless it is a shared mailbox.
fn row_email_key(row: &MappedRow) -> Option<String> {
    row.email.as_deref().and_then(email_key)
}

impl MappedRow {
    /// Something on the row that says who the person is: an email of their own, a LinkedIn
    /// address, an Apollo id, or their own number. (A company's switchboard does not.)
    pub fn has_identity(&self) -> bool {
        self.email
            .as_deref()
            .is_some_and(|e| email_key(e).is_some() && !is_role_email(e))
            || self
                .linkedin_url
                .as_deref()
                .and_then(linkedin_key)
                .is_some()
            || self.apollo_id.is_some()
            || self.apollo_person_id.is_some()
            || self.phone.is_some()
    }

    /// The keys that say who this row is, normalised, in one line: how a decision about it is
    /// remembered. `None` for a row with nothing to know it by.
    pub fn fingerprint(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        let mut put = |tag: &str, v: Option<String>| {
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                parts.push(format!("{tag}:{v}"));
            }
        };
        put("e", row_email_key(self));
        put(
            "re",
            self.raw_email.as_deref().map(|s| s.trim().to_lowercase()),
        );
        put("l", self.linkedin_url.as_deref().and_then(linkedin_key));
        put("a", self.apollo_id.clone());
        put("ap", self.apollo_person_id.clone());
        put("t", self.phone.clone());
        put("c", self.corporate_phone.clone());
        put(
            "rt",
            self.raw_phone.as_deref().map(|s| s.trim().to_string()),
        );
        put("n", self.name.as_deref().map(person_name_key));
        put("co", self.company_name.as_deref().map(name_key));
        if parts.is_empty() {
            return None;
        }
        let mut out = parts.join("\u{1f}");
        if out.len() > 2000 {
            let mut end = 2000;
            while !out.is_char_boundary(end) {
                end -= 1;
            }
            out.truncate(end);
        }
        Some(out)
    }
}

/// The people a batch of rows can match, looked up by every key.
#[derive(Debug, Clone, Default)]
pub struct LookupIndex {
    people: Vec<ExistingPerson>,
    by_id: HashMap<Uuid, usize>,
    by_email: HashMap<String, Vec<usize>>,
    by_phone: HashMap<String, Vec<usize>>,
    by_apollo: HashMap<String, Vec<usize>>,
    by_apollo_person: HashMap<String, Vec<usize>>,
    by_linkedin: HashMap<String, Vec<usize>>,
    by_name: HashMap<String, Vec<usize>>,
    /// Email keys of the studio's client contacts, among those of the rows and people here.
    client_emails: HashSet<String>,
}

impl LookupIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// The email keys that are a client's sign-in.
    pub fn set_client_emails(&mut self, keys: impl IntoIterator<Item = String>) {
        self.client_emails = keys.into_iter().collect();
    }

    /// Every email key of the people here.
    pub fn email_keys(&self) -> impl Iterator<Item = &String> {
        self.by_email.keys()
    }

    /// Is the row a client's contact: by its own email, or through the lead it is (found by
    /// LinkedIn or an Apollo id, not by a number two people can share)?
    pub fn is_client_contact(&self, row: &MappedRow) -> bool {
        if self.client_emails.is_empty() {
            return false;
        }
        let client = |e: Option<&str>| {
            e.and_then(email_key)
                .is_some_and(|k| self.client_emails.contains(&k))
        };
        client(row.email.as_deref())
            || self
                .candidates(row)
                .iter()
                .any(|(p, by)| *by != By::Phone && client(p.email.as_deref()))
    }

    /// Add a person (or replace the one with the same id).
    pub fn add(&mut self, person: ExistingPerson) {
        if let Some(i) = self.by_id.get(&person.id).copied() {
            self.people[i] = person;
            self.reindex();
            return;
        }
        let i = self.people.len();
        self.by_id.insert(person.id, i);
        self.index_one(i, &person);
        self.people.push(person);
    }

    fn reindex(&mut self) {
        self.by_email.clear();
        self.by_phone.clear();
        self.by_apollo.clear();
        self.by_apollo_person.clear();
        self.by_linkedin.clear();
        self.by_name.clear();
        let people = std::mem::take(&mut self.people);
        for (i, p) in people.iter().enumerate() {
            self.index_one(i, p);
        }
        self.people = people;
    }

    fn index_one(&mut self, i: usize, p: &ExistingPerson) {
        if let Some(e) = p.email.as_deref().and_then(email_key) {
            self.by_email.entry(e).or_default().push(i);
        }
        for ph in &p.phones {
            self.by_phone.entry(ph.clone()).or_default().push(i);
        }
        if let Some(a) = &p.apollo_id {
            self.by_apollo.entry(a.clone()).or_default().push(i);
        }
        if let Some(a) = &p.apollo_person_id {
            self.by_apollo_person.entry(a.clone()).or_default().push(i);
        }
        if let Some(l) = p.linkedin_url.as_deref().and_then(linkedin_key) {
            self.by_linkedin.entry(l).or_default().push(i);
        }
        if let Some(k) = name_company_key(Some(&p.name), p.company_name.as_deref()) {
            self.by_name.entry(k).or_default().push(i);
        }
    }

    pub fn person(&self, id: Uuid) -> Option<&ExistingPerson> {
        self.by_id.get(&id).map(|&i| &self.people[i])
    }

    pub fn len(&self) -> usize {
        self.people.len()
    }

    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    /// Everyone the row can be, in the order of the check (email, LinkedIn, Apollo contact id,
    /// Apollo person id, phone), each once, with how they were found first. A shared mailbox
    /// (`info@`) finds only people whose name agrees with the row's.
    pub fn candidates<'a>(&'a self, row: &MappedRow) -> Vec<(&'a ExistingPerson, By)> {
        let mut found: Vec<(&'a ExistingPerson, By)> = Vec::new();
        if let (Some(raw), Some(e)) = (row.email.as_deref(), row_email_key(row)) {
            if is_role_email(raw) {
                let named = row.name.as_deref();
                for &i in self.by_email.get(&e).into_iter().flatten() {
                    let p = &self.people[i];
                    if named.is_some_and(|n| names_agree(n, &p.name))
                        && !found.iter().any(|(q, _)| q.id == p.id)
                    {
                        found.push((p, By::Email));
                    }
                }
            } else {
                self.collect(self.by_email.get(&e), By::Email, &mut found);
            }
        }
        if let Some(l) = row.linkedin_url.as_deref().and_then(linkedin_key) {
            self.collect(self.by_linkedin.get(&l), By::Linkedin, &mut found);
        }
        if let Some(a) = &row.apollo_id {
            self.collect(self.by_apollo.get(a), By::Apollo, &mut found);
        }
        if let Some(a) = &row.apollo_person_id {
            self.collect(self.by_apollo_person.get(a), By::ApolloPerson, &mut found);
        }
        // Only the person's own number identifies them: a company's switchboard is shared.
        if let Some(ph) = &row.phone {
            self.collect(self.by_phone.get(ph), By::Phone, &mut found);
        }
        found
    }

    /// People of the row's name at the row's company.
    pub fn same_name_at_company<'a>(&'a self, row: &MappedRow) -> Vec<&'a ExistingPerson> {
        name_company_key(row.name.as_deref(), row.company_name.as_deref())
            .and_then(|k| self.by_name.get(&k))
            .into_iter()
            .flatten()
            .map(|&i| &self.people[i])
            .collect()
    }

    /// The people a review row is shown beside: its candidates, else the same name at the
    /// same company.
    pub fn review_matches(&self, row: &MappedRow) -> Vec<Uuid> {
        let found: Vec<Uuid> = self.candidates(row).iter().map(|(p, _)| p.id).collect();
        if !found.is_empty() {
            return found;
        }
        self.same_name_at_company(row)
            .iter()
            .map(|p| p.id)
            .collect()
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

/// The match of a row. Order: email, LinkedIn, Apollo ids, phone; then a name at the company.
///
/// - a client's contact, whoever else the row may be: [`ReviewReason::ClientContact`];
/// - several people: [`ReviewReason::MatchesTwoPeople`];
/// - one person found by phone alone, with another name or another email:
///   [`ReviewReason::NameDiffersOnPhoneMatch`];
/// - one person, found by more than a number, whom the file has at another company:
///   [`ReviewReason::MovedCompany`] (before a status doubt, which can be closed in bulk);
/// - one person whose status the file would change: [`ReviewReason::StatusWouldChange`];
/// - nobody by any key, and one person of the same name at the same company: a repeat when the
///   row has nothing else that says who it is, else [`ReviewReason::SameNameAtCompany`];
/// - nobody, and a number that is not a number: [`ReviewReason::BadNumber`];
/// - an email that is not an email, on a row that would be added or would fill a person with
///   no email: [`ReviewReason::BadEmail`] (the value is never dropped silently);
/// - otherwise a repeat of that one person, or new.
pub fn decide(row: &MappedRow, index: &LookupIndex) -> Match {
    if index.is_client_contact(row) {
        return Match::Review(ReviewReason::ClientContact);
    }
    let found = index.candidates(row);
    let m = match found.as_slice() {
        [] => match index.same_name_at_company(row).as_slice() {
            [] => {
                if row.has_bad_number_only() {
                    return Match::Review(ReviewReason::BadNumber);
                }
                Match::New
            }
            [p] if !row.has_identity() => {
                // A number written that is not a number is never dropped silently.
                if row.has_bad_number_only() {
                    return Match::Review(ReviewReason::BadNumber);
                }
                if status_would_change(row, p) {
                    return Match::Review(ReviewReason::StatusWouldChange);
                }
                Match::Repeat {
                    person: p.id,
                    by: By::NameAtCompany,
                }
            }
            [_] => return Match::Review(ReviewReason::SameNameAtCompany),
            _ => return Match::Review(ReviewReason::MatchesTwoPeople),
        },
        [(p, by)] => {
            if *by == By::Phone && identity_doubtful(row, p) {
                return Match::Review(ReviewReason::NameDiffersOnPhoneMatch);
            }
            if *by != By::Phone && moved(row, p) {
                return Match::Review(ReviewReason::MovedCompany);
            }
            if status_would_change(row, p) {
                return Match::Review(ReviewReason::StatusWouldChange);
            }
            Match::Repeat {
                person: p.id,
                by: *by,
            }
        }
        _ => return Match::Review(ReviewReason::MatchesTwoPeople),
    };
    if row.raw_email.is_some() {
        let fills_nobody = match &m {
            Match::Repeat { person, .. } => index
                .person(*person)
                .is_some_and(|p| p.email.as_deref().is_some_and(|e| !e.trim().is_empty())),
            _ => false,
        };
        if !fills_nobody {
            return Match::Review(ReviewReason::BadEmail);
        }
    }
    m
}

fn identity_doubtful(row: &MappedRow, p: &ExistingPerson) -> bool {
    let email_differs = matches!((row.email.as_deref().and_then(email_key), p.email.as_deref().and_then(email_key)),
        (Some(a), Some(b)) if a != b);
    let name_differs = row
        .name
        .as_deref()
        .is_some_and(|n| !names_agree(n, &p.name));
    email_differs || name_differs
}

fn moved(row: &MappedRow, p: &ExistingPerson) -> bool {
    company_moved(
        p.company_name.as_deref(),
        p.company_website.as_deref(),
        row.company_name.as_deref(),
        row.website.as_deref(),
    )
}

fn status_would_change(row: &MappedRow, p: &ExistingPerson) -> bool {
    match row.status.as_deref() {
        // A row that says RE is a repeat by its own word; FU (and the old UNKNOWN) only says
        // the lead is fresh. Neither changes a status.
        None | Some("RE") | Some("FU") | Some("UNKNOWN") => false,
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
    /// No mobile: no number at all, or only landline, toll-free and company numbers (the owner,
    /// 23 Dec: such rows are left out, never brought in as "No number found").
    NoNumber,
    /// Nothing in the row that identifies anyone.
    Empty,
    /// The sales lead left this row out in an earlier import, for the same doubt.
    DecidedBefore,
}

impl SkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::NoNumber => "no_number",
            SkipReason::Empty => "empty",
            SkipReason::DecidedBefore => "decided_before",
        }
    }
}

/// What the writer does with a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Skip(SkipReason),
    /// Make a person (always with a mobile).
    Create,
    Merge {
        person: Uuid,
        by: By,
    },
    Review(ReviewReason),
}

/// [`decide`] plus the rows that never get that far. A new person needs a mobile: a row with
/// none, or whose only number is not a number, is left out (the owner, 23 Dec).
pub fn plan(row: &MappedRow, index: &LookupIndex) -> Plan {
    if row.is_empty() {
        return Plan::Skip(SkipReason::Empty);
    }
    match decide(row, index) {
        Match::Review(ReviewReason::BadNumber) => Plan::Skip(SkipReason::NoNumber),
        Match::Review(r) => Plan::Review(r),
        Match::Repeat { person, by } => Plan::Merge { person, by },
        Match::New if row.main_phone().is_some() => Plan::Create,
        Match::New => Plan::Skip(SkipReason::NoNumber),
    }
}

/// A decision the sales lead made on a row like this one in an earlier import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    pub decision: Decision,
    /// The doubt the row had then.
    pub reason: ReviewReason,
    /// The lead it went to (merged into, added as, or the older of a repeat).
    pub person: Option<Uuid>,
}

/// What a remembered decision makes of a row that would wait for review again, or `None` to ask
/// again. A row left out is left out while its doubt is the same; a row that went to a lead goes
/// to that lead again while the lead is still one of its matches, filling blanks only (the
/// file's status and company are never taken from memory).
///
/// A moved person and a client's contact are asked about unless that very doubt was decided: a
/// decision about something else did not see it. A move that was made and has been undone by
/// hand since is asked again.
pub fn remembered_plan(r: &Remembered, now: ReviewReason, matches: &[Uuid]) -> Option<Plan> {
    if matches!(
        now,
        ReviewReason::MovedCompany | ReviewReason::ClientContact
    ) && r.reason != now
    {
        return None;
    }
    if r.decision == Decision::MoveCompany && now == ReviewReason::MovedCompany {
        return None;
    }
    match r.decision {
        Decision::Skip => (r.reason == now).then_some(Plan::Skip(SkipReason::DecidedBefore)),
        Decision::Merge | Decision::Create | Decision::MarkRepeat | Decision::MoveCompany => r
            .person
            .filter(|p| matches.contains(p))
            .map(|p| Plan::Merge {
                person: p,
                by: By::Remembered,
            }),
    }
}

/// The one rule of "Close safe conflicts" in the review queue. A row is safe to close without a
/// person looking when closing it can lose nothing and overwrite nothing: its only doubt is that
/// the file has another status for exactly one lead. It is merged into that lead, which keeps
/// its own status; only empty fields are filled, as for any repeat. Every other doubt (two
/// leads, another name on a number, a bad number or email, the same name at a company, a moved
/// person, a client's contact, a failed
/// save) needs a person.
pub fn safe_to_close(reason: ReviewReason, matches: usize, row: &MappedRow) -> bool {
    reason == ReviewReason::StatusWouldChange && matches == 1 && row.raw_email.is_none()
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
    fn a_fresh_status_in_the_file_changes_nothing() {
        let p = person(1, "Anita Rao", Some("a@x.example"), None, "CB");
        let mut r = row("Anita Rao", Some("a@x.example"), None);
        for says_nothing in ["FU", "UNKNOWN", "RE"] {
            r.status = Some(says_nothing.into());
            assert!(!status_would_change(&r, &p), "{says_nothing}");
        }
        r.status = Some("NI".into());
        assert!(status_would_change(&r, &p));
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
        // With a good company number the row is no doubt (and is left out: no mobile).
        r.corporate_phone = Some("+912040001234".into());
        assert_eq!(decide(&r, &i), Match::New);
        assert_eq!(plan(&r, &i), Plan::Skip(SkipReason::NoNumber));
    }

    #[test]
    fn the_plan_skips_empty_rows_and_rows_without_a_number() {
        let i = LookupIndex::new();
        assert_eq!(
            plan(&MappedRow::default(), &i),
            Plan::Skip(SkipReason::Empty)
        );
        let nameonly = row("Anita", Some("a@x.example"), None);
        assert_eq!(plan(&nameonly, &i), Plan::Skip(SkipReason::NoNumber));
        let full = row("Anita", None, Some("+919876501234"));
        assert_eq!(plan(&full, &i), Plan::Create);
        // A landline, or only the company's number, is no mobile (the owner, 23 Dec).
        let land = row("Anita", None, Some("+918041234567"));
        assert_eq!(plan(&land, &i), Plan::Skip(SkipReason::NoNumber));
        let mut corp = row("Anita", None, None);
        corp.corporate_phone = Some("+919876501234".into());
        assert_eq!(plan(&corp, &i), Plan::Skip(SkipReason::NoNumber));
        // A number that is not a number is left out too, not asked about.
        let mut bad = row("Anita", None, None);
        bad.raw_phone = Some("12345".into());
        assert_eq!(plan(&bad, &i), Plan::Skip(SkipReason::NoNumber));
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
    fn emails_match_once_normalised() {
        let i = index(vec![person(
            1,
            "Anita Rao",
            Some("anita.rao@gmail.com"),
            None,
            "UNKNOWN",
        )]);
        for e in [
            "AnitaRao@googlemail.com",
            "anita.rao+apollo@gmail.com",
            " ANITA.RAO@GMAIL.COM ",
        ] {
            assert_eq!(
                decide(&row("Anita Rao", Some(e), None), &i),
                Match::Repeat {
                    person: Uuid::from_u128(1),
                    by: By::Email
                },
                "{e}"
            );
        }
    }

    #[test]
    fn a_shared_mailbox_only_matches_the_same_name() {
        let mut ravi = person(1, "Ravi Iyer", Some("info@acme.example"), None, "UNKNOWN");
        ravi.company_name = Some("Acme".into());
        let i = index(vec![ravi]);
        // Meera reads the same inbox: she is someone else.
        let meera = row(
            "Meera Nair",
            Some("info@acme.example"),
            Some("+919876500001"),
        );
        assert_eq!(decide(&meera, &i), Match::New);
        let again = row("Ravi K Iyer", Some("Info@Acme.example"), None);
        assert!(matches!(
            decide(&again, &i),
            Match::Repeat { by: By::Email, .. }
        ));
    }

    #[test]
    fn linkedin_and_apollo_person_ids_find_people() {
        let mut a = person(1, "Anita Rao", Some("anita@x.example"), None, "UNKNOWN");
        a.linkedin_url = Some("https://www.linkedin.com/in/anita-rao".into());
        let mut b = person(2, "Ravi Iyer", None, None, "UNKNOWN");
        b.apollo_person_id = Some("p-2".into());
        let i = index(vec![a, b]);
        let mut by_link = row("Anita Rao", Some("anita.personal@gmail.com"), None);
        by_link.linkedin_url = Some("in.linkedin.com/in/Anita-Rao/?trk=x".into());
        assert_eq!(
            decide(&by_link, &i),
            Match::Repeat {
                person: Uuid::from_u128(1),
                by: By::Linkedin
            }
        );
        let mut by_person = row("Ravi Iyer", None, None);
        by_person.apollo_id = Some("new-contact-id".into());
        by_person.apollo_person_id = Some("p-2".into());
        assert_eq!(
            decide(&by_person, &i),
            Match::Repeat {
                person: Uuid::from_u128(2),
                by: By::ApolloPerson
            }
        );
    }

    #[test]
    fn the_same_name_at_the_same_company() {
        let mut nnf = person(1, "Anita Rao", None, None, "NNF");
        nnf.company_name = Some("Brightleaf Appliances Pvt Ltd".into());
        let i = index(vec![nnf]);
        // A row with nothing else to know it by is the same person (a re-import of a sheet
        // brought in "without a number").
        let mut bare = row("anita  rao", None, None);
        bare.company_name = Some("Brightleaf Appliances".into());
        assert_eq!(
            decide(&bare, &i),
            Match::Repeat {
                person: Uuid::from_u128(1),
                by: By::NameAtCompany
            }
        );
        // A switchboard is not the person's own: still nothing that says who they are.
        bare.corporate_phone = Some("+912040001234".into());
        assert!(matches!(decide(&bare, &i), Match::Repeat { .. }));
        // With an email of their own it may be someone else: a person decides.
        let mut other = row("Anita Rao", Some("anita@brightleaf.example"), None);
        other.company_name = Some("Brightleaf Appliances Pvt. Ltd.".into());
        assert_eq!(
            decide(&other, &i),
            Match::Review(ReviewReason::SameNameAtCompany)
        );
        // A number that is not a number waits, never dropped by the merge.
        let mut bad = bare.clone();
        bad.corporate_phone = None;
        bad.raw_phone = Some("98765 0042".into());
        assert_eq!(decide(&bad, &i), Match::Review(ReviewReason::BadNumber));
        // Another company is another person.
        bare.company_name = Some("Northwind".into());
        assert_eq!(decide(&bare, &i), Match::New);
        // Two of the same name: a person decides.
        let mut twin = person(2, "Anita Rao", None, None, "NNF");
        twin.company_name = Some("Brightleaf Appliances".into());
        let j = index(vec![i.person(Uuid::from_u128(1)).unwrap().clone(), twin]);
        bare.company_name = Some("Brightleaf Appliances".into());
        assert_eq!(
            decide(&bare, &j),
            Match::Review(ReviewReason::MatchesTwoPeople)
        );
        assert_eq!(j.review_matches(&bare).len(), 2);
    }

    #[test]
    fn a_bad_email_waits_unless_the_person_has_one() {
        let i = index(vec![
            person(
                1,
                "Anita Rao",
                Some("a@x.example"),
                Some("+919876501234"),
                "UNKNOWN",
            ),
            person(2, "Ravi Iyer", None, Some("+919876500000"), "UNKNOWN"),
        ]);
        let mut r = row("Zed", None, Some("+919876509999"));
        r.raw_email = Some("zed@nowhere".into());
        assert_eq!(decide(&r, &i), Match::Review(ReviewReason::BadEmail));
        // Anita has an email: the bad one would add nothing.
        let mut a = row("Anita Rao", None, Some("+919876501234"));
        a.raw_email = Some("anita@".into());
        assert!(matches!(decide(&a, &i), Match::Repeat { .. }));
        // Ravi has none: the lead decides.
        let mut b = row("Ravi Iyer", None, Some("+919876500000"));
        b.raw_email = Some("ravi at x".into());
        assert_eq!(decide(&b, &i), Match::Review(ReviewReason::BadEmail));
    }

    #[test]
    fn a_moved_person_waits_before_any_status_doubt() {
        let mut a = person(
            1,
            "Anita Rao",
            Some("a@x.example"),
            Some("+919876501234"),
            "CB",
        );
        a.linkedin_url = Some("linkedin.com/in/anita-rao".into());
        a.company_name = Some("Acme Pvt Ltd".into());
        let i = index(vec![a]);
        let mut r = row("Anita Rao", Some("a@x.example"), None);
        r.company_name = Some("Beta".into());
        r.status = Some("NI".into());
        assert_eq!(decide(&r, &i), Match::Review(ReviewReason::MovedCompany));
        r.company_name = Some("ACME".into());
        assert_eq!(
            decide(&r, &i),
            Match::Review(ReviewReason::StatusWouldChange)
        );
        let mut l = row("Anita Rao", None, None);
        l.linkedin_url = Some("https://in.linkedin.com/in/anita-rao".into());
        l.company_name = Some("Beta".into());
        assert_eq!(decide(&l, &i), Match::Review(ReviewReason::MovedCompany));
        // A number alone does not say the person moved.
        let mut p = row("Anita Rao", None, Some("+919876501234"));
        p.company_name = Some("Beta".into());
        assert!(matches!(
            decide(&p, &i),
            Match::Repeat { by: By::Phone, .. }
        ));
    }

    #[test]
    fn a_clients_contact_waits_first() {
        let mut lead = person(
            1,
            "Kavya S",
            Some("kavya@gmail.com"),
            Some("+919876501234"),
            "CB",
        );
        lead.linkedin_url = Some("linkedin.com/in/kavya-s".into());
        let mut i = index(vec![lead]);
        i.set_client_emails(["kavya@gmail.com".to_string()]);
        let held = Match::Review(ReviewReason::ClientContact);
        assert_eq!(
            decide(&row("K", Some("Kavya+x@googlemail.com"), None), &i),
            held
        );
        let mut l = row("Kavya S", Some("k@new.example"), None);
        l.linkedin_url = Some("linkedin.com/in/kavya-s/".into());
        assert_eq!(decide(&l, &i), held);
        assert_eq!(i.review_matches(&l), [Uuid::from_u128(1)]);
        assert_eq!(
            decide(
                &row("Other", Some("o@new.example"), Some("+919876500009")),
                &i
            ),
            Match::New
        );
    }

    #[test]
    fn a_move_or_a_clients_contact_is_remembered_only_for_itself() {
        use ReviewReason::{ClientContact, MovedCompany, StatusWouldChange};
        let p = Uuid::from_u128(7);
        let r = |decision, reason| Remembered {
            decision,
            reason,
            person: Some(p),
        };
        let merged = Some(Plan::Merge {
            person: p,
            by: By::Remembered,
        });
        for now in [MovedCompany, ClientContact] {
            assert_eq!(remembered_plan(&r(Decision::Merge, now), now, &[p]), merged);
            assert_eq!(
                remembered_plan(&r(Decision::Merge, StatusWouldChange), now, &[p]),
                None
            );
        }
        // Moved, and moved back by hand since: asked again. Another doubt: the same lead.
        let moved = r(Decision::MoveCompany, MovedCompany);
        assert_eq!(remembered_plan(&moved, MovedCompany, &[p]), None);
        assert_eq!(remembered_plan(&moved, StatusWouldChange, &[p]), merged);
    }

    #[test]
    fn remembered_decisions() {
        let p = Uuid::from_u128(7);
        let skip = Remembered {
            decision: Decision::Skip,
            reason: ReviewReason::NameDiffersOnPhoneMatch,
            person: None,
        };
        assert_eq!(
            remembered_plan(&skip, ReviewReason::NameDiffersOnPhoneMatch, &[p]),
            Some(Plan::Skip(SkipReason::DecidedBefore))
        );
        assert_eq!(
            remembered_plan(&skip, ReviewReason::MatchesTwoPeople, &[p]),
            None,
            "a new doubt is asked again"
        );
        let created = Remembered {
            decision: Decision::Create,
            reason: ReviewReason::NameDiffersOnPhoneMatch,
            person: Some(p),
        };
        assert_eq!(
            remembered_plan(
                &created,
                ReviewReason::MatchesTwoPeople,
                &[Uuid::from_u128(1), p]
            ),
            Some(Plan::Merge {
                person: p,
                by: By::Remembered
            })
        );
        assert_eq!(
            remembered_plan(
                &created,
                ReviewReason::MatchesTwoPeople,
                &[Uuid::from_u128(1)]
            ),
            None,
            "the lead is no longer a match"
        );
    }

    #[test]
    fn only_a_status_doubt_on_one_lead_is_safe_to_close() {
        let r = row("Anita", None, None);
        assert!(safe_to_close(ReviewReason::StatusWouldChange, 1, &r));
        assert!(!safe_to_close(ReviewReason::StatusWouldChange, 2, &r));
        for reason in ReviewReason::ALL {
            if reason != ReviewReason::StatusWouldChange {
                assert!(!safe_to_close(reason, 1, &r), "{reason:?}");
            }
        }
        let mut bad = r.clone();
        bad.raw_email = Some("x".into());
        assert!(!safe_to_close(ReviewReason::StatusWouldChange, 1, &bad));
    }

    #[test]
    fn a_fingerprint_is_who_the_row_is() {
        let mut a = row(
            "Anita Rao",
            Some("Anita.Rao@Gmail.com"),
            Some("+919876501234"),
        );
        a.job_title = Some("Head of Sales".into());
        let mut b = row(
            "anita rao",
            Some("anitarao@googlemail.com"),
            Some("+919876501234"),
        );
        b.job_title = Some("CEO".into());
        assert_eq!(
            a.fingerprint(),
            b.fingerprint(),
            "a new title is the same row"
        );
        b.email = Some("other@x.example".into());
        assert_ne!(a.fingerprint(), b.fingerprint());
        assert_eq!(MappedRow::default().fingerprint(), None);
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
