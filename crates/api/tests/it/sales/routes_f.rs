//! Routes of lane F (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/imports", &["get", "post"]),
    ("/api/sales/imports/preview", &["post"]),
    ("/api/sales/imports/apollo/lists", &["get"]),
    ("/api/sales/imports/{id}/apollo", &["get"]),
    ("/api/sales/apollo/rates", &["get"]),
    ("/api/sales/apollo/fetch/preview", &["post"]),
    ("/api/sales/apollo/fetch", &["post"]),
    ("/api/sales/apollo/fetches/{id}", &["get"]),
    ("/api/sales/apollo/numbers/{token}", &["post"]),
    ("/api/sales/imports/{id}", &["get"]),
    ("/api/sales/imports/{id}/recount", &["post"]),
    // Round 4, 9.6: an Apollo list is read in the background; its preview is asked for here.
    ("/api/sales/imports/{id}/preview", &["get"]),
    ("/api/sales/imports/{id}/people", &["get"]),
    ("/api/sales/imports/{id}/undo", &["post"]),
    ("/api/sales/imports/{id}/review", &["get"]),
    ("/api/sales/imports/{id}/review/close-safe", &["post"]),
    ("/api/sales/imports/{id}/review/{n}", &["post"]),
    ("/api/sales/lists", &["get"]),
    ("/api/sales/lists/order", &["put"]),
    ("/api/sales/lists/{id}", &["patch"]),
    // The Imports page (27 Dec 2026): archive a list, and bring it back.
    ("/api/sales/lists/{id}/archive", &["post"]),
    ("/api/sales/lists/{id}/unarchive", &["post"]),
    // Markets (22 Dec 2026): a list's market, and its leads with it.
    ("/api/sales/lists/{id}/market", &["post"]),
];

/// (method, path template) that answer without a session (provider callbacks).
/// Apollo's numbers webhook: the token in the path is the only key (unknown token: 404).
pub const OPEN: &[(&str, &str)] = &[("POST", "/api/sales/apollo/numbers/{token}")];
