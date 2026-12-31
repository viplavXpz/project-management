//! Routes of lane H (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/settings/lead", &["get", "put"]),
    ("/api/sales/board", &["get"]),
    ("/api/sales/numbers", &["get"]),
    ("/api/sales/numbers.csv", &["get"]),
    ("/api/sales/numbers/rep", &["get"]),
    ("/api/sales/numbers/report", &["get"]),
    ("/api/sales/numbers/report.csv", &["get"]),
    ("/api/sales/onboard/{company_id}/check", &["get"]),
    ("/api/sales/onboard", &["post"]),
    ("/api/sales/emails/sent", &["get"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
