//! The live hub: one reader per API process (D21, D23; concurrency rule 7).
//!
//! The reader `LISTEN`s on `xp_live` on a dedicated connection (with a 2 s fallback tick),
//! reads `app.live_read` from its cursor until the horizon stops moving, and broadcasts each
//! non-empty batch to every open stream. Streams filter the batches themselves (`filter`). The
//! hub also counts streams: 10 per person (the eleventh closes the oldest) and 2,000 per process
//! (`503 live_busy` beyond).
//!
//! **Long transactions stall the horizon (C-13).** `app.live_read` only returns hints below the
//! oldest transaction still running in the cluster (a hint of a transaction that commits later
//! must not be skipped). A transaction held open for minutes (a migration, a stuck session,
//! `idle_in_transaction_session_timeout` is 30 s for the runtime roles) therefore holds every
//! stream back until it ends: hints arrive late, none is lost. The monitoring line below shows
//! the streams; a stall shows as hints arriving in one burst.
//!
//! The reader starts on the first subscription, so a process (or a test) that never opens a
//! stream never holds a listening connection. [`Hub::stop`] ends the reader and every stream
//! (graceful shutdown waits for open connections, and a stream never ends by itself).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::ids::UserId;
use sqlx::PgPool;
use sqlx::postgres::{PgListener, PgPoolOptions};
use tokio::sync::{Notify, OnceCell, broadcast, watch};

use super::{Batch, ReadOutcome};

/// Timings and limits of the live channel. `Default` is the production setting (the plan's
/// "Timeouts, limits and budgets"); tests shorten them.
#[derive(Debug, Clone)]
pub struct LiveTiming {
    /// A `: ping` comment this often (the browser's watchdog waits 45 s).
    pub ping: Duration,
    /// Rebuild each stream's subscription this often.
    pub reauth: Duration,
    /// The reader's fallback tick when no notification arrives.
    pub tick: Duration,
    pub per_user: usize,
    pub per_process: usize,
    /// At most this many hints in a catch-up from `after`; more is a `reset`.
    pub catch_up: i64,
}

impl Default for LiveTiming {
    fn default() -> Self {
        LiveTiming {
            ping: Duration::from_secs(25),
            reauth: Duration::from_secs(60),
            tick: Duration::from_secs(2),
            per_user: 10,
            per_process: 2_000,
            catch_up: 5_000,
        }
    }
}

/// What the reader broadcasts.
#[derive(Debug, Clone)]
pub enum HubEvent {
    Batch(Arc<Batch>),
    /// The reader's own cursor was pruned (it was stalled for a day): every stream resets.
    Reset,
}

/// Hints read per `live_read` call by the reader.
const READ_LIMIT: i64 = 1_000;
/// The broadcast buffer; a stream lagging further behind gets `reset`.
const CHANNEL_CAPACITY: usize = 256;
/// The monitoring line (Plan 8 contract): open streams, once a minute.
const REPORT_EVERY: Duration = Duration::from_secs(60);

struct Streams {
    next: u64,
    total: usize,
    by_user: HashMap<UserId, VecDeque<(u64, Arc<Notify>)>>,
}

pub struct Hub {
    db: PgPool,
    timing: LiveTiming,
    horizon: AtomicU64,
    tx: broadcast::Sender<HubEvent>,
    init: OnceCell<()>,
    stop: watch::Sender<bool>,
    streams: Mutex<Streams>,
}

/// Too many open streams in this process.
#[derive(Debug)]
pub struct Busy;

/// One registered stream; unregisters on drop. `closed` fires when an eleventh stream of the
/// same person replaced this one.
pub struct StreamGuard {
    hub: Arc<Hub>,
    user: UserId,
    id: u64,
    pub closed: Arc<Notify>,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        let mut s = self.hub.streams.lock().unwrap_or_else(|e| e.into_inner());
        let mut removed = false;
        if let Some(list) = s.by_user.get_mut(&self.user) {
            let before = list.len();
            list.retain(|(id, _)| *id != self.id);
            removed = list.len() < before;
            if list.is_empty() {
                s.by_user.remove(&self.user);
            }
        }
        if removed {
            s.total -= 1;
        }
    }
}

