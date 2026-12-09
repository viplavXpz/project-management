//! Incoming calls (design §8.3): who rings, in which order. Ported from the old CRM's
//! `inbound.ts` (`buildRingPlan`, `routeDecision`), with the owner's newer order: the owner's
//! browser first, then up to three other ready reps one at a time, then the owner's mobile.
//!
//! Exotel's Connect applet asks our keyed address once per attempt ("dynamic URL"); the answer
//! names one destination and how long it rings, and Exotel asks again after an unanswered one.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::checks::RepCalling;
use super::settings::RingSettings;

/// One step of the ring order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RingStep {
    /// A rep's browser.
    Browser { user: Uuid, seconds: u32 },
    /// The owner's own mobile (E.164).
    Mobile {
        user: Uuid,
        number: String,
        seconds: u32,
    },
}

impl RingStep {
    pub fn user(&self) -> Uuid {
        match self {
            RingStep::Browser { user, .. } | RingStep::Mobile { user, .. } => *user,
        }
    }

    pub fn seconds(&self) -> u32 {
        match self {
            RingStep::Browser { seconds, .. } | RingStep::Mobile { seconds, .. } => *seconds,
        }
    }
}

/// The ring order for one incoming call. `owner`: the rep who owns the caller (`None` for an
/// unknown or unassigned caller, who starts at the second step); `ready`: the reps whose phone
/// is ready now (in a stable order; the owner may be among them).
pub fn ring_plan(
    owner: Option<RepCalling>,
    ready: &[RepCalling],
    settings: &RingSettings,
) -> Vec<RingStep> {
    let can_ring = |r: &RepCalling| r.enabled && r.ready && !r.call_in_progress;
    let mut steps = Vec::new();
    let owner_id = owner.as_ref().map(|o| o.user);
    if let Some(o) = owner.as_ref().filter(|o| can_ring(o)) {
        steps.push(RingStep::Browser {
            user: o.user,
            seconds: settings.owner_seconds,
        });
    }
    let mut seen = Vec::new();
    for r in ready
        .iter()
        .filter(|r| Some(r.user) != owner_id && can_ring(r))
    {
        if seen.len() >= settings.others as usize {
            break;
        }
        if seen.contains(&r.user) {
            continue;
        }
        seen.push(r.user);
        steps.push(RingStep::Browser {
            user: r.user,
            seconds: settings.other_seconds,
        });
    }
    if let Some(o) = owner.as_ref()
        && let Some(number) = o.mobile.clone().filter(|m| !m.is_empty())
    {
        steps.push(RingStep::Mobile {
            user: o.user,
            number,
            seconds: settings.owner_seconds,
        });
    }
    steps
}

/// What to answer one request of the provider's dynamic address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteDecision {
    /// The call was answered (or is over): ring nobody.
    Stop,
    /// Nobody is left to ring: a missed call.
    Missed,
    /// Ring step `index`. `write`: a new offer (false when the provider repeated a request: the
    /// same answer again, nothing stored).
    Ring { index: usize, write: bool },
}

/// Port of the old CRM's `routeDecision`. `attempt`: the next step to offer (steps offered so
/// far); `last_marker`: the request that offered the last one; `dial_status`: the outcome of
/// the previous attempt as the provider reports it (`DialCallStatus`, empty on the first
/// request); `marker`: this request (`DialCallSid`, or status and time).
pub fn route_decision(
    attempt: usize,
    last_marker: Option<&str>,
    steps: usize,
    dial_status: &str,
    marker: &str,
) -> RouteDecision {
    let status = dial_status.trim().to_ascii_lowercase();
    if status == "completed" {
        return RouteDecision::Stop;
    }
    let same_request = last_marker.is_some_and(|m| !m.is_empty() && m == marker);
    if attempt > 0 && (same_request || status.is_empty()) {
        // A repeat (or a first request arriving again): the last offer, unchanged.
        return if attempt <= steps {
            RouteDecision::Ring {
                index: attempt - 1,
                write: false,
            }
        } else {
            RouteDecision::Stop
        };
    }
    if attempt < steps {
        RouteDecision::Ring {
            index: attempt,
            write: true,
        }
    } else {
        RouteDecision::Missed
    }
}

/// Very short calls that drop while ringing are ignored (design §8.3).
pub const IGNORE_UNDER_SECS: i32 = 5;

#[cfg(test)]
mod tests {
    use super::*;

    fn rep(n: u128, ready: bool) -> RepCalling {
        RepCalling {
            user: Uuid::from_u128(n),
            enabled: true,
            ready,
            provider_user: Some(format!("rep{n}@xperie.nz")),
            sip_id: Some(format!("sip:rep{n}")),
            mobile: Some(format!("+9198765000{n:02}")),
            ..Default::default()
        }
    }

    fn s() -> RingSettings {
        RingSettings::default()
    }

