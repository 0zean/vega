//! The risk-free rate table behind the live market model (docs/DESIGN.md
//! section 6; plan unit M8-01).
//!
//! The rates are yours to keep: a small JSON file, `rates.json`, in the
//! app's config folder, with the date it was last brought up to date and a
//! continuously compounded rate for each tenor in calendar days:
//!
//! ```json
//! { "as_of": "2026-12-02", "rates": [{ "days": 30, "rate": 0.04 }] }
//! ```
//!
//! Without that file, the table last read from FRED, `rates.fred.json`
//! beside it, is used (plan unit M8-07): the app writes that one itself,
//! when a FRED key is saved, at start-up once the file is more than a day
//! old and whenever Settings asks. Your own file always comes first.
//!
//! With neither, or with files that cannot be read, the table built into
//! the app is used instead and every figure that rests on it says the rate
//! is assumed. A table more than [`STALE_AFTER_DAYS`] days old is used all
//! the same, and flagged.

use std::path::Path;

use serde::Deserialize;
use vega_analytics::baseline::Rates;
use vega_analytics::multi_expiry::RateCurve;
use vega_app::ports::{Clock, SecretStore};
use vega_app::rates::{FetchedRates, FredKey, RateSource};
use vega_domain::{Expiry, NaiveDate, TimeDelta, Timestamp, market_date};

use crate::commands::Shell;

/// The table used when there is no `rates.json`: committed with the app.
pub const DEFAULT: &str = include_str!("../rates.default.json");

/// The file's name in the app's config folder.
pub const FILE: &str = "rates.json";

/// The table the app keeps from FRED, beside [`FILE`].
pub const FRED_FILE: &str = "rates.fred.json";

/// How long after a fetch from FRED the next start-up fetches again.
/// Treasury yields are published once a business day.
pub fn fetch_after() -> TimeDelta {
    TimeDelta::days(1)
}

/// How old a table may be before it is flagged.
pub const STALE_AFTER_DAYS: i64 = 90;

/// The tenor the single rate of a baseline is read at, until each expiry's
/// figures use the rate at its own tenor (M8-02).
const BASELINE_TENOR_DAYS: f64 = 30.0;

/// Where the table in use came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `rates.json`, as you keep it.
    File,
    /// `rates.fred.json`: Treasury yields as last read from FRED.
    Fred,
    /// The built-in table, and why the file was not used.
    BuiltIn { why: String },
}

/// The rate table in use.
#[derive(Debug, Clone, PartialEq)]
pub struct RateTable {
    /// The day the table says its rates are for.
    pub as_of: NaiveDate,
    pub curve: RateCurve,
    pub source: Source,
}

#[derive(Deserialize)]
struct File {
    as_of: NaiveDate,
    rates: Vec<Point>,
    /// When the app fetched it: only in the table it writes itself.
    #[serde(default)]
    fetched_at: Option<Timestamp>,
}

#[derive(Deserialize)]
struct Point {
    days: u32,
    rate: f64,
}

/// The date and curve a table file states, or why it cannot be used.
pub fn parse(text: &str) -> Result<(NaiveDate, RateCurve), String> {
    let file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(wild) = file
        .rates
        .iter()
        .find(|p| !(-0.05..=0.25).contains(&p.rate))
    {
        return Err(format!(
            "the rate at {} days is {}, which is not a rate as a fraction (4% is 0.04)",
            wild.days, wild.rate
        ));
    }
    let curve =
        RateCurve::new(file.rates.iter().map(|p| (p.days, p.rate))).map_err(|e| e.to_string())?;
    Ok((file.as_of, curve))
}

/// The table in the file at `path`: `None` when there is no such file, and
/// why when there is one that cannot be used.
fn read(path: &Path) -> Result<Option<(NaiveDate, RateCurve)>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} could not be read: {e}", path.display())),
    };
    parse(&text)
        .map(Some)
        .map_err(|why| format!("{} is not a rate table: {why}", path.display()))
}

/// When the table in `dir` was last fetched from FRED, if it ever was.
pub fn fetched_at(dir: &Path) -> Option<Timestamp> {
    let text = std::fs::read_to_string(dir.join(FRED_FILE)).ok()?;
    serde_json::from_str::<File>(&text).ok()?.fetched_at
}

/// Whether a start-up at `now` fetches: there is no table from FRED in
/// `dir`, or it was fetched more than [`fetch_after`] ago.
pub fn fetch_due(dir: &Path, now: Timestamp) -> bool {
    fetched_at(dir).is_none_or(|at| now - at > fetch_after())
}

