//! The snapshot archive: chains and their baseline vols, in SQLite. The
//! trade journal ([`crate::journal`]) shares the file and its migrations.
//!
//! IV history only accumulates from the day recording starts
//! (docs/DESIGN.md section 10), so every archived chain keeps exactly what
//! was quoted: decimals as text, so they read back equal; vols as SQLite
//! REAL, which is an IEEE double, so they read back bitwise; and times as
//! integer nanoseconds since the Unix epoch.
//!
//! The schema version is SQLite's `user_version`. Each migration runs in
//! its own transaction together with the version bump, so a file is always
//! at one version or the next, never between.

use std::path::Path;
use std::str::FromStr;

use rusqlite::{Connection, OptionalExtension, params};
use vega_analytics::baseline::{AtmIv, Baseline, Rates};
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Deliverable, ExerciseStyle, Expiry, Multiplier,
    NaiveDate, Price, Quote, Right, Stat, Strike, Symbol, Timestamp, market_date,
};

/// The schema this build reads and writes.
pub const SCHEMA_VERSION: i64 = 8;

/// Migration `n` (from 1) takes a file from version `n − 1` to `n`.
const MIGRATIONS: &[&str] = &[
    // 1: snapshots, their expiries and quotes, and the archive job's runs.
    "CREATE TABLE snapshots (
        id INTEGER PRIMARY KEY,
        underlying TEXT NOT NULL,
        as_of_ns INTEGER NOT NULL,
        market_date TEXT NOT NULL,
        spot TEXT NOT NULL,
        rate REAL NOT NULL,
        carry_yield REAL NOT NULL,
        iv30 REAL,
        iv30_reason TEXT,
        UNIQUE (underlying, as_of_ns),
        CHECK ((iv30 IS NULL) <> (iv30_reason IS NULL))
    );
    CREATE INDEX snapshots_by_day ON snapshots (underlying, market_date);
    CREATE TABLE expiries (
        snapshot_id INTEGER NOT NULL REFERENCES snapshots (id),
        expiry TEXT NOT NULL,
        days INTEGER NOT NULL,
        atm_forward REAL,
        atm_iv REAL,
        atm_iv_reason TEXT,
        PRIMARY KEY (snapshot_id, expiry),
        CHECK ((atm_iv IS NULL) = (atm_forward IS NULL)),
        CHECK ((atm_iv IS NULL) <> (atm_iv_reason IS NULL))
    ) WITHOUT ROWID;
    CREATE TABLE quotes (
        snapshot_id INTEGER NOT NULL REFERENCES snapshots (id),
        expiry TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('call', 'put')),
        strike TEXT NOT NULL,
        style TEXT NOT NULL CHECK (style IN ('american', 'european')),
        multiplier INTEGER NOT NULL,
        deliverable TEXT NOT NULL CHECK (deliverable IN ('standard', 'non_standard')),
        bid TEXT NOT NULL,
        ask TEXT NOT NULL,
        quoted_at_ns INTEGER NOT NULL,
        PRIMARY KEY (snapshot_id, expiry, kind, strike)
    ) WITHOUT ROWID;
    CREATE TABLE archive_runs (
        underlying TEXT NOT NULL,
        day TEXT NOT NULL,
        ran_at_ns INTEGER NOT NULL,
        outcome TEXT NOT NULL,
        PRIMARY KEY (underlying, day)
    ) WITHOUT ROWID;",
    // 2: the trade journal (plan unit M4-05, `crate::journal`).
    "CREATE TABLE journal_strategies (
        id INTEGER PRIMARY KEY,
        underlying TEXT NOT NULL,
        created_at_ns INTEGER NOT NULL,
        origin TEXT NOT NULL CHECK (origin IN ('order', 'manual'))
    );
    CREATE TABLE journal_orders (
        broker_id TEXT PRIMARY KEY,
        client_order_id TEXT NOT NULL UNIQUE,
        underlying TEXT NOT NULL,
        quantity INTEGER NOT NULL,
        limit_price TEXT NOT NULL,
        submitted_at_ns INTEGER NOT NULL,
        replaces TEXT,
        strategy_id INTEGER REFERENCES journal_strategies (id),
        analysis BLOB
    ) WITHOUT ROWID;
    CREATE TABLE journal_order_legs (
        broker_id TEXT NOT NULL REFERENCES journal_orders (broker_id),
        leg INTEGER NOT NULL,
        instrument TEXT NOT NULL,
        side TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
        intent TEXT NOT NULL CHECK (intent IN ('open', 'close')),
        ratio INTEGER NOT NULL CHECK (ratio > 0),
        PRIMARY KEY (broker_id, leg)
    ) WITHOUT ROWID;
    CREATE TABLE journal_executions (
        execution_id TEXT PRIMARY KEY,
        broker_id TEXT NOT NULL REFERENCES journal_orders (broker_id),
        units TEXT NOT NULL,
        price TEXT NOT NULL,
        at_ns INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE journal_lots (
        id INTEGER PRIMARY KEY,
        execution_id TEXT NOT NULL REFERENCES journal_executions (execution_id),
        leg INTEGER NOT NULL,
        instrument TEXT NOT NULL,
        quantity INTEGER NOT NULL CHECK (quantity <> 0),
        strategy_id INTEGER REFERENCES journal_strategies (id),
        UNIQUE (execution_id, leg)
    );
    CREATE INDEX journal_lots_by_strategy ON journal_lots (strategy_id);",
    // 3: no fill is lost (plan unit M7-02). An order is recorded before it
    // is sent, so it is known by its client order id and its broker id
    // comes later; it keeps its state, so the ones still open can be read
    // again; an execution says whether the trade stream reported it or a
    // reread of the order found it; and a fill of an order not yet known
    // waits in `journal_parked`. The key changes, so the four tables are
    // rebuilt, children first. Orders already there are taken as working:
    // the first reread settles them.
    "CREATE TEMP TABLE m3_orders AS SELECT * FROM journal_orders;
    CREATE TEMP TABLE m3_legs AS SELECT * FROM journal_order_legs;
    CREATE TEMP TABLE m3_executions AS SELECT * FROM journal_executions;
    CREATE TEMP TABLE m3_lots AS SELECT * FROM journal_lots;
    DROP TABLE journal_lots;
    DROP TABLE journal_executions;
    DROP TABLE journal_order_legs;
    DROP TABLE journal_orders;
    CREATE TABLE journal_orders (
        client_order_id TEXT PRIMARY KEY,
        broker_id TEXT UNIQUE,
        underlying TEXT NOT NULL,
        quantity INTEGER NOT NULL,
        limit_price TEXT NOT NULL,
        submitted_at_ns INTEGER NOT NULL,
        replaces TEXT,
        strategy_id INTEGER REFERENCES journal_strategies (id),
        analysis BLOB,
        state TEXT NOT NULL CHECK (state IN ('pending', 'unsent', 'working',
            'partially_filled', 'filled', 'canceled', 'expired', 'rejected', 'replaced')),
        detail TEXT
    ) WITHOUT ROWID;
    CREATE TABLE journal_order_legs (
        client_order_id TEXT NOT NULL REFERENCES journal_orders (client_order_id),
        leg INTEGER NOT NULL,
        instrument TEXT NOT NULL,
        side TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
        intent TEXT NOT NULL CHECK (intent IN ('open', 'close')),
        ratio INTEGER NOT NULL CHECK (ratio > 0),
        PRIMARY KEY (client_order_id, leg)
    ) WITHOUT ROWID;
    CREATE TABLE journal_executions (
        execution_id TEXT PRIMARY KEY,
        client_order_id TEXT NOT NULL REFERENCES journal_orders (client_order_id),
        units INTEGER NOT NULL CHECK (units > 0),
        price TEXT NOT NULL,
        at_ns INTEGER NOT NULL,
        source TEXT NOT NULL CHECK (source IN ('stream', 'reread'))
    ) WITHOUT ROWID;
    CREATE TABLE journal_lots (
        id INTEGER PRIMARY KEY,
        execution_id TEXT NOT NULL REFERENCES journal_executions (execution_id),
        leg INTEGER NOT NULL,
        instrument TEXT NOT NULL,
        quantity INTEGER NOT NULL CHECK (quantity <> 0),
        strategy_id INTEGER REFERENCES journal_strategies (id),
        UNIQUE (execution_id, leg)
    );
    CREATE TABLE journal_parked (
        execution_id TEXT PRIMARY KEY,
        broker_id TEXT NOT NULL,
        client_order_id TEXT NOT NULL,
        units INTEGER NOT NULL CHECK (units > 0),
        price TEXT NOT NULL,
        at_ns INTEGER NOT NULL
    ) WITHOUT ROWID;
    INSERT INTO journal_orders (client_order_id, broker_id, underlying, quantity,
        limit_price, submitted_at_ns, replaces, strategy_id, analysis, state)
        SELECT client_order_id, broker_id, underlying, quantity, limit_price,
            submitted_at_ns, replaces, strategy_id, analysis, 'working' FROM m3_orders;
    INSERT INTO journal_order_legs (client_order_id, leg, instrument, side, intent, ratio)
        SELECT o.client_order_id, l.leg, l.instrument, l.side, l.intent, l.ratio
        FROM m3_legs l JOIN m3_orders o USING (broker_id);
    INSERT INTO journal_executions (execution_id, client_order_id, units, price, at_ns, source)
        SELECT e.execution_id, o.client_order_id, CAST(e.units AS INTEGER), e.price, e.at_ns,
            'stream' FROM m3_executions e JOIN m3_orders o USING (broker_id);
    INSERT INTO journal_lots (id, execution_id, leg, instrument, quantity, strategy_id)
        SELECT id, execution_id, leg, instrument, quantity, strategy_id FROM m3_lots;
    DROP TABLE m3_lots;
    DROP TABLE m3_executions;
    DROP TABLE m3_legs;
    DROP TABLE m3_orders;
    CREATE INDEX journal_lots_by_strategy ON journal_lots (strategy_id);
    CREATE INDEX journal_parked_by_order ON journal_parked (broker_id);",
    // 4: which method produced a snapshot's implied vols (plan unit M8-02,
    // `vega_analytics::baseline`). Rows already there were made by the
    // first: quotes around an assumed forward.
    "ALTER TABLE snapshots ADD COLUMN iv_method INTEGER NOT NULL DEFAULT 1;",
    // 5: the bar cache (plan unit M10-02, `crate::bars`): daily bars as
    // traded, the splits to adjust them by, and the day each underlying's
    // bars were last asked up to.
    "CREATE TABLE bars (
        symbol TEXT NOT NULL,
        day TEXT NOT NULL,
        open TEXT NOT NULL,
        high TEXT NOT NULL,
        low TEXT NOT NULL,
        close TEXT NOT NULL,
        volume TEXT NOT NULL,
        PRIMARY KEY (symbol, day)
    ) WITHOUT ROWID;
    CREATE TABLE splits (
        symbol TEXT NOT NULL,
        ex_date TEXT NOT NULL,
        old_rate TEXT NOT NULL,
        new_rate TEXT NOT NULL,
        PRIMARY KEY (symbol, ex_date)
    ) WITHOUT ROWID;
    CREATE TABLE bar_fetches (
        symbol TEXT PRIMARY KEY,
        through TEXT NOT NULL
    ) WITHOUT ROWID;",
    // 6: what each leg of a fill traded at (plan unit M10-03). A lot's
    // price is its own leg's, per share; null where the broker gave only
    // the order's net price, which cannot be split between legs. A
    // single-leg order's net price is its leg's, so those are filled in.
    // A parked fill keeps its legs' prices as JSON until its order is known.
    "ALTER TABLE journal_lots ADD COLUMN price TEXT;
    ALTER TABLE journal_parked ADD COLUMN leg_prices TEXT;
    UPDATE journal_lots SET price = (
        SELECT ltrim(e.price, '-') FROM journal_executions e
        WHERE e.execution_id = journal_lots.execution_id)
    WHERE (
        SELECT COUNT(*) FROM journal_order_legs g
            JOIN journal_executions e USING (client_order_id)
        WHERE e.execution_id = journal_lots.execution_id) = 1;",
    // 7: account activities (plan unit M10-04). An assignment, exercise or
    // expiry is no order's fill, so a lot now comes from an execution or
    // from an activity, one or the other; the column that said it always
    // had an execution cannot be relaxed in place, so the table is rebuilt.
    // `journal_activities` is every activity applied, by Alpaca's id, which
    // is what keeps one from being applied twice. `journal_activity_polls`
    // is one row: when the activities were last read.
    "CREATE TABLE journal_activities (
        activity_id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('assignment', 'exercise', 'expiry', 'share_trade')),
        day TEXT NOT NULL,
        symbol TEXT NOT NULL,
        quantity TEXT NOT NULL,
        applied_at_ns INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TEMP TABLE m7_lots AS
        SELECT id, execution_id, leg, instrument, quantity, strategy_id, price FROM journal_lots;
    DROP TABLE journal_lots;
    CREATE TABLE journal_lots (
        id INTEGER PRIMARY KEY,
        execution_id TEXT REFERENCES journal_executions (execution_id),
        activity_id TEXT REFERENCES journal_activities (activity_id),
        leg INTEGER NOT NULL,
        instrument TEXT NOT NULL,
        quantity INTEGER NOT NULL CHECK (quantity <> 0),
        strategy_id INTEGER REFERENCES journal_strategies (id),
        price TEXT,
        CHECK ((execution_id IS NULL) <> (activity_id IS NULL)),
        UNIQUE (execution_id, leg),
        UNIQUE (activity_id, leg)
    );
    INSERT INTO journal_lots (id, execution_id, leg, instrument, quantity, strategy_id, price)
        SELECT id, execution_id, leg, instrument, quantity, strategy_id, price FROM m7_lots;
    DROP TABLE m7_lots;
    CREATE INDEX journal_lots_by_strategy ON journal_lots (strategy_id);
    CREATE TABLE journal_activity_polls (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        at_ns INTEGER NOT NULL
    );",
    // 8: a strategy's own profit target and loss limit, as profit and loss
    // in dollars (M10-08). Null where none is set.
    "ALTER TABLE journal_strategies ADD COLUMN profit_target REAL;
    ALTER TABLE journal_strategies ADD COLUMN loss_limit REAL;",
];

