//! The AI helper's engine (design 5.2, 5.3), behind `POST /api/assistant/chat`:
//!
//! - [`prompt`]: the model's instructions (who, where, the tools, the rules).
//! - [`read_tools`]: the read tools, run at once as the person through the routes' own reads.
//! - [`limits`]: messages per person per day, the studio's monthly cap, the 80% notice.

pub mod limits;
pub mod prompt;
pub mod read_tools;
