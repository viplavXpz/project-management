//! The rules, with no database in them: what Twenty's values become in the portal.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveTime, TimeZone, Utc};
use domain::sales::phone::{Phone, parse_phone, zone_for_country};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::engine::Fields;
use crate::report::SplitCompany;
use crate::source::{Call, Link, Note, Person, RawPhone, Snapshot};

/// India has no daylight saving: a fixed offset is exact.
pub fn ist() -> FixedOffset {
    FixedOffset::east_opt(5 * 3600 + 30 * 60).expect("valid offset")
}

/// A calendar day and a wall-clock time in Asia/Kolkata as an instant.
pub fn ist_instant(date: NaiveDate, time: NaiveTime) -> DateTime<Utc> {
    ist()
        .from_local_datetime(&date.and_time(time))
        .single()
        .expect("a fixed offset has no gaps")
        .with_timezone(&Utc)
}

/// What the portal knows, loaded before the steps that need it.
#[derive(Debug, Clone, Default)]
pub struct Lookups {
    /// Sales accounts (users with a sales grant) by lower-case email.
    pub reps: HashMap<String, Uuid>,
    /// Every user of the studio by lower-case email (note authors).
    pub users: HashMap<String, Uuid>,
    /// Status code -> lane.
    pub statuses: HashMap<String, String>,
    /// import list name -> portal list id
    pub lists: HashMap<String, Uuid>,
    /// Twenty id -> portal id
    pub companies: HashMap<Uuid, Uuid>,
    pub people: HashMap<Uuid, Uuid>,
}

pub struct Members<'a> {
    by_id: HashMap<Uuid, &'a str>,
}

impl<'a> Members<'a> {
    pub fn new(snap: &'a Snapshot) -> Self {
        Members {
            by_id: snap
                .members
                .iter()
                .filter_map(|m| m.email.as_deref().map(|e| (m.id, e)))
                .collect(),
        }
    }
    pub fn email(&self, id: Uuid) -> Option<&'a str> {
        self.by_id.get(&id).copied()
    }
}

// ---------------------------------------------------------------- owners

/// The person's one Twenty owner: the primary assignee, else the oldest remaining assignee link.
pub fn twenty_owner(p: &Person, links: &HashMap<Uuid, Vec<&Link>>) -> Option<Uuid> {
    p.assignee_id.or_else(|| {
        links
            .get(&p.id)
            .and_then(|ls| ls.iter().min_by_key(|l| (l.created_at, l.member)))
            .map(|l| l.member)
    })
}

pub fn links_by_person(snap: &Snapshot) -> HashMap<Uuid, Vec<&Link>> {
    let mut m: HashMap<Uuid, Vec<&Link>> = HashMap::new();
    for l in &snap.links {
        m.entry(l.person).or_default().push(l);
    }
    m
}

/// What a person's rep is in the portal. `Err(email-or-id)` when the Twenty owner has no sales
/// account here; `Ok(None)` when the person has no owner in Twenty.
pub fn person_rep(
    p: &Person,
    links: &HashMap<Uuid, Vec<&Link>>,
    members: &Members,
    lookups: &Lookups,
) -> std::result::Result<Option<(Uuid, String)>, String> {
    let Some(member) = twenty_owner(p, links) else {
        return Ok(None);
    };
    match members.email(member) {
        Some(email) => match lookups.reps.get(email) {
            Some(user) => Ok(Some((*user, email.to_owned()))),
            None => Err(email.to_owned()),
        },
        None => Err(format!("member {member}")),
    }
}

fn activity(p: &Person) -> DateTime<Utc> {
    [Some(p.updated_at), p.last_call_at, p.last_note_at]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or_default()
}

pub struct OwnerChoice {
    pub owner: Option<Uuid>,
    pub split: Option<SplitCompany>,
}

