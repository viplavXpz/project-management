//! Markets (22 Dec 2026): which side of sales a lead, a list, an SDR or a template belongs to.
//! India or International to start; more can be added later.
//!
//! - A list's market is chosen when the list is made (an Apollo import suggests one from its
//!   countries, a sheet import must choose) and the sales manager can change it.
//! - A lead gets its market when it arrives: from its list, else its country, else its phone
//!   code, else India ([`on_arrival`]; the database trigger of migration 0136 does the same). It
//!   stays with the lead when the lead moves to another list.
//! - An SDR works one market for now; with none set they get no hand-out.
//! - A lead whose number or country does not fit its market is flagged ([`fits`]), never moved.
//!
//! Every rule here is a pure function.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::settings::SettingKey;

/// A side of sales.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Market {
    India,
    International,
}

impl Market {
    pub const ALL: [Market; 2] = [Market::India, Market::International];

    /// The stored word (`india`, `international`).
    pub fn as_str(self) -> &'static str {
        match self {
            Market::India => "india",
            Market::International => "international",
        }
    }

    pub fn parse(s: &str) -> Option<Market> {
        match s.trim() {
            "india" => Some(Market::India),
            "international" => Some(Market::International),
            _ => None,
        }
    }

    /// The word on screen.
    pub fn label(self) -> &'static str {
        match self {
            Market::India => "India",
            Market::International => "International",
        }
    }

    /// The other market (two for now).
    pub fn other(self) -> Market {
        match self {
            Market::India => Market::International,
            Market::International => Market::India,
        }
    }
}

/// The market of a country code: India for `IN`, International for any other.
pub fn of_country(country: &str) -> Market {
    if country.trim().eq_ignore_ascii_case("IN") {
        Market::India
    } else {
        Market::International
    }
}

/// The market of a number in E.164 form: India for `+91`, International for any other.
pub fn of_phone(e164: &str) -> Market {
    if e164.trim().starts_with("+91") {
        Market::India
    } else {
        Market::International
    }
}

/// A lead's market when it arrives: its list's, else its country's, else its number's, else
/// India.
pub fn on_arrival(list: Option<Market>, country: Option<&str>, e164: Option<&str>) -> Market {
    list.or_else(|| country.filter(|c| !c.trim().is_empty()).map(of_country))
        .or_else(|| e164.filter(|p| !p.trim().is_empty()).map(of_phone))
        .unwrap_or(Market::India)
}

/// Does a lead's country and number fit its market? Unknown parts fit. A lead that does not
/// fit is flagged, never moved (decision 4).
pub fn fits(market: Market, country: Option<&str>, e164: Option<&str>) -> bool {
    let country_fits = country
        .filter(|c| !c.trim().is_empty())
        .is_none_or(|c| of_country(c) == market);
    let phone_fits = e164
        .filter(|p| !p.trim().is_empty())
        .is_none_or(|p| of_phone(p) == market);
    country_fits && phone_fits
}

/// The market an Apollo import suggests from its leads' countries: India when every known
/// country is India, International when any is not; none when no country is known.
pub fn suggest<'a>(countries: impl IntoIterator<Item = &'a str>) -> Option<Market> {
    let mut seen = false;
    for c in countries {
        if c.trim().is_empty() {
            continue;
        }
        seen = true;
        if of_country(c) == Market::International {
            return Some(Market::International);
        }
    }
    seen.then_some(Market::India)
}

/// May an SDR of `market` limit their Lead preferences to `country`? Only that market's
/// countries (an India SDR cannot be set to "UK only").
pub fn allows_country(market: Market, country: &str) -> bool {
    of_country(country) == market
}

/// Studio setting "day.market_empty": when the hand-out last found a market's fresh pool empty
/// (cleared when it finds leads there again). Today says "No fresh International leads left"
/// while it is set; the system context writes it, every sales user reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct MarketEmpty {
    pub india: Option<DateTime<Utc>>,
    pub international: Option<DateTime<Utc>>,
}

impl MarketEmpty {
    pub fn get(&self, m: Market) -> Option<DateTime<Utc>> {
        match m {
            Market::India => self.india,
            Market::International => self.international,
        }
    }

    pub fn set(&mut self, m: Market, at: Option<DateTime<Utc>>) {
        match m {
            Market::India => self.india = at,
            Market::International => self.international = at,
        }
    }
}

pub struct MarketEmptyKey;
impl SettingKey for MarketEmptyKey {
    const KEY: &'static str = "day.market_empty";
    type Value = MarketEmpty;
}

/// "No fresh International leads left": Today's words when a market has run out.
pub fn none_left_text(m: Market) -> String {
    format!("No fresh {} leads left", m.label())
}

/// The sales manager's notice when a market runs out: (title, body).
pub fn none_left_notice(m: Market) -> (String, String) {
    (
        format!("{}. Bring in a list.", none_left_text(m)),
        format!(
            "The {} SDRs are short of fresh leads for today. Import a list or fetch one from Apollo, \
             and choose {} as its market.",
            m.label(),
            m.label()
        ),
    )
}

/// Which leads a template is for (email and WhatsApp templates; 22 Dec).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TemplateMarket {
    India,
    International,
    #[default]
    Both,
}

