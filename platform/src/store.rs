//! SQLite owns atomic source/provider replacement; failed observations hide old facts.
use crate::Error;
use craft_engine::{Evidence, Extraction, SCHEMA_VERSION, valid_path, values::lower_hex};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};

/// Refresh writes share one transaction per batch so a large refresh syncs per batch, not
/// per source, and a 64 MiB page cache keeps random-ID index inserts from rereading pages.
/// The first fill of a store writes no index at all ([`Store::index`]).
/// Closing the store with a batch open rolls back only that batch. A batch opens at the first
/// write, so a refresh that changes nothing takes no write lock and commits nothing.
const BATCH_SOURCES: usize = 512;
const BATCH_TIME: Duration = Duration::from_secs(1);

/// The indexes of `evidence`, made together once a fill ends. IDs, names and targets arrive in
/// random order, so keeping an index current during a fill rewrites its pages for every batch,
/// which took most of the time of indexing a large repository; sorting once does not.
const INDEXES: &str = "CREATE UNIQUE INDEX evidence_id ON evidence(id);
    CREATE INDEX evidence_name ON evidence(name);
    CREATE INDEX evidence_source ON evidence(sid);
    CREATE INDEX evidence_target ON evidence(target);";
const DROP_INDEXES: &str = "DROP INDEX evidence_id; DROP INDEX evidence_name;
    DROP INDEX evidence_source; DROP INDEX evidence_target;";

pub struct Store {
    connection: Connection,
    /// Whether writes share batch transactions; `batch` is the one open now.
    batching: bool,
    batch: Option<Batch>,
    inventory: Option<Pass>,
    /// Opened to read beside other readers: a refresh checks the store is current and stops
    /// at its first write, recording that one was needed.
    reading: bool,
    needs_writing: bool,
    /// Whether `evidence` has its indexes. Without them the store is being filled: rows are
    /// only appended, and nothing may look one up until [`Store::index`].
    indexed: bool,
    /// What the store held of each source as the inventory began.
    known: Sources,
}

/// Every source read in one pass, kept compact: loading them is most of what a refresh that
/// changes nothing does with the store.
#[derive(Default)]
struct Sources {
    by_path: HashMap<String, Known>,
    /// Stored rows, which can exceed the paths: one path may be held by two providers.
    rows: usize,
    /// Each distinct provider once; a source names its own by position.
    providers: Vec<String>,
    /// Every stored stamp end to end; a source names its own by position.
    stamps: String,
}

struct Known {
    sid: i64,
    provider: usize,
    stamp: Option<std::ops::Range<usize>>,
    pending: bool,
}

impl Sources {
    fn load(connection: &Connection) -> Result<Self, Error> {
        let mut sources = Self::default();
        // Collected before the map is built, which then takes its size once.
        let mut found = Vec::new();
        let mut statement =
            connection.prepare("SELECT path,sid,provider,stamp,outcome='pending' FROM sources")?;
        let mut rows = statement.query([])?;
        while let Some(r) = rows.next()? {
            let name = r.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
            let provider = match sources.providers.iter().position(|p| p == name) {
                Some(position) => position,
                None => {
                    sources.providers.push(name.to_string());
                    sources.providers.len() - 1
                }
            };
            let stamp = r
                .get_ref(3)?
                .as_str_or_null()
                .map_err(rusqlite::Error::from)?
                .map(|stamp| {
                    let start = sources.stamps.len();
                    sources.stamps.push_str(stamp);
                    start..sources.stamps.len()
                });
            let known = Known {
                sid: r.get(1)?,
                provider,
                stamp,
                pending: r.get(4)?,
            };
            found.push((r.get::<_, String>(0)?, known));
        }
        sources.rows = found.len();
        sources.by_path = found.into_iter().collect();
        Ok(sources)
    }

    fn get(&self, path: &str, provider: &str) -> Option<&Known> {
        self.by_path
            .get(path)
            .filter(|known| self.providers[known.provider] == provider)
    }
}

/// Why a reading store refused a write.
const NEEDS_WRITING: &str = "the evidence store needs a refresh that writes";

/// An inventory in progress. It is recorded in the store (incomplete, next epoch, new
/// generation) with its first change; until then the store still holds the last complete
/// inventory. `seen` holds every source the pass found, so finishing retires the others
/// without rewriting the unchanged ones.
struct Pass {
    epoch: i64,
    recorded: bool,
    /// How many sources the store held, which only a recorded pass can have changed.
    sources: usize,
    seen: HashSet<i64>,
}

struct Batch {
    started: Instant,
    sources: usize,
}