/// The rep with the most people at the company; a tie goes to the rep with the most recent
/// activity there, then to the earlier email. `reps` holds each person's rep (if any).
pub fn choose_company_owner(
    company_twenty_id: Uuid,
    people: &[(&Person, Option<(Uuid, String)>)],
) -> OwnerChoice {
    struct Tally {
        user: Uuid,
        n: u64,
        latest: DateTime<Utc>,
    }
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    for (p, rep) in people {
        let Some((user, email)) = rep else { continue };
        let t = tallies.entry(email.clone()).or_insert(Tally {
            user: *user,
            n: 0,
            latest: DateTime::<Utc>::default(),
        });
        t.n += 1;
        t.latest = t.latest.max(activity(p));
    }
    // BTreeMap order is by email, so the first best in this scan wins the last tie-break.
    let mut best: Option<(&String, &Tally)> = None;
    for (email, t) in &tallies {
        let better = match best {
            None => true,
            Some((_, b)) => (t.n, t.latest) > (b.n, b.latest),
        };
        if better {
            best = Some((email, t));
        }
    }
    let split = (tallies.len() > 1).then(|| SplitCompany {
        company_twenty_id: company_twenty_id.to_string(),
        owners: tallies.iter().map(|(e, t)| (e.clone(), t.n)).collect(),
        chosen: best.map(|(e, _)| e.clone()),
    });
    OwnerChoice {
        owner: best.map(|(_, t)| t.user),
        split,
    }
}

// ---------------------------------------------------------------- phones

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneOut {
    pub e164: String,
    pub is_main: bool,
    pub raw: Option<String>,
    pub valid: bool,
    pub country: Option<String>,
}

fn parse_raw(r: &RawPhone) -> std::result::Result<Phone, String> {
    let number = r.number.trim();
    let region = if r.country.len() == 2 {
        r.country.to_ascii_uppercase()
    } else {
        "IN".to_owned()
    };
    let shown = if !number.starts_with('+') && !r.calling.is_empty() {
        format!("{} {}", r.calling, number)
    } else {
        number.to_owned()
    };
    let attempts: Vec<(String, Option<&str>)> = if number.starts_with('+') {
        vec![(number.to_owned(), None)]
    } else if !r.calling.is_empty() {
        vec![
            (format!("{}{}", r.calling, number), None),
            (number.to_owned(), Some(region.as_str())),
        ]
    } else {
        vec![(number.to_owned(), Some(region.as_str()))]
    };
    for (raw, default) in attempts {
        if let Ok(p) = parse_phone(&raw, default) {
            return Ok(p);
        }
    }
    Err(shown)
}

/// The person's numbers: primary first (it is the main one), then additional, then the
/// corporate number. Repeats are dropped. An invalid number is kept as text.
pub fn phones_of(p: &Person) -> Vec<PhoneOut> {
    let mut raws: Vec<RawPhone> = Vec::new();
    if let Some(ph) = &p.phone {
        raws.push(ph.clone());
    }
    raws.extend(p.additional_phones.iter().cloned());
    if let Some(c) = &p.corporate_phone {
        raws.push(RawPhone {
            number: c.clone(),
            country: String::new(),
            calling: String::new(),
        });
    }
    let mut out: Vec<PhoneOut> = Vec::new();
    for r in &raws {
        let item = match parse_raw(r) {
            Ok(ph) => PhoneOut {
                country: ph.country_str().map(str::to_owned),
                e164: ph.e164,
                is_main: false,
                raw: None,
                valid: true,
            },
            Err(shown) => PhoneOut {
                e164: shown.clone(),
                is_main: false,
                raw: Some(shown),
                valid: false,
                country: None,
            },
        };
        if !out.iter().any(|o| o.e164 == item.e164) {
            out.push(item);
        }
    }
    if let Some(first) = out.first_mut() {
        first.is_main = true;
    }
    out
}

// ---------------------------------------------------------------- dates

