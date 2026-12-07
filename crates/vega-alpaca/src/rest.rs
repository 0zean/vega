//! Alpaca's REST API: authentication, paging, rate limits and retries.

use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use url::Url;
use vega_app::chain::ChainListing;
use vega_app::ports::{
    AccountSource, AssetRecord, Balances, History, LiveChainSource, PortError, PositionLeg,
};
use vega_app::reconcile::Activity;
use vega_app::secrets::Credentials;
use vega_domain::{Bar, Environment, NaiveDate, Split, Symbol};

use crate::http::{Header, HttpRequest, HttpResponse, Method, Transport};
use crate::limiter::RateLimiter;
use crate::mapping::{
    self, AccountFigures, ListedContract, MappingError, MappingReport, OptionSnapshot, Page,
    UnderlyingTrade,
};

const KEY_ID_HEADER: &str = "APCA-API-KEY-ID";
const SECRET_KEY_HEADER: &str = "APCA-API-SECRET-KEY";

/// Most snapshots Alpaca returns per page.
const SNAPSHOT_PAGE_LIMIT: u32 = 1_000;
/// Most contracts Alpaca returns per page.
const CONTRACT_PAGE_LIMIT: u32 = 10_000;
/// Most bars Alpaca returns per page.
const BAR_PAGE_LIMIT: u32 = 10_000;
/// Most corporate actions Alpaca returns per page.
const CORPORATE_ACTION_PAGE_LIMIT: u32 = 1_000;
/// Most account activities Alpaca returns per page.
pub const ACTIVITY_PAGE_LIMIT: usize = 100;

/// Which option quote feed to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionFeed {
    /// The consolidated OPRA feed; needs the Algo Trader Plus data plan.
    Opra,
    /// Alpaca's indicative feed, free and delayed.
    Indicative,
}

impl OptionFeed {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Opra => "opra",
            Self::Indicative => "indicative",
        }
    }
}

/// Which stock feed the underlying's price comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockFeed {
    /// Every US exchange; recent data needs the Algo Trader Plus plan.
    Sip,
    /// The Investors Exchange alone, the only feed open to every plan.
    Iex,
}

impl StockFeed {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Sip => "sip",
            Self::Iex => "iex",
        }
    }
}

/// Where to connect and how hard to push.
#[derive(Debug, Clone)]
pub struct RestConfig {
    /// Market data, `https://data.alpaca.markets` in production.
    pub data_url: Url,
    /// Trading: the paper or live host, chosen by the caller.
    pub trading_url: Url,
    pub feed: OptionFeed,
    /// The underlying's feed. The default, SIP, matches the OPRA option
    /// feed: both need Algo Trader Plus.
    pub stock_feed: StockFeed,
    /// Requests per minute to the data host. The default is the free plan's
    /// 200; Algo Trader Plus allows 10,000.
    pub data_per_minute: NonZeroU32,
    /// Requests per minute to the trading host, 200 on every plan.
    pub trading_per_minute: NonZeroU32,
    /// Attempts per request, the first included.
    pub max_attempts: NonZeroU32,
    /// Wait before the first retry; each later wait doubles, up to
    /// `max_backoff`.
    pub first_backoff: Duration,
    pub max_backoff: Duration,
}

impl RestConfig {
    /// Alpaca's production hosts, with the trading host for `environment`.
    pub fn alpaca(environment: Environment) -> Self {
        Self::new(
            Url::parse(DATA_URL).expect("a valid URL"),
            trading_url(environment),
        )
    }

    pub fn new(data_url: Url, trading_url: Url) -> Self {
        let nz = |n| NonZeroU32::new(n).expect("non-zero");
        Self {
            data_url,
            trading_url,
            feed: OptionFeed::Opra,
            stock_feed: StockFeed::Sip,
            data_per_minute: nz(200),
            trading_per_minute: nz(200),
            max_attempts: nz(5),
            first_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(16),
        }
    }

    /// The wait after attempt `attempt` (1-based) fails.
    pub(crate) fn backoff(&self, attempt: u32) -> Duration {
        let doubled = self
            .first_backoff
            .saturating_mul(1u32.checked_shl(attempt - 1).unwrap_or(u32::MAX));
        doubled.min(self.max_backoff)
    }
}

