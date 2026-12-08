//! A change card (design 5.3): the lines the model proposed, stored by the server, shown to the
//! person, and run in order once they confirm it. The first failure stops the rest.

/// One proposed change, as the card stores it (`app.assistant_cards.lines`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CardLine {
    /// The line's number on the card, from 1.
    pub n: u16,
    /// The change tool that makes it.
    pub tool: String,
    /// The tool's arguments: the target route's path ids and request body, as the model gave
    /// them (plus what the server fills in: `tools::filled_by_server`). A path id may be
    /// `"$N.<key>"`, the result of line `N` (`tools::RESULT_KEYS`), resolved when the line runs.
    pub args: serde_json::Value,
    /// What the line does, in the card's words.
    pub text: String,
    /// Something the person should know before confirming.
    #[serde(default)]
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
