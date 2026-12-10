//! Routes of lane B (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/settings/day", &["get", "put"]),
    ("/api/sales/reps", &["get"]),
    ("/api/sales/reps/{id}/day", &["put"]),
    ("/api/sales/parked", &["get"]),
    ("/api/sales/parked/bring-back", &["post"]),
    ("/api/sales/parked/close", &["post"]),
    ("/api/sales/today", &["get"]),
    ("/api/sales/today/top-up", &["post"]),
    ("/api/sales/cover", &["get", "post"]),
    ("/api/sales/cover/{id}", &["delete"]),
    ("/api/sales/reps/{id}/hand-over", &["post"]),
    ("/api/sales/reps/team", &["get"]),
    ("/api/sales/team/{user_id}/takes-leads", &["put"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
