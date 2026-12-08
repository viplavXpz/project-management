//! Routes of lane A (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    // Laid by the foundation (contract C5.1).
    ("/api/sales/people/{id}/wrap-up", &["post"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
