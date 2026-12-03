//! Account activities folded into the positions Vega holds (docs/DESIGN.md
//! sections 8 and 9).
//!
//! Assignment, exercise and expiry never reach the trade stream: Alpaca
//! reports them only as account activities, polled over REST, and in paper
//! only the next day. A [`Book`] holds what the journal says is open, per
//! strategy and leg with its cost, and [`Book::reconcile`] applies each
//! activity once:
//!
//! - **Assignment** of k short contracts removes them and books the shares
//!   they deliver at the strike: a short call delivers −100k shares, a
//!   short put +100k.
//! - **Exercise** of k long contracts does the same from the long side: a
//!   call +100k shares, a put −100k.
//! - **Expiry** removes the number of contracts the activity states, oldest
//!   holding first, so two contracts of which one was assigned and one
//!   expired come out right whichever activity is applied first.
//!
//! A removed option realises its premium: what it cost to open, with the
//! sign reversed, so a short realises its credit and a long loses its
//! debit. The shares are costed at the strike. Delivered against shares of
//! the opposite sign they close them, in the option's own strategy first
//! and then wherever else they are held, and the difference between what
//! the closed shares cost and the strike is realised: a covered call
//! assigned leaves no shares and the gain on them, not a long and a short
//! side by side. What is left over joins the option's strategy. They are
//! made from the contract's own terms rather than from
//! the share trade (`OPTRD`) Alpaca posts beside the event, which is
//! acknowledged and otherwise ignored, so an event and its trade are never
//! counted twice.
//!
//! Each activity is applied once, by id: reconciling the same activities
//! again changes nothing. One that names a contract the book does not hold,
//! or an adjusted contract whose delivery cannot be read from its terms, is
//! left unmatched and not marked applied, so it is tried again next time.

use std::collections::BTreeSet;

use vega_domain::{
    Contract, Decimal, Deliverable, Instrument, Money, NaiveDate, OccSymbol, Right, Symbol,
    TimeDelta, Timestamp, is_weekday, market_date, new_york_time,
};

/// When activities are read every weekday: the open, 09:30 New York. In
/// paper an event appears the day after it happened, so this is where a
/// paper account's are found.
pub const OPEN_POLL: (u32, u32) = (9, 30);

/// When they are read again on a day a held contract expires: 21:15 New
/// York, assignments being posted at about nine.
pub const EXPIRY_POLL: (u32, u32) = (21, 15);

/// Whether a time activities are read at lies after `last`, the last time
/// they were, and no later than `now`: a weekday's open, or 21:15 on one
/// of `expiries`, the days a held contract expires. Each such time is
/// answered once, late when nobody was there to ask at it.
///
/// Holidays are not known here: on one, the open's poll finds nothing new.
pub fn poll_due(last: Timestamp, now: Timestamp, expiries: &[NaiveDate]) -> bool {
    if now <= last {
        return false;
    }
    // A week always holds an open.
    if now - last > TimeDelta::days(7) {
        return true;
    }
    let within = |at: Option<Timestamp>| at.is_some_and(|at| last < at && at <= now);
    market_date(last)
        .iter_days()
        .take_while(|day| *day <= market_date(now))
        .any(|day| {
            (is_weekday(day) && within(new_york_time(day, OPEN_POLL.0, OPEN_POLL.1)))
                || (expiries.contains(&day)
                    && within(new_york_time(day, EXPIRY_POLL.0, EXPIRY_POLL.1)))
        })
}

/// Which strategy a holding belongs to: the journal's id, or `None` when
/// ungrouped.
pub type StrategyKey = Option<i64>;

/// What an activity records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    /// `OPASN`: short contracts assigned.
    Assignment,
    /// Long contracts exercised. Alpaca's API reference and example payload
    /// spell it `OPEXC`; its account-activities guide says `OPXRC`.
    Exercise,
    /// `OPEXP`: contracts expired.
    Expiry,
    /// `OPTRD`: the share trade an exercise or assignment creates.
    ShareTrade,
}

