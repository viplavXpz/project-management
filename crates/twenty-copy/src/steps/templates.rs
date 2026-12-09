//! Old email templates, written to a JSON file for the sales lead's template screen. The
//! file has the shape of lane E's `PUT /api/sales/email/templates`; loading it is a
//! switch-over step, so this lane does not depend on lane E's table.

use serde_json::json;

use super::Ctx;
use crate::report::StepReport;
use crate::{Error, Result};

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("templates") {
        return Ok(());
    }
    let mut r = StepReport::new("templates");
    let mut out = Vec::new();
    for t in &ctx.snap.templates {
        r.read += 1;
        if t.deleted {
            r.skip("deleted in Twenty");
            continue;
        }
        if t.name.is_empty() {
            r.skip("template has no name");
            continue;
        }
        if t.has_files {
            r.note("had attached files (not exported)");
        }
        out.push(json!({ "kind": "email", "name": t.name, "subject": t.subject, "body": t.body, "active": true }));
        r.created += 1;
    }
    if let (Some(path), false) = (&ctx.opts.templates_out, ctx.opts.dry_run) {
        let text = serde_json::to_string_pretty(&json!({ "templates": out }))
            .map_err(|e| Error::Other(e.to_string()))?;
        std::fs::write(path, text).map_err(|e| Error::Other(format!("writing templates: {e}")))?;
    }
    ctx.report.steps.push(r);
    Ok(())
}
