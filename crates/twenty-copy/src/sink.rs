//! Where writes go. A real run commits one transaction per batch; a dry run does everything in
//! one transaction (so later steps see earlier ones) and rolls it back at the end.

use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::Result;

pub const BATCH: usize = 500;

pub struct Sink {
    pool: PgPool,
    dry: Option<Transaction<'static, Postgres>>,
}

impl Sink {
    pub async fn new(pool: PgPool, dry_run: bool) -> Result<Self> {
        let dry = if dry_run {
            Some(pool.begin().await?)
        } else {
            None
        };
        Ok(Sink { pool, dry })
    }

    /// Run `f` as one unit: its own transaction, or the dry run's shared one.
    pub async fn run<T>(
        &mut self,
        f: impl AsyncFnOnce(&mut PgConnection) -> Result<T>,
    ) -> Result<T> {
        if let Some(tx) = self.dry.as_mut() {
            return f(&mut **tx).await;
        }
        let mut tx = self.pool.begin().await?;
        match f(&mut tx).await {
            Ok(v) => {
                tx.commit().await?;
                Ok(v)
            }
            Err(e) => {
                let _ = tx.rollback().await;
                Err(e)
            }
        }
    }

    pub async fn finish(self) -> Result<()> {
        if let Some(tx) = self.dry {
            tx.rollback().await?;
        }
        Ok(())
    }
}
