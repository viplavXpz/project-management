//! The permission matrix, driven by the OpenAPI document (E2E round PERM). Every operation of
//! the contract is called as every kind of caller, so a route added later is covered without
//! anyone remembering to write a test for it:
//!
//! - **Anonymous**: `401 signed_out` everywhere except the routes listed in [`OPEN`].
//! - **Outsiders** (a client of another company, a studio artist not on the project, a member
//!   whose role holds nothing) on a real
//!   project: `404` on every project route, whatever the method and whatever the body, even a
//!   malformed one (PERM-3: a refused caller never gets a `400`, `409` or `422` that confirms
//!   the project exists).
//! - **Admin on a project that does not exist**: `404` on every project route, reads included
//!   (PERM-2: a list route used to answer `200 []`).
//! - **Admin with unknown ids on any other route** and **every caller**: never a `5xx`, and
//!   every error body is JSON (PERM-6).
//!
//! A new route that must answer anonymous callers needs an entry in [`OPEN`]; nothing else.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewVersion};
use domain::planning::MilestoneKind;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

/// Routes that answer a caller with no session (sign-in, health, provider webhooks, the
/// contract itself). Method and path template.
const OPEN: &[(&str, &str)] = &[
    ("GET", "/api/health"),
    ("GET", "/api/health/ready"),
    ("GET", "/api/openapi.json"),
    ("POST", "/api/auth/code/request"),
    ("POST", "/api/auth/code/verify"),
    ("POST", "/api/auth/sign-out"),
    ("GET", "/api/auth/google/start"),
    ("GET", "/api/auth/google/callback"),
    ("GET", "/api/auth/sign-in-options"),
    ("POST", "/api/hooks/ses"),
    ("GET", "/api/hooks/whatsapp"),
    ("POST", "/api/hooks/whatsapp"),
    ("GET", "/api/notify/unsubscribe"),
    ("POST", "/api/notify/unsubscribe"),
];

/// Routes a matrix call would break or hang on (a stream; ending the session under test).
const SKIP: &[(&str, &str)] = &[("GET", "/api/live"), ("POST", "/api/auth/sign-out")];

/// Project routes an outsider legitimately gets something other than `404` from.
const OUTSIDER_EXCEPTIONS: &[(&str, &str)] = &[];

struct Op {
    method: Method,
    template: String,
}

fn operations(doc: &Value) -> Vec<Op> {
    let mut ops = Vec::new();
    for (path, item) in doc["paths"].as_object().expect("paths") {
        for m in ["get", "put", "post", "delete", "patch"] {
            if item.get(m).is_some() {
                ops.push(Op {
                    method: m.to_uppercase().parse().unwrap(),
                    template: path.clone(),
                });
            }
        }
    }
    ops.sort_by(|a, b| (&a.template, a.method.as_str()).cmp(&(&b.template, b.method.as_str())));
    ops
}

/// The path with `{id}` as given and every other parameter a fresh random id.
fn fill(template: &str, project: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}').unwrap() + i;
        let name = &rest[i + 1..j];
        if name == "id" && template.starts_with("/api/projects/{id}") {
            out.push_str(project);
        } else {
            out.push_str(&Uuid::now_v7().to_string());
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    // A route whose query string is required answers its own `400` before anything else.
    if template.ends_with("/files/unattached") {
        out.push_str("?purpose=review");
    }
    out
}

/// A sales person route with `{id}` set to `person` and every other parameter a fresh id.
fn fill_person(template: &str, person: &str) -> String {
    let filled = template.replacen("{id}", person, 1);
    fill(&filled, person)
}

fn is_project_route(template: &str) -> bool {
    template.starts_with("/api/projects/{id}")
}

fn listed(list: &[(&str, &str)], op: &Op) -> bool {
    list.iter()
        .any(|(m, p)| *m == op.method.as_str() && *p == op.template)
}