/// Port of the old CRM's `normalizeMeetingTime`: 24-hour `HH:mm`, or `None` when unreadable.
pub fn parse_meeting_time(raw: &str) -> Option<NaiveTime> {
    let raw = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = raw.to_lowercase();
    let (body, meridian) = if let Some(b) = lower.strip_suffix("am") {
        (b.trim_end(), Some(false))
    } else if let Some(b) = lower.strip_suffix("pm") {
        (b.trim_end(), Some(true))
    } else {
        (lower.as_str(), None)
    };
    let (h, m) = match body.split_once(':') {
        Some((h, m)) => (h, m),
        None => (body, "0"),
    };
    if h.is_empty() || h.len() > 2 || !h.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if m.len() != 1 && m.len() != 2 || !m.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if body.contains(':') && m.len() != 2 {
        return None;
    }
    let mut hour: u32 = h.parse().ok()?;
    let minute: u32 = m.parse().ok()?;
    if hour > 23 || minute > 59 || (meridian.is_some() && hour > 12) {
        return None;
    }
    match meridian {
        Some(false) => hour %= 12,
        Some(true) => hour = hour % 12 + 12,
        None => {
            if h.len() == 1 && (1..=6).contains(&hour) {
                hour += 12;
            }
        }
    }
    NaiveTime::from_hms_opt(hour, minute, 0)
}

pub struct Meeting {
    pub at: DateTime<Utc>,
    /// No readable time of day in Twenty: noon was used.
    pub assumed_time: bool,
}

/// Twenty's meeting date and `HH:mm` text as one instant in Asia/Kolkata.
pub fn meeting_at(date: Option<NaiveDate>, time: Option<&str>) -> Option<Meeting> {
    let date = date?;
    let parsed = time.and_then(parse_meeting_time);
    let noon = NaiveTime::from_hms_opt(12, 0, 0).expect("noon");
    Some(Meeting {
        at: ist_instant(date, parsed.unwrap_or(noon)),
        assumed_time: parsed.is_none(),
    })
}

/// A Twenty date-only value as the start of that day in Asia/Kolkata.
pub fn day_start(date: NaiveDate) -> DateTime<Utc> {
    ist_instant(date, NaiveTime::MIN)
}

// ---------------------------------------------------------------- people

pub struct PersonPlan {
    pub fields: Fields,
    pub phones: Vec<PhoneOut>,
    pub name_filled: bool,
    pub status_unknown_code: bool,
    pub meeting_time_assumed: bool,
}

fn s(v: &Option<String>) -> Value {
    v.as_ref().map_or(Value::Null, |x| json!(x))
}

fn date_json(d: Option<NaiveDate>) -> Value {
    d.map_or(Value::Null, |d| json!(d.to_string()))
}

