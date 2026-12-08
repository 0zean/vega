//! Plan unit M8-07: the FRED adapter. Check numbers refer to docs/PLAN.md.
//!
//! The pages are hand-written from FRED's documented schema for
//! `fred/series/observations`, and the key is made up for the test. Nothing
//! here touches the network: requests go to a server in memory.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Mutex;

use url::Url;
use vega_app::rates::{FredKey, RateSource, table};
use vega_domain::NaiveDate;
use vega_fred::{Fetch, Fred, LATEST, Reply, SERIES, latest, observations};

const KEY: &str = "abcdef0123456789abcdef0123456789";

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn block<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// A page as FRED sends it, newest first, with `rows` as its observations.
fn page(rows: &[(&str, &str)]) -> String {
    let observations: Vec<String> = rows
        .iter()
        .map(|(date, value)| {
            format!(
                r#"{{"realtime_start":"2026-12-07","realtime_end":"2026-12-07","date":"{date}","value":"{value}"}}"#
            )
        })
        .collect();
    format!(
        r#"{{"realtime_start":"2026-12-07","realtime_end":"2026-12-07","observation_start":"1600-01-01","observation_end":"9999-12-31","units":"lin","output_type":1,"file_type":"json","order_by":"observation_date","sort_order":"desc","count":6400,"offset":0,"limit":10,"observations":[{}]}}"#,
        observations.join(",")
    )
}

/// What the server does with a request for one series.
#[derive(Clone)]
enum Answer {
    Page(String),
    Status(u16, String),
    /// No reply at all, with the failure a careless transport would give:
    /// one that quotes the URL it was sending.
    Unreachable,
}

/// FRED in memory: an answer per series, and every URL asked of it.
struct Server {
    answers: BTreeMap<&'static str, Answer>,
    asked: Mutex<Vec<Url>>,
}

impl Server {
    /// Every series answers with a page of `value` on 2026-12-04.
    fn steady(value: &str) -> Self {
        Self {
            answers: SERIES
                .iter()
                .map(|(series, _)| (*series, Answer::Page(page(&[("2026-12-04", value)]))))
                .collect(),
            asked: Mutex::new(Vec::new()),
        }
    }

    fn with(mut self, series: &'static str, answer: Answer) -> Self {
        self.answers.insert(series, answer);
        self
    }

    fn asked(&self) -> Vec<Url> {
        self.asked.lock().unwrap().clone()
    }
}

impl Fetch for &Server {
    async fn get(&self, url: Url) -> Result<Reply, String> {
        self.asked.lock().unwrap().push(url.clone());
        let series = url
            .query_pairs()
            .find(|(name, _)| name == "series_id")
            .map(|(_, value)| value.into_owned())
            .expect("every request names a series");
        match self.answers[series.as_str()].clone() {
            Answer::Page(body) => Ok(Reply { status: 200, body }),
            Answer::Status(status, body) => Ok(Reply { status, body }),
            Answer::Unreachable => Err(format!("error sending request for url ({url})")),
        }
    }
}

fn fred(server: &Server) -> Fred<&Server> {
    Fred::new(server, FredKey::new(KEY))
}

// Check 1

#[test]
fn m8_07_a_page_maps_to_dated_values_and_a_missing_value_is_skipped() {
    let body = page(&[
        ("2026-12-04", "."),
        ("2026-12-03", "4.33"),
        ("2026-12-02", "4.31"),
        ("2026-11-26", "."),
        ("2026-11-25", "4.40"),
    ]);
    assert_eq!(
        observations(&body).unwrap(),
        vec![
            (day("2026-12-03"), 4.33),
            (day("2026-12-02"), 4.31),
            (day("2026-11-25"), 4.40),
        ]
    );
    assert_eq!(latest(&body).unwrap(), Some((day("2026-12-03"), 4.33)));
    // Whatever order the page is in, the latest is the latest.
    let ascending = page(&[("2026-12-02", "4.31"), ("2026-12-03", "4.33")]);
    assert_eq!(latest(&ascending).unwrap(), Some((day("2026-12-03"), 4.33)));
    assert_eq!(latest(&page(&[("2026-12-04", ".")])).unwrap(), None);
}

#[test]
fn m8_07_each_series_gives_its_latest_dated_value_at_its_own_tenor() {
    let server = Server::steady("4.00")
        .with(
            "DGS1MO",
            Answer::Page(page(&[("2026-12-04", "."), ("2026-12-03", "4.33")])),
        )
        .with(
            "DGS2",
            Answer::Page(page(&[("2026-12-04", "3.52"), ("2026-12-03", "3.60")])),
        );
    let yields = block(fred(&server).latest_yields()).unwrap();
    let read: Vec<(u32, NaiveDate, f64)> = yields
        .iter()
        .map(|y| (y.tenor_days, y.date, y.percent))
        .collect();
    assert_eq!(
        read,
        vec![
            (30, day("2026-12-03"), 4.33),
            (91, day("2026-12-04"), 4.00),
            (182, day("2026-12-04"), 4.00),
            (365, day("2026-12-04"), 4.00),
            (730, day("2026-12-04"), 3.52),
        ]
    );
    // Check 2, end to end: 4.00% at 91 days is 2·ln(1.02).
    let fetched = table(&yields).unwrap();
    assert_eq!(fetched.as_of, day("2026-12-04"));
    assert_eq!(fetched.rates[1].0, 91);
    assert!((fetched.rates[1].1 - 0.039_605_254_6).abs() < 1e-9);
}

