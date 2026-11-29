//! Renditions (web proxies, sprites, posters, web images, optimised GLBs) as the request side
//! reads them. They are written only by the worker (`worker_side`); a re-process supersedes the
//! old rows in the same commit that inserts the new ones, so "current" is never empty while a
//! file is ready.

use domain::ids::{FileId, RenditionId};
use domain::media::Rendition;
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

/// A current rendition. `object_key` is for minting a signed URL after the caller's checks;
/// it is never sent to a browser or logged.
#[derive(Debug, Clone, PartialEq)]
pub struct RenditionRow {
    pub id: RenditionId,
    pub kind: Rendition,
    pub object_key: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub meta: Value,
}

type Raw = (
    Uuid,
    String,
    String,
    String,
    i64,
    Option<i32>,
    Option<i32>,
    Value,
);

/// The current (not superseded) renditions of a file the caller can see, by kind.
pub async fn current_for_file(
    conn: &mut PgConnection,
    file: FileId,
) -> Result<Vec<RenditionRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(
        "select id, kind, object_key, content_type, size_bytes, width, height, meta \
         from app.renditions where file_id = $1 and superseded_at is null order by kind",
    )
    .bind(file.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(id, kind, object_key, content_type, size_bytes, width, height, meta)| {
                Some(RenditionRow {
                    id: RenditionId(id),
                    kind: Rendition::from_key(&kind)?,
                    object_key,
                    content_type,
                    size_bytes,
                    width,
                    height,
                    meta,
                })
            },
        )
        .collect())
}
