//! Imports (lane F): spreadsheet and Apollo rows, mapped, matched against the people already
//! here, and merged. Pure functions only; the files, the database and the job are elsewhere.
//!
//! Ported from the old CRM's `src/lib/import` (headers, map-rows, merge, normalize, dates,
//! job-name) with its rules and tests, with one change: the "10-digit Indian mobiles only"
//! rule is dropped. Any number [`parse_phone`](super::phone::parse_phone) accepts is kept.

pub mod apollo;
pub mod dates;
pub mod fetch;
pub mod headers;
pub mod keys;
pub mod matching;
pub mod merge;
pub mod rows;
pub mod types;

pub use dates::{parse_date, parse_time};
pub use headers::{Mapping, Target, preset, suggest_mapping};
pub use keys::{email_key, is_role_email, linkedin_key, person_name_key};
pub use matching::{
    By, ExistingPerson, LookupIndex, Match, Plan, Remembered, ReviewReason, SkipReason, decide,
    plan, remembered_plan, safe_to_close,
};
pub use merge::{
    CompanyWrite, ExistingCompany, FieldWrite, client_company_matches, company_domain, company_key,
    company_matches, company_moved, merge_company_fields, merge_fields, name_key, site_domain,
};
pub use rows::{
    CompanyFacts, MappedRow, clean_list_name, country_from_location, import_list_name, map_row,
};
pub use types::{Decision, PreviewCounts};
