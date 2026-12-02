//! The archive job: once each weekday after the close, each watched
//! underlying's chain is loaded, measured and archived.
//!
//! The rule is deliberately plain. The job runs on Monday to Friday at or
//! after [`ARCHIVE_AFTER`] New York time, once per underlying per day, and
//! each run is recorded so a restart never repeats it. Weekends never run.
//! A market holiday does run, but the broker's chain still carries the
//! last session's as-of time, so the archive keeps it once
//! ([`Archived::AlreadyArchived`]). A day the app is not open after the
//! close is simply missed.

use std::sync::Mutex;
use std::time::Duration;

use chrono::{Datelike, NaiveTime, Weekday};
use vega_analytics::baseline::{Baseline, Rates, baseline};
use vega_app::chain::Series;
use vega_app::ports::{Clock, LiveChainSource};
use vega_domain::{ChainSnapshot, NaiveDate, Symbol, Timestamp, market_date};

use crate::commands::{STALE_AFTER, Shell};
use crate::store::{Archive, Archived, StoreError};

/// Underlyings archived every day, until a settings screen chooses them.
pub const WATCHED: &[&str] = &["UVXY"];

/// New York time after which a day's chain is archived: quarter of an hour
/// after the 16:00 close, when the closing quotes have settled.
pub const ARCHIVE_AFTER: NaiveTime = match NaiveTime::from_hms_opt(16, 15, 0) {
    Some(time) => time,
    None => panic!("16:15 is a valid time"),
};

/// How often the running app asks whether a job is due.
pub const TICK: Duration = Duration::from_secs(60);

/// The New York day an archive is due for at `now`, given the last day the
/// job ran: today, if it is a weekday, the time is at or after
/// [`ARCHIVE_AFTER`], and the job has not run today.
pub fn due(now: Timestamp, last_run: Option<NaiveDate>) -> Option<NaiveDate> {
    let local = now.with_timezone(&chrono_tz::America::New_York);
    let day = local.date_naive();
    let weekday = !matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
    let after_close = local.time() >= ARCHIVE_AFTER;
    let not_yet = last_run.is_none_or(|last| last < day);
    (weekday && after_close && not_yet).then_some(day)
}

/// What one due job did.
#[derive(Debug)]
pub enum JobOutcome {
    Archived {
        underlying: Symbol,
        day: NaiveDate,
        archived: Archived,
    },
    /// The chain could not be loaded or stored. Nothing is recorded, so the
    /// next tick tries again.
    Failed {
        underlying: Symbol,
        day: NaiveDate,
        message: String,
    },
}

/// Runs every job due now and says what each did. With no brokerage
/// account nothing is due.
pub async fn run_due<K: Clock, A: LiveChainSource>(
    shell: &Shell<K, A>,
    archive: &Mutex<Archive>,
) -> Vec<JobOutcome> {
    let Some(broker) = shell.account() else {
        return Vec::new();
    };
    let lock = || {
        // Each write is one transaction, so the archive is valid even if a
        // holder panicked.
        archive
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    let mut outcomes = Vec::new();
    for name in WATCHED {
        let underlying = Symbol::parse(name).expect("watched symbols are valid");
        let now = shell.clock().now();
        let last = match lock().last_run(&underlying) {
            Ok(last) => last,
            Err(e) => {
                outcomes.push(failed(underlying, market_date(now), &e));
                continue;
            }
        };
        let Some(day) = due(now, last) else {
            continue;
        };

        // The archive is not held while the chain loads.
        let chain = match shell
            .live()
            .load_at(broker, &underlying, Series::Standard, now)
            .await
        {
            Ok(chain) => chain,
            Err(e) => {
                outcomes.push(JobOutcome::Failed {
                    underlying,
                    day,
                    message: e.to_string(),
                });
                continue;
            }
        };
        let rates = shell.rates().baseline();
        let figures = baseline(&chain.snapshot, rates, STALE_AFTER);
        let result = store_run(
            &mut lock(),
            &chain.snapshot,
            &figures,
            rates,
            &underlying,
            day,
            now,
        );
        outcomes.push(match result {
            Ok(archived) => JobOutcome::Archived {
                underlying,
                day,
                archived,
            },
            Err(e) => failed(underlying, day, &e),
        });
    }
    outcomes
}

fn failed(underlying: Symbol, day: NaiveDate, error: &StoreError) -> JobOutcome {
    JobOutcome::Failed {
        underlying,
        day,
        message: error.to_string(),
    }
}

/// Archives the chain, then records the run. The run is recorded only once
/// the chain is safely stored.
fn store_run(
    archive: &mut Archive,
    chain: &ChainSnapshot,
    figures: &Baseline,
    rates: Rates,
    underlying: &Symbol,
    day: NaiveDate,
    now: Timestamp,
) -> Result<Archived, StoreError> {
    let archived = archive.archive(chain, figures, rates)?;
    archive.record_run(underlying, day, now, archived)?;
    Ok(archived)
}