impl Store {
    /// Open or create the store; a new file is private, and SQLite gives its journal the
    /// same mode. Evidence is derived, so a store from another schema version is discarded
    /// and the next refresh rebuilds it; an unreadable file still fails.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let mut connection = Self::connect(path)?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != 0 && version != SCHEMA_VERSION {
            drop(connection);
            let sidecars = ["sqlite-journal", "sqlite-wal", "sqlite-shm"];
            let files = sidecars.map(|extension| path.with_extension(extension));
            for file in std::iter::once(path.to_path_buf()).chain(files) {
                match std::fs::remove_file(&file) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error.into());
                    }
                    _ => {}
                }
            }
            connection = Self::connect(path)?;
        }
        Self::initialize(connection)
    }

    /// Open an existing store of this schema to read beside other readers, without creating,
    /// discarding or converting anything; `None` when only a writer could use it, as while it
    /// is being filled.
    pub fn open_reader(path: &Path) -> Result<Option<Self>, Error> {
        use rusqlite::OpenFlags;
        if !path.is_file() {
            return Ok(None);
        }
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(2))?;
        let mode: String = connection.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") || version != SCHEMA_VERSION {
            return Ok(None);
        }
        if !has_indexes(&connection)? {
            return Ok(None);
        }
        Ok(Some(Self {
            connection,
            batching: false,
            batch: None,
            inventory: None,
            reading: true,
            needs_writing: false,
            indexed: true,
            known: Sources::default(),
        }))
    }

    /// The store's generation, raised by every refresh that writes.
    pub fn generation(&self) -> Result<i64, Error> {
        Ok(self.connection.query_row(
            "SELECT value FROM metadata WHERE key='generation'",
            [],
            |r| r.get(0),
        )?)
    }

    /// Whether a reading store refused a write: the refresh found something to change.
    pub fn needs_writing(&self) -> bool {
        self.needs_writing
    }

    pub fn reading(&self) -> bool {
        self.reading
    }

    /// Refuse a write on a reading store, recording that one was needed.
    pub fn writable(&mut self) -> Result<(), Error> {
        if self.reading {
            self.needs_writing = true;
            return Err(NEEDS_WRITING.into());
        }
        Ok(())
    }

    fn connect(path: &Path) -> Result<Connection, Error> {
        match crate::files::create_private_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(error.into());
            }
            _ => {}
        }
        Ok(Connection::open(path)?)
    }

    fn initialize(connection: Connection) -> Result<Self, Error> {
        connection.busy_timeout(Duration::from_secs(2))?;
        write_ahead(&connection)?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != 0 && version != SCHEMA_VERSION {
            return Err("unsupported evidence schema; rebuild with a compatible binary".into());
        }
        if version == 0 {
            let count: i64 = connection.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )?;
            if count != 0 {
                return Err("unversioned nonempty evidence database".into());
            }
            connection.execute_batch(&format!("BEGIN IMMEDIATE;
                -- A source's `stamp` is the file metadata its hash was read with, once the file
                -- had settled; an equal stamp reuses the source without reading it.
                -- `exclusions` is the JSON prefix list the last complete inventory applied and
                -- `inventory` the JSON description of how it found sources.
                CREATE TABLE metadata (key TEXT PRIMARY KEY, value NOT NULL);
                INSERT INTO metadata VALUES ('generation',0),('inventory_complete',0),('inventory_epoch',0),
                    ('exclusions','[]'),('excluded_sources',0),('inventory','null');
                -- A source's number is never used again: rows may outlive it until a fill ends.
                CREATE TABLE sources (sid INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL, provider TEXT NOT NULL,
                    hash TEXT NOT NULL, outcome TEXT NOT NULL, diagnostic TEXT, observed_at TEXT NOT NULL,
                    epoch INTEGER NOT NULL DEFAULT 0, records INTEGER NOT NULL DEFAULT 0, stamp TEXT, UNIQUE(path,provider));
                -- IDs are SHA-256 digests stored as 32-byte blobs; byte order equals hex order.
                -- Rows are stored in the order they arrive; the indexes follow the first fill.
                CREATE TABLE evidence (id BLOB NOT NULL,
                    sid INTEGER NOT NULL,
                    kind TEXT NOT NULL, name TEXT NOT NULL, target TEXT, line INTEGER NOT NULL,
                    col INTEGER NOT NULL, start_byte INTEGER NOT NULL, end_byte INTEGER NOT NULL,
                    container BLOB);
                PRAGMA user_version={SCHEMA_VERSION};
                COMMIT;"))?;
        }
        Ok(Self {
            indexed: has_indexes(&connection)?,
            connection,
            batching: false,
            batch: None,
            inventory: None,
            reading: false,
            needs_writing: false,
            known: Sources::default(),
        })
    }

    /// Whether the store can answer lookups: its fill ended and its indexes are made.
    pub fn indexed(&self) -> bool {
        self.indexed
    }

    /// End a fill: make the indexes, in one transaction with whatever batch is open.
    pub fn index(&mut self) -> Result<(), Error> {
        if !self.indexed {
            self.writable()?;
            // A sort takes as much memory as the page cache may, several times over.
            let cache: i64 = self
                .connection
                .pragma_query_value(None, "cache_size", |r| r.get(0))?;
            self.connection.execute_batch("PRAGMA cache_size=-8192")?;
            let tx = self.connection.savepoint()?;
            // Rows of sources replaced or retired during the fill, which had no way to find them.
            tx.execute(
                "DELETE FROM evidence WHERE sid NOT IN (SELECT sid FROM sources)",
                [],
            )?;
            tx.execute_batch(INDEXES)?;
            tx.commit()?;
            self.connection
                .execute_batch(&format!("PRAGMA cache_size={cache}"))?;
            self.indexed = true;
        }
        Ok(())
    }

    /// Return to filling where most sources still wait for a first extraction and at most
    /// `rows` are stored: a lookup indexed the little there was, and keeping those indexes
    /// current would slow the rest down. A larger store keeps answering, and sources that
    /// only changed still hold rows to look up. For a store kept open while others may write
    /// it, so this first looks whether they did.
    pub fn resume_fill(&mut self, rows: i64) -> Result<(), Error> {
        self.indexed = has_indexes(&self.connection)?;
        if self.indexed {
            let (sources, waiting, stored): (i64, i64, i64) = self.connection.query_row(
                "SELECT count(*), count(*) FILTER (WHERE outcome='pending' AND records=0), coalesce(sum(records),0) FROM sources",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            if waiting * 2 > sources && stored <= rows {
                self.unindex()?;
            }
        }
        Ok(())
    }

    fn unindex(&mut self) -> Result<(), Error> {
        self.writable()?;
        let tx = self.connection.savepoint()?;
        tx.execute_batch(DROP_INDEXES)?;
        tx.commit()?;
        self.indexed = false;
        Ok(())
    }

    /// How many rows making the indexes would go through: everything appended in this fill,
    /// also for sources replaced or gone since. Zero only when no row is stored.
    pub fn rows(&self) -> Result<i64, Error> {
        Ok(self
            .connection
            .query_row("SELECT coalesce(max(rowid),0) FROM evidence", [], |r| {
                r.get(0)
            })?)
    }

    pub fn replace(
        &mut self,
        extraction: &Extraction,
        observed_at: &str,
        epoch: i64,
        stamp: Option<&str>,
    ) -> Result<(), Error> {
        extraction.validate()?;
        self.before_write()?;
        let tx = self.connection.savepoint()?;
        let known = stored_rows(&tx, self.indexed, &extraction.path, &extraction.provider)?;
        let sid: i64 = tx.prepare_cached("INSERT INTO sources(path,provider,hash,outcome,observed_at,epoch,records,stamp) VALUES (?1,?2,?3,?7,?4,?5,?6,?8)
            ON CONFLICT(path,provider) DO UPDATE SET hash=excluded.hash,outcome=excluded.outcome,diagnostic=NULL,observed_at=excluded.observed_at,epoch=excluded.epoch,records=excluded.records,stamp=excluded.stamp
            RETURNING sid")?.query_row(
            params![extraction.path, extraction.provider, extraction.hash, observed_at, epoch, extraction.evidence.len() as i64,
                if extraction.partial { "partial" } else { "ok" }, stamp], |r| r.get(0))?;
        // Only rows that differ are written: each one touches a page of every index, and in a
        // large store rewriting a source's every row costs far more than reading them.
        let mut stored = if known {
            stored(&tx, sid)?
        } else {
            HashMap::new()
        };
        let kept: HashSet<&str> = extraction
            .evidence
            .iter()
            .filter(|item| stored.get(&item.id).is_some_and(|row| row.holds(item)))
            .map(|item| item.id.as_str())
            .collect();
        stored.retain(|id, _| !kept.contains(id.as_str()));
        let mut delete = tx.prepare_cached("DELETE FROM evidence WHERE id=unhex(?1)")?;
        for id in stored.keys() {
            delete.execute([id])?;
        }
        drop(delete);
        let mut insert = tx.prepare_cached(
            "INSERT INTO evidence VALUES (unhex(?1),?2,?3,?4,?5,?6,?7,?8,?9,unhex(?10))",
        )?;
        for item in &extraction.evidence {
            if kept.contains(item.id.as_str()) {
                continue;
            }
            insert.execute(params![
                item.id,
                sid,
                item.kind,
                item.name,
                item.target,
                item.line as i64,
                item.column as i64,
                item.start_byte as i64,
                item.end_byte as i64,
                item.container
            ])?;
        }
        drop(insert);
        tx.prepare_cached("UPDATE metadata SET value=value+1 WHERE key='generation'")?
            .execute([])?;
        tx.commit()?;
        self.saw(sid);
        self.written()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fail(
        &mut self,
        path: &str,
        provider: &str,
        hash: &str,
        diagnostic: &str,
        observed_at: &str,
        epoch: i64,
        stamp: Option<&str>,
    ) -> Result<(), Error> {
        if !valid_path(path) {
            return Err("invalid source path".into());
        }
        self.before_write()?;
        let tx = self.connection.savepoint()?;
        let known = stored_rows(&tx, self.indexed, path, provider)?;
        // Failed content is cached so repeated bounded refreshes can advance.
        // Retire old facts rather than bind them to the failed content hash.
        let sid: i64 = tx.query_row("INSERT INTO sources(path,provider,hash,outcome,diagnostic,observed_at,epoch,stamp) VALUES (?1,?2,?3,'failed',?4,?5,?6,?7)
            ON CONFLICT(path,provider) DO UPDATE SET hash=excluded.hash,outcome='failed',diagnostic=excluded.diagnostic,observed_at=excluded.observed_at,epoch=excluded.epoch,records=0,stamp=excluded.stamp
            RETURNING sid",
            params![path,provider,hash,diagnostic,observed_at,epoch,stamp], |r| r.get(0))?;
        if known {
            tx.execute("DELETE FROM evidence WHERE sid=?1", [sid])?;
        }
        tx.prepare_cached("UPDATE metadata SET value=value+1 WHERE key='generation'")?
            .execute([])?;
        tx.commit()?;
        self.saw(sid);
        self.written()
    }

    pub fn defer(&mut self, path: &str, provider: &str, epoch: i64) -> Result<(), Error> {
        if !valid_path(path) {
            return Err("invalid source path".into());
        }
        // Already waiting: nothing to write, or every bounded refresh of a large project would
        // rewrite all it leaves. A store opened to read still asks for its turn to extract.
        if !self.reading
            && let Some(known) = self.known.get(path, provider)
            && known.pending
        {
            let sid = known.sid;
            self.saw(sid);
            return Ok(());
        }
        self.before_write()?;
        // Cached: a cold index of a large project defers nearly every source.
        let sid: i64 = self.connection.prepare_cached("INSERT INTO sources(path,provider,hash,outcome,observed_at,epoch) VALUES (?1,?2,'','pending','',?3)
            ON CONFLICT(path,provider) DO UPDATE SET outcome='pending',diagnostic=NULL,epoch=excluded.epoch,stamp=NULL
            RETURNING sid")?
            .query_row(params![path,provider,epoch], |r| r.get(0))?;
        self.saw(sid);
        self.written()
    }

    /// Retire contributions before acquisition, including after provider upgrades.
    pub fn retain_providers(&mut self, active: &[&str]) -> Result<usize, Error> {
        // An inventory that has written nothing has just read every source, so the providers
        // need no second pass over them.
        let loaded = self.inventory.as_ref().is_some_and(|pass| !pass.recorded);
        let providers = if loaded {
            self.known.providers.clone()
        } else {
            let mut statement = self
                .connection
                .prepare("SELECT DISTINCT provider FROM sources")?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        if providers.iter().all(|p| active.contains(&p.as_str())) {
            return Ok(0);
        }
        self.writable()?;
        let tx = self.connection.transaction()?;
        let mut removed = 0;
        for provider in providers {
            if !active.contains(&provider.as_str()) {
                if self.indexed {
                    tx.execute("DELETE FROM evidence WHERE sid IN (SELECT sid FROM sources WHERE provider=?1)", [&provider])?;
                }
                removed += tx.execute("DELETE FROM sources WHERE provider=?1", [&provider])?;
            }
        }
        if removed > 0 {
            tx.execute(
                "UPDATE metadata SET value=value+1 WHERE key='generation'",
                [],
            )?;
            tx.execute(
                "UPDATE metadata SET value=0 WHERE key='inventory_complete'",
                [],
            )?;
        }
        tx.commit()?;
        if loaded {
            self.load_known()?;
        }
        if self.indexed && self.rows()? == 0 {
            self.unindex()?;
        }
        Ok(removed)
    }

    /// Start an inventory without writing; the store records it with the first change.
    pub fn begin_inventory(&mut self) -> Result<i64, Error> {
        let epoch: i64 = self.connection.query_row(
            "SELECT value FROM metadata WHERE key='inventory_epoch'",
            [],
            |r| r.get(0),
        )?;
        self.inventory = Some(Pass {
            epoch: epoch + 1,
            recorded: false,
            sources: 0,
            seen: HashSet::new(),
        });
        self.load_known()?;
        Ok(epoch + 1)
    }

    /// Read every source in one pass: a lookup per path took longer than all else an
    /// unchanged refresh of a large repository does with the store.
    fn load_known(&mut self) -> Result<(), Error> {
        self.known = Sources::load(&self.connection)?;
        if let Some(pass) = &mut self.inventory {
            pass.sources = self.known.rows;
            pass.seen.reserve(pass.sources);
        }
        Ok(())
    }

    /// Whether the source was stored from a file with this settled stamp as the inventory
    /// began, so the file need not be read or hashed.
    pub fn reuse_stamped(&mut self, path: &str, provider: &str, stamp: &str) -> bool {
        let sid = self
            .extracted(path, provider)
            .filter(|known| {
                known
                    .stamp
                    .clone()
                    .is_some_and(|at| self.known.stamps[at] == *stamp)
            })
            .map(|known| known.sid);
        if let Some(sid) = sid {
            self.saw(sid);
        }
        sid.is_some()
    }

    /// Whether the store held an extraction outcome for the source as the inventory began,
    /// which unchanged content could reuse; a source never extracted, or deferred, holds none.
    pub fn holds(&self, path: &str, provider: &str) -> bool {
        self.extracted(path, provider).is_some()
    }

    fn extracted(&self, path: &str, provider: &str) -> Option<&Known> {
        self.known
            .get(path, provider)
            .filter(|known| !known.pending)
    }

    /// Whether the source still holds evidence for this content; a read, so a refresh over
    /// unchanged sources writes nothing until it finishes. A settled stamp the source does
    /// not hold yet is recorded, so the next refresh need not read the file.
    pub fn reuse(
        &mut self,
        path: &str,
        provider: &str,
        hash: &str,
        stamp: Option<&str>,
    ) -> Result<bool, Error> {
        let found: Option<(i64, Option<String>)> = self.connection.prepare_cached("SELECT sid,stamp FROM sources WHERE path=?1 AND provider=?2 AND hash=?3 AND outcome IN ('ok','failed','partial')")?
            .query_row(params![path,provider,hash], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((sid, stored)) = found else {
            return Ok(false);
        };
        if stamp.is_some() && stamp != stored.as_deref() {
            self.before_write()?;
            self.connection
                .prepare_cached("UPDATE sources SET stamp=?2 WHERE sid=?1")?
                .execute(params![sid, stamp])?;
            self.written()?;
        }
        self.saw(sid);
        Ok(true)
    }

    pub fn begin_batch(&mut self) -> Result<(), Error> {
        self.connection.execute_batch("PRAGMA cache_size=-65536")?;
        self.batching = true;
        Ok(())
    }

    pub fn commit_batch(&mut self) -> Result<(), Error> {
        self.batching = false;
        self.close_batch()
    }

    fn close_batch(&mut self) -> Result<(), Error> {
        if self.batch.take().is_some() {
            self.connection.execute_batch("COMMIT")?;
        }
        Ok(())
    }

    /// Open the batch and record the inventory before its first change.
    fn before_write(&mut self) -> Result<(), Error> {
        self.writable()?;
        if self.batching && self.batch.is_none() {
            self.connection.execute_batch("BEGIN IMMEDIATE")?;
            self.batch = Some(Batch {
                started: Instant::now(),
                sources: 0,
            });
        }
        if let Some(pass) = self.inventory.as_mut().filter(|pass| !pass.recorded) {
            self.connection.execute(
                "UPDATE metadata SET value=CASE key WHEN 'inventory_epoch' THEN ?1 WHEN 'inventory_complete' THEN 0 ELSE value+1 END
                    WHERE key IN ('inventory_epoch','inventory_complete','generation')",
                [pass.epoch],
            )?;
            pass.recorded = true;
        }
        Ok(())
    }

    fn saw(&mut self, sid: i64) {
        if let Some(pass) = &mut self.inventory {
            pass.seen.insert(sid);
        }
    }

    fn written(&mut self) -> Result<(), Error> {
        let Some(batch) = &mut self.batch else {
            return Ok(());
        };
        batch.sources += 1;
        if batch.sources >= BATCH_SOURCES || batch.started.elapsed() >= BATCH_TIME {
            self.close_batch()?;
        }
        Ok(())
    }

    /// Retire sources this inventory did not see, including newly excluded ones, and record
    /// how it found sources and the exclusions it applied with the number of eligible
    /// sources they left out. An inventory that changed, retired and newly recorded nothing
    /// writes nothing: the store, its generation and its files stay as they were.
    pub fn finish_inventory(
        &mut self,
        epoch: i64,
        inventory: &Value,
        exclusions: &[String],
        excluded: u64,
    ) -> Result<usize, Error> {
        let pass = self
            .inventory
            .take()
            .filter(|pass| pass.epoch == epoch)
            .ok_or("no inventory in progress for this epoch")?;
        let inventory = inventory.to_string();
        let exclusions = serde_json::to_string(exclusions).expect("strings serialize");
        let unchanged = |connection: &Connection| -> Result<bool, Error> {
            Ok(connection.query_row(
                "SELECT count(*) FROM metadata WHERE (key='inventory' AND value=?1) OR (key='exclusions' AND value=?2)
                    OR (key='excluded_sources' AND value=?3) OR (key='inventory_complete' AND value=1)",
                params![inventory, exclusions, excluded as i64],
                |r| r.get::<_, i64>(0),
            )? == 4)
        };
        // Only a recorded pass wrote, so otherwise the store holds as many sources as it read.
        let sources: i64 = if pass.recorded {
            self.connection
                .query_row("SELECT count(*) FROM sources", [], |r| r.get(0))?
        } else {
            pass.sources as i64
        };
        if self.reading {
            if sources as usize == pass.seen.len() && unchanged(&self.connection)? {
                return Ok(0);
            }
            self.writable()?;
        }
        let tx = self.connection.transaction()?;
        let mut removed = 0;
        // Every seen source is stored, so equal counts leave nothing unseen.
        if sources as usize != pass.seen.len() {
            let unseen = {
                let mut statement = tx.prepare("SELECT sid FROM sources")?;
                statement
                    .query_map([], |r| r.get::<_, i64>(0))?
                    .filter(|sid| sid.as_ref().map_or(true, |sid| !pass.seen.contains(sid)))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mut rows = tx.prepare_cached("DELETE FROM evidence WHERE sid=?1")?;
            let mut delete = tx.prepare_cached("DELETE FROM sources WHERE sid=?1")?;
            for sid in unseen {
                if self.indexed {
                    rows.execute([sid])?;
                }
                removed += delete.execute([sid])?;
            }
        }
        if !pass.recorded && removed == 0 && unchanged(&tx)? {
            tx.commit()?;
            return Ok(0);
        }
        tx.execute(
            "UPDATE metadata SET value=?1 WHERE key='inventory_epoch'",
            [epoch],
        )?;
        tx.execute(
            "UPDATE metadata SET value=?1 WHERE key='inventory'",
            [inventory],
        )?;
        tx.execute(
            "UPDATE metadata SET value=?1 WHERE key='exclusions'",
            [exclusions],
        )?;
        tx.execute(
            "UPDATE metadata SET value=?1 WHERE key='excluded_sources'",
            [excluded as i64],
        )?;
        tx.execute(
            "UPDATE metadata SET value=1 WHERE key='inventory_complete'",
            [],
        )?;
        tx.execute(
            "UPDATE metadata SET value=value+1 WHERE key='generation'",
            [],
        )?;
        tx.commit()?;
        Ok(removed)
    }

    /// Snapshot into a new private file; SQLite accepts an empty target for `VACUUM INTO`.
    pub fn backup(&self, destination: &Path) -> Result<(), Error> {
        let name = destination.to_str().ok_or("non-UTF-8 backup path")?;
        match crate::files::create_private_file(destination) {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(
                    "backup already exists; preserve or remove it before another backup".into(),
                );
            }
            created => drop(created?),
        }
        let result = self.connection.execute("VACUUM INTO ?1", [name]);
        if result.is_err() {
            let _ = std::fs::remove_file(destination);
        }
        result.map(drop).map_err(Error::from)
    }

    /// Rebuild only derived evidence, preserving the store identity and generation history.
    pub fn clear(&mut self) -> Result<(), Error> {
        let tx = self.connection.transaction()?;
        // Rows before their sources: deleting every row at once needs no lookup.
        tx.execute("DELETE FROM evidence", [])?;
        tx.execute("DELETE FROM sources", [])?;
        tx.execute(
            "UPDATE metadata SET value=0 WHERE key='inventory_complete'",
            [],
        )?;
        tx.execute(
            "UPDATE metadata SET value=value+1 WHERE key='generation'",
            [],
        )?;
        if self.indexed {
            tx.execute_batch(DROP_INDEXES)?;
        }
        tx.commit()?;
        self.indexed = false;
        Ok(())
    }

    /// Counts come from the sources table; `records` is written with each source's evidence.
    pub fn status(&self) -> Result<Value, Error> {
        let scalar = |sql| {
            self.connection
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .map_err(Error::from)
        };
        let (sources, failed, pending, evidence, partial) = self.connection.query_row(
            "SELECT count(*), count(*) FILTER (WHERE outcome='failed'), count(*) FILTER (WHERE outcome='pending'),
                coalesce(sum(records) FILTER (WHERE outcome IN ('ok','partial')),0), count(*) FILTER (WHERE outcome='partial') FROM sources",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)),
        )?;
        let exclusions: String = self.connection.query_row(
            "SELECT value FROM metadata WHERE key='exclusions'",
            [],
            |r| r.get(0),
        )?;
        let exclusions: Value = serde_json::from_str(&exclusions)
            .map_err(|_| Error::from("invalid stored evidence exclusions"))?;
        let inventory: String = self.connection.query_row(
            "SELECT value FROM metadata WHERE key='inventory'",
            [],
            |r| r.get(0),
        )?;
        let inventory: Value = serde_json::from_str(&inventory)
            .map_err(|_| Error::from("invalid stored evidence inventory"))?;
        Ok(json!({"schemaVersion":SCHEMA_VERSION,
            "inventory":inventory,
            "exclusions":exclusions,
            "excludedSources":scalar("SELECT value FROM metadata WHERE key='excluded_sources'")?,
            "generation":scalar("SELECT value FROM metadata WHERE key='generation'")?,
            "inventoryComplete":scalar("SELECT value FROM metadata WHERE key='inventory_complete'")? == 1,
            "sources":sources, "failedSources":failed, "pendingSources":pending, "partialSources":partial, "evidence":evidence,
            "freshness":"stored-snapshot", "completeness":"unknown outside declared provider coverage"}))
    }

    /// Sources without complete current evidence, as `(path, provider, outcome)` in path order,
    /// where the outcome is `pending`, `failed` or `partial`.
    pub fn unextracted(&self) -> Result<Vec<(String, String, String)>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT path,provider,outcome FROM sources WHERE outcome<>'ok' ORDER BY path,provider",
        )?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Matches in path, line, column and ID order. The continuation is the last returned ID;
    /// it resumes after that row's position, and refuses once the row is no longer stored.
    /// Source provenance is listed once per path; a truncated page reports match counts.
    pub fn query(&self, query: &Query) -> Result<Value, Error> {
        let column = match query.field {
            "id" => "e.id=unhex(?1)",
            "name" => "e.name=?1",
            "path" => "s.path=?1",
            "target" => "e.target=?1",
            // An import as asked: a named import by its name, a module by its whole trailing
            // path or module segments (`utils/buffer` matches `../utils/buffer.js`, `Gson`
            // matches `com.google.gson.Gson`, `b` matches `crate::a::b`).
            "import" => IMPORT,
            // A title containing the value, case-insensitively; `*` matches every title.
            "title" => "(?1='*' OR instr(lower(e.name),lower(?1))>0)",
            // A dotted key path as asked, or ending in it at a segment boundary.
            "key" => "(e.name=?1 OR substr(e.name,-length(?1)-1)='.'||?1)",
            // A name as asked, or a code-span mention qualified before it: `Evidence` matches
            // `craft_engine::Evidence`, `Gson.toJson` and `Type#method` by their last segments.
            "mention" => {
                "(e.name=?1 OR e.kind='md:mention' AND (substr(e.name,-length(?1)-2)='::'||?1
                    OR substr(e.name,-length(?1)-1) IN ('.'||?1,'#'||?1)))"
            }
            _ => {
                return Err(
                    "query field must be id, name, path, target, import, title, key or mention"
                        .into(),
                );
            }
        };
        if !(1..=200).contains(&query.limit)
            || query.value.len() > 4096
            || query.kinds.len() > 256
            || query.under.len() > 32
            || query
                .kinds
                .iter()
                .any(|kind| kind.is_empty() || kind.len() > 128)
        {
            return Err("query exceeds bounds".into());
        }
        if !query.after.is_empty() && !lower_hex(query.after, 64) {
            return Err("continuation must be an evidence id".into());
        }
        if query.source.is_some_and(|path| !valid_path(path)) {
            return Err("sourcePath must be a relative source path".into());
        }
        let under: Vec<_> = query
            .under
            .iter()
            .map(|path| path.strip_suffix('/').unwrap_or(path))
            .collect();
        if under.iter().any(|path| !valid_path(path)) {
            return Err("under must be a relative path".into());
        }
        // Kind and directory lists bind as JSON arrays; NULL leaves the filter out.
        let list = |items: &[&str]| (!items.is_empty()).then(|| json!(items).to_string());
        let (kinds, directories) = (list(query.kinds), list(&under));
        let filters = format!(
            "{column} AND s.outcome IN ('ok','partial') AND (?2 IS NULL OR s.path=?2)
            AND (?3 IS NULL OR e.kind IN (SELECT value FROM json_each(?3)))
            AND (?4 IS NULL OR EXISTS (SELECT 1 FROM json_each(?4) u
                WHERE s.path=u.value OR substr(s.path,1,length(u.value)+1)=u.value||'/'))"
        );
        let filter = params![query.value, query.source, kinds, directories];
        let position = if query.after.is_empty() {
            "1"
        } else {
            let stored: bool = self.connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM evidence WHERE id=unhex(?1))",
                [query.after],
                |r| r.get(0),
            )?;
            if !stored {
                return Err("continuation is no longer stored; restart the query".into());
            }
            "(s.path,e.line,e.col,e.id)>(SELECT ps.path,p.line,p.col,p.id FROM evidence p
                JOIN sources ps USING(sid) WHERE p.id=unhex(?5))"
        };
        let sql = format!(
            "SELECT lower(hex(e.id)),e.kind,e.name,e.line,e.col,e.start_byte,e.end_byte,e.target,
                s.path,s.hash,s.provider,s.observed_at,CASE WHEN c.id IS NULL THEN NULL ELSE lower(hex(c.id)) END,c.kind,c.name,c.line
            FROM evidence e JOIN sources s USING(sid) LEFT JOIN evidence c ON c.id=e.container
            WHERE {filters} AND {position} ORDER BY s.path,e.line,e.col,e.id LIMIT ?6"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let mut sources = serde_json::Map::new();
        let mut results = Vec::new();
        let mut rows = statement.query(params![
            query.value,
            query.source,
            kinds,
            directories,
            query.after,
            (query.limit + 1) as i64
        ])?;
        while let Some(r) = rows.next()? {
            let path: String = r.get(8)?;
            if !sources.contains_key(&path) {
                sources.insert(
                    path.clone(),
                    json!({"hash":r.get::<_, String>(9)?,"provider":r.get::<_, String>(10)?,
                        "observedAt":r.get::<_, String>(11)?}),
                );
            }
            let kind: String = r.get(1)?;
            let mut row = json!({"id":r.get::<_, String>(0)?,"path":path,"basis":craft_engine::basis(&kind),
                "kind":kind,"name":r.get::<_, String>(2)?,"line":r.get::<_, i64>(3)?,"column":r.get::<_, i64>(4)?,
                "startByte":r.get::<_, i64>(5)?,"endByte":r.get::<_, i64>(6)?});
            if let Some(target) = r.get::<_, Option<String>>(7)? {
                row["target"] = json!(target);
            }
            if let Some(container) = r.get::<_, Option<String>>(12)? {
                row["container"] = json!({"id":container,"kind":r.get::<_, String>(13)?,
                    "name":r.get::<_, String>(14)?,"line":r.get::<_, i64>(15)?});
            }
            results.push(row);
        }
        drop(rows);
        let more = results.len() > query.limit;
        results.truncate(query.limit);
        // The look-ahead row may have listed a source no returned row cites.
        sources.retain(|path, _| results.iter().any(|row| row["path"] == *path));
        let mut result = json!({"results":results,"sources":sources,
            "continuation":if more { results.last().map(|row| row["id"].clone()) } else { None },
            "sourcePath":query.source,"kind":one(query.kinds),"under":one(&under)});
        if more {
            result["matches"] = self.matches(&filters, filter)?;
        }
        result["coverage"] = self.status()?;
        Ok(result)
    }

    /// Every fact of one provider's extracted sources: of the listed kinds (all when empty),
    /// in the listed sources (all when `None`). Returns the facts and each source's hash,
    /// provider and observation time, for verifying what an answer cites.
    pub fn facts(
        &self,
        provider: &str,
        kinds: &[&str],
        paths: Option<&[String]>,
    ) -> Result<
        (
            Vec<craft_engine::discovery::implementations::Fact>,
            serde_json::Map<String, Value>,
        ),
        Error,
    > {
        let kinds = (!kinds.is_empty()).then(|| json!(kinds).to_string());
        let paths = paths.map(|paths| json!(paths).to_string());
        let mut statement = self.connection.prepare(
            "SELECT s.path,s.hash,s.observed_at,lower(hex(e.id)),e.kind,e.name,e.target,e.line,e.col,
                e.start_byte,e.end_byte,CASE WHEN e.container IS NULL THEN NULL ELSE lower(hex(e.container)) END
            FROM evidence e JOIN sources s USING(sid)
            WHERE s.provider=?1 AND s.outcome IN ('ok','partial')
                AND (?2 IS NULL OR e.kind IN (SELECT value FROM json_each(?2)))
                AND (?3 IS NULL OR s.path IN (SELECT value FROM json_each(?3)))
            ORDER BY s.path,e.start_byte",
        )?;
        let mut rows = statement.query(params![provider, kinds, paths])?;
        let (mut facts, mut sources) = (Vec::new(), serde_json::Map::new());
        while let Some(r) = rows.next()? {
            let path: String = r.get(0)?;
            if !sources.contains_key(&path) {
                sources.insert(
                    path.clone(),
                    json!({"hash":r.get::<_, String>(1)?,"provider":provider,
                        "observedAt":r.get::<_, String>(2)?}),
                );
            }
            facts.push(craft_engine::discovery::implementations::Fact {
                path,
                evidence: craft_engine::Evidence {
                    id: r.get(3)?,
                    kind: r.get(4)?,
                    name: r.get(5)?,
                    target: r.get(6)?,
                    line: r.get::<_, i64>(7)? as usize,
                    column: r.get::<_, i64>(8)? as usize,
                    start_byte: r.get::<_, i64>(9)? as usize,
                    end_byte: r.get::<_, i64>(10)? as usize,
                    container: r.get(11)?,
                },
            });
        }
        Ok((facts, sources))
    }

    /// The paths of one provider's extracted sources holding a fact of these kinds with one of
    /// these names, at most `limit` of them in path order.
    pub fn paths_naming(
        &self,
        provider: &str,
        kinds: &[&str],
        names: &[&str],
        limit: usize,
    ) -> Result<Vec<String>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT DISTINCT s.path FROM evidence e JOIN sources s USING(sid)
            WHERE s.provider=?1 AND s.outcome IN ('ok','partial')
                AND e.kind IN (SELECT value FROM json_each(?2))
                AND e.name IN (SELECT value FROM json_each(?3))
            ORDER BY s.path LIMIT ?4",
        )?;
        let paths = statement
            .query_map(
                params![
                    provider,
                    json!(kinds).to_string(),
                    json!(names).to_string(),
                    limit as i64
                ],
                |r| r.get(0),
            )?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(paths)
    }

    /// Total matches by kind and by directory, for narrowing a truncated query.
    fn matches(&self, filters: &str, filter: impl rusqlite::Params) -> Result<Value, Error> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT s.path,e.kind,count(*) FROM evidence e JOIN sources s USING(sid)
            WHERE {filters} GROUP BY s.path,e.kind ORDER BY s.path"
        ))?;
        let mut rows = statement.query(filter)?;
        let (mut total, mut kinds, mut paths) = (0u64, serde_json::Map::new(), Vec::new());
        while let Some(r) = rows.next()? {
            let (path, kind, count): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let count = count as u64;
            total += count;
            let entry = kinds.entry(kind).or_insert(json!(0));
            *entry = json!(entry.as_u64().unwrap_or(0) + count);
            match paths.last_mut() {
                Some((last, sum)) if *last == path => *sum += count,
                _ => paths.push((path, count)),
            }
        }
        let (under, directories) = craft_engine::directory_counts(&paths, 12);
        Ok(
            json!({"total":total,"kinds":kinds,"sources":paths.len(),"under":under,"directories":directories}),
        )
    }
}

