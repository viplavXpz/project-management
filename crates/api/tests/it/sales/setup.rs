//! UI redesign A3: `GET /api/setup`, the setup checklist. Each person sees only the items the
//! spec's table gives them; each item follows the facts; no value ever leaves the server.

use std::sync::Arc;

use api::config::{Config, EmailProvider, WhatsAppProvider};
use api::sales_deps::apollo::ApolloDeps;
use api::sales_deps::calls::CallsDeps;
use axum::http::{Method, StatusCode};
use db::sales::testing::{self as fx, SalesWorld};
use domain::ids::UserId;
use serde_json::Value;
use sqlx::PgPool;

use super::calls::softphone;
use super::google_connect::g_harness;
use super::people::{send, setup};
use crate::common::*;

const ALL: [&str; 8] = [
    "google",
    "calling_reps",
    "calling_server",
    "whatsapp_real",
    "email_notices",
    "apollo",
    "ai_helper",
    "invite_team",
];

/// The sales world on a harness whose config `tweak` changed.
async fn setup_with(pool: PgPool, tweak: impl FnOnce(&mut Config)) -> (Harness, SalesWorld) {
    let h = harness_with(pool, tweak).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    (h, w)
}

async fn items(h: &Harness, who: UserId) -> Vec<Value> {
    let (s, body) = send(h, who, Method::GET, "/api/setup", None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    body["items"].as_array().unwrap().clone()
}

async fn ids(h: &Harness, who: UserId) -> Vec<String> {
    items(h, who)
        .await
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

async fn item(h: &Harness, who: UserId, id: &str) -> Value {
    items(h, who)
        .await
        .into_iter()
        .find(|i| i["id"] == id)
        .unwrap_or_else(|| panic!("no {id}"))
}

async fn deactivate(h: &Harness, user: UserId) {
    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(user.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_person_sees_only_their_items(pool: PgPool) {
    let (h, w) = setup(pool).await;
    assert_eq!(ids(&h, w.rep_a).await, ["google"]);
    assert_eq!(ids(&h, w.lead).await, ["google", "calling_reps", "apollo"]);
    assert_eq!(ids(&h, w.admin).await, ALL);
    // The staff Artist (built-in), and the world's "Artist (limited)".
    let artist = h
        .studio
        .staff("Sam Artist", "sam@xperie.nz", builtin_artist(&h).await)
        .await
        .unwrap();
    assert_eq!(ids(&h, artist).await, Vec::<String>::new());
    assert_eq!(ids(&h, w.artist).await, Vec::<String>::new());
    // A Lead Artist holds neither users.manage nor settings.manage, and no sales right.
    let lead_artist = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    assert_eq!(ids(&h, lead_artist).await, Vec::<String>::new());
    // A client: Not found.
    let kestrel = h.studio.client_company("Kestrel Films").await.unwrap();
    let client = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let s = h.session_for(client).await;
    assert_eq!(
        h.call(Method::GET, "/api/setup", Some(&s), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    // Signed out.
    assert_eq!(
        h.call(Method::GET, "/api/setup", None, None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    // The shape of an item.
    for i in items(&h, w.admin).await {
        let mut keys: Vec<&String> = i.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(
            keys,
            ["detail", "done", "href", "id", "label", "owner_only"],
            "{i}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn items_follow_the_facts(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // The test server calls through the fake: nothing is missing.
    let server = item(&h, w.admin, "calling_server").await;
    assert_eq!(server["done"], true);
    assert_eq!(server["owner_only"], true);
    assert_eq!(server["href"], Value::Null);

    // Reps: Lata (the sales lead), Ravi and Rina. Ravi is set up.
    let mut c = h.db.admin.acquire().await.unwrap();
    softphone(&mut c, &w, w.rep_a, "ravi@xperie.nz", true).await;
    drop(c);
    let reps = item(&h, w.lead, "calling_reps").await;
    assert_eq!(reps["done"], false);
    assert_eq!(reps["detail"], "1 of 3 reps are set up");
    assert_eq!(reps["href"], "/settings/sales/calling");
    assert_eq!(reps["owner_only"], false);
    // The fakes: Apollo has a client.
    assert_eq!(item(&h, w.lead, "apollo").await["done"], true);
    // Only active reps count.
    deactivate(&h, w.lead).await;
    let reps = item(&h, w.admin, "calling_reps").await;
    assert_eq!(reps["done"], false);
    assert_eq!(reps["detail"], "1 of 2 reps are set up");
    // A softphone not yet set up at the provider (no provider user) does not count.
    let mut c = h.db.admin.acquire().await.unwrap();
    softphone(&mut c, &w, w.rep_b, "rina@xperie.nz", false).await;
    drop(c);
    sqlx::query("update app.sales_softphones set provider_user = null where user_id = $1")
        .bind(w.rep_b.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let reps = item(&h, w.admin, "calling_reps").await;
    assert_eq!(reps["done"], false);
    assert_eq!(reps["detail"], "1 of 2 reps are set up");
    // Set up at the provider counts, whatever the on/off switch says (ruling R27).
    sqlx::query(
        "update app.sales_softphones set provider_user = 'rina@xperie.nz', enabled = false \
         where user_id = $1",
    )
    .bind(w.rep_b.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let reps = item(&h, w.admin, "calling_reps").await;
    assert_eq!(reps["done"], true);
    assert_eq!(reps["detail"], "2 of 2 reps are set up");

    // WHATSAPP_PROVIDER=fake: not done; only the server's owner can change it.
    let wa = item(&h, w.admin, "whatsapp_real").await;
    assert_eq!(wa["done"], false);
    assert_eq!(wa["owner_only"], true);
    assert_eq!(wa["href"], Value::Null);
    assert!(wa["detail"].as_str().unwrap().contains("WHATSAPP_PROVIDER"));
    // Email notices are off in the test config (NOTIFY_EMAIL off, capture provider).
    let mail = item(&h, w.admin, "email_notices").await;
    assert_eq!(mail["done"], false);
    assert_eq!(mail["owner_only"], true);
    // The fakes: the AI helper has a model.
    assert_eq!(item(&h, w.admin, "apollo").await["done"], true);
    assert_eq!(item(&h, w.admin, "ai_helper").await["done"], true);
    // Five active studio people.
    let team = item(&h, w.admin, "invite_team").await;
    assert_eq!(team["done"], true);
    assert_eq!(team["href"], "/settings/people?invite=1");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_server_items_follow_its_settings(pool: PgPool) {
    let (mut h, w) = setup_with(pool, |c| {
        c.whatsapp_provider = WhatsAppProvider::Meta;
        c.notify_email_on = true;
        c.email_provider = EmailProvider::Ses;
    })
    .await;
    // Calling settings missing, no Apollo key, no Gemini key; no provider is contacted.
    let mut deps = api::sales_deps::SalesDeps::fake();
    deps.calls = CallsDeps {
        missing: vec!["EXOTEL_VOIP_API_KEY", "EXOTEL_VOIP_WEBHOOK_KEY"],
        ..CallsDeps::default()
    };
    deps.apollo = ApolloDeps::not_set_up();
    h.state.sales = Arc::new(deps);
    h.state.assistant = api::state::AssistantDeps::not_configured();
    h.app = api::build_app(h.state.clone());

    let server = item(&h, w.admin, "calling_server").await;
    assert_eq!(server["done"], false);
    assert_eq!(
        server["detail"],
        "Missing on the server: EXOTEL_VOIP_API_KEY, EXOTEL_VOIP_WEBHOOK_KEY"
    );
    assert_eq!(item(&h, w.admin, "whatsapp_real").await["done"], true);
    assert_eq!(item(&h, w.admin, "email_notices").await["done"], true);
    let apollo = item(&h, w.lead, "apollo").await;
    assert_eq!(apollo["done"], false);
    assert_eq!(apollo["owner_only"], true);
    assert!(
        apollo["detail"]
            .as_str()
            .unwrap()
            .contains("APOLLO_API_KEY")
    );
    let ai = item(&h, w.admin, "ai_helper").await;
    assert_eq!(ai["done"], false);
    assert!(ai["detail"].as_str().unwrap().contains("GEMINI_API_KEY"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_is_done_once_the_persons_own_connection_exists(pool: PgPool) {
    let g = g_harness(pool).await;
    let google = item(&g.h, g.w.rep_a, "google").await;
    assert_eq!(google["done"], false);
    assert_eq!(google["href"], "/settings/email");
    assert_eq!(google["owner_only"], false);
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    assert_eq!(item(&g.h, g.w.rep_a, "google").await["done"], true);
    // Someone else's connection is not theirs.
    assert_eq!(item(&g.h, g.w.rep_b, "google").await["done"], false);
    // A connection Google stopped accepting is to do again.
    sqlx::query(
        "update app.sales_google_connections set state = 'needs_reconnect' where user_id = $1",
    )
    .bind(g.w.rep_a.as_uuid())
    .execute(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(item(&g.h, g.w.rep_a, "google").await["done"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invite_team_is_done_with_two_active_studio_people(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let team = item(&h, admin, "invite_team").await;
    assert_eq!(team["done"], false);
    // An invited person has not joined yet.
    h.invited_staff("Ivan Invited", "ivan@xperie.nz", admin)
        .await;
    assert_eq!(item(&h, admin, "invite_team").await["done"], false);
    h.studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    assert_eq!(item(&h, admin, "invite_team").await["done"], true);
}
