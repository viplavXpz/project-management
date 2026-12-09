//! Sharing out fresh leads (design §9.2): each rep is topped up to their daily target from the
//! unassigned pool, one whole company at a time, round-robin so a short pool is split evenly.

use uuid::Uuid;

use super::settings::Takes;

/// What a rep still needs today, and what they take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepNeed {
    pub rep: Uuid,
    pub need: u32,
    pub takes: Takes,
}

/// One person in the unassigned pool, in pool order (list priority, then lead date, then id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolLead {
    pub person: Uuid,
    pub company: Option<Uuid>,
    /// The company already has a rep: the lead goes to them, whatever the rules.
    pub company_owner: Option<Uuid>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub list: Option<Uuid>,
}

/// What is handed out: a whole company, or a person with no company.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompanyOrPerson {
    Company(Uuid),
    Person(Uuid),
}

/// One hand-out: `unit` goes to `rep`, bringing `people` pool people.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub rep: Uuid,
    pub unit: CompanyOrPerson,
    pub people: u32,
    /// Counted against the rep's need (false for a lead at a company they already own).
    pub counted: bool,
}

/// What a rep needs: the target less the people already counted for the day (everyone on their
/// Today not yet called, due, timed, retry and fresh, plus the different people called today),
/// never below zero.
pub fn need(target: u32, listed: i64) -> u32 {
    let listed = u32::try_from(listed.max(0)).unwrap_or(u32::MAX);
    target.saturating_sub(listed)
}

/// Share the pool out. A company goes whole to one rep and counts all its pool people; it goes
/// to a rep only when it fits what they still need (nobody passes their target), and only when
/// the rep takes its country, segment and list. Reps take turns, one company each.
pub fn plan(reps: &[RepNeed], pool: &[PoolLead]) -> Vec<Share> {
    // Units in pool order: a company (all its pool people) or a lone person.
    struct Unit<'a> {
        unit: CompanyOrPerson,
        first: &'a PoolLead,
        people: u32,
        taken: bool,
    }
    let mut units: Vec<Unit> = Vec::new();
    for lead in pool {
        let unit = match lead.company {
            Some(c) => CompanyOrPerson::Company(c),
            None => CompanyOrPerson::Person(lead.person),
        };
        match units.iter_mut().find(|u| u.unit == unit) {
            Some(u) => u.people += 1,
            None => units.push(Unit {
                unit,
                first: lead,
                people: 1,
                taken: false,
            }),
        }
    }
    let mut shares = Vec::new();
    // A lead at a company that already has a rep goes to that rep, uncounted.
    for u in units.iter_mut() {
        if let Some(owner) = u.first.company_owner {
            u.taken = true;
            shares.push(Share {
                rep: owner,
                unit: u.unit,
                people: u.people,
                counted: false,
            });
        }
    }
    let mut left: Vec<u32> = reps.iter().map(|r| r.need).collect();
    let mut done: Vec<bool> = left.iter().map(|n| *n == 0).collect();
    while done.iter().any(|d| !d) {
        for (i, r) in reps.iter().enumerate() {
            if done[i] {
                continue;
            }
            let pick = units.iter_mut().find(|u| {
                !u.taken
                    && u.people <= left[i]
                    && r.takes.allows(
                        u.first.country.as_deref(),
                        u.first.segment.as_deref(),
                        u.first.list,
                    )
            });
            match pick {
                Some(u) => {
                    u.taken = true;
                    left[i] -= u.people;
                    done[i] = left[i] == 0;
                    shares.push(Share {
                        rep: r.rep,
                        unit: u.unit,
                        people: u.people,
                        counted: true,
                    });
                }
                None => done[i] = true,
            }
        }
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
            company_owner: None,
            country: Some("IN".into()),
            segment: None,
            list: None,
        }
    }

    fn rep(need: u32) -> RepNeed {
        RepNeed {
            rep: Uuid::now_v7(),
            need,
            takes: Takes::default(),
        }
    }

    fn given(shares: &[Share], rep: Uuid) -> u32 {
        shares
            .iter()
            .filter(|s| s.rep == rep && s.counted)
            .map(|s| s.people)
            .sum()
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
        let shares = plan(&reps, &pool);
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
        let shares = plan(&reps, &pool);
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
        let shares = plan(&[uae.clone(), anyone.clone()], &pool);
        let to_uae: Vec<Uuid> = shares
            .iter()
            .filter(|s| s.rep == uae.rep)
            .map(|s| match s.unit {
                CompanyOrPerson::Person(p) => p,
                CompanyOrPerson::Company(c) => c,
            })
            .collect();
        assert_eq!(to_uae, [pool[2].person], "only the AE lead");
        assert_eq!(given(&shares, anyone.rep), 1);
    }

    #[test]
    fn a_company_goes_whole_to_one_rep() {
        let co = Uuid::now_v7();
        let reps = [rep(4), rep(4)];
        let pool = vec![lead(Some(co)), lead(None), lead(Some(co)), lead(Some(co))];
        let shares = plan(&reps, &pool);
        assert_eq!(
            shares[0],
            Share {
                rep: reps[0].rep,
                unit: CompanyOrPerson::Company(co),
                people: 3,
                counted: true
            }
        );
        assert_eq!(given(&shares, reps[0].rep), 3);
        assert_eq!(given(&shares, reps[1].rep), 1);
        // A company bigger than what is left is not given to that rep.
        let small = [rep(2)];
        let shares = plan(&small, &pool);
        assert_eq!(given(&shares, small[0].rep), 1);
        assert_eq!(shares[0].unit, CompanyOrPerson::Person(pool[1].person));
    }

    #[test]
    fn a_lead_at_an_owned_company_goes_to_its_owner() {
        let owner = rep(0);
        let other = rep(5);
        let co = Uuid::now_v7();
        let mut owned = lead(Some(co));
        owned.company_owner = Some(owner.rep);
        owned.country = Some("US".into());
        let shares = plan(&[owner.clone(), other.clone()], &[owned, lead(None)]);
        assert_eq!(
            shares[0],
            Share {
                rep: owner.rep,
                unit: CompanyOrPerson::Company(co),
                people: 1,
                counted: false
            }
        );
        assert_eq!(given(&shares, other.rep), 1);
    }

    #[test]
    fn higher_priority_list_first() {
        // The pool comes in priority order; the first rep's turn takes the first lead.
        let hot = lead(None);
        let cold = lead(None);
        let one = rep(1);
        let shares = plan(std::slice::from_ref(&one), &[hot.clone(), cold]);
        assert_eq!(
            shares,
            [Share {
                rep: one.rep,
                unit: CompanyOrPerson::Person(hot.person),
                people: 1,
                counted: true
            }]
        );
    }
}
