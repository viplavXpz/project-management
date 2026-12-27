//! What the team board flags (design §9.4). Pure rules; the thresholds are settings.

use serde::Serialize;

use super::settings::BoardRules;
use crate::sales::settings::NumberHealth;

/// One rep over the board's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RepStats {
    /// Outgoing calls in the pick-up window (the last working days, today included).
    pub dials: u32,
    /// Of those, answered.
    pub answered: u32,
    /// Follow-ups due before today, the person not closed.
    pub late_follow_ups: u32,
    pub away_today: bool,
    /// Different people called today.
    pub called_today: u32,
    /// How many they should have called by now (`expected_by_now`); `None` on a day off.
    pub expected_by_now: Option<u32>,
}

/// The whole team over the same window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TeamStats {
    pub dials: u32,
    pub answered: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RepFlag {
    /// Called fewer people than `calls_behind_percent` of those expected by now.
    BehindOnCalls,
    PickupFarBelowTeam,
    BehindOnFollowUps,
}

/// Answered over dials; 0 (not NaN) when nothing was dialled.
pub fn rate(answered: u32, dials: u32) -> f64 {
    if dials == 0 {
        0.0
    } else {
        f64::from(answered) / f64::from(dials)
    }
}

/// Below this many people expected by now, nobody is flagged "Behind on calls": the first
/// minutes of the day are too early to say.
pub const BEHIND_MIN_EXPECTED: u32 = 5;

/// The flags of one rep, calls first, then pick-up. A rep who is away has none.
pub fn rep_flags(rep: &RepStats, team: &TeamStats, rules: &BoardRules) -> Vec<RepFlag> {
    let mut out = Vec::new();
    if rep.away_today {
        return out;
    }
    if let Some(expected) = rep.expected_by_now
        && expected >= BEHIND_MIN_EXPECTED
        && u64::from(rep.called_today) * 100
            < u64::from(expected) * u64::from(rules.calls_behind_percent)
    {
        out.push(RepFlag::BehindOnCalls);
    }
    if rep.dials >= rules.pickup_min_dials
        && rate(rep.answered, rep.dials)
            < f64::from(rules.pickup_ratio) * rate(team.answered, team.dials)
    {
        out.push(RepFlag::PickupFarBelowTeam);
    }
    if rep.late_follow_ups > rules.late_follow_ups {
        out.push(RepFlag::BehindOnFollowUps);
    }
    out
}

/// Something for the lead to act on, above the table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Alert {
    /// Fresh leads cover fewer working days than the rules want: one alert per market (22 Dec
    /// 2026), `left` that market's fresh leads against its SDRs' targets. `market` null: the
    /// whole team's pool (no SDR has a market).
    FreshLeadsLow {
        days_left: u32,
        left: u32,
        market: Option<crate::sales::market::Market>,
    },
    /// Leads out of tries wait for review.
    ParkedWaiting { count: u32 },
    /// The WhatsApp number's rating fell to yellow or red.
    NumberRatingDropped { rating: String },
    /// Leads a person qualified (CB, MB, MS, FP, DC...) whose last `calls` calls all went
    /// unanswered (sdr #1, 23 Dec): their rep keeps them (they are never parked or moved on), so
    /// the sales manager is told instead. `calls` is the retry rule's tries. `leads` names them
    /// and their reps (sdr #5), at most [`UNANSWERED_NAMED`] of the `count`.
    QualifiedUnanswered {
        count: u32,
        calls: u8,
        leads: Vec<UnansweredLead>,
    },
}

/// How many of the qualified leads with every call unanswered the alert names.
pub const UNANSWERED_NAMED: usize = 20;

/// One qualified lead whose last calls all went unanswered, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct UnansweredLead {
    pub person_id: uuid::Uuid,
    pub name: String,
    pub rep_id: Option<uuid::Uuid>,
    /// Null: nobody's, or a rep no longer here.
    pub rep_name: Option<String>,
}

/// A market's fresh pool against the targets of the SDRs who draw on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct FreshPool {
    /// Null: the whole team's (no SDR has a market).
    pub market: Option<crate::sales::market::Market>,
    /// Fresh leads left in the pool.
    pub left: u32,
    /// People a day its SDRs (not away today) are to be given.
    pub daily_target: u32,
}

