//! Dates of a new plan (UX redesign S3): the milestones are spread backwards from the delivery
//! date over the studio's working days, so a new project starts with a plan to adjust instead of
//! a list of milestones all dated today. Pure; the caller supplies the calendar.

use chrono::{Days, NaiveDate};

use crate::schedule::Calendar;

/// The longest length (working days) a template can store for one milestone.
pub const LENGTH_MAX: i32 = 250;

/// The furthest back a plan is spread, in calendar days (dates are at most a century apart).
const MAX_WINDOW: usize = 40_000;

/// The dates of a new plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spread {
    /// `(start, end)` per milestone, in plan order. Ends never go backwards, the last one is
    /// the delivery date, and (when the delivery is not in the past) nothing starts before today.
    pub dates: Vec<(NaiveDate, NaiveDate)>,
    /// Fewer working days are left than there are milestones, or than the template's lengths add
    /// up to. The dates are usable all the same: the Lead decides.
    pub too_soon: bool,
}

/// Spread milestones over the working days from `today` to `delivery` (both included), the last
/// one ending on the delivery date. `lengths` are the template's working days per milestone; when
/// every one is known the time is shared in proportion to them, otherwise equally. Each milestone
/// gets whole working days, at least one, and follows the one before it without a gap. When there
/// are fewer working days than milestones, the last milestones have a day each as far as the days
/// go and the earliest ones share the first day. A delivery before today puts every milestone on
/// that day. A calendar with no working day in the window counts every day.
pub fn spread_back(
    lengths: &[Option<i32>],
    today: NaiveDate,
    delivery: NaiveDate,
    cal: &Calendar<'_>,
) -> Spread {
    let n = lengths.len();
    if n == 0 {
        return Spread {
            dates: Vec::new(),
            too_soon: false,
        };
    }
    if delivery < today {
        return Spread {
            dates: vec![(delivery, delivery); n],
            too_soon: true,
        };
    }
    let window: Vec<NaiveDate> = today
        .iter_days()
        .take_while(|d| *d <= delivery)
        .take(MAX_WINDOW)
        .collect();
    let mut days: Vec<NaiveDate> = window
        .iter()
        .copied()
        .filter(|d| cal.is_working(*d))
        .collect();
    if days.is_empty() {
        days = window;
    }
    let known: Option<Vec<u64>> = lengths
        .iter()
        .map(|l| l.and_then(|l| u64::try_from(l).ok()).filter(|l| *l > 0))
        .collect();
    let needed = known.as_ref().map_or(n as u64, |k| k.iter().sum());
    let too_soon = days.len() < n || (days.len() as u64) < needed;

    let mut dates = vec![(delivery, delivery); n];
    if days.len() < n {
        // From the back, one day each; what is left over shares the first day.
        for (i, slot) in dates.iter_mut().enumerate() {
            let from_back = n - 1 - i;
            let day = days[days.len().saturating_sub(1 + from_back)];
            *slot = (day, day);
        }
    } else {
        let shares = share(&known.unwrap_or_else(|| vec![1; n]), days.len());
        let mut at = 0;
        for (slot, take) in dates.iter_mut().zip(shares) {
            *slot = (days[at], days[at + take - 1]);
            at += take;
        }
    }
    // The delivery is the day that was asked for, also when nobody works on it.
    dates[n - 1].1 = delivery;
    Spread { dates, too_soon }
}

/// Split `total` (at least one per weight) in proportion to `weights`, every share at least 1:
/// the running totals are rounded, then kept at least one apart.
fn share(weights: &[u64], total: usize) -> Vec<usize> {
    let n = weights.len();
    let sum: u128 = weights.iter().map(|w| u128::from(*w)).sum::<u128>().max(1);
    let mut out = Vec::with_capacity(n);
    let (mut before, mut upto) = (0_usize, 0_u128);
    for (i, w) in weights.iter().enumerate() {
        upto += u128::from(*w);
        let ideal = usize::try_from((upto * total as u128 * 2 + sum) / (sum * 2)).unwrap_or(total);
        // Leave one day for each milestone still to come.
        let end = if i + 1 == n {
            total
        } else {
            ideal.clamp(before + 1, total - (n - 1 - i))
        };
        out.push(end - before);
        before = end;
    }
    out
}

