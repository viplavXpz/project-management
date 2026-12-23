//! Sharing out fresh leads (design §9.2): each rep is topped up to their daily target from the
//! unassigned pool, one person at a time. Leads at one company go to different reps as much as
//! possible (owner's decision, 15 Dec 2026): among the reps who may take a lead, the one with
//! the fewest people at that company comes first; among equals, the one given the fewest so far
//! in this run, then the reps' order (so a short pool is split evenly).
//!
//! Markets (22 Dec 2026): an SDR only gets fresh leads of their own market, never the other
//! market's, even when their market has run out.

use std::collections::HashMap;

use uuid::Uuid;

use super::settings::Takes;
use crate::sales::market::Market;

/// What a rep still needs today, and what they take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepNeed {
    pub rep: Uuid,
    pub need: u32,
    pub takes: Takes,
    /// The SDR's market: they take only its leads.
    pub market: Market,
}

/// One person in the unassigned pool, in pool order (list priority, then lead date, then id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolLead {
    pub person: Uuid,
    pub company: Option<Uuid>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub list: Option<Uuid>,
    pub market: Market,
}

/// One hand-out: `person` goes to `rep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub rep: Uuid,
    pub person: Uuid,
}

/// What a rep needs: the target less the people already counted for the day (everyone on their
/// Today not yet called, due, timed, retry and fresh, plus the different people called today),
/// never below zero.
pub fn need(target: u32, listed: i64) -> u32 {
    let listed = u32::try_from(listed.max(0)).unwrap_or(u32::MAX);
    target.saturating_sub(listed)
}