/// The alerts: each market's fresh `pools`, `parked` leads waiting, `unanswered` qualified leads
/// (all of them, after `calls` unanswered calls each), the number's health.
pub fn alerts(
    pools: &[FreshPool],
    parked: u32,
    unanswered: (&[UnansweredLead], u8),
    health: &NumberHealth,
    rules: &BoardRules,
) -> Vec<Alert> {
    let mut out = Vec::new();
    for p in pools {
        if let Some(days_left) = p.left.checked_div(p.daily_target)
            && days_left < u32::from(rules.fresh_days)
        {
            out.push(Alert::FreshLeadsLow {
                days_left,
                left: p.left,
                market: p.market,
            });
        }
    }
    if parked > 0 {
        out.push(Alert::ParkedWaiting { count: parked });
    }
    if !unanswered.0.is_empty() {
        out.push(Alert::QualifiedUnanswered {
            count: u32::try_from(unanswered.0.len()).unwrap_or(u32::MAX),
            calls: unanswered.1,
            leads: unanswered
                .0
                .iter()
                .take(UNANSWERED_NAMED)
                .cloned()
                .collect(),
        });
    }
    if let Some(r) = health.rating.as_deref() {
        let r = r.to_ascii_uppercase();
        if r == "YELLOW" || r == "RED" {
            out.push(Alert::NumberRatingDropped { rating: r });
        }
    }
    out
}

