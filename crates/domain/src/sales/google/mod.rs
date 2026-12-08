//! Lane E (Google): which mail the CRM keeps, bounces, templates and meeting text.
//!
//! Token sealing (AES-256-GCM) lives in `api::sales_deps::google`: this crate has no cipher.

pub mod mail;
pub mod meetings;
pub mod templates;
