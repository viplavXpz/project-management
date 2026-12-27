//! Sharing by artists and the 5 minutes (the team runs itself, Task 8): who may, what the client
//! sees before, undo, every refusal at the end, races. `cargo test -p api --test it share_queue::`

use std::sync::Mutex;
use std::time::Duration as Ms;

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Duration, TimeZone, Utc};
use db::share_queue::Ran;
use db::testing::{NewComment, NewFile, NewVersion};
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, world};

/// The media world: Lena leads, Arjun is the artist on P1. Its internal version was made by Lena
/// from Arjun's file.
struct S {
    w: MediaWorld,
    v: Uuid,
}

async fn s(pool: PgPool) -> S {
    let w = world(pool).await;
    let v = w.internal_version;
    S { w, v }
}

fn refused(code: &str) -> (StatusCode, Value) {
    (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
}

fn not_found() -> (StatusCode, Value) {
    (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
}

const ARCHIVE: &str = "update app.projects set archived_at = now() where id = $1";
const UNARCHIVE: &str = "update app.projects set archived_at = null where id = $1";

impl S {
    fn uri(&self, tail: &str) -> String {
        self.uri_of(self.v, tail)
    }
    fn uri_of(&self, v: Uuid, tail: &str) -> String {
        format!("/api/projects/{}/versions/{v}{tail}", self.w.p1)
    }
    fn now(&self) -> DateTime<Utc> {
        self.w.h.state.clock.now()
    }
    async fn run(&self) -> Vec<Ran> {
        let ran = api::share_runner::run_once(&self.w.h.state).await;
        ran.into_iter().map(|(_, r)| r).collect()
    }
    async fn call(&self, m: Method, uri: &str, s: &str, b: Option<Value>) -> (StatusCode, Value) {
        let res = self.w.h.call(m, uri, Some(s), b).await;
        (res.status(), body_json(res).await)
    }
    async fn press(&self, s: &str) -> (StatusCode, Value) {
        self.call(Method::POST, &self.uri("/share"), s, None).await
    }
    async fn pressed(&self, s: &str) {
        let (status, body) = self.press(s).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    async fn undo(&self, s: &str) -> (StatusCode, Value) {
        self.call(Method::DELETE, &self.uri("/share"), s, None)
            .await
    }
    async fn sql(&self, sql: &str, id: Uuid) {
        sqlx::query(sql)
            .bind(id)
            .execute(&self.w.h.db.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    async fn one<T>(&self, sql: &str) -> T
    where
        T: Send + Unpin,
        (T,): for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        let (x,): (T,) = sqlx::query_as(sql)
            .fetch_one(&self.w.h.db.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        x
    }
    async fn pending(&self) -> i64 {
        self.one("select count(*) from app.pending_shares").await
    }
    async fn visibility(&self, v: Uuid) -> String {
        let sql = format!("select visibility from app.versions where id = '{v}'");
        self.one(&sql).await
    }
    async fn kept(&self, comment: Uuid) -> bool {
        let sql = format!("select deleted_at is null from app.comments where id = '{comment}'");
        self.one(&sql).await
    }
    async fn settings(&self, share_by: &str, qc: bool) {
        let uri = format!("/api/projects/{}/sharing", self.w.p1);
        let body = json!({ "share_by": share_by, "qc_required": qc });
        let (status, body) = self
            .call(Method::PUT, &uri, &self.w.lead_s, Some(body))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }
    /// The 5 minutes pass: exactly this refusal, nothing shared, the row gone, the history says it.
    async fn fails_with(&self, code: &str) {
        let ran = self.w.h.five_minutes_later().await;
        assert_eq!(ran.len(), 1, "{code}: {ran:?}");
        assert_eq!(ran[0].1, Ran::Refused(code.into()));
        assert_eq!(self.pending().await, 0);
        assert_eq!(self.visibility(self.v).await, "internal");
        assert!(self.w.audit("version.shared").await.is_empty());
        let failed = self.w.audit("version.share_failed").await;
        assert_eq!(failed.last().unwrap()["code"], code);
        let told: i64 = self
            .one("select count(*) from app.notify_outbox where action = 'version.share_failed'")
            .await;
        assert_eq!(told, failed.len() as i64, "the notifier hears of it");
        // Nothing left over: the next run has nothing to do.
        assert!(self.w.h.five_minutes_later().await.is_empty());
    }
    /// An internal version of the review milestone with these files.
    async fn version(&self, number: i32, by: UserId, file: Option<Uuid>) -> Uuid {
        let items: Vec<(Uuid, Uuid)> = file.iter().map(|f| (self.w.slot, *f)).collect();
        let version = NewVersion {
            items: &items,
            ..NewVersion::internal(self.w.review_ms, number, by)
        };
        self.w.h.studio.version(version).await.unwrap()
    }
    async fn file(&self, by: UserId) -> Uuid {
        let file = NewFile::ready(self.w.p1, "review", "x.mp4", by);
        self.w.h.studio.file(file).await.unwrap()
    }
    async fn staff(&self, name: &str, on_project: bool) -> (UserId, String) {
        let h = &self.w.h;
        let email = format!("{}@xperie.nz", name.to_lowercase());
        let user = h.studio.staff(name, &email, h.roles.artist).await.unwrap();
        if on_project {
            h.studio.assign(self.w.p1, user).await.unwrap();
        }
        (user, h.session_for(user).await)
    }
    /// An unsent comment of the client on the version they have.
    async fn client_draft(&self) -> Uuid {
        let sql = format!(
            "select id from app.version_items where version_id = '{}'",
            self.w.shared_version
        );
        let item: Uuid = self.one(&sql).await;
        let draft = NewComment::draft(item, self.w.client);
        self.w.h.studio.comment(draft).await.unwrap()
    }
    /// Everything a client reads.
    async fn client_reads(&self) -> Vec<(String, Value)> {
        let p = self.w.p1;
        let mut out = vec![];
        for uri in [
            "/api/projects".to_string(),
            "/api/me/home".to_string(),
            format!("/api/projects/{p}"),
            format!("/api/projects/{p}/versions"),
            format!("/api/projects/{p}/versions/{}", self.w.shared_version),
            format!("/api/projects/{p}/versions/{}", self.v),
            format!("/api/projects/{p}/progress"),
            format!("/api/projects/{p}/history"),
            format!("/api/projects/{p}/milestones"),
            "/api/me/notices".to_string(),
            self.w.manifest_uri(p, self.w.internal_file),
        ] {
            let (status, body) = self.call(Method::GET, &uri, &self.w.client_s, None).await;
            out.push((format!("{uri} {status}"), body));
        }
        out
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn who_may_share_table(pool: PgPool) {
    let t = s(pool).await;
    let h = &t.w.h;
    // Ben is on the project and did nothing on the version; Cleo made and uploaded one and is not
    // on the project; Fay is a freelancer on it with a version of her own.
    let (_, ben_s) = t.staff("Ben", true).await;
    let (cleo, cleo_s) = t.staff("Cleo", false).await;
    let ends = chrono::NaiveDate::from_ymd_opt(2027, 12, 1).unwrap();
    let fay = h
        .studio
        .freelancer("Fay", "fay@free.example", h.roles.freelancer, ends)
        .await
        .unwrap();
    h.studio.assign(t.w.p1, fay).await.unwrap();
    let fay_s = h.session_for(fay).await;

    let by_arjun = t.version(11, t.w.artist, Some(t.file(cleo).await)).await;
    let uploaded = t
        .version(12, t.w.lead, Some(t.file(t.w.artist).await))
        .await;
    let by_cleo = t.version(13, cleo, Some(t.file(cleo).await)).await;
    let by_fay = t.version(14, fay, Some(t.file(fay).await)).await;
    let mixed = t.version(16, fay, Some(t.file(t.w.artist).await)).await;
    // Made by Lena from a version with Arjun's file: he uploaded nothing to this one.
    let carried = t.version(15, t.w.lead, None).await;
    sqlx::query(
        "insert into app.version_items (studio_id, project_id, version_id, slot_id, file_id, \
         position, carried_from_version_id) \
         select studio_id, project_id, $1, slot_id, file_id, 1, version_id \
         from app.version_items where version_id = $2",
    )
    .bind(carried)
    .bind(uploaded)
    .execute(&h.db.admin)
    .await
    .unwrap();
    let a = t.w.artist_s.as_str();
    // Who, their session, the version, and which setting lets them.
    let rows: Vec<(&str, &str, Uuid, &str)> = vec![
        ("admin", &t.w.admin_s, by_arjun, "any"),
        ("lead", &t.w.lead_s, by_arjun, "any"),
        ("artist who made it", a, by_arjun, "artist"),
        ("artist who uploaded a file", a, uploaded, "artist"),
        ("artist, carried over file only", a, carried, "none"),
        ("artist on the project", &ben_s, by_arjun, "none"),
        ("artist not on the project", &cleo_s, by_cleo, "none"),
        ("freelancer, their own", &fay_s, by_fay, "none"),
        // Made by freelancers only: any full-time artist of the project may (owner ruling).
        ("artist, a freelancer's", &ben_s, by_fay, "artist"),
        ("artist elsewhere, a freelancer's", &cleo_s, by_fay, "none"),
        (
            "artist, a freelancer's with Arjun's file",
            &ben_s,
            mixed,
            "none",
        ),
        ("client, a freelancer's", &t.w.client_s, by_fay, "none"),
        ("viewer", &t.w.viewer_s, by_arjun, "none"),
        ("client", &t.w.client_s, by_arjun, "none"),
    ];
    for share_by in ["artist", "lead"] {
        for qc in [false, true] {
            t.settings(share_by, qc).await;
            for (who, session, v, lets) in &rows {
                let name = format!("{who}, {share_by} shares, qc {qc}");
                let uri = t.uri_of(*v, "/share");
                let check = t.uri_of(*v, "/share-check");
                let got = t.call(Method::POST, &uri, session, None).await;
                let check = t.call(Method::GET, &check, session, None).await;
                if *lets != "any" && *lets != share_by {
                    assert_eq!(got, not_found(), "{name}");
                    assert_eq!(check, not_found(), "{name}: check");
                    let undo = t.call(Method::DELETE, &uri, session, None).await;
                    assert_eq!(undo, not_found(), "{name}: undo");
                    // Whatever they send.
                    let body = Some(json!({ "reason": 7 }));
                    let got = t.call(Method::POST, &uri, session, body).await;
                    assert_eq!(got, not_found(), "{name}: bad body");
                    continue;
                }
                assert_eq!(check.0, StatusCode::OK, "{name}: check");
                let (_, seen) = t.call(Method::GET, &t.uri_of(*v, ""), session, None).await;
                assert_eq!(seen["may_share"], true, "{name}");
                if qc {
                    assert_eq!(got, refused("qc_required"), "{name}");
                    let body = Some(json!({ "reason": "   " }));
                    let got = t.call(Method::POST, &uri, session, body).await;
                    assert_eq!(got, refused("qc_required"), "{name}: blank reason");
                    let body = Some(json!({ "reason": "The client waits on the call" }));
                    let got = t.call(Method::POST, &uri, session, body).await;
                    if *lets == "artist" {
                        assert_eq!(got, refused("qc_required"), "{name}: an artist's reason");
                        continue;
                    }
                    assert_eq!(got.0, StatusCode::OK, "{name}: {}", got.1);
                    let asked = t.w.audit("version.share_requested").await;
                    assert_eq!(
                        asked.last().unwrap()["without_qc_reason"],
                        "The client waits on the call"
                    );
                } else {
                    assert_eq!(got.0, StatusCode::OK, "{name}: {}", got.1);
                }
                let due: DateTime<Utc> = t.one("select due_at from app.pending_shares").await;
                assert_eq!(due, t0() + Duration::minutes(5));
                let undo = t.call(Method::DELETE, &uri, session, None).await;
                assert_eq!(undo.0, StatusCode::NO_CONTENT, "{name}: undo");
            }
        }
    }
    let uri = t.uri_of(by_arjun, "/share");
    let long = Some(json!({ "reason": "x".repeat(301) }));
    let got = t.call(Method::POST, &uri, &t.w.lead_s, long).await;
    assert_eq!(got, refused("share_reason_too_long"));
    let bad = Some(json!({ "reason": 7 }));
    let got = t.call(Method::POST, &uri, &t.w.lead_s, bad).await;
    assert_eq!(got.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.pending().await, 0);

    // A preview changes nothing and offers nothing.
    t.settings("artist", false).await;
    let cookie = t.w.preview_cookie(t.w.artist).await;
    for m in [Method::POST, Method::DELETE] {
        let res = t.w.send_cookie(m, &uri, &cookie, None).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
    let seen = t.uri_of(by_arjun, "");
    let res = t.w.send_cookie(Method::GET, &seen, &cookie, None).await;
    assert_eq!(body_json(res).await["may_share"], false);
}

/// Finals, taking back, stopping uploads and discarding what the client writes stay with the Lead.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_gets_only_the_share(pool: PgPool) {
    let t = s(pool).await;
    let a = t.w.artist_s.clone();
    for tail in ["/unshare", "/stop-uploads", "/release"] {
        let got = t.call(Method::POST, &t.uri(tail), &a, None).await;
        assert_eq!(got, not_found(), "{tail}");
    }
    let sharing = format!("/api/projects/{}/sharing", t.w.p1);
    let body = json!({ "share_by": "artist", "qc_required": false });
    let got = t.call(Method::PUT, &sharing, &a, Some(body)).await;
    assert_eq!(got, not_found());

    // A final the artist made.
    let studio = t.w.h.studio.clone();
    let master = NewFile::ready(t.w.p1, "final", "m.mp4", t.w.artist);
    let master = studio.file(master).await.unwrap();
    let slot = studio
        .slot(t.w.delivery_ms, 1, "Master", t.w.artist)
        .await
        .unwrap();
    let fin = NewVersion {
        kind: "final",
        items: &[(slot, master)],
        ..NewVersion::internal(t.w.delivery_ms, 1, t.w.artist)
    };
    let uri = t.uri_of(studio.version(fin).await.unwrap(), "/share");
    assert_eq!(t.call(Method::POST, &uri, &a, None).await, not_found());
    let got = t.call(Method::POST, &uri, &t.w.lead_s, None).await;
    assert_eq!(got, refused("final_not_shareable"));

    // The client is writing: the artist may not discard that.
    let draft = t.client_draft().await;
    assert_eq!(t.press(&a).await, refused("client_drafting"));
    let discard = t.uri("/share?discard_drafts=true");
    let got = t.call(Method::POST, &discard, &a, None).await;
    assert_eq!(got, refused("client_drafting"));
    assert_eq!(t.pending().await, 0);
    assert!(t.kept(draft).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_client_sees_nothing_before_the_time_and_the_deadline_counts_from_it(pool: PgPool) {
    let t = s(pool).await;
    // Mon 14 Dec, 23:58 in India: it reaches the client on Tuesday.
    let press = Utc.with_ymd_and_hms(2026, 12, 14, 18, 28, 0).unwrap();
    // What they read without any share, at both moments (Version 1 is a day later after midnight).
    let almost = press + Duration::seconds(299);
    t.w.h.clock.set(almost);
    let before_almost = t.client_reads().await;
    t.w.h.clock.set(press);
    let before = t.client_reads().await;
    let ok = before.iter().filter(|(u, _)| u.ends_with("200 OK")).count();
    assert_eq!(
        ok,
        before.len() - 2,
        "all but the version itself: {before:?}"
    );
    let hints = "select count(*) from app.live_events where audience <> 'studio'";
    let live: i64 = t.one(hints).await;
    t.pressed(&t.w.artist_s).await;
    assert_eq!(t.client_reads().await, before, "while it waits");
    assert_eq!(t.one::<i64>(hints).await, live, "no live hint");
    let to_studio = format!(
        "select count(*) from app.live_events where audience = 'studio' and topic = 'versions' \
         and subject_id = '{}'",
        t.v
    );
    assert!(t.one::<i64>(&to_studio).await > 0, "the studio's tabs hear");
    let messages: i64 = t.one("select count(*) from app.notify_outbox").await;
    assert_eq!(messages, 0, "no message");
    // The studio sees who and when.
    let (_, v) = t.call(Method::GET, &t.uri(""), &t.w.lead_s, None).await;
    assert_eq!(
        v["share_pending"],
        json!({ "due_at": "2026-12-14T18:33:00Z", "asked_by": "Arjun", "asked_by_me": false })
    );
    // One second early: nothing.
    t.w.h.clock.set(almost);
    assert!(t.run().await.is_empty());
    assert_eq!(t.client_reads().await, before_almost);

    let carried_out = press + Duration::seconds(307);
    t.w.h.clock.set(carried_out);
    assert_eq!(t.run().await, [Ran::Shared(2)]);
    let (by, at, due): (Uuid, DateTime<Utc>, chrono::NaiveDate) = sqlx::query_as(
        "select shared_by, shared_at, feedback_due_on from app.versions where id = $1",
    )
    .bind(t.v)
    .fetch_one(&t.w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(by, t.w.artist.as_uuid(), "as the one who pressed");
    assert_eq!(at, carried_out, "not the press");
    assert_eq!(
        due.to_string(),
        "2026-12-16",
        "the working day after Tuesday"
    );
    let actor: Uuid = t
        .one("select actor_user_id from app.audit_events where action = 'version.shared'")
        .await;
    assert_eq!(actor, t.w.artist.as_uuid());
    let after = t.client_reads().await;
    assert_ne!(after, before);
    for (uri, body) in &after {
        let text = body.to_string();
        for word in [
            "share_by",
            "qc_required",
            "share_pending",
            "may_share",
            "Arjun",
        ] {
            assert!(!text.contains(word), "{word} in {uri}: {text}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_leaves_no_trace_and_is_for_the_sharer_and_the_lead(pool: PgPool) {
    let t = s(pool).await;
    let before = t.client_reads().await;
    let (_, ben_s) = t.staff("Ben", true).await;

    t.pressed(&t.w.artist_s).await;
    assert_eq!(t.undo(&ben_s).await, not_found(), "a colleague");
    assert_eq!(t.undo(&t.w.client_s).await, not_found(), "the client");
    assert_eq!(t.undo(&t.w.artist_s).await.0, StatusCode::NO_CONTENT);
    let again = t.undo(&t.w.artist_s).await;
    assert_eq!(again.0, StatusCode::NO_CONTENT, "again");
    assert!(
        t.w.h.five_minutes_later().await.is_empty(),
        "nothing is due"
    );
    assert_eq!(t.client_reads().await, before);

    // The Lead may undo an artist's; on a project archived meanwhile too.
    t.pressed(&t.w.artist_s).await;
    t.sql(ARCHIVE, t.w.p1.as_uuid()).await;
    assert_eq!(t.undo(&t.w.lead_s).await.0, StatusCode::NO_CONTENT);
    t.sql(UNARCHIVE, t.w.p1.as_uuid()).await;
    assert_eq!(t.w.audit("version.share_undone").await.len(), 2);

    // Too late.
    t.pressed(&t.w.artist_s).await;
    assert_eq!(t.w.h.five_minutes_later().await.len(), 1);
    assert_eq!(t.undo(&t.w.artist_s).await, refused("already_shared"));
    assert_eq!(t.undo(&t.w.lead_s).await, refused("already_shared"));
    assert_eq!(t.undo(&ben_s).await, not_found());
    assert_eq!(t.press(&t.w.artist_s).await, refused("already_shared"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_version_whose_share_waits_does_not_change(pool: PgPool) {
    let t = s(pool).await;
    let file = t.file(t.w.artist).await;
    let other = t.version(7, t.w.artist, Some(file)).await;
    t.pressed(&t.w.artist_s).await;
    let (a, lead) = (&t.w.artist_s, &t.w.lead_s);
    let pending = refused("version_share_pending");
    let item = t.uri(&format!("/items/{}", t.w.slot));
    let begin = json!({ "purpose": "review", "filename": "b.mp4", "size": 10,
                        "version_id": t.v, "slot_name": "Second" });
    for (m, uri, who, body) in [
        (Method::PATCH, t.uri(""), a, Some(json!({ "label": "x" }))),
        (
            Method::PUT,
            item.clone(),
            a,
            Some(json!({ "file_id": file })),
        ),
        (Method::DELETE, item, a, None),
        (
            Method::PUT,
            t.uri("/items"),
            a,
            Some(json!({ "items": [] })),
        ),
        (
            Method::POST,
            format!("/api/projects/{}/uploads", t.w.p1),
            a,
            Some(begin),
        ),
        (Method::DELETE, t.uri(""), lead, None),
        (
            Method::PUT,
            t.uri("/watermark"),
            lead,
            Some(json!({ "mode": "off" })),
        ),
    ] {
        let got = t.call(m.clone(), &uri, who, body).await;
        assert_eq!(got, pending, "{m} {uri}");
    }
    // One share of a milestone at a time.
    assert_eq!(t.press(a).await, refused("share_pending"));
    let uri = t.uri_of(other, "/share");
    let got = t.call(Method::POST, &uri, lead, None).await;
    assert_eq!(got, refused("share_pending"));

    assert_eq!(t.undo(a).await.0, StatusCode::NO_CONTENT);
    let label = Some(json!({ "label": "x" }));
    let got = t.call(Method::PATCH, &t.uri(""), a, label).await;
    assert!(got.0.is_success(), "{got:?}");
}

/// Review Focus 2: whatever changes in the 5 minutes, nothing is half-shared and it is said why.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_refusal_at_the_end(pool: PgPool) {
    let t = s(pool).await;
    let (p1, artist) = (t.w.p1.as_uuid(), t.w.artist.as_uuid());
    let cases: Vec<(&str, Uuid, &str, &str)> = vec![
        ("project_archived", p1, ARCHIVE, UNARCHIVE),
        (
            "not_allowed",
            p1,
            "update app.projects set share_by = 'lead' where id = $1",
            "update app.projects set share_by = 'artist' where id = $1",
        ),
        (
            "qc_required",
            p1,
            "update app.projects set qc_required = true where id = $1",
            "update app.projects set qc_required = false where id = $1",
        ),
        (
            "not_allowed",
            artist,
            "update app.project_members set status = 'removed' where user_id = $1",
            "update app.project_members set status = 'active' where user_id = $1",
        ),
        (
            "not_allowed",
            artist,
            "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
            "update app.users set status = 'active', deactivated_at = null where id = $1",
        ),
        (
            "not_allowed",
            artist,
            "update app.studio_memberships set is_freelancer = true, \
             access_ends_on = '2027-01-01' where user_id = $1",
            "update app.studio_memberships set is_freelancer = false, \
             access_ends_on = null where user_id = $1",
        ),
        (
            "files_not_ready",
            t.w.internal_file,
            "update app.files set status = 'processing' where id = $1",
            "update app.files set status = 'ready' where id = $1",
        ),
    ];
    for (code, id, change, back) in cases {
        t.pressed(&t.w.artist_s).await;
        t.sql(change, id).await;
        t.fails_with(code).await;
        t.sql(back, id).await;
    }
    // The client started a comment meanwhile.
    t.pressed(&t.w.artist_s).await;
    let draft = t.client_draft().await;
    t.fails_with("client_drafting").await;

    // A Lead who confirmed the discard and gave a reason is an artist when the time comes: neither
    // counts any more, though as the version's maker they may still share.
    let set_role = format!(
        "update app.studio_memberships set role_id = $1 where user_id = '{}'",
        t.w.lead
    );
    let roles = &t.w.h.roles;
    t.w.h.studio.assign(t.w.p1, t.w.lead).await.unwrap();
    t.settings("artist", true).await;
    let uri = t.uri("/share?discard_drafts=true");
    let why = Some(json!({ "reason": "Call at noon" }));
    let got = t.call(Method::POST, &uri, &t.w.lead_s, why.clone()).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    t.sql(&set_role, roles.artist.as_uuid()).await;
    t.fails_with("qc_required").await;
    t.sql(&set_role, roles.lead.as_uuid()).await;

    let got = t.call(Method::POST, &uri, &t.w.lead_s, why).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    t.settings("artist", false).await;
    t.sql(&set_role, roles.artist.as_uuid()).await;
    t.fails_with("client_drafting").await;
    assert!(t.kept(draft).await, "the client's words are still there");
    t.sql(&set_role, roles.lead.as_uuid()).await;

    // Still the Lead: it goes, and the confirmed discard happens then, not at the press.
    let got = t.call(Method::POST, &uri, &t.w.lead_s, None).await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    assert!(t.kept(draft).await, "not at the press");
    assert_eq!(t.w.h.five_minutes_later().await[0].1, Ran::Shared(2));
    assert!(!t.kept(draft).await);
}

/// Review Focus 5: two API processes for a moment during a release.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_runners_share_once(pool: PgPool) {
    let t = s(pool).await;
    t.pressed(&t.w.artist_s).await;
    t.w.h.clock.set(t0() + Duration::minutes(6));
    let (a, b, c) = tokio::join!(t.run(), t.run(), t.run());
    let ran = [a, b, c, t.run().await].concat();
    let shared = ran.iter().filter(|r| **r == Ran::Shared(2)).count();
    assert_eq!(shared, 1, "{ran:?}");
    assert!(
        ran.iter()
            .all(|r| matches!(r, Ran::Shared(_) | Ran::Nothing)),
        "{ran:?}"
    );
    assert_eq!(t.w.audit("version.shared").await.len(), 1);
    assert_eq!(t.pending().await, 0);
}

/// The runner and an undo, in both forced orders and left to chance: exactly one wins, and neither
/// waits for the other while it holds something (no deadlock).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_against_the_runner(pool: PgPool) {
    let t = s(pool).await;
    let h = &t.w.h;
    let later = || h.clock.set(t.now() + Duration::minutes(6));
    // The undo first: it waits for a writer that holds the project; the runner passes by.
    t.pressed(&t.w.artist_s).await;
    later();
    let mut writer = h.db.admin.begin().await.unwrap();
    sqlx::query("select 1 from app.projects where id = $1 for no key update")
        .bind(t.w.p1.as_uuid())
        .execute(&mut *writer)
        .await
        .unwrap();
    let (undone, ()) = tokio::join!(t.undo(&t.w.artist_s), async {
        tokio::time::sleep(Ms::from_millis(300)).await;
        assert_eq!(t.run().await, [Ran::Nothing], "busy: next time");
        assert_eq!(t.pending().await, 1);
        writer.rollback().await.unwrap();
    });
    assert_eq!(undone.0, StatusCode::NO_CONTENT);
    assert!(t.run().await.is_empty());
    assert_eq!(t.visibility(t.v).await, "internal");

    // The runner first: it holds the project and the row when the undo arrives.
    t.pressed(&t.w.artist_s).await;
    later();
    let mut runner = h.db.app.begin().await.unwrap();
    let claimed: i64 = sqlx::query_scalar("select count(*) from app.claim_share($1, $2)")
        .bind(t.v)
        .bind(t.now())
        .fetch_one(&mut *runner)
        .await
        .unwrap();
    assert_eq!(claimed, 1);
    let (undone, ()) = tokio::join!(t.undo(&t.w.artist_s), async {
        tokio::time::sleep(Ms::from_millis(300)).await;
        // What the runner does next, in the same transaction.
        db::tx::set_local_user(&mut runner, t.w.artist)
            .await
            .unwrap();
        sqlx::query("delete from app.pending_shares where version_id = $1")
            .bind(t.v)
            .execute(&mut *runner)
            .await
            .unwrap();
        let v = domain::ids::VersionId(t.v);
        db::versions::share(&mut runner, t.w.p1, v, t.w.artist, t.now())
            .await
            .unwrap();
        runner.commit().await.unwrap();
    });
    assert_eq!(undone, refused("already_shared"));
    assert_eq!(t.visibility(t.v).await, "shared");

    // Left to chance, on fresh versions.
    for n in 0..12 {
        let file = t.file(t.w.artist).await;
        let v = t.version(20 + n, t.w.artist, Some(file)).await;
        let uri = t.uri_of(v, "/share");
        let got = t.call(Method::POST, &uri, &t.w.artist_s, None).await;
        assert_eq!(got.0, StatusCode::OK, "{}", got.1);
        later();
        let (undone, _) = tokio::join!(
            async {
                tokio::time::sleep(Ms::from_millis(n as u64 * 3)).await;
                t.call(Method::DELETE, &uri, &t.w.artist_s, None).await
            },
            t.run()
        );
        t.run().await;
        let visibility = t.visibility(v).await;
        if undone.0 == StatusCode::NO_CONTENT {
            assert_eq!(visibility, "internal", "round {n}");
        } else {
            assert_eq!(undone, refused("already_shared"), "round {n}");
            assert_eq!(visibility, "shared", "round {n}");
        }
        assert_eq!(t.pending().await, 0, "round {n}");
    }
}

/// Review Focus 5: the database connection dies while the share is carried out, as in a restart.
/// All of it is taken back, and the next run shares it once.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_restart_during_the_run_shares_once_afterwards(pool: PgPool) {
    let t = s(pool).await;
    let admin = &t.w.h.db.admin;
    t.pressed(&t.w.artist_s).await;
    // Due a while ago: the API was down too.
    t.w.h.clock.set(t0() + Duration::minutes(50));
    // The run gets stuck on the version, after it claimed the share and deleted its row.
    let mut holder = admin.begin().await.unwrap();
    sqlx::query("select 1 from app.versions where id = $1 for update")
        .bind(t.v)
        .execute(&mut *holder)
        .await
        .unwrap();
    let (ran, killed) = tokio::join!(t.run(), async {
        let mut killed = None;
        for _ in 0..50 {
            tokio::time::sleep(Ms::from_millis(100)).await;
            // xp_app's own session: the owner of this test database may not end it.
            let pid: Option<i32> = sqlx::query_scalar(
                "select pid from pg_locks where not granted \
                 and pid <> pg_backend_pid() \
                 and pid in (select pid from pg_stat_activity where datname = current_database()) \
                 limit 1",
            )
            .fetch_optional(&t.w.h.db.app)
            .await
            .unwrap();
            if let Some(pid) = pid {
                let sql = "select pg_terminate_backend($1)";
                let done = sqlx::query_scalar::<_, bool>(sql)
                    .bind(pid)
                    .fetch_one(&t.w.h.db.app)
                    .await;
                killed = Some(done.unwrap());
                break;
            }
        }
        holder.rollback().await.unwrap();
        killed
    });
    assert_eq!(killed, Some(true), "the runner's connection was ended");
    assert!(ran.is_empty(), "{ran:?}");
    assert_eq!(t.pending().await, 1, "everything as it was");
    assert_eq!(t.visibility(t.v).await, "internal");
    assert!(t.w.audit("version.share_failed").await.is_empty());

    assert_eq!(t.run().await, [Ran::Shared(2)]);
    assert!(t.run().await.is_empty());
    assert_eq!(t.w.audit("version.shared").await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_two_choices_per_project(pool: PgPool) {
    let t = s(pool).await;
    let project = format!("/api/projects/{}", t.w.p1);
    let uri = format!("{project}/sharing");
    let (_, p) = t.call(Method::GET, &project, &t.w.lead_s, None).await;
    assert_eq!(
        (&p["share_by"], &p["qc_required"]),
        (&json!("artist"), &json!(false))
    );
    t.settings("lead", true).await;
    t.settings("lead", true).await;
    let (_, p) = t.call(Method::GET, &project, &t.w.artist_s, None).await;
    assert_eq!(
        (&p["share_by"], &p["qc_required"]),
        (&json!("lead"), &json!(true))
    );
    let changes = t.w.audit("project.sharing_changed").await;
    assert_eq!(changes.len(), 1, "no entry for no change");
    let artist = json!({ "share_by": "artist", "qc_required": false });
    assert_eq!(changes[0]["before"], artist);
    let lead = json!({ "share_by": "lead", "qc_required": true });
    assert_eq!(changes[0]["after"], lead);
    for who in [&t.w.artist_s, &t.w.viewer_s, &t.w.client_s] {
        let got = t.call(Method::PUT, &uri, who, Some(artist.clone())).await;
        assert_eq!(got, not_found());
    }
    let bad = Some(json!({ "share_by": "client", "qc_required": false }));
    let got = t.call(Method::PUT, &uri, &t.w.lead_s, bad).await;
    assert_eq!(got, refused("invalid_share_by"));
    let half = Some(json!({ "share_by": "lead" }));
    let got = t.call(Method::PUT, &uri, &t.w.lead_s, half).await;
    assert_eq!(got.0, StatusCode::BAD_REQUEST);
    t.sql(ARCHIVE, t.w.p1.as_uuid()).await;
    let got = t.call(Method::PUT, &uri, &t.w.lead_s, Some(artist)).await;
    assert_eq!(got, refused("project_archived"));
    let (_, p) = t.call(Method::GET, &project, &t.w.client_s, None).await;
    assert!(
        p.get("share_by").is_none() && p.get("qc_required").is_none(),
        "{p}"
    );
}

/// Erasing a person covers the reason they wrote, and their contacts in a colleague's.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_and_export_cover_the_reason(pool: PgPool) {
    let t = s(pool).await;
    t.settings("artist", true).await;
    let why = Some(json!({ "reason": "arjun@xperie.nz says it is fine" }));
    let got = t
        .call(Method::POST, &t.uri("/share"), &t.w.lead_s, why)
        .await;
    assert_eq!(got.0, StatusCode::OK, "{}", got.1);
    for (who, texts) in [(t.w.lead, 1), (t.w.artist, 0)] {
        let uri = format!("/api/admin/people/{who}/data-export");
        let (status, data) = t.call(Method::GET, &uri, &t.w.admin_s, None).await;
        assert_eq!(status, StatusCode::OK, "{data}");
        let reasons = data["sections"]["share_reasons"].as_array().unwrap();
        assert_eq!(reasons.len(), texts, "only what they wrote: {data}");
        if let Some(r) = reasons.first() {
            assert_eq!(r["text"], "arjun@xperie.nz says it is fine");
        }
    }
    for (who, name, left) in [
        (t.w.artist, "Arjun", "says it is fine"),
        (t.w.lead, "Lena", "[Removed at the person's request"),
    ] {
        let uri = format!("/api/admin/people/{who}/erase");
        let body = json!({ "confirm_name": name, "reason": "Asked by email" });
        let got = t.call(Method::POST, &uri, &t.w.admin_s, Some(body)).await;
        assert!(got.0.is_success(), "{got:?}");
        let reason: String = t.one("select reason from app.pending_shares").await;
        assert!(!reason.contains("arjun@xperie.nz"), "{reason}");
        assert!(reason.contains(left), "{reason}");
    }
    // Her words in the history are gone too, also when a restore brings them back.
    let removed = "[Removed at the person's request";
    let kept =
        || async { t.w.audit("version.share_requested").await[0]["without_qc_reason"].clone() };
    assert!(kept().await.as_str().unwrap().starts_with(removed));
    t.sql(
        "update app.audit_events set data = jsonb_set(data, '{without_qc_reason}', '\"old words\"') \
         where target_id = $1 and action = 'version.share_requested'",
        t.v,
    )
    .await;
    t.sql(
        "update app.pending_shares set reason = 'old words' where version_id = $1",
        t.v,
    )
    .await;
    let replayed: i32 = t.one("select app.privacy_reapply()").await;
    assert_eq!(replayed, 2);
    assert!(kept().await.as_str().unwrap().starts_with(removed));
    let reason: String = t.one("select reason from app.pending_shares").await;
    assert!(reason.starts_with(removed), "{reason}");
    // The time comes: she is gone, so nothing is shared.
    t.fails_with("not_allowed").await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_runner_ends_guest_access_once_a_minute(pool: PgPool) {
    let t = s(pool).await;
    let h = &t.w.h;
    let (guest, _) = t.staff("Gia", true).await;
    let make = "update app.project_members set guest = true, status = 'active' where user_id = $1";
    let status = format!("select status from app.project_members where user_id = '{guest}'");
    t.sql(make, guest.as_uuid()).await;
    let last = Mutex::new(None);
    api::share_runner::end_guests(&h.state, &last).await;
    assert_eq!(t.one::<String>(&status).await, "removed");
    t.sql(make, guest.as_uuid()).await;
    h.clock.set(t0() + Duration::seconds(50));
    api::share_runner::end_guests(&h.state, &last).await;
    assert_eq!(t.one::<String>(&status).await, "active", "not yet");
    h.clock.set(t0() + Duration::seconds(60));
    api::share_runner::end_guests(&h.state, &last).await;
    assert_eq!(t.one::<String>(&status).await, "removed");
}

/// What was taken back was shown to the client once: only `version.share` gives it to them again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_version_taken_back_is_the_leads_to_share_again(pool: PgPool) {
    let t = s(pool).await;
    t.pressed(&t.w.artist_s).await;
    assert_eq!(t.w.h.five_minutes_later().await[0].1, Ran::Shared(2));
    let uri = t.uri("/unshare");
    let got = t.call(Method::POST, &uri, &t.w.lead_s, None).await;
    assert_eq!(got.0, StatusCode::NO_CONTENT, "{}", got.1);
    assert_eq!(t.press(&t.w.artist_s).await, not_found());
    let (_, v) = t.call(Method::GET, &t.uri(""), &t.w.artist_s, None).await;
    assert_eq!(v["may_share"], false);

    // The same at the end: Lena presses, and is an artist when the time comes.
    t.pressed(&t.w.lead_s).await;
    t.w.h.studio.assign(t.w.p1, t.w.lead).await.unwrap();
    let set_role = format!(
        "update app.studio_memberships set role_id = $1 where user_id = '{}'",
        t.w.lead
    );
    t.sql(&set_role, t.w.h.roles.artist.as_uuid()).await;
    let ran = t.w.h.five_minutes_later().await;
    assert_eq!(ran[0].1, Ran::Refused("not_allowed".into()));
    assert_eq!(t.visibility(t.v).await, "internal");

    t.sql(&set_role, t.w.h.roles.lead.as_uuid()).await;
    t.pressed(&t.w.lead_s).await;
    assert_eq!(t.w.h.five_minutes_later().await[0].1, Ran::Shared(2));
}

/// D12: no role makes a freelancer share, not even one with `version.share`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_never_shares(pool: PgPool) {
    use domain::capability::Cap;
    let t = s(pool).await;
    let h = &t.w.h;
    let caps = [
        Cap::ProjectView,
        Cap::VersionViewInternal,
        Cap::VersionUpload,
        Cap::VersionShare,
    ];
    let role = h
        .studio
        .role(
            domain::principal::Side::Studio,
            "Producer",
            Some(domain::principal::ProjectScope::All),
            &caps,
        )
        .await
        .unwrap();
    let pia = h.studio.staff("Pia", "pia@xperie.nz", role).await.unwrap();
    h.studio.assign(t.w.p1, pia).await.unwrap();
    let pia_s = h.session_for(pia).await;
    let own = t.version(9, pia, Some(t.file(pia).await)).await;
    let uri = t.uri_of(own, "/share");
    let freelance = "update app.studio_memberships set is_freelancer = true, \
                     access_ends_on = '2027-12-01' where user_id = $1";
    let full_time = "update app.studio_memberships set is_freelancer = false, \
                     access_ends_on = null where user_id = $1";
    for share_by in ["artist", "lead"] {
        t.settings(share_by, false).await;
        // Full-time she may: pressed, and then she is a freelancer.
        let got = t.call(Method::POST, &uri, &pia_s, None).await;
        assert_eq!(got.0, StatusCode::OK, "{}", got.1);
        t.sql(freelance, pia.as_uuid()).await;
        let undo = t.call(Method::DELETE, &uri, &pia_s, None).await;
        assert_eq!(undo, not_found(), "{share_by}: undo");
        let ran = h.five_minutes_later().await;
        assert_eq!(ran[0].1, Ran::Refused("not_allowed".into()), "{share_by}");
        for v in [own, t.v] {
            let uri = t.uri_of(v, "/share");
            let got = t.call(Method::POST, &uri, &pia_s, None).await;
            assert_eq!(got, not_found(), "{share_by}");
            let (_, seen) = t.call(Method::GET, &t.uri_of(v, ""), &pia_s, None).await;
            assert_eq!(seen["may_share"], false, "{share_by}");
        }
        t.sql(full_time, pia.as_uuid()).await;
    }
}

/// Make the database fail, in a way that is no refusal, whenever this version is shared.
async fn break_sharing_of(t: &S, versions: &str) {
    let sql = format!(
        "create function app.test_break() returns trigger language plpgsql as $$ begin \
         if new.visibility = 'shared' and old.visibility = 'internal' and {versions} then \
         raise exception 'broken' using errcode = 'XX000'; end if; return new; end $$; \
         grant execute on function app.test_break() to xp_app; \
         create trigger zz_test_break before update on app.versions \
         for each row execute function app.test_break();"
    );
    sqlx::raw_sql(&sql).execute(&t.w.h.db.admin).await.unwrap();
}

/// A share that keeps failing is given up 15 minutes after its first attempt, and said.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_share_that_keeps_failing_is_given_up(pool: PgPool) {
    let t = s(pool).await;
    break_sharing_of(&t, &format!("new.id = '{}'", t.v)).await;
    t.pressed(&t.w.artist_s).await;
    // The API was down for half an hour: the 15 minutes count from the first attempt, not the due time.
    let first = t0() + Duration::minutes(30);
    for minutes in [0, 1, 14] {
        t.w.h.clock.set(first + Duration::minutes(minutes));
        assert!(t.run().await.is_empty(), "{minutes}");
        assert_eq!(t.pending().await, 1, "{minutes}: still tried");
        assert!(t.w.audit("version.share_failed").await.is_empty());
    }
    t.w.h.clock.set(first + Duration::minutes(15));
    assert_eq!(t.run().await, [Ran::Refused("refused".into())]);
    assert_eq!(t.pending().await, 0);
    assert_eq!(t.visibility(t.v).await, "internal");
    let failed = t.w.audit("version.share_failed").await;
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["code"], "refused");
    assert_eq!(failed[0]["asked_by"], json!(t.w.artist));
    let told: i64 = t
        .one("select count(*) from app.notify_outbox where action = 'version.share_failed'")
        .await;
    assert_eq!(told, 1);
    assert!(t.run().await.is_empty());
}

/// A panic in one piece of work is its own end, not the runner's.
#[tokio::test]
async fn a_panic_does_not_end_the_runner() {
    use api::share_runner::guarded;
    let broken = guarded("test", async { panic!("broken on purpose") });
    assert_eq!(broken.await, None::<()>);
    assert_eq!(guarded("test", async { 7 }).await, Some(7));
}

/// Fifty shares that fail and are older do not keep a good one waiting.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stuck_shares_do_not_block_the_others(pool: PgPool) {
    use domain::planning::MilestoneKind;
    let t = s(pool).await;
    break_sharing_of(&t, &format!("new.id <> '{}'", t.v)).await;
    let studio = &t.w.h.studio;
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    let file = t.file(t.w.artist).await;
    for n in 0..50 {
        let ms = studio
            .milestone(
                t.w.p1,
                10 + n,
                &format!("M{n}"),
                MilestoneKind::Review,
                day,
                day,
            )
            .await
            .unwrap();
        let slot = studio.slot(ms, 1, "Hero", t.w.lead).await.unwrap();
        let v = NewVersion {
            items: &[(slot, file)],
            ..NewVersion::internal(ms, 1, t.w.artist)
        };
        let v = studio.version(v).await.unwrap();
        sqlx::query(
            "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id, \
             asked_by, asked_at, due_at) select id, studio_id, project_id, milestone_id, $2, $3, $3 \
             from app.versions where id = $1",
        )
        .bind(v)
        .bind(t.w.artist.as_uuid())
        .bind(t0() - Duration::minutes(30))
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    }
    t.pressed(&t.w.artist_s).await;
    t.w.h.clock.set(t0() + Duration::minutes(6));
    let ran = [t.run().await, t.run().await].concat();
    assert_eq!(ran, [Ran::Shared(2)]);
    assert_eq!(t.pending().await, 50);
}

async fn ready_rows(t: &S) -> usize {
    let uri = "/api/home/studio";
    let (status, home) = t.call(Method::GET, uri, &t.w.lead_s, None).await;
    assert_eq!(status, StatusCode::OK, "{home}");
    home["needs_you"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == "version_ready_to_share" && r["version_id"] == json!(t.v))
        .count()
}

/// The Lead's row: only where the Lead shares, not while a share waits, not before QC.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_leads_row_follows_the_settings(pool: PgPool) {
    let t = s(pool).await;
    assert_eq!(ready_rows(&t).await, 0, "the artist shares");
    t.settings("lead", true).await;
    assert_eq!(ready_rows(&t).await, 0, "waiting for QC");
    t.settings("lead", false).await;
    assert_eq!(ready_rows(&t).await, 1);
    t.pressed(&t.w.lead_s).await;
    assert_eq!(ready_rows(&t).await, 0, "its share waits");
    assert_eq!(t.undo(&t.w.lead_s).await.0, StatusCode::NO_CONTENT);
    assert_eq!(ready_rows(&t).await, 1);
}

/// With the artists sharing, the Lead's home has only what no artist can share.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_leads_row_for_what_no_artist_can_share(pool: PgPool) {
    let mut t = s(pool).await;
    let ends = chrono::NaiveDate::from_ymd_opt(2027, 12, 1).unwrap();
    let roles = &t.w.h.roles;
    let fay =
        t.w.h
            .studio
            .freelancer("Fay", "fay@free.example", roles.freelancer, ends)
            .await
            .unwrap();
    t.w.h.studio.assign(t.w.p1, fay).await.unwrap();
    assert_eq!(ready_rows(&t).await, 0, "Arjun uploaded a file: he can");

    t.v = t.version(3, t.w.lead, Some(t.file(t.w.lead).await)).await;
    assert_eq!(ready_rows(&t).await, 1, "made by the Lead");

    // Round 3 (4.1): a freelancer's is the Lead's, though Arjun may share it too.
    t.v = t.version(4, fay, Some(t.file(fay).await)).await;
    assert_eq!(ready_rows(&t).await, 1, "a freelancer's: no artist made it");
    let (_, seen) = t.call(Method::GET, &t.uri(""), &t.w.artist_s, None).await;
    assert_eq!(seen["may_share"], true, "{seen}");
    let off = "update app.project_members set status = 'removed' where user_id = $1";
    t.sql(off, t.w.artist.as_uuid()).await;
    assert_eq!(ready_rows(&t).await, 1, "no full-time artist is left");
    // A Lead on the project is not one: the row is for them.
    t.w.h.studio.assign(t.w.p1, t.w.lead).await.unwrap();
    assert_eq!(ready_rows(&t).await, 1);
    let back = "update app.project_members set status = 'active' where user_id = $1";
    t.sql(back, t.w.artist.as_uuid()).await;
    assert_eq!(ready_rows(&t).await, 1);

    // Taken back.
    t.v = t
        .version(5, t.w.artist, Some(t.file(t.w.artist).await))
        .await;
    assert_eq!(ready_rows(&t).await, 0);
    t.pressed(&t.w.artist_s).await;
    t.w.h.five_minutes_later().await;
    let uri = t.uri("/unshare");
    let got = t.call(Method::POST, &uri, &t.w.lead_s, None).await;
    assert_eq!(got.0, StatusCode::NO_CONTENT, "{}", got.1);
    assert_eq!(ready_rows(&t).await, 1, "taken back");
}

/// A guest (somebody from outside, here for a check or a hand-over) never shares (B3), not even a
/// draft they made: the Lead keeps the row for it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_who_made_the_draft_leaves_the_row_with_the_lead(pool: PgPool) {
    let mut t = s(pool).await;
    let off = "update app.project_members set status = 'removed' where user_id = $1";
    t.sql(off, t.w.artist.as_uuid()).await;
    let (guest, _) = t.staff("Gia", true).await;
    let make = "update app.project_members set guest = true where user_id = $1";
    t.sql(make, guest.as_uuid()).await;
    t.v = t.version(3, t.w.lead, Some(t.file(t.w.lead).await)).await;
    assert_eq!(ready_rows(&t).await, 1, "the guest made nothing of it");
    t.v = t.version(4, guest, Some(t.file(guest).await)).await;
    assert_eq!(
        ready_rows(&t).await,
        1,
        "the guest made it, and a guest never shares"
    );
}

/// Round 3 (4.5, tc #3): a guest's share that was already waiting when B3 shipped is refused at
/// the end of the 5 minutes, nothing reaches the client, and the Lead's row comes back.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guests_share_waiting_from_before_b3_is_refused(pool: PgPool) {
    let t = s(pool).await;
    // Arjun uploaded the draft's file and pressed share before B3; since then he is a guest.
    sqlx::query(
        "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id, \
         asked_by, asked_at, due_at) \
         select id, studio_id, project_id, milestone_id, $2, $3, $3 from app.versions where id = $1",
    )
    .bind(t.v)
    .bind(t.w.artist.as_uuid())
    .bind(t.now())
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    let make = "update app.project_members set guest = true where user_id = $1";
    t.sql(make, t.w.artist.as_uuid()).await;
    assert_eq!(ready_rows(&t).await, 0, "its share waits");
    t.fails_with("not_allowed").await;
    assert_eq!(ready_rows(&t).await, 1, "the Lead's again");
}

/// A passed request.
async fn qc_passed_by_the_lead(t: &S) {
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, \
         state, asked_at, answered_at) \
         select studio_id, project_id, id, $2, $3, 'passed', $4, $4 \
         from app.versions where id = $1",
    )
    .bind(t.v)
    .bind(t.w.artist.as_uuid())
    .bind(t.w.lead.as_uuid())
    .bind(t0())
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn passed_qc_lets_the_artist_share(pool: PgPool) {
    let t = s(pool).await;
    t.settings("artist", true).await;
    assert_eq!(t.press(&t.w.artist_s).await, refused("qc_required"));
    qc_passed_by_the_lead(&t).await;
    t.pressed(&t.w.artist_s).await;
    assert_eq!(t.w.h.five_minutes_later().await[0].1, Ran::Shared(2));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_leads_row_comes_with_passed_qc(pool: PgPool) {
    let t = s(pool).await;
    t.settings("lead", true).await;
    assert_eq!(ready_rows(&t).await, 0);
    qc_passed_by_the_lead(&t).await;
    assert_eq!(ready_rows(&t).await, 1);
}

/// QC passed at the press and no longer when the time comes: nothing is shared, and it is said.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn qc_that_no_longer_counts_stops_the_share(pool: PgPool) {
    let t = s(pool).await;
    t.settings("artist", true).await;
    qc_passed_by_the_lead(&t).await;
    t.pressed(&t.w.artist_s).await;
    t.sql(
        "update app.qc_requests set state = 'reset' where version_id = $1",
        t.v,
    )
    .await;
    t.fails_with("qc_required").await;

    // Passed, shared pressed, and somebody is asked again meanwhile: the new answer is still open.
    t.sql(
        "update app.qc_requests set state = 'passed' where version_id = $1",
        t.v,
    )
    .await;
    t.pressed(&t.w.artist_s).await;
    let (mia, _) = t.staff("Mia", true).await;
    t.w.h.clock.set(t.now() + Duration::seconds(10));
    let body = json!({ "checker": mia });
    let uri = t.uri("/qc");
    let got = t.call(Method::POST, &uri, &t.w.artist_s, Some(body)).await;
    assert!(got.0.is_success(), "{got:?}");
    t.fails_with("qc_required").await;
    let open: i64 = t
        .one("select count(*) from app.qc_requests where state = 'asked'")
        .await;
    assert_eq!(open, 1, "the question stands: nothing was shared");
}

/// B3 (owner, 24 Dec 2026): a guest never shares, not even a draft they made; with nothing else
/// left for them, they go.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_does_not_share(pool: PgPool) {
    let t = s(pool).await;
    let h = &t.w.h;
    let make = "update app.project_members set guest = true where user_id = $1";
    t.sql(make, t.w.artist.as_uuid()).await;
    let status = format!(
        "select status from app.project_members where user_id = '{}'",
        t.w.artist
    );
    assert_eq!(t.press(&t.w.artist_s).await, not_found());
    assert_eq!(t.pending().await, 0);
    api::share_runner::end_guests(&h.state, &Mutex::new(None)).await;
    assert_eq!(t.one::<String>(&status).await, "removed");
}

/// A guest who is there to check is not one of the project's artists: a freelancer's draft is not
/// theirs to share, and the Lead's row does not go away because of them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_checker_does_not_share_a_freelancers_draft(pool: PgPool) {
    let mut t = s(pool).await;
    let h = &t.w.h;
    let ends = chrono::NaiveDate::from_ymd_opt(2027, 12, 1).unwrap();
    let fay = h
        .studio
        .freelancer("Fay", "fay@free.example", h.roles.freelancer, ends)
        .await
        .unwrap();
    h.studio.assign(t.w.p1, fay).await.unwrap();
    let (mia, mia_s) = t.staff("Mia", false).await;
    t.v = t.version(4, fay, Some(t.file(fay).await)).await;
    let off = "update app.project_members set status = 'removed' where user_id = $1";
    t.sql(off, t.w.artist.as_uuid()).await;
    assert_eq!(ready_rows(&t).await, 1, "no full-time artist is there");

    let body = Some(json!({ "checker": mia }));
    let got = t.call(Method::POST, &t.uri("/qc"), &t.w.lead_s, body).await;
    assert_eq!(got.0, StatusCode::CREATED, "{}", got.1);
    let guest = format!(
        "select guest and status = 'active' from app.project_members where user_id = '{mia}'"
    );
    assert!(t.one::<bool>(&guest).await, "a guest with an open request");
    assert_eq!(t.press(&mia_s).await, not_found());
    let (_, seen) = t.call(Method::GET, &t.uri(""), &mia_s, None).await;
    assert_eq!(seen["may_share"], false);
    assert_eq!(ready_rows(&t).await, 0, "a colleague checks it (I9)");
    t.sql("delete from app.qc_requests where version_id = $1", t.v)
        .await;
    assert_eq!(ready_rows(&t).await, 1, "still the Lead's");
    assert_eq!(t.pending().await, 0);
}

/// B3: a guest who made the draft, whether they asked for its check or answer one, does not share
/// it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_maker_does_not_share(pool: PgPool) {
    let t = s(pool).await;
    let h = &t.w.h;
    let (mia, _) = t.staff("Mia", true).await;
    let make = "update app.project_members set guest = true where user_id = $1";
    let insert = "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, \
                  checker_id, asked_at) select studio_id, project_id, id, $2, $3, $4 \
                  from app.versions where id = $1";
    // Once the request is one they made, once one they answer.
    let (arjun, v2) = (
        t.w.artist,
        t.version(3, t.w.artist, Some(t.file(t.w.artist).await))
            .await,
    );
    t.sql(make, arjun.as_uuid()).await;
    for (v, by, checker) in [(t.v, arjun, mia), (v2, mia, arjun)] {
        sqlx::query(insert)
            .bind(v)
            .bind(by.as_uuid())
            .bind(checker.as_uuid())
            .bind(t.now())
            .execute(&h.db.admin)
            .await
            .unwrap();
        let uri = t.uri_of(v, "/share");
        let got = t.call(Method::POST, &uri, &t.w.artist_s, None).await;
        assert_eq!(got, not_found(), "{v}");
    }
    assert_eq!(t.pending().await, 0);
}

/// Freelancers hand nothing to a client, finals included, whatever their role holds; and nothing
/// of it is on their home. Taking files back stays with `version.share`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_never_releases_finals(pool: PgPool) {
    let t = s(pool).await;
    let h = &t.w.h;
    h.studio.ready_to_release(t.w.p1, t.w.lead).await.unwrap();
    let master = NewFile::ready(t.w.p1, "final", "m.mp4", t.w.lead);
    let master = h.studio.file(master).await.unwrap();
    let slot = h
        .studio
        .slot(t.w.delivery_ms, 1, "Master", t.w.lead)
        .await
        .unwrap();
    let fin = NewVersion {
        kind: "final",
        items: &[(slot, master)],
        ..NewVersion::internal(t.w.delivery_ms, 1, t.w.lead)
    };
    let fin = h.studio.version(fin).await.unwrap();
    // The Lead's role, in full.
    let pia = h
        .studio
        .staff("Pia", "pia@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    h.studio.assign(t.w.p1, pia).await.unwrap();
    let pia_s = h.session_for(pia).await;
    let ready = async || {
        let (status, home) = t.call(Method::GET, "/api/home/studio", &pia_s, None).await;
        assert_eq!(status, StatusCode::OK, "{home}");
        let rows = home["needs_you"].as_array().unwrap();
        rows.iter()
            .filter(|r| r["kind"] == "version_ready_to_share")
            .count()
    };
    t.settings("lead", false).await;
    assert!(ready().await >= 1, "full-time, hers to do");
    let set = "update app.studio_memberships set is_freelancer = true, \
               access_ends_on = '2027-12-01' where user_id = $1";
    t.sql(set, pia.as_uuid()).await;
    assert_eq!(ready().await, 0);
    let release = t.uri_of(fin, "/release");
    let got = t.call(Method::POST, &release, &pia_s, None).await;
    assert_eq!(got, not_found());
    let out = format!("select released_at is not null from app.versions where id = '{fin}'");
    assert!(!t.one::<bool>(&out).await);

    let got = t.call(Method::POST, &release, &t.w.lead_s, None).await;
    assert_eq!(got.0, StatusCode::NO_CONTENT, "{}", got.1);
    let body = Some(json!({ "reason": "Wrong grade" }));
    let uri = t.uri_of(fin, "/withdraw");
    let got = t.call(Method::POST, &uri, &pia_s, body).await;
    assert_eq!(got.0, StatusCode::NO_CONTENT, "{}", got.1);
}

/// The dialog says the client's day before the press: what the share would set when it is carried
/// out (now plus the wait), and the wait itself. A day kept by an earlier share wins.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_check_says_the_clients_day_and_the_wait(pool: PgPool) {
    let t = s(pool).await;
    // Mon 14 Dec, 23:58 in India: it would reach the client on Tuesday, due on the working day after.
    t.w.h
        .clock
        .set(Utc.with_ymd_and_hms(2026, 12, 14, 18, 28, 0).unwrap());
    let uri = t.uri("/share-check");
    let (status, check) = t.call(Method::GET, &uri, &t.w.lead_s, None).await;
    assert_eq!(status, StatusCode::OK, "{check}");
    assert_eq!(check["feedback_due_on"], "2026-12-16");
    assert_eq!(check["hold_seconds"], 300);
    // The same day the share then sets.
    t.pressed(&t.w.lead_s).await;
    t.w.h
        .clock
        .set(Utc.with_ymd_and_hms(2026, 12, 14, 18, 34, 0).unwrap());
    assert_eq!(t.run().await, [Ran::Shared(2)]);
    let set: chrono::NaiveDate =
        sqlx::query_scalar("select feedback_due_on from app.versions where id = $1")
            .bind(t.v)
            .fetch_one(&t.w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(set.to_string(), "2026-12-16");
    // A due day kept from before wins.
    sqlx::query("update app.versions set feedback_due_on = '2026-12-30' where id = $1")
        .bind(t.v)
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    let (_, check) = t.call(Method::GET, &uri, &t.w.lead_s, None).await;
    assert_eq!(check["feedback_due_on"], "2026-12-30");
    // 0126: on hold, no day counts, so none is promised.
    sqlx::query(
        "insert into app.project_pauses (studio_id, project_id, paused_on, paused_at, paused_by) \
         select studio_id, project_id, '2026-12-14', now(), created_by from app.versions \
         where id = $1",
    )
    .bind(t.v)
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    let (status, check) = t.call(Method::GET, &uri, &t.w.lead_s, None).await;
    assert_eq!(status, StatusCode::OK, "{check}");
    assert!(check.get("feedback_due_on").is_none(), "{check}");
}

/// The Lead's ready row says where QC stands: who passed it, or that it was not checked.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_leads_row_says_the_qc_state(pool: PgPool) {
    let t = s(pool).await;
    t.settings("lead", false).await;
    let row = |home: &Value| {
        home["needs_you"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "version_ready_to_share" && r["version_id"] == json!(t.v))
            .cloned()
            .expect("the row")
    };
    let (_, home) = t
        .call(Method::GET, "/api/home/studio", &t.w.lead_s, None)
        .await;
    assert_eq!(row(&home)["qc"], json!({ "passed": false }));
    qc_passed_by_the_lead(&t).await;
    let (_, home) = t
        .call(Method::GET, "/api/home/studio", &t.w.lead_s, None)
        .await;
    assert_eq!(row(&home)["qc"], json!({ "passed": true, "by": "Lena" }));
}