/// A single filter value as given, or null when it is absent or a list.
fn one(items: &[&str]) -> Value {
    match items {
        [item] => json!(item),
        _ => Value::Null,
    }
}

const IMPORT: &str = "(CASE WHEN e.kind LIKE '%:imports-name' THEN e.name=?1 ELSE EXISTS (
    SELECT 1 FROM json_each('[\"\",\".js\",\".mjs\",\".cjs\",\".jsx\",\".ts\",\".mts\",\".cts\",\".tsx\",\".py\"]') x
    WHERE substr(e.target, -length(?1||x.value)) = ?1||x.value
      AND (length(e.target) = length(?1||x.value)
        OR substr(e.target, -length(?1||x.value)-1, 1) IN ('/', '.', ':'))) END)";

/// One evidence lookup: an exact field match, narrowed before pagination.
pub struct Query<'a> {
    pub field: &'a str,
    pub value: &'a str,
    pub after: &'a str,
    pub limit: usize,
    /// One exact source path.
    pub source: Option<&'a str>,
    /// Exact evidence kinds; empty matches every kind.
    pub kinds: &'a [&'a str],
    /// Scopes: a source path or a directory, matched by whole path components; empty matches
    /// every path.
    pub under: &'a [&'a str],
}

impl<'a> Query<'a> {
    pub fn new(field: &'a str, value: &'a str) -> Self {
        Self {
            field,
            value,
            after: "",
            limit: 30,
            source: None,
            kinds: &[],
            under: &[],
        }
    }
}

