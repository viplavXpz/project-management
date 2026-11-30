//! The OpenAPI contract (Task 11): every route of Tasks 1-10 is documented, with per-audience
//! schemas, and the document is served at `GET /api/openapi.json`.


use axum::http::StatusCode;
use crate::common::*;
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
        ("/api/me", &["get"]),
        ("/api/projects", &["get"]),
        ("/api/projects/{id}", &["get"]),
        ("/api/projects/{id}/invitations", &["post"]),
        ("/api/admin/invitations/studio", &["post"]),
        ("/api/admin/invitations/{id}", &["delete"]),
        ("/api/admin/invitations/{id}/resend", &["post"]),
        ("/api/admin/capabilities", &["get"]),
        ("/api/admin/roles", &["get", "post"]),
        ("/api/admin/roles/{id}", &["patch", "delete"]),
        ("/api/admin/users", &["get"]),
        ("/api/admin/users/{id}", &["patch"]),
        ("/api/admin/preview/{user_id}", &["post"]),
        ("/api/admin/preview/exit", &["post"]),
    ] {
        let item = paths
            .get(path)
            .unwrap_or_else(|| panic!("{path} is not documented"));
        for m in methods {
            assert!(item.get(m).is_some(), "{m} {path} is not documented");
        }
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
            "delivery_date",
            "health",
            "id",
            "name",
            "plan_status",
            "plan_update",
            "round_limit",
            "rounds_used",
            "stage",
            "studio_note",
            "turn"
        ]
    );
    assert_eq!(
        keys("ProjectSummaryStudio"),
        [
            "archived",
            "client_company_name",
            "code",
            "delivery_date",
            "feedback_send_mode",
            "health",
            "id",
            "job_type",
            "name",
            "plan_status",
            "plan_update",
            "round_limit",
            "rounds_used",
            "stage",
            "studio_note",
            "turn"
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