impl ActivityKind {
    /// The kind for Alpaca's activity code, `None` for codes that are not
    /// option events.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "OPASN" => Some(Self::Assignment),
            "OPEXC" | "OPXRC" => Some(Self::Exercise),
            "OPEXP" => Some(Self::Expiry),
            "OPTRD" => Some(Self::ShareTrade),
            _ => None,
        }
    }
}

/// One account activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// Alpaca's id, unique per activity.
    pub id: String,
    pub kind: ActivityKind,
    pub date: NaiveDate,
    /// The OCC option symbol, or the underlying for a share trade.
    pub symbol: String,
    /// Contracts (or shares). Only the size is used: whether a holding is
    /// long or short decides the direction, since Alpaca states no sign
    /// convention.
    pub qty: Decimal,
}

/// An open position in one instrument within one strategy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    pub strategy: StrategyKey,
    pub instrument: Instrument,
    /// Contracts or shares, negative when short.
    pub quantity: i64,
    /// Cash paid to open it, negative for a credit received.
    pub cost: Money,
}

/// Why an option left the book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Assigned,
    Exercised,
    Expired,
    /// Shares closed by the shares an assignment or exercise delivered.
    /// The entry's `contract` is the option that delivered them and its
    /// `quantity` the shares closed, signed as they were held.
    SharesClosed,
}

/// Profit or loss made final by an activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Realised {
    pub activity_id: String,
    pub date: NaiveDate,
    pub strategy: StrategyKey,
    pub contract: Contract,
    /// Contracts removed, signed as they were held; for
    /// [`Cause::SharesClosed`], shares.
    pub quantity: i64,
    pub cause: Cause,
    pub amount: Money,
}

/// What one reconciliation did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconciliation {
    /// Activities applied now, in the order applied.
    pub applied: Vec<String>,
    /// Activities that matched nothing held; they will be tried again.
    pub unmatched: Vec<String>,
    pub realised: Vec<Realised>,
}

impl Reconciliation {
    pub fn changed(&self) -> bool {
        !self.applied.is_empty()
    }
}

/// The positions Vega holds, and the activities already applied to them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Book {
    holdings: Vec<Holding>,
    applied: BTreeSet<String>,
    realised: Vec<Realised>,
}

impl Book {
    /// A book of `holdings`, with `applied` the ids of activities already in
    /// them (from the journal).
    pub fn new(holdings: Vec<Holding>, applied: impl IntoIterator<Item = String>) -> Self {
        Self {
            holdings,
            applied: applied.into_iter().collect(),
            realised: Vec::new(),
        }
    }

    pub fn holdings(&self) -> &[Holding] {
        &self.holdings
    }

    /// Everything realised by activities, in the order applied.
    pub fn realised(&self) -> &[Realised] {
        &self.realised
    }

    pub fn applied(&self) -> &BTreeSet<String> {
        &self.applied
    }

    /// Applies each activity not yet applied, oldest first (by date, then
    /// id).
    pub fn reconcile(&mut self, activities: &[Activity]) -> Reconciliation {
        let mut pending: Vec<&Activity> = activities
            .iter()
            .filter(|a| !self.applied.contains(&a.id))
            .collect();
        pending.sort_by(|a, b| (a.date, &a.id).cmp(&(b.date, &b.id)));
        pending.dedup_by(|a, b| a.id == b.id);

        let mut done = Reconciliation::default();
        for activity in pending {
            let realised = match activity.kind {
                ActivityKind::ShareTrade => Some(Vec::new()),
                ActivityKind::Assignment => self.deliver(activity, Cause::Assigned),
                ActivityKind::Exercise => self.deliver(activity, Cause::Exercised),
                ActivityKind::Expiry => self.expire(activity),
            };
            match realised {
                Some(realised) => {
                    self.applied.insert(activity.id.clone());
                    done.applied.push(activity.id.clone());
                    self.realised.extend(realised.iter().cloned());
                    done.realised.extend(realised);
                }
                None => done.unmatched.push(activity.id.clone()),
            }
        }
        done
    }