/// Share the pool out, a person at a time in pool order. A lead goes only to a rep who still
/// needs people, works its market and takes its country, segment and list; among those, the rep with the fewest
/// people at the lead's company (`at_company`: the people each rep already has at a company)
/// comes first.
pub fn plan(
    reps: &[RepNeed],
    pool: &[PoolLead],
    at_company: &HashMap<Uuid, HashMap<Uuid, u32>>,
) -> Vec<Share> {
    let mut left: Vec<u32> = reps.iter().map(|r| r.need).collect();
    let mut given: Vec<u32> = vec![0; reps.len()];
    // People at a company given in this run, by (company, rep index).
    let mut run_at: HashMap<(Uuid, usize), u32> = HashMap::new();
    let mut shares = Vec::new();
    for lead in pool {
        if left.iter().all(|n| *n == 0) {
            break;
        }
        let there = |i: usize| -> u32 {
            lead.company.map_or(0, |c| {
                at_company
                    .get(&c)
                    .and_then(|m| m.get(&reps[i].rep))
                    .copied()
                    .unwrap_or(0)
                    + run_at.get(&(c, i)).copied().unwrap_or(0)
            })
        };
        let pick = (0..reps.len())
            .filter(|&i| {
                left[i] > 0
                    && reps[i].market == lead.market
                    && reps[i].takes.allows(
                        lead.country.as_deref(),
                        lead.segment.as_deref(),
                        lead.list,
                    )
            })
            .min_by_key(|&i| (there(i), given[i], i));
        let Some(i) = pick else {
            continue;
        };
        left[i] -= 1;
        given[i] += 1;
        if let Some(c) = lead.company {
            *run_at.entry((c, i)).or_default() += 1;
        }
        shares.push(Share {
            rep: reps[i].rep,
            person: lead.person,
        });
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(company: Option<Uuid>) -> PoolLead {
        PoolLead {
            person: Uuid::now_v7(),
            company,
            country: Some("IN".into()),
            segment: None,
            list: None,
            market: Market::India,
        }
    }

    fn rep(need: u32) -> RepNeed {
        RepNeed {
            rep: Uuid::now_v7(),
            need,
            takes: Takes::default(),
            market: Market::India,
        }
    }

    fn given(shares: &[Share], rep: Uuid) -> usize {
        shares.iter().filter(|s| s.rep == rep).count()
    }

    fn none() -> HashMap<Uuid, HashMap<Uuid, u32>> {
        HashMap::new()
    }

    #[test]
    fn need_is_target_minus_what_is_already_due() {
        assert_eq!(need(50, 18), 32);
        assert_eq!(need(50, 50), 0);
        assert_eq!(need(50, 70), 0);
        assert_eq!(need(50, 0), 50);
    }

    #[test]
    fn round_robin_is_even_when_the_pool_is_short() {
        let reps = [rep(10), rep(10)];
        let pool: Vec<PoolLead> = (0..6).map(|_| lead(Some(Uuid::now_v7()))).collect();
        let shares = plan(&reps, &pool, &none());
        assert_eq!(given(&shares, reps[0].rep), 3);
        assert_eq!(given(&shares, reps[1].rep), 3);
        // Turns: the first lead to the first rep, the second to the second.
        assert_eq!(shares[0].rep, reps[0].rep);
        assert_eq!(shares[1].rep, reps[1].rep);
    }

    #[test]
    fn nobody_gets_more_than_they_need() {
        let reps = [rep(2), rep(0)];
        let pool: Vec<PoolLead> = (0..6).map(|_| lead(None)).collect();
        let shares = plan(&reps, &pool, &none());
        assert_eq!(given(&shares, reps[0].rep), 2);
        assert_eq!(given(&shares, reps[1].rep), 0);
        assert_eq!(shares.len(), 2);
    }

    #[test]
    fn takes_limits_are_respected() {
        let mut uae = rep(5);
        uae.takes.countries = vec!["AE".into()];
        let anyone = rep(1);
        let mut pool: Vec<PoolLead> = (0..3).map(|_| lead(None)).collect();
        pool[2].country = Some("AE".into());
        let shares = plan(&[uae.clone(), anyone.clone()], &pool, &none());
        let to_uae: Vec<Uuid> = shares
            .iter()
            .filter(|s| s.rep == uae.rep)
            .map(|s| s.person)
            .collect();
        assert_eq!(to_uae, [pool[2].person], "only the AE lead");
        assert_eq!(given(&shares, anyone.rep), 1);
    }

    #[test]
    fn topup_spreads_one_companys_people_over_reps() {
        let co = Uuid::now_v7();
        let reps = [rep(4), rep(4)];
        let pool: Vec<PoolLead> = (0..4).map(|_| lead(Some(co))).collect();
        let shares = plan(&reps, &pool, &none());
        assert_eq!(given(&shares, reps[0].rep), 2);
        assert_eq!(given(&shares, reps[1].rep), 2);
    }

    #[test]
    fn the_rep_with_fewest_people_at_the_company_comes_first() {
        let co = Uuid::now_v7();
        let a = rep(5);
        let b = rep(5);
        // Rep A already works two people there, rep B one.
        let mut at: HashMap<Uuid, HashMap<Uuid, u32>> = HashMap::new();
        at.insert(co, HashMap::from([(a.rep, 2), (b.rep, 1)]));
        let pool: Vec<PoolLead> = (0..3).map(|_| lead(Some(co))).collect();
        let shares = plan(&[a.clone(), b.clone()], &pool, &at);
        // B first (1 < 2), then a tie at 2 each goes to A (given fewer), then B again.
        assert_eq!(
            shares.iter().map(|s| s.rep).collect::<Vec<_>>(),
            [b.rep, a.rep, b.rep]
        );
    }

    #[test]
    fn an_sdr_only_gets_leads_of_their_market() {
        let mut intl = rep(5);
        intl.market = Market::International;
        let india = rep(5);
        let mut pool: Vec<PoolLead> = (0..4).map(|_| lead(None)).collect();
        pool[1].market = Market::International;
        pool[3].market = Market::International;
        let shares = plan(&[intl.clone(), india.clone()], &pool, &none());
        let to = |r: &RepNeed| -> Vec<Uuid> {
            shares
                .iter()
                .filter(|s| s.rep == r.rep)
                .map(|s| s.person)
                .collect()
        };
        assert_eq!(to(&intl), [pool[1].person, pool[3].person]);
        assert_eq!(to(&india), [pool[0].person, pool[2].person]);
    }

    #[test]
    fn no_borrowing_when_a_market_runs_out() {
        let mut intl = rep(5);
        intl.market = Market::International;
        let pool: Vec<PoolLead> = (0..3).map(|_| lead(None)).collect();
        assert!(plan(std::slice::from_ref(&intl), &pool, &none()).is_empty());
    }

    #[test]
    fn higher_priority_list_first() {
        // The pool comes in priority order; the first lead goes first.
        let hot = lead(None);
        let cold = lead(None);
        let one = rep(1);
        let shares = plan(std::slice::from_ref(&one), &[hot.clone(), cold], &none());
        assert_eq!(
            shares,
            [Share {
                rep: one.rep,
                person: hot.person,
            }]
        );
    }
}
