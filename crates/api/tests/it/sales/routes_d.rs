//! Routes of lane D (the overview's lane table), read by `openapi_lists_all_routes` and the
//! permission matrix. The lane adds its own entries here and nowhere else.

/// (path template, methods) the lane documents.
pub const ROUTES: &[(&str, &[&str])] = &[
    ("/api/sales/whatsapp/templates", &["get", "put"]),
    ("/api/sales/whatsapp/media/{attachment_id}", &["get"]),
    ("/api/sales/whatsapp/{person_id}", &["get"]),
    ("/api/sales/whatsapp/{person_id}/send", &["post"]),
    // The one-click follow-up after the brochure (Dec 2026).
    ("/api/sales/whatsapp/{person_id}/follow-up", &["post"]),
    ("/api/sales/inbox", &["get"]),
    ("/api/sales/inbox/count", &["get"]),
    ("/api/sales/inbox/undo", &["post"]),
    ("/api/sales/inbox/{person_id}/done", &["post"]),
    ("/api/sales/inbox/{person_id}/claim", &["post"]),
];

/// (method, path template) that answer without a session (provider callbacks). The WhatsApp
/// webhook is the portal's own (`/api/hooks/whatsapp`), not a sales route.
pub const OPEN: &[(&str, &str)] = &[];