/// Why the archive could not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The file was written by a newer build; this one will not touch it.
    #[error("the archive is at schema version {found}, newer than this build's {SCHEMA_VERSION}")]
    NewerSchema { found: i64 },
    /// A stored value that no longer parses.
    #[error("archived {field} `{value}` is not valid")]
    Corrupt { field: &'static str, value: String },
    /// A time outside 1677 to 2262, which nanoseconds cannot hold.
    #[error("{0} cannot be stored in nanoseconds")]
    TimeOutOfRange(Timestamp),
    /// Baseline figures that do not belong to the chain they came with.
    #[error("the figures' expiries are not the chain's")]
    FiguresMismatch,
}

/// What archiving one chain did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Archived {
    Inserted,
    /// A chain for the same underlying and as-of time is already held;
    /// nothing was written.
    AlreadyArchived,
}

/// One expiry's archived ATM vol.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchivedExpiry {
    pub expiry: Expiry,
    pub days: i64,
    pub atm_iv: Stat<AtmIv>,
}

/// An archived chain with the figures recorded beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchivedSnapshot {
    pub chain: ChainSnapshot,
    pub rates: Rates,
    pub iv30: Stat<f64>,
    /// The method that produced the vols: `vega_analytics::baseline`'s
    /// `IV_METHOD_QUOTES` or `IV_METHOD_MODEL`.
    pub iv_method: u8,
    pub expiries: Vec<ArchivedExpiry>,
}

