//! Test world: a portal studio with a lead and two reps, and a small made-up Twenty in the
//! schema `tw` of the same test database (opened through the read-only connection the tool
//! itself uses). Nothing here is real data.
#![allow(dead_code)]

use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing::{SalesWorld, world};
use db::testing::TestDb;
use sqlx::PgPool;
use twenty_copy::config::Options;
use twenty_copy::report::Report;
use uuid::Uuid;

pub const SCHEMA: &str = "tw";
pub const RAVI: &str = "ravi@xperie.nz";
pub const RINA: &str = "rina@xperie.nz";

const TWENTY_SQL: &str = r#"
create schema tw;
create table tw."workspaceMember" (id uuid primary key default gen_random_uuid(), "deletedAt" timestamptz,
  "nameFirstName" text, "nameLastName" text, "userEmail" text);
create table tw.company (id uuid primary key default gen_random_uuid(), "createdAt" timestamptz default '2026-09-01T00:00:00Z',
  "updatedAt" timestamptz default '2026-09-01T00:00:00Z', "deletedAt" timestamptz, name text,
  "domainNamePrimaryLinkUrl" text, "addressAddressCity" text);
create table tw.person (id uuid primary key default gen_random_uuid(),
  "createdAt" timestamptz default '2026-10-01T05:00:00Z', "updatedAt" timestamptz default '2026-10-01T05:00:00Z',
  "deletedAt" timestamptz, "nameFirstName" text, "nameLastName" text, "emailsPrimaryEmail" text,
  "emailsAdditionalEmails" jsonb, "linkedinLinkPrimaryLinkUrl" text, "jobTitle" text,
  "phonesPrimaryPhoneNumber" text, "phonesPrimaryPhoneCountryCode" text, "phonesPrimaryPhoneCallingCode" text,
  "phonesAdditionalPhones" jsonb, "corporatePhone" text, "companyId" uuid, "meetingTime" text,
  "meetingDate" date, "meetingRemarks" text, "callDate" date, "latestCallDate" date, "followUpDate" date,
  "leadDate" date, "sdrRemarks" text, "dataSource" text, segment text, "subSegment" text, "leadCategory" text,
  "coWebsite" text, "apolloPersonId" text, "apolloExtra" text, location text, "assigneeId" uuid,
  status text, "importListName" text, "optOutWhatsApp" bool, "campaignBouncedAt" timestamptz,
  "campaignUnsubscribedAt" timestamptz, "callAttempts" float8, "lastCallAt" timestamptz,
  "needsReplyWhatsApp" bool, "needsReplyWhatsAppAt" timestamptz, "needsReplyEmail" bool,
  "needsReplyEmailAt" timestamptz, "needsReplyPreview" text);
create table tw."_personAssignee" (id uuid primary key default gen_random_uuid(), "createdAt" timestamptz default '2026-10-01T00:00:00Z',
  "deletedAt" timestamptz, "personId" uuid, "workspaceMemberId" uuid);
create table tw.note (id uuid primary key default gen_random_uuid(), "createdAt" timestamptz default '2026-10-12T04:30:00Z',
  "deletedAt" timestamptz, title text, "bodyV2Markdown" text, "createdByWorkspaceMemberId" uuid);
create table tw."noteTarget" (id uuid primary key default gen_random_uuid(), "deletedAt" timestamptz,
  "noteId" uuid, "targetPersonId" uuid, "targetCompanyId" uuid);
create table tw."_voipCall" (id uuid primary key default gen_random_uuid(), "createdAt" timestamptz default '2026-11-01T00:00:00Z',
  "deletedAt" timestamptz, "exotelCallSid" text, direction text, status text, "repMemberId" text,
  "fromNumber" text, "toNumber" text, "startedAt" timestamptz, "answeredAt" timestamptz, "endedAt" timestamptz,
  "durationSec" float8, "talkSec" float8, "wrappedUpAt" timestamptz, transcript text, "aiSummary" text,
  "aiKeyFacts" text, "aiSuggestedStatus" text, "personId" uuid, "recordingSourceUrl" text, recording jsonb);
create table tw."_suppression" (id uuid primary key default gen_random_uuid(), "deletedAt" timestamptz,
  email text, reason text);
create table tw."_emailTemplate" (id uuid primary key default gen_random_uuid(), "deletedAt" timestamptz,
  name text, subject text, body text, "letterFiles" text);
create table tw."_whatsAppMessage" (id uuid primary key default gen_random_uuid(), "createdAt" timestamptz default '2026-11-01T00:00:00Z',
  "deletedAt" timestamptz, direction text, body text, status text, "waMessageId" text, "templateName" text, error text,
  "sentAt" timestamptz, "personId" uuid);
"#;

pub struct World {
    pub pool: PgPool,
    pub sales: SalesWorld,
    pub studio: Uuid,
    pub ravi: Uuid,
    pub rina: Uuid,
    /// The tool's read-only view of Twenty.
    pub src: PgPool,
    pub m_ravi: Uuid,
    pub m_rina: Uuid,
}

pub fn clock() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 9, 0, 0).unwrap()
}

