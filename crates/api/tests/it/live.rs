//! Plan 7 S6: `GET /api/live` against a real server on a random port, read as a byte stream
//! (`reqwest`). Writes are real database writes through the fixture owner, so the 0028 hint
//! triggers fire exactly as they do for the application.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use api::live::{Hub, LiveTiming};
use api::{AppState, Config, build_app};
use auth::session::{SessionToken, session_ttl};
use chrono::{NaiveDate, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{
    MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb, UserStatus,
};
use domain::clock::{Clock, FixedClock};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

// ---------------------------------------------------------------------------------------------
// The world: a studio, a project A with a client member and a shared version with one item,
// a project B with nobody from the client, and the server.
// ---------------------------------------------------------------------------------------------

struct World {
    db: TestDb,
    s: StudioFixture,
    roles: BuiltinRoles,
    clock: Arc<FixedClock>,
    hub: Arc<Hub>,
    addr: SocketAddr,
    lead: UserId,
    artist: UserId,
    client: UserId,
    a: ProjectId,
    b: ProjectId,
    milestone: MilestoneId,
    version: Uuid,
    item: Uuid,
}

impl Drop for World {
    fn drop(&mut self) {
        // Ends the reader and every stream (and closes the listening connection).
        self.hub.stop();
    }
}

fn fast() -> LiveTiming {
    LiveTiming {
        ping: Duration::from_millis(300),
        reauth: Duration::from_secs(60),
        tick: Duration::from_millis(200),
        ..LiveTiming::default()
    }
}

async fn world(pool: PgPool) -> World {
    world_with(pool, fast(), |_| {}).await
}

async fn world_with(pool: PgPool, timing: LiveTiming, tweak: impl FnOnce(&mut Config)) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);

    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let client = s
        .client(company, "Asha", "asha@lumen.example")
        .await
        .unwrap();
    let a = s.project(company, "LUM", "Lumen film").await.unwrap();
    let b = s.project(company, "OTH", "Other film").await.unwrap();
    // UX D4: a new project keeps its milestones in date order, and a new milestone that moves
    // another one is a (true) hint about that one too. These tests count the hints of each
    // change, so their projects keep the order by hand.
    sqlx::query("update app.projects set milestone_order = 'manual' where id = any($1)")
        .bind(vec![a.as_uuid(), b.as_uuid()])
        .execute(&db.admin)
        .await
        .unwrap();
    s.member(a, client, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(a, artist).await.unwrap();
    let milestone = s
        .milestone(
            a,
            1,
            "Lighting",
            MilestoneKind::Review,
            d(2026, 12, 1),
            d(2026, 12, 12),
        )
        .await
        .unwrap();
    let slot = s.slot(milestone, 1, "Hero shot", artist).await.unwrap();
    let file = s
        .file(NewFile::ready(a, "review", "hero.mp4", artist))
        .await
        .unwrap();
    let version = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(milestone, 1, artist)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&db.admin)
        .await
        .unwrap();

    let mut config = Config::test_default();
    tweak(&mut config);
    let clock = Arc::new(FixedClock::new(
        Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap(),
    ));
    let hub = Hub::with_timing(db.app.clone(), timing);
    let state = AppState {
        db: db.app.clone(),
        live: hub.clone(),
        config: Arc::new(config),
        clock: clock.clone(),
        email: Arc::new(providers::CaptureEmail::new()),
        whatsapp: Arc::new(providers::FakeWhatsApp::new()),
        google: Arc::new(auth::google::UnconfiguredVerifier),
        storage: Arc::new(storage::MemoryStore::new()),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(api::ops::serve(
        listener,
        build_app(state),
        std::future::pending(),
    ));
    World {
        db,
        s,
        roles,
        clock,
        hub,
        addr,
        lead,
        artist,
        client,
        a,
        b,
        milestone,
        version,
        item,
    }
}

impl World {
    async fn session(&self, user: UserId) -> String {
        let token = SessionToken::generate().unwrap();
        let now = self.clock.now();
        db::sessions::create(
            &self.db.app,
            db::sessions::NewSession {
                studio_id: self.s.id,
                user_id: user,
                token_hash: &token.hash(),
                now,
                expires_at: now + session_ttl(),
                user_agent: None,
                preview_target: None,
            },
        )
        .await
        .unwrap();
        token.encode()
    }

