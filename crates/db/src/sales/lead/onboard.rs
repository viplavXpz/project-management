//! Onboarding a sales company into the portal (design §11): the portal client company, a draft
//! project, the contacts at CO and the notice for the studio. Never invites the client.

use chrono::{DateTime, Utc};
use domain::ids::{ProjectId, StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::lead::onboard::{Checked, Contact, notice_text, timeline_summary};
use domain::sales::live::SalesTopic;
use domain::sales::status::SetStatus;
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};
use crate::sales::{live, people, timeline};

/// A person offered as a client contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRow {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// Their status code (the dialog offers DC and MS first).
    pub status: String,
}

/// What the dialog needs before it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckInfo {
    pub company_name: String,
    pub already_onboarded: bool,
    pub project_id: Option<Uuid>,
    /// Portal clients with the same name (any letter case).
    pub existing_clients: Vec<(Uuid, String)>,
    pub people: Vec<ContactRow>,
}

type PersonRowT = (Uuid, String, Option<String>, Option<String>, String);

/// The people at a company the caller sees, with their main phone.
async fn people_at(
    conn: &mut PgConnection,
    company: Uuid,
    only: Option<&[Uuid]>,
) -> Result<Vec<ContactRow>, sqlx::Error> {
    let rows: Vec<PersonRowT> = sqlx::query_as(
        "select p.id, p.name, p.email::text, \
                (select ph.e164 from app.sales_phones ph where ph.person_id = p.id and ph.is_main limit 1), \
                p.status \
         from app.sales_people p \
         where p.company_id = $1 and ($2::uuid[] is null or p.id = any($2)) \
         order by lower(p.name), p.id",
    )
    .bind(company)
    .bind(only)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, email, phone, status)| ContactRow {
            id,
            name,
            email,
            phone,
            status,
        })
        .collect())
}

/// The newest project an `Onboarded` entry of a person at the company names.
async fn onboarded_project(
    conn: &mut PgConnection,
    company: Uuid,
) -> Result<Option<(bool, Option<Uuid>)>, sqlx::Error> {
    let row: Option<(Option<String>,)> = sqlx::query_as(
        "select t.data ->> 'project_id' from app.sales_timeline t \
         join app.sales_people p on p.id = t.person_id \
         where p.company_id = $1 and t.kind = 'onboarded' \
         order by t.at desc, t.id desc limit 1",
    )
    .bind(company)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(p,)| (true, p.and_then(|s| s.parse().ok()))))
}

async fn clients_named(
    conn: &mut PgConnection,
    name: &str,
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as(
        "select id, name from app.client_companies where lower(name) = lower($1) order by id",
    )
    .bind(name)
    .fetch_all(conn)
    .await
}