impl TemplateMarket {
    pub fn as_str(self) -> &'static str {
        match self {
            TemplateMarket::India => "india",
            TemplateMarket::International => "international",
            TemplateMarket::Both => "both",
        }
    }

    pub fn parse(s: &str) -> Option<TemplateMarket> {
        match s.trim() {
            "india" => Some(TemplateMarket::India),
            "international" => Some(TemplateMarket::International),
            "both" => Some(TemplateMarket::Both),
            _ => None,
        }
    }

    /// Is the template offered for a lead of `market`?
    pub fn offers(self, market: Market) -> bool {
        match self {
            TemplateMarket::Both => true,
            TemplateMarket::India => market == Market::India,
            TemplateMarket::International => market == Market::International,
        }
    }
}

/// What happens to a lead whose market the sales manager changes (decision 20): never called,
/// it goes back to the new market's fresh pool; worked and its SDR works the new market, it
/// stays; otherwise someone in the new market must take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketMove {
    /// Into the new market's fresh pool (no SDR).
    ToPool,
    /// The SDR stays (they work the new market, or the lead has nobody).
    Stays,
    /// Worked, and its SDR is of the other market: ask who in the new market takes it.
    AskWho,
}

/// See [`MarketMove`]. `called`: the lead was ever called or given an outcome. `owner_market`:
/// the market of the lead's SDR (none for nobody, or an SDR with no market, or the sales
/// manager who works every market and keeps it). `owner_keeps`: the owner may keep any market
/// (the sales manager or an Admin).
pub fn market_move(
    to: Market,
    called: bool,
    has_owner: bool,
    owner_market: Option<Market>,
    owner_keeps: bool,
) -> MarketMove {
    if !has_owner {
        return MarketMove::Stays;
    }
    if !called {
        return if owner_keeps {
            MarketMove::Stays
        } else {
            MarketMove::ToPool
        };
    }
    if owner_keeps || owner_market == Some(to) {
        MarketMove::Stays
    } else {
        MarketMove::AskWho
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lead_arrives_with_its_lists_market_first() {
        assert_eq!(
            on_arrival(
                Some(Market::International),
                Some("IN"),
                Some("+919800000001")
            ),
            Market::International
        );
        assert_eq!(
            on_arrival(None, Some("GB"), Some("+919800000001")),
            Market::International
        );
        assert_eq!(
            on_arrival(None, Some("IN"), Some("+447400123456")),
            Market::India
        );
        assert_eq!(
            on_arrival(None, None, Some("+447400123456")),
            Market::International
        );
        assert_eq!(on_arrival(None, None, Some("+919800000001")), Market::India);
        assert_eq!(on_arrival(None, None, None), Market::India);
        assert_eq!(on_arrival(None, Some(" "), Some("")), Market::India);
    }

    #[test]
    fn a_number_or_country_that_does_not_fit_is_flagged() {
        assert!(fits(Market::India, Some("IN"), Some("+919800000001")));
        assert!(fits(Market::India, None, None));
        assert!(!fits(Market::India, None, Some("+447400123456")));
        assert!(!fits(Market::International, None, Some("+919800000001")));
        assert!(!fits(Market::India, Some("GB"), None));
        assert!(fits(
            Market::International,
            Some("GB"),
            Some("+447400123456")
        ));
    }

    #[test]
    fn apollo_suggests_india_only_when_every_country_is_india() {
        assert_eq!(suggest(["IN", "IN"]), Some(Market::India));
        assert_eq!(suggest(["IN", "GB"]), Some(Market::International));
        assert_eq!(suggest(["US"]), Some(Market::International));
        assert_eq!(suggest(["", " "]), None);
        assert_eq!(suggest(Vec::<&str>::new()), None);
    }

    #[test]
    fn lead_preferences_stay_inside_the_market() {
        assert!(allows_country(Market::India, "IN"));
        assert!(!allows_country(Market::India, "GB"));
        assert!(allows_country(Market::International, "GB"));
        assert!(!allows_country(Market::International, "IN"));
    }

    #[test]
    fn templates_are_offered_to_their_market() {
        assert!(TemplateMarket::Both.offers(Market::India));
        assert!(TemplateMarket::Both.offers(Market::International));
        assert!(TemplateMarket::India.offers(Market::India));
        assert!(!TemplateMarket::India.offers(Market::International));
        assert!(!TemplateMarket::International.offers(Market::India));
        assert_eq!(TemplateMarket::default(), TemplateMarket::Both);
    }

    #[test]
    fn words_round_trip() {
        for m in Market::ALL {
            assert_eq!(Market::parse(m.as_str()), Some(m));
        }
        assert_eq!(Market::parse("uk"), None);
        assert_eq!(
            serde_json::to_string(&Market::International).unwrap(),
            "\"international\""
        );
        assert_eq!(Market::India.other(), Market::International);
    }

    #[test]
    fn a_changed_market_moves_the_lead_as_decided() {
        let i = Market::International;
        // Nobody's: stays nobody's (it is in the new market's pool already).
        assert_eq!(market_move(i, false, false, None, false), MarketMove::Stays);
        // Never called: back to the new market's fresh pool.
        assert_eq!(
            market_move(i, false, true, Some(Market::India), false),
            MarketMove::ToPool
        );
        // Worked, SDR of the other market: ask who takes it.
        assert_eq!(
            market_move(i, true, true, Some(Market::India), false),
            MarketMove::AskWho
        );
        // Worked, SDR already in the new market: stays.
        assert_eq!(
            market_move(i, true, true, Some(i), false),
            MarketMove::Stays
        );
        // The sales manager keeps what they hold.
        assert_eq!(market_move(i, true, true, None, true), MarketMove::Stays);
        assert_eq!(market_move(i, false, true, None, true), MarketMove::Stays);
    }
}