/// The archive, on one SQLite file.
#[derive(Debug)]
pub struct Archive {
    conn: Connection,
}

pub(crate) fn nanos(at: Timestamp) -> Result<i64, StoreError> {
    at.timestamp_nanos_opt()
        .ok_or(StoreError::TimeOutOfRange(at))
}

fn corrupt(field: &'static str, value: impl ToString) -> StoreError {
    StoreError::Corrupt {
        field,
        value: value.to_string(),
    }
}

fn parse<T: FromStr>(field: &'static str, text: &str) -> Result<T, StoreError> {
    text.parse().map_err(|_| corrupt(field, text))
}

fn right_text(right: Right) -> &'static str {
    match right {
        Right::Call => "call",
        Right::Put => "put",
    }
}

/// A figure and why it is missing, as two nullable columns.
fn split<T: Copy>(stat: &Stat<T>) -> (Option<T>, Option<&str>) {
    match stat {
        Stat::Value(value) => (Some(*value), None),
        Stat::Unavailable(reason) => (None, Some(reason.code())),
    }
}

fn join<T>(
    value: Option<T>,
    reason: Option<String>,
    field: &'static str,
) -> Result<Stat<T>, StoreError> {
    match (value, reason) {
        (Some(value), None) => Ok(Stat::Value(value)),
        (None, Some(reason)) => Ok(Stat::unavailable(reason)),
        _ => Err(corrupt(field, "a value and a reason together, or neither")),
    }
}

