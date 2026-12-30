//! Routes of lane E (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/google", &["get", "delete"]),
    ("/api/sales/google/connect", &["get"]),
    ("/api/sales/google/callback", &["get"]),
    ("/api/sales/email/{person_id}", &["get"]),
    ("/api/sales/email/{person_id}/send", &["post"]),
    ("/api/sales/email/profile", &["get", "put"]),
    ("/api/sales/email/templates", &["get", "put"]),
    // A template's files (17 Dec: the brochure is the "Brochure" template's PDF).
    ("/api/sales/email/templates/{id}/files", &["post"]),
    (
        "/api/sales/email/templates/{id}/files/{file_id}",
        &["get", "delete"],
    ),
    ("/api/sales/meetings", &["get", "post"]),
    ("/api/sales/meetings/{id}", &["patch", "delete"]),
    // Take what Google Calendar has for a meeting changed there (30 Dec).
    ("/api/sales/meetings/{id}/from-google", &["post"]),
    (
        "/api/sales/meetings/{id}/reminders/{reminder_id}",
        &["delete"],
    ),
];

/// (method, path template) that answer without a session (provider callbacks).
pub const OPEN: &[(&str, &str)] = &[];
