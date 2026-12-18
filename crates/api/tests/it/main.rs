//! All integration tests of this crate in one test binary: each separate file under tests/
//! would be linked on its own, and linking dominates the build time.

mod access_lifecycle;
mod admin_jobs;
mod admin_notify;
mod admin_staff_change;
mod admin_system;
mod archived_read_only;
mod artists_run_projects;
// AI helper
mod assistant;
mod audit;
mod bootstrap;
mod briefs;
mod client_home;
mod client_progress;
mod client_standing;
mod comments;
mod common;
mod companies;
mod contact_note;
mod date_bounds;
#[cfg(feature = "test-endpoints")]
mod decisions_fixture;
mod delays;
mod deliveries;
// AI helper plan, Phase 1: the project draft and its evaluation set.
mod draft_evals;
mod escalation;
mod feedback;
mod fin_a;
mod fin_b;
mod finals;
#[cfg(feature = "test-endpoints")]
mod fixture_worlds;
mod fx2;
mod fx3;
mod gate3;
mod gate_3b;
mod gate_fixes;
mod google_sign_in;
mod hand_over;
mod health;
mod history;
mod hooks;
mod idempotency;
mod invitations;
mod isolation;
// Plan 7
mod live;
mod media_access;
#[cfg(feature = "test-endpoints")]
mod media_fixture;
mod model_view;
mod my_work;
// UI redesign A1: the sidebar's counts
mod nav_counts;
// UI redesign A2: Find
mod find;
mod notices;
mod notify_drain;
mod notify_prefs;
mod openapi;
mod ops;
mod otp_sign_in;
mod people_access;
mod perm_matrix;
mod plan_confirm;
mod plan_flow;
mod plan_update;
mod planning_setup;
mod preview_as;
mod project_draft;
mod qc;
mod record_decisions;
mod review_state;
mod roles_admin;
mod rounds;
mod schedule_change;
mod schedule_crossing;
mod schedule_read;
mod share_queue;
mod starting_work;
mod studio_home;
mod uploads;
#[cfg(feature = "test-endpoints")]
mod ux_world;
mod versions;
// Plan 8 H7
mod watchdog;
mod withdraw;
// Plan 8:
mod auth_hygiene;
mod exports;
mod logs;
mod media_delete;
mod privacy;
mod record_limit;
mod security;
// UX redesign S1
mod review_rules;
mod sales;
