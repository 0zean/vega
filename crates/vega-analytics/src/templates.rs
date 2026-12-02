//! Named strategy shapes, built from a chain.
//!
//! A template is data: a shape and its parameters. [`Template::build`] is a
//! pure function of the template and a chain, so adding a shape touches
//! nothing else (docs/DESIGN.md section 5). The shape is checked before the
//! chain is consulted, so a malformed template is reported as such even when
//! its strikes are also missing.

use vega_domain::{ChainSnapshot, Expiry, Leg, Quantity, Right, Strategy, StrategyError, Strike};

/// Bought or sold, for shapes that are traded both ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Long,
    Short,
}

impl Direction {
    fn sign(self) -> i32 {
        match self {
            Self::Long => 1,
            Self::Short => -1,
        }
    }
}

/// One side of a ratio: which expiry and strike, and how many contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RatioLeg {
    pub expiry: Expiry,
    pub strike: Strike,
    pub contracts: u32,
}

/// A strategy shape with its parameters. Each builds one unit unless it
/// states quantities itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Template {
    /// Sold put spread plus sold call spread: +1 put `long_put`, −1 put
    /// `short_put`, −1 call `short_call`, +1 call `long_call`. The two short
    /// strikes may coincide (an iron butterfly).
    IronCondor {
        expiry: Expiry,
        long_put: Strike,
        short_put: Strike,
        short_call: Strike,
        long_call: Strike,
    },
    /// A call and a put at one strike.
    Straddle {
        expiry: Expiry,
        strike: Strike,
        direction: Direction,
    },
    /// A put below and a call above.
    Strangle {
        expiry: Expiry,
        put: Strike,
        call: Strike,
        direction: Direction,
    },
    /// +1 at `long`, −1 at `short`, same right and expiry. Which strike is
    /// lower decides bull or bear.
    Vertical {
        expiry: Expiry,
        right: Right,
        long: Strike,
        short: Strike,
    },
    /// −1 near-dated, +1 later-dated, same right and strike.
    Calendar {
        right: Right,
        strike: Strike,
        short_expiry: Expiry,
        long_expiry: Expiry,
    },
    /// More contracts bought later-dated than sold near-dated, same right:
    /// −`short.contracts` at the short leg, +`long.contracts` at the long.
    CalendarBackRatio {
        right: Right,
        short: RatioLeg,
        long: RatioLeg,
    },
}

/// Why a template cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("no {right:?} {strike} expiring {expiry} in the chain")]
    NoSuchContract {
        expiry: Expiry,
        strike: Strike,
        right: Right,
    },
    /// Strikes in the wrong order, or two that must differ are equal.
    #[error("the strikes are not in the order this shape needs")]
    InvalidWings,
    /// The later-dated leg does not expire after the near-dated one.
    #[error("the long leg must expire after the short leg")]
    ExpiryOrder,
    /// A back ratio needs a non-zero short side and more contracts long.
    #[error("a back ratio needs more contracts long than short, and at least one short")]
    InvalidRatio,
    #[error(transparent)]
    Strategy(#[from] StrategyError),
}

/// A leg to look up: expiry, strike, right, signed quantity.
type Spec = (Expiry, Strike, Right, i32);

impl Template {
    pub fn build(&self, chain: &ChainSnapshot) -> Result<Strategy, TemplateError> {
        let specs = self.specs()?;
        let legs = specs
            .into_iter()
            .map(|(expiry, strike, right, quantity)| {
                let row =
                    chain
                        .get(expiry, strike, right)
                        .ok_or(TemplateError::NoSuchContract {
                            expiry,
                            strike,
                            right,
                        })?;
                let quantity = Quantity::new(quantity).map_err(|_| TemplateError::InvalidRatio)?;
                Ok(Leg::option(row.contract.clone(), quantity))
            })
            .collect::<Result<Vec<_>, TemplateError>>()?;
        Ok(Strategy::new(legs)?)
    }