    /// Assignment or exercise: removes contracts from the side that can be
    /// assigned (shorts) or exercised (longs), oldest holding first, and
    /// books the shares they deliver in the same strategy.
    fn deliver(&mut self, activity: &Activity, cause: Cause) -> Option<Vec<Realised>> {
        let symbol = OccSymbol::parse(&activity.symbol).ok()?;
        let mut left = contracts(activity.qty)?;
        let short = cause == Cause::Assigned;
        let held = self.matching(&symbol, |q| if short { q < 0 } else { q > 0 });
        if held.is_empty() {
            return None;
        }
        // Only standard contracts match, so delivery is 100 shares each.
        let contract = option_of(&self.holdings[held[0]].instrument).clone();
        let available: i64 = held.iter().map(|&i| self.holdings[i].quantity.abs()).sum();
        if available < left {
            return None;
        }

        let mut realised = Vec::new();
        let mut shares: Vec<(StrategyKey, i64)> = Vec::new();
        for i in held {
            if left == 0 {
                break;
            }
            let take = left.min(self.holdings[i].quantity.abs());
            left -= take;
            let signed = if short { -take } else { take };
            let (strategy, amount) = self.remove(i, signed);
            realised.push(Realised {
                activity_id: activity.id.clone(),
                date: activity.date,
                strategy,
                contract: contract.clone(),
                quantity: signed,
                cause,
                amount,
            });
            // A call delivers shares to its long side; a put takes them.
            let per = i64::from(contract.multiplier.get());
            let delivered = match contract.right {
                Right::Call => signed * per,
                Right::Put => -signed * per,
            };
            shares.push((strategy, delivered));
        }
        for (strategy, quantity) in shares {
            for (closed_in, closed, amount) in self.deliver_shares(strategy, &contract, quantity) {
                realised.push(Realised {
                    activity_id: activity.id.clone(),
                    date: activity.date,
                    strategy: closed_in,
                    contract: contract.clone(),
                    quantity: closed,
                    cause: Cause::SharesClosed,
                    amount,
                });
            }
        }
        self.holdings.retain(|h| h.quantity != 0);
        Some(realised)
    }

    /// Expiry: removes the contracts the activity states, oldest holding
    /// first. More than are held matches nothing.
    fn expire(&mut self, activity: &Activity) -> Option<Vec<Realised>> {
        let symbol = OccSymbol::parse(&activity.symbol).ok()?;
        let mut left = contracts(activity.qty)?;
        let held = self.matching(&symbol, |_| true);
        let available: i64 = held.iter().map(|&i| self.holdings[i].quantity.abs()).sum();
        if held.is_empty() || available < left {
            return None;
        }
        let mut realised = Vec::new();
        for i in held {
            if left == 0 {
                break;
            }
            let take = left.min(self.holdings[i].quantity.abs());
            left -= take;
            let quantity = take * self.holdings[i].quantity.signum();
            let contract = option_of(&self.holdings[i].instrument).clone();
            let (strategy, amount) = self.remove(i, quantity);
            realised.push(Realised {
                activity_id: activity.id.clone(),
                date: activity.date,
                strategy,
                contract,
                quantity,
                cause: Cause::Expired,
                amount,
            });
        }
        self.holdings.retain(|h| h.quantity != 0);
        Some(realised)
    }

