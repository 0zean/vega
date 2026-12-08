//! FRED adapter: the latest daily Treasury constant-maturity yields, for the
//! risk-free rate table (plan unit M8-07).
//!
//! FRED (the St. Louis Fed's data service) takes its API key in the query
//! string, so the URL of a request is itself a secret. Nothing here returns
//! or prints one: an error names the series it was reading and nothing of
//! the request, and anything quoted from outside has the key struck out.

use std::future::Future;
use std::str::FromStr;
use std::time::Duration;

use serde::Deserialize;
use url::Url;
use vega_app::ports::PortError;
use vega_app::rates::{FredKey, RateSource, TreasuryYield};
use vega_domain::NaiveDate;

/// The series read, each with the tenor in calendar days its yield is
/// taken to be for: 1, 3 and 6 months, 1 and 2 years.
pub const SERIES: [(&str, u32); 5] = [
    ("DGS1MO", 30),
    ("DGS3MO", 91),
    ("DGS6MO", 182),
    ("DGS1", 365),
    ("DGS2", 730),
];

/// FRED's API.
pub const BASE_URL: &str = "https://api.stlouisfed.org";

/// How many of a series' latest observations are asked for. Holidays leave
/// a missing value or two; ten days back always holds a real one.
pub const LATEST: u32 = 10;

/// What the app calls itself to FRED. The gateway in front of FRED answers
/// 403 "Access Denied", before FRED sees the request, to a name that starts
/// `vega/` in any case (found on 2026-12-08: `vega/0.1.0` and `Vega/0.1.0`
/// are refused; `vega-desktop/0.1.0`, `vega` and no name at all are let
/// through).
pub const USER_AGENT: &str = concat!("vega-desktop/", env!("CARGO_PKG_VERSION"));

/// What came back from a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// The one place bytes leave: a `GET` of `url`. An error is the failure in
/// words; the adapter strikes the key out of it before passing it on.
pub trait Fetch: Send + Sync {
    fn get(&self, url: Url) -> impl Future<Output = Result<Reply, String>> + Send;
}

/// [`Fetch`] over the network.
#[derive(Debug, Clone)]
pub struct ReqwestFetch {
    client: reqwest::Client,
}

impl ReqwestFetch {
    /// `timeout` covers a whole request, from connecting to the last byte.
    pub fn new(timeout: Duration) -> Result<Self, String> {
        reqwest::Client::builder()
            .timeout(timeout)
            .user_agent(USER_AGENT)
            .build()
            .map(|client| Self { client })
            .map_err(|e| e.to_string())
    }
}

impl Fetch for ReqwestFetch {
    async fn get(&self, url: Url) -> Result<Reply, String> {
        // reqwest's errors quote the URL, and this URL holds the key.
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|e| e.without_url().to_string())?;
        Ok(Reply { status, body })
    }
}

#[derive(Deserialize)]
struct Page {
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
struct Observation {
    date: String,
    value: String,
}

#[derive(Deserialize)]
struct Refusal {
    error_message: String,
}

/// The dated values on a page of observations, in the page's order. A day
/// with no value, which FRED writes as ".", is skipped.
pub fn observations(body: &str) -> Result<Vec<(NaiveDate, f64)>, String> {
    let page: Page = serde_json::from_str(body)
        .map_err(|e| format!("the reply is not a page of observations: {e}"))?;
    let mut dated = Vec::with_capacity(page.observations.len());
    for observation in page.observations {
        let value = observation.value.trim();
        if value == "." {
            continue;
        }
        let date = NaiveDate::from_str(&observation.date)
            .map_err(|_| format!("`{}` is not a date", observation.date))?;
        let value: f64 = value
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite())
            .ok_or_else(|| format!("the value for {date} is `{value}`, not a number"))?;
        dated.push((date, value));
    }
    Ok(dated)
}

/// The latest dated value on a page, whatever order it is in.
pub fn latest(body: &str) -> Result<Option<(NaiveDate, f64)>, String> {
    Ok(observations(body)?
        .into_iter()
        .max_by_key(|&(date, _)| date))
}

/// FRED as a [`RateSource`].
pub struct Fred<F> {
    fetch: F,
    key: FredKey,
    base: Url,
}

impl<F> Fred<F> {
    /// FRED itself, asked with `key`.
    pub fn new(fetch: F, key: FredKey) -> Self {
        let base = Url::parse(BASE_URL).expect("FRED's address is a URL");
        Self::at(fetch, key, base)
    }

    /// The same API at another address.
    pub fn at(fetch: F, key: FredKey, base: Url) -> Self {
        Self { fetch, key, base }
    }

    /// The request for `series`' latest observations, newest first.
    fn url(&self, series: &str) -> Url {
        let mut url = self.base.clone();
        url.set_path("/fred/series/observations");
        url.query_pairs_mut()
            .append_pair("series_id", series)
            .append_pair("api_key", self.key.expose())
            .append_pair("file_type", "json")
            .append_pair("sort_order", "desc")
            .append_pair("limit", &LATEST.to_string());
        url
    }

    /// `text` with the key struck out, wherever it came from.
    fn scrub(&self, text: &str) -> String {
        let key = self.key.expose();
        if key.is_empty() {
            return text.to_string();
        }
        text.replace(key, "***")
    }
}

impl<F: Fetch> Fred<F> {
    async fn series(&self, series: &str, tenor_days: u32) -> Result<TreasuryYield, PortError> {
        let url = self.url(series);
        let asked = url.to_string();
        let reply = self.fetch.get(url).await.map_err(|e| {
            // A transport may quote the URL it was sending: that goes
            // whole, not just the key in it.
            PortError::new(format!(
                "FRED could not be reached for {series}: {}",
                self.scrub(&e.replace(&asked, "the request"))
            ))
        })?;
        if !(200..300).contains(&reply.status) {
            // FRED says why in a small JSON body. Anything else is a page
            // from the gateway in front of it, which is left out.
            let why = serde_json::from_str::<Refusal>(&reply.body)
                .map(|r| format!(": {}", self.scrub(r.error_message.trim())))
                .unwrap_or_else(|_| {
                    ": the reply was not FRED's own, so the request was stopped before it reached FRED"
                        .to_string()
                });
            return Err(PortError::new(format!(
                "FRED refused the request for {series} (status {}){why}",
                reply.status
            )));
        }
        let (date, percent) = latest(&reply.body)
            .map_err(|e| PortError::new(format!("FRED's {series}: {}", self.scrub(&e))))?
            .ok_or_else(|| {
                PortError::new(format!(
                    "FRED's {series} has no value in its last {LATEST} observations"
                ))
            })?;
        Ok(TreasuryYield {
            tenor_days,
            date,
            percent,
        })
    }
}

impl<F: Fetch> RateSource for Fred<F> {
    /// One request per series, one after another: five small requests are
    /// far inside FRED's limits and need no pacing.
    async fn latest_yields(&self) -> Result<Vec<TreasuryYield>, PortError> {
        let mut yields = Vec::with_capacity(SERIES.len());
        for (series, tenor_days) in SERIES {
            yields.push(self.series(series, tenor_days).await?);
        }
        Ok(yields)
    }
}
