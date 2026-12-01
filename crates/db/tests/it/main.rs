//! All integration tests of this crate in one test binary: each separate file under tests/
//! would be linked on its own, and linking dominates the build time.

mod auth_data;
mod client_aware_rls;
mod client_decisions_schema;
mod deliveries;
mod finals_withdraw;
mod gate3;
mod gate_fixes;
mod jobs;
mod media_rls;
mod my_work;
mod planning_edit;
mod planning_integrity;
mod planning_rls;
mod planning_setup;
mod plans;
mod read_only;
mod recorded_decisions;
mod rls;
mod schedule_change;
mod schedule_crossing;
mod schedule_read;
mod uploads;
mod versions;
mod worker_gate;
mod worker_side;