    /// Indices of option holdings in `symbol` whose quantity passes `side`,
    /// in book order.
    fn matching(&self, symbol: &OccSymbol, side: impl Fn(i64) -> bool) -> Vec<usize> {
        self.holdings
            .iter()
            .enumerate()
            .filter(|(_, h)| match &h.instrument {
                Instrument::Option(c) => occ_of(c).as_ref() == Some(symbol) && side(h.quantity),
                Instrument::Shares(_) => false,
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Takes `quantity` (same sign as held) out of holding `i`, with its
    /// share of the cost, and returns the strategy and the premium realised.
    fn remove(&mut self, i: usize, quantity: i64) -> (StrategyKey, Money) {
        let holding = &mut self.holdings[i];
        // Multiplied before it is divided, so a third of a cost that
        // divides evenly is exact. What stays is the rest, to the cent.
        let cost = Money::new(
            holding.cost.amount() * Decimal::from(quantity) / Decimal::from(holding.quantity),
        );
        holding.quantity -= quantity;
        holding.cost = holding.cost - cost;
        (holding.strategy, -cost)
    }

    /// Books `quantity` shares delivered by `contract` at its strike, for
    /// the strategy the option was in. Shares of the opposite sign are
    /// closed first, that strategy's and then any other's, each closing
    /// returned as (strategy, shares closed as held, amount realised); what
    /// is left joins the strategy.
    fn deliver_shares(
        &mut self,
        strategy: StrategyKey,
        contract: &Contract,
        quantity: i64,
    ) -> Vec<(StrategyKey, i64, Money)> {
        let strike = contract.strike.value();
        let shares = Instrument::Shares(contract.underlying.clone());
        let mut opposite: Vec<usize> = self
            .holdings
            .iter()
            .enumerate()
            .filter(|(_, h)| h.instrument == shares && h.quantity.signum() == -quantity.signum())
            .map(|(i, _)| i)
            .collect();
        // The option's own strategy first; the sort is stable, so the rest
        // stay in book order.
        opposite.sort_by_key(|&i| self.holdings[i].strategy != strategy);

        let mut left = quantity;
        let mut closings = Vec::new();
        for i in opposite {
            if left == 0 {
                break;
            }
            let take = left.abs().min(self.holdings[i].quantity.abs());
            let closed = take * self.holdings[i].quantity.signum();
            // The shares held leave at what they cost; the delivery that
            // closes them is `-closed` shares at the strike.
            let (closed_in, released) = self.remove(i, closed);
            let delivered = Decimal::from(-closed) * strike;
            closings.push((closed_in, closed, Money::new(released.amount() - delivered)));
            left += closed;
        }
        if left != 0 {
            let cost = Money::new(Decimal::from(left) * strike);
            self.add_shares(strategy, &contract.underlying, left, cost);
        }
        closings
    }

    fn add_shares(&mut self, strategy: StrategyKey, symbol: &Symbol, quantity: i64, cost: Money) {
        let shares = Instrument::Shares(symbol.clone());
        match self
            .holdings
            .iter_mut()
            .find(|h| h.strategy == strategy && h.instrument == shares)
        {
            Some(holding) => {
                holding.quantity += quantity;
                holding.cost = holding.cost + cost;
            }
            None => self.holdings.push(Holding {
                strategy,
                instrument: shares,
                quantity,
                cost,
            }),
        }
    }
}

/// The OCC symbol of a standard contract; an adjusted series trades under a
/// root the contract does not keep, so it has none here.
fn occ_of(contract: &Contract) -> Option<OccSymbol> {
    if contract.deliverable != Deliverable::Standard {
        return None;
    }
    OccSymbol::new(
        contract.underlying.clone(),
        contract.expiry,
        contract.right,
        contract.strike,
    )
    .ok()
}

fn option_of(instrument: &Instrument) -> &Contract {
    match instrument {
        Instrument::Option(contract) => contract,
        Instrument::Shares(_) => unreachable!("only option holdings are matched"),
    }
}

/// A whole, positive number of contracts.
fn contracts(qty: Decimal) -> Option<i64> {
    let n = qty.abs();
    if n.fract() != Decimal::ZERO || n.is_zero() {
        return None;
    }
    i64::try_from(n).ok()
}