fn ts_json(d: Option<DateTime<Utc>>) -> Value {
    d.map_or(Value::Null, |d| {
        json!(d.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
    })
}

/// Every copied field of one person. `company` and `owner` are the portal's answers (the
/// owner is the person's own rep).
pub fn person_plan(
    p: &Person,
    lookups: &Lookups,
    company: Option<Uuid>,
    owner: Option<Uuid>,
) -> PersonPlan {
    let phones = phones_of(p);
    let mut name = format!("{} {}", p.first, p.last).trim().to_owned();
    let mut name_filled = false;
    if name.is_empty() {
        name_filled = true;
        name = p
            .email
            .clone()
            .or_else(|| phones.first().map(|ph| ph.e164.clone()))
            .unwrap_or_else(|| "No name".to_owned());
    }
    // UNFIT was merged into IRRELEVANT.
    let said = p
        .status
        .as_deref()
        .map(|c| if c == "UNFIT" { "IRRELEVANT" } else { c });
    let (status, status_unknown_code) = match said {
        None | Some("UNKNOWN") => ("FU".to_owned(), false),
        Some(code) if lookups.statuses.contains_key(code) => (code.to_owned(), false),
        Some(_) => ("FU".to_owned(), true),
    };
    let lane = lookups
        .statuses
        .get(&status)
        .cloned()
        .unwrap_or_else(|| "working".into());
    let country = phones
        .iter()
        .find(|ph| ph.valid)
        .and_then(|ph| ph.country.clone());
    let time_zone = country.as_deref().and_then(zone_for_country);
    let meeting = meeting_at(p.meeting_date, p.meeting_time.as_deref());
    let last_call = p
        .last_call_at
        .or_else(|| p.latest_call_date.or(p.call_date).map(day_start));
    let list = p
        .import_list_name
        .as_ref()
        .and_then(|n| lookups.lists.get(n));
    let email = p.email.as_ref().map(|e| e.to_lowercase());

    let mut f = Fields::new();
    f.insert(
        "company_id".into(),
        company.map_or(Value::Null, |c| json!(c)),
    );
    f.insert("owner_id".into(), owner.map_or(Value::Null, |o| json!(o)));
    f.insert("name".into(), json!(name));
    f.insert("job_title".into(), s(&p.job_title));
    f.insert("email".into(), email.map_or(Value::Null, |e| json!(e)));
    f.insert("linkedin_url".into(), s(&p.linkedin));
    f.insert("location".into(), s(&p.location));
    f.insert("country".into(), country.map_or(Value::Null, |c| json!(c)));
    f.insert(
        "time_zone".into(),
        time_zone.map_or(Value::Null, |z| json!(z)),
    );
    f.insert("status".into(), json!(status));
    f.insert("lane".into(), json!(lane));
    f.insert("follow_up_on".into(), date_json(p.follow_up_date));
    f.insert("meeting_at".into(), ts_json(meeting.as_ref().map(|m| m.at)));
    f.insert("meeting_remarks".into(), s(&p.meeting_remarks));
    f.insert("lead_date".into(), date_json(p.lead_date));
    f.insert("data_source".into(), s(&p.data_source));
    f.insert("lead_category".into(), s(&p.lead_category));
    f.insert("list_id".into(), list.map_or(Value::Null, |l| json!(l)));
    f.insert("apollo_id".into(), s(&p.apollo_id));
    f.insert("tries".into(), json!(p.call_attempts.unwrap_or(0)));
    f.insert("last_try_at".into(), ts_json(last_call));
    f.insert("last_call_at".into(), ts_json(last_call));
    let wa = p
        .needs_reply_whatsapp
        .then_some(p.needs_reply_whatsapp_at)
        .flatten();
    let em = p
        .needs_reply_email
        .then_some(p.needs_reply_email_at)
        .flatten();
    f.insert("needs_whatsapp_at".into(), ts_json(wa));
    f.insert("needs_whatsapp_last_at".into(), ts_json(wa));
    f.insert("needs_email_at".into(), ts_json(em));
    f.insert("needs_email_last_at".into(), ts_json(em));
    f.insert(
        "needs_preview".into(),
        if wa.is_some() || em.is_some() {
            s(&p.needs_reply_preview)
        } else {
            Value::Null
        },
    );
    f.insert("created_at".into(), ts_json(Some(p.created_at)));
    PersonPlan {
        fields: f,
        phones,
        name_filled,
        status_unknown_code,
        meeting_time_assumed: meeting.is_some_and(|m| m.assumed_time),
    }
}

/// Segment, website and so on of a company, borrowed from its people (Twenty keeps them on
/// the person).
pub fn first_some<'a>(
    people: &[&'a Person],
    f: impl Fn(&'a Person) -> Option<&'a String>,
) -> Option<String> {
    let mut ordered: Vec<&&Person> = people.iter().collect();
    ordered.sort_by_key(|p| (p.created_at, p.id));
    ordered.into_iter().find_map(|p| f(p).cloned())
}

// ---------------------------------------------------------------- notes

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `12 Oct 2026 - Invalid no` -> (12 Oct 2026, "Invalid no"); `12 Oct 2026` -> (date, "").
pub fn parse_note_title(title: &str) -> Option<(NaiveDate, String)> {
    let (head, remark) = match title.split_once(" - ") {
        Some((h, r)) => (h, r.trim().to_owned()),
        None => (title, String::new()),
    };
    let mut it = head.trim().split(' ');
    let day: u32 = it.next()?.parse().ok()?;
    let month_text = it.next()?;
    let month = MONTHS.iter().position(|m| *m == month_text)? as u32 + 1;
    let year_text = it.next()?;
    if it.next().is_some() || year_text.len() != 4 {
        return None;
    }
    let year: i32 = year_text.parse().ok()?;
    Some((NaiveDate::from_ymd_opt(year, month, day)?, remark))
}

pub struct NotePlan {
    pub at: DateTime<Utc>,
    pub text: String,
    pub dated_title: bool,
}

/// The text and date a Twenty note becomes. A dated call-note title keeps its date (with the
/// time of day the note was written); the text is the full body, or the title's remark.
pub fn plan_note(n: &Note) -> Option<NotePlan> {
    let dated = parse_note_title(&n.title);
    let (at, text) = match &dated {
        Some((date, remark)) => {
            let time = n.created_at.with_timezone(&ist()).time();
            let text = if n.body.is_empty() {
                remark.clone()
            } else {
                n.body.clone()
            };
            (ist_instant(*date, time), text)
        }
        None => {
            let text = match (n.title.is_empty(), n.body.is_empty()) {
                (true, _) => n.body.clone(),
                (false, true) => n.title.clone(),
                (false, false) if n.body == n.title => n.title.clone(),
                (false, false) => format!("{}\n\n{}", n.title, n.body),
            };
            (n.created_at, text)
        }
    };
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(NotePlan {
        at,
        text,
        dated_title: dated.is_some(),
    })
}

/// `5 Oct 2026` in Asia/Kolkata.
pub fn day_label(at: DateTime<Utc>) -> String {
    let d = at.with_timezone(&ist()).date_naive();
    format!("{} {} {}", d.day(), MONTHS[d.month0() as usize], d.year())
}

pub const REMARKS_HEADING: &str = "Remarks carried over from Twenty";

// ---------------------------------------------------------------- calls

/// The portal's result for Twenty's call status; `None` for a call that never finished.
pub fn call_result(status: Option<&str>) -> Option<&'static str> {
    match status.map(str::to_ascii_uppercase).as_deref() {
        Some("COMPLETED") => Some("answered"),
        Some("NO_ANSWER") => Some("no_answer"),
        Some("BUSY") => Some("busy"),
        Some("MISSED") => Some("missed"),
        Some("FAILED") | Some("CANCELED") | Some("CANCELLED") => Some("failed"),
        _ => None,
    }
}

/// The customer's number of a call: the number dialled (out) or the caller (in).
pub fn call_number(c: &Call) -> Option<String> {
    let raw = if c.direction == "IN" { &c.from } else { &c.to };
    let raw = raw.as_ref()?;
    Some(match parse_phone(raw, Some("IN")) {
        Ok(p) => p.e164,
        Err(_) => raw.clone(),
    })
}

/// The call's one-line timeline summary.
pub fn call_summary(c: &Call, result: Option<&str>) -> String {
    let way = if c.direction == "IN" {
        "Incoming call"
    } else {
        "Call"
    };
    let what = match result {
        Some("answered") => match c.talk_s.or(c.duration_s) {
            Some(s) if s >= 60 => format!("answered, {} min", s / 60),
            Some(s) => format!("answered, {s} s"),
            None => "answered".to_owned(),
        },
        Some("no_answer") => "no answer".to_owned(),
        Some("busy") => "busy".to_owned(),
        Some("missed") => "missed".to_owned(),
        Some("failed") => "did not connect".to_owned(),
        _ => "not finished".to_owned(),
    };
    format!("{way}: {what}")
}

// ---------------------------------------------------------------- suppressions

/// What a suppression reason does to the person's flags: (email_opt_out, email_bounced).
pub fn suppression_flags(reason: &str) -> (bool, bool) {
    match reason {
        "BOUNCE" | "COMPLAINT" => (false, true),
        // MANUAL and UNSUBSCRIBE (and anything unknown: never mail someone by mistake).
        _ => (true, false),
    }
}