    #[test]
    fn owner_ready_rings_first_then_three_others_then_the_owner_mobile() {
        let owner = rep(1, true);
        let ready = [
            rep(2, true),
            owner.clone(),
            rep(3, true),
            rep(4, true),
            rep(5, true),
        ];
        let plan = ring_plan(Some(owner), &ready, &s());
        assert_eq!(
            plan,
            vec![
                RingStep::Browser {
                    user: Uuid::from_u128(1),
                    seconds: 20
                },
                RingStep::Browser {
                    user: Uuid::from_u128(2),
                    seconds: 15
                },
                RingStep::Browser {
                    user: Uuid::from_u128(3),
                    seconds: 15
                },
                RingStep::Browser {
                    user: Uuid::from_u128(4),
                    seconds: 15
                },
                RingStep::Mobile {
                    user: Uuid::from_u128(1),
                    number: "+919876500001".into(),
                    seconds: 20
                },
            ]
        );
    }

    #[test]
    fn owner_not_ready_skips_their_browser() {
        let owner = rep(1, false);
        let plan = ring_plan(Some(owner.clone()), &[owner, rep(2, true)], &s());
        assert_eq!(
            plan.iter().map(|p| p.user()).collect::<Vec<_>>(),
            vec![Uuid::from_u128(2), Uuid::from_u128(1)]
        );
        assert!(matches!(plan[1], RingStep::Mobile { .. }));
    }

    #[test]
    fn no_owner_starts_at_the_second_step_and_has_no_mobile() {
        let plan = ring_plan(None, &[rep(2, true), rep(3, true)], &s());
        assert_eq!(
            plan,
            vec![
                RingStep::Browser {
                    user: Uuid::from_u128(2),
                    seconds: 15
                },
                RingStep::Browser {
                    user: Uuid::from_u128(3),
                    seconds: 15
                },
            ]
        );
    }

    #[test]
    fn nobody_ready_rings_the_mobile_only() {
        let owner = rep(1, false);
        let plan = ring_plan(Some(owner), &[rep(2, false)], &s());
        assert_eq!(
            plan,
            vec![RingStep::Mobile {
                user: Uuid::from_u128(1),
                number: "+919876500001".into(),
                seconds: 20
            }]
        );
        assert_eq!(ring_plan(None, &[], &s()), vec![]);
    }

    #[test]
    fn busy_or_switched_off_reps_are_skipped_and_the_settings_apply() {
        let mut busy = rep(2, true);
        busy.call_in_progress = true;
        let mut off = rep(3, true);
        off.enabled = false;
        let settings = RingSettings {
            owner_seconds: 25,
            other_seconds: 10,
            others: 1,
        };
        let plan = ring_plan(
            Some(rep(1, true)),
            &[busy, off, rep(4, true), rep(5, true)],
            &settings,
        );
        assert_eq!(
            plan.iter()
                .map(|p| (p.user(), p.seconds()))
                .collect::<Vec<_>>(),
            vec![
                (Uuid::from_u128(1), 25),
                (Uuid::from_u128(4), 10),
                (Uuid::from_u128(1), 25)
            ]
        );
    }

    #[test]
    fn the_route_offers_each_step_once_and_replays_a_repeated_request() {
        // First request: no outcome yet.
        assert_eq!(
            route_decision(0, None, 3, "", "|t0"),
            RouteDecision::Ring {
                index: 0,
                write: true
            }
        );
        // The same first request again: the same answer, nothing stored.
        assert_eq!(
            route_decision(1, Some("|t0"), 3, "", "|t0"),
            RouteDecision::Ring {
                index: 0,
                write: false
            }
        );
        // The first step was not answered: the next.
        assert_eq!(
            route_decision(1, Some("|t0"), 3, "no-answer", "leg-1"),
            RouteDecision::Ring {
                index: 1,
                write: true
            }
        );
        // That request repeated.
        assert_eq!(
            route_decision(2, Some("leg-1"), 3, "no-answer", "leg-1"),
            RouteDecision::Ring {
                index: 1,
                write: false
            }
        );
        // Answered: stop.
        assert_eq!(
            route_decision(2, Some("leg-1"), 3, "completed", "leg-2"),
            RouteDecision::Stop
        );
        // Out of steps: missed.
        assert_eq!(
            route_decision(3, Some("leg-2"), 3, "busy", "leg-3"),
            RouteDecision::Missed
        );
        assert_eq!(route_decision(0, None, 0, "", "x"), RouteDecision::Missed);
    }

    #[test]
    fn steps_serialise_with_their_kind() {
        let step = RingStep::Browser {
            user: Uuid::from_u128(1),
            seconds: 20,
        };
        let v = serde_json::to_value(&step).unwrap();
        assert_eq!(v["kind"], "browser");
        assert_eq!(serde_json::from_value::<RingStep>(v).unwrap(), step);
    }
}
