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
    /// The server could prepare it: its route takes it as the card will send it. A line that
    /// was not prepared is never sent (absent in what was stored: not prepared).
    #[serde(default)]
    pub prepared: bool,
}

/// What became of one line after Confirm (stored in `app.assistant_cards.outcomes`, one per
/// line, `null` for a line still waiting behind a question).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum LineOutcome {
    /// The route did it. `result`: what later lines may use (`{"project_id": …}` for a new
    /// project, `tools::RESULT_KEYS`).
    Applied {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<serde_json::Value>,
    },
    /// The route refused it: its status and error code (the web words the code as the page
    /// does), the 429's `limit` when it named one, and a plain sentence for anything else.
    Failed {
        status: u16,
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<String>,
        message: String,
    },
    /// The route asked first (someone's access ends, a client date is in the way), in the
    /// page's words and with the page's choices. The run stopped here; an answer continues it.
    Asked {
        question: String,
        choices: Vec<Choice>,
    },
    /// "They already agreed: record it" was chosen: the helper does not record a client's
    /// agreement, the page's own record form does. The run ended here.
    OpenRecordForm {
        project_id: uuid::Uuid,
        milestone_id: uuid::Uuid,
    },
    /// Not run: not ticked, not prepared, after a line that failed or ended the run, or it needs
    /// a line that was not applied. `reason` says which, in plain words.
    NotApplied { reason: String },
}

/// One answer to an [`LineOutcome::Asked`] line.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Choice {
    /// What the answer names (`end_access`, `confirm`, `ask_client`, `record_form`).
    pub id: String,
    /// The page's button.
    pub label: String,
    /// The answer must carry the reason the client will read ("Ask the client").
    #[serde(default)]
    pub needs_reason: bool,
    pub then: Then,
}

/// What a [`Choice`] does.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Then {
    /// Send the line again with `patch` merged into its arguments (the page's own consent or
    /// choice: `accept_access_ends`, `accept`, `crossing`), and go on.
    Send { patch: serde_json::Value },
    /// End the run with [`LineOutcome::OpenRecordForm`].
    OpenRecordForm {
        project_id: uuid::Uuid,
        milestone_id: uuid::Uuid,
    },
}
