//! SQLite store (WAL). Record CRUD for farm, paddocks, herds and animals,
//! key/value settings and the activity log. Feature crates run their own SQL
//! against [`Store::pool`] for the tables they own.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow, SqliteSynchronous};
use sqlx::{Row, SqlitePool};

use crate::domain::*;
use crate::time::{from_db, opt_from_db, to_db};

pub const DB_FILE: &str = "openpasture.db";

/// Every migration in `crates/op-core/migrations`, embedded at build time.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Environment variable for the number of SQLite connections (default [`DEFAULT_POOL`]).
pub const POOL_ENV: &str = "OPENPASTURE_DB_POOL";
pub const DEFAULT_POOL: u32 = 16;
/// Bytes the WAL file is truncated to after a checkpoint (64 MB).
pub const JOURNAL_SIZE_LIMIT: i64 = 64 * 1024 * 1024;
/// WAL pages (4 KB) past which a commit checkpoints by itself (SQLite's
/// default is 1,000). The server checkpoints in the background
/// ([`spawn_checkpointer`]), so a collar report never waits for one; this
/// is the backstop when nothing runs it (tests, tools).
pub const WAL_AUTOCHECKPOINT_PAGES: i64 = 16_384;
/// How often [`spawn_checkpointer`] checkpoints. The WAL starts over from
/// its beginning only when a writer finds every frame in it copied, so a
/// checkpoint has to end before the next commit lands: every second each
/// one has little to copy and usually does. (Every 5 s, 250 collars at the
/// fast cadence grew the WAL to 40–50 MB.)
pub const CHECKPOINT_EVERY: Duration = Duration::from_secs(1);

/// Checkpoint the WAL every `every` (`PRAGMA wal_checkpoint(PASSIVE)`, which
/// never waits for readers or writers), until the server shuts down. A
/// checkpoint copies pages into the database file and syncs it; done inside
/// a commit it made that commit (often a collar's report) wait for the disk.
pub fn spawn_checkpointer(ctx: &crate::Ctx, every: Duration) {
    ctx.supervise("store.checkpoint", Some(every), move |ctx| async move {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = ctx.on_shutdown() => break,
                _ = tick.tick() => {
                    ctx.beat("store.checkpoint");
                    let started = std::time::Instant::now();
                    match sqlx::query_as::<_, (i64, i64, i64)>("PRAGMA wal_checkpoint(PASSIVE)").fetch_one(ctx.db()).await {
                        Ok((busy, log, done)) => {
                            let ms = started.elapsed().as_millis();
                            if ms > 1000 {
                                tracing::warn!(ms, log, done, busy, "wal checkpoint was slow");
                            } else {
                                tracing::debug!(ms, log, done, busy, "wal checkpoint");
                            }
                        }
                        Err(e) => tracing::warn!("wal checkpoint: {e:#}"),
                    }
                }
            }
        }
    });
}

/// Connections in the pool: `OPENPASTURE_DB_POOL` when it is a whole number
/// from 1 to 256, else [`DEFAULT_POOL`]. WAL lets readers run beside the one
/// writer, so 250 collars reporting and a page of analytics don't queue.
pub fn pool_size(env: Option<&str>) -> u32 {
    env.and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| (1..=256).contains(n)).unwrap_or(DEFAULT_POOL)
}

/// Folder beside the database for the snapshots taken before migrations.
pub const SNAPSHOT_DIR: &str = "backups";
/// Snapshots kept; older ones are deleted after a new one is taken.
pub const SNAPSHOTS_KEPT: usize = 3;
const SNAPSHOT_PREFIX: &str = "pre-migrate-";

/// Migration versions applied to a database, pending from this build, and
/// applied but unknown to this build (a newer release opened it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MigrationStatus {
    pub applied: Vec<i64>,
    pub pending: Vec<i64>,
    pub unknown: Vec<i64>,
}