    async fn request(
        &self,
        session: Option<&str>,
        query: &str,
        last_id: Option<&str>,
    ) -> reqwest::Response {
        let mut req = reqwest::Client::new().get(format!("http://{}/api/live{query}", self.addr));
        if let Some(s) = session {
            req = req.header("cookie", format!("xp_session={s}"));
        }
        if let Some(id) = last_id {
            req = req.header("last-event-id", id);
        }
        req.send().await.unwrap()
    }

    /// Open a stream as `user` and read through `hello`.
    ///
    /// The hub starts at the cluster-wide snapshot horizon, which a transaction running in
    /// another database (parallel tests share one server) holds back; the setup's own hints
    /// are then replayed once. They are real hints, not leaks, but a test about what the
    /// stream carries after this point must not see them, so read past them first.
    async fn open(&self, user: UserId) -> Sse {
        let session = self.session(user).await;
        let mut sse = self.open_session(&session, "").await;
        let start = sse.hello.as_deref().and_then(api::live::parse_cursor);
        if let (Some(start), Some(last)) = (start, self.last_txid().await)
            && start <= last
        {
            sse.until_cursor_past(last).await;
        }
        sse
    }

    async fn open_session(&self, session: &str, query: &str) -> Sse {
        let res = self.request(Some(session), query, None).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()["content-type"].to_str().unwrap(),
            "text/event-stream"
        );
        let mut sse = Sse::new(res);
        sse.hello().await;
        sse
    }

    /// The highest hint transaction written so far.
    async fn last_txid(&self) -> Option<u64> {
        let t: Option<String> = sqlx::query_scalar("select max(txid)::text from app.live_events")
            .fetch_one(&self.db.admin)
            .await
            .unwrap();
        t.map(|t| t.parse().unwrap())
    }

    /// Everything the stream receives until it has passed every hint written so far.
    async fn settle(&self, sse: &mut Sse) -> Vec<Ev> {
        let Some(last) = self.last_txid().await else {
            return Vec::new();
        };
        sse.until_cursor_past(last).await
    }

    async fn milestone_in(&self, project: ProjectId, position: i32) -> MilestoneId {
        self.s
            .milestone(
                project,
                position,
                &format!("M{position}"),
                MilestoneKind::Review,
                d(2026, 12, 1),
                d(2026, 12, 5),
            )
            .await
            .unwrap()
    }
}

// ---------------------------------------------------------------------------------------------
// A minimal event-stream reader.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Ev {
    id: Option<String>,
    event: Option<String>,
    data: String,
    comment: bool,
}

impl Ev {
    fn name(&self) -> &str {
        self.event.as_deref().unwrap_or("message")
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.data).unwrap()
    }

    fn cursor(&self) -> Option<u64> {
        api::live::parse_cursor(self.id.as_deref()?)
    }
}

struct Sse {
    res: reqwest::Response,
    buf: String,
    hello: Option<String>,
    ended: bool,
}

const WAIT: Duration = Duration::from_secs(10);

impl Sse {
    fn new(res: reqwest::Response) -> Self {
        Sse {
            res,
            buf: String::new(),
            hello: None,
            ended: false,
        }
    }