/// A stored evidence row, without what its ID already fixes: path, provider, kind, name and
/// start byte.
struct Row {
    target: Option<String>,
    line: i64,
    column: i64,
    end_byte: i64,
    container: Option<String>,
}

impl Row {
    fn holds(&self, item: &Evidence) -> bool {
        self.target == item.target
            && self.line == item.line as i64
            && self.column == item.column as i64
            && self.end_byte == item.end_byte as i64
            && self.container == item.container
    }
}

fn has_indexes(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare("SELECT 1 FROM sqlite_master WHERE type='index' AND name='evidence_id'")?
        .exists([])?)
}

/// Whether rows are stored for a source that its next extraction must compare or delete. In a
/// fill nothing can look them up, so the source is stored anew and they are left without one,
/// for [`Store::index`] to delete all at once.
fn stored_rows(
    connection: &Connection,
    indexed: bool,
    path: &str,
    provider: &str,
) -> Result<bool, Error> {
    let stored = connection
        .prepare_cached("SELECT 1 FROM sources WHERE path=?1 AND provider=?2 AND records>0")?
        .exists(params![path, provider])?;
    if stored && !indexed {
        connection
            .prepare_cached("DELETE FROM sources WHERE path=?1 AND provider=?2")?
            .execute(params![path, provider])?;
    }
    Ok(stored && indexed)
}