/// What the dialog offers for a company; `None` when the caller does not see it.
pub async fn check(
    conn: &mut PgConnection,
    company: Uuid,
) -> Result<Option<CheckInfo>, sqlx::Error> {
    let row: Option<(String, Option<Uuid>)> =
        sqlx::query_as("select name, client_company_id from app.sales_companies where id = $1")
            .bind(company)
            .fetch_optional(&mut *conn)
            .await?;
    let Some((name, client)) = row else {
        return Ok(None);
    };
    let entry = onboarded_project(conn, company).await?;
    let existing_clients = clients_named(conn, &name).await?;
    let people = people_at(conn, company, None).await?;
    Ok(Some(CheckInfo {
        company_name: name,
        already_onboarded: client.is_some() || entry.is_some(),
        project_id: entry.and_then(|(_, p)| p),
        existing_clients,
        people,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub client_company_id: Uuid,
    pub project_id: Uuid,
    pub project_code: String,
    pub created_client: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done(Done),
    /// A second press: the project already made, when known.
    AlreadyOnboarded {
        project_id: Option<Uuid>,
    },
    /// The portal already has a client of that name; ask for `use_client_company_id`.
    ClientExists {
        id: Uuid,
    },
    /// The company is not the caller's to onboard (or does not exist).
    NotFound,
    /// `use_client_company_id` is not a portal client.
    UnknownClient,
    /// A chosen contact is not a (visible) person at the company.
    ContactNotAtCompany,
}

/// Onboard `req.company_id`. One transaction (the caller's), under a row lock on the sales
/// company: pressed twice or by two people at once makes one client company and one project.
pub async fn onboard(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    preview_of: Option<UserId>,
    req: &Checked,
    now: DateTime<Utc>,
) -> Result<Outcome, sqlx::Error> {
    let locked: Option<(String, Option<Uuid>)> = sqlx::query_as(
        "select name, client_company_id from app.sales_companies where id = $1 for update",
    )
    .bind(req.company_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((company_name, linked)) = locked else {
        return Ok(Outcome::NotFound);
    };
    let earlier = onboarded_project(conn, req.company_id).await?;
    if linked.is_some() || earlier.is_some() {
        return Ok(Outcome::AlreadyOnboarded {
            project_id: earlier.and_then(|(_, p)| p),
        });
    }
    let contacts = people_at(conn, req.company_id, Some(&req.contacts)).await?;
    if contacts.len() != req.contacts.len() {
        return Ok(Outcome::ContactNotAtCompany);
    }

    // The portal client: the one chosen, or a new one named like the sales company.
    let (client_id, client_name, created_client) = match req.use_client_company_id {
        Some(id) => {
            let found: Option<(Uuid, String)> =
                sqlx::query_as("select id, name from app.client_companies where id = $1")
                    .bind(id)
                    .fetch_optional(&mut *conn)
                    .await?;
            match found {
                Some((id, name)) => (id, name, false),
                None => return Ok(Outcome::UnknownClient),
            }
        }
        None => {
            if let Some((id, _)) = clients_named(conn, &company_name).await?.into_iter().next() {
                return Ok(Outcome::ClientExists { id });
            }
            match crate::companies::create(conn, &company_name, now).await? {
                Some(made) => {
                    audit::record(
                        conn,
                        AuditEntry {
                            actor: Some(actor),
                            preview_of,
                            action: "company.created",
                            target_type: "client_company",
                            target_id: Some(made.id),
                            data: json!({ "name": made.name, "source": "sales" }),
                            at: now,
                        },
                    )
                    .await?;
                    (made.id, made.name, true)
                }
                None => match clients_named(conn, &company_name).await?.into_iter().next() {
                    Some((id, _)) => return Ok(Outcome::ClientExists { id }),
                    None => return Ok(Outcome::UnknownClient),
                },
            }
        }
    };

    // The draft project with a portal-generated code, and everything that goes with it. The
    // project gets no studio note (that is the client's line, QA I5): the contacts go in the
    // studio's notice.
    let (title, body) = notice_text(
        &company_name,
        &contacts
            .iter()
            .map(|c| Contact {
                name: c.name.clone(),
                email: c.email.clone(),
                phone: c.phone.clone(),
            })
            .collect::<Vec<_>>(),
    );
    let project = ProjectId::new();
    let stem = crate::projects::code_stem(&client_name, domain::planning::today_ist(now));
    let mut code = None;
    for n in 1..=10_000u32 {
        let candidate = format!("{stem}-{n}");
        let made: bool =
            sqlx::query_scalar("select app.sales_onboard_project($1, $2, $3, $4, $5, $6, $7, $8)")
                .bind(req.company_id)
                .bind(client_id)
                .bind(project.as_uuid())
                .bind(&candidate)
                .bind(&req.project_name)
                .bind(&title)
                .bind(&body)
                .bind(now)
                .fetch_one(&mut *conn)
                .await?;
        if made {
            code = Some(candidate);
            break;
        }
    }
    let Some(code) = code else {
        return Err(sqlx::Error::Protocol("no free project code".into()));
    };

    sqlx::query(
        "update app.sales_companies set client_company_id = $2, updated_at = $3 where id = $1",
    )
    .bind(req.company_id)
    .bind(client_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;

    // The contacts are now clients: status CO, and one Onboarded entry each.
    for c in &contacts {
        let person = SalesPersonId(c.id);
        people::set_status(
            conn,
            actor,
            person,
            &SetStatus {
                code: "CO".into(),
                follow_up_on: None,
                follow_up_time: None,
                meeting_at: None,
                meeting_remarks: None,
                lost_reason: None,
                ..Default::default()
            },
            now,
        )
        .await
        .map_err(|e| match e {
            people::SetStatusError::Db(d) => d,
            other => sqlx::Error::Protocol(other.to_string()),
        })?;
        timeline::add(
            conn,
            studio,
            &NewEntry {
                person,
                at: now,
                actor: Some(actor),
                kind: EntryKind::Onboarded,
                summary: timeline_summary(&req.project_name),
                data: json!({
                    "project_id": project.as_uuid(),
                    "project_name": req.project_name,
                    "client_company_id": client_id,
                }),
                ref_id: Some(project.as_uuid()),
            },
        )
        .await?;
    }

    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of,
            action: "project.created",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: json!({ "code": code, "source": "sales" }),
            at: now,
        },
    )
    .await?;
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of,
            action: "sales.onboarded",
            target_type: "sales_company",
            target_id: Some(req.company_id),
            data: json!({
                "project": project.as_uuid(),
                "client_company": client_id,
                "contacts": contacts.len(),
            }),
            at: now,
        },
    )
    .await?;
    live::hint_all(conn, studio, SalesTopic::Board, None).await?;

    Ok(Outcome::Done(Done {
        client_company_id: client_id,
        project_id: project.as_uuid(),
        project_code: code,
        created_client,
    }))
}