    /// The next event (comments included), `None` when the stream ended or nothing arrived
    /// within `wait`.
    async fn next_within(&mut self, wait: Duration) -> Option<Ev> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if let Some(pos) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..pos + 2).collect();
                let mut ev = Ev::default();
                let mut any = false;
                for line in block.lines() {
                    if let Some(rest) = line.strip_prefix(':') {
                        ev.comment = true;
                        ev.data = rest.trim().to_string();
                        any = true;
                    } else if let Some((k, v)) = line.split_once(':') {
                        let v = v.strip_prefix(' ').unwrap_or(v);
                        match k {
                            "id" => ev.id = Some(v.to_string()),
                            "event" => ev.event = Some(v.to_string()),
                            "data" => ev.data.push_str(v),
                            _ => {}
                        }
                        any |= k != "retry";
                    }
                }
                if any {
                    return Some(ev);
                }
                continue;
            }
            if self.ended {
                return None;
            }
            match tokio::time::timeout_at(deadline, self.res.chunk()).await {
                Err(_) => return None,
                Ok(Ok(Some(bytes))) => self
                    .buf
                    .push_str(&String::from_utf8_lossy(&bytes).replace("\r\n", "\n")),
                Ok(Ok(None) | Err(_)) => self.ended = true,
            }
        }
    }

    async fn next(&mut self) -> Option<Ev> {
        self.next_within(WAIT).await
    }

    /// Read through `hello`; returns its cursor.
    async fn hello(&mut self) -> String {
        loop {
            let ev = self.next().await.expect("hello");
            if ev.name() == "hello" {
                let c = ev.json()["cursor"].as_str().unwrap().to_string();
                self.hello = Some(c.clone());
                return c;
            }
        }
    }

    /// Events (pings excluded) until a `sync` whose cursor is above `txid` (included).
    async fn until_cursor_past(&mut self, txid: u64) -> Vec<Ev> {
        let mut seen = Vec::new();
        loop {
            let ev = self
                .next()
                .await
                .unwrap_or_else(|| panic!("stream ended or went quiet; so far {seen:?}"));
            if ev.comment || ev.name() == "ping" {
                continue;
            }
            let done =
                matches!(ev.name(), "sync" | "reset") && ev.cursor().is_some_and(|c| c > txid);
            let end = ev.name() == "signed_out";
            seen.push(ev);
            if done || end {
                return seen;
            }
        }
    }

    /// Whether the stream ends within `wait` (events before the end are returned).
    async fn ends_within(&mut self, wait: Duration) -> (bool, Vec<Ev>) {
        let deadline = tokio::time::Instant::now() + wait;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.next_within(left).await {
                Some(ev) => seen.push(ev),
                None => return (self.ended, seen),
            }
        }
    }
}

fn changes(evs: &[Ev]) -> Vec<Value> {
    evs.iter()
        .filter(|e| e.name() == "change")
        .map(Ev::json)
        .collect()
}

fn topics(evs: &[Ev]) -> Vec<String> {
    changes(evs)
        .iter()
        .map(|c| c["t"].as_str().unwrap().to_string())
        .collect()
}

