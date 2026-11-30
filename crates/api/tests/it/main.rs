//! All integration tests of this crate in one test binary: each separate file under tests/
//! would be linked on its own, and linking dominates the build time.

mod common;
mod access_lifecycle;
mod bootstrap;
mod deliveries;
mod escalation;
mod google_sign_in;
mod health;
mod invitations;
mod isolation;
mod openapi;
mod ops;
mod otp_sign_in;
mod people_access;
mod plan_confirm;
mod plan_flow;
mod plan_update;
mod planning_setup;
mod preview_as;
mod roles_admin;
mod date_bounds;
mod uploads;
mod versions;
mod media_access;
mod briefs;
mod finals;
mod admin_jobs;
mod gate_fixes;
mod gate3;
#[cfg(feature = "test-endpoints")]
mod media_fixture;
