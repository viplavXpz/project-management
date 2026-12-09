//! Sales jobs of lane D (kinds `chat.<name>`).
//!
//! - `chat.fetch_media { message_id, person_id, media_id, mime_type, file_name }`: a picture or
//!   document a person sent is downloaded from Meta, stored as a sales attachment and tied to
//!   its message. The message shows a placeholder until it arrives.
//! - `chat.number_health` (daily): reads the sending number's quality rating from Meta and
//!   writes the setting the team board shows. Also drops delivery statuses that never found
//!   their message.

use db::sales::attachments::{self, AttachmentKind, NewAttachment};
use db::sales::chat::{inbound, messages};
use db::sales::{live, settings, with_system};
use domain::sales::ids::SalesPersonId;
use domain::sales::live::SalesTopic;
use domain::sales::settings::{NumberHealth, NumberHealthKey};
use providers::ProviderError;
use uuid::Uuid;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;
use db::sales::jobs::JobCtx;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        ("chat.fetch_media", fetch_media),
        ("chat.number_health", number_health),
    ]
}

pub fn periodic() -> Vec<Periodic> {
    vec![Periodic {
        kind: "chat.number_health",
        every: chrono::Duration::hours(24),
    }]
}

/// The most of a picture or document kept.
const MAX_MEDIA_BYTES: usize = 25 * 1024 * 1024;

fn provider_failure(e: ProviderError) -> JobError {
    // The text holds only Meta's numeric codes (never message content).
    match e {
        ProviderError::Unavailable(m) => JobError::Retry(m),
        ProviderError::Rejected(m) => JobError::Dead(m),
    }
}

fn fetch_media(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move { run_fetch_media(&state, &ctx).await })
}

fn extension_for(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "video/mp4" => "mp4",
        "audio/ogg" => "ogg",
        "audio/mpeg" => "mp3",
        "audio/mp4" | "audio/aac" => "m4a",
        "application/pdf" => "pdf",
        _ => "bin",
    }
}

/// A file name that is safe to show: the sender's name when it is plain, else made from the kind.
fn file_name(given: Option<&str>, mime: &str) -> String {
    let given = given
        .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n))
        .map(|n| n.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty() && n.chars().count() <= 120);
    given.unwrap_or_else(|| format!("whatsapp-file.{}", extension_for(mime)))
}

async fn run_fetch_media(state: &AppState, ctx: &JobCtx) -> Result<(), JobError> {
    let uuid_of = |k: &str| {
        ctx.payload[k]
            .as_str()
            .and_then(|s| s.parse::<Uuid>().ok())
            .ok_or_else(|| JobError::Dead(format!("job payload has no {k}")))
    };
    let message_id = uuid_of("message_id")?;
    let person = SalesPersonId(uuid_of("person_id")?);
    let media_id = ctx.payload["media_id"]
        .as_str()
        .ok_or_else(|| JobError::Dead("job payload has no media_id".into()))?
        .to_string();
    let hinted_name = ctx.payload["file_name"].as_str().map(str::to_string);
    let hinted_mime = ctx.payload["mime_type"].as_str().map(str::to_string);

    // Already done by an earlier run that lost its lease?
    let done = with_system(&state.db, ctx.studio, async |c| {
        Ok::<_, sqlx::Error>(
            messages::get(c, message_id)
                .await?
                .is_none_or(|m| m.attachment_id.is_some()),
        )
    })
    .await
    .map_err(|e| JobError::Retry(e.to_string()))?;
    if done {
        return Ok(());
    }

    let sender = state.sales.whatsapp.sender(state);
    let media = sender.media(&media_id).await.map_err(provider_failure)?;
    if media.bytes.len() > MAX_MEDIA_BYTES {
        return Err(JobError::Dead("media is too large to keep".into()));
    }
    let content_type = if media.content_type.trim().is_empty() {
        hinted_mime.unwrap_or_else(|| "application/octet-stream".into())
    } else {
        media.content_type.clone()
    };
    let name = file_name(hinted_name.as_deref(), &content_type);

    let tmp = std::env::temp_dir().join(format!("xp-wa-media-{}", Uuid::now_v7()));
    tokio::fs::write(&tmp, &media.bytes)
        .await
        .map_err(|e| JobError::Retry(format!("temp file: {e}")))?;
    let stored = with_system(&state.db, ctx.studio, async |c| {
        let row = attachments::create(
            c,
            &NewAttachment {
                studio: ctx.studio,
                kind: AttachmentKind::WhatsAppMedia,
                file_name: name.clone(),
                content_type: content_type.clone(),
                bytes: media.bytes.len() as i64,
                person: Some(person),
                ref_id: Some(message_id),
                created_by: None,
            },
        )
        .await?;
        state
            .storage
            .put_file(&row.object_key, &tmp, &content_type)
            .await
            .map_err(|e| sqlx::Error::Protocol(format!("storage: {e}")))?;
        messages::set_attachment(c, message_id, row.id).await?;
        live::hint_all(c, ctx.studio, SalesTopic::Person, Some(person.as_uuid())).await?;
        let owner: Option<Uuid> =
            sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
                .bind(person.as_uuid())
                .fetch_optional(&mut *c)
                .await?
                .flatten();
        if let Some(owner) = owner {
            live::hint_user(
                c,
                ctx.studio,
                domain::ids::UserId(owner),
                SalesTopic::Person,
                Some(person.as_uuid()),
            )
            .await?;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await;
    let _ = tokio::fs::remove_file(&tmp).await;
    stored.map_err(|e| JobError::Retry(e.to_string()))
}

fn number_health(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move { run_number_health(&state, &ctx).await })
}

async fn run_number_health(state: &AppState, ctx: &JobCtx) -> Result<(), JobError> {
    let sender = state.sales.whatsapp.sender(state);
    let rating = sender.quality_rating().await.map_err(provider_failure)?;
    with_system(&state.db, ctx.studio, async |c| {
        settings::put_system::<NumberHealthKey>(
            c,
            ctx.studio,
            &NumberHealth {
                rating: Some(rating),
                checked_at: Some(ctx.now),
            },
        )
        .await?;
        inbound::purge_pending(c, ctx.now - chrono::Duration::days(2)).await?;
        live::hint_all(c, ctx.studio, SalesTopic::Board, None).await?;
        Ok::<_, sqlx::Error>(())
    })
    .await
    .map_err(|e| JobError::Retry(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_is_made_safe() {
        assert_eq!(
            file_name(Some("../../etc/pass wd.pdf"), "application/pdf"),
            "pass wd.pdf"
        );
        assert_eq!(file_name(None, "image/jpeg"), "whatsapp-file.jpg");
        assert_eq!(
            file_name(Some("  "), "application/pdf"),
            "whatsapp-file.pdf"
        );
    }
}
