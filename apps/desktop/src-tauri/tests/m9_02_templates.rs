//! Plan unit M9-02, the shell's side: the six templates with their
//! defaults on the offline fixtures and on a live chain. Check numbers
//! refer to docs/PLAN.md. The rules themselves are
//! `crates/vega-analytics/tests/m9_02_template_defaults.rs`, and the
//! picker's side is `apps/desktop/ui/tests/templates.test.tsx`.

use vega_analytics::templates::TemplateKind;
use vega_app::analysis::Entry;
use vega_desktop::codegen::{f3_shell, fixture_request};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{
    AnalysisSource, AnalyzeRequest, ChainRequest, ChainView, FixtureView, LegRequest, PresetView,
    TemplateView,
};
use vega_desktop::fixtures::Fixtures;
use vega_domain::{Environment, Instrument, Right, Strategy};
use vega_testkit::strategies::f4;

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

/// A strategy's legs as `(quantity, expiry, right, strike)`.
fn legs(strategy: &Strategy) -> Vec<(i32, String, Right, f64)> {
    strategy
        .legs()
        .iter()
        .map(|leg| match &leg.instrument {
            Instrument::Option(c) => (
                leg.quantity.get(),
                c.expiry.to_string(),
                c.right,
                c.strike.as_f64(),
            ),
            Instrument::Shares(_) => panic!("a template has no shares"),
        })
        .collect()
}

/// The template `kind` on the offline fixture `id`.
fn on_fixture(id: &str, kind: TemplateKind) -> Vec<(i32, String, Right, f64)> {
    let fixtures = Fixtures::load();
    let fixture = fixtures.get(id).unwrap();
    let preset = fixture.preset(kind.id()).unwrap();
    assert_eq!(preset.entry, Entry::Mid, "{kind:?} is entered at mid");
    legs(&preset.template.build(&fixture.chain).unwrap())
}

fn fixture_view(id: &str) -> FixtureView {
    commands::load_fixture(&vega_desktop::codegen::fixture_shell(), id).unwrap()
}

fn preset<'a>(view: &'a FixtureView, id: &str) -> &'a PresetView {
    view.presets.iter().find(|p| p.id == id).unwrap()
}

const DEC: &str = "2026-12-18";
const JAN: &str = "2027-01-15";
use Right::{Call, Put};

// Check 1

#[test]
fn m9_02_on_test_the_defaults_are_the_plans_strikes() {
    let dec = || DEC.to_string();
    assert_eq!(
        on_fixture("test", TemplateKind::Straddle),
        [(1, dec(), Call, 100.0), (1, dec(), Put, 100.0)]
    );
    assert_eq!(
        on_fixture("test", TemplateKind::Strangle),
        [(-1, dec(), Put, 94.0), (-1, dec(), Call, 106.0)]
    );
    assert_eq!(
        on_fixture("test", TemplateKind::Vertical),
        [(1, dec(), Call, 100.0), (-1, dec(), Call, 106.0)]
    );
    assert_eq!(
        on_fixture("test", TemplateKind::IronCondor),
        [
            (1, dec(), Put, 89.0),
            (-1, dec(), Put, 94.0),
            (-1, dec(), Call, 106.0),
            (1, dec(), Call, 111.0),
        ]
    );
}

// Check 2

#[test]
fn m9_02_on_f3_the_defaults_are_the_plans_strikes_and_the_back_ratio_is_f4() {
    let (dec, jan) = (|| DEC.to_string(), || JAN.to_string());
    assert_eq!(
        on_fixture("uvxy", TemplateKind::Strangle),
        [(-1, dec(), Put, 18.0), (-1, dec(), Call, 29.0)]
    );
    assert_eq!(
        on_fixture("uvxy", TemplateKind::Calendar),
        [(-1, dec(), Call, 23.0), (1, jan(), Call, 23.0)]
    );
    assert_eq!(
        on_fixture("uvxy", TemplateKind::CalendarBackRatio),
        legs(&f4())
    );
}

// Check 3

#[test]
fn m9_02_a_chain_with_one_expiry_disables_both_calendars_with_the_reason() {
    // TEST lists one expiry.
    let view = fixture_view("test");
    for kind in [TemplateKind::Calendar, TemplateKind::CalendarBackRatio] {
        let offered = preset(&view, kind.id());
        assert!(offered.template);
        assert_eq!(
            offered.reason.as_deref(),
            Some("a calendar needs a later expiry than 2026-12-18, and the chain lists none"),
        );
        assert!(
            Fixtures::load()
                .get("test")
                .unwrap()
                .preset(kind.id())
                .is_none()
        );
    }
    // The other four have no reason, and on UVXY's two expiries none has.
    for kind in [
        TemplateKind::Straddle,
        TemplateKind::Strangle,
        TemplateKind::Vertical,
        TemplateKind::IronCondor,
    ] {
        assert_eq!(preset(&view, kind.id()).reason, None, "{kind:?}");
    }
    let uvxy = fixture_view("uvxy");
    for kind in TemplateKind::ALL {
        assert_eq!(preset(&uvxy, kind.id()).reason, None, "{kind:?}");
    }
}

