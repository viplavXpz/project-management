//! The AI helper's shared vocabulary (design 5.2, 5.3): the tools the model may call, and the
//! lines of a change card a person confirms. The API runs both; nothing here talks to a model.

pub mod card;
pub mod tools;
