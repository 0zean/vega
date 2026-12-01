//! Plan unit M1-06: the shell's `load_account` command. Check numbers refer
//! to docs/PLAN.md; check 3 itself is the UI test in `topbar.test.tsx`,
//! which reads the `fixtures/ipc/account.json` these functions generate.

use vega_app::ports::{AccountSource, Balances, PortError};
use vega_desktop::codegen::{StoppedClock, account_view, fixture_account};
use vega_desktop::commands::{Shell, load_account};
use vega_desktop::dto::{AccountView, BalancesView, EnvironmentView, IpcError};
use vega_domain::{Environment, Timestamp};

fn clock() -> StoppedClock {
    StoppedClock(Timestamp::from_timestamp(1_795_000_000, 0).unwrap())
}

struct Failing;

impl AccountSource for Failing {
    async fn balances(&self) -> Result<Balances, PortError> {
        Err(PortError::new("Alpaca refused the API keys (401)"))
    }

    async fn positions(&self) -> Result<Vec<vega_app::ports::PositionLeg>, PortError> {
        Err(PortError::new("Alpaca refused the API keys (401)"))
    }
}

// Not a Tokio test: `account_view` drives the command on its own runtime, as
// the code generator does.
#[test]
fn m1_06_load_account_serves_the_mapped_balances_and_the_environment() {
    let view = account_view();

    assert_eq!(
        view,
        AccountView {
            environment: EnvironmentView::Paper,
            balances: Some(BalancesView {
                net_liquidation: 48210.55,
                day_pnl: 184.25,
                cash: 21310.55,
                buying_power: 96421.10,
                options_buying_power: Some(18210.40),
            }),
            live_trading: false,
        }
    );

    let live = Shell::with_account(clock(), Environment::Live, Some(fixture_account()));
    assert_eq!(
        tauri::async_runtime::block_on(load_account(&live))
            .unwrap()
            .environment,
        EnvironmentView::Live
    );
}

#[tokio::test]
async fn m1_06_with_no_keys_saved_there_are_no_balances_but_still_an_environment() {
    let shell = Shell::new(clock());
    assert_eq!(
        load_account(&shell).await.unwrap(),
        AccountView {
            environment: EnvironmentView::Paper,
            balances: None,
            live_trading: false,
        }
    );
}

#[tokio::test]
async fn m1_06_an_account_failure_is_a_data_error() {
    let shell = Shell::with_account(clock(), Environment::Paper, Some(Failing));
    assert_eq!(
        load_account(&shell).await,
        Err(IpcError::Data {
            message: "Alpaca refused the API keys (401)".to_string()
        })
    );
}
