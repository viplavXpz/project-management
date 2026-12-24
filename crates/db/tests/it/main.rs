//! All integration tests of this crate in one test binary: each separate file under tests/
//! would be linked on its own, and linking dominates the build time.

mod assignments;
mod audit_23dec;
mod audit_r2_sales;
mod audit_read;
mod auth_data;
mod client_aware_rls;
mod client_decisions_schema;
mod client_progress;
mod comments;
mod commit_order;
mod contact;
mod delays;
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
mod review_core;
mod review_rls;
mod review_status;
mod review_worker;
mod rls;
mod rollback_delay_history;
mod rolling_release;
mod rounds;
// Sales CRM
mod brochure_template;
mod markets_upgrade;
mod one_company;
mod one_role;
mod sales_core;
mod sales_statuses;
mod schedule_change;
mod schedule_crossing;
mod schedule_read;
mod sec11_refusals;
mod uploads;
mod versions;
mod worker_gate;
mod worker_side;
// Plan 7
mod live_events;
mod notify_schema;
// Plan 8:
mod auth_hygiene;
mod exports;
mod media_delete;
mod privacy;
// Plan 8 H8:
mod backup_runs;
// FX8:
mod invariants;
mod upgrade_order;
// Plan 8 H7:
mod ops;
mod record_limit;
mod security_checklist;
// E2E fix round FX1:
mod pool_release;
mod write_policies_fx1;
// UI redesign A2: Find and "New lead" (0091).
mod find;
// Apollo de-duplication (18 Dec 2026): the import keys in SQL and Rust agree.
mod import_keys;