/// The first day on or after `from` the studio works (`from` itself when none is near).
pub fn next_working(from: NaiveDate, cal: &Calendar<'_>) -> NaiveDate {
    (0..60)
        .filter_map(|i| from.checked_add_days(Days::new(i)))
        .find(|d| cal.is_working(*d))
        .unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, Weekday};

    const WEEK: &[Weekday] = &[
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ];

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).expect("date")
    }

    fn cal(holidays: &[NaiveDate]) -> Calendar<'_> {
        Calendar {
            weekdays: WEEK,
            holidays,
        }
    }

    #[test]
    fn equal_parts_over_working_days_ending_on_the_delivery() {
        // Tue 1 Dec to Wed 16 Dec 2026 is 12 working days: 4 each.
        let s = spread_back(&[None, None, None], d(12, 1), d(12, 16), &cal(&[]));
        assert_eq!(
            s.dates,
            vec![
                (d(12, 1), d(12, 4)),
                (d(12, 7), d(12, 10)),
                (d(12, 11), d(12, 16))
            ]
        );
        assert!(!s.too_soon);
    }

    #[test]
    fn proportional_to_lengths_and_around_holidays() {
        // 11 working days with the 8th off; lengths 1:2:8 fill it exactly.
        let hol = [d(12, 8)];
        let s = spread_back(
            &[Some(1), Some(2), Some(8)],
            d(12, 1),
            d(12, 16),
            &cal(&hol),
        );
        assert_eq!(s.dates[0], (d(12, 1), d(12, 1)));
        assert_eq!(s.dates[1], (d(12, 2), d(12, 3)));
        assert_eq!(s.dates[2], (d(12, 4), d(12, 16)));
        assert!(!s.too_soon);
        // One length missing: equal parts, not a guess.
        let mixed = spread_back(&[Some(1), None, Some(9)], d(12, 1), d(12, 16), &cal(&[]));
        assert_eq!(mixed.dates[0], (d(12, 1), d(12, 4)));
    }

    #[test]
    fn too_soon_is_accepted_and_said() {
        // Two working days for four milestones.
        let s = spread_back(&[None; 4], d(12, 1), d(12, 2), &cal(&[]));
        assert!(s.too_soon);
        assert_eq!(s.dates[0], (d(12, 1), d(12, 1)));
        assert_eq!(s.dates[2], (d(12, 1), d(12, 1)));
        assert_eq!(s.dates[3], (d(12, 2), d(12, 2)));
        // Enough days for the milestones, not for the template's lengths.
        let tight = spread_back(&[Some(5), Some(10)], d(12, 1), d(12, 4), &cal(&[]));
        assert!(tight.too_soon);
        // In the past: everything on that day.
        let past = spread_back(&[None, None], d(12, 10), d(12, 1), &cal(&[]));
        assert!(past.too_soon);
        assert_eq!(past.dates, vec![(d(12, 1), d(12, 1)); 2]);
    }

    #[test]
    fn delivery_on_a_day_off_stays_the_asked_day() {
        // Sat 5 Dec.
        let s = spread_back(&[None, None], d(12, 1), d(12, 5), &cal(&[]));
        assert_eq!(s.dates[1].1, d(12, 5));
        // Only days off in the window: every day counts.
        let off = spread_back(&[None, None], d(12, 5), d(12, 6), &cal(&[]));
        assert_eq!(off.dates, vec![(d(12, 5), d(12, 5)), (d(12, 6), d(12, 6))]);
        assert_eq!(next_working(d(12, 5), &cal(&[])), d(12, 7));
    }

    /// The properties, over a few thousand pseudo-random plans (a fixed seed: a failure repeats).
    #[test]
    fn properties_hold_for_any_plan() {
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let all = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ];
        for case in 0..4000 {
            let n = usize::try_from(next(12)).unwrap() + 1;
            let with_lengths = next(2) == 0;
            let lengths: Vec<Option<i32>> = (0..n)
                .map(|_| with_lengths.then(|| i32::try_from(next(30)).unwrap() + 1))
                .collect();
            let weekdays: Vec<Weekday> = all.iter().copied().filter(|_| next(4) > 0).collect();
            let today = d(1, 1) + Days::new(next(300));
            let holidays: Vec<NaiveDate> =
                (0..next(12)).map(|_| today + Days::new(next(90))).collect();
            let delivery = today + Days::new(next(200));
            let c = Calendar {
                weekdays: &weekdays,
                holidays: &holidays,
            };
            let s = spread_back(&lengths, today, delivery, &c);
            assert_eq!(s.dates.len(), n, "case {case}");
            assert_eq!(s.dates[n - 1].1, delivery, "case {case}: ends on delivery");
            for (i, (a, b)) in s.dates.iter().enumerate() {
                assert!(a <= b, "case {case}: start before end");
                assert!(*a >= today && *b <= delivery, "case {case}: inside");
                if i > 0 {
                    let before = s.dates[i - 1];
                    assert!(before.1 <= *b && before.0 <= *a, "case {case}: in order");
                }
            }
            let working: Vec<NaiveDate> = today
                .iter_days()
                .take_while(|x| *x <= delivery)
                .filter(|x| c.is_working(*x))
                .collect();
            if working.len() >= n {
                // Each working day belongs to exactly one milestone, and each has at least one.
                for day in &working {
                    let held = s.dates.iter().filter(|(a, b)| a <= day && day <= b).count();
                    assert_eq!(held, 1, "case {case}: {day} ({:?})", day.weekday());
                }
                for (a, b) in &s.dates {
                    assert!(working.iter().any(|x| a <= x && x <= b), "case {case}");
                }
                if !with_lengths {
                    let counts: Vec<usize> = s
                        .dates
                        .iter()
                        .map(|(a, b)| working.iter().filter(|x| a <= *x && *x <= b).count())
                        .collect();
                    let (lo, hi) = (counts.iter().min(), counts.iter().max());
                    assert!(hi.unwrap() - lo.unwrap() <= 1, "case {case}: {counts:?}");
                }
            } else if !working.is_empty() {
                assert!(s.too_soon, "case {case}");
            }
        }
    }
}