#[test]
fn m8_07_each_request_asks_one_series_for_its_newest_observations_as_json() {
    let server = Server::steady("4.00");
    block(fred(&server).latest_yields()).unwrap();
    let asked = server.asked();
    assert_eq!(asked.len(), SERIES.len());
    for (url, (series, _)) in asked.iter().zip(SERIES) {
        assert_eq!(url.host_str(), Some("api.stlouisfed.org"));
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.path(), "/fred/series/observations");
        let query: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(query["series_id"], series);
        assert_eq!(query["api_key"], KEY);
        assert_eq!(query["file_type"], "json");
        assert_eq!(query["sort_order"], "desc");
        assert_eq!(query["limit"], LATEST.to_string());
        assert_eq!(query.len(), 5);
    }
}

// Check 5: every way a fetch fails is an error, never half a table.

#[test]
fn m8_07_a_refused_key_is_an_error_in_freds_own_words() {
    let refusal = r#"{"error_code":400,"error_message":"Bad Request.  The value for variable api_key is not registered.  Read https://fred.stlouisfed.org/docs/api/api_key.html for more information."}"#;
    let server = Server::steady("4.00").with("DGS1MO", Answer::Status(400, refusal.into()));
    let error = block(fred(&server).latest_yields()).unwrap_err();
    assert!(error.message.contains("DGS1MO"), "{error}");
    assert!(error.message.contains("status 400"), "{error}");
    assert!(
        error.message.contains("api_key is not registered"),
        "{error}"
    );
    // The first failure ends it: no later series is asked.
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn m8_07_a_malformed_page_a_series_with_no_value_and_no_network_are_errors() {
    for (answer, says) in [
        (
            Answer::Page("<html>Service Unavailable</html>".into()),
            "not a page of observations",
        ),
        (
            Answer::Page(r#"{"observations":[{"date":"yesterday","value":"4.1"}]}"#.into()),
            "not a date",
        ),
        (Answer::Page(page(&[("2026-12-04", "n/a")])), "not a number"),
        (
            Answer::Page(page(&[("2026-12-04", "."), ("2026-12-03", ".")])),
            "has no value",
        ),
        (Answer::Page(page(&[])), "has no value"),
        (Answer::Status(503, "busy".into()), "status 503"),
        (Answer::Unreachable, "could not be reached"),
    ] {
        let server = Server::steady("4.00").with("DGS6MO", answer);
        let error = block(fred(&server).latest_yields()).unwrap_err();
        assert!(error.message.contains(says), "{error} should say `{says}`");
        assert!(error.message.contains("DGS6MO"), "{error}");
    }
}

#[test]
fn m8_07_a_refusal_by_the_gateway_says_it_was_not_freds_and_the_app_avoids_the_name_it_refuses() {
    // The page the gateway sent for the name `vega/0.1.0` on 2026-12-08.
    let denied = "<HTML><HEAD>
<TITLE>Access Denied</TITLE>
</HEAD><BODY>
<H1>Access Denied</H1>
</BODY>
</HTML>";
    let server = Server::steady("4.00").with("DGS1MO", Answer::Status(403, denied.into()));
    let error = block(fred(&server).latest_yields()).unwrap_err();
    assert!(error.message.contains("DGS1MO (status 403)"), "{error}");
    assert!(error.message.contains("not FRED's own"), "{error}");
    assert!(!error.message.contains("HTML"), "{error}");
    assert!(
        !vega_fred::USER_AGENT
            .to_ascii_lowercase()
            .starts_with("vega/")
    );
    assert!(vega_fred::USER_AGENT.starts_with("vega-desktop/"));
}

// Check 7

#[test]
fn m8_07_no_error_holds_the_key_or_the_url() {
    // A refusal that quotes the key back, a body that holds it, and a
    // transport whose error quotes the whole URL.
    let quoting =
        format!(r#"{{"error_code":400,"error_message":"api_key {KEY} is not registered"}}"#);
    let holding = format!(r#"{{"observations":[{{"date":"2026-12-04","value":"{KEY}"}}]}}"#);
    for answer in [
        Answer::Status(400, quoting),
        Answer::Status(500, format!("no such key {KEY}")),
        Answer::Page(holding),
        Answer::Unreachable,
    ] {
        let server = Server::steady("4.00").with("DGS1", answer);
        let error = block(fred(&server).latest_yields()).unwrap_err();
        let said = format!("{error} {error:?}");
        assert!(!said.contains(KEY), "{said}");
        assert!(!said.contains("api_key="), "{said}");
        assert!(said.contains("DGS1"), "{said}");
    }
    assert_eq!(format!("{:?}", FredKey::new(KEY)), "***");
}
