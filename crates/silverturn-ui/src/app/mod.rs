//! Application layer.
//!
//! - [`types`]   — small value types used across the app (save format,
//!                 edit controls, render summary, busy states, etc.).
//! - [`state`]   — [`SilverTurnUi`] struct definition + constructor.
//! - [`methods`] — all inherent methods + the `impl App for SilverTurnUi`.

pub mod methods;
pub mod state;
pub mod types;

pub use state::SilverTurnUi;