/// Final review O1: after a long outage (or a restore) a client never gets an old share by surprise.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_share_an_hour_overdue_is_refused(pool: PgPool) {
    let t = s(pool).await;
    t.pressed(&t.w.artist_s).await;
    t.w.h.clock.set(t0() + Duration::minutes(66));
    assert_eq!(t.run().await, [Ran::Refused("not_in_time".into())]);
    assert_eq!(t.pending().await, 0);
    assert_eq!(t.visibility(t.v).await, "internal");
    let failed = t.w.audit("version.share_failed").await;
    assert_eq!(failed[0]["code"], "not_in_time");
    // Pressed again, it goes; and one that is exactly an hour late still does.
    t.pressed(&t.w.artist_s).await;
    t.w.h.clock.set(t0() + Duration::minutes(66 + 65));
    assert_eq!(t.run().await, [Ran::Shared(2)]);
}

/// S3: another colour view is another picture: not while a share of it waits, and what was checked
/// counts as not checked.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_exr_view_is_a_changed_file(pool: PgPool) {
    let t = s(pool).await;
    let file: Uuid = t
        .one(&format!(
            "select file_id from app.version_items where version_id = '{}' limit 1",
            t.v
        ))
        .await;
    t.sql(
        "update app.files set source_format = 'exr', media_kind = 'image' where id = $1",
        file,
    )
    .await;
    let uri = format!("/api/projects/{}/files/{file}/reprocess", t.w.p1);
    let ask = async |view: &str| {
        let body = Some(json!({ "exr_view": view }));
        let got = t.call(Method::POST, &uri, &t.w.artist_s, body).await;
        sqlx::query("update app.jobs set status = 'succeeded'")
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
        got
    };
    qc_passed_by_the_lead(&t).await;
    let state = "select state from app.qc_requests";
    // The view it has: the same picture.
    assert_eq!(ask("standard").await.0, StatusCode::ACCEPTED);
    assert_eq!(t.one::<String>(state).await, "passed");
    t.pressed(&t.w.artist_s).await;
    assert_eq!(ask("standard").await.0, StatusCode::ACCEPTED);
    assert_eq!(ask("aces_sdr").await, refused("version_share_pending"));
    assert_eq!(t.one::<String>(state).await, "passed");
    assert_eq!(t.undo(&t.w.artist_s).await.0, StatusCode::NO_CONTENT);
    assert_eq!(ask("aces_sdr").await.0, StatusCode::ACCEPTED);
    assert_eq!(t.one::<String>(state).await, "reset");
    let reset = t.w.audit("qc.reset").await;
    assert_eq!(reset[0]["reason"], "files_changed");
}