impl Hub {
    /// A hub reading through `db` (the `xp_app` pool) with the production timings.
    pub fn new(db: PgPool) -> Arc<Hub> {
        Self::with_timing(db, LiveTiming::default())
    }

    pub fn with_timing(db: PgPool, timing: LiveTiming) -> Arc<Hub> {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        let (stop, _) = watch::channel(false);
        Arc::new(Hub {
            db,
            timing,
            horizon: AtomicU64::new(0),
            tx,
            init: OnceCell::new(),
            stop,
            streams: Mutex::new(Streams {
                next: 0,
                total: 0,
                by_user: HashMap::new(),
            }),
        })
    }

    pub fn timing(&self) -> &LiveTiming {
        &self.timing
    }

    pub fn db(&self) -> &PgPool {
        &self.db
    }

    /// The cursor up to which every hint has been broadcast.
    pub fn horizon(&self) -> u64 {
        self.horizon.load(Ordering::Acquire)
    }

    /// A receiver of every later batch, and the horizon at the time of subscribing: every
    /// hint at or above it arrives on the receiver (the reader sends a batch before moving the
    /// horizon past it). Starts the reader on first use.
    pub async fn subscribe(
        self: &Arc<Self>,
    ) -> Result<(broadcast::Receiver<HubEvent>, u64), sqlx::Error> {
        self.init
            .get_or_try_init(|| async {
                let h = super::current_horizon(&self.db).await?;
                self.horizon.store(h, Ordering::Release);
                let hub = self.clone();
                tokio::spawn(async move { hub.run().await });
                Ok::<(), sqlx::Error>(())
            })
            .await?;
        Ok(self.subscribe_now())
    }

    /// A receiver and the horizon, without starting the reader.
    fn subscribe_now(&self) -> (broadcast::Receiver<HubEvent>, u64) {
        let rx = self.tx.subscribe();
        (rx, self.horizon())
    }

    /// Move the horizon past a batch the reader read, then broadcast it (C-6: in this order,
    /// a stream subscribing in between is handed the new horizon and skips the batch it then
    /// receives; the other order handed it the old horizon and the batch was already gone).
    fn publish(&self, b: Batch) {
        self.horizon.store(b.to, Ordering::Release);
        if !b.hints.is_empty() {
            // No receivers is fine.
            let _ = self.tx.send(HubEvent::Batch(Arc::new(b)));
        }
    }

    /// Register a stream of `user`: the eleventh of one person closes their oldest; beyond
    /// the process limit, `Busy`.
    pub fn register(self: &Arc<Self>, user: UserId) -> Result<StreamGuard, Busy> {
        let mut s = self.streams.lock().unwrap_or_else(|e| e.into_inner());
        let per_user = self.timing.per_user.max(1);
        let own = s.by_user.get(&user).map_or(0, VecDeque::len);
        if own < per_user && s.total >= self.timing.per_process {
            return Err(Busy);
        }
        s.next += 1;
        let id = s.next;
        let closed = Arc::new(Notify::new());
        let list = s.by_user.entry(user).or_default();
        let mut evicted = 0;
        while list.len() >= per_user {
            if let Some((_, oldest)) = list.pop_front() {
                oldest.notify_one();
                evicted += 1;
            }
        }
        list.push_back((id, closed.clone()));
        s.total = s.total + 1 - evicted;
        Ok(StreamGuard {
            hub: self.clone(),
            user,
            id,
            closed,
        })
    }

    pub fn open_streams(&self) -> usize {
        self.streams.lock().unwrap_or_else(|e| e.into_inner()).total
    }

    /// Resolves once [`Hub::stop`] was called.
    pub fn stopped(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    /// Stop the reader and end every stream.
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }

