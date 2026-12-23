//! Lane A: people, companies and the wrap-up card (design §5, §6, §7.2, §8.2).
//!
//! Pure rules only; the SQL lives in `db::sales::crm`.

pub mod brief;
pub mod dupe;
pub mod industry;
pub mod numbers;
pub mod record;
pub mod search;
pub mod wrapup;

use super::status::Lane;

/// A person leaving a meeting (MS) or a discovery call (DC) for a closed status other than "company
/// onboarded" must say why (design §9.4 "not going ahead with reasons").
pub fn reason_needed(from_status: &str, to_status: &str, to_lane: Lane) -> bool {
    matches!(from_status, "MS" | "DC") && to_lane == Lane::Closed && to_status != "CO"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_needed_only_when_leaving_ms_or_dc_for_a_closed_status_but_co() {
        assert!(reason_needed("MS", "NI", Lane::Closed));
        assert!(reason_needed("DC", "COLD", Lane::Closed));
        assert!(!reason_needed("MS", "CO", Lane::Closed));
        assert!(!reason_needed("MS", "DC", Lane::Working));
        assert!(!reason_needed("CB", "NI", Lane::Closed));
        assert!(!reason_needed("UNKNOWN", "NNF", Lane::Closed));
        assert!(!reason_needed("NI", "NI", Lane::Closed));
    }
}