fn names(evs: &[Ev]) -> Vec<String> {
    evs.iter().map(|e| e.name().to_string()).collect()
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_stream_never_gets_studio_hints(pool: PgPool) {
    let w = world(pool).await;
    let round =
        w.s.round(w.version, 1, w.client, false, None)
            .await
            .unwrap();
    let mut client = w.open(w.client).await;

    // An artist uploads an internal version; the studio logs a comment; a studio comment; a
    // task moves.
    w.s.version(NewVersion::internal(w.milestone, 2, w.artist))
        .await
        .unwrap();
    let logged =
        w.s.logged_comment(w.item, w.lead, "The client wants it warmer")
            .await
            .unwrap();
    w.s.comment(NewComment::studio(w.item, w.lead))
        .await
        .unwrap();
    w.s.task(
        w.milestone,
        1,
        "Relight",
        d(2026, 12, 2),
        d(2026, 12, 3),
        Some(w.artist),
    )
    .await
    .unwrap();
    let seen = w.settle(&mut client).await;
    assert!(
        changes(&seen).is_empty(),
        "client got studio hints: {seen:?}"
    );
    assert!(names(&seen).iter().all(|n| n == "sync"), "{seen:?}");

    // The logged comment is recorded (sent in a round): now the client hears about it.
    sqlx::query(
        "update app.comments set status = 'open', round_id = $2, number = 1, sent_at = now() \
         where id = $1",
    )
    .bind(logged)
    .bind(round)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let seen = w.settle(&mut client).await;
    let c = changes(&seen);
    assert_eq!(c.len(), 1, "{seen:?}");
    assert_eq!(c[0]["t"], "comments");
    assert_eq!(c[0]["p"], w.a.as_uuid().to_string());
    assert_eq!(c[0]["s"], w.version.to_string());
}

/// UX redesign S2 (owner answer 5): a project getting into trouble, a client delay and its
/// settling say nothing to the client. A hint names a topic and ids, never a state.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_stream_never_says_at_risk(pool: PgPool) {
    let w = world(pool).await;
    let mut client = w.open(w.client).await;
    let flag: Uuid = sqlx::query_scalar(
        "insert into app.client_delay_flags (studio_id, project_id, milestone_id, expected_on,          arrived_on, source, created_at)          values ($1, $2, $3, '2026-11-20', '2026-11-24', 'auto', now()) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.a.as_uuid())
    .bind(w.milestone.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.client_delay_flags set settled_at = now(), settled_by = $2 where id = $1",
    )
    .bind(flag)
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let seen = w.settle(&mut client).await;
    assert!(
        changes(&seen).is_empty(),
        "delays are the studio's: {seen:?}"
    );
    // At risk for the studio: the milestone ran past its planned end, and a change is asked for.
    sqlx::query(
        "update app.milestones set planned_start = '2026-11-20', planned_end = '2026-11-25'          where id = $1",
    )
    .bind(w.milestone.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let seen = w.settle(&mut client).await;
    for e in &seen {
        assert!(!e.data.to_lowercase().contains("risk"), "{e:?}");
    }
    for c in changes(&seen) {
        let mut keys: Vec<&String> = c.as_object().unwrap().keys().collect();
        keys.sort();
        assert!(
            keys.iter().all(|k| ["p", "s", "t"].contains(&k.as_str())),
            "a hint is a topic and ids: {c}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_stream_never_gets_drafts(pool: PgPool) {
    let w = world(pool).await;
    let mut studio = w.open(w.lead).await;

    let draft =
        w.s.comment(NewComment::draft(w.item, w.client))
            .await
            .unwrap();
    sqlx::query("update app.comments set body = 'Darker, please' where id = $1")
        .bind(draft)
        .execute(&w.db.admin)
        .await
        .unwrap();
    let seen = w.settle(&mut studio).await;
    assert!(
        changes(&seen).is_empty(),
        "studio got a client draft hint: {seen:?}"
    );

    // The client sends: a round and the comment in it.
    let round =
        w.s.round(w.version, 1, w.client, false, None)
            .await
            .unwrap();
    sqlx::query(
        "update app.comments set status = 'open', round_id = $2, number = 1, sent_at = now() \
         where id = $1",
    )
    .bind(draft)
    .bind(round)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let seen = w.settle(&mut studio).await;
    let t = topics(&seen);
    assert!(t.contains(&"comments".to_string()), "{seen:?}");
    assert!(t.contains(&"review".to_string()), "{seen:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_projects_are_filtered(pool: PgPool) {
    let w = world(pool).await;
    let mut client = w.open(w.client).await;
    let mut artist = w.open(w.artist).await;
    let mut lead = w.open(w.lead).await;

    let mb = w.milestone_in(w.b, 1).await;
    let ma = w.milestone_in(w.a, 2).await;
    for (who, sse) in [("client", &mut client), ("artist", &mut artist)] {
        let seen = w.settle(sse).await;
        let c = changes(&seen);
        assert_eq!(c.len(), 1, "{who}: {seen:?}");
        assert_eq!(c[0]["t"], "planning");
        assert_eq!(c[0]["s"], ma.as_uuid().to_string(), "{who}");
    }
    let seen = w.settle(&mut lead).await;
    let subjects: Vec<Value> = changes(&seen).iter().map(|c| c["s"].clone()).collect();
    assert!(
        subjects.contains(&Value::String(mb.as_uuid().to_string())),
        "{seen:?}"
    );
    assert!(
        subjects.contains(&Value::String(ma.as_uuid().to_string())),
        "{seen:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notices_go_to_their_person_only(pool: PgPool) {
    let w = world(pool).await;
    let company = w.s.client_company("Second").await.unwrap();
    let other =
        w.s.client(company, "Ben", "ben@second.example")
            .await
            .unwrap();
    w.s.member(
        w.a,
        other,
        Some(w.roles.client_reviewer),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let mut asha = w.open(w.client).await;
    let mut ben = w.open(other).await;

    sqlx::query(
        "insert into app.notifications (studio_id, user_id, event, category, project_id, title, created_at) \
         values ($1, $2, 'review_ready', 'reviews', $3, 'Lighting V1 is ready', now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.client.as_uuid())
    .bind(w.a.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        topics(&w.settle(&mut asha).await),
        vec!["notices".to_string()]
    );
    assert!(changes(&w.settle(&mut ben).await).is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resume_after_disconnect_misses_nothing(pool: PgPool) {
    let w = world(pool).await;
    let session = w.session(w.client).await;
    let mut first = w.open_session(&session, "").await;
    // One change seen, then the phone switches networks.
    w.milestone_in(w.a, 2).await;
    let seen = w.settle(&mut first).await;
    let last = seen
        .iter()
        .rev()
        .find(|e| e.name() == "sync")
        .and_then(|e| e.id.clone())
        .unwrap();
    drop(first);

    let mut made = Vec::new();
    for p in 3..8 {
        made.push(w.milestone_in(w.a, p).await.as_uuid().to_string());
    }
    // `?after=` (a manual reopen) and `Last-Event-ID` (EventSource's own reconnect).
    for how in ["query", "header"] {
        let res = match how {
            "query" => {
                w.request(Some(&session), &format!("?after={last}"), None)
                    .await
            }
            _ => w.request(Some(&session), "", Some(&last)).await,
        };
        assert_eq!(res.status(), 200);
        let mut again = Sse::new(res);
        assert_eq!(again.hello().await, last, "{how}: resumes at the cursor");
        let seen = w.settle(&mut again).await;
        let got: Vec<String> = changes(&seen)
            .iter()
            .filter(|c| c["t"] == "planning")
            .map(|c| c["s"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(got, made, "{how}: every change, in order, once: {seen:?}");
        assert!(!names(&seen).contains(&"reset".to_string()));
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stale_cursor_gets_reset(pool: PgPool) {
    let w = world(pool).await;
    let session = w.session(w.client).await;
    w.milestone_in(w.a, 2).await;
    // Maintenance pruned everything written so far.
    let pruned: i32 = sqlx::query_scalar("select app.live_prune(now() + interval '1 hour')")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert!(pruned > 0);
    for query in ["?after=h.1", "?after=nonsense", "?after=h.99999999999"] {
        let res = w.request(Some(&session), query, None).await;
        assert_eq!(res.status(), 200);
        let mut sse = Sse::new(res);
        sse.hello().await;
        let ev = loop {
            let ev = sse.next().await.expect("an event");
            if !ev.comment && ev.name() != "ping" {
                break ev;
            }
        };
        assert_eq!(ev.name(), "reset", "{query}");
        assert!(
            ev.cursor().is_some(),
            "{query}: a reset carries the cursor to go on from"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removed_member_stream_closes_within_a_minute(pool: PgPool) {
    // A long re-check interval: the access hint alone must act.
    let w = world(pool).await;

    // A removed client member: `access` at once, then project A's hints no longer arrive.
    let mut client = w.open(w.client).await;
    w.s.set_member_status(w.a, w.client, MemberStatus::Removed)
        .await
        .unwrap();
    let seen = w.settle(&mut client).await;
    assert!(names(&seen).contains(&"access".to_string()), "{seen:?}");
    w.milestone_in(w.a, 2).await;
    let seen = w.settle(&mut client).await;
    assert!(
        changes(&seen).is_empty(),
        "removed member still hears project A: {seen:?}"
    );

    // A deactivated person: `signed_out`, and the stream ends.
    let mut artist = w.open(w.artist).await;
    w.s.set_user_status(w.artist, UserStatus::Deactivated)
        .await
        .unwrap();
    let seen = w.settle(&mut artist).await;
    assert_eq!(seen.last().map(Ev::name), Some("signed_out"), "{seen:?}");
    let (ended, _) = artist.ends_within(Duration::from_secs(5)).await;
    assert!(ended, "the stream must close after signed_out");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn periodic_recheck_signs_out_an_expired_session(pool: PgPool) {
    // Without any hint, the periodic re-check (shortened here from 60 s) does the same.
    let timing = LiveTiming {
        reauth: Duration::from_millis(500),
        ..fast()
    };
    let w = world_with(pool, timing, |_| {}).await;
    let mut lead = w.open(w.lead).await;
    w.clock
        .set(w.clock.now() + session_ttl() + chrono::Duration::minutes(1));
    let (ended, seen) = lead.ends_within(Duration::from_secs(5)).await;
    assert!(ended, "{seen:?}");
    assert!(names(&seen).contains(&"signed_out".to_string()), "{seen:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stream_has_no_request_timeout(pool: PgPool) {
    let w = world_with(pool, fast(), |c| c.request_timeout_secs = 1).await;
    let mut sse = w.open(w.client).await;
    let (ended, seen) = sse.ends_within(Duration::from_millis(2_500)).await;
    assert!(!ended, "the stream was cut: {seen:?}");
    let pings = seen.iter().filter(|e| e.name() == "ping").count();
    assert!(pings >= 3, "pings keep it alive: {seen:?}");
    // And it still delivers after the timeout has passed.
    w.milestone_in(w.a, 2).await;
    assert_eq!(
        topics(&w.settle(&mut sse).await),
        vec!["planning".to_string()]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn eleventh_stream_closes_the_oldest(pool: PgPool) {
    let w = world(pool).await;
    let mut streams = Vec::new();
    for _ in 0..10 {
        streams.push(w.open(w.client).await);
    }
    assert_eq!(w.hub.open_streams(), 10);
    let _eleventh = w.open(w.client).await;
    let (ended, seen) = streams[0].ends_within(Duration::from_secs(5)).await;
    assert!(ended, "the oldest stream must close");
    // RACE-5: it says why, so the tab does not reconnect at once and evict another in a loop.
    assert!(
        names(&seen).contains(&"replaced".to_string()),
        "the evicted stream says it was replaced: {seen:?}"
    );
    let (ended, _) = streams[1].ends_within(Duration::from_millis(700)).await;
    assert!(!ended, "the others stay open");
    assert_eq!(w.hub.open_streams(), 10);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn process_limit_answers_live_busy(pool: PgPool) {
    let timing = LiveTiming {
        per_process: 2,
        ..fast()
    };
    let w = world_with(pool, timing, |_| {}).await;
    let _one = w.open(w.client).await;
    let _two = w.open(w.lead).await;
    let session = w.session(w.artist).await;
    let res = w.request(Some(&session), "", None).await;
    assert_eq!(res.status(), 503);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["error"], "live_busy");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn signed_out_without_session(pool: PgPool) {
    let w = world(pool).await;
    let res = w.request(None, "", None).await;
    assert_eq!(res.status(), 401);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["error"], "signed_out");
    let res = w.request(Some("not-a-session"), "", None).await;
    assert_eq!(res.status(), 401);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_out_ends_the_stream_at_once(pool: PgPool) {
    // S-9: the periodic re-check is a minute away; signing out must not wait for it.
    let w = world(pool).await;
    let session = w.session(w.lead).await;
    let mut sse = w.open_session(&session, "").await;
    let hash = SessionToken::decode(&session).unwrap().hash();
    db::sessions::delete(&w.db.app, &hash).await.unwrap();
    let (ended, seen) = sse.ends_within(Duration::from_secs(5)).await;
    assert!(ended, "{seen:?}");
    assert!(names(&seen).contains(&"signed_out".to_string()), "{seen:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preview_counts_against_the_admin_not_the_client(pool: PgPool) {
    // S-9: an Admin previewing as the client must not close the client's own streams.
    let timing = LiveTiming {
        per_user: 1,
        ..fast()
    };
    let w = world_with(pool, timing, |_| {}).await;
    let admin =
        w.s.staff("Ada", "ada@xperie.nz", w.roles.admin)
            .await
            .unwrap();
    let mut own = w.open(w.client).await;
    let token = SessionToken::generate().unwrap();
    let now = w.clock.now();
    db::sessions::create(
        &w.db.app,
        db::sessions::NewSession {
            studio_id: w.s.id,
            user_id: admin,
            token_hash: &token.hash(),
            now,
            expires_at: now + session_ttl(),
            user_agent: None,
            preview_target: Some(w.client),
        },
    )
    .await
    .unwrap();
    let _preview = w.open_session(&token.encode(), "").await;
    let (ended, seen) = own.ends_within(Duration::from_millis(800)).await;
    assert!(
        !ended,
        "the client's own stream was closed by a preview: {seen:?}"
    );
}