    /// The legs this template asks for, once its shape is known to be valid.
    fn specs(&self) -> Result<Vec<Spec>, TemplateError> {
        use Right::{Call, Put};
        let ordered = |valid: bool| {
            if valid {
                Ok(())
            } else {
                Err(TemplateError::InvalidWings)
            }
        };

        match *self {
            Self::IronCondor {
                expiry,
                long_put,
                short_put,
                short_call,
                long_call,
            } => {
                ordered(long_put < short_put && short_put <= short_call && short_call < long_call)?;
                Ok(vec![
                    (expiry, long_put, Put, 1),
                    (expiry, short_put, Put, -1),
                    (expiry, short_call, Call, -1),
                    (expiry, long_call, Call, 1),
                ])
            }
            Self::Straddle {
                expiry,
                strike,
                direction,
            } => {
                let n = direction.sign();
                Ok(vec![(expiry, strike, Call, n), (expiry, strike, Put, n)])
            }
            Self::Strangle {
                expiry,
                put,
                call,
                direction,
            } => {
                ordered(put < call)?;
                let n = direction.sign();
                Ok(vec![(expiry, put, Put, n), (expiry, call, Call, n)])
            }
            Self::Vertical {
                expiry,
                right,
                long,
                short,
            } => {
                ordered(long != short)?;
                Ok(vec![(expiry, long, right, 1), (expiry, short, right, -1)])
            }
            Self::Calendar {
                right,
                strike,
                short_expiry,
                long_expiry,
            } => {
                if long_expiry <= short_expiry {
                    return Err(TemplateError::ExpiryOrder);
                }
                Ok(vec![
                    (short_expiry, strike, right, -1),
                    (long_expiry, strike, right, 1),
                ])
            }
            Self::CalendarBackRatio { right, short, long } => {
                if long.expiry <= short.expiry {
                    return Err(TemplateError::ExpiryOrder);
                }
                if short.contracts == 0 || long.contracts <= short.contracts {
                    return Err(TemplateError::InvalidRatio);
                }
                let count = |n: u32| i32::try_from(n).map_err(|_| TemplateError::InvalidRatio);
                Ok(vec![
                    (short.expiry, short.strike, right, -count(short.contracts)?),
                    (long.expiry, long.strike, right, count(long.contracts)?),
                ])
            }
        }
    }
}

/// The six shapes the template picker offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateKind {
    Straddle,
    Strangle,
    Vertical,
    IronCondor,
    Calendar,
    CalendarBackRatio,
}

/// A default expiry is the first at least this many calendar days out.
pub const DEFAULT_MIN_DAYS: i64 = 21;
/// An iron condor's wings sit this fraction of spot beyond its shorts.
pub const WING_FRACTION: f64 = 0.05;
/// A calendar back ratio's short strike is the first at or above this
/// multiple of spot.
pub const BACK_RATIO_SHORT: f64 = 1.05;
/// And its long strike the first at or above this one.
pub const BACK_RATIO_LONG: f64 = 1.25;

/// The expiries a default template uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultExpiries {
    /// The first expiry at least [`DEFAULT_MIN_DAYS`] out, or the last
    /// listed when none is that far.
    pub front: Expiry,
    /// The next listed expiry after `front`: a calendar's back month.
    pub back: Option<Expiry>,
}

/// Why a template has no default on a chain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DefaultError {
    #[error("the chain lists no expiry")]
    NoExpiry,
    #[error("a calendar needs a later expiry than {front}, and the chain lists none")]
    OneExpiry { front: Expiry },
    #[error("{expiry} has no at-the-money implied vol to place the strikes with")]
    NoSigmaLines { expiry: Expiry },
    #[error("{expiry} lists no {what}")]
    NoStrike { expiry: Expiry, what: &'static str },
}

impl DefaultExpiries {
    /// The default expiries of `chain`, counting days from its New York
    /// date.
    pub fn of(chain: &ChainSnapshot) -> Result<Self, DefaultError> {
        let today = vega_domain::market_date(chain.as_of());
        let expiries: Vec<Expiry> = chain.expiries().collect();
        let index = expiries
            .iter()
            .position(|e| e.days_from(today) >= DEFAULT_MIN_DAYS)
            .or(expiries.len().checked_sub(1))
            .ok_or(DefaultError::NoExpiry)?;
        Ok(Self {
            front: expiries[index],
            back: expiries.get(index + 1).copied(),
        })
    }
}

/// The strike of `strikes` nearest `target`; of two equally near, the
/// lower.
fn nearest(strikes: impl Iterator<Item = Strike>, target: f64) -> Option<Strike> {
    strikes.min_by(|a, b| {
        let gap = |s: &Strike| (s.as_f64() - target).abs();
        gap(a).total_cmp(&gap(b)).then(a.cmp(b))
    })
}

