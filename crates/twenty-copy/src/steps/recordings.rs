//! Call recordings. The file is found in Twenty's stored files (`--files`), copied to
//! `<--files-out>/sales/<studio>/recording/<attachment id>` (the bucket layout, ready to
//! upload) and given an attachment row of kind `recording` on its call, like lane C's own.
//! Without `--files` recordings are counted, not failed.

use std::path::{Path, PathBuf};

use sqlx::PgConnection;
use uuid::Uuid;

use super::Ctx;
use crate::report::StepReport;
use crate::{Error, Result};

/// Find `<file id>` or `<file id>.<ext>` anywhere under `root`.
fn find_file(root: &Path, id: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && (name == id || name.starts_with(&format!("{id}.")))
            {
                return Some(path);
            }
        }
    }
    None
}

fn content_type(ext: &str) -> &'static str {
    match ext {
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" | "mp4" => "audio/mp4",
        _ => "audio/mpeg",
    }
}

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("recordings") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let now = ctx.opts.now;
    let mut r = StepReport::new("recordings");
    let Some(calls) = &ctx.snap.calls else {
        r.note("this backup has no call table");
        ctx.report.steps.push(r);
        return Ok(());
    };
    for c in calls.iter().filter(|c| !c.deleted) {
        let Some((file_id, ext)) = &c.recording_file else {
            continue;
        };
        r.read += 1;
        let Some(root) = &ctx.opts.files else {
            r.skip("not copied: no file access");
            continue;
        };
        let Some(out_root) = ctx.opts.files_out.clone() else {
            r.skip("not copied: no file access");
            continue;
        };
        let twenty_id = format!("recording:{}", c.id);
        let call: Option<(Uuid, Option<Uuid>, Option<Uuid>)> = ctx
            .sink
            .run(async |conn: &mut PgConnection| {
                Ok(sqlx::query_as(
                    "select id, person_id, rep_id from app.sales_calls where studio_id = $1 and twenty_id = $2",
                )
                .bind(studio)
                .bind(c.id.to_string())
                .fetch_optional(conn)
                .await?)
            })
            .await?;
        let Some((call_id, person, rep)) = call else {
            r.skip("call not copied");
            continue;
        };
        let Some(path) = find_file(root, file_id) else {
            r.skip("file not found in Twenty's files");
            continue;
        };
        let bytes =
            std::fs::read(&path).map_err(|e| Error::Other(format!("reading a recording: {e}")))?;
        let file_name = format!("{call_id}.{ext}");
        let (attachment, created) = ctx
            .sink
            .run(async |conn: &mut PgConnection| {
                let existing: Option<(Uuid, String)> = sqlx::query_as(
                    "select id, object_key from app.sales_attachments where studio_id = $1 and twenty_id = $2",
                )
                .bind(studio)
                .bind(&twenty_id)
                .fetch_optional(&mut *conn)
                .await?;
                if let Some(e) = existing {
                    return Ok((e, false));
                }
                let id = Uuid::now_v7();
                let key = db::sales::attachments::object_key(domain::ids::StudioId(studio), db::sales::attachments::AttachmentKind::Recording, id);
                sqlx::query(
                    "insert into app.sales_attachments (id, studio_id, kind, object_key, file_name, content_type, bytes, \
                       person_id, ref_id, created_by, twenty_id, created_at) \
                     values ($1, $2, 'recording', $3, $4, $5, $6, $7, $8, $9, $10, $11)",
                )
                .bind(id)
                .bind(studio)
                .bind(&key)
                .bind(&file_name)
                .bind(content_type(ext))
                .bind(bytes.len() as i64)
                .bind(person)
                .bind(call_id)
                .bind(rep)
                .bind(&twenty_id)
                .bind(now)
                .execute(conn)
                .await?;
                Ok(((id, key), true))
            })
            .await?;
        if !ctx.opts.dry_run {
            let dest = out_root.join(&attachment.1);
            if let Some(dir) = dest.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| Error::Other(format!("creating a folder: {e}")))?;
            }
            std::fs::write(&dest, &bytes)
                .map_err(|e| Error::Other(format!("writing a recording: {e}")))?;
        }
        if created {
            r.created += 1;
        } else {
            r.unchanged += 1;
        }
    }
    ctx.report.steps.push(r);
    Ok(())
}
