//! Plan unit M6-02: the model-replay source. Check numbers refer to
//! docs/PLAN.md.
//!
//! Check 1's known prices are the shared synthetic chains behind F1 and F3
//! (`fixtures/chains/`), generated in Python from flat vols of 0.20 and
//! 1.00. Bars whose daily log returns alternate ±a have a trailing
//! realised vol of exactly a√252, so a constant ratio turns them into those
//! vols and must reproduce every quote.

use chrono::Datelike;
use vega_analytics::backtest::{Config, ExitPlan, Fidelity, Managed};
use vega_analytics::history::DailyBars;
use vega_analytics::pricer::BlackScholes;
use vega_analytics::replay::{
    ChainGrid, ModelReplay, RealisedVol, ReplayModel, ReplayedChain, Spread, TRADING_DAYS,
    monthly_expiries, trading_days,
};
use vega_domain::{
    Bar, ChainSnapshot, Decimal, Leg, NaiveDate, Price, Quantity, Right, Strategy, TimeDelta,
};
use vega_quant::har;
use vega_testkit::fixtures::{SyntheticChain, test_chain, uvxy_chain};
use vega_testkit::strategies::symbol;

/// `count` weekdays ending on `last`, oldest first.
fn weekdays(last: NaiveDate, count: usize) -> Vec<NaiveDate> {
    let mut days = Vec::with_capacity(count);
    let mut day = last;
    while days.len() < count {
        if day.weekday().num_days_from_monday() < 5 {
            days.push(day);
        }
        day -= TimeDelta::days(1);
    }
    days.reverse();
    days
}

fn bars(ticker: &str, dates: &[NaiveDate], closes: &[Decimal]) -> DailyBars {
    let bars = dates
        .iter()
        .zip(closes)
        .map(|(&date, &close)| {
            let p = Price::new(close).unwrap();
            Bar::new(date, p, p, p, p, Decimal::from(1000)).unwrap()
        })
        .collect();
    DailyBars::new(symbol(ticker), bars).unwrap()
}

/// Thirty closes ending at `spot` on `last`, alternating with spot × e^a,
/// so every daily log return is ±a.
fn alternating(ticker: &str, last: NaiveDate, spot: Decimal, a: f64) -> DailyBars {
    let up = Decimal::try_from(f64::try_from(spot).unwrap() * a.exp()).unwrap();
    let dates = weekdays(last, 30);
    let closes: Vec<Decimal> = (0..30)
        .map(|i| if i % 2 == 1 { spot } else { up })
        .collect();
    bars(ticker, &dates, &closes)
}

/// Every contract of the fixture chain, quoted exactly as in the fixture.
fn assert_reproduces(replayed: &ReplayedChain, fixture: &SyntheticChain) {
    let snapshot: &ChainSnapshot = &replayed.snapshot;
    assert_eq!(snapshot.as_of(), fixture.snapshot.as_of());
    assert_eq!(snapshot.spot(), fixture.snapshot.spot());
    let mut compared = 0;
    for slice in fixture.snapshot.slices() {
        for right in [Right::Call, Right::Put] {
            for row in slice.side(right).rows() {
                let c = row.contract;
                let ours = snapshot
                    .get(c.expiry, c.strike, c.right)
                    .unwrap_or_else(|| panic!("no {:?} {} {}", c.right, c.strike, c.expiry));
                let model = fixture.model_mid(c.expiry, c.strike, c.right).unwrap();
                assert_eq!(
                    (ours.quote.bid(), ours.quote.ask()),
                    (row.quote.bid(), row.quote.ask()),
                    "{:?} {} {} (model {model})",
                    c.right,
                    c.strike,
                    c.expiry
                );
                compared += 1;
            }
        }
    }
    assert_eq!(compared, fixture.snapshot.len());
}

fn trailing(ratio: f64, rate: f64) -> ReplayModel {
    ReplayModel {
        ratio,
        realised: RealisedVol::Trailing { days: 20 },
        rate,
        carry_yield: 0.0,
    }
}

