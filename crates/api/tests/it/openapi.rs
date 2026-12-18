//! The OpenAPI contract (Task 11): every route of Tasks 1-10 is documented, with per-audience
//! schemas, and the document is served at `GET /api/openapi.json`.

use crate::common::*;
use axum::http::StatusCode;
use serde_json::Value;
use sqlx::PgPool;

async fn doc(pool: PgPool) -> Value {
    let h = harness(pool).await;
    let res = h.get("/api/openapi.json", None).await;
    assert_eq!(res.status(), StatusCode::OK);
    body_json(res).await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn openapi_lists_all_routes(pool: PgPool) {
    let doc = doc(pool).await;
    let paths = doc["paths"].as_object().expect("paths");
    for (path, methods) in [
        ("/api/health", &["get"][..]),
        ("/api/auth/code/request", &["post"]),
        ("/api/auth/code/verify", &["post"]),
        ("/api/auth/sign-out", &["post"]),
        ("/api/auth/google/start", &["get"]),
        ("/api/auth/google/callback", &["get"]),
        ("/api/auth/sign-in-options", &["get"]),
        ("/api/me", &["get"]),
        ("/api/me/nav-counts", &["get"]),
        ("/api/find", &["get"]),
        ("/api/setup", &["get"]),
        ("/api/projects", &["get"]),
        // AI helper plan, Phase 1: the project draft.
        ("/api/projects/draft/preview", &["post"]),
        ("/api/projects/draft", &["post"]),
        ("/api/projects/draft/store", &["post"]),
        ("/api/projects/draft/{id}", &["get", "put"]),
        ("/api/projects/{id}", &["get"]),
        ("/api/projects/{id}/invitations", &["post"]),
        ("/api/admin/invitations/studio", &["post"]),
        ("/api/admin/invitations/sales", &["post"]),
        ("/api/admin/invitations/sales-roles", &["get"]),
        ("/api/admin/invitations/{id}", &["delete"]),
        ("/api/admin/invitations/{id}/resend", &["post"]),
        ("/api/admin/capabilities", &["get"]),
        ("/api/admin/roles", &["get", "post"]),
        ("/api/admin/roles/{id}", &["patch", "delete"]),
        ("/api/admin/users", &["get"]),
        ("/api/admin/users/{id}", &["patch"]),
        ("/api/admin/preview/{user_id}", &["post"]),
        ("/api/admin/preview/exit", &["post"]),
        // Plan 3: uploads, versions, slots (Task 12).
        ("/api/projects/{id}/uploads", &["post"]),
        ("/api/uploads/{uid}", &["get", "delete"]),
        ("/api/uploads/{uid}/parts", &["post"]),
        ("/api/uploads/{uid}/complete", &["post"]),
        ("/api/me/uploads", &["get"]),
        (
            "/api/projects/{id}/milestones/{mid}/slots",
            &["get", "post"],
        ),
        (
            "/api/projects/{id}/milestones/{mid}/slots/{sid}",
            &["patch"],
        ),
        ("/api/projects/{id}/versions", &["get", "post"]),
        (
            "/api/projects/{id}/versions/{vid}",
            &["get", "patch", "delete"],
        ),
        ("/api/projects/{id}/versions/{vid}/items", &["put"]),
        ("/api/projects/{id}/files/{fid}/reprocess", &["post"]),
        // Plan 3: media access, sharing, downloads, briefs, finals, admin jobs (Task 13).
        ("/api/projects/{id}/files/{fid}/media", &["get"]),
        ("/api/projects/{id}/media-settings", &["put"]),
        (
            "/api/projects/{id}/versions/{vid}/share",
            &["post", "delete"],
        ),
        ("/api/projects/{id}/sharing", &["put"]),
        ("/api/projects/{id}/versions/{vid}/stop-uploads", &["post"]),
        ("/api/projects/{id}/versions/{vid}/unshare", &["post"]),
        ("/api/projects/{id}/versions/{vid}/release", &["post"]),
        ("/api/projects/{id}/watermark", &["put"]),
        ("/api/projects/{id}/versions/{vid}/watermark", &["put"]),
        ("/api/projects/{id}/files/{fid}/download", &["post"]),
        ("/api/projects/{id}/brief", &["get"]),
        ("/api/projects/{id}/brief/{fid}", &["patch", "delete"]),
        ("/api/projects/{id}/delivery", &["get"]),
        ("/api/admin/jobs", &["get"]),
        ("/api/admin/jobs/{id}/replay", &["post"]),
        ("/api/schedule", &["get"]),
        ("/api/me/work", &["get"]),
        ("/api/me/work/tasks/{tid}/status", &["put"]),
        // Plan 7
        ("/api/live", &["get"]),
        ("/api/me/notices", &["get"]),
        ("/api/me/notices/unread", &["get"]),
        ("/api/me/notices/read", &["post"]),
        ("/api/notify/link/{id}", &["get"]),
        ("/api/me/notify", &["get"]),
        ("/api/me/notify/prefs", &["put"]),
        ("/api/me/notify/whatsapp", &["put"]),
        ("/api/me/notify/informed", &["post"]),
        ("/api/me/time-zone", &["put"]),
        ("/api/me/notify/test", &["post"]),
        ("/api/hooks/ses", &["post"]),
        ("/api/hooks/whatsapp", &["get", "post"]),
        ("/api/notify/unsubscribe", &["get", "post"]),
        ("/api/admin/notify", &["get"]),
        ("/api/admin/notify/email/resume", &["post"]),
        ("/api/me/work/milestones/{mid}/status", &["put"]),
        // Plan 8:
        ("/api/admin/people/{id}/privacy", &["get"]),
        ("/api/admin/people/{id}/data-export", &["get"]),
        ("/api/admin/people/{id}/erase", &["post"]),
        ("/api/admin/projects/{id}/media", &["get"]),
        ("/api/admin/projects/{id}/media/delete", &["post"]),
        ("/api/admin/projects/{id}/media/restore", &["post"]),
        // Plan 6 S2: the project contact (studio side).
        ("/api/projects/{id}/contact", &["get", "put"]),
        // Plan 6 client home and progress.
        ("/api/projects/{id}/progress", &["get"]),
        ("/api/me/home", &["get"]),
        // UX redesign S2.
        ("/api/home/studio", &["get"]),
        ("/api/projects/{id}/overview", &["get"]),
        ("/api/projects/{id}/delay-flags/{fid}/settle", &["post"]),
        // 0125-0128: delays and pauses.
        ("/api/projects/{id}/delays", &["get"]),
        ("/api/projects/{id}/delays/move", &["post"]),
        ("/api/projects/{id}/delays/keep", &["post"]),
        ("/api/projects/{id}/delays/ask", &["post"]),
        ("/api/projects/{id}/pause", &["post"]),
        ("/api/projects/{id}/resume", &["post"]),
        ("/api/date-changes/groups/{group}/decide", &["post"]),
        // AI helper.
        ("/api/assistant/chat", &["post"]),
        ("/api/assistant/status", &["get"]),
        ("/api/assistant/settings", &["get", "put"]),
        ("/api/assistant/cards/{id}", &["get"]),
        ("/api/assistant/cards/{id}/confirm", &["post"]),
        ("/api/assistant/cards/{id}/answer", &["post"]),
        ("/api/assistant/cards/{id}/cancel", &["post"]),
    ]
    .into_iter()
    // Sales CRM: each lane lists its routes in tests/it/sales/routes_<lane>.rs.
    .chain(crate::sales::all_routes())
    {
        let item = paths
            .get(path)
            .unwrap_or_else(|| panic!("{path} is not documented"));
        for m in methods {
            assert!(item.get(m).is_some(), "{m} {path} is not documented");
        }
    }
    // The helper's operations carry stable ids for the web's generated client.
    assert_eq!(
        paths["/api/assistant/chat"]["post"]["operationId"],
        "assistant_chat"
    );
    assert_eq!(
        paths["/api/assistant/status"]["get"]["operationId"],
        "assistant_status"
    );
    assert_eq!(
        paths["/api/assistant/cards/{id}"]["get"]["operationId"],
        "assistant_card"
    );
    for (path, id) in [
        ("confirm", "assistant_card_confirm"),
        ("answer", "assistant_card_answer"),
        ("cancel", "assistant_card_cancel"),
    ] {
        assert_eq!(
            paths[format!("/api/assistant/cards/{{id}}/{path}").as_str()]["post"]["operationId"],
            id
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_and_studio_project_shapes_are_separate_schemas(pool: PgPool) {
    let doc = doc(pool).await;
    let schemas = &doc["components"]["schemas"];
    let keys = |name: &str| -> Vec<String> {
        let mut k: Vec<String> = schemas[name]["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("schema {name} missing"))
            .keys()
            .cloned()
            .collect();
        k.sort();
        k
    };
    assert_eq!(
        keys("ProjectSummaryClient"),
        [
            "archived",
            "delivery_date",
            "extra_rounds",
            "id",
            "late",
            "name",
            "on_hold",
            "plan_status",
            "plan_update",
            "round_limit",
            "round_mode",
            "rounds_used",
            "stage",
            "step_rounds",
            "studio_note",
            "turn",
            "turn_due_on"
        ]
    );
    assert_eq!(
        keys("ProjectSummaryStudio"),
        [
            "archived",
            // The project draft's few words of brief (0116): the studio's only.
            "brief_note",
            "client_company_id",
            "client_company_name",
            "client_overdue_days",
            "code",
            "created_on",
            "delivery_date",
            "extra_rounds",
            "feedback_send_mode",
            "health",
            "health_reason",
            "id",
            "job_type",
            // UX D4.
            "milestone_order",
            "name",
            "on_hold",
            "plan_status",
            "plan_update",
            "qc_required",
            "round_limit",
            "round_mode",
            "round_mode_fixed",
            "rounds_used",
            "share_by",
            "stage",
            "step_rounds",
            "studio_note",
            "turn",
            "turn_due_on"
        ]
    );
    assert!(schemas["MeResponse"]["properties"]["studio_caps"].is_object());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schema_names_do_not_collide_between_modules(pool: PgPool) {
    let doc = doc(pool).await;
    let schemas = &doc["components"]["schemas"];
    for name in ["RoleCreateBody", "RoleUpdateBody", "UserUpdateBody"] {
        assert!(schemas.get(name).is_some(), "{name} is missing");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn authenticated_routes_declare_the_session_cookie(pool: PgPool) {
    let doc = doc(pool).await;
    assert_eq!(
        doc["components"]["securitySchemes"]["session"]["name"],
        "xp_session"
    );
    assert!(doc["paths"]["/api/me"]["get"]["security"].is_array());
    assert!(
        doc["paths"]["/api/auth/code/request"]["post"]
            .get("security")
            .is_none(),
        "sign-in routes need no session"
    );
}

/// `OpenApi::merge` keeps the first schema of a name and the first operation of a path and
/// method, silently. Two modules must therefore never register the same name with a different
/// shape, nor document the same operation.
#[test]
fn no_two_modules_define_a_schema_or_an_operation_differently() {
    use std::collections::BTreeMap;
    let mut schemas: BTreeMap<String, (&str, Value)> = BTreeMap::new();
    let mut operations: BTreeMap<(String, String), &str> = BTreeMap::new();
    let mut problems = Vec::new();
    for (module, part) in api::openapi::parts() {
        let part = serde_json::to_value(&part).expect("part serialises");
        if let Some(found) = part["components"]["schemas"].as_object() {
            for (name, schema) in found {
                match schemas.get(name) {
                    Some((first, seen)) if seen != schema => problems.push(format!(
                        "schema {name}: {first} and {module} define it differently"
                    )),
                    Some(_) => {}
                    None => {
                        schemas.insert(name.clone(), (module, schema.clone()));
                    }
                }
            }
        }
        if let Some(paths) = part["paths"].as_object() {
            for (path, item) in paths {
                for method in ["get", "put", "post", "delete", "patch", "head", "options"] {
                    if item.get(method).is_none() {
                        continue;
                    }
                    let key = (path.clone(), method.to_string());
                    if let Some(first) = operations.insert(key, module) {
                        problems.push(format!(
                            "{method} {path}: documented by {first} and {module}"
                        ));
                    }
                }
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The generated schema name is the Rust type name (or its `#[schema(as = ...)]`). Two
/// `ToSchema` types of one name in different modules end up as one schema, so names are unique
/// across the crates whose types reach the contract, even when the shapes happen to agree today.
#[test]
fn schema_type_names_are_unique_in_source() {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("readable source dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("../domain/src"), &mut files);
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("readable source file");
        let mut pending = false;
        let mut alias: Option<String> = None;
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.starts_with("#[derive") && line.contains("ToSchema") {
                pending = true;
            }
            if pending
                && line.starts_with("#[schema(")
                && let Some(rest) = line.split("as = ").nth(1)
            {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
                    .collect();
                alias = name.rsplit("::").next().map(str::to_string);
            }
            let decl = line
                .trim_start_matches("pub(crate) ")
                .trim_start_matches("pub ")
                .split_whitespace()
                .collect::<Vec<_>>();
            if let [kind, name, ..] = decl.as_slice()
                && (*kind == "struct" || *kind == "enum")
            {
                // Types declared inside `macro_rules!` (`$name`) are the domain's id and key
                // enums, whose names are listed in the macro calls and are unique by construction.
                if pending && !name.starts_with('$') {
                    let name: String = name
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    seen.entry(alias.take().unwrap_or(name))
                        .or_default()
                        .push(format!("{}:{}", file.display(), n + 1));
                }
                pending = false;
                alias = None;
            }
        }
    }
    let dupes: Vec<_> = seen.iter().filter(|(_, at)| at.len() > 1).collect();
    assert!(dupes.is_empty(), "duplicate schema names: {dupes:#?}");
    assert!(
        seen.len() > 100,
        "the scan found only {} schema types",
        seen.len()
    );
}

/// `web/src/lib/api/openapi.json` (and the `schema.d.ts` generated from it) is what the web app
/// is typed against: it must be exactly what the server documents. Regenerate with
/// `npm run gen:api` in `web/`.
#[test]
fn committed_contract_matches_the_server() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/lib/api/openapi.json");
    let committed: Value = serde_json::from_str(
        &std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .expect("committed openapi.json is JSON");
    let live = serde_json::to_value(api::openapi::build()).expect("document serialises");
    assert!(
        committed == live,
        "web/src/lib/api/openapi.json is out of date: run `npm run gen:api` in web/"
    );
}