pub async fn migration_status(pool: &SqlitePool) -> anyhow::Result<MigrationStatus> {
    let has_table: Option<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'").fetch_optional(pool).await?;
    let applied: Vec<i64> =
        if has_table.is_some() { sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version").fetch_all(pool).await? } else { Vec::new() };
    let known: Vec<i64> = MIGRATOR.iter().filter(|m| !m.migration_type.is_down_migration()).map(|m| m.version).collect();
    Ok(MigrationStatus {
        pending: known.iter().copied().filter(|v| !applied.contains(v)).collect(),
        unknown: applied.iter().copied().filter(|v| !known.contains(v)).collect(),
        applied,
    })
}

/// `<folder of the database>/backups`.
pub fn snapshot_dir(db_path: &Path) -> std::path::PathBuf {
    db_path.parent().unwrap_or(Path::new(".")).join(SNAPSHOT_DIR)
}

/// A consistent copy of the database named for the time and the newest
/// migration it holds, readable only by the owner; then all but the newest
/// [`SNAPSHOTS_KEPT`] snapshots are deleted.
///
/// The copy is of the database file itself, taken with the WAL emptied and
/// writers held off: on APFS, btrfs and XFS that is a copy-on-write clone,
/// elsewhere a plain file copy, either way far quicker than `VACUUM INTO`
/// (which rebuilds every table and index: 34 s of a 76 s upgrade at 250
/// collars x 30 days). If the WAL can't be emptied it falls back to `VACUUM
/// INTO`. A copy that fails (a full disk) leaves nothing behind.
pub async fn snapshot(pool: &SqlitePool, dir: &Path, version: i64) -> anyhow::Result<std::path::PathBuf> {
    crate::perms::private_dir(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ");
    let file = dir.join(format!("{SNAPSHOT_PREFIX}{stamp}-v{version:04}.db"));
    let tmp = dir.join(format!(".{SNAPSHOT_PREFIX}{stamp}.tmp"));
    let taken = copy_db(pool, &tmp).await;
    let taken = match taken {
        Ok(true) => Ok(()),
        Ok(false) => vacuum_into(pool, &tmp).await,
        Err(e) => Err(e),
    };
    if let Err(e) = taken {
        let _ = std::fs::remove_file(&tmp);
        let need = db_file(pool).await.ok().flatten().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len());
        return Err(match (need, free_bytes(dir)) {
            (Some(need), Some(free)) if free < need => {
                e.context(format!("not enough disk space for the snapshot: it needs about {} MB, {} MB are free", need >> 20, free >> 20))
            }
            _ => e,
        })
        .with_context(|| format!("writing {}", file.display()));
    }
    crate::perms::private_file(&tmp);
    std::fs::rename(&tmp, &file).with_context(|| format!("writing {}", file.display()))?;
    let mut old: Vec<std::path::PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(SNAPSHOT_PREFIX) && n.ends_with(".db")))
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(SNAPSHOTS_KEPT);
    for p in &old[..extra] {
        if let Err(e) = std::fs::remove_file(p) {
            tracing::warn!(file = %p.display(), "removing an old snapshot: {e}");
        }
    }
    Ok(file)
}

/// The main database file of `pool`, if it is a file.
async fn db_file(pool: &SqlitePool) -> anyhow::Result<Option<std::path::PathBuf>> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as("PRAGMA database_list").fetch_all(pool).await?;
    Ok(rows.into_iter().find(|r| r.1 == "main").map(|r| std::path::PathBuf::from(r.2)).filter(|p| !p.as_os_str().is_empty()))
}

/// Copy the database file to `to` with the WAL empty and a write lock held,
/// so the file alone is the whole database. False when the WAL couldn't be
/// emptied (a reader held it) and nothing was copied.
async fn copy_db(pool: &SqlitePool, to: &Path) -> anyhow::Result<bool> {
    let Some(src) = db_file(pool).await? else { return Ok(false) };
    let wal = std::path::PathBuf::from(format!("{}-wal", src.display()));
    let mut conn = pool.acquire().await?;
    let (busy, _, _): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)").fetch_one(&mut *conn).await?;
    if busy != 0 {
        return Ok(false);
    }
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await?;
    // Nobody committed between the checkpoint and the lock: the WAL is empty.
    let empty = std::fs::metadata(&wal).map(|m| m.len() == 0).unwrap_or(true);
    let copied = if empty {
        let (from, to) = (src.clone(), to.to_path_buf());
        tokio::task::spawn_blocking(move || std::fs::copy(&from, &to)).await?.map(|_| true).with_context(|| format!("copying {}", src.display()))
    } else {
        Ok(false)
    };
    sqlx::query("ROLLBACK").execute(&mut *conn).await?;
    copied
}

async fn vacuum_into(pool: &SqlitePool, to: &Path) -> anyhow::Result<()> {
    // VACUUM INTO accepts an empty file, so it can be created private.
    crate::perms::create_private(to)?;
    sqlx::query("VACUUM INTO ?").bind(to.to_string_lossy().into_owned()).execute(pool).await?;
    Ok(())
}

/// Free space on the disk holding `path`, where the OS says.
#[cfg(unix)]
pub fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `st` a writable statvfs.
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
    #[allow(clippy::unnecessary_cast)] // the field types differ by platform
    (rc == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(not(unix))]
pub fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

/// Where opening the database is: `/healthz` shows it while the server
/// waits on a long upgrade.
#[derive(Debug, Clone, Serialize)]
pub struct OpenProgress {
    /// `opening`, `snapshot` (copying the database before upgrading it),
    /// `migrating`, or `ready`.
    pub phase: &'static str,
    /// Migrations still to run, when upgrading.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<i64>,
    /// When this phase began.
    pub since: chrono::DateTime<chrono::Utc>,
    pub db_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
}