/// Why a REST call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RestError {
    /// The server kept failing (429 or 5xx) until the attempts ran out.
    #[error("Alpaca answered {status} on all {attempts} attempts")]
    Upstream { status: u16, attempts: u32 },
    /// No response at all, on every attempt.
    #[error("no response from Alpaca after {attempts} attempts: {message}")]
    Transport { message: String, attempts: u32 },
    /// 401 or 403: the keys are wrong, or lack permission for this call.
    #[error("Alpaca refused the API keys ({status})")]
    Unauthorized { status: u16 },
    /// Any other 4xx: the request itself is wrong; retrying cannot help.
    #[error("Alpaca rejected the request ({status}): {message}")]
    Rejected { status: u16, message: String },
    /// A page that does not map.
    #[error("unexpected payload: {0}")]
    Mapping(#[from] MappingError),
    /// The server sent a page token it had already sent, which would loop.
    #[error("page token `{token}` came back twice")]
    PageLoop { token: String },
}

/// Every page of a paged endpoint, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing<T> {
    pub items: Vec<T>,
    pub report: MappingReport,
}

#[derive(Debug, Clone, Copy)]
enum Api {
    Data,
    Trading,
}

/// The Alpaca REST client. `Debug` shows the configuration but never the keys.
pub struct RestClient<T> {
    transport: T,
    keys: Credentials,
    config: RestConfig,
    data_limiter: RateLimiter,
    trading_limiter: RateLimiter,
}