    async fn listener(&self) -> Option<(PgPool, PgListener)> {
        // A dedicated one-connection pool with the API's own credentials: the listening
        // connection never takes one of the request pool's connections.
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect_lazy_with((*self.db.connect_options()).clone());
        let mut l = match PgListener::connect_with(&pool).await {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!(error = %e, "live: could not listen; polling every tick");
                pool.close().await;
                return None;
            }
        };
        if let Err(e) = l.listen("xp_live").await {
            tracing::warn!(error = %e, "live: LISTEN failed; polling every tick");
            drop(l);
            pool.close().await;
            return None;
        }
        Some((pool, l))
    }

    async fn run(self: Arc<Self>) {
        let mut stop = self.stopped();
        let mut listener = self.listener().await;
        let mut last_report = tokio::time::Instant::now();
        loop {
            if *stop.borrow() {
                break;
            }
            let woke = async {
                match listener.as_mut() {
                    Some((_, l)) => l.recv().await.map(|_| ()),
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = stop.changed() => break,
                r = woke => {
                    if let Err(e) = r {
                        tracing::warn!(error = %e, "live: listener lost; polling until it is back");
                        if let Some((pool, l)) = listener.take() {
                            drop(l);
                            pool.close().await;
                        }
                    }
                }
                () = tokio::time::sleep(self.timing.tick) => {
                    if listener.is_none() {
                        listener = self.listener().await;
                    }
                }
            }
            self.drain().await;
            if last_report.elapsed() >= REPORT_EVERY {
                last_report = tokio::time::Instant::now();
                tracing::info!(open_streams = self.open_streams(), "live: hub");
            }
        }
        if let Some((pool, l)) = listener {
            drop(l);
            pool.close().await;
        }
    }

    /// Read from the horizon until it stops moving; broadcast each non-empty batch, then move
    /// the horizon past it.
    async fn drain(&self) {
        loop {
            let from = self.horizon();
            match super::read(&self.db, from, READ_LIMIT).await {
                Ok(ReadOutcome::Batch(b)) => {
                    if b.to <= from {
                        return;
                    }
                    self.publish(b);
                }
                Ok(ReadOutcome::TooOld { horizon }) => {
                    tracing::warn!("live: the hub's cursor was pruned; every stream resets");
                    self.horizon.store(horizon, Ordering::Release);
                    let _ = self.tx.send(HubEvent::Reset);
                    return;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "live: reading hints failed; retrying on the next tick");
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{Hint, Topic};

    fn hint(txid: u64) -> Hint {
        Hint {
            txid,
            project: None,
            audience: crate::live::Audience::Both,
            user: None,
            topic: Topic::Project,
            subject: None,
        }
    }

    /// C-6: a stream subscribing while the reader publishes gets every batch past the horizon
    /// it was handed (it never starts at a horizon the reader already broadcast past).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn subscribers_never_miss_a_batch() {
        let db = PgPool::connect_lazy("postgres://unused@localhost/unused").unwrap();
        let hub = Hub::new(db);
        let publisher = {
            let hub = hub.clone();
            std::thread::spawn(move || {
                for n in 0..20_000u64 {
                    hub.publish(Batch {
                        from: n,
                        to: n + 1,
                        hints: vec![hint(n)],
                    });
                }
            })
        };
        let mut gaps = 0;
        for _ in 0..2_000 {
            let (mut rx, horizon) = hub.subscribe_now();
            // The first batch this subscriber sees must start at or before its horizon.
            let first = loop {
                match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
                    Ok(Ok(HubEvent::Batch(b))) if b.to > horizon => break Some(b),
                    Ok(Ok(_)) => continue,
                    _ => break None,
                }
            };
            if let Some(b) = first
                && b.from > horizon
            {
                gaps += 1;
            }
            if publisher.is_finished() {
                break;
            }
        }
        publisher.join().unwrap();
        assert_eq!(gaps, 0, "subscribers started past a batch they never got");
    }
}
