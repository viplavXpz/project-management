//! Onboarding a company into the portal (design §11): the same company record becomes a client
//! (one company record, 0097), with a draft project, the contacts at CO and the notice for the
//! studio. Never invites the client. A prospect named like an existing client is merged into it
//! when the person says it is the same company.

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
    /// Other clients with the same name (any letter case).
    pub existing_clients: Vec<(Uuid, String)>,
    /// Already a client (it has a project).
    pub is_client: bool,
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

/// Clients other than `except` with the name (any letter case).
async fn clients_named(
    conn: &mut PgConnection,
    name: &str,
    except: Uuid,
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as(
        "select id, name from app.companies \
         where client_since is not null and lower(name) = lower($1) and id <> $2 order by id",
    )
    .bind(name)
    .bind(except)
    .fetch_all(conn)
    .await
}

/// The company's name and client mark, when the caller reaches it through sales.
async fn sales_company(
    conn: &mut PgConnection,
    company: Uuid,
) -> Result<Option<(String, bool)>, sqlx::Error> {
    let row: Option<(String, bool)> =
        sqlx::query_as("select name, client_since is not null from app.companies where id = $1")
            .bind(company)
            .fetch_optional(&mut *conn)
            .await?;
    match row {
        Some(r) if crate::companies::reaches_through_sales(conn, company).await? => Ok(Some(r)),
        _ => Ok(None),
    }
}

/// What the dialog offers for a company; `None` when the caller does not see it.
pub async fn check(
    conn: &mut PgConnection,
    company: Uuid,
) -> Result<Option<CheckInfo>, sqlx::Error> {
    let Some((name, is_client)) = sales_company(conn, company).await? else {
        return Ok(None);
    };
    let entry = onboarded_project(conn, company).await?;
    // A client already has its name; only a prospect can meet a namesake client.
    let existing_clients = if is_client {
        Vec::new()
    } else {
        clients_named(conn, &name, company).await?
    };
    let people = people_at(conn, company, None).await?;
    Ok(Some(CheckInfo {
        company_name: name,
        already_onboarded: entry.is_some(),
        project_id: entry.and_then(|(_, p)| p),
        existing_clients,
        is_client,
        people,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// The company, now a client: the same id, or the client it was merged into.
    pub client_company_id: Uuid,
    pub project_id: Uuid,
    pub project_code: String,
    /// It was a prospect until now.
    pub created_client: bool,
    /// The prospect was merged into a client of the same name.
    pub merged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done(Done),
    /// A second press: the project already made, when known.
    AlreadyOnboarded {
        project_id: Option<Uuid>,
    },
    /// A client of that name exists; ask whether it is the same company
    /// (`use_client_company_id`: merge into it) or a different one (rename first).
    ClientExists {
        id: Uuid,
    },
    /// The company is not the caller's to onboard (or does not exist).
    NotFound,
    /// `use_client_company_id` is not a client of the same name.
    UnknownClient,
    /// A chosen contact is not a (visible) person at the company.
    ContactNotAtCompany,
}

/// Onboard `req.company_id`. One transaction (the caller's), under the company's lock: pressed
/// twice, by two people at once, or while someone merges it makes one client and one project.
pub async fn onboard(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    preview_of: Option<UserId>,
    req: &Checked,
    now: DateTime<Utc>,
) -> Result<Outcome, sqlx::Error> {
    crate::companies::lock(conn, req.company_id).await?;
    let Some((company_name, was_client)) = sales_company(conn, req.company_id).await? else {
        return Ok(Outcome::NotFound);
    };
    let earlier = onboarded_project(conn, req.company_id).await?;
    if earlier.is_some() {
        return Ok(Outcome::AlreadyOnboarded {
            project_id: earlier.and_then(|(_, p)| p),
        });
    }
    let contacts = people_at(conn, req.company_id, Some(&req.contacts)).await?;
    if contacts.len() != req.contacts.len() {
        return Ok(Outcome::ContactNotAtCompany);
    }

    // The client: this same record, or (the same company) the client of its name it merges into.
    let (client_id, client_name, created_client, merged) = match req.use_client_company_id {
        Some(id) if id != req.company_id => {
            let target = clients_named(conn, &company_name, req.company_id)
                .await?
                .into_iter()
                .find(|(c, _)| *c == id);
            let Some((id, name)) = target else {
                return Ok(Outcome::UnknownClient);
            };
            match crate::companies::merge(conn, id, req.company_id, now).await {
                Ok(_) => {}
                Err(crate::companies::Fail::Db(e)) => return Err(e),
                Err(_) => return Ok(Outcome::UnknownClient),
            }
            (id, name, false, true)
        }
        _ => {
            if !was_client
                && let Some((id, _)) = clients_named(conn, &company_name, req.company_id)
                    .await?
                    .into_iter()
                    .next()
            {
                return Ok(Outcome::ClientExists { id });
            }
            (req.company_id, company_name.clone(), !was_client, false)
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
            sqlx::query_scalar("select app.sales_onboard_project($1, $2, $3, $4, $5, $6, $7)")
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

    if created_client {
        audit::record(
            conn,
            AuditEntry {
                actor: Some(actor),
                preview_of,
                action: "company.became_client",
                target_type: "company",
                target_id: Some(client_id),
                data: json!({ "name": client_name, "source": "sales" }),
                at: now,
            },
        )
        .await?;
    }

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
            target_type: "company",
            target_id: Some(client_id),
            data: json!({
                "project": project.as_uuid(),
                "client_company": client_id,
                "merged_from": merged.then_some(req.company_id),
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
        merged,
    }))
}