/// The rows stored for a source, by hex ID.
fn stored(connection: &Connection, sid: i64) -> Result<HashMap<String, Row>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT lower(hex(id)),target,line,col,end_byte,
            CASE WHEN container IS NOT NULL THEN lower(hex(container)) END
            FROM evidence WHERE sid=?1",
    )?;
    let rows = statement.query_map([sid], |r| {
        Ok((
            r.get(0)?,
            Row {
                target: r.get(1)?,
                line: r.get(2)?,
                column: r.get(3)?,
                end_byte: r.get(4)?,
                container: r.get(5)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether the store writes through a write-ahead log. A log appends each commit to one file
/// and syncs only at checkpoints: no journal file created and deleted with a full sync per
/// commit, which made Windows store writes twenty times slower than Linux on the same CPU.
/// The evidence is derived, so a commit lost to a power failure is only re-extracted by the
/// next refresh. A filesystem that cannot keep the log's shared memory (some network shares
/// and mounts) refuses the switch; the store then keeps the rollback journal with full syncs.
fn write_ahead(connection: &Connection) -> Result<bool, Error> {
    let mode = connection
        .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))
        .unwrap_or_default();
    let logged = mode.eq_ignore_ascii_case("wal");
    if logged {
        connection.pragma_update(None, "synchronous", "NORMAL")?;
    }
    Ok(logged)
}

#[cfg(test)]
mod tests;