impl Archive {
    /// Opens the archive at `path`, creating the file if needed, and
    /// migrates it to [`SCHEMA_VERSION`].
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Ok(Self {
            conn: open_connection(path)?,
        })
    }

    /// The file's schema version.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// Archives `chain` with `figures`, its baseline computed with
    /// `rates`, in one transaction: all of it is written, or none.
    pub fn archive(
        &mut self,
        chain: &ChainSnapshot,
        figures: &Baseline,
        rates: Rates,
    ) -> Result<Archived, StoreError> {
        if !figures
            .expiries
            .iter()
            .map(|e| e.expiry)
            .eq(chain.expiries())
        {
            return Err(StoreError::FiguresMismatch);
        }
        let tx = self.conn.transaction()?;
        let (iv30, iv30_reason) = split(&figures.iv30);
        let inserted = tx.execute(
            "INSERT INTO snapshots
                (underlying, as_of_ns, market_date, spot, rate, carry_yield, iv30, iv30_reason,
                 iv_method)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (underlying, as_of_ns) DO NOTHING",
            params![
                chain.underlying().to_string(),
                nanos(chain.as_of())?,
                market_date(chain.as_of()).to_string(),
                chain.spot().value().to_string(),
                rates.rate,
                rates.carry_yield,
                iv30,
                iv30_reason,
                figures.iv_method,
            ],
        )?;
        if inserted == 0 {
            // Dropping the transaction rolls it back; nothing was written.
            return Ok(Archived::AlreadyArchived);
        }
        let id = tx.last_insert_rowid();

        {
            let mut expiry = tx.prepare(
                "INSERT INTO expiries
                    (snapshot_id, expiry, days, atm_forward, atm_iv, atm_iv_reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for e in &figures.expiries {
                let (atm, reason) = split(&e.atm_iv);
                expiry.execute(params![
                    id,
                    e.expiry.to_string(),
                    e.days,
                    atm.map(|a| a.forward),
                    atm.map(|a| a.vol),
                    reason,
                ])?;
            }

            let mut quote = tx.prepare(
                "INSERT INTO quotes
                    (snapshot_id, expiry, kind, strike, style, multiplier, deliverable,
                     bid, ask, quoted_at_ns)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for slice in chain.slices() {
                for side in [slice.calls(), slice.puts()] {
                    for row in side.rows() {
                        let c = row.contract;
                        quote.execute(params![
                            id,
                            c.expiry.to_string(),
                            right_text(c.right),
                            c.strike.value().to_string(),
                            match c.style {
                                ExerciseStyle::American => "american",
                                ExerciseStyle::European => "european",
                            },
                            c.multiplier.get(),
                            match c.deliverable {
                                Deliverable::Standard => "standard",
                                Deliverable::NonStandard => "non_standard",
                            },
                            row.quote.bid().value().to_string(),
                            row.quote.ask().value().to_string(),
                            nanos(row.quote.at())?,
                        ])?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(Archived::Inserted)
    }

    /// The chain archived for `underlying` at `as_of`, if any.
    pub fn read(
        &self,
        underlying: &Symbol,
        as_of: Timestamp,
    ) -> Result<Option<ArchivedSnapshot>, StoreError> {
        let head = self
            .conn
            .query_row(
                "SELECT id, spot, rate, carry_yield, iv30, iv30_reason, iv_method
                 FROM snapshots WHERE underlying = ?1 AND as_of_ns = ?2",
                params![underlying.to_string(), nanos(as_of)?],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, f64>(2)?,
                        row.get::<_, f64>(3)?,
                        row.get::<_, Option<f64>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, u8>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, spot, rate, carry_yield, iv30, iv30_reason, iv_method)) = head else {
            return Ok(None);
        };
        let spot =
            Price::new(parse::<Decimal>("spot", &spot)?).map_err(|_| corrupt("spot", &spot))?;

        let mut expiries = Vec::new();
        let mut stmt = self.conn.prepare(
            "SELECT expiry, days, atm_forward, atm_iv, atm_iv_reason
             FROM expiries WHERE snapshot_id = ?1 ORDER BY expiry",
        )?;
        let mut rows = stmt.query(params![id])?;
        while let Some(row) = rows.next()? {
            let expiry: String = row.get(0)?;
            let forward: Option<f64> = row.get(2)?;
            let vol: Option<f64> = row.get(3)?;
            let atm = forward
                .zip(vol)
                .map(|(forward, vol)| AtmIv { forward, vol });
            expiries.push(ArchivedExpiry {
                expiry: Expiry::new(parse("expiry", &expiry)?),
                days: row.get(1)?,
                atm_iv: join(atm, row.get(4)?, "atm_iv")?,
            });
        }

        let mut entries = Vec::new();
        let mut stmt = self.conn.prepare(
            "SELECT expiry, kind, strike, style, multiplier, deliverable, bid, ask, quoted_at_ns
             FROM quotes WHERE snapshot_id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        while let Some(row) = rows.next()? {
            let text = |i: usize| row.get::<_, String>(i);
            let (expiry, kind, strike, style) = (text(0)?, text(1)?, text(2)?, text(3)?);
            let (deliverable, bid, ask) = (text(5)?, text(6)?, text(7)?);
            let multiplier: u32 = row.get(4)?;
            let contract = Contract {
                underlying: underlying.clone(),
                expiry: Expiry::new(parse("expiry", &expiry)?),
                strike: Strike::parse(&strike).map_err(|_| corrupt("strike", &strike))?,
                right: match kind.as_str() {
                    "call" => Right::Call,
                    "put" => Right::Put,
                    _ => return Err(corrupt("kind", kind)),
                },
                style: match style.as_str() {
                    "american" => ExerciseStyle::American,
                    "european" => ExerciseStyle::European,
                    _ => return Err(corrupt("style", style)),
                },
                multiplier: Multiplier::new(multiplier)
                    .map_err(|_| corrupt("multiplier", multiplier))?,
                deliverable: match deliverable.as_str() {
                    "standard" => Deliverable::Standard,
                    "non_standard" => Deliverable::NonStandard,
                    _ => return Err(corrupt("deliverable", deliverable)),
                },
            };
            let quote = Quote::new(
                parse("bid", &bid)?,
                parse("ask", &ask)?,
                Timestamp::from_timestamp_nanos(row.get(8)?),
            )
            .map_err(|_| corrupt("quote", format!("{bid} / {ask}")))?;
            entries.push(ChainEntry { contract, quote });
        }

        let chain = ChainSnapshot::new(underlying.clone(), as_of, spot, entries)
            .map_err(|e| corrupt("chain", e))?;
        Ok(Some(ArchivedSnapshot {
            chain,
            rates: Rates { rate, carry_yield },
            iv30: join(iv30, iv30_reason, "iv30")?,
            iv_method,
            expiries,
        }))
    }

    /// One 30-day ATM IV per New York day with a chain archived by
    /// `iv_method`, days ascending: from that day's latest such chain that
    /// has one, or `None` when none of them has one. Chains archived by
    /// another method are left out altogether: their vols are not
    /// comparable.
    pub fn atm_iv_series(
        &self,
        underlying: &Symbol,
        iv_method: u8,
    ) -> Result<Vec<(NaiveDate, Option<f64>)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT day.market_date,
                    (SELECT s.iv30 FROM snapshots s
                     WHERE s.underlying = ?1 AND s.market_date = day.market_date
                       AND s.iv_method = ?2 AND s.iv30 IS NOT NULL
                     ORDER BY s.as_of_ns DESC LIMIT 1)
             FROM (SELECT DISTINCT market_date FROM snapshots
                   WHERE underlying = ?1 AND iv_method = ?2) AS day
             ORDER BY day.market_date",
        )?;
        let mut rows = stmt.query(params![underlying.to_string(), iv_method])?;
        let mut series = Vec::new();
        while let Some(row) = rows.next()? {
            let date: String = row.get(0)?;
            series.push((parse("market_date", &date)?, row.get(1)?));
        }
        Ok(series)
    }

    /// The last New York day the archive job ran for `underlying`.
    pub fn last_run(&self, underlying: &Symbol) -> Result<Option<NaiveDate>, StoreError> {
        let day: Option<String> = self.conn.query_row(
            "SELECT max(day) FROM archive_runs WHERE underlying = ?1",
            params![underlying.to_string()],
            |row| row.get(0),
        )?;
        day.map(|d| parse("day", &d)).transpose()
    }

    /// Records that the job ran for `underlying` on `day`.
    pub fn record_run(
        &self,
        underlying: &Symbol,
        day: NaiveDate,
        ran_at: Timestamp,
        outcome: Archived,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO archive_runs (underlying, day, ran_at_ns, outcome)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                underlying.to_string(),
                day.to_string(),
                nanos(ran_at)?,
                match outcome {
                    Archived::Inserted => "inserted",
                    Archived::AlreadyArchived => "already_archived",
                },
            ],
        )?;
        Ok(())
    }

    /// Every day the job has run for `underlying`, ascending.
    pub fn runs(&self, underlying: &Symbol) -> Result<Vec<NaiveDate>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT day FROM archive_runs WHERE underlying = ?1 ORDER BY day")?;
        let mut rows = stmt.query(params![underlying.to_string()])?;
        let mut days = Vec::new();
        while let Some(row) = rows.next()? {
            let day: String = row.get(0)?;
            days.push(parse("day", &day)?);
        }
        Ok(days)
    }
}

/// A connection to the database at `path`, created if needed, migrated to
/// [`SCHEMA_VERSION`], with foreign keys enforced. The archive and the
/// journal share the file and its schema.
pub(crate) fn open_connection(path: &Path) -> Result<Connection, StoreError> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Brings `conn` to [`SCHEMA_VERSION`]. A file already there is untouched.
fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let found: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema { found });
    }
    let done = usize::try_from(found).map_err(|_| StoreError::NewerSchema { found })?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(done) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}
