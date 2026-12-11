//! The helper's limits (design 5.3): the studio's switch, messages per person per IST day, and
//! the studio's monthly cap in Gemini tokens, shared by everyone. At 80% of the cap the Admins get
//! one notice per month, through the admin alert path (kind `assistant.budget`).

use chrono::{DateTime, Datelike, Months, NaiveDate, NaiveTime, TimeZone, Utc};
use db::assistant::Settings;
use domain::clock::studio_tz;
use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;

use crate::abuse::{AdminAlertDraft, Plan7Alerts, RaiseAlert};

/// Why a message is not answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitHit {
    /// The person sent today's number of messages.
    Daily,
    /// The studio reached this month's cap.
    Monthly,
    /// The helper is switched off.
    Off,
}

/// The sentence a switched-off helper answers.
pub const OFF: &str = "The helper is switched off. An admin can turn it on in Settings, AI helper.";

impl LimitHit {
    /// What the panel says, in the portal's words.
    pub fn sentence(self, settings: &Settings) -> String {
        match self {
            LimitHit::Off => OFF.to_string(),
            LimitHit::Daily => {
                let n = settings.daily_messages;
                let messages = if n == 1 { "message" } else { "messages" };
                format!(
                    "You've sent today's {n} {messages} to the helper. You can ask again \
                     tomorrow. The walk-throughs in Help still work."
                )
            }
            LimitHit::Monthly => "The helper has used this month's allowance. An admin can \
                                  raise it in Settings, AI helper. The walk-throughs in Help still work."
                .to_string(),
        }
    }
}

/// The IST month `today` is in: its first and last day.
pub fn month_of(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let first = today.with_day(1).unwrap_or(today);
    let last = first
        .checked_add_months(Months::new(1))
        .and_then(|d| d.pred_opt())
        .unwrap_or(today);
    (first, last)
}

/// The first instant of `day` in the studio's timezone.
fn ist_midnight(day: NaiveDate) -> DateTime<Utc> {
    studio_tz()
        .from_local_datetime(&day.and_time(NaiveTime::MIN))
        .earliest()
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|| day.and_time(NaiveTime::MIN).and_utc())
}

/// The studio's tokens so far in `today`'s IST month, everyone's.
pub async fn month_used(c: &mut PgConnection, today: NaiveDate) -> Result<i64, sqlx::Error> {
    let (first, last) = month_of(today);
    db::assistant::studio_tokens(c, first, last).await
}

/// Check the switch and both limits, and count the message when it may go. Run as the person,
/// before the model is asked; a refused message is not counted. The daily count is taken in one
/// statement, so two messages at once cannot both take the last place.
pub async fn check_and_count(
    c: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    today: NaiveDate,
    settings: &Settings,
) -> Result<Result<(), LimitHit>, sqlx::Error> {
    if !settings.enabled {
        return Ok(Err(LimitHit::Off));
    }
    let (first, last) = month_of(today);
    let used = db::assistant::studio_tokens(c, first, last).await?;
    if used >= settings.monthly_tokens {
        return Ok(Err(LimitHit::Monthly));
    }
    if !db::assistant::count_message(c, studio, user, today, settings.daily_messages).await? {
        return Ok(Err(LimitHit::Daily));
    }
    Ok(Ok(()))
}

/// The notice's words (controller ruling 7).
pub const BUDGET_TITLE: &str = "The AI helper has used 80% of this month's allowance.";

/// Add what one message cost to its IST day (`now`'s), and tell the Admins once a month when the
/// studio passes 80% of the cap. The alert is written in the same transaction, so it commits with
/// the count.
pub async fn record_tokens(
    c: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    tokens: i64,
    settings: &Settings,
    now: DateTime<Utc>,
    app_origin: &str,
) -> Result<(), sqlx::Error> {
    let today = domain::planning::today_ist(now);
    if tokens > 0 {
        db::assistant::add_tokens(c, studio, user, today, tokens).await?;
    }
    let (first, last) = month_of(today);
    let used = db::assistant::studio_tokens(c, first, last).await?;
    let cap = settings.monthly_tokens;
    // 80%, in whole numbers.
    if cap <= 0 || used.saturating_mul(5) < cap.saturating_mul(4) {
        return Ok(());
    }
    if !db::assistant::claim_warning(c, ist_midnight(first), now).await? {
        return Ok(());
    }
    let draft = AdminAlertDraft {
        kind: "AssistantBudget",
        dedupe_key: format!("assistant_budget:{}", first.format("%Y-%m")),
        count: used,
        title: BUDGET_TITLE.to_string(),
        detail: format!(
            "When it reaches the allowance, the helper stops answering until next month; the \
             walk-throughs still work. You can change the allowance in Settings, AI helper: {}/settings/ai-helper",
            app_origin.trim_end_matches('/')
        ),
    };
    Plan7Alerts.raise(c, &draft, now).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn months_and_their_first_instant_are_ist() {
        assert_eq!(month_of(d(2026, 12, 31)), (d(2026, 12, 1), d(2026, 12, 31)));
        assert_eq!(month_of(d(2027, 2, 14)), (d(2027, 2, 1), d(2027, 2, 28)));
        assert_eq!(
            ist_midnight(d(2027, 1, 1)),
            Utc.with_ymd_and_hms(2026, 12, 31, 18, 30, 0).unwrap()
        );
    }

    #[test]
    fn sentences() {
        let mut s = Settings::default();
        assert_eq!(LimitHit::Off.sentence(&s), OFF);
        s.daily_messages = 1;
        assert!(
            LimitHit::Daily
                .sentence(&s)
                .starts_with("You've sent today's 1 message to")
        );
    }
}
