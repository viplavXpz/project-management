//! What a rep reads when Meta does not take a message: plain words for the codes that matter.

/// A short, plain sentence for a Meta error code (`None`: no code known).
pub fn refusal_message(code: Option<i64>) -> &'static str {
    match code {
        // Throughput, pair rate limit, spam rate limit, app and account limits.
        Some(130429 | 131056 | 131048 | 4 | 80007) => {
            "WhatsApp is limiting messages from our number for now. Try again later."
        }
        // Re-engagement: the 24 hours are over.
        Some(131047) => "The 24 hours are over. Send a template instead.",
        // Undeliverable, or not a WhatsApp number.
        Some(131026 | 131030) => "This number is not on WhatsApp, or cannot get our messages.",
        // The template does not exist or is not approved.
        Some(132000 | 132001 | 132005 | 132007 | 132012 | 132015 | 132016) => {
            "WhatsApp does not accept this template. Check that it is approved."
        }
        Some(131049) => "WhatsApp chose not to deliver this message to protect the person.",
        // The person stopped marketing messages from us in WhatsApp (round 4, 6.5).
        Some(131050) => "They've stopped marketing messages from us on WhatsApp.",
        Some(190 | 10 | 200) => "WhatsApp did not accept our sign-in. Tell the sales manager.",
        _ => "WhatsApp did not accept the message.",
    }
}

/// The sentence when Meta could not be reached at all.
pub const UNREACHABLE: &str = "We could not reach WhatsApp. Try again in a moment.";

/// The sentence when Meta did not answer a send it may have taken (a timeout, a dropped
/// connection, a 5xx): it may have gone, so the rep looks before sending again (round 4, 6.4).
pub const MAY_HAVE_GONE: &str =
    "WhatsApp didn't answer, so it may have gone. Check the conversation before sending again.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_have_plain_words() {
        assert!(refusal_message(Some(131056)).contains("limiting"));
        assert!(refusal_message(Some(131047)).contains("template"));
        assert!(refusal_message(Some(131026)).contains("not on WhatsApp"));
        assert_eq!(
            refusal_message(Some(131050)),
            "They've stopped marketing messages from us on WhatsApp."
        );
        assert_eq!(
            refusal_message(None),
            "WhatsApp did not accept the message."
        );
        assert_eq!(
            refusal_message(Some(999999)),
            "WhatsApp did not accept the message."
        );
    }
}
