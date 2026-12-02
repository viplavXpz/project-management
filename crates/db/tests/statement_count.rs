//! Plan 6 verification and UX redesign S2: the client home, the studio home and the project page
//! make a fixed number of statements, however many projects and milestones there are. Its own test binary: the statement counter is a `tracing`
//! subscriber, and other tests' callsites would otherwise race with it.

use chrono::{DateTime, TimeZone, Utc};
use db::testing::TestDb;
use db::tx::with_user_read_only;
use sqlx::PgPool;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

/// Counts the statements sqlx logs (target `sqlx::query`) while it is the default subscriber.
#[derive(Clone, Default)]
struct StatementCount(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for StatementCount {
    fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if e.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn homes_run_a_fixed_number_of_statements(pool: PgPool) {
    use tracing_subscriber::layer::SubscriberExt;
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let big = db::testing_client_home::big(&s, &db.app, now())
        .await
        .unwrap();
    let maya = {
        let clock = domain::clock::FixedClock::new(now());
        let mut c = db.admin.acquire().await.unwrap();
        db::principal_loader::load_principal(&mut c, big.maya, &clock)
            .await
            .unwrap()
            .unwrap()
    };
    let counter = StatementCount::default();
    let _guard =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(counter.clone()));
    let mut counts = Vec::new();
    for limit in [1_usize, 21] {
        let before = counter.0.load(std::sync::atomic::Ordering::SeqCst);
        let home = with_user_read_only(&db.app, big.maya, async |c| {
            db::client_progress::home_projects(c, limit, &maya).await
        })
        .await
        .unwrap();
        assert_eq!(home.detailed.len(), limit);
        counts.push(counter.0.load(std::sync::atomic::Ordering::SeqCst) - before);
    }
    assert!(counts[0] > 0, "the counter saw no statements");
    assert_eq!(
        counts[0], counts[1],
        "one detailed project and 21 must cost the same statements (counted {counts:?})"
    );
    assert!(counts[1] <= 20, "{counts:?} statements for the home");

    // UX redesign S2: the studio home (21 projects) costs what one project's lists cost, and a
    // project page with 40 milestones what one with 8 does. In this test, not its own: two
    // counters at once race for the callsites.
    let lena = {
        let clock = domain::clock::FixedClock::new(now());
        let mut c = db.admin.acquire().await.unwrap();
        let id: uuid::Uuid = sqlx::query_scalar(
            "select m.user_id from app.studio_memberships m \
             join app.roles r on r.id = m.role_id where r.builtin_key = 'lead' limit 1",
        )
        .fetch_one(&mut *c)
        .await
        .unwrap();
        db::principal_loader::load_principal(&mut c, domain::ids::UserId(id), &clock)
            .await
            .unwrap()
            .unwrap()
    };
    let count = || counter.0.load(std::sync::atomic::Ordering::SeqCst);
    let mut counts = Vec::new();
    for only in [Some(big.projects[0]), Some(big.long_run), None] {
        let before = count();
        let home = with_user_read_only(&db.app, lena.user_id, async |c| {
            let home = db::studio_home::load(c, &lena, only, now()).await?;
            if let Some(p) = only {
                db::studio_home::milestone_extras(c, p).await?;
            }
            Ok::<_, sqlx::Error>(home)
        })
        .await
        .unwrap();
        assert_eq!(home.running.len(), if only.is_some() { 1 } else { 21 });
        assert!(!home.waiting.is_empty());
        counts.push(count() - before);
    }
    println!("studio: one project, 40 milestones, the home: {counts:?}");
    // The first project has a date change waiting, which reads the studio's calendar once more.
    assert!(counts[1] <= counts[0], "8 and 40 milestones: {counts:?}");
    assert_eq!(
        counts[2] + 3,
        counts[0],
        "21 projects cost what one does (a page has three more): {counts:?}"
    );
    assert!(counts[2] <= 40, "{counts:?} statements for the studio home");
}