/// One call; returns the status and whether an error body was JSON.
async fn call(
    h: &Harness,
    op: &Op,
    uri: &str,
    session: Option<&str>,
    body: Option<&str>,
) -> (StatusCode, bool, String) {
    let mut req = Request::builder().method(op.method.clone()).uri(uri);
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("xp_session={s}"));
    }
    let payload = match body {
        Some(b) if op.method != Method::GET && op.method != Method::DELETE => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(b.to_string())
        }
        _ => Body::empty(),
    };
    let res = h.send(req.body(payload).unwrap()).await;
    let status = res.status();
    let ct = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = http_body_util::BodyExt::collect(res.into_body())
        .await
        .unwrap()
        .to_bytes();
    // A CSV export that succeeds answers CSV; every error is still JSON.
    let json_ok = bytes.is_empty()
        || ct.starts_with("application/json")
        || (status.is_success() && ct.starts_with("text/csv"));
    (
        status,
        json_ok,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

const BODIES: &[&str] = &["{}", "[1]", "{\"zz\":1}", "not json"];

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn openapi_permission_matrix(pool: PgPool) {
    let h = harness(pool).await;
    let doc = body_json(h.get("/api/openapi.json", None).await).await;
    let ops: Vec<Op> = operations(&doc)
        .into_iter()
        .filter(|o| !listed(SKIP, o))
        .collect();
    assert!(
        ops.len() > 150,
        "the contract lists {} operations",
        ops.len()
    );

    let asha = h.admin_user().await;
    let admin = h.session_for(asha).await;
    let artist = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let artist_s = h.session_for(artist).await;
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let other = h.studio.client_company("Other Co").await.unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let omar = h
        .studio
        .client(other, "Omar", "omar@other.example")
        .await
        .unwrap();
    let project = h.studio.project(kestrel, "KES-1", "Alpha").await.unwrap();
    h.studio
        .member(
            project,
            riya,
            Some(h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    h.studio
        .milestone(
            project,
            0,
            "Layout",
            MilestoneKind::Internal,
            NaiveDate::from_ymd_opt(2026, 12, 6).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
        )
        .await
        .unwrap();
    // A member of the project whose role holds nothing (a role can be saved empty): every
    // project route is the uniform 404 for them too, whatever they send (PERM-3).
    let empty_role = h
        .studio
        .role(
            domain::principal::Side::Studio,
            "Empty",
            Some(domain::principal::ProjectScope::Assigned),
            &[],
        )
        .await
        .unwrap();
    let nobody = h
        .studio
        .staff("Nobody", "nobody@xperie.nz", empty_role)
        .await
        .unwrap();
    h.studio.assign(project, nobody).await.unwrap();
    let nobody_s = h.session_for(nobody).await;
    let omar_s = h.session_for(omar).await;
    let real = project.as_uuid().to_string();
    let unknown = Uuid::now_v7().to_string();
    // Sales CRM: two reps; rep A owns a person. Rep B, an artist and a client get 404 on it.
    let rep_a = h
        .studio
        .sales_staff("Ravi Rep", "ravi@xperie.nz", h.roles.sales_rep)
        .await
        .unwrap();
    let rep_b = h
        .studio
        .sales_staff("Rina Rep", "rina@xperie.nz", h.roles.sales_rep)
        .await
        .unwrap();
    let rep_b_s = h.session_for(rep_b).await;
    let riya_s = h.session_for(riya).await;
    let rep_a_person = {
        let mut c = h.db.admin.acquire().await.unwrap();
        let co = db::sales::testing::company(&mut c, h.studio.id, Some(rep_a), "Brightleaf")
            .await
            .unwrap();
        db::sales::testing::person(&mut c, co, "Anita Rao", "UNKNOWN", Some("+919876501234"))
            .await
            .unwrap()
            .to_string()
    };
    // Routes that answer without a session: ours and every sales lane's provider callbacks.
    let open: Vec<(&str, &str)> = OPEN
        .iter()
        .copied()
        .chain(crate::sales::all_open())
        .collect();

    let mut failures: Vec<String> = Vec::new();
    for op in &ops {
        let name = format!("{} {}", op.method, op.template);

        // Anonymous: 401 unless open.
        let uri = fill(&op.template, &real);
        let (status, json_ok, text) = call(&h, op, &uri, None, Some("{}")).await;
        if !listed(&open, op) && status != StatusCode::UNAUTHORIZED {
            failures.push(format!("anonymous {name}: {status} {text}"));
        }
        if status.is_server_error() || !json_ok {
            failures.push(format!(
                "anonymous {name}: {status} (json={json_ok}) {text}"
            ));
        }

        if op.template.starts_with("/api/sales/") {
            // Sales: anyone without sales.use gets 404 on every operation, whatever the body.
            for (who, session) in [("studio artist", &artist_s), ("client", &riya_s)] {
                for body in BODIES {
                    let uri = fill_person(&op.template, &rep_a_person);
                    let (status, json_ok, text) =
                        call(&h, op, &uri, Some(session), Some(body)).await;
                    if status != StatusCode::NOT_FOUND || !json_ok {
                        failures.push(format!(
                            "{who} {name} body {body}: {status} (json={json_ok}) {text}"
                        ));
                        break;
                    }
                }
            }
            // A rep on another rep's person: 404.
            if op.template.starts_with("/api/sales/people/{id}") {
                for body in BODIES {
                    let uri = fill_person(&op.template, &rep_a_person);
                    let (status, json_ok, text) =
                        call(&h, op, &uri, Some(&rep_b_s), Some(body)).await;
                    if status != StatusCode::NOT_FOUND || !json_ok {
                        failures.push(format!(
                            "another rep {name} body {body}: {status} (json={json_ok}) {text}"
                        ));
                        break;
                    }
                }
            }
        }

        if is_project_route(&op.template) {
            // Outsiders on the real project: 404 whatever the body.
            if !listed(OUTSIDER_EXCEPTIONS, op) {
                for (who, session) in [
                    ("client of another company", &omar_s),
                    ("unassigned artist", &artist_s),
                    ("member whose role holds nothing", &nobody_s),
                ] {
                    for body in BODIES {
                        let uri = fill(&op.template, &real);
                        let (status, json_ok, text) =
                            call(&h, op, &uri, Some(session), Some(body)).await;
                        if status != StatusCode::NOT_FOUND || !json_ok {
                            failures.push(format!(
                                "{who} {name} body {body}: {status} (json={json_ok}) {text}"
                            ));
                            break;
                        }
                    }
                }
            }
            // Admin on a project that does not exist: 404 whatever the body.
            for body in BODIES {
                let uri = fill(&op.template, &unknown);
                let (status, json_ok, text) = call(&h, op, &uri, Some(&admin), Some(body)).await;
                if status != StatusCode::NOT_FOUND || !json_ok {
                    failures.push(format!("admin, unknown project {name} body {body}: {status} (json={json_ok}) {text}"));
                    break;
                }
            }
        } else if !listed(&open, op) {
            // Any other route as Admin with unknown ids and bad bodies: never a 5xx, JSON errors.
            for body in BODIES {
                let uri = fill(&op.template, &unknown);
                let (status, json_ok, text) = call(&h, op, &uri, Some(&admin), Some(body)).await;
                if status.is_server_error() || !json_ok {
                    failures.push(format!(
                        "admin {name} body {body}: {status} (json={json_ok}) {text}"
                    ));
                    break;
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} matrix failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Every project route gated by one of the Lead's powers (`db::roles::LEAD_CAPS`: owner, D1, B16,
/// B19). An artist on a colleague's project gets `404` from each, whatever the body, as if the
/// project were not there; so does a guest. A route that refuses an assigned artist while it
/// answers the project's creator (who holds the same role) must be listed here, or
/// [`an_assigned_artist_is_refused_every_lead_power`] fails.
const LEAD_ROUTES: &[(&str, &str)] = &[
    // The project's settings and archiving.
    ("PATCH", "/api/projects/{id}"),
    ("POST", "/api/projects/{id}/archive"),
    ("POST", "/api/projects/{id}/unarchive"),
    ("PUT", "/api/projects/{id}/media-settings"),
    ("PUT", "/api/projects/{id}/sharing"),
    ("PUT", "/api/projects/{id}/contact"),
    ("POST", "/api/projects/{id}/pause"),
    ("POST", "/api/projects/{id}/resume"),
    // The plan.
    ("POST", "/api/projects/{id}/plan/send"),
    ("GET", "/api/projects/{id}/plan/questions"),
    ("POST", "/api/projects/{id}/plan/questions/{qid}/answered"),
    // The client's decisions, recorded by the studio.
    ("POST", "/api/projects/{id}/plan/record-confirmation"),
    ("POST", "/api/projects/{id}/record"),
    ("POST", "/api/projects/{id}/versions/{vid}/record-feedback"),
    ("POST", "/api/projects/{id}/versions/{vid}/record-approval"),
    ("GET", "/api/projects/{id}/versions/{vid}/approval-check"),
    ("POST", "/api/projects/{id}/versions/{vid}/logged-comments"),
    (
        "POST",
        "/api/projects/{id}/versions/{vid}/logged-comments/bulk",
    ),
    (
        "PATCH",
        "/api/projects/{id}/versions/{vid}/logged-comments/{cid}",
    ),
    (
        "DELETE",
        "/api/projects/{id}/versions/{vid}/logged-comments/{cid}",
    ),
    // Client people and colleagues.
    ("GET", "/api/projects/{id}/people"),
    ("PATCH", "/api/projects/{id}/people/{user_id}"),
    ("DELETE", "/api/projects/{id}/people/{user_id}"),
    ("POST", "/api/projects/{id}/invitations"),
    ("DELETE", "/api/projects/{id}/studio-people/{user_id}"),
    // Sharing and what the client holds.
    ("POST", "/api/projects/{id}/versions/{vid}/share"),
    ("DELETE", "/api/projects/{id}/versions/{vid}/share"),
    ("GET", "/api/projects/{id}/versions/{vid}/share-check"),
    ("POST", "/api/projects/{id}/versions/{vid}/stop-uploads"),
    ("POST", "/api/projects/{id}/versions/{vid}/unshare"),
    ("POST", "/api/projects/{id}/versions/{vid}/release"),
    ("POST", "/api/projects/{id}/versions/{vid}/withdraw"),
    ("POST", "/api/projects/{id}/milestones/{mid}/review/reopen"),
    // Extra rounds and rounds not counted.
    ("POST", "/api/projects/{id}/requests/{rqid}/decide"),
    ("POST", "/api/projects/{id}/rounds/{rid}/not-counted"),
    // B19: the client's agreed dates, the client-visible note and the watermark.
    ("POST", "/api/projects/{id}/delays/move"),
    ("POST", "/api/projects/{id}/delays/ask"),
    ("POST", "/api/projects/{id}/date-changes"),
    ("POST", "/api/projects/{id}/date-changes/record"),
    ("PUT", "/api/projects/{id}/note"),
    ("PUT", "/api/projects/{id}/watermark"),
    ("PUT", "/api/projects/{id}/versions/{vid}/watermark"),
];

/// What an assigned artist keeps on a colleague's project (B16, B19): drafts, comments, tasks,
/// and keeping the dates when the studio absorbs a delay (round 7, 5.2: recording that feedback
/// came late and settling a flag too, as `…/delays/keep`). Never `404` for them. `{mid}` is a
/// real milestone and `{fid}` a real delay flag, so a refusal cannot hide behind a missing row.
const TEAM_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/projects/{id}/milestones"),
    ("POST", "/api/projects/{id}/milestones"),
    ("POST", "/api/projects/{id}/milestones/{mid}/tasks"),
    ("POST", "/api/projects/{id}/versions"),
    ("POST", "/api/projects/{id}/comments/assign"),
    ("GET", "/api/projects/{id}/delays"),
    ("POST", "/api/projects/{id}/delays/keep"),
    ("POST", "/api/projects/{id}/delay-flags"),
    ("POST", "/api/projects/{id}/delay-flags/{fid}/settle"),
];

/// Of [`TEAM_ROUTES`], what a guest (on the project to QC a draft, or for a comment passed on)
/// keeps with a freelancer's rights (D2): reading the plan and the delays, uploading drafts.
const GUEST_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/projects/{id}/milestones"),
    ("POST", "/api/projects/{id}/versions"),
    ("GET", "/api/projects/{id}/delays"),
];

/// The real rows of the project the Lead matrix runs on.
struct Real {
    project: String,
    milestone: String,
    version: String,
    flag: String,
}

/// [`fill`], with `{mid}`, `{vid}` and a delay flag's `{fid}` the real rows (round 7, 5.7: a
/// random id answers `404` to everyone, so a row would prove nothing).
fn fill_real(template: &str, r: &Real) -> String {
    let mut t = template
        .replace("{mid}", &r.milestone)
        .replace("{vid}", &r.version);
    if t.contains("/delay-flags/{fid}") {
        t = t.replace("{fid}", &r.flag);
    }
    fill(&t, &r.project)
}

/// The template's parameters are all real ones, so the creator never gets `404` from it.
fn all_real(template: &str) -> bool {
    let rest = template
        .replacen("{id}", "", 1)
        .replace("{mid}", "")
        .replace("{vid}", "")
        .replace("/delay-flags/{fid}", "/delay-flags/");
    !rest.contains('{')
}

/// Round 6 (6.3): the matrix as an artist assigned to a colleague's project (Omar) and as a guest
/// on it (Gita), against its creator (Ari, the same built-in Artist role). Every route of
/// [`LEAD_ROUTES`] is `404` for both, whatever the body; the team's routes are not for Omar; a
/// guest keeps only a freelancer's. Then every project route of the contract is called as Omar
/// and as Ari: one that refuses Omar but answers Ari must be in [`LEAD_ROUTES`], so a route that
/// needs a Lead power later is caught.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_assigned_artist_is_refused_every_lead_power(pool: PgPool) {
    let h = harness(pool).await;
    let doc = body_json(h.get("/api/openapi.json", None).await).await;
    let ops: Vec<Op> = operations(&doc)
        .into_iter()
        .filter(|o| !listed(SKIP, o) && is_project_route(&o.template))
        .collect();
    for (method, template) in LEAD_ROUTES.iter().chain(TEAM_ROUTES) {
        assert!(
            ops.iter()
                .any(|o| o.method.as_str() == *method && o.template == *template),
            "{method} {template} is not in the contract"
        );
    }
    let artist = builtin_artist(&h).await;
    let ari = h
        .studio
        .staff("Ari", "ari@xperie.nz", artist)
        .await
        .unwrap();
    let omar = h
        .studio
        .staff("Omar", "omar@xperie.nz", artist)
        .await
        .unwrap();
    let gita = h
        .studio
        .staff("Gita", "gita@xperie.nz", artist)
        .await
        .unwrap();
    let (ari_s, omar_s, gita_s) = (
        h.session_for(ari).await,
        h.session_for(omar).await,
        h.session_for(gita).await,
    );
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(kestrel, "KES-1", "Alpha").await.unwrap();
    sqlx::query("update app.projects set created_by = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(ari.as_uuid())
        .execute(&h.studio.admin)
        .await
        .unwrap();
    h.studio.assign(project, ari).await.unwrap();
    h.studio.assign(project, omar).await.unwrap();
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status, guest) \
         values ($1, $2, $3, null, 'active', true)",
    )
    .bind(project.as_uuid())
    .bind(gita.as_uuid())
    .bind(h.studio.id.as_uuid())
    .execute(&h.studio.admin)
    .await
    .unwrap();
    let milestone = h
        .studio
        .milestone(
            project,
            0,
            "Layout",
            MilestoneKind::Internal,
            NaiveDate::from_ymd_opt(2026, 12, 6).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
        )
        .await
        .unwrap();
    let version = h
        .studio
        .version(NewVersion::internal(milestone, 1, ari))
        .await
        .unwrap();
    let flag: Uuid = sqlx::query_scalar(
        "insert into app.client_delay_flags (studio_id, project_id, milestone_id, expected_on, \
             arrived_on, note, source, flagged_by, created_at) \
         values ($1, $2, $3, $4, $5, 'Feedback came late', 'manual', $6, now()) returning id",
    )
    .bind(h.studio.id.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .bind(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())
    .bind(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap())
    .bind(ari.as_uuid())
    .fetch_one(&h.studio.admin)
    .await
    .unwrap();
    let real = Real {
        project: project.as_uuid().to_string(),
        milestone: milestone.as_uuid().to_string(),
        version: version.to_string(),
        flag: flag.to_string(),
    };
    let find = |method: &str, template: &str| {
        ops.iter()
            .find(|o| o.method.as_str() == method && o.template == template)
            .unwrap()
    };

    let mut failures: Vec<String> = Vec::new();
    // The Lead's powers: 404 for Omar and Gita, whatever the body.
    for (method, template) in LEAD_ROUTES {
        let op = find(method, template);
        for (who, session) in [("assigned artist", &omar_s), ("guest", &gita_s)] {
            for body in BODIES {
                let uri = fill_real(template, &real);
                let (status, json_ok, text) = call(&h, op, &uri, Some(session), Some(body)).await;
                if status != StatusCode::NOT_FOUND || !json_ok {
                    failures.push(format!(
                        "{who} {method} {template} body {body}: {status} (json={json_ok}) {text}"
                    ));
                    break;
                }
            }
        }
    }
    // The team's work: never 404 for Omar; for Gita only what a freelancer holds.
    for (method, template) in TEAM_ROUTES {
        let op = find(method, template);
        let uri = fill_real(template, &real);
        let (status, _, text) = call(&h, op, &uri, Some(&omar_s), Some("{}")).await;
        if status == StatusCode::NOT_FOUND {
            failures.push(format!("assigned artist {method} {template}: 404 {text}"));
        }
        let (status, _, text) = call(&h, op, &uri, Some(&gita_s), Some("{}")).await;
        let guest_keeps = listed(GUEST_ROUTES, op);
        if guest_keeps == (status == StatusCode::NOT_FOUND) {
            failures.push(format!(
                "guest {method} {template}: {status} (keeps it: {guest_keeps}) {text}"
            ));
        }
    }
    // B23 (round 7, 5.4): renaming a client-facing step of a sent plan takes the plan back from
    // the client, so it is the Lead's: `422 plan_sent_lead_only` for Omar (he keeps the route
    // itself, B16), applied for Ari.
    let review = h
        .studio
        .milestone(
            project,
            1,
            "Look review",
            MilestoneKind::Review,
            NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(),
        )
        .await
        .unwrap();
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(project.as_uuid())
        .execute(&h.studio.admin)
        .await
        .unwrap();
    let rename = find("PATCH", "/api/projects/{id}/milestones/{mid}");
    let uri = fill(
        &"/api/projects/{id}/milestones/{mid}".replace("{mid}", &review.as_uuid().to_string()),
        &real.project,
    );
    let body = r#"{"name":"Look"}"#;
    let (status, _, text) = call(&h, rename, &uri, Some(&omar_s), Some(body)).await;
    if status != StatusCode::UNPROCESSABLE_ENTITY || !text.contains("plan_sent_lead_only") {
        failures.push(format!(
            "assigned artist renaming on a sent plan: {status} {text}"
        ));
    }
    let (status, _, text) = call(&h, rename, &uri, Some(&ari_s), Some(body)).await;
    if status != StatusCode::OK {
        failures.push(format!("creator renaming on a sent plan: {status} {text}"));
    }
    // The Lead's side (round 7, 5.7): every row with only real ids answers the project's creator,
    // so its 404 for Omar is the refusal and not a missing row. Archiving is skipped (each later
    // write would answer `project_archived`).
    for (method, template) in LEAD_ROUTES {
        if (*method, *template) == ("POST", "/api/projects/{id}/archive") || !all_real(template) {
            continue;
        }
        let op = find(method, template);
        let uri = fill_real(template, &real);
        let (status, _, text) = call(&h, op, &uri, Some(&ari_s), Some("{}")).await;
        if status == StatusCode::NOT_FOUND {
            failures.push(format!(
                "creator {method} {template}: 404 {text}: the row proves nothing"
            ));
        }
    }
    // Every project route: refused to Omar but answered to Ari means a Lead power, so listed.
    // Archiving is listed and checked above; Ari archiving here would answer every later write
    // `project_archived` first. Deleting the milestone would leave the routes after it nothing
    // real to reach; so would deleting the version.
    for op in &ops {
        if (op.method == Method::POST && op.template == "/api/projects/{id}/archive")
            || (op.method == Method::DELETE && op.template == "/api/projects/{id}/milestones/{mid}")
            || (op.method == Method::DELETE && op.template == "/api/projects/{id}/versions/{vid}")
        {
            continue;
        }
        let uri = fill_real(&op.template, &real);
        let (omar_status, _, _) = call(&h, op, &uri, Some(&omar_s), Some("{}")).await;
        let (ari_status, _, ari_text) = call(&h, op, &uri, Some(&ari_s), Some("{}")).await;
        if omar_status == StatusCode::NOT_FOUND
            && ari_status != StatusCode::NOT_FOUND
            && !listed(LEAD_ROUTES, op)
        {
            failures.push(format!(
                "{} {}: 404 for an assigned artist, {ari_status} for the creator ({ari_text}): \
                 a Lead power not in LEAD_ROUTES",
                op.method, op.template
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
