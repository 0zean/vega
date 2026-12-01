//! Orders, from a strategy to what the broker may be sent (docs/DESIGN.md
//! sections 5 and 8).
//!
//! **Typestate.** An [`OrderDraft`] is what a strategy becomes when you
//! open a ticket. It turns into a [`ReviewedOrder`] only through
//! [`OrderDraft::review`], which runs every local check and attaches the
//! risk summary you confirmed. A reviewed order has no public constructor
//! and no public fields, so the gateway's `submit`, which takes only a
//! `ReviewedOrder`, cannot be handed an unchecked or unconfirmed order: the
//! compiler refuses it.
//!
//! **Shape.** An order is a quantity of units, each unit a set of legs in
//! lowest-terms ratios: −4 and +6 contracts are 2 units of (sell 2, buy 3).
//! Each leg opens or closes; its side is buy or sell.
//!
//! **Local checks,** mirroring Alpaca's rules (section 9) so a rejection
//! comes before review with a readable reason:
//!
//! 1. An adjusted (non-standard) contract can only be closed.
//! 2. At most [`MAX_LEGS`] legs per order. A larger structure is refused
//!    with a plan to enter it as several orders in sequence, each of which
//!    passes these checks on its own.
//! 3. Every opening short option is covered: a short call by a long call
//!    of the same or a later expiry in the same order, or held and left
//!    open by it ([`OrderDraft::with_holding`], for rolls), or by shares
//!    (in the order or already held, 100 per contract); in a multi-leg
//!    order a short put likewise by a long put. A lone short put is cash-secured,
//!    which is a buying-power question, not a cover one.
//! 4. The account's options approval level allows the structure: 1 for a
//!    covered call or cash-secured put, 2 for long options, 3 for spreads
//!    and anything else with a short option among several.

use rust_decimal::Decimal;
use serde::Serialize;

use crate::{Contract, Instrument, Money, Right, Strategy, Symbol};

/// The most legs Alpaca accepts in one multi-leg order.
pub const MAX_LEGS: usize = 4;

/// Buying or selling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

/// Whether a leg opens a position or closes one held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Open,
    Close,
}

/// One leg of an order: per unit, `ratio` of `instrument` bought or sold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrderLeg {
    pub instrument: Instrument,
    pub side: Side,
    pub intent: Intent,
    /// Per unit of the order, in lowest terms across the legs.
    pub ratio: u32,
}

/// What the account may trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    /// Alpaca's options approval level, 0 to 3.
    pub options_level: u8,
    /// Shares of the underlying held, which can cover short calls.
    pub shares_held: i64,
}

/// The risk you confirmed at review, carried by the order it was for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RiskSummary {
    /// `None` when the loss is unbounded, or for an adjustment to a
    /// position held, whose effect the explorer shows as a curve instead.
    pub max_loss: Option<Money>,
    /// The estimated change in buying power, when known.
    pub buying_power: Option<Money>,
}

/// Which review this is. Each confirmation of an order gets its own, unique
/// across the account's history, and the broker's client order id is made
/// from it: resending one review cannot place a second order, while
/// reviewing the same draft again is a new order. The shell draws it when
/// you confirm; it is never derived from the order's contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ReviewId(u128);

impl ReviewId {
    pub const fn new(value: u128) -> Self {
        Self(value)
    }

    pub fn value(&self) -> u128 {
        self.0
    }
}

/// A plan to enter a structure too large for one order: several orders,
/// in this sequence, each within the leg limit and covered on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SequencedPlan {
    pub orders: Vec<OrderDraft>,
    /// Shown with the plan: what entering in pieces risks.
    pub warning: String,
}

