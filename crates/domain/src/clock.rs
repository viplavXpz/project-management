use std::sync::Mutex;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone, Utc};

/// Source of the current time. Injected so tests can control it.
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// A clock frozen at a chosen instant; `set` moves it.
pub struct FixedClock(Mutex<DateTime<Utc>>);

impl FixedClock {
    pub fn new(at: DateTime<Utc>) -> Self {
        Self(Mutex::new(at))
    }

    pub fn set(&self, at: DateTime<Utc>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }
}

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The studio's timezone; all studio calculations use it.
pub fn studio_tz() -> chrono_tz::Tz {
    chrono_tz::Asia::Kolkata
}

/// The last instant (23:59:59.999999 IST) of `date`, as UTC. The last representable date
/// (which has no next day) ends at the last representable instant.
pub fn end_of_day_ist(date: NaiveDate) -> DateTime<Utc> {
    let Some(next_day) = date.checked_add_days(chrono::Days::new(1)) else {
        return DateTime::<Utc>::MAX_UTC;
    };
    let next_midnight = next_day.and_time(NaiveTime::MIN);
    match studio_tz().from_local_datetime(&next_midnight).earliest() {
        Some(t) => t.with_timezone(&Utc) - chrono::Duration::microseconds(1),
        // Asia/Kolkata has a fixed +05:30 offset, so this is unreachable; fall back to the same arithmetic.
        None => {
            next_midnight.and_utc()
                - chrono::Duration::hours(5)
                - chrono::Duration::minutes(30)
                - chrono::Duration::microseconds(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_of_day_ist_is_1829_utc() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 15).expect("valid date");
        let want = DateTime::parse_from_rfc3339("2026-12-15T18:29:59.999999Z")
            .expect("valid rfc3339")
            .with_timezone(&Utc);
        assert_eq!(end_of_day_ist(d), want);
    }

    #[test]
    fn end_of_day_ist_of_the_last_date_does_not_panic() {
        assert_eq!(end_of_day_ist(NaiveDate::MAX), DateTime::<Utc>::MAX_UTC);
    }

    #[test]
    fn fixed_clock_can_be_set() {
        let a = Utc::now();
        let c = FixedClock::new(a);
        assert_eq!(c.now(), a);
        let b = a + chrono::Duration::hours(1);
        c.set(b);
        assert_eq!(c.now(), b);
    }
}
