//! The bar cache: each underlying's daily bars and splits, in the archive's
//! SQLite file (plan unit M10-02).
//!
//! Bars are kept as traded and adjusted for splits when read, so a split
//! announced later reaches the bars already held. Decimals are text, so
//! they read back equal. `bar_fetches` records the last day each
//! underlying's bars were asked up to: a day with no bar (a holiday, a
//! symbol not yet listed) is then not asked for again.

use std::path::Path;
use std::str::FromStr;

use rusqlite::{Connection, OptionalExtension, params};
use vega_app::history::Fetched;
use vega_domain::{Bar, Decimal, NaiveDate, Price, Split, Symbol};

use crate::store::{StoreError, open_connection};

/// The bar cache, on the archive's file.
#[derive(Debug)]
pub struct BarCache {
    conn: Connection,
}

fn corrupt(field: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt {
        field,
        value: value.to_string(),
    }
}

fn date(field: &'static str, text: &str) -> Result<NaiveDate, StoreError> {
    NaiveDate::from_str(text).map_err(|_| corrupt(field, text))
}

fn decimal(field: &'static str, text: &str) -> Result<Decimal, StoreError> {
    Decimal::from_str(text).map_err(|_| corrupt(field, text))
}

fn price(field: &'static str, text: &str) -> Result<Price, StoreError> {
    Price::new(decimal(field, text)?).map_err(|_| corrupt(field, text))
}

impl BarCache {
    /// Opens the cache at `path`, creating and migrating the file as the
    /// archive does.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Ok(Self {
            conn: open_connection(path)?,
        })
    }

    /// The last day `symbol`'s bars have been asked up to, if ever.
    pub fn through(&self, symbol: &Symbol) -> Result<Option<NaiveDate>, StoreError> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT through FROM bar_fetches WHERE symbol = ?1",
                params![symbol.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        found.map(|text| date("fetch day", &text)).transpose()
    }

    /// Adds `fetched` to what is held for `symbol` and records that its
    /// bars are known up to `through`, in one transaction. A bar for a day
    /// already held replaces it; the splits replace the splits held, since
    /// each fetch brings them all.
    pub fn store(
        &mut self,
        symbol: &Symbol,
        fetched: &Fetched,
        through: NaiveDate,
    ) -> Result<(), StoreError> {
        let name = symbol.to_string();
        let tx = self.conn.transaction()?;
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO bars (symbol, day, open, high, low, close, volume)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for bar in &fetched.bars {
                insert.execute(params![
                    name,
                    bar.date.to_string(),
                    bar.open.value().to_string(),
                    bar.high.value().to_string(),
                    bar.low.value().to_string(),
                    bar.close.value().to_string(),
                    bar.volume.to_string(),
                ])?;
            }
            tx.execute("DELETE FROM splits WHERE symbol = ?1", params![name])?;
            let mut insert = tx.prepare(
                "INSERT INTO splits (symbol, ex_date, old_rate, new_rate) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for split in fetched.splits.iter().filter(|s| s.symbol() == symbol) {
                insert.execute(params![
                    name,
                    split.ex_date().to_string(),
                    split.old_rate().to_string(),
                    split.new_rate().to_string(),
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO bar_fetches (symbol, through) VALUES (?1, ?2)
             ON CONFLICT (symbol) DO UPDATE SET through = excluded.through",
            params![name, through.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Everything held for `symbol`: its bars as traded in date order, and
    /// its splits in ex-date order.
    pub fn read(&self, symbol: &Symbol) -> Result<Fetched, StoreError> {
        let name = symbol.to_string();
        let mut rows = self.conn.prepare(
            "SELECT day, open, high, low, close, volume FROM bars WHERE symbol = ?1 ORDER BY day",
        )?;
        let rows = rows.query_map(params![name], |row| {
            Ok([
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ])
        })?;
        let mut bars = Vec::new();
        for row in rows {
            let [day, open, high, low, close, volume] = row?;
            let bar = Bar::new(
                date("bar day", &day)?,
                price("bar open", &open)?,
                price("bar high", &high)?,
                price("bar low", &low)?,
                price("bar close", &close)?,
                decimal("bar volume", &volume)?,
            )
            .map_err(|_| corrupt("bar", &day))?;
            bars.push(bar);
        }
        let mut rows = self.conn.prepare(
            "SELECT ex_date, old_rate, new_rate FROM splits WHERE symbol = ?1 ORDER BY ex_date",
        )?;
        let rows = rows.query_map(params![name], |row| {
            Ok([
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ])
        })?;
        let mut splits = Vec::new();
        for row in rows {
            let [ex_date, old_rate, new_rate] = row?;
            let split = Split::new(
                symbol.clone(),
                date("split ex-date", &ex_date)?,
                decimal("split old rate", &old_rate)?,
                decimal("split new rate", &new_rate)?,
            )
            .map_err(|_| corrupt("split", &ex_date))?;
            splits.push(split);
        }
        Ok(Fetched { bars, splits })
    }
}
