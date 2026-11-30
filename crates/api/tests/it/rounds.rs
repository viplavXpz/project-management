//! Plan 4 review rounds (Slice B writes its tests below the F4 header and leaves the header
//! alone).

// =============================================================================================
// F4 header: the review fixture endpoint (`POST /api/test/review-fixture`, feature
// `test-endpoints`). `cargo test -p api --features test-endpoints --test it rounds::f4_`
// =============================================================================================

#[cfg(feature = "test-endpoints")]
mod f4_support {
    use axum::http::{Method, StatusCode};
    use serde_json::Value;
    use sqlx::PgPool;

    use crate::common::*;

    /// The test database's owner URL: the test endpoints refuse to run without one.
    pub async fn owner_url(pool: &PgPool) -> String {
        let name: String = sqlx::query_scalar("select current_database()::text")
            .fetch_one(pool)
            .await
            .unwrap();
        let _ = dotenvy::dotenv();
        let base = std::env::var("MIGRATOR_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .expect("DATABASE_URL for the test cluster");
        let mut url = url::Url::parse(&base).unwrap();
        url.set_path(&name);
        url.to_string()
    }

    /// `POST /api/test/review-fixture` with `body`: the status and the JSON answer.
    pub async fn review_fixture(h: &Harness, body: Value) -> (StatusCode, Value) {
        let res = h
            .call(Method::POST, "/api/test/review-fixture", None, Some(body))
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn f4_review_fixture_shared_state_reads_back(pool: sqlx::PgPool) {
    use axum::http::{Method, StatusCode};
    use serde_json::json;
    use uuid::Uuid;

    use crate::common::*;
    use f4_support::*;

    let url = owner_url(&pool).await;
    let h = harness_with(pool.clone(), |c| c.migrator_database_url = url).await;
    let (status, body) = review_fixture(
        &h,
        json!({"state": "shared", "kind": "video", "items": 2, "round_limit": 0,
               "send_mode": "client_lead_only"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = |v: &serde_json::Value| -> Uuid { serde_json::from_value(v.clone()).unwrap() };
    let (project, version) = (id(&body["project_id"]), id(&body["version_id"]));
    assert_eq!(body["state"], "shared");
    assert_eq!(body["client_number"], 1);
    assert_eq!(body["items"].as_array().unwrap().len(), 2);
    assert_eq!(body["artists"].as_array().unwrap().len(), 2);
    for who in ["lead", "client_lead", "reviewer"] {
        assert!(body[who]["email"].is_string(), "{who}: {body}");
    }

    // What was written: a shared review version of a review milestone, two ready items, the
    // project settings, and the people on the project.
    let (kind, visibility, items, ready): (String, String, i64, i64) = sqlx::query_as(
        "select m.kind, v.visibility, \
                (select count(*) from app.version_items where version_id = v.id), \
                (select count(*) from app.version_items vi join app.files f on f.id = vi.file_id \
                 where vi.version_id = v.id and f.status = 'ready' and f.media_kind = 'video') \
         from app.versions v join app.milestones m on m.id = v.milestone_id where v.id = $1",
    )
    .bind(version)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), visibility.as_str(), items, ready),
        ("review", "shared", 2, 2)
    );
    let (limit, mode): (i32, String) =
        sqlx::query_as("select round_limit, feedback_send_mode from app.projects where id = $1")
            .bind(project)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((limit, mode.as_str()), (0, "client_lead_only"));

    // The client lead signs in and sees the shared version in the API.
    let client = h
        .session_for(domain::ids::UserId(id(&body["client_lead"]["user_id"])))
        .await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/projects/{project}/versions"),
            Some(&client),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    assert!(
        list.to_string().contains(&version.to_string()),
        "the client sees the shared version: {list}"
    );

    // No client login: nobody at the client.
    let (status, body) = review_fixture(
        &h,
        json!({"state": "shared", "kind": "image", "no_client_login": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["client_lead"].is_null() && body["reviewer"].is_null(),
        "{body}"
    );
    let clients: i64 = sqlx::query_scalar(
        "select count(*) from app.project_members where project_id = $1 and role_id is not null",
    )
    .bind(id(&body["project_id"]))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clients, 0);
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn f4_unbuilt_state_is_422(pool: sqlx::PgPool) {
    use axum::http::StatusCode;
    use serde_json::json;

    use crate::common::*;
    use f4_support::*;

    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    // Every slice's state answers 422 until its slice builds it.
    for state in [
        "drafts",
        "logged",
        "sent",
        "addressed",
        "approved",
        "extra_pending",
        "recorded",
        "model_pinned",
        "overdue",
        "final_released",
        "assigned",
    ] {
        let (status, body) = review_fixture(&h, json!({"state": state, "kind": "video"})).await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({"error": "fixture_state_not_built"})
            ),
            "{state}"
        );
    }
    let (status, body) = review_fixture(&h, json!({"state": "nonsense"})).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "unknown_state"})
        )
    );
    let (status, body) = review_fixture(&h, json!({"state": "shared", "kind": "pdf"})).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "unknown_fixture"})
        )
    );
}
