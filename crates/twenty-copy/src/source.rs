//! Reading Twenty. Everything is read once, up front, over a read-only connection, into
//! plain structs. Columns that an older Twenty backup does not have read as null.

use std::collections::HashSet;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::{Error, Result};

/// Open the Twenty database: read-only, UTC, a couple of connections.
pub async fn connect(url: &str) -> Result<PgPool> {
    let options =
        PgConnectOptions::from_str(url).map_err(|e| Error::Other(format!("twenty url: {e}")))?;
    connect_with(options).await
}

pub async fn connect_with(options: PgConnectOptions) -> Result<PgPool> {
    let options = options.options([("default_transaction_read_only", "on"), ("timezone", "UTC")]);
    Ok(PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await?)
}

#[derive(Debug, Clone)]
pub struct Member {
    pub id: Uuid,
    pub email: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Company {
    pub id: Uuid,
    pub name: String,
    pub deleted: bool,
    pub created_at: DateTime<Utc>,
    pub website: Option<String>,
    pub city: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPhone {
    pub number: String,
    pub country: String,
    pub calling: String,
}

#[derive(Debug, Clone)]
pub struct Person {
    pub id: Uuid,
    pub deleted: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub first: String,
    pub last: String,
    pub email: Option<String>,
    pub additional_emails: usize,
    pub linkedin: Option<String>,
    pub job_title: Option<String>,
    pub phone: Option<RawPhone>,
    pub additional_phones: Vec<RawPhone>,
    pub corporate_phone: Option<String>,
    pub company_id: Option<Uuid>,
    pub meeting_time: Option<String>,
    pub meeting_date: Option<NaiveDate>,
    pub meeting_remarks: Option<String>,
    pub call_date: Option<NaiveDate>,
    pub latest_call_date: Option<NaiveDate>,
    pub follow_up_date: Option<NaiveDate>,
    pub lead_date: Option<NaiveDate>,
    pub sdr_remarks: Option<String>,
    pub data_source: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub lead_category: Option<String>,
    pub co_website: Option<String>,
    pub apollo_id: Option<String>,
    pub has_apollo_extra: bool,
    pub location: Option<String>,
    pub assignee_id: Option<Uuid>,
    pub status: Option<String>,
    pub import_list_name: Option<String>,
    pub opt_out_whatsapp: bool,
    pub campaign_bounced_at: Option<DateTime<Utc>>,
    pub campaign_unsubscribed_at: Option<DateTime<Utc>>,
    pub call_attempts: Option<i32>,
    pub last_call_at: Option<DateTime<Utc>>,
    pub needs_reply_whatsapp: bool,
    pub needs_reply_whatsapp_at: Option<DateTime<Utc>>,
    pub needs_reply_email: bool,
    pub needs_reply_email_at: Option<DateTime<Utc>>,
    pub needs_reply_preview: Option<String>,
    /// Newest note on this person (for the "most recent activity" tie-break).
    pub last_note_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub person: Uuid,
    pub member: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub id: Uuid,
    pub deleted: bool,
    pub created_at: DateTime<Utc>,
    pub title: String,
    pub body: String,
    pub author: Option<Uuid>,
    pub people: Vec<Uuid>,
    pub companies: Vec<Uuid>,
}

#[derive(Debug, Clone)]
pub struct Call {
    pub id: Uuid,
    pub deleted: bool,
    pub created_at: DateTime<Utc>,
    pub sid: Option<String>,
    pub direction: String,
    pub status: Option<String>,
    pub rep_member: Option<Uuid>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub answered_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    pub wrapped_up_at: Option<DateTime<Utc>>,
    pub transcript: Option<String>,
    pub ai_summary: Option<String>,
    pub ai_key_facts: Option<String>,
    pub ai_suggested_status: Option<String>,
    pub person: Option<Uuid>,
    pub has_recording: bool,
    /// The copied recording file in Twenty's file storage: (file id, extension).
    pub recording_file: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct WaMessage {
    pub id: Uuid,
    pub deleted: bool,
    pub at: DateTime<Utc>,
    pub direction: String,
    pub body: String,
    pub status: String,
    pub wa_id: Option<String>,
    pub template: Option<String>,
    pub error: Option<String>,
    pub person: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct Suppression {
    pub id: Uuid,
    pub deleted: bool,
    pub email: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct Template {
    pub id: Uuid,
    pub deleted: bool,
    pub name: String,
    pub subject: String,
    pub body: String,
    pub has_files: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub members: Vec<Member>,
    pub companies: Vec<Company>,
    pub people: Vec<Person>,
    pub links: Vec<Link>,
    pub notes: Vec<Note>,
    /// `None` when this backup has no call object yet.
    pub calls: Option<Vec<Call>>,
    pub suppressions: Vec<Suppression>,
    pub templates: Vec<Template>,
    /// Counts the other steps need for their reports and for `verify`.
    pub deleted_links: u64,
    pub whatsapp: Vec<WaMessage>,
}

/// A column to read: its name and the Postgres type to read it as (`text` for enums and jsonb).
type Col = (&'static str, &'static str);

struct Table {
    schema: String,
    name: &'static str,
    cols: HashSet<String>,
}

impl Table {
    async fn open(pool: &PgPool, schema: &str, name: &'static str) -> Result<Option<Table>> {
        let rows: Vec<String> = sqlx::query_scalar(
            "select column_name::text from information_schema.columns \
             where table_schema = $1 and table_name = $2",
        )
        .bind(schema)
        .bind(name)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            return Ok(None);
        }
        Ok(Some(Table {
            schema: schema.to_owned(),
            name,
            cols: rows.into_iter().collect(),
        }))
    }

    /// `select "a"::t as "a", null::t as "b" from schema."table"`: absent columns read as null.
    fn select(&self, cols: &[Col]) -> String {
        let list = cols
            .iter()
            .map(|(c, ty)| {
                if self.cols.contains(*c) {
                    format!("\"{c}\"::{ty} as \"{c}\"")
                } else {
                    format!("null::{ty} as \"{c}\"")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("select {list} from \"{}\".\"{}\"", self.schema, self.name)
    }

    fn has(&self, col: &str) -> bool {
        self.cols.contains(col)
    }
}

fn text(row: &sqlx::postgres::PgRow, col: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(col)
        .ok()
        .flatten()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn raw_text(row: &sqlx::postgres::PgRow, col: &str) -> String {
    row.try_get::<Option<String>, _>(col)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn phones_from_json(json: Option<String>) -> Vec<RawPhone> {
    let Some(json) = json else { return vec![] };
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(&json) else {
        return vec![];
    };
    items
        .iter()
        .filter_map(|v| {
            let s = |k: &str| {
                v.get(k)
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_owned()
            };
            let number = s("number");
            (!number.is_empty()).then(|| RawPhone {
                number,
                country: s("countryCode"),
                calling: s("callingCode"),
            })
        })
        .collect()
}

/// First file of a call's FILES field: `[{"fileId": "...", "label": "x.mp3", ...}]`.
fn recording_file(json: Option<String>) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(&json?).ok()?;
    let first = v.as_array()?.first()?;
    let get = |k: &str| first.get(k).and_then(|x| x.as_str()).map(str::to_owned);
    let id = get("fileId").or_else(|| get("id"))?;
    let ext = get("extension")
        .or_else(|| get("label").and_then(|l| l.rsplit_once('.').map(|x| x.1.to_owned())))
        .unwrap_or_else(|| "mp3".to_owned());
    Some((id, ext.trim_start_matches('.').to_lowercase()))
}

pub async fn load(pool: &PgPool, schema: &str) -> Result<Snapshot> {
    let mut snap = Snapshot::default();

    // Workspace members.
    let t = Table::open(pool, schema, "workspaceMember")
        .await?
        .ok_or_else(|| Error::Other(format!("schema {schema} has no workspaceMember table")))?;
    for r in sqlx::query(&t.select(&[("id", "uuid"), ("userEmail", "text")]))
        .fetch_all(pool)
        .await?
    {
        snap.members.push(Member {
            id: r.get("id"),
            email: text(&r, "userEmail").map(|e| e.to_lowercase()),
        });
    }

    // Companies.
    let t = Table::open(pool, schema, "company")
        .await?
        .ok_or_else(|| Error::Other(format!("schema {schema} has no company table")))?;
    let q = t.select(&[
        ("id", "uuid"),
        ("name", "text"),
        ("deletedAt", "timestamptz"),
        ("createdAt", "timestamptz"),
        ("domainNamePrimaryLinkUrl", "text"),
        ("addressAddressCity", "text"),
    ]);
    for r in sqlx::query(&q).fetch_all(pool).await? {
        snap.companies.push(Company {
            id: r.get("id"),
            name: raw_text(&r, "name").trim().to_owned(),
            deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
            created_at: r
                .get::<Option<DateTime<Utc>>, _>("createdAt")
                .unwrap_or_default(),
            website: text(&r, "domainNamePrimaryLinkUrl"),
            city: text(&r, "addressAddressCity"),
        });
    }

    // People, with the date of their newest note for the owner tie-break.
    let t = Table::open(pool, schema, "person")
        .await?
        .ok_or_else(|| Error::Other(format!("schema {schema} has no person table")))?;
    let q = t.select(&[
        ("id", "uuid"),
        ("deletedAt", "timestamptz"),
        ("createdAt", "timestamptz"),
        ("updatedAt", "timestamptz"),
        ("nameFirstName", "text"),
        ("nameLastName", "text"),
        ("emailsPrimaryEmail", "text"),
        ("emailsAdditionalEmails", "text"),
        ("linkedinLinkPrimaryLinkUrl", "text"),
        ("jobTitle", "text"),
        ("phonesPrimaryPhoneNumber", "text"),
        ("phonesPrimaryPhoneCountryCode", "text"),
        ("phonesPrimaryPhoneCallingCode", "text"),
        ("phonesAdditionalPhones", "text"),
        ("corporatePhone", "text"),
        ("companyId", "uuid"),
        ("meetingTime", "text"),
        ("meetingDate", "date"),
        ("meetingRemarks", "text"),
        ("callDate", "date"),
        ("latestCallDate", "date"),
        ("followUpDate", "date"),
        ("leadDate", "date"),
        ("sdrRemarks", "text"),
        ("dataSource", "text"),
        ("segment", "text"),
        ("subSegment", "text"),
        ("leadCategory", "text"),
        ("coWebsite", "text"),
        ("apolloPersonId", "text"),
        ("apolloExtra", "text"),
        ("location", "text"),
        ("assigneeId", "uuid"),
        ("status", "text"),
        ("importListName", "text"),
        ("optOutWhatsApp", "boolean"),
        ("campaignBouncedAt", "timestamptz"),
        ("campaignUnsubscribedAt", "timestamptz"),
        ("callAttempts", "float8"),
        ("lastCallAt", "timestamptz"),
        ("needsReplyWhatsApp", "boolean"),
        ("needsReplyWhatsAppAt", "timestamptz"),
        ("needsReplyEmail", "boolean"),
        ("needsReplyEmailAt", "timestamptz"),
        ("needsReplyPreview", "text"),
    ]);
    for r in sqlx::query(&q).fetch_all(pool).await? {
        let additional_emails = text(&r, "emailsAdditionalEmails")
            .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
            .and_then(|v| v.as_array().map(|a| a.len()))
            .unwrap_or(0);
        let primary_number = text(&r, "phonesPrimaryPhoneNumber");
        snap.people.push(Person {
            id: r.get("id"),
            deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
            created_at: r
                .get::<Option<DateTime<Utc>>, _>("createdAt")
                .unwrap_or_default(),
            updated_at: r
                .get::<Option<DateTime<Utc>>, _>("updatedAt")
                .unwrap_or_default(),
            first: raw_text(&r, "nameFirstName").trim().to_owned(),
            last: raw_text(&r, "nameLastName").trim().to_owned(),
            email: text(&r, "emailsPrimaryEmail"),
            additional_emails,
            linkedin: text(&r, "linkedinLinkPrimaryLinkUrl"),
            job_title: text(&r, "jobTitle"),
            phone: primary_number.map(|number| RawPhone {
                number,
                country: raw_text(&r, "phonesPrimaryPhoneCountryCode")
                    .trim()
                    .to_owned(),
                calling: raw_text(&r, "phonesPrimaryPhoneCallingCode")
                    .trim()
                    .to_owned(),
            }),
            additional_phones: phones_from_json(text(&r, "phonesAdditionalPhones")),
            corporate_phone: text(&r, "corporatePhone"),
            company_id: r.get("companyId"),
            meeting_time: text(&r, "meetingTime"),
            meeting_date: r.get("meetingDate"),
            meeting_remarks: text(&r, "meetingRemarks"),
            call_date: r.get("callDate"),
            latest_call_date: r.get("latestCallDate"),
            follow_up_date: r.get("followUpDate"),
            lead_date: r.get("leadDate"),
            sdr_remarks: text(&r, "sdrRemarks"),
            data_source: text(&r, "dataSource"),
            segment: text(&r, "segment"),
            sub_segment: text(&r, "subSegment"),
            lead_category: text(&r, "leadCategory"),
            co_website: text(&r, "coWebsite"),
            apollo_id: text(&r, "apolloPersonId"),
            has_apollo_extra: text(&r, "apolloExtra").is_some(),
            location: text(&r, "location"),
            assignee_id: r.get("assigneeId"),
            status: text(&r, "status"),
            import_list_name: text(&r, "importListName"),
            opt_out_whatsapp: r.get::<Option<bool>, _>("optOutWhatsApp").unwrap_or(false),
            campaign_bounced_at: r.get("campaignBouncedAt"),
            campaign_unsubscribed_at: r.get("campaignUnsubscribedAt"),
            call_attempts: r
                .get::<Option<f64>, _>("callAttempts")
                .map(|v| v.max(0.0).round() as i32),
            last_call_at: r.get("lastCallAt"),
            needs_reply_whatsapp: r
                .get::<Option<bool>, _>("needsReplyWhatsApp")
                .unwrap_or(false),
            needs_reply_whatsapp_at: r.get("needsReplyWhatsAppAt"),
            needs_reply_email: r.get::<Option<bool>, _>("needsReplyEmail").unwrap_or(false),
            needs_reply_email_at: r.get("needsReplyEmailAt"),
            needs_reply_preview: text(&r, "needsReplyPreview"),
            last_note_at: None,
        });
    }

    // Assignee links (the junction), live ones only; deleted ones are counted.
    if let Some(t) = Table::open(pool, schema, "_personAssignee").await? {
        let q = t.select(&[
            ("personId", "uuid"),
            ("workspaceMemberId", "uuid"),
            ("createdAt", "timestamptz"),
            ("deletedAt", "timestamptz"),
        ]);
        for r in sqlx::query(&q).fetch_all(pool).await? {
            if r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some() {
                snap.deleted_links += 1;
                continue;
            }
            let (Some(person), Some(member)) = (
                r.get::<Option<Uuid>, _>("personId"),
                r.get::<Option<Uuid>, _>("workspaceMemberId"),
            ) else {
                continue;
            };
            snap.links.push(Link {
                person,
                member,
                created_at: r
                    .get::<Option<DateTime<Utc>>, _>("createdAt")
                    .unwrap_or_default(),
            });
        }
    }

    // Notes and their targets.
    if let Some(t) = Table::open(pool, schema, "note").await? {
        let body_col = if t.has("bodyV2Markdown") {
            "bodyV2Markdown"
        } else {
            "body"
        };
        let q = t.select(&[
            ("id", "uuid"),
            ("deletedAt", "timestamptz"),
            ("createdAt", "timestamptz"),
            ("title", "text"),
            (body_col, "text"),
            ("createdByWorkspaceMemberId", "uuid"),
        ]);
        let mut notes: Vec<Note> = Vec::new();
        for r in sqlx::query(&q).fetch_all(pool).await? {
            notes.push(Note {
                id: r.get("id"),
                deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
                created_at: r
                    .get::<Option<DateTime<Utc>>, _>("createdAt")
                    .unwrap_or_default(),
                title: raw_text(&r, "title").trim().to_owned(),
                body: raw_text(&r, body_col).trim().to_owned(),
                author: r.get("createdByWorkspaceMemberId"),
                people: vec![],
                companies: vec![],
            });
        }
        if let Some(t) = Table::open(pool, schema, "noteTarget").await? {
            let q = t.select(&[
                ("noteId", "uuid"),
                ("targetPersonId", "uuid"),
                ("targetCompanyId", "uuid"),
                ("deletedAt", "timestamptz"),
            ]);
            let index: std::collections::HashMap<Uuid, usize> =
                notes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
            for r in sqlx::query(&q).fetch_all(pool).await? {
                if r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some() {
                    continue;
                }
                let Some(&i) = r
                    .get::<Option<Uuid>, _>("noteId")
                    .and_then(|n| index.get(&n))
                else {
                    continue;
                };
                if let Some(p) = r.get::<Option<Uuid>, _>("targetPersonId") {
                    notes[i].people.push(p);
                }
                if let Some(c) = r.get::<Option<Uuid>, _>("targetCompanyId") {
                    notes[i].companies.push(c);
                }
            }
        }
        let by_id: std::collections::HashMap<Uuid, usize> = snap
            .people
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id, i))
            .collect();
        for n in notes.iter().filter(|n| !n.deleted) {
            for p in &n.people {
                if let Some(&i) = by_id.get(p) {
                    snap.people[i].last_note_at =
                        snap.people[i].last_note_at.max(Some(n.created_at));
                }
            }
        }
        snap.notes = notes;
    }

    // Calls (the browser-calling object; older backups do not have it).
    if let Some(t) = Table::open(pool, schema, "_voipCall").await? {
        let q = t.select(&[
            ("id", "uuid"),
            ("deletedAt", "timestamptz"),
            ("createdAt", "timestamptz"),
            ("exotelCallSid", "text"),
            ("direction", "text"),
            ("status", "text"),
            ("repMemberId", "text"),
            ("fromNumber", "text"),
            ("toNumber", "text"),
            ("startedAt", "timestamptz"),
            ("answeredAt", "timestamptz"),
            ("endedAt", "timestamptz"),
            ("durationSec", "float8"),
            ("talkSec", "float8"),
            ("wrappedUpAt", "timestamptz"),
            ("transcript", "text"),
            ("aiSummary", "text"),
            ("aiKeyFacts", "text"),
            ("aiSuggestedStatus", "text"),
            ("personId", "uuid"),
            ("recordingSourceUrl", "text"),
            ("recording", "text"),
        ]);
        let mut calls = Vec::new();
        for r in sqlx::query(&q).fetch_all(pool).await? {
            calls.push(Call {
                id: r.get("id"),
                deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
                created_at: r
                    .get::<Option<DateTime<Utc>>, _>("createdAt")
                    .unwrap_or_default(),
                sid: text(&r, "exotelCallSid"),
                direction: text(&r, "direction").unwrap_or_default().to_uppercase(),
                status: text(&r, "status"),
                rep_member: text(&r, "repMemberId").and_then(|s| Uuid::parse_str(&s).ok()),
                from: text(&r, "fromNumber"),
                to: text(&r, "toNumber"),
                started_at: r.get("startedAt"),
                answered_at: r.get("answeredAt"),
                ended_at: r.get("endedAt"),
                duration_s: r
                    .get::<Option<f64>, _>("durationSec")
                    .map(|v| v.max(0.0).round() as i32),
                talk_s: r
                    .get::<Option<f64>, _>("talkSec")
                    .map(|v| v.max(0.0).round() as i32),
                wrapped_up_at: r.get("wrappedUpAt"),
                transcript: text(&r, "transcript"),
                ai_summary: text(&r, "aiSummary"),
                ai_key_facts: text(&r, "aiKeyFacts"),
                ai_suggested_status: text(&r, "aiSuggestedStatus"),
                person: r.get("personId"),
                has_recording: text(&r, "recordingSourceUrl").is_some()
                    || recording_file(text(&r, "recording")).is_some(),
                recording_file: recording_file(text(&r, "recording")),
            });
        }
        snap.calls = Some(calls);
    }

    // Suppressions.
    if let Some(t) = Table::open(pool, schema, "_suppression").await? {
        let q = t.select(&[
            ("id", "uuid"),
            ("deletedAt", "timestamptz"),
            ("email", "text"),
            ("reason", "text"),
        ]);
        for r in sqlx::query(&q).fetch_all(pool).await? {
            snap.suppressions.push(Suppression {
                id: r.get("id"),
                deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
                email: text(&r, "email").unwrap_or_default().to_lowercase(),
                reason: text(&r, "reason").unwrap_or_default().to_uppercase(),
            });
        }
    }

    // Email templates.
    if let Some(t) = Table::open(pool, schema, "_emailTemplate").await? {
        let q = t.select(&[
            ("id", "uuid"),
            ("deletedAt", "timestamptz"),
            ("name", "text"),
            ("subject", "text"),
            ("body", "text"),
            ("letterFiles", "text"),
        ]);
        for r in sqlx::query(&q).fetch_all(pool).await? {
            snap.templates.push(Template {
                id: r.get("id"),
                deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
                name: raw_text(&r, "name").trim().to_owned(),
                subject: raw_text(&r, "subject"),
                body: raw_text(&r, "body"),
                has_files: text(&r, "letterFiles").is_some_and(|f| f != "[]" && f != "null"),
            });
        }
    }

    // WhatsApp messages.
    if let Some(t) = Table::open(pool, schema, "_whatsAppMessage").await? {
        let q = t.select(&[
            ("id", "uuid"),
            ("deletedAt", "timestamptz"),
            ("createdAt", "timestamptz"),
            ("direction", "text"),
            ("body", "text"),
            ("status", "text"),
            ("waMessageId", "text"),
            ("templateName", "text"),
            ("error", "text"),
            ("sentAt", "timestamptz"),
            ("personId", "uuid"),
        ]);
        for r in sqlx::query(&q).fetch_all(pool).await? {
            let created: DateTime<Utc> = r
                .get::<Option<DateTime<Utc>>, _>("createdAt")
                .unwrap_or_default();
            snap.whatsapp.push(WaMessage {
                id: r.get("id"),
                deleted: r.get::<Option<DateTime<Utc>>, _>("deletedAt").is_some(),
                at: r
                    .get::<Option<DateTime<Utc>>, _>("sentAt")
                    .unwrap_or(created),
                direction: text(&r, "direction").unwrap_or_default().to_uppercase(),
                body: raw_text(&r, "body"),
                status: text(&r, "status").unwrap_or_default().to_uppercase(),
                wa_id: text(&r, "waMessageId"),
                template: text(&r, "templateName"),
                error: text(&r, "error"),
                person: r.get("personId"),
            });
        }
    }
    Ok(snap)
}
