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
