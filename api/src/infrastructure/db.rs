use sqlx::pool::PoolConnection;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection as _, PgConnection, PgPool, Postgres};
use std::env;
use std::mem;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time;

pub mod models;

const PARK_IDLE: Duration = Duration::from_secs(1);
const LEASE_MAX: Duration = Duration::from_secs(60);
const PING_IDLE_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PoolConfig {
    max_connections: u32,
    min_connections: u32,
    acquire_timeout_secs: u64,
    idle_timeout_secs: u64,
}

impl PoolConfig {
    fn from_env() -> Self {
        let max_connections = parse_env_u32("DB_MAX_CONNECTIONS", 20);
        let min_connections = parse_env_u32("DB_MIN_CONNECTIONS", 5);
        let acquire_timeout_secs = parse_env_u64("DB_ACQUIRE_TIMEOUT_SECS", 3);
        let idle_timeout_secs = parse_env_u64("DB_IDLE_TIMEOUT_SECS", 600);
        Self::from_values(
            max_connections,
            min_connections,
            acquire_timeout_secs,
            idle_timeout_secs,
        )
    }

    fn from_values(
        max_connections: u32,
        min_connections: u32,
        acquire_timeout_secs: u64,
        idle_timeout_secs: u64,
    ) -> Self {
        let max_connections = max_connections.max(1);
        let min_connections = min_connections.min(max_connections);
        let acquire_timeout_secs = acquire_timeout_secs.max(1);
        Self {
            max_connections,
            min_connections,
            acquire_timeout_secs,
            idle_timeout_secs,
        }
    }
}

fn parse_env_u32(key: &str, default: u32) -> u32 {
    env::var(key)
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(default)
}

fn parse_env_u64(key: &str, default: u64) -> u64 {
    env::var(key)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(default)
}

struct ParkedEntry<T> {
    value: T,
    parked_at: Instant,
    leased_at: Instant,
}

fn should_park(clean: bool, leased_age: Duration, max_lease: Duration) -> bool {
    clean && leased_age < max_lease
}

fn partition_stale<T>(
    entries: Vec<ParkedEntry<T>>,
    now: Instant,
    max_idle: Duration,
) -> (Vec<ParkedEntry<T>>, Vec<ParkedEntry<T>>) {
    entries
        .into_iter()
        .partition(|entry| now.saturating_duration_since(entry.parked_at) >= max_idle)
}

/// Connection-parking PostgreSQL pool wrapper that eliminates `sqlx::Pool`'s unconditional
/// on-release `ping()` RTT and `tokio::spawn` for clean single-query/transaction leases while
/// preserving bounded waiting, periodic lease recycling, and idle eviction.
#[derive(Clone)]
pub struct DbPool {
    pool: PgPool,
    permits: Arc<Semaphore>,
    parked: Arc<Mutex<Vec<ParkedEntry<PoolConnection<Postgres>>>>>,
    acquire_timeout: Duration,
}

impl DbPool {
    /// Wraps an initialized [`PgPool`] with 1-RTT LIFO connection parking and a background
    /// idle-eviction sweeper.
    pub fn from_pool(pool: PgPool) -> Self {
        let max_connections = pool.options().get_max_connections().max(1) as usize;
        let acquire_timeout = pool.options().get_acquire_timeout();
        let parked: Arc<Mutex<Vec<ParkedEntry<PoolConnection<Postgres>>>>> =
            Arc::new(Mutex::new(Vec::with_capacity(max_connections)));

        if let Ok(handle) = Handle::try_current() {
            let weak_parked: Weak<Mutex<Vec<ParkedEntry<PoolConnection<Postgres>>>>> =
                Arc::downgrade(&parked);
            handle.spawn(async move {
                loop {
                    time::sleep(PARK_IDLE).await;
                    let Some(parked_arc) = weak_parked.upgrade() else {
                        return;
                    };
                    let stale = {
                        let mut guard = parked_arc.lock().unwrap_or_else(PoisonError::into_inner);
                        let drained = mem::take(&mut *guard);
                        let (stale, fresh) = partition_stale(drained, Instant::now(), PARK_IDLE);
                        *guard = fresh;
                        stale
                    };
                    drop(stale);
                }
            });
        }

        Self {
            pool,
            permits: Arc::new(Semaphore::new(max_connections)),
            parked,
            acquire_timeout,
        }
    }

    /// Acquires a pooled PostgreSQL connection lease, preferring a warm parked connection.
    ///
    /// Callers must invoke [`DbLease::mark_clean`] once database work completes cleanly so the
    /// connection can be re-parked instead of returned through `sqlx`'s release-ping path.
    pub async fn acquire(&self) -> Result<DbLease, sqlx::Error> {
        let permit = time::timeout(
            self.acquire_timeout,
            Arc::clone(&self.permits).acquire_owned(),
        )
        .await
        .map_err(|_| sqlx::Error::PoolTimedOut)?
        .map_err(|_| sqlx::Error::PoolClosed)?;

        let maybe_parked = {
            let mut guard = self.parked.lock().unwrap_or_else(PoisonError::into_inner);
            guard.pop()
        };

        let (connection, leased_at) = match maybe_parked {
            Some(entry) => (entry.value, entry.leased_at),
            None => (self.pool.acquire().await?, Instant::now()),
        };

        Ok(DbLease {
            connection: Some(connection),
            parked: Arc::clone(&self.parked),
            _permit: Some(permit),
            leased_at,
            clean: false,
        })
    }

    /// Returns the underlying `sqlx::PgPool` for migrations and streaming queries.
    pub fn raw(&self) -> &PgPool {
        &self.pool
    }