/// I9: a draft that is with a colleague, or came back with "needs work", is not ready.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_leads_row_leaves_out_what_is_in_qc(pool: PgPool) {
    let t = s(pool).await;
    t.settings("lead", false).await;
    assert_eq!(ready_rows(&t).await, 1);
    for (state, answered, rows) in [
        ("asked", None, 0),
        ("needs_work", Some(t0()), 0),
        ("passed", Some(t0()), 1),
    ] {
        sqlx::query("delete from app.qc_requests")
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
        sqlx::query(
            "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, \
             state, asked_at, answered_at) \
             select studio_id, project_id, id, $2, $3, $4, $5, $6 from app.versions where id = $1",
        )
        .bind(t.v)
        .bind(t.w.artist.as_uuid())
        .bind(t.w.lead.as_uuid())
        .bind(state)
        .bind(t0())
        .bind(answered)
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
        assert_eq!(ready_rows(&t).await, rows, "{state}");
    }
}

/// I4: whoever may share reads why they cannot now, on the version and in the check; and which
/// number the client will see.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn who_may_share_reads_why_not(pool: PgPool) {
    let t = s(pool).await;
    let read = async |s: &str| {
        let (status, v) = t.call(Method::GET, &t.uri(""), s, None).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let (status, check) = t.call(Method::GET, &t.uri("/share-check"), s, None).await;
        assert_eq!(status, StatusCode::OK, "{check}");
        assert_eq!(v["share_blocked"], check["share_blocked"]);
        (v["share_blocked"].clone(), check["becomes"].clone())
    };
    assert_eq!(read(&t.w.artist_s).await, (Value::Null, json!(2)));
    let ms = t.w.review_ms.as_uuid();
    let file: Uuid = t
        .one(&format!(
            "select file_id from app.version_items where version_id = '{}' limit 1",
            t.v
        ))
        .await;
    for (on, off, id, code) in [
        (
            "update app.files set status = 'processing' where id = $1",
            "update app.files set status = 'ready' where id = $1",
            file,
            "files_not_ready",
        ),
        (
            "update app.milestones set status = 'done', completed_at = now() where id = $1",
            "update app.milestones set status = 'in_progress', completed_at = null where id = $1",
            ms,
            "review_approved",
        ),
        (
            "update app.milestones set kind = 'internal' where id = $1",
            "update app.milestones set kind = 'review' where id = $1",
            ms,
            "internal_milestone",
        ),
        (ARCHIVE, UNARCHIVE, t.w.p1.as_uuid(), "project_archived"),
    ] {
        t.sql(on, id).await;
        for s in [&t.w.artist_s, &t.w.lead_s] {
            assert_eq!(read(s).await.0, code);
        }
        t.sql(off, id).await;
    }
    // Nothing of it for who may not share.
    let (_, other) = t.staff("Omar", true).await;
    t.settings("lead", false).await;
    t.sql(ARCHIVE, t.w.p1.as_uuid()).await;
    let (_, v) = t.call(Method::GET, &t.uri(""), &other, None).await;
    assert_eq!(v["may_share"], false);
    assert!(v.get("share_blocked").is_none());
}

