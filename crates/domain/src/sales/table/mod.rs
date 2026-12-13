//! The sales tables (People, Companies, Today): the columns, the filter and sort grammar and the
//! view document. Pure rules; the SQL is `db::sales::table`. The interface is
//! `docs/superpowers/plans/2026-12-13-sales-tables-contract.md`.

pub mod columns;
pub mod filter;
pub mod sort;
pub mod view;

pub use columns::{Column, ColumnKind, Table};
pub use filter::{Choices, Condition, Filter, FilterError, parse_filters};
pub use sort::{Sort, SortError, parse_sort};