/// Why an order cannot be reviewed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OrderError {
    #[error("an order needs at least one leg")]
    NoLegs,
    #[error("leg {leg} is an adjusted contract, which can only be closed")]
    CloseOnly { leg: usize },
    #[error("{legs} legs is more than the {MAX_LEGS} one order can hold")]
    TooManyLegs {
        legs: usize,
        /// How to enter it as several orders instead, when that is possible.
        plan: Option<SequencedPlan>,
    },
    #[error("leg {leg} is a short option with nothing in the order to cover it")]
    UncoveredShort { leg: usize },
    /// The order closes or rolls away the long that covers a short held.
    #[error("the order leaves a short held without cover")]
    LeavesShortUncovered { contract: Contract },
    #[error("the order needs options level {required}; the account has {level}")]
    LevelTooLow { required: u8, level: u8 },
    #[error("the order has no limit price")]
    NoLimit,
}

/// An order being prepared: unchecked, unconfirmed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrderDraft {
    underlying: Symbol,
    legs: Vec<OrderLeg>,
    quantity: u32,
    /// Net per unit, in dollars per share: positive pays (a debit), negative
    /// receives (a credit). `None` until priced.
    limit: Option<Decimal>,
    /// Long contracts already held that this order leaves open, which can
    /// cover its opening shorts (a roll). Empty unless `with_holding`.
    held: Vec<Held>,
}