/// Re-review I-2: while a file is made again it still says ready, and shows the old picture. Until
/// the new one is there nobody is asked about it, nobody answers for it, and the client gets
/// neither; a run that ended, whatever way, holds nothing up.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_file_that_is_made_again_is_not_ready(pool: PgPool) {
    let t = s(pool).await;
    let file: Uuid = t
        .one(&format!(
            "select file_id from app.version_items where version_id = '{}' limit 1",
            t.v
        ))
        .await;
    t.sql(
        "update app.files set source_format = 'exr', media_kind = 'image' where id = $1",
        file,
    )
    .await;
    let again = async |view: &str| {
        let uri = format!("/api/projects/{}/files/{file}/reprocess", t.w.p1);
        let body = Some(json!({ "exr_view": view }));
        let got = t.call(Method::POST, &uri, &t.w.artist_s, body).await;
        assert_eq!(got.0, StatusCode::ACCEPTED, "{}", got.1);
    };
    let jobs = async |status: &str| {
        sqlx::query(
            "update app.jobs set status = $1,              lease_token = case when $1 = 'running' then gen_random_uuid() end,              lease_expires_at = case when $1 = 'running' then now() end              where status in ('queued', 'running')",
        )
        .bind(status)
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    };
    let blocked = async || {
        let (_, v) = t.call(Method::GET, &t.uri(""), &t.w.artist_s, None).await;
        let uri = t.uri("/share-check");
        let (_, check) = t.call(Method::GET, &uri, &t.w.artist_s, None).await;
        assert_eq!(v["share_blocked"], check["share_blocked"]);
        v["share_blocked"].clone()
    };
    let (omar, omar_s) = t.staff("Omar", true).await;
    let ask = async || {
        let body = Some(json!({ "checker": omar }));
        t.call(Method::POST, &t.uri("/qc"), &t.w.artist_s, body)
            .await
    };

    // Another view, and at once the share and the question.
    again("aces_sdr").await;
    for status in ["queued", "running"] {
        jobs(status).await;
        assert_eq!(blocked().await, "files_not_ready", "{status}");
        assert_eq!(t.press(&t.w.artist_s).await, refused("files_not_ready"));
        assert_eq!(ask().await, refused("files_not_ready"));
    }
    // Given up: the picture that is there is the one everybody sees.
    jobs("dead").await;
    assert_eq!(blocked().await, Value::Null);
    let (status, q) = ask().await;
    assert_eq!(status, StatusCode::CREATED, "{q}");

    // Made again while the checker looks, with the same view: the request stays, the answer waits.
    again("aces_sdr").await;
    let uri = t.uri(&format!("/qc/{}/answer", q["id"].as_str().unwrap()));
    let pass = async || {
        let body = Some(json!({ "passed": true }));
        t.call(Method::POST, &uri, &omar_s, body).await
    };
    assert_eq!(pass().await, refused("files_not_ready"));
    jobs("failed").await;
    assert_eq!(pass().await.0, StatusCode::OK);

    // What only adds something (a poster, a still for a comment) holds nothing up.
    sqlx::query(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, max_attempts)          select studio_id, 'render_model_poster', jsonb_build_object('file_id', id),                 'poster:' || id || ':1', now(), 3 from app.files where id = $1",
    )
    .bind(file)
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(blocked().await, Value::Null);

    // Made again while the share waits: the runner waits for it, up to its hour.
    t.pressed(&t.w.artist_s).await;
    again("aces_sdr").await;
    for minutes in [6, 30, 65] {
        t.w.h.clock.set(t0() + Duration::minutes(minutes));
        assert_eq!(t.run().await, [Ran::Nothing], "{minutes}");
        assert_eq!(t.pending().await, 1);
        assert_eq!(t.visibility(t.v).await, "internal");
    }
    jobs("succeeded").await;
    assert_eq!(t.run().await, [Ran::Shared(2)]);
}

/// The same past the hour: said like any share that was not sent in time.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_share_does_not_wait_for_a_file_forever(pool: PgPool) {
    let t = s(pool).await;
    t.pressed(&t.w.artist_s).await;
    let file: Uuid = t
        .one(&format!(
            "select file_id from app.version_items where version_id = '{}' limit 1",
            t.v
        ))
        .await;
    let uri = format!("/api/projects/{}/files/{file}/reprocess", t.w.p1);
    let got = t.call(Method::POST, &uri, &t.w.artist_s, None).await;
    assert_eq!(got.0, StatusCode::ACCEPTED, "{}", got.1);
    t.w.h.clock.set(t0() + Duration::minutes(6));
    assert_eq!(t.run().await, [Ran::Nothing]);
    t.w.h.clock.set(t0() + Duration::minutes(66));
    assert_eq!(t.run().await, [Ran::Refused("not_in_time".into())]);
}