fn unit_steps() -> ChainGrid {
    ChainGrid {
        strike_step: Some(Decimal::ONE),
        ..ChainGrid::default()
    }
}

// Check 1

#[test]
fn m6_02_a_constant_ratio_reproduces_the_f1_chain() {
    // Realised 0.16 × 1.25 = F1's 0.20, at r = 0, on 2026-11-18.
    let fixture = test_chain();
    let day = NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
    let history = alternating(
        "TEST",
        day,
        Decimal::ONE_HUNDRED,
        0.16 / TRADING_DAYS.sqrt(),
    );
    let replay = ModelReplay::new(
        &history,
        trailing(1.25, 0.0),
        unit_steps(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    let chain = replay.day(history.bars().len() - 1).unwrap();
    for vol in &chain.vols {
        assert!((vol.realised - 0.16).abs() < 1e-13, "{vol:?}");
        assert!((vol.implied - 0.20).abs() < 1e-13, "{vol:?}");
    }
    assert_reproduces(&chain, &fixture);
}

#[test]
fn m6_02_a_constant_ratio_reproduces_the_f3_chain() {
    // Realised 0.50 × 2 = F3's 1.00, at r = 0.04, on 2026-11-27: both of
    // F3's expiries.
    let fixture = uvxy_chain();
    let day = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
    let spot: Decimal = "23.41".parse().unwrap();
    let history = alternating("UVXY", day, spot, 0.50 / TRADING_DAYS.sqrt());
    let replay = ModelReplay::new(
        &history,
        trailing(2.0, 0.04),
        unit_steps(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    let chain = replay.day(history.bars().len() - 1).unwrap();
    assert_eq!(
        chain.vols.iter().map(|v| v.expiry).collect::<Vec<_>>()[..2],
        fixture.snapshot.expiries().collect::<Vec<_>>()[..]
    );
    assert_reproduces(&chain, &fixture);
}

/// Returns that vary enough for a HAR fit: a deterministic wobble.
fn wobbly(ticker: &str, last: NaiveDate, count: usize) -> DailyBars {
    let dates = weekdays(last, count);
    let mut level = 50.0_f64;
    let closes: Vec<Decimal> = (0..count)
        .map(|k| {
            let k = k as f64;
            level *= (0.02 * (1.3 * k).sin() + 0.012 * (0.7 * k).cos() + 0.004).exp();
            Decimal::try_from(level).unwrap().round_dp(4)
        })
        .collect();
    bars(ticker, &dates, &closes)
}

#[test]
fn m6_02_the_ratio_holds_on_every_expiry_with_har_and_nothing_later_is_used() {
    let last = NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
    let history = wobbly("TEST", last, 160);
    let model = ReplayModel {
        ratio: 1.3,
        realised: RealisedVol::Har,
        rate: 0.03,
        carry_yield: 0.0,
    };
    let replay = ModelReplay::new(
        &history,
        model,
        ChainGrid::default(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    let index = 120;
    let chain = replay.day(index).unwrap();
    let date = history.bars()[index].date;
    let variances: Vec<f64> = history.log_returns().iter().map(|(_, r)| r * r).collect();
    assert_eq!(
        chain.vols.iter().map(|v| v.expiry).collect::<Vec<_>>(),
        monthly_expiries(date, 3)
    );
    for vol in &chain.vols {
        // M3-05's forecast over the expiry's trading days, made at this
        // close from returns up to it.
        let h = trading_days(vol.expiry.days_from(date));
        let forecast = har::forecast_at(&variances, index - 1, h).unwrap();
        assert_eq!(vol.realised, (forecast * TRADING_DAYS / h as f64).sqrt());
        assert_eq!(vol.implied, 1.3 * vol.realised);
    }
    // The terms differ by expiry, the ratio does not.
    assert_ne!(chain.vols[0].implied, chain.vols[2].implied);

    // Bars after the close change nothing in its chain.
    let mut later = history.bars().to_vec();
    for bar in &mut later[index + 1..] {
        let p = Price::new(bar.close.value() * Decimal::TWO).unwrap();
        *bar = Bar::new(bar.date, p, p, p, p, bar.volume).unwrap();
    }
    let altered = DailyBars::new(symbol("TEST"), later).unwrap();
    let again = ModelReplay::new(
        &altered,
        model,
        ChainGrid::default(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    assert_eq!(again.day(index).unwrap(), chain);
    assert_ne!(
        again.day(index + 1).unwrap(),
        replay.day(index + 1).unwrap()
    );
}

// Check 2

/// A short put spread on the second expiry, short ~5% and long ~10% below
/// spot.
fn put_spread(snapshot: &ChainSnapshot) -> Option<Strategy> {
    let slice = snapshot.slices().get(1)?;
    let spot = snapshot.spot().value();
    let nearest = |target: Decimal| {
        slice
            .puts()
            .rows()
            .min_by_key(|r| (r.contract.strike.value() - target).abs())
            .map(|r| r.contract.clone())
    };
    let short = nearest(spot * Decimal::new(95, 2))?;
    let long = nearest(spot * Decimal::new(90, 2))?;
    if short == long {
        return None;
    }
    Strategy::new([
        Leg::option(short, Quantity::new(-1).unwrap()),
        Leg::option(long, Quantity::new(1).unwrap()),
    ])
    .ok()
}

#[test]
fn m6_02_every_result_is_labelled_synthetic() {
    let history = wobbly("TEST", NaiveDate::from_ymd_opt(2026, 11, 18).unwrap(), 300);
    let rule = Managed {
        entry: put_spread,
        exits: ExitPlan::half_profit_or_21_dte(),
    };
    let never = Managed {
        entry: |_: &ChainSnapshot| None,
        exits: ExitPlan::default(),
    };
    for realised in [RealisedVol::Har, RealisedVol::Trailing { days: 21 }] {
        let model = ReplayModel {
            ratio: 1.2,
            realised,
            rate: 0.04,
            carry_yield: 0.0,
        };
        let replay = ModelReplay::new(
            &history,
            model,
            ChainGrid::default(),
            Spread::default(),
            &BlackScholes,
        )
        .unwrap();

        // Each chain.
        let chains: Vec<ReplayedChain> = replay.chains().filter_map(Result::ok).collect();
        assert!(chains.len() > 200, "{}", chains.len());
        assert!(chains.iter().all(|c| c.fidelity == Fidelity::Synthetic));

        // Each backtest, trading or not.
        for report in [
            replay.backtest(&rule, &Config::default()).unwrap(),
            replay.backtest(&never, &Config::default()).unwrap(),
        ] {
            assert_eq!(report.fidelity, Fidelity::Synthetic);
            assert_eq!(report.backtest.fidelity, Fidelity::Synthetic);
            assert_eq!(report.skipped.len() + chains.len(), history.bars().len());
            let json = serde_json::to_string(&report).unwrap();
            assert_eq!(json.matches(r#""fidelity":"synthetic""#).count(), 2);
            assert!(!json.contains(r#""fidelity":"quoted""#));
        }
        let traded = replay.backtest(&rule, &Config::default()).unwrap();
        assert!(
            traded.backtest.summary.closed >= 3,
            "{:?}",
            traded.backtest.summary
        );
    }

    // Even a history too short to price anything.
    let short = wobbly("TEST", NaiveDate::from_ymd_opt(2026, 11, 18).unwrap(), 5);
    let replay = ModelReplay::new(
        &short,
        trailing(1.0, 0.0),
        ChainGrid::default(),
        Spread::default(),
        &BlackScholes,
    )
    .unwrap();
    let report = replay.backtest(&rule, &Config::default()).unwrap();
    assert_eq!(report.fidelity, Fidelity::Synthetic);
    assert_eq!(report.backtest.fidelity, Fidelity::Synthetic);
    assert_eq!(report.skipped.len(), 5);
    assert!(report.backtest.decisions.is_empty());
}
