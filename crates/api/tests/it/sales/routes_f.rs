//! Routes of lane F (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/imports", &["get", "post"]),
    ("/api/sales/imports/preview", &["post"]),
    ("/api/sales/imports/apollo/lists", &["get"]),
    ("/api/sales/imports/{id}", &["get"]),
    ("/api/sales/imports/{id}/recount", &["post"]),
    ("/api/sales/imports/{id}/people", &["get"]),
    ("/api/sales/imports/{id}/undo", &["post"]),
    ("/api/sales/imports/{id}/review", &["get"]),
    ("/api/sales/imports/{id}/review/{n}", &["post"]),
    ("/api/sales/lists", &["get"]),
    ("/api/sales/lists/order", &["put"]),
    ("/api/sales/lists/{id}", &["patch"]),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