/// Greatest common divisor, for lowest terms.
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl OrderDraft {
    /// The order that opens `strategy`: each leg bought if long, sold if
    /// short, the ratio in lowest terms and the quantity their common
    /// factor.
    pub fn open(strategy: &Strategy) -> Self {
        Self::of(strategy, Intent::Open)
    }

    /// The order that closes `strategy`, a position held: each leg sold if
    /// long, bought back if short.
    pub fn close(strategy: &Strategy) -> Self {
        Self::of(strategy, Intent::Close)
    }

    fn of(strategy: &Strategy, intent: Intent) -> Self {
        let units = strategy.units();
        let legs = strategy
            .legs()
            .iter()
            .map(|leg| {
                let long = leg.quantity.is_long();
                let buys = match intent {
                    Intent::Open => long,
                    Intent::Close => !long,
                };
                OrderLeg {
                    instrument: leg.instrument.clone(),
                    side: if buys { Side::Buy } else { Side::Sell },
                    intent,
                    ratio: leg.quantity.abs() / units,
                }
            })
            .collect();
        Self {
            underlying: strategy.underlying().clone(),
            legs,
            quantity: units,
            limit: None,
            held: Vec::new(),
        }
    }

    /// An order of `legs`, each with its whole contract count, put in
    /// lowest terms: how a roll, which closes one leg and opens another,
    /// is built.
    pub fn of_counts(
        underlying: Symbol,
        legs: impl IntoIterator<Item = (Instrument, Side, Intent, u64)>,
    ) -> Self {
        let counted = legs
            .into_iter()
            .map(|(instrument, side, intent, count)| {
                (
                    OrderLeg {
                        instrument,
                        side,
                        intent,
                        ratio: 0,
                    },
                    count,
                )
            })
            .collect();
        Self::from_counts(underlying, counted)
    }

    /// The same order acting on `position`, a strategy held: its long
    /// options that this order does not close can cover the order's
    /// opening shorts, as a roll's new short is covered by the longs it
    /// leaves in place.
    pub fn with_holding(mut self, position: &Strategy) -> Self {
        let quantity = u64::from(self.quantity);
        self.held = position
            .legs()
            .iter()
            .filter_map(|leg| {
                let Instrument::Option(contract) = &leg.instrument else {
                    return None;
                };
                let long = leg.quantity.is_long();
                // Closing a long sells it; closing a short buys it back.
                let closing = if long { Side::Sell } else { Side::Buy };
                let closed: u64 = self
                    .legs
                    .iter()
                    .filter(|l| {
                        l.intent == Intent::Close
                            && l.side == closing
                            && l.instrument == leg.instrument
                    })
                    .map(|l| u64::from(l.ratio) * quantity)
                    .sum();
                let left = u64::from(leg.quantity.abs()).saturating_sub(closed);
                (left > 0).then(|| Held {
                    contract: contract.clone(),
                    long,
                    left,
                })
            })
            .collect();
        self
    }

    /// Legs with their contract counts, put in lowest terms.
    fn from_counts(underlying: Symbol, counted: Vec<(OrderLeg, u64)>) -> Self {
        let common = counted.iter().fold(0, |g, (_, c)| gcd(g, *c)).max(1);
        Self {
            underlying,
            legs: counted
                .into_iter()
                .map(|(leg, count)| OrderLeg {
                    ratio: u32::try_from(count / common).expect("a ratio is below a count"),
                    ..leg
                })
                .collect(),
            quantity: u32::try_from(common).expect("a common factor is below a count"),
            limit: None,
            held: Vec::new(),
        }
    }

    /// The same order at a net limit per unit: positive is a debit.
    pub fn with_limit(mut self, net: Decimal) -> Self {
        self.limit = Some(net);
        self
    }

    pub fn underlying(&self) -> &Symbol {
        &self.underlying
    }

    pub fn legs(&self) -> &[OrderLeg] {
        &self.legs
    }

    /// Units of the leg ratio.
    pub fn quantity(&self) -> u32 {
        self.quantity
    }

    pub fn limit(&self) -> Option<Decimal> {
        self.limit
    }

    /// Every local check, in the order a reader would fix them.
    pub fn validate(&self, permissions: &Permissions) -> Result<(), OrderError> {
        if self.legs.is_empty() {
            return Err(OrderError::NoLegs);
        }
        if let Some(leg) = self.legs.iter().position(|l| {
            l.intent == Intent::Open
                && matches!(&l.instrument, Instrument::Option(c) if !c.is_standard())
        }) {
            return Err(OrderError::CloseOnly { leg });
        }
        let covers = self.covers(permissions);
        if self.legs.len() > MAX_LEGS {
            return Err(OrderError::TooManyLegs {
                legs: self.legs.len(),
                plan: self.plan(&covers.pairs),
            });
        }
        if let Some(&leg) = covers.uncovered.first() {
            return Err(OrderError::UncoveredShort { leg });
        }
        if let Some(contract) = covers.held_uncovered.first() {
            return Err(OrderError::LeavesShortUncovered {
                contract: contract.clone(),
            });
        }
        let required = self.required_level(&covers);
        if required > permissions.options_level {
            return Err(OrderError::LevelTooLow {
                required,
                level: permissions.options_level,
            });
        }
        if self.limit.is_none() {
            return Err(OrderError::NoLimit);
        }
        Ok(())
    }

    /// Checks the order and attaches the risk you confirmed, under the id
    /// of this review: the only way to a [`ReviewedOrder`].
    pub fn review(
        self,
        permissions: &Permissions,
        confirmed: RiskSummary,
        id: ReviewId,
    ) -> Result<ReviewedOrder, OrderError> {
        self.validate(permissions)?;
        Ok(ReviewedOrder {
            draft: self,
            risk: confirmed,
            id,
        })
    }

    fn option_legs(&self) -> impl Iterator<Item = (usize, &OrderLeg, &crate::Contract)> {
        self.legs
            .iter()
            .enumerate()
            .filter_map(|(i, l)| match &l.instrument {
                Instrument::Option(c) => Some((i, l, c)),
                Instrument::Shares(_) => None,
            })
    }

    /// Which shorts are covered, by what, in whole contracts.
    ///
    /// The shorts are the order's opening ones and, for an order on a
    /// position held, the held shorts it does not close; the cover is the
    /// order's opening longs and the held longs it does not close. Shorts
    /// are matched latest expiry first, each to the earliest-expiring
    /// eligible long with cover left, so a long that only a late short can
    /// use is kept for it.
    fn covers(&self, permissions: &Permissions) -> Covers {
        let quantity = u64::from(self.quantity.max(1));
        // (order leg, if any; contract; contracts)
        let mut shorts: Vec<(Option<usize>, &Contract, u64)> = self
            .option_legs()
            .filter(|(_, l, _)| l.intent == Intent::Open && l.side == Side::Sell)
            .map(|(i, l, c)| (Some(i), c, u64::from(l.ratio) * quantity))
            .chain(
                self.held
                    .iter()
                    .filter(|h| !h.long)
                    .map(|h| (None, &h.contract, h.left)),
            )
            .collect();
        shorts.sort_by(|a, b| {
            b.1.expiry
                .cmp(&a.1.expiry)
                .then(a.0.is_none().cmp(&b.0.is_none()))
                .then(a.0.cmp(&b.0))
        });
        let mut longs: Vec<(Option<usize>, &Contract, u64)> = self
            .option_legs()
            .filter(|(_, l, _)| l.side == Side::Buy && l.intent == Intent::Open)
            .map(|(i, l, c)| (Some(i), c, u64::from(l.ratio) * quantity))
            .chain(
                self.held
                    .iter()
                    .filter(|h| h.long)
                    .map(|h| (None, &h.contract, h.left)),
            )
            .collect();
        longs.sort_by(|a, b| {
            a.1.expiry
                .cmp(&b.1.expiry)
                .then(a.0.is_none().cmp(&b.0.is_none()))
                .then(a.0.cmp(&b.0))
        });
        // Shares cover calls, 100 to a contract, in the order or held.
        let shares_in_order: u64 = self
            .legs
            .iter()
            .filter(|l| matches!(l.instrument, Instrument::Shares(_)) && l.side == Side::Buy)
            .map(|l| u64::from(l.ratio) * quantity)
            .sum();
        let held_shares = u64::try_from(permissions.shares_held.max(0)).unwrap_or(0);
        let mut share_cover = (shares_in_order + held_shares) / 100;
        let multi_leg = self.legs.len() > 1;

        let mut out = Covers::default();
        for (short, contract, mut need) in shorts {
            for (long, long_contract, left) in longs.iter_mut() {
                if need == 0 {
                    break;
                }
                if *left == 0
                    || long_contract.right != contract.right
                    || long_contract.expiry < contract.expiry
                {
                    continue;
                }
                let used = need.min(*left);
                *left -= used;
                need -= used;
                if let Some(short) = short {
                    if let Some(long) = *long {
                        out.pairs.push((short, long));
                    }
                    out.by_options.push(short);
                }
            }
            if need > 0 && contract.right == Right::Call {
                let used = need.min(share_cover);
                share_cover -= used;
                need -= used;
            }
            if need == 0 {
                continue;
            }
            match short {
                // A lone short put left uncovered is cash-secured: a buying
                // power question, not a cover one.
                Some(leg) if contract.right == Right::Call || multi_leg => {
                    out.uncovered.push(leg);
                }
                // A held short call left bare is a gap; a held short put
                // left bare becomes cash-secured, as a lone one is.
                None if contract.right == Right::Call => {
                    out.held_uncovered.push(contract.clone());
                }
                Some(_) | None => {}
            }
        }
        out.uncovered.sort_unstable();
        out
    }

    /// Alpaca's approval level for the opening option legs.
    fn required_level(&self, covers: &Covers) -> u8 {
        let opening: Vec<&OrderLeg> = self
            .option_legs()
            .filter(|(_, l, _)| l.intent == Intent::Open)
            .map(|(_, l, _)| l)
            .collect();
        let shorts = opening.iter().filter(|l| l.side == Side::Sell).count();
        let options = self.option_legs().count();
        if opening.is_empty() {
            0
        } else if shorts == 0 {
            2
        } else if !covers.by_options.is_empty() || options > 1 {
            3
        } else {
            1
        }
    }

    /// The order's legs grouped as validation matches them: every short
    /// with the longs that cover it, and each other leg on its own. Every
    /// leg is in exactly one group, groups in the order of their first leg,
    /// legs ascending within each.
    pub fn cover_groups(&self, permissions: &Permissions) -> Vec<Vec<usize>> {
        self.units(&self.covers(permissions).pairs)
    }

    /// Legs joined by a cover, each group labelled by its lowest leg.
    fn units(&self, pairs: &[(usize, usize)]) -> Vec<Vec<usize>> {
        let mut label: Vec<usize> = (0..self.legs.len()).collect();
        loop {
            let mut changed = false;
            for &(a, b) in pairs {
                let low = label[a].min(label[b]);
                for i in [a, b] {
                    if label[i] != low {
                        label[i] = low;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut units: Vec<Vec<usize>> = Vec::new();
        for (i, &l) in label.iter().enumerate() {
            match units.iter_mut().find(|u| label[u[0]] == l) {
                Some(unit) => unit.push(i),
                None => units.push(vec![i]),
            }
        }
        units
    }

    /// The order split into pieces of at most [`MAX_LEGS`] legs, keeping
    /// every short with the longs that cover it, packed first fit in leg
    /// order. `None` when some short needs more legs than one order holds.
    fn plan(&self, pairs: &[(usize, usize)]) -> Option<SequencedPlan> {
        let units = self.units(pairs);
        if units.iter().any(|u| u.len() > MAX_LEGS) {
            return None;
        }
        let mut orders: Vec<Vec<usize>> = Vec::new();
        for unit in units {
            match orders.iter_mut().find(|o| o.len() + unit.len() <= MAX_LEGS) {
                Some(order) => order.extend(unit),
                None => orders.push(unit),
            }
        }
        let quantity = u64::from(self.quantity);
        let drafts: Vec<OrderDraft> = orders
            .into_iter()
            .map(|mut legs| {
                legs.sort_unstable();
                let counted = legs
                    .into_iter()
                    .map(|i| {
                        let leg = self.legs[i].clone();
                        let count = u64::from(leg.ratio) * quantity;
                        (leg, count)
                    })
                    .collect();
                Self {
                    held: self.held.clone(),
                    ..Self::from_counts(self.underlying.clone(), counted)
                }
            })
            .collect();
        let warning = format!(
            "{} legs exceed the {MAX_LEGS} one order can hold, so this enters them as {} orders, \
             one after another, each priced on its own. Until the last fills the position is only \
             partly built, and the prices may move between them.",
            self.legs.len(),
            drafts.len()
        );
        Some(SequencedPlan {
            orders: drafts,
            warning,
        })
    }
}

/// How the opening shorts of an order are covered.
#[derive(Debug, Default)]
struct Covers {
    /// (short leg, long leg) for each long a short draws cover from.
    pairs: Vec<(usize, usize)>,
    /// Shorts covered, at least in part, by long options.
    by_options: Vec<usize>,
    /// Shorts with cover missing, ascending.
    uncovered: Vec<usize>,
    /// Held shorts the order leaves without cover.
    held_uncovered: Vec<Contract>,
}

/// An option of a position held that an order leaves open.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Held {
    contract: Contract,
    long: bool,
    /// Contracts still held once the order fills.
    left: u64,
}

/// An order that passed every local check, with the risk you confirmed.
/// Only [`OrderDraft::review`] makes one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewedOrder {
    draft: OrderDraft,
    risk: RiskSummary,
    id: ReviewId,
}

impl ReviewedOrder {
    pub fn order(&self) -> &OrderDraft {
        &self.draft
    }

    pub fn risk(&self) -> &RiskSummary {
        &self.risk
    }

    /// The review this order came from. A clone is the same review.
    pub fn id(&self) -> ReviewId {
        self.id
    }

    /// The net limit per unit: set, since review requires it.
    pub fn limit(&self) -> Decimal {
        self.draft.limit.expect("a reviewed order has a limit")
    }
}

/// An order the broker accepted.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubmittedOrder {
    pub order: ReviewedOrder,
    /// The broker's id for it.
    pub broker_id: String,
    /// The id it was sent under, made from the review.
    pub client_order_id: String,
    /// The broker id of the order this one replaced, if it is a replacement.
    pub replaces: Option<String>,
}
