//! All integration tests of this crate in one test binary: each separate file under tests/
//! would be linked on its own, and linking dominates the build time.

mod auth_data;
mod client_aware_rls;
mod deliveries;
mod media_rls;
mod planning_edit;
mod planning_rls;
mod planning_setup;
mod plans;
mod read_only;
mod rls;
mod planning_integrity;
mod jobs;
mod worker_side;
mod versions;
mod uploads;
mod gate_fixes;
mod gate3;
mod worker_gate;
