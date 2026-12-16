//! The Plan 6 x 7 contracts wired at the final merge: the project contact (Plan 6 S2) is the
//! Reply-To of a client's project email (S1-R9) and the first recipient of a client's WhatsApp
//! reply (owner answer); the studio inbox is the fallback.

use crate::common::*;
use notify::webhooks::meta::{self, MetaEvent};
use sqlx::PgPool;

async fn set_contact(w: &World, user: Option<domain::ids::UserId>) {
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(user.map(|u| u.as_uuid()))
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn reply(w: &World, id: &str) {
    let mut conn = w.db.app.acquire().await.unwrap();
    meta::apply_meta(
        &mut conn,
        &MetaEvent::Inbound {
            message_id: id.into(),
            from_e164: "+919800000010".into(),
            text: "Can we move the review to Monday?".into(),
        },
        t0(),
    )
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_reply_goes_to_the_project_contact_first(pool: PgPool) {
    let mut w = world(pool).await;
    w.cfg.reply_to = Some("studio@xperie.nz".into());
    set_contact(&w, Some(w.lead)).await;
    reply(&w, "wamid.C1").await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;

    // The contact Lead hears it (in-app and email); nobody else, and not the studio inbox.
    let all = notices(&w).await;
    let n = notices_of(&all, w.lead);
    assert_eq!(n.len(), 1, "{all:?}");
    assert_eq!(n[0].2, "whatsapp_reply");
    assert!(notices_of(&all, w.admin).is_empty(), "{all:?}");
    let to: Vec<String> = w.email.sent().into_iter().map(|m| m.to).collect();
    assert_eq!(to, vec!["lena@xperie.nz".to_string()]);

    // A contact who can no longer be one (a role limited to assigned projects, Plan 6 C-3):
    // UX review 11.1, the person the client sees then (here the Admin, Ada) hears it.
    sqlx::query("update app.notify_outbox set dedupe_key = dedupe_key || ':old'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.roles set project_scope = 'assigned' where id = (select role_id from app.studio_memberships where user_id = $1)")
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    reply(&w, "wamid.C2").await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let to: Vec<String> = w.email.sent().into_iter().map(|m| m.to).collect();
    assert!(to.contains(&"ada@xperie.nz".to_string()), "{to:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_email_replies_reach_the_project_contact(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, Some(w.lead)).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let sent = w.email.sent();
    let to_riya = sent.iter().find(|m| m.to == "riya@kestrel.com").unwrap();
    assert_eq!(to_riya.reply_to.as_deref(), Some("lena@xperie.nz"));
    // Studio people's emails keep the studio inbox.
    for m in sent.iter().filter(|m| m.to.ends_with("@xperie.nz")) {
        assert_eq!(m.reply_to.as_deref(), Some("studio@xperie.nz"), "{}", m.to);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn without_a_contact_replies_go_to_the_person_the_client_sees(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, None).await;
    share(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let m = w
        .email
        .sent()
        .into_iter()
        .find(|m| m.to == "riya@kestrel.com")
        .unwrap();
    // UX review 11.1: no contact named, so the person the client sees (the Admin, Ada).
    assert_eq!(m.reply_to.as_deref(), Some("ada@xperie.nz"));
}
