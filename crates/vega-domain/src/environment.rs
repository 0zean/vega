//! Which account the app is working against.

use serde::{Deserialize, Serialize};

/// Paper (simulated) or live trading. Paper is the default; live is chosen
/// deliberately, per session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    #[default]
    Paper,
    Live,
}

impl Environment {
    /// A short lower-case name: `paper` or `live`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Paper => "paper",
            Self::Live => "live",
        }
    }
}