pub async fn setup(pool: PgPool) -> World {
    let db = TestDb::new(pool.clone()).await.unwrap();
    let sales = world(&db).await.unwrap();
    sqlx::raw_sql(TWENTY_SQL).execute(&pool).await.unwrap();
    let options = pool.connect_options().as_ref().clone();
    let src = twenty_copy::source::connect_with(options).await.unwrap();
    let m_ravi = member(&pool, "Ravi", RAVI).await;
    let m_rina = member(&pool, "Rina", RINA).await;
    World {
        studio: sales.studio.as_uuid(),
        ravi: sales.rep_a.as_uuid(),
        rina: sales.rep_b.as_uuid(),
        pool,
        sales,
        src,
        m_ravi,
        m_rina,
    }
}

pub fn options(w: &World) -> Options {
    // The URLs are unused: the tests hand the pools in.
    let mut o = Options::new("unused", "unused", w.studio, SCHEMA);
    o.now = clock();
    o
}

pub async fn copy(w: &World, change: impl FnOnce(&mut Options)) -> Report {
    let mut o = options(w);
    change(&mut o);
    twenty_copy::run::run_pools(&o, &w.src, w.pool.clone())
        .await
        .unwrap()
}

pub async fn member(pool: &PgPool, first: &str, email: &str) -> Uuid {
    sqlx::query_scalar(r#"insert into tw."workspaceMember" ("nameFirstName", "userEmail") values ($1, $2) returning id"#)
        .bind(first)
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

pub async fn company(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("insert into tw.company (name) values ($1) returning id")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A made-up person. Fields left `None` stay empty.
#[derive(Default, Clone)]
pub struct P {
    pub first: &'static str,
    pub last: &'static str,
    pub email: Option<&'static str>,
    pub number: Option<&'static str>,
    pub calling: Option<&'static str>,
    pub additional: Option<&'static str>,
    pub company: Option<Uuid>,
    pub status: Option<&'static str>,
    pub assignee: Option<Uuid>,
    pub list: Option<&'static str>,
    pub follow_up: Option<&'static str>,
    pub meeting_date: Option<&'static str>,
    pub meeting_time: Option<&'static str>,
    pub remarks: Option<&'static str>,
    pub attempts: Option<f64>,
    pub updated_at: Option<&'static str>,
    pub deleted: bool,
    pub opt_out_wa: bool,
    pub job_title: Option<&'static str>,
}

pub async fn person(pool: &PgPool, p: P) -> Uuid {
    sqlx::query_scalar(
        r#"insert into tw.person ("nameFirstName", "nameLastName", "emailsPrimaryEmail", "phonesPrimaryPhoneNumber",
             "phonesPrimaryPhoneCallingCode", "phonesPrimaryPhoneCountryCode", "phonesAdditionalPhones", "companyId", status,
             "assigneeId", "importListName", "followUpDate", "meetingDate", "meetingTime", "sdrRemarks", "callAttempts",
             "updatedAt", "deletedAt", "optOutWhatsApp", "jobTitle")
           values ($1, $2, $3, $4, $5, case when $4 is null then null else 'IN' end, $6::jsonb, $7, $8, $9, $10,
             $11::date, $12::date, $13, $14, $15, coalesce($16::timestamptz, '2026-10-01T05:00:00Z'),
             case when $17 then '2026-11-01T00:00:00Z'::timestamptz end, $18, $19) returning id"#,
    )
    .bind(p.first)
    .bind(p.last)
    .bind(p.email)
    .bind(p.number)
    .bind(p.calling.or(p.number.map(|_| "+91")))
    .bind(p.additional)
    .bind(p.company)
    .bind(p.status)
    .bind(p.assignee)
    .bind(p.list)
    .bind(p.follow_up)
    .bind(p.meeting_date)
    .bind(p.meeting_time)
    .bind(p.remarks)
    .bind(p.attempts)
    .bind(p.updated_at)
    .bind(p.deleted)
    .bind(p.opt_out_wa)
    .bind(p.job_title)
    .fetch_one(pool)
    .await
    .unwrap()
}

pub async fn link(pool: &PgPool, person: Uuid, member: Uuid, at: &str) {
    sqlx::query(r#"insert into tw."_personAssignee" ("personId", "workspaceMemberId", "createdAt") values ($1, $2, $3::timestamptz)"#)
        .bind(person)
        .bind(member)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
}

/// A note with its targets (people and companies).
pub async fn note(
    pool: &PgPool,
    title: &str,
    body: &str,
    created: &str,
    author: Option<Uuid>,
    people: &[Uuid],
    companies: &[Uuid],
) -> Uuid {
    let id: Uuid = sqlx::query_scalar(
        r#"insert into tw.note (title, "bodyV2Markdown", "createdAt", "createdByWorkspaceMemberId") values ($1, $2, $3::timestamptz, $4) returning id"#,
    )
    .bind(title)
    .bind(body)
    .bind(created)
    .bind(author)
    .fetch_one(pool)
    .await
    .unwrap();
    for p in people {
        sqlx::query(r#"insert into tw."noteTarget" ("noteId", "targetPersonId") values ($1, $2)"#)
            .bind(id)
            .bind(p)
            .execute(pool)
            .await
            .unwrap();
    }
    for c in companies {
        sqlx::query(r#"insert into tw."noteTarget" ("noteId", "targetCompanyId") values ($1, $2)"#)
            .bind(id)
            .bind(c)
            .execute(pool)
            .await
            .unwrap();
    }
    id
}

pub async fn count(pool: &PgPool, sql: &str, studio: Uuid) -> i64 {
    sqlx::query_scalar(sql)
        .bind(studio)
        .fetch_one(pool)
        .await
        .unwrap()
}
