//! Lane E (Google): which mail the CRM keeps, bounces, templates, their files and meeting text.
//!
//! Token sealing (AES-256-GCM) lives in `api::sales_deps::google`: this crate has no cipher.

pub mod files;
pub mod links;
pub mod mail;
pub mod meetings;
pub mod profile;
pub mod templates;