/// Writes `fetched` to `dir` as the table from FRED, fetched at `now`. A
/// table that would not be read back is not written.
fn write_fred(dir: &Path, fetched: &FetchedRates, now: Timestamp) -> Result<(), String> {
    let rates: Vec<serde_json::Value> = fetched
        .rates
        .iter()
        .map(|&(days, rate)| serde_json::json!({ "days": days, "rate": rate }))
        .collect();
    let text = serde_json::to_string_pretty(&serde_json::json!({
        "as_of": fetched.as_of,
        "fetched_at": now,
        "note": "Written by Vega from FRED's Treasury constant-maturity yields, as continuously compounded rates. It is replaced at each fetch: keep rates of your own in rates.json, which comes first.",
        "rates": rates,
    }))
    .map_err(|e| e.to_string())?;
    parse(&text)?;
    let path = dir.join(FRED_FILE);
    let failed = |e: std::io::Error| format!("{} could not be written: {e}", path.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    // Whole or not at all: a half-written table is never left in place.
    let partial = dir.join(format!("{FRED_FILE}.part"));
    std::fs::write(&partial, text + "\n").map_err(failed)?;
    std::fs::rename(&partial, &path).map_err(failed)
}

/// Brings the table in `dir` up to date from `source`, and has the shell
/// use what `dir` now holds. A failure of any kind writes nothing and
/// leaves the table in use as it was; the shell keeps why, for Settings.
pub async fn update<K: Clock, A>(
    shell: &Shell<K, A>,
    dir: &Path,
    source: &impl RateSource,
) -> Result<(), String> {
    let outcome = match source.latest_yields().await {
        Err(e) => Err(e.message),
        Ok(yields) => vega_app::rates::table(&yields)
            .and_then(|fetched| write_fred(dir, &fetched, shell.clock().now())),
    };
    match &outcome {
        Ok(()) => {
            shell.replace_rates(RateTable::load(dir));
            shell.note_rates_problem(None);
        }
        Err(why) => shell.note_rates_problem(Some(why.clone())),
    }
    outcome
}

/// What a start-up did about the rates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Startup {
    /// No FRED key is saved: nothing was asked of anyone.
    NoKey,
    /// The table from FRED is less than a day old.
    Fresh,
    Updated,
    /// Not updated, and why. The table in use stands.
    Failed(String),
}

/// The start-up's one look at FRED: a fetch when a key is saved and the
/// table from FRED is missing or more than a day old. `connect` turns the
/// key into a source and is called only when there is something to fetch.
pub async fn startup<K: Clock, A, S: RateSource>(
    shell: &Shell<K, A>,
    store: &impl SecretStore,
    dir: &Path,
    connect: impl FnOnce(&FredKey) -> Result<S, String>,
) -> Startup {
    let key = match FredKey::load(store) {
        Ok(Some(key)) => key,
        Ok(None) => return Startup::NoKey,
        Err(e) => {
            let why = format!("the FRED key could not be read: {}", e.message);
            shell.note_rates_problem(Some(why.clone()));
            return Startup::Failed(why);
        }
    };
    if !fetch_due(dir, shell.clock().now()) {
        return Startup::Fresh;
    }
    let source = match connect(&key) {
        Ok(source) => source,
        Err(why) => {
            shell.note_rates_problem(Some(why.clone()));
            return Startup::Failed(why);
        }
    };
    match update(shell, dir, &source).await {
        Ok(()) => Startup::Updated,
        Err(why) => Startup::Failed(why),
    }
}

impl RateTable {
    /// The built-in table, used because of `why`.
    pub fn built_in(why: impl Into<String>) -> Self {
        let (as_of, curve) = parse(DEFAULT).expect("the committed default table is valid");
        Self {
            as_of,
            curve,
            source: Source::BuiltIn { why: why.into() },
        }
    }

    /// The table in `dir`: your own `rates.json`, or else the one last
    /// read from FRED, or else the built-in one, with why neither file was
    /// used. A file of yours that cannot be used is the reason given, even
    /// when FRED's is missing too.
    pub fn load(dir: &Path) -> Self {
        let own = read(&dir.join(FILE));
        if let Ok(Some((as_of, curve))) = own {
            return Self {
                as_of,
                curve,
                source: Source::File,
            };
        }
        let fred = read(&dir.join(FRED_FILE));
        if let Ok(Some((as_of, curve))) = fred {
            return Self {
                as_of,
                curve,
                source: Source::Fred,
            };
        }
        Self::built_in(match (own, fred) {
            (Err(why), _) | (_, Err(why)) => why,
            _ => format!("there is no {}", dir.join(FILE).display()),
        })
    }

    /// Whether the rates are the built-in ones rather than yours or FRED's.
    pub fn assumed(&self) -> bool {
        matches!(self.source, Source::BuiltIn { .. })
    }

    /// Whether the table is more than [`STALE_AFTER_DAYS`] days old at
    /// `now`, by New York's date.
    pub fn stale(&self, now: Timestamp) -> bool {
        (market_date(now) - self.as_of).num_days() > STALE_AFTER_DAYS
    }

    /// The rate to `expiry`, `today` being the day the chain was read.
    pub fn rate_to(&self, expiry: Expiry, today: NaiveDate) -> f64 {
        let days = (expiry.date() - today).num_days().max(0);
        self.curve.rate(days as f64)
    }

    /// One rate for a whole chain's baseline, with no carry.
    pub fn baseline(&self) -> Rates {
        Rates {
            rate: self.curve.rate(BASELINE_TENOR_DAYS),
            carry_yield: 0.0,
        }
    }

    /// `assumed` and `stale_rates`, whichever apply at `now`.
    pub fn flags(&self, now: Timestamp) -> Vec<String> {
        let mut flags = Vec::new();
        if self.assumed() {
            flags.push("assumed".to_string());
        }
        if self.stale(now) {
            flags.push("stale_rates".to_string());
        }
        flags
    }
}
