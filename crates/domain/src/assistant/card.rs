//! A change card (design 5.3): the lines the model proposed, stored by the server, shown to the
//! person, and run in order once they confirm it. The first failure stops the rest.

/// One proposed change.
#[derive(Debug, Clone, PartialEq)]
pub struct CardLine {
    /// The line's number on the card, from 1.
    pub n: u16,
    /// The change tool that makes it.
    pub tool: String,
    /// The tool's arguments, as the model gave them.
    pub args: serde_json::Value,
    /// What the line does, in the card's words.
    pub text: String,
    /// Something the person should know before confirming.
    pub warning: Option<String>,
}

/// What became of one line after Confirm.
#[derive(Debug, Clone, PartialEq)]
pub enum LineOutcome {
    Applied {
        summary: String,
    },
    Failed {
        message: String,
    },
    /// The route needs an answer first (for example, whose access ends); each choice carries
    /// what to send again.
    Asked {
        question: String,
        choices: Vec<(String, serde_json::Value)>,
    },
    /// An earlier line failed, so this one was not run.
    NotApplied,
}