// Check 4

fn live_chain() -> (
    Shell<vega_desktop::codegen::StoppedClock, vega_desktop::codegen::FixedBroker>,
    ChainView,
) {
    let shell = f3_shell(Environment::Paper, Vec::new());
    let view = block(commands::load_chain(
        &shell,
        &ChainRequest {
            underlying: "UVXY".into(),
            include_nonstandard: false,
        },
    ))
    .unwrap();
    (shell, view)
}

fn template(view: &ChainView, kind: TemplateKind) -> &TemplateView {
    view.templates.iter().find(|t| t.id == kind.id()).unwrap()
}

#[test]
fn m9_02_a_live_chain_lists_the_six_templates_with_their_legs() {
    let (_, view) = live_chain();
    let ids: Vec<&str> = view.templates.iter().map(|t| t.id.as_str()).collect();
    let all: Vec<&str> = TemplateKind::ALL.iter().map(|k| k.id()).collect();
    assert_eq!(ids, all);
    let labels: Vec<&str> = view.templates.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Straddle",
            "Strangle",
            "Vertical",
            "Iron condor",
            "Calendar",
            "Calendar back ratio"
        ]
    );
    // Each has legs or a reason, never both and never neither.
    for t in &view.templates {
        assert_eq!(t.legs.is_empty(), t.reason.is_some(), "{}", t.id);
    }
    // The live F3 chain is F3 itself: the back ratio is F4, by OCC symbol.
    let ratio = template(&view, TemplateKind::CalendarBackRatio);
    let named: Vec<(&str, i32)> = ratio
        .legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.leg.quantity))
        .collect();
    assert_eq!(
        named,
        [("UVXY261218C00025000", -2), ("UVXY270115C00030000", 3)]
    );
}

#[test]
fn m9_02_a_template_picked_on_a_live_chain_is_analysed_with_those_legs_at_mid() {
    let (shell, view) = live_chain();
    for t in view.templates.iter().filter(|t| t.reason.is_none()) {
        let request = AnalyzeRequest {
            source: AnalysisSource::Live {
                underlying: "UVXY".into(),
                legs: t
                    .legs
                    .iter()
                    .map(|l| LegRequest {
                        symbol: l.symbol.clone(),
                        quantity: l.leg.quantity,
                        entry: None,
                    })
                    .collect(),
            },
            ..fixture_request("uvxy", "calendar_back_ratio")
        };
        let resolved = commands::resolve(&shell, &request).unwrap();
        assert_eq!(resolved.request.entry, Entry::Mid, "{}", t.id);
        // The strategy analysed has exactly the template's legs.
        let analysed = legs(&resolved.request.strategy);
        let offered: Vec<_> = t
            .legs
            .iter()
            .map(|l| {
                (
                    l.leg.quantity,
                    l.leg.expiry.clone().unwrap(),
                    match l.leg.right.unwrap() {
                        vega_desktop::dto::RightView::Call => Call,
                        vega_desktop::dto::RightView::Put => Put,
                    },
                    l.leg.strike.unwrap(),
                )
            })
            .collect();
        assert_eq!(analysed, offered, "{}", t.id);
        // And it analyses.
        block(commands::analyze(&shell, &request)).unwrap();
    }
}

// Check 5

#[test]
fn m9_02_f1_and_f2_stay_available_offline_under_their_own_names_with_their_entries() {
    let view = fixture_view("test");
    let own: Vec<(&str, &str)> = view
        .presets
        .iter()
        .filter(|p| !p.template)
        .map(|p| (p.id.as_str(), p.label.as_str()))
        .collect();
    assert_eq!(
        own,
        [
            ("iron_condor", "Iron condor"),
            ("straddle", "Long straddle")
        ]
    );
    // They come first, so the screen still opens on F1.
    assert_eq!(view.presets[0].id, "iron_condor");
    let fixtures = Fixtures::load();
    let test = fixtures.get("test").unwrap();
    for id in ["iron_condor", "straddle"] {
        assert!(
            matches!(test.preset(id).unwrap().entry, Entry::Cost(_)),
            "{id}"
        );
    }
    // The template of the same shape is another strategy: its own strikes,
    // entered at mid.
    assert_ne!(
        legs(
            &test
                .preset("iron_condor")
                .unwrap()
                .template
                .build(&test.chain)
                .unwrap()
        ),
        on_fixture("test", TemplateKind::IronCondor)
    );
    // F4 stays on UVXY under its own name.
    let uvxy = fixture_view("uvxy");
    assert_eq!(uvxy.presets[0].id, "calendar_back_ratio");
    assert!(!uvxy.presets[0].template);
}
