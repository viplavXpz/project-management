//! Routes of lane C (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/calls", &["post"]),
    ("/api/sales/calls/{id}", &["get"]),
    ("/api/sales/calls/{id}/ended", &["post"]),
    ("/api/sales/calls/{id}/caller", &["get"]),
    ("/api/sales/calls/{id}/recording", &["get"]),
    ("/api/sales/calls/pending-wrap-up", &["get"]),
    ("/api/sales/people/{id}/calls", &["get"]),
    ("/api/sales/calling/config", &["get"]),
    ("/api/sales/calling/ready", &["post"]),
    ("/api/sales/calling/users", &["get"]),
    ("/api/sales/calling/users/{user_id}", &["put"]),
    ("/api/sales/calling/users/{user_id}/provision", &["post"]),
    ("/api/sales/settings/calling", &["get", "put"]),
    ("/api/hooks/calls/exotel", &["post"]),
    ("/api/hooks/calls/exotel/route", &["get"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[
    ("POST", "/api/hooks/calls/exotel"),
    ("GET", "/api/hooks/calls/exotel/route"),
];
