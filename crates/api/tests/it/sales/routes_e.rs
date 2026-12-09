//! Routes of lane E (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/google", &["get", "delete"]),
    ("/api/sales/google/connect", &["get"]),
    ("/api/sales/google/callback", &["get"]),
    ("/api/sales/email/{person_id}", &["get"]),
    ("/api/sales/email/{person_id}/send", &["post"]),
    ("/api/sales/email/{person_id}/brochure", &["post"]),
    ("/api/sales/email/templates", &["get", "put"]),
    ("/api/sales/email/templates/{id}/attachment", &["post"]),
    ("/api/sales/meetings", &["get", "post"]),
    ("/api/sales/meetings/{id}", &["patch", "delete"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
