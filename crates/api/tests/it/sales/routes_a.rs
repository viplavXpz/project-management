//! Routes of lane A (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/people", &["get", "post"]),
    // The sales redesign: the countries in use (People's Country filter).
    ("/api/sales/people/countries", &["get"]),
    ("/api/sales/people/{id}", &["get", "patch"]),
    ("/api/sales/people/{id}/phones", &["post"]),
    (
        "/api/sales/people/{id}/phones/{phone_id}",
        &["patch", "delete"],
    ),
    ("/api/sales/people/{id}/status", &["post"]),
    ("/api/sales/people/{id}/timeline", &["get"]),
    ("/api/sales/people/{id}/notes", &["post"]),
    // Laid by the foundation (contract C5.1).
    ("/api/sales/people/{id}/wrap-up", &["post"]),
    ("/api/sales/companies", &["get", "post"]),
    ("/api/sales/companies/{id}", &["get", "patch"]),
    ("/api/sales/assign", &["post"]),
    ("/api/sales/statuses", &["get"]),
    // The sales redesign: one status at a time (the old list PUT is gone).
    ("/api/sales/settings/statuses", &["post"]),
    ("/api/sales/settings/statuses/{key}", &["patch", "delete"]),
    // The follow-ups of Dec 2026.
    ("/api/sales/settings/follow-ups", &["get", "put"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