impl Default for OpenProgress {
    fn default() -> Self {
        Self { phase: "opening", pending: Vec::new(), since: crate::time::now(), db_bytes: 0, free_bytes: None }
    }
}

/// Shared with whoever reports it.
pub type Progress = std::sync::Arc<std::sync::Mutex<OpenProgress>>;

fn set_phase(progress: Option<&Progress>, phase: &'static str, f: impl FnOnce(&mut OpenProgress)) {
    if let Some(p) = progress {
        let mut p = p.lock().unwrap_or_else(|e| e.into_inner());
        p.phase = phase;
        p.since = crate::time::now();
        f(&mut p);
    }
}

/// sqlx's checksum (SHA-384 of the file) of 0890 as it was on the
/// prod/readiness branch before release, when it deduped by time alone.
/// A database a branch build opened has it applied; [`fix_prerelease_0890`]
/// brings it to the released 0890.
const PRERELEASE_0890: &str = "e7c7a75c791f87cf9468690756772dd6542951290f02b2d0b3041fb3c5b8ee5ae15eb1e61e342d8c783a2449c0ccb023";

async fn fix_prerelease_0890(pool: &SqlitePool) -> anyhow::Result<()> {
    let applied: Option<Vec<u8>> = sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = 890").fetch_optional(pool).await.unwrap_or(None);
    let hex: String = applied.unwrap_or_default().iter().map(|b| format!("{b:02x}")).collect();
    if hex != PRERELEASE_0890 {
        return Ok(());
    }
    let Some(now) = MIGRATOR.iter().find(|m| m.version == 890 && !m.migration_type.is_down_migration()) else { return Ok(()) };
    tracing::info!("bringing a pre-release report-idempotency migration (0890) up to date");
    let mut tx = begin_immediate(pool).await?;
    for stmt in [
        "ALTER TABLE health ADD COLUMN conflicts INTEGER",
        "CREATE TABLE collar_records (collar_id TEXT NOT NULL, seq INTEGER NOT NULL, type TEXT NOT NULL, t INTEGER NOT NULL, PRIMARY KEY (collar_id, seq)) WITHOUT ROWID",
        // Its seq columns stay (unused); their indexes and the time-only keys go.
        "DROP INDEX IF EXISTS fixes_collar_seq",
        "DROP INDEX IF EXISTS cues_collar_seq",
        "DROP INDEX IF EXISTS fixes_collar_t",
        "CREATE INDEX fixes_collar_t ON fixes(collar_id, t)",
        "DROP INDEX IF EXISTS cues_collar_t_kind",
        "CREATE UNIQUE INDEX cues_collar_t_same ON cues(collar_id, t, IFNULL(kind, ''), level, margin_m, IFNULL(lon, 0), IFNULL(lat, 0))",
    ] {
        sqlx::query(stmt).execute(&mut *tx).await.with_context(|| format!("updating 0890: {stmt}"))?;
    }
    sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = 890").bind(now.checksum.as_ref()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    /// Open (creating if needed) `openpasture.db` in `data_dir` and run migrations.
    pub async fn open(data_dir: &Path) -> anyhow::Result<Self> {
        Self::open_file(&data_dir.join(DB_FILE)).await
    }

    pub async fn open_file(path: &Path) -> anyhow::Result<Self> {
        Self::open_with(path, None).await
    }

    /// [`Store::open_file`], saying where it is in `progress`.
    pub async fn open_with(path: &Path, progress: Option<&Progress>) -> anyhow::Result<Self> {
        let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(10))
            // A WAL that grew while a long read held it back is cut to this once a checkpoint catches up.
            .pragma("journal_size_limit", JOURNAL_SIZE_LIMIT.to_string())
            // Checkpoints run from `spawn_checkpointer`; a commit only does one past 64 MB of WAL.
            .pragma("wal_autocheckpoint", WAL_AUTOCHECKPOINT_PAGES.to_string());
        let pool = SqlitePoolOptions::new()
            .max_connections(pool_size(std::env::var(POOL_ENV).ok().as_deref()))
            .connect_with(opts)
            .await
            .with_context(|| format!("opening {}", path.display()))?;
        // The database and its WAL and shared-memory files hold the app
        // token and every farm record: owner-only, whatever the umask.
        for suffix in ["", "-wal", "-shm"] {
            crate::perms::private_file(Path::new(&format!("{}{suffix}", path.display())));
        }
        let status = migration_status(&pool).await?;
        let snapshots = snapshot_dir(path);
        if !status.unknown.is_empty() {
            anyhow::bail!(
                "{} was last opened by a newer openpasture: migrations {:?} are unknown to version {}. Install that version again, \
                 or restore the snapshot taken before the upgrade from {}.",
                path.display(),
                status.unknown,
                env!("CARGO_PKG_VERSION"),
                snapshots.display()
            );
        }
        let upgrading = !status.applied.is_empty() && !status.pending.is_empty();
        let db_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if let Some(&from) = status.applied.iter().max()
            && !status.pending.is_empty()
        {
            let free = free_bytes(path.parent().unwrap_or(Path::new(".")));
            set_phase(progress, "snapshot", |p| {
                p.pending = status.pending.clone();
                p.db_bytes = db_bytes;
                p.free_bytes = free;
            });
            tracing::info!(pending = ?status.pending, db_mb = db_bytes >> 20, free_mb = free.map(|f| f >> 20), "snapshotting the database before upgrading it");
            let started = std::time::Instant::now();
            let file = snapshot(&pool, &snapshots, from).await.context("snapshotting the database before upgrading it")?;
            tracing::info!(snapshot = %file.display(), ms = started.elapsed().as_millis() as u64, "database snapshot taken before migrating");
        }
        if status.applied.contains(&890) {
            fix_prerelease_0890(&pool).await?;
        }
        if !status.pending.is_empty() {
            set_phase(progress, "migrating", |p| {
                p.pending = status.pending.clone();
                p.db_bytes = db_bytes;
            });
        }
        let started = std::time::Instant::now();
        MIGRATOR.run(&pool).await.context("running migrations")?;
        if upgrading {
            tracing::info!(ms = started.elapsed().as_millis() as u64, migrations = ?status.pending, "database upgraded");
        }
        // Start with an empty WAL rather than one holding every migration's pages.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&pool).await.context("checkpointing after migrations")?;
        set_phase(progress, "ready", |p| p.pending.clear());
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // Farm

    pub async fn get_farm(&self) -> anyhow::Result<Option<Farm>> {
        let row = sqlx::query("SELECT * FROM farm ORDER BY created_at LIMIT 1").fetch_optional(&self.pool).await?;
        row.map(|r| farm_from_row(&r)).transpose()
    }

    pub async fn insert_farm(&self, f: &Farm) -> anyhow::Result<()> {
        sqlx::query("INSERT INTO farm (id, name, timezone, center_lon, center_lat, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&f.id)
            .bind(&f.name)
            .bind(&f.timezone)
            .bind(f.center[0])
            .bind(f.center[1])
            .bind(to_db(&f.created_at))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_farm(&self, f: &Farm) -> anyhow::Result<()> {
        sqlx::query("UPDATE farm SET name = ?, timezone = ?, center_lon = ?, center_lat = ? WHERE id = ?")
            .bind(&f.name)
            .bind(&f.timezone)
            .bind(f.center[0])
            .bind(f.center[1])
            .bind(&f.id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Paddocks

    pub async fn list_paddocks(&self) -> anyhow::Result<Vec<Paddock>> {
        let rows = sqlx::query("SELECT * FROM paddocks ORDER BY created_at, id").fetch_all(&self.pool).await?;
        rows.iter().map(paddock_from_row).collect()
    }

    pub async fn get_paddock(&self, id: &str) -> anyhow::Result<Option<Paddock>> {
        let row = sqlx::query("SELECT * FROM paddocks WHERE id = ?").bind(id).fetch_optional(&self.pool).await?;
        row.map(|r| paddock_from_row(&r)).transpose()
    }

    pub async fn insert_paddock(&self, p: &Paddock) -> anyhow::Result<()> {
        sqlx::query("INSERT INTO paddocks (id, name, geometry, area_ha, status, notes, grazed_until, created_at, props) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(&p.id)
            .bind(&p.name)
            .bind(serde_json::to_string(&p.geometry)?)
            .bind(p.area_ha)
            .bind(p.status.as_db())
            .bind(&p.notes)
            .bind(p.grazed_until.as_ref().map(to_db))
            .bind(to_db(&p.created_at))
            .bind(serde_json::to_string(&p.props)?)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_paddock(&self, p: &Paddock) -> anyhow::Result<()> {
        sqlx::query("UPDATE paddocks SET name = ?, geometry = ?, area_ha = ?, status = ?, notes = ?, grazed_until = ?, props = ? WHERE id = ?")
            .bind(&p.name)
            .bind(serde_json::to_string(&p.geometry)?)
            .bind(p.area_ha)
            .bind(p.status.as_db())
            .bind(&p.notes)
            .bind(p.grazed_until.as_ref().map(to_db))
            .bind(serde_json::to_string(&p.props)?)
            .bind(&p.id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Herds in the paddock are left without one.
    pub async fn delete_paddock(&self, id: &str) -> anyhow::Result<bool> {
        Ok(sqlx::query("DELETE FROM paddocks WHERE id = ?").bind(id).execute(&self.pool).await?.rows_affected() > 0)
    }

    // Herds

    pub async fn list_herds(&self) -> anyhow::Result<Vec<Herd>> {
        let rows = sqlx::query("SELECT * FROM herds ORDER BY created_at, id").fetch_all(&self.pool).await?;
        rows.iter().map(herd_from_row).collect()
    }

    pub async fn get_herd(&self, id: &str) -> anyhow::Result<Option<Herd>> {
        let row = sqlx::query("SELECT * FROM herds WHERE id = ?").bind(id).fetch_optional(&self.pool).await?;
        row.map(|r| herd_from_row(&r)).transpose()
    }

    pub async fn insert_herd(&self, h: &Herd) -> anyhow::Result<()> {
        self.insert_herd_as(h, false).await
    }

    /// A new herd, simulated or real for good (`crate::sim`).
    pub async fn insert_herd_as(&self, h: &Herd, simulated: bool) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO herds (id, name, species, count, paddock_id, autonomy, timer_minutes, created_at, simulated) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&h.id)
        .bind(&h.name)
        .bind(h.species.as_db())
        .bind(h.count as i64)
        .bind(&h.paddock_id)
        .bind(h.autonomy.as_db())
        .bind(h.timer_minutes as i64)
        .bind(to_db(&h.created_at))
        .bind(simulated)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_herd(&self, h: &Herd) -> anyhow::Result<()> {
        sqlx::query("UPDATE herds SET name = ?, species = ?, count = ?, paddock_id = ?, autonomy = ?, timer_minutes = ? WHERE id = ?")
            .bind(&h.name)
            .bind(h.species.as_db())
            .bind(h.count as i64)
            .bind(&h.paddock_id)
            .bind(h.autonomy.as_db())
            .bind(h.timer_minutes as i64)
            .bind(&h.id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Deletes the herd's animals and collars too, and takes it out of the
    /// alert prefs that name it (a person limited to it alone then has none).
    pub async fn delete_herd(&self, id: &str) -> anyhow::Result<bool> {
        let gone = sqlx::query("DELETE FROM herds WHERE id = ?").bind(id).execute(&self.pool).await?.rows_affected() > 0;
        if gone {
            sqlx::query(
                "UPDATE alert_prefs SET herds = (SELECT json_group_array(value) FROM json_each(alert_prefs.herds) WHERE value != ?1)
                 WHERE herds IS NOT NULL AND EXISTS (SELECT 1 FROM json_each(alert_prefs.herds) WHERE value = ?1)",
            )
            .bind(id)
            .execute(&self.pool)
            .await?;
        }
        Ok(gone)
    }

    // Animals

    pub async fn list_animals(&self, herd_id: Option<&str>) -> anyhow::Result<Vec<Animal>> {
        let rows = match herd_id {
            Some(h) => sqlx::query("SELECT * FROM animals WHERE herd_id = ? ORDER BY created_at, id").bind(h).fetch_all(&self.pool).await?,
            None => sqlx::query("SELECT * FROM animals ORDER BY created_at, id").fetch_all(&self.pool).await?,
        };
        rows.iter().map(animal_from_row).collect()
    }

    pub async fn get_animal(&self, id: &str) -> anyhow::Result<Option<Animal>> {
        let row = sqlx::query("SELECT * FROM animals WHERE id = ?").bind(id).fetch_optional(&self.pool).await?;
        row.map(|r| animal_from_row(&r)).transpose()
    }

    /// Also points the collar (if any) at the animal.
    pub async fn insert_animal(&self, a: &Animal) -> anyhow::Result<()> {
        let mut tx = begin_immediate(&self.pool).await?;
        sqlx::query(
            "INSERT INTO animals (id, tag, name, herd_id, collar_id, created_at, eid, breed, sex, born, notes, removed_at, removed_reason)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&a.id)
        .bind(&a.tag)
        .bind(&a.name)
        .bind(&a.herd_id)
        .bind(&a.collar_id)
        .bind(to_db(&crate::time::now()))
        .bind(&a.eid)
        .bind(&a.breed)
        .bind(a.sex.map(|s| s.as_db()))
        .bind(a.born.map(|d| d.format("%Y-%m-%d").to_string()))
        .bind(&a.notes)
        .bind(a.removed_at.as_ref().map(to_db))
        .bind(a.removed_reason.map(|r| r.as_db()))
        .execute(&mut *tx)
        .await?;
        link_collar(&mut tx, &a.id, a.collar_id.as_deref()).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Also keeps `collars.animal_id` in step with `collar_id`.
    pub async fn update_animal(&self, a: &Animal) -> anyhow::Result<()> {
        let mut tx = begin_immediate(&self.pool).await?;
        sqlx::query(
            "UPDATE animals SET tag = ?, name = ?, herd_id = ?, collar_id = ?, eid = ?, breed = ?, sex = ?, born = ?, notes = ?, removed_at = ?, removed_reason = ?
             WHERE id = ?",
        )
        .bind(&a.tag)
        .bind(&a.name)
        .bind(&a.herd_id)
        .bind(&a.collar_id)
        .bind(&a.eid)
        .bind(&a.breed)
        .bind(a.sex.map(|s| s.as_db()))
        .bind(a.born.map(|d| d.format("%Y-%m-%d").to_string()))
        .bind(&a.notes)
        .bind(a.removed_at.as_ref().map(to_db))
        .bind(a.removed_reason.map(|r| r.as_db()))
        .bind(&a.id)
        .execute(&mut *tx)
            .await?;
        link_collar(&mut tx, &a.id, a.collar_id.as_deref()).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn delete_animal(&self, id: &str) -> anyhow::Result<bool> {
        let mut tx = begin_immediate(&self.pool).await?;
        sqlx::query("UPDATE collars SET animal_id = NULL WHERE animal_id = ?").bind(id).execute(&mut *tx).await?;
        let n = sqlx::query("DELETE FROM animals WHERE id = ?").bind(id).execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        Ok(n > 0)
    }

    pub async fn collar_exists(&self, id: &str) -> anyhow::Result<bool> {
        Ok(sqlx::query("SELECT 1 FROM collars WHERE id = ?").bind(id).fetch_optional(&self.pool).await?.is_some())
    }

    /// The animal wearing a collar, if any.
    pub async fn animal_for_collar(&self, collar_id: &str) -> anyhow::Result<Option<Animal>> {
        let row = sqlx::query("SELECT * FROM animals WHERE collar_id = ?").bind(collar_id).fetch_optional(&self.pool).await?;
        row.map(|r| animal_from_row(&r)).transpose()
    }

    // Settings (key/value JSON)

    pub async fn get_setting_json(&self, key: &str) -> anyhow::Result<Option<Value>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?").bind(key).fetch_optional(&self.pool).await?;
        row.map(|(v,)| serde_json::from_str(&v).map_err(Into::into)).transpose()
    }

    pub async fn set_setting_json(&self, key: &str, value: &Value) -> anyhow::Result<()> {
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(key)
            .bind(value.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_setting<T: DeserializeOwned>(&self, key: &str) -> anyhow::Result<Option<T>> {
        self.get_setting_json(key).await?.map(|v| serde_json::from_value(v).map_err(Into::into)).transpose()
    }

    pub async fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> anyhow::Result<()> {
        self.set_setting_json(key, &serde_json::to_value(value)?).await
    }

    // Activity log

    pub async fn record_event(&self, e: &ActivityEvent) -> anyhow::Result<()> {
        let mut tx = begin_immediate(&self.pool).await?;
        sqlx::query("INSERT INTO events (id, kind, source, occurred_at, recorded_at, title, body, payload) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(&e.id)
            .bind(&e.kind)
            .bind(&e.source)
            .bind(to_db(&e.occurred_at))
            .bind(to_db(&e.recorded_at))
            .bind(&e.title)
            .bind(&e.body)
            .bind(e.payload.to_string())
            .execute(&mut *tx)
            .await?;
        for (kind, id) in &e.targets {
            sqlx::query("INSERT OR IGNORE INTO event_targets (event_id, target_type, target_id) VALUES (?, ?, ?)")
                .bind(&e.id)
                .bind(kind)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Newest first, optionally only events targeting `(target_type, target_id)`.
    pub async fn list_events(&self, target: Option<(&str, &str)>, limit: i64) -> anyhow::Result<Vec<ActivityEvent>> {
        let rows = match target {
            Some((kind, id)) => {
                sqlx::query(
                    "SELECT e.* FROM events e JOIN event_targets t ON t.event_id = e.id
                     WHERE t.target_type = ? AND t.target_id = ? ORDER BY e.occurred_at DESC LIMIT ?",
                )
                .bind(kind)
                .bind(id)
                .bind(limit)
                .fetch_all(&self.pool)
                .await?
            }
            None => sqlx::query("SELECT * FROM events ORDER BY occurred_at DESC LIMIT ?").bind(limit).fetch_all(&self.pool).await?,
        };
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let id: String = r.try_get("id")?;
            let targets: Vec<(String, String)> =
                sqlx::query_as("SELECT target_type, target_id FROM event_targets WHERE event_id = ? ORDER BY target_type, target_id")
                    .bind(&id)
                    .fetch_all(&self.pool)
                    .await?;
            out.push(ActivityEvent {
                id,
                kind: r.try_get("kind")?,
                source: r.try_get("source")?,
                occurred_at: from_db(&r.try_get::<String, _>("occurred_at")?)?,
                recorded_at: from_db(&r.try_get::<String, _>("recorded_at")?)?,
                title: r.try_get("title")?,
                body: r.try_get("body")?,
                payload: serde_json::from_str(&r.try_get::<String, _>("payload")?)?,
                targets,
            });
        }
        Ok(out)
    }
}

async fn link_collar(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, animal_id: &str, collar_id: Option<&str>) -> anyhow::Result<()> {
    sqlx::query("UPDATE collars SET animal_id = NULL WHERE animal_id = ? AND id IS NOT ?").bind(animal_id).bind(collar_id).execute(&mut **tx).await?;
    if let Some(c) = collar_id {
        sqlx::query("UPDATE collars SET animal_id = ? WHERE id = ?").bind(animal_id).bind(c).execute(&mut **tx).await?;
    }
    Ok(())
}

// Row mapping. Public so feature crates reading these tables get the same shapes.

pub fn farm_from_row(r: &SqliteRow) -> anyhow::Result<Farm> {
    Ok(Farm {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        timezone: r.try_get("timezone")?,
        center: [r.try_get("center_lon")?, r.try_get("center_lat")?],
        created_at: from_db(&r.try_get::<String, _>("created_at")?)?,
    })
}

pub fn paddock_from_row(r: &SqliteRow) -> anyhow::Result<Paddock> {
    Ok(Paddock {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        geometry: serde_json::from_str(&r.try_get::<String, _>("geometry")?)?,
        area_ha: r.try_get("area_ha")?,
        status: PaddockStatus::from_db(&r.try_get::<String, _>("status")?)?,
        notes: r.try_get("notes")?,
        grazed_until: opt_from_db(r.try_get("grazed_until")?)?,
        created_at: from_db(&r.try_get::<String, _>("created_at")?)?,
        props: match serde_json::from_str::<Value>(&r.try_get::<String, _>("props")?)? {
            Value::Object(m) => m,
            _ => Default::default(),
        },
    })
}

pub fn herd_from_row(r: &SqliteRow) -> anyhow::Result<Herd> {
    Ok(Herd {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        species: Species::from_db(&r.try_get::<String, _>("species")?)?,
        count: r.try_get::<i64, _>("count")?.max(0) as u32,
        paddock_id: r.try_get("paddock_id")?,
        autonomy: Autonomy::from_db(&r.try_get::<String, _>("autonomy")?)?,
        timer_minutes: r.try_get::<i64, _>("timer_minutes")?.max(0) as u32,
        created_at: from_db(&r.try_get::<String, _>("created_at")?)?,
    })
}

pub fn animal_from_row(r: &SqliteRow) -> anyhow::Result<Animal> {
    let born: Option<String> = r.try_get("born")?;
    Ok(Animal {
        id: r.try_get("id")?,
        tag: r.try_get("tag")?,
        name: r.try_get("name")?,
        herd_id: r.try_get("herd_id")?,
        collar_id: r.try_get("collar_id")?,
        eid: r.try_get("eid")?,
        breed: r.try_get("breed")?,
        sex: r.try_get::<Option<String>, _>("sex")?.map(|s| Sex::from_db(&s)).transpose()?,
        born: born.map(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d")).transpose()?,
        notes: r.try_get("notes")?,
        removed_at: opt_from_db(r.try_get("removed_at")?)?,
        removed_reason: r.try_get::<Option<String>, _>("removed_reason")?.map(|s| RemovedReason::from_db(&s)).transpose()?,
    })
}

/// A `collars` row. `last_fix` is Fix JSON, `caps` a JSON array. The
/// `limits` column stays off the struct (op-ingest reads it).
pub fn collar_from_row(r: &SqliteRow) -> anyhow::Result<Collar> {
    let last_fix: Option<String> = r.try_get("last_fix")?;
    let caps: Option<String> = r.try_get("caps")?;
    Ok(Collar {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        herd_id: r.try_get("herd_id")?,
        animal_id: r.try_get("animal_id")?,
        last_seen: opt_from_db(r.try_get("last_seen")?)?,
        battery: r.try_get("battery")?,
        boundary_version: r.try_get::<Option<i64>, _>("boundary_version")?.map(|v| v as u32),
        state: FenceState::parse(&r.try_get::<String, _>("state")?),
        last_fix: last_fix.map(|s| serde_json::from_str(&s)).transpose()?,
        fw: r.try_get("fw")?,
        caps: caps.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default(),
        outside_since: opt_from_db(r.try_get("outside_since")?)?,
        parked_at: opt_from_db(r.try_get("parked_at")?)?,
        parked_reason: r.try_get::<Option<String>, _>("parked_reason")?.map(|s| ParkReason::from_db(&s)).transpose()?,
        // Absent from queries that pick their columns.
        simulated: r.try_get::<Option<bool>, _>("simulated").ok().flatten().unwrap_or(false),
    })
}

/// A `boundaries` row.
pub fn boundary_from_row(r: &SqliteRow) -> anyhow::Result<Boundary> {
    Ok(Boundary {
        id: r.try_get("id")?,
        herd_id: r.try_get("herd_id")?,
        version: r.try_get::<i64, _>("version")? as u32,
        geometry: serde_json::from_str(&r.try_get::<String, _>("geometry")?)?,
        warn_m: r.try_get("warn_m")?,
        hysteresis_m: r.try_get("hysteresis_m")?,
        effective_at: opt_from_db(r.try_get("effective_at")?)?,
        decision_id: r.try_get("decision_id")?,
        created_at: from_db(&r.try_get::<String, _>("created_at")?)?,
        collar_id: r.try_get("collar_id")?,
    })
}

/// A `decisions` row.
pub fn decision_from_row(r: &SqliteRow) -> anyhow::Result<Decision> {
    let json = |col: &str| -> anyhow::Result<Option<Value>> {
        let s: Option<String> = r.try_get(col)?;
        Ok(s.map(|s| serde_json::from_str(&s)).transpose()?)
    };
    let geometry: Option<String> = r.try_get("geometry")?;
    Ok(Decision {
        id: r.try_get("id")?,
        herd_id: r.try_get("herd_id")?,
        source: DecisionSource::from_db(&r.try_get::<String, _>("source")?)?,
        brain: r.try_get::<Option<String>, _>("brain")?.map(|s| BrainId::from_db(&s)).transpose()?,
        model: r.try_get("model")?,
        status: DecisionStatus::from_db(&r.try_get::<String, _>("status")?)?,
        action: r.try_get::<Option<String>, _>("action")?.map(|s| DecisionAction::from_db(&s)).transpose()?,
        to_paddock_id: r.try_get("to_paddock_id")?,
        geometry: geometry.map(|s| serde_json::from_str(&s)).transpose()?,
        reasoning: r.try_get("reasoning")?,
        confidence: r.try_get("confidence")?,
        need: r.try_get("need")?,
        inputs: json("inputs")?.unwrap_or(Value::Null),
        apply_at: opt_from_db(r.try_get("apply_at")?)?,
        boundary_id: r.try_get("boundary_id")?,
        error: r.try_get("error")?,
        created_at: from_db(&r.try_get::<String, _>("created_at")?)?,
        responded_at: opt_from_db(r.try_get("responded_at")?)?,
        outcome: json("outcome")?,
    })
}

/// A write transaction that takes SQLite's write lock up front
/// (`BEGIN IMMEDIATE`). Use it whenever a transaction reads before it writes
/// (e.g. `MAX(version) + 1`): a deferred transaction that upgrades from read
/// to write fails at once with "database is locked" when another writer got
/// in first, without waiting on the busy timeout. Waiting for the lock uses the
/// pool's busy timeout; a still-busy database is retried a few times.
///
/// It starts in a task of its own (@L). sqlx's custom `BEGIN` awaits once
/// more after the `BEGIN` has run, and a caller dropped there (a collar that
/// gave up on its report while the lock was busy) got no `Transaction` to
/// roll back: its pooled connection kept the write lock for good, every
/// writer stalled on it, and every begin on it failed with "non-zero
/// transaction depth". A task runs to its end, and a `Transaction` no one
/// waits for any more is dropped, which rolls it back.
pub async fn begin_immediate(pool: &SqlitePool) -> anyhow::Result<sqlx::Transaction<'static, sqlx::Sqlite>> {
    let pool = pool.clone();
    tokio::spawn(async move {
        let mut attempt = 0;
        loop {
            match pool.begin_with("BEGIN IMMEDIATE").await {
                Ok(tx) => return Ok(tx),
                Err(e) if attempt < 3 && is_busy(&e) => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(50 * attempt)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
    })
    .await?
}

/// SQLITE_BUSY / SQLITE_LOCKED (and their extended codes).
pub fn is_busy(e: &sqlx::Error) -> bool {
    e.as_database_error().and_then(|d| d.code()).and_then(|c| c.parse::<i32>().ok()).is_some_and(|c| matches!(c & 0xff, 5 | 6))
}

/// A read-only deferred snapshot transaction (`BEGIN DEFERRED`).
///
/// Intentionally exposes no `commit()` method — only [`ReadTransaction::rollback`]
/// (and rollback on drop). Any transaction that writes must start with
/// [`begin_immediate`] instead.
pub struct ReadTransaction(sqlx::Transaction<'static, sqlx::Sqlite>);

impl ReadTransaction {
    pub async fn rollback(self) -> anyhow::Result<()> {
        Ok(self.0.rollback().await?)
    }
}

impl std::ops::Deref for ReadTransaction {
    type Target = sqlx::SqliteConnection;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ReadTransaction {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Start a read-only deferred transaction for a consistent multi-query
/// snapshot. SQLite takes the snapshot on the first `SELECT`; the returned
/// [`ReadTransaction`] cannot be committed.
pub async fn begin_read(pool: &SqlitePool) -> anyhow::Result<ReadTransaction> {
    Ok(ReadTransaction(pool.begin().await?))
}
