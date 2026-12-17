//! Sales files (recordings, brochures, WhatsApp media, email attachments, template files) — their own table,
//! never the project files table (contract C4). Object keys: `sales/{studio}/{kind}/{id}`.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Recording,
    Brochure,
    WhatsAppMedia,
    EmailAttachment,
    /// A file of an email template (migration 0118), such as the brochure PDF.
    TemplateFile,
}

impl AttachmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AttachmentKind::Recording => "recording",
            AttachmentKind::Brochure => "brochure",
            AttachmentKind::WhatsAppMedia => "whatsapp_media",
            AttachmentKind::EmailAttachment => "email_attachment",
            AttachmentKind::TemplateFile => "template_file",
        }
    }
}

/// One `app.sales_attachments` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct AttachmentRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub kind: String,
    pub object_key: String,
    pub file_name: String,
    pub content_type: String,
    pub bytes: i64,
    pub person_id: Option<Uuid>,
    pub ref_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub twenty_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub const ATTACHMENT_COLS: &str = "id, studio_id, kind, object_key, file_name, content_type, bytes, \
     person_id, ref_id, created_by, twenty_id, created_at";

#[derive(Debug, Clone, PartialEq)]
pub struct NewAttachment {
    pub studio: StudioId,
    pub kind: AttachmentKind,
    pub file_name: String,
    pub content_type: String,
    pub bytes: i64,
    pub person: Option<SalesPersonId>,
    pub ref_id: Option<Uuid>,
    pub created_by: Option<UserId>,
}

/// The object key of an attachment.
pub fn object_key(studio: StudioId, kind: AttachmentKind, id: Uuid) -> String {
    format!("sales/{studio}/{}/{id}", kind.as_str())
}

/// Insert the row; `object_key` of the result is where the bytes go.
pub async fn create(
    conn: &mut PgConnection,
    new: &NewAttachment,
) -> Result<AttachmentRow, sqlx::Error> {
    let id = Uuid::now_v7();
    sqlx::query_as(&format!(
        "insert into app.sales_attachments \
           (id, studio_id, kind, object_key, file_name, content_type, bytes, person_id, ref_id, created_by) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) returning {ATTACHMENT_COLS}"
    ))
    .bind(id)
    .bind(new.studio.as_uuid())
    .bind(new.kind.as_str())
    .bind(object_key(new.studio, new.kind, id))
    .bind(&new.file_name)
    .bind(&new.content_type)
    .bind(new.bytes)
    .bind(new.person.map(|p| p.as_uuid()))
    .bind(new.ref_id)
    .bind(new.created_by.map(|u| u.as_uuid()))
    .fetch_one(conn)
    .await
}

/// The attachment, when visible.
pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<AttachmentRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {ATTACHMENT_COLS} from app.sales_attachments where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// Delete the attachment's row (when visible); the row it was, so its bytes can go too.
pub async fn delete(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Option<AttachmentRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "delete from app.sales_attachments where id = $1 returning {ATTACHMENT_COLS}"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}
