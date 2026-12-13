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
use db::testing::MemberStatus;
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