/// How many different people a rep should have called by now: their daily `target` scaled by
/// the share of the working hours `start..end` gone at `local` (their own clock). `None` on a
/// day off or away, or with no working hours to scale by.
pub fn expected_by_now(
    target: u32,
    working_day: bool,
    away: bool,
    local: chrono::NaiveTime,
    start: chrono::NaiveTime,
    end: chrono::NaiveTime,
) -> Option<u32> {
    if !working_day || away || end <= start {
        return None;
    }
    let total = (end - start).num_seconds() as f64;
    let gone = (local - start).num_seconds().clamp(0, total as i64) as f64;
    Some((f64::from(target) * gone / total).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> BoardRules {
        BoardRules::default()
    }

    #[test]
    fn pickup_flag_needs_the_minimum_dials() {
        // 3 dials, 0 answered: far below the team, but far too few calls to say so.
        let rep = RepStats {
            dials: 3,
            answered: 0,
            ..Default::default()
        };
        let team = TeamStats {
            dials: 600,
            answered: 66,
        };
        assert_eq!(rep_flags(&rep, &team, &rules()), vec![]);
        let rep = RepStats {
            dials: 60,
            answered: 0,
            ..Default::default()
        };
        assert_eq!(
            rep_flags(&rep, &team, &rules()),
            vec![RepFlag::PickupFarBelowTeam]
        );
    }

    #[test]
    fn pickup_flag_when_under_half_the_team_over_three_days() {
        let team = TeamStats {
            dials: 1000,
            answered: 110,
        }; // 11%
        let flagged = RepStats {
            dials: 100,
            answered: 5,
            ..Default::default()
        }; // 5% < 5.5%
        let fine = RepStats {
            dials: 100,
            answered: 6,
            ..Default::default()
        }; // 6%
        assert_eq!(
            rep_flags(&flagged, &team, &rules()),
            vec![RepFlag::PickupFarBelowTeam]
        );
        assert_eq!(rep_flags(&fine, &team, &rules()), vec![]);
        // A team nobody picked up for has no rate to be below.
        let dead = TeamStats {
            dials: 1000,
            answered: 0,
        };
        assert_eq!(rep_flags(&flagged, &dead, &rules()), vec![]);
    }

    #[test]
    fn more_than_five_late_follow_ups_flags() {
        let team = TeamStats::default();
        let five = RepStats {
            late_follow_ups: 5,
            ..Default::default()
        };
        let six = RepStats {
            late_follow_ups: 6,
            ..Default::default()
        };
        assert_eq!(rep_flags(&five, &team, &rules()), vec![]);
        assert_eq!(
            rep_flags(&six, &team, &rules()),
            vec![RepFlag::BehindOnFollowUps]
        );
    }

    #[test]
    fn both_flags_can_show() {
        let team = TeamStats {
            dials: 1000,
            answered: 200,
        };
        let rep = RepStats {
            dials: 100,
            answered: 2,
            late_follow_ups: 9,
            away_today: false,
            ..Default::default()
        };
        assert_eq!(
            rep_flags(&rep, &team, &rules()),
            vec![RepFlag::PickupFarBelowTeam, RepFlag::BehindOnFollowUps]
        );
        let away = RepStats {
            away_today: true,
            ..rep
        };
        assert_eq!(rep_flags(&away, &team, &rules()), vec![]);
    }

    #[test]
    fn rate_of_nothing_is_zero() {
        assert_eq!(rate(0, 0), 0.0);
        assert!((rate(1, 4) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn fresh_leads_low_when_under_five_days_of_targets() {
        let got = alerts(
            &team(310, 80),
            0,
            (&[], 5),
            &NumberHealth::default(),
            &rules(),
        );
        assert_eq!(
            got,
            vec![Alert::FreshLeadsLow {
                days_left: 3,
                left: 310,
                market: None
            }]
        );
        // Exactly five days is enough.
        assert!(
            alerts(
                &team(400, 80),
                0,
                (&[], 5),
                &NumberHealth::default(),
                &rules()
            )
            .is_empty()
        );
    }

    #[test]
    fn each_market_is_low_on_its_own() {
        use crate::sales::market::Market;
        let pools = [
            FreshPool {
                market: Some(Market::India),
                left: 5000,
                daily_target: 80,
            },
            FreshPool {
                market: Some(Market::International),
                left: 20,
                daily_target: 10,
            },
        ];
        assert_eq!(
            alerts(&pools, 0, (&[], 5), &NumberHealth::default(), &rules()),
            vec![Alert::FreshLeadsLow {
                days_left: 2,
                left: 20,
                market: Some(Market::International)
            }]
        );
    }

    fn team(left: u32, daily_target: u32) -> [FreshPool; 1] {
        [FreshPool {
            market: None,
            left,
            daily_target,
        }]
    }

    #[test]
    fn no_alert_when_the_pool_is_healthy() {
        let health = NumberHealth {
            rating: Some("GREEN".into()),
            checked_at: None,
        };
        assert!(alerts(&team(5000, 80), 0, (&[], 5), &health, &rules()).is_empty());
        // No targets at all: nothing to run out of.
        assert!(alerts(&team(0, 0), 0, (&[], 5), &health, &rules()).is_empty());
    }

    #[test]
    fn a_red_or_yellow_rating_alerts_and_green_does_not() {
        let with = |r: &str| NumberHealth {
            rating: Some(r.into()),
            checked_at: None,
        };
        assert_eq!(
            alerts(&team(5000, 80), 0, (&[], 5), &with("RED"), &rules()),
            vec![Alert::NumberRatingDropped {
                rating: "RED".into()
            }]
        );
        assert_eq!(
            alerts(&team(5000, 80), 0, (&[], 5), &with("YELLOW"), &rules()).len(),
            1
        );
        assert!(alerts(&team(5000, 80), 0, (&[], 5), &with("GREEN"), &rules()).is_empty());
        let parked = alerts(&team(5000, 80), 46, (&[], 5), &with("GREEN"), &rules());
        assert_eq!(parked, vec![Alert::ParkedWaiting { count: 46 }]);
    }

    fn unanswered_lead(n: u128) -> UnansweredLead {
        UnansweredLead {
            person_id: uuid::Uuid::from_u128(n),
            name: format!("Lead {n}"),
            rep_id: Some(uuid::Uuid::from_u128(1000)),
            rep_name: Some("Ravi Rep".into()),
        }
    }

    #[test]
    fn qualified_leads_with_every_call_unanswered_are_told_to_the_manager_by_name() {
        let health = NumberHealth::default();
        let two = [unanswered_lead(1), unanswered_lead(2)];
        assert_eq!(
            alerts(&team(5000, 80), 0, (&two, 5), &health, &rules()),
            vec![Alert::QualifiedUnanswered {
                count: 2,
                calls: 5,
                leads: two.to_vec()
            }]
        );
        assert!(alerts(&team(5000, 80), 0, (&[], 5), &health, &rules()).is_empty());
        // Many: all counted, the first few named.
        let many: Vec<UnansweredLead> = (0..30).map(unanswered_lead).collect();
        let Alert::QualifiedUnanswered { count, leads, .. } =
            alerts(&team(5000, 80), 0, (&many, 5), &health, &rules()).remove(0)
        else {
            panic!("no alert");
        };
        assert_eq!((count, leads.len()), (30, UNANSWERED_NAMED));
        assert_eq!(leads[0], many[0]);
    }

    #[test]
    fn expected_by_now_follows_the_working_day() {
        use chrono::NaiveTime;
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        let e = |local| expected_by_now(50, true, false, local, t(9, 0), t(18, 0));
        assert_eq!(e(t(8, 0)), Some(0));
        assert_eq!(e(t(9, 0)), Some(0));
        assert_eq!(e(t(13, 30)), Some(25));
        assert_eq!(e(t(18, 0)), Some(50));
        assert_eq!(e(t(22, 0)), Some(50));
        assert_eq!(
            expected_by_now(50, false, false, t(13, 30), t(9, 0), t(18, 0)),
            None
        );
        assert_eq!(
            expected_by_now(50, true, true, t(13, 30), t(9, 0), t(18, 0)),
            None
        );
        assert_eq!(
            expected_by_now(50, true, false, t(13, 30), t(9, 0), t(9, 0)),
            None
        );
    }
}