impl TemplateKind {
    /// In the order the picker lists them.
    pub const ALL: [Self; 6] = [
        Self::Straddle,
        Self::Strangle,
        Self::Vertical,
        Self::IronCondor,
        Self::Calendar,
        Self::CalendarBackRatio,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Straddle => "template_straddle",
            Self::Strangle => "template_strangle",
            Self::Vertical => "template_vertical",
            Self::IronCondor => "template_iron_condor",
            Self::Calendar => "template_calendar",
            Self::CalendarBackRatio => "template_calendar_back_ratio",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Straddle => "Straddle",
            Self::Strangle => "Strangle",
            Self::Vertical => "Vertical",
            Self::IronCondor => "Iron condor",
            Self::Calendar => "Calendar",
            Self::CalendarBackRatio => "Calendar back ratio",
        }
    }

    /// Whether the default needs the σ lines.
    pub fn needs_sigma_lines(self) -> bool {
        matches!(self, Self::Strangle | Self::Vertical | Self::IronCondor)
    }

    /// This shape with its default strikes and expiries on `chain`.
    ///
    /// `sigma_lines` are the prices one standard deviation of log price
    /// below and above the median at `expiries.front`: L0's 15.87th and
    /// 84.13th percentiles. `None` when that expiry has no vol to draw
    /// them with; the shapes that need them then have no default.
    ///
    /// At-the-money is the listed strike nearest spot. Every strike is one
    /// the chain lists for the right it is used with, and strikes that must
    /// differ do: a short call is looked for above the long, a wing beyond
    /// its short.
    pub fn default_on(
        self,
        chain: &ChainSnapshot,
        expiries: DefaultExpiries,
        sigma_lines: Option<(f64, f64)>,
    ) -> Result<Template, DefaultError> {
        use Right::{Call, Put};
        let spot = chain.spot().as_f64();
        let front = expiries.front;
        let strikes = |expiry: Expiry, right: Right| -> Vec<Strike> {
            chain
                .slice(expiry)
                .map(|slice| slice.side(right).strikes().collect())
                .unwrap_or_default()
        };
        let none = |expiry: Expiry, what: &'static str| DefaultError::NoStrike { expiry, what };
        let lines = || sigma_lines.ok_or(DefaultError::NoSigmaLines { expiry: front });
        let calls = strikes(front, Call);
        let puts = strikes(front, Put);
        // A put near the lower line and a call near the upper, the call
        // above the put.
        let shorts = || -> Result<(Strike, Strike), DefaultError> {
            let (lower, upper) = lines()?;
            let put = nearest(puts.iter().copied(), lower).ok_or(none(front, "puts"))?;
            let call = nearest(calls.iter().copied().filter(|k| *k > put), upper)
                .ok_or(none(front, "call above the put"))?;
            Ok((put, call))
        };

        match self {
            Self::Straddle => {
                let both = calls.iter().copied().filter(|k| puts.contains(k));
                Ok(Template::Straddle {
                    expiry: front,
                    strike: nearest(both, spot)
                        .ok_or(none(front, "strike with both a call and a put"))?,
                    direction: Direction::Long,
                })
            }
            Self::Strangle => {
                let (put, call) = shorts()?;
                Ok(Template::Strangle {
                    expiry: front,
                    put,
                    call,
                    direction: Direction::Short,
                })
            }
            Self::Vertical => {
                let (_, upper) = lines()?;
                let long = nearest(calls.iter().copied(), spot).ok_or(none(front, "calls"))?;
                let short = nearest(calls.iter().copied().filter(|k| *k > long), upper)
                    .ok_or(none(front, "call above the money"))?;
                Ok(Template::Vertical {
                    expiry: front,
                    right: Call,
                    long,
                    short,
                })
            }
            Self::IronCondor => {
                let (short_put, short_call) = shorts()?;
                let wing = WING_FRACTION * spot;
                let long_put = nearest(
                    puts.iter().copied().filter(|k| *k < short_put),
                    short_put.as_f64() - wing,
                )
                .ok_or(none(front, "put below the short put"))?;
                let long_call = nearest(
                    calls.iter().copied().filter(|k| *k > short_call),
                    short_call.as_f64() + wing,
                )
                .ok_or(none(front, "call above the short call"))?;
                Ok(Template::IronCondor {
                    expiry: front,
                    long_put,
                    short_put,
                    short_call,
                    long_call,
                })
            }
            Self::Calendar => {
                let back = expiries.back.ok_or(DefaultError::OneExpiry { front })?;
                let later = strikes(back, Call);
                let both = calls.iter().copied().filter(|k| later.contains(k));
                Ok(Template::Calendar {
                    right: Call,
                    strike: nearest(both, spot).ok_or(none(front, "call also listed later"))?,
                    short_expiry: front,
                    long_expiry: back,
                })
            }
            Self::CalendarBackRatio => {
                let back = expiries.back.ok_or(DefaultError::OneExpiry { front })?;
                let first_at = |listed: &[Strike], multiple: f64| {
                    listed
                        .iter()
                        .copied()
                        .find(|k| k.as_f64() >= multiple * spot)
                };
                let short = first_at(&calls, BACK_RATIO_SHORT)
                    .ok_or(none(front, "call 5% or more above spot"))?;
                let long = first_at(&strikes(back, Call), BACK_RATIO_LONG)
                    .ok_or(none(back, "call 25% or more above spot"))?;
                Ok(Template::CalendarBackRatio {
                    right: Call,
                    short: RatioLeg {
                        expiry: front,
                        strike: short,
                        contracts: 2,
                    },
                    long: RatioLeg {
                        expiry: back,
                        strike: long,
                        contracts: 3,
                    },
                })
            }
        }
    }
}