impl<T> fmt::Debug for RestClient<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestClient")
            .field("keys", &self.keys)
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl<T: Transport> RestClient<T> {
    pub fn new(transport: T, keys: Credentials, config: RestConfig) -> Self {
        Self {
            data_limiter: RateLimiter::per_minute(config.data_per_minute),
            trading_limiter: RateLimiter::per_minute(config.trading_per_minute),
            transport,
            keys,
            config,
        }
    }

    /// Every snapshot in `underlying`'s chain:
    /// `GET /v1beta1/options/snapshots/{underlying}`, all pages.
    pub async fn option_chain(
        &self,
        underlying: &Symbol,
    ) -> Result<Listing<OptionSnapshot>, RestError> {
        let path = format!("/v1beta1/options/snapshots/{underlying}");
        let query = [
            ("feed", self.config.feed.as_str().to_string()),
            ("limit", SNAPSHOT_PAGE_LIMIT.to_string()),
        ];
        self.paged(Api::Data, &path, &query, mapping::snapshots_page)
            .await
    }

    /// Every active contract on `underlying` expiring from `first` to `last`
    /// inclusive, with deliverables: `GET /v2/options/contracts`, all pages.
    /// Alpaca defaults the expiry range to the coming week, so it is always
    /// given.
    pub async fn option_contracts(
        &self,
        underlying: &Symbol,
        first: NaiveDate,
        last: NaiveDate,
    ) -> Result<Listing<ListedContract>, RestError> {
        let query = [
            ("underlying_symbols", underlying.to_string()),
            ("show_deliverables", "true".to_string()),
            ("expiration_date_gte", first.to_string()),
            ("expiration_date_lte", last.to_string()),
            ("limit", CONTRACT_PAGE_LIMIT.to_string()),
        ];
        self.paged(
            Api::Trading,
            "/v2/options/contracts",
            &query,
            mapping::contracts_page,
        )
        .await
    }

    /// The underlying's latest trade: `GET /v2/stocks/{symbol}/snapshot`.
    pub async fn stock_snapshot(&self, underlying: &Symbol) -> Result<UnderlyingTrade, RestError> {
        let path = format!("/v2/stocks/{underlying}/snapshot");
        let query = [("feed", self.config.stock_feed.as_str().to_string())];
        let body = self.get(Api::Data, &path, &query).await?;
        Ok(mapping::stock_snapshot(&body)?)
    }

    /// `symbol`'s daily bars from `from` to `to` inclusive, as traded, in
    /// date order: `GET /v2/stocks/{symbol}/bars`, all pages.
    ///
    /// `adjustment=raw` is asked for by name, so the bars are as traded
    /// whatever Alpaca's default is and the splits are applied once, here.
    /// The range is given as instants: a bare date reads as its midnight
    /// UTC, which is before that day's bar and would leave `to` out.
    pub async fn daily_bars(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Bar>, RestError> {
        self.bars(symbol, from, to, Some("raw")).await
    }

    /// [`Self::daily_bars`] without the `adjustment` parameter: whatever
    /// Alpaca sends when it is not asked. Only the M10-07 probe calls it, to
    /// find out what that default is; nothing else should.
    pub async fn daily_bars_unasked(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Bar>, RestError> {
        self.bars(symbol, from, to, None).await
    }

    async fn bars(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
        adjustment: Option<&str>,
    ) -> Result<Vec<Bar>, RestError> {
        let path = format!("/v2/stocks/{symbol}/bars");
        let mut query = vec![
            ("timeframe", "1Day".to_string()),
            ("start", format!("{from}T00:00:00Z")),
            ("end", format!("{to}T23:59:59Z")),
        ];
        if let Some(adjustment) = adjustment {
            query.push(("adjustment", adjustment.to_string()));
        }
        query.extend([
            ("feed", self.config.stock_feed.as_str().to_string()),
            ("sort", "asc".to_string()),
            ("limit", BAR_PAGE_LIMIT.to_string()),
        ]);
        let mut bars = self
            .paged(Api::Data, &path, &query, mapping::daily_bars_page)
            .await?
            .items;
        // Asked for ascending; sorted all the same, since everything
        // downstream reads them in date order.
        bars.sort_by_key(|b| b.date);
        Ok(bars)
    }

    /// `symbol`'s forward and reverse splits with ex-dates from `from` to
    /// `to` inclusive, in ex-date order: `GET /v1/corporate-actions`, all
    /// pages.
    pub async fn splits(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Split>, RestError> {
        let query = [
            ("symbols", symbol.to_string()),
            ("types", "reverse_split,forward_split".to_string()),
            ("start", from.to_string()),
            ("end", to.to_string()),
            ("limit", CORPORATE_ACTION_PAGE_LIMIT.to_string()),
        ];
        let mut splits = self
            .paged(
                Api::Data,
                "/v1/corporate-actions",
                &query,
                mapping::corporate_action_splits,
            )
            .await?
            .items;
        splits.retain(|s| s.symbol() == symbol);
        splits.sort_by_key(Split::ex_date);
        Ok(splits)
    }

    /// The chain's snapshots and the underlying's price, fetched together,
    /// then the contracts covering exactly the expiries quoted, joined into
    /// one listing.
    pub async fn chain_listing(&self, underlying: &Symbol) -> Result<ChainListing, RestError> {
        let (snapshots, spot) = tokio::join!(
            self.option_chain(underlying),
            self.stock_snapshot(underlying)
        );
        let (snapshots, spot) = (snapshots?, spot?);
        let expiries = snapshots.items.iter().map(|s| s.symbol.expiry().date());
        let contracts = match (expiries.clone().min(), expiries.max()) {
            (Some(first), Some(last)) => {
                self.option_contracts(underlying, first, last).await?.items
            }
            _ => Vec::new(),
        };
        let skipped = snapshots.report.skipped;
        let (listing, report) =
            mapping::chain_listing(underlying.clone(), spot, snapshots.items, contracts);
        tracing::debug!(
            %underlying,
            rows = listing.entries.len(),
            skipped,
            unlisted = report.unlisted,
            unquoted = report.unquoted,
            "alpaca chain"
        );
        Ok(listing)
    }

    /// `GET /v2/account`.
    pub async fn account(&self) -> Result<AccountFigures, RestError> {
        let body = self.get(Api::Trading, "/v2/account", &[]).await?;
        Ok(mapping::account(&body)?)
    }

    /// `GET /v2/assets/{symbol}`: whether the stock can be borrowed and
    /// sold short.
    pub async fn asset(&self, symbol: &Symbol) -> Result<AssetRecord, RestError> {
        let path = format!("/v2/assets/{symbol}");
        let body = self.get(Api::Trading, &path, &[]).await?;
        Ok(mapping::asset(&body, symbol)?)
    }

    /// `GET /v2/positions`: every open position, in one reply.
    pub async fn positions(&self) -> Result<Vec<PositionLeg>, RestError> {
        let body = self.get(Api::Trading, "/v2/positions", &[]).await?;
        Ok(mapping::positions(&body)?)
    }

    /// `GET /v2/account/activities`, every page: the option events dated
    /// `since` or later, oldest first.
    ///
    /// Every kind of activity is asked for, and the fills and the rest are
    /// passed over here: the endpoint's type filter refuses a code it does
    /// not know, and Alpaca's own pages spell exercise two ways. `after`
    /// is the day before `since`, and what comes back is cut to `since`
    /// here, so it does not matter whether Alpaca counts the day named.
    /// The next page is asked for by the id of the last entry of this one,
    /// and a page that is not full is the last.
    pub async fn activities(&self, since: NaiveDate) -> Result<Vec<Activity>, RestError> {
        let after = since.pred_opt().unwrap_or(since);
        let mut items = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![
                ("after", after.to_string()),
                ("direction", "asc".to_string()),
                ("page_size", ACTIVITY_PAGE_LIMIT.to_string()),
            ];
            if let Some(token) = &token {
                query.push(("page_token", token.clone()));
            }
            let body = self
                .get(Api::Trading, "/v2/account/activities", &query)
                .await?;
            let page = mapping::activities_page(&body)?;
            let full = page.items.len() + page.other >= ACTIVITY_PAGE_LIMIT;
            items.extend(page.items.into_iter().filter(|a| a.date >= since));
            match page.last_id.filter(|_| full) {
                None => break,
                Some(next) if seen.contains(&next) => {
                    return Err(RestError::PageLoop { token: next });
                }
                Some(next) => {
                    seen.push(next.clone());
                    token = Some(next);
                }
            }
        }
        items.sort_by(|a, b| (a.date, &a.id).cmp(&(b.date, &b.id)));
        Ok(items)
    }

    async fn paged<U>(
        &self,
        api: Api,
        path: &str,
        query: &[(&str, String)],
        map: fn(&str) -> Result<Page<U>, MappingError>,
    ) -> Result<Listing<U>, RestError> {
        let mut items = Vec::new();
        let mut report = MappingReport::default();
        let mut seen = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = query.to_vec();
            if let Some(token) = &token {
                query.push(("page_token", token.clone()));
            }
            let page = map(&self.get(api, path, &query).await?)?;
            items.extend(page.items);
            report.skipped += page.report.skipped;

            token = page.next_page_token.filter(|t| !t.is_empty());
            match &token {
                None => return Ok(Listing { items, report }),
                Some(next) if seen.contains(next) => {
                    return Err(RestError::PageLoop {
                        token: next.clone(),
                    });
                }
                Some(next) => seen.push(next.clone()),
            }
        }
    }

    /// One `GET`, rate limited, retried on 429, 5xx and transport failure.
    async fn get(
        &self,
        api: Api,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<String, RestError> {
        let (base, limiter) = match api {
            Api::Data => (&self.config.data_url, &self.data_limiter),
            Api::Trading => (&self.config.trading_url, &self.trading_limiter),
        };
        let mut url = base.clone();
        url.set_path(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }

        let attempts = self.config.max_attempts.get();
        let mut attempt = 1;
        loop {
            limiter.acquire().await;
            let outcome = self
                .transport
                .send(HttpRequest::get(url.clone(), self.headers()))
                .await;
            let retryable = match outcome {
                Ok(response) if (200..300).contains(&response.status) => {
                    tracing::debug!(%path, attempt, status = response.status, "alpaca request");
                    return Ok(response.body);
                }
                Ok(response) if response.status == 401 || response.status == 403 => {
                    tracing::warn!(%path, status = response.status, "alpaca refused the keys");
                    return Err(RestError::Unauthorized {
                        status: response.status,
                    });
                }
                Ok(response) if response.status == 429 || response.status >= 500 => {
                    RestError::Upstream {
                        status: response.status,
                        attempts,
                    }
                }
                Ok(response) => {
                    tracing::warn!(%path, status = response.status, "alpaca rejected a request");
                    return Err(RestError::Rejected {
                        status: response.status,
                        message: error_message(&response.body),
                    });
                }
                Err(e) => RestError::Transport {
                    message: e.0,
                    attempts,
                },
            };
            if attempt == attempts {
                tracing::warn!(%path, attempts, error = %retryable, "alpaca request failed");
                return Err(retryable);
            }
            let wait = self.config.backoff(attempt);
            tracing::info!(%path, attempt, ?wait, error = %retryable, "alpaca request will be retried");
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }

    /// One request to the trading host, sent once and never retried, with
    /// whatever status came back. The M1-11 order probe uses it to record
    /// rejections as well as acceptances; the order gateway builds its own
    /// retries on it, since whether resending is safe depends on the call.
    pub async fn trading_once(
        &self,
        method: Method,
        path: &str,
        body: Option<String>,
    ) -> Result<HttpResponse, RestError> {
        self.trading_with_query(method, path, &[], body).await
    }

    /// [`Self::trading_once`] with a query string.
    pub(crate) async fn trading_with_query(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<String>,
    ) -> Result<HttpResponse, RestError> {
        let mut url = self.config.trading_url.clone();
        url.set_path(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        self.trading_limiter.acquire().await;
        let request = HttpRequest {
            method,
            url,
            headers: self.headers(),
            body,
        };
        self.transport
            .send(request)
            .await
            .map_err(|e| RestError::Transport {
                message: e.0,
                attempts: 1,
            })
    }

    pub(crate) fn config(&self) -> &RestConfig {
        &self.config
    }

    fn headers(&self) -> Vec<Header> {
        vec![
            Header {
                name: KEY_ID_HEADER,
                value: self.keys.key_id().to_string(),
                sensitive: true,
            },
            Header {
                name: SECRET_KEY_HEADER,
                value: self.keys.secret_key().to_string(),
                sensitive: true,
            },
        ]
    }
}

/// Alpaca's error bodies are `{"code": …, "message": "…"}`; anything else
/// is passed on, cut short.
pub(crate) fn error_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("message")?.as_str().map(str::to_string))
        .unwrap_or_else(|| body.chars().take(200).collect())
}

/// Alpaca's market-data host, the same for paper and live.
pub const DATA_URL: &str = "https://data.alpaca.markets";

/// The trading host for `environment`. Paper and live take different keys,
/// so a paper key sent to the live host is refused rather than obeyed.
pub fn trading_url(environment: Environment) -> Url {
    let url = match environment {
        Environment::Paper => "https://paper-api.alpaca.markets",
        Environment::Live => "https://api.alpaca.markets",
    };
    Url::parse(url).expect("a valid URL")
}

impl<T: Transport> AccountSource for RestClient<T> {
    async fn balances(&self) -> Result<Balances, PortError> {
        let figures = self
            .account()
            .await
            .map_err(|e| PortError::new(e.to_string()))?;
        Ok(mapping::balances_of(&figures))
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        RestClient::positions(self)
            .await
            .map_err(|e| PortError::new(e.to_string()))
    }

    async fn asset(&self, symbol: &Symbol) -> Result<AssetRecord, PortError> {
        RestClient::asset(self, symbol)
            .await
            .map_err(|e| PortError::new(e.to_string()))
    }

    async fn activities(&self, since: NaiveDate) -> Result<Vec<Activity>, PortError> {
        RestClient::activities(self, since)
            .await
            .map_err(|e| PortError::new(e.to_string()))
    }
}

impl<T: Transport + Sync> History for RestClient<T> {
    async fn daily_bars(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Bar>, PortError> {
        RestClient::daily_bars(self, symbol, from, to)
            .await
            .map_err(|e| PortError::new(e.to_string()))
    }

    async fn splits(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Split>, PortError> {
        RestClient::splits(self, symbol, from, to)
            .await
            .map_err(|e| PortError::new(e.to_string()))
    }
}

impl<T: Transport> LiveChainSource for RestClient<T> {
    async fn listing(&self, underlying: &Symbol) -> Result<ChainListing, PortError> {
        self.chain_listing(underlying)
            .await
            .map_err(|e| PortError::new(e.to_string()))
    }
}
