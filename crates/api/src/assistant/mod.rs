//! The AI helper's engine (design 5.2, 5.3), behind `POST /api/assistant/chat`:
//!
//! - [`prompt`]: the model's instructions (who, where, the tools, the rules).
//! - [`read_tools`]: the read tools, run at once as the person through the routes' own reads.
//! - [`limits`]: messages per person per day, the studio's monthly cap, the 80% notice.
//! - [`cards`]: the model's change calls of a turn, made into one stored card.
//! - [`warnings`]: what a card line's route will really do that the person should know.
//! - [`apply`]: a confirmed card's lines, replayed through the app's own router as the person.

pub mod apply;
pub mod cards;
pub mod limits;
pub mod prompt;
pub mod read_tools;
pub mod warnings;
