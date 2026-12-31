//! Sales CRM integration tests. The foundation's own modules, and every lane's, declared here once
//! (frozen after Wave 0): a lane fills its own files and never edits this one.

// Foundation
mod access;
mod jobs;
mod shell;
// Lane A
mod add_lead;
mod companies;
mod people;
mod wrap_up;
// Lane B
mod cover;
mod retry;
mod today;
mod topup;
// Lane C
mod calls;
mod incoming;
mod recordings;
// Lane D
mod inbox;
mod whatsapp;
// Lane E
mod email;
mod google_connect;
mod meetings;
mod reminders;
// A meeting changed or cancelled in Google Calendar itself (30 Dec).
mod google_recheck;
// Lane F
mod apollo_fetch;
// Apollo de-duplication (18 Dec 2026).
mod import_dedup;
mod import_review;
mod imports;
mod lists;
// Lane H
mod board;
mod journeys;
mod my_numbers;
mod numbers;
mod numbers_report;
mod onboard;
mod speed;
// The follow-ups of Dec 2026 (retry and reshuffle, "Later today", WhatsApp after the brochure,
// a closer after the meeting).
mod followups;
// One role per person, Takes leads (sales redesign, 10 Dec 2026).
mod one_role;
// The sales redesign, Parts 2-5 (statuses; the rep's screens; settings, People, Team).
mod edits;
mod next_action;
mod rep_screens;
// A sales rep's whole working day, end to end (22 Dec 2026).
mod rep_day;
// The client's email: MB and MS need one, the reminder (23 Dec 2026).
mod email_rules;
// Emails sent: the columns, the counts, the list (29 Dec).
mod email_tracking;
// Markets: Indian and international sales kept apart (22 Dec 2026).
mod markets;
mod settings_needs;
mod statuses;
// UI redesign A3: the setup checklist (uses the lanes' helpers above).
mod setup;
// The sales tables (13 Dec 2026), lane A.
mod table_bulk;
mod table_views;
mod tables;
// Useless numbers: landlines, toll-free and company numbers (23 Dec 2026).
mod useless_numbers;
// The 23 Dec site audit's sales fixes.
mod audit_fixes;

pub mod routes_a;
pub mod routes_b;
pub mod routes_c;
pub mod routes_d;
pub mod routes_e;
pub mod routes_f;
pub mod routes_h;

/// Every lane's documented routes.
pub fn all_routes() -> Vec<(&'static str, &'static [&'static str])> {
    [
        routes_a::ROUTES,
        routes_b::ROUTES,
        routes_c::ROUTES,
        routes_d::ROUTES,
        routes_e::ROUTES,
        routes_f::ROUTES,
        routes_h::ROUTES,
    ]
    .concat()
}

/// Every lane's routes that answer without a session.
pub fn all_open() -> Vec<(&'static str, &'static str)> {
    [
        routes_a::OPEN,
        routes_b::OPEN,
        routes_c::OPEN,
        routes_d::OPEN,
        routes_e::OPEN,
        routes_f::OPEN,
        routes_h::OPEN,
    ]
    .concat()
}