    /// Returns up to one parked connection back to the underlying `sqlx::PgPool` immediately
    /// so [`DbPool::raw`] callers (such as streaming cursors) never block on parked connections.
    pub fn release_one_parked(&self) {
        let popped = {
            let mut guard = self.parked.lock().unwrap_or_else(PoisonError::into_inner);
            guard.pop()
        };
        drop(popped);
    }

    /// Drains all parked connections and closes the underlying `sqlx::PgPool`.
    pub async fn close(&self) {
        let drained = {
            let mut guard = self.parked.lock().unwrap_or_else(PoisonError::into_inner);
            mem::take(&mut *guard)
        };
        drop(drained);
        self.pool.close().await;
    }
}

/// Guard holding a checked-out PostgreSQL connection from [`DbPool`].
pub struct DbLease {
    connection: Option<PoolConnection<Postgres>>,
    parked: Arc<Mutex<Vec<ParkedEntry<PoolConnection<Postgres>>>>>,
    _permit: Option<OwnedSemaphorePermit>,
    leased_at: Instant,
    clean: bool,
}

impl DbLease {
    /// Returns a mutable `sqlx::PgConnection` reference suitable for query and transaction execution.
    pub fn as_mut(&mut self) -> Result<&mut PgConnection, sqlx::Error> {
        self.connection
            .as_deref_mut()
            .ok_or(sqlx::Error::PoolClosed)
    }

    /// Marks the leased connection as clean so `Drop` parks it for fast LIFO reuse.
    pub const fn mark_clean(&mut self) {
        self.clean = true;
    }
}

impl Drop for DbLease {
    fn drop(&mut self) {
        let Some(connection) = self.connection.take() else {
            return;
        };
        if should_park(self.clean, self.leased_at.elapsed(), LEASE_MAX) {
            let mut guard = self.parked.lock().unwrap_or_else(PoisonError::into_inner);
            guard.push(ParkedEntry {
                value: connection,
                parked_at: Instant::now(),
                leased_at: self.leased_at,
            });
        }
        // `_permit` drops after `guard`, so waking waiters immediately observe the parked connection.
    }
}

/// Initializes a [`DbPool`] configured from environment variables.
pub async fn create_pool(database_url: &str) -> Result<DbPool, sqlx::Error> {
    let config = PoolConfig::from_env();

    let pool = PgPoolOptions::new()
        .max_connections(config.max_connections)
        .min_connections(config.min_connections)
        .acquire_timeout(Duration::from_secs(config.acquire_timeout_secs))
        .idle_timeout(Duration::from_secs(config.idle_timeout_secs))
        .test_before_acquire(false)
        .before_acquire(|conn, meta| {
            Box::pin(async move {
                if meta.idle_for > PING_IDLE_AFTER {
                    conn.ping().await?;
                }
                Ok(true)
            })
        })
        .connect(database_url)
        .await?;

    Ok(DbPool::from_pool(pool))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_config_clamps_invalid_bounds() {
        let cfg = PoolConfig::from_values(0, 10, 0, 600);
        assert_eq!(cfg.max_connections, 1);
        assert_eq!(cfg.min_connections, 1);
        assert_eq!(cfg.acquire_timeout_secs, 1);
        assert_eq!(cfg.idle_timeout_secs, 600);

        let valid = PoolConfig::from_values(20, 5, 3, 600);
        assert_eq!(valid.max_connections, 20);
        assert_eq!(valid.min_connections, 5);
        assert_eq!(valid.acquire_timeout_secs, 3);
    }

    #[test]
    fn should_park_requires_clean_and_fresh_lease() {
        let max_lease = Duration::from_secs(60);
        assert!(should_park(true, Duration::from_millis(5), max_lease));
        assert!(!should_park(false, Duration::from_millis(5), max_lease));
        assert!(!should_park(true, Duration::from_secs(60), max_lease));
        assert!(!should_park(true, Duration::from_secs(65), max_lease));
    }

    #[test]
    fn partition_stale_evicts_only_expired_entries() {
        let now = Instant::now();
        let max_idle = Duration::from_secs(1);
        let entries = vec![
            ParkedEntry {
                value: "stale_exact",
                parked_at: now - Duration::from_secs(1),
                leased_at: now - Duration::from_secs(2),
            },
            ParkedEntry {
                value: "stale_old",
                parked_at: now - Duration::from_secs(3),
                leased_at: now - Duration::from_secs(5),
            },
            ParkedEntry {
                value: "fresh",
                parked_at: now - Duration::from_millis(250),
                leased_at: now - Duration::from_secs(2),
            },
        ];

        let (stale, fresh) = partition_stale(entries, now, max_idle);
        let stale_vals: Vec<&str> = stale.into_iter().map(|e| e.value).collect();
        let fresh_vals: Vec<&str> = fresh.into_iter().map(|e| e.value).collect();

        assert_eq!(stale_vals, vec!["stale_exact", "stale_old"]);
        assert_eq!(fresh_vals, vec!["fresh"]);
    }

    #[test]
    fn lifo_parking_order_preserved() {
        let now = Instant::now();
        let mut stack = Vec::new();
        stack.push(ParkedEntry {
            value: 1,
            parked_at: now,
            leased_at: now,
        });
        stack.push(ParkedEntry {
            value: 2,
            parked_at: now,
            leased_at: now,
        });

        assert_eq!(stack.pop().map(|e| e.value), Some(2));
        assert_eq!(stack.pop().map(|e| e.value), Some(1));
        assert!(stack.pop().is_none());
    }
}
