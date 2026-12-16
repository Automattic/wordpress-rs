use crate::{
    DbTable, RowId, SqliteDbError,
    context::{IsContext, ViewContext},
    db_types::{
        db_site::DbSite,
        helpers::{
            deserialize_json_value, get_date_string, get_id, get_optional_id, parse_datetime,
            parse_enum, serialize_value_to_json,
        },
        media::{DbMediaWithViewContext, MediaViewContextColumn},
        row_ext::RowExt,
    },
    entity::{EntityId, FullEntity},
    repository::{QueryExecutor, TransactionManager},
};
use rusqlite::{OptionalExtension, Row};
use std::{collections::HashMap, marker::PhantomData, sync::Arc};
use wp_api::{
    WpAdditionalFields,
    media::{
        MediaCaptionWithViewContext, MediaDescriptionWithViewContext, MediaId, MediaWithViewContext,
    },
    posts::{PostGuidWithViewContext, PostTitleWithViewContext},
    prelude::WpGmtDateTime,
};

/// Entity-specific context trait for Media.
///
/// Mirrors `PostContext` but omits the term-relationship preload: media has no
/// categories or tags, so `from_row` takes only `&Row`.
pub trait MediaContext: IsContext {
    type Media;
    type DbMedia;

    fn table() -> DbTable;
    fn from_row(row: &Row) -> Result<Self::DbMedia, SqliteDbError>;
    fn rowid(db: &Self::DbMedia) -> RowId;
}

/// Repository for managing media in the database.
///
/// Generic over `MediaContext`; currently implemented for `ViewContext`.
pub struct MediaRepository<C: MediaContext> {
    _phantom: PhantomData<C>,
}

impl<C: MediaContext> Default for MediaRepository<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: MediaContext> MediaRepository<C> {
    pub fn new() -> Self {
        Self {
            _phantom: PhantomData,
        }
    }

    pub fn table_name() -> &'static str {
        C::table().table_name()
    }

    /// Select a media row by its EntityId.
    ///
    /// Returns an error if the EntityId's table doesn't match this repository's context.
    pub fn select_by_entity_id(
        &self,
        executor: &impl QueryExecutor,
        entity_id: &EntityId,
    ) -> Result<Option<FullEntity<C::DbMedia>>, SqliteDbError> {
        entity_id.validate_table(C::table())?;

        let sql = format!(
            "SELECT * FROM {} WHERE db_site_id = ? AND rowid = ?",
            Self::table_name()
        );
        let mut stmt = executor.prepare(&sql)?;
        let db_media = stmt
            .query_row([entity_id.db_site.row_id, entity_id.rowid], |row| {
                C::from_row(row).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
            })
            .optional()
            .map_err(SqliteDbError::from)?;

        Ok(db_media.map(|db_media| {
            let entity_id = Arc::new(*entity_id);
            FullEntity::new(entity_id, db_media)
        }))
    }

    /// Select all media rows for a given site.
    ///
    /// Unlike posts, media has no equivalent of status-filtered queries at the repository
    /// level (filtering happens at the API layer), so this is implemented directly without
    /// a `select_by_filter` indirection.
    pub fn select_all(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
    ) -> Result<Vec<FullEntity<C::DbMedia>>, SqliteDbError> {
        let sql = format!("SELECT * FROM {} WHERE db_site_id = ?", Self::table_name());
        let mut stmt = executor.prepare(&sql)?;
        let rows = stmt
            .query_map([site.row_id], |row| {
                C::from_row(row).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(SqliteDbError::from)?;

        Ok(rows
            .into_iter()
            .map(|db_media| {
                let rowid = C::rowid(&db_media);
                let entity_id = Arc::new(EntityId::new(*site, C::table(), rowid));
                FullEntity::new(entity_id, db_media)
            })
            .collect())
    }

    /// Select a media row by its WordPress media ID for a given site.
    pub fn select_by_media_id(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        media_id: MediaId,
    ) -> Result<Option<FullEntity<C::DbMedia>>, SqliteDbError> {
        let sql = format!(
            "SELECT * FROM {} WHERE db_site_id = ? AND id = ?",
            Self::table_name()
        );
        let mut stmt = executor.prepare(&sql)?;
        let db_media = stmt
            .query_row(rusqlite::params![site.row_id, media_id.0], |row| {
                C::from_row(row).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
            })
            .optional()
            .map_err(SqliteDbError::from)?;

        Ok(db_media.map(|db_media| {
            let rowid = C::rowid(&db_media);
            let entity_id = Arc::new(EntityId::new(*site, C::table(), rowid));
            FullEntity::new(entity_id, db_media)
        }))
    }

    /// Select `modified_gmt` timestamps for multiple media items by their WordPress media IDs.
    ///
    /// Lightweight query used for staleness detection; media not present in the cache are
    /// omitted from the result. A cached item whose `modified_gmt` is absent or unreadable
    /// maps to `None`, so a caller can tell it apart from one that isn't cached and decide
    /// for itself rather than being handed silence.
    pub fn select_modified_gmt_by_ids(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        media_ids: &[MediaId],
    ) -> Result<HashMap<MediaId, Option<WpGmtDateTime>>, SqliteDbError> {
        if media_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let ids_str = media_ids
            .iter()
            .map(|id| id.0.to_string())
            .collect::<Vec<_>>()
            .join(", ");

        let sql = format!(
            "SELECT id, modified_gmt FROM {} WHERE db_site_id = ? AND id IN ({})",
            Self::table_name(),
            ids_str
        );

        let mut stmt = executor.prepare(&sql)?;
        let rows = stmt.query_map([site.row_id], |row| {
            let id: i64 = row.get(0)?;
            let modified_gmt_str: Option<String> = row.get(1)?;
            Ok((id, modified_gmt_str))
        })?;

        Ok(rows
            .filter_map(|row_result| {
                let (id, modified_gmt_str) = row_result.ok()?;
                let modified_gmt = modified_gmt_str.and_then(|s| s.parse::<WpGmtDateTime>().ok());
                Some((MediaId(id), modified_gmt))
            })
            .collect())
    }

    /// Delete a media row by its EntityId.
    ///
    /// Returns the number of rows deleted (0 or 1). Unlike posts, no term relationships
    /// are involved.
    pub fn delete_by_entity_id(
        &self,
        executor: &impl QueryExecutor,
        entity_id: &EntityId,
    ) -> Result<usize, SqliteDbError> {
        entity_id.validate_table(C::table())?;

        let sql = format!(
            "SELECT id FROM {} WHERE db_site_id = ? AND rowid = ?",
            Self::table_name()
        );
        let mut stmt = executor.prepare(&sql)?;
        let media_id = stmt
            .query_row([entity_id.db_site.row_id, entity_id.rowid], |row| {
                row.get::<_, i64>(0)
            })
            .optional()
            .map_err(SqliteDbError::from)?;

        match media_id {
            Some(id) => self.delete_by_media_id(executor, &entity_id.db_site, MediaId(id)),
            None => Ok(0),
        }
    }

    /// Delete a media row by its WordPress media ID for a given site.
    pub fn delete_by_media_id(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
        media_id: MediaId,
    ) -> Result<usize, SqliteDbError> {
        let sql = format!(
            "DELETE FROM {} WHERE db_site_id = ? AND id = ?",
            Self::table_name()
        );
        executor.execute(&sql, rusqlite::params![site.row_id, media_id.0])
    }

    /// Get the total count of media rows for a given site.
    pub fn count(
        &self,
        executor: &impl QueryExecutor,
        site: &DbSite,
    ) -> Result<i64, SqliteDbError> {
        let sql = format!(
            "SELECT COUNT(*) FROM {} WHERE db_site_id = ?",
            Self::table_name()
        );
        let mut stmt = executor.prepare(&sql)?;
        stmt.query_row([site.row_id], |row| row.get(0))
            .map_err(SqliteDbError::from)
    }
}

impl MediaContext for ViewContext {
    type Media = MediaWithViewContext;
    type DbMedia = DbMediaWithViewContext;

    fn table() -> DbTable {
        DbTable::MediaViewContext
    }

    fn from_row(row: &Row) -> Result<Self::DbMedia, SqliteDbError> {
        use MediaViewContextColumn::*;

        let row_id: RowId = row.get_column(Rowid)?;
        let db_site_id: RowId = row.get_column(MediaViewContextColumn::DbSiteId)?;

        // media_details is stored as raw JSON text and reconstructed into a `Box<RawValue>`.
        // Parsing here keeps the on-disk payload byte-for-byte identical to what was written,
        // while still validating that the stored value is syntactically valid JSON.
        let media_details_json: String = row.get_column(MediaDetails)?;
        let media_details_payload: Box<serde_json::value::RawValue> =
            serde_json::from_str(&media_details_json).map_err(|e| {
                SqliteDbError::SqliteError(format!("Failed to parse media_details JSON: {}", e))
            })?;
        let media_details = Arc::new(wp_api::media::MediaDetails {
            payload: media_details_payload,
        });

        let media = MediaWithViewContext {
            id: get_id(row, Id)?,
            date: get_date_string(row, Date)?,
            date_gmt: parse_datetime(row, DateGmt)?,
            guid: PostGuidWithViewContext {
                rendered: row.get_column(GuidRendered)?,
            },
            link: row.get_column(Link)?,
            modified: get_date_string(row, Modified)?,
            modified_gmt: parse_datetime(row, ModifiedGmt)?,
            slug: row.get_column(Slug)?,
            status: parse_enum(row, Status)?,
            post_type: row.get_column(PostType)?,
            title: PostTitleWithViewContext {
                rendered: row.get_column(TitleRendered)?,
            },
            author: get_id(row, Author)?,
            comment_status: parse_enum(row, CommentStatus)?,
            ping_status: parse_enum(row, PingStatus)?,
            template: row.get_column(Template)?,
            alt_text: row.get_column(AltText)?,
            caption: MediaCaptionWithViewContext {
                rendered: row.get_column(CaptionRendered)?,
            },
            description: MediaDescriptionWithViewContext {
                rendered: row.get_column(DescriptionRendered)?,
            },
            media_type: parse_enum(row, MediaType)?,
            mime_type: row.get_column(MimeType)?,
            media_details,
            post_id: get_optional_id(row, PostId)?,
            source_url: row.get_column(SourceUrl)?,
            additional_fields: deserialize_json_value::<WpAdditionalFields>(
                row.get_column(AdditionalFields)?,
            )?
            .map(Arc::new),
        };

        Ok(DbMediaWithViewContext {
            row_id,
            db_site_id,
            media,
            last_fetched_at: row.get_column(LastFetchedAt)?,
        })
    }

    fn rowid(db: &Self::DbMedia) -> RowId {
        db.row_id
    }
}

impl MediaRepository<ViewContext> {
    /// Upsert a media row with view context (atomic transaction).
    ///
    /// Uses a transaction even though only one table is touched, matching the posts
    /// pattern and leaving room for future composability (e.g. associated metadata
    /// tables) without changing the public signature.
    pub fn upsert(
        &self,
        transaction_manager: &mut impl TransactionManager,
        site: &DbSite,
        media: &MediaWithViewContext,
    ) -> Result<EntityId, SqliteDbError> {
        let tx = transaction_manager.transaction()?;

        let upsert_sql = format!(
            r#"
            INSERT INTO {} (
                db_site_id, id, date, date_gmt, link, modified, modified_gmt, slug, status, post_type,
                author, comment_status, ping_status,
                template, alt_text, media_type, mime_type, source_url, post_id,
                guid_rendered, title_rendered, caption_rendered, description_rendered,
                media_details, additional_fields
            ) VALUES (
                :db_site_id, :id, :date, :date_gmt, :link, :modified, :modified_gmt, :slug, :status, :post_type,
                :author, :comment_status, :ping_status,
                :template, :alt_text, :media_type, :mime_type, :source_url, :post_id,
                :guid_rendered, :title_rendered, :caption_rendered, :description_rendered,
                :media_details, :additional_fields
            )
            ON CONFLICT(db_site_id, id) DO UPDATE SET
                date = excluded.date,
                date_gmt = excluded.date_gmt,
                link = excluded.link,
                modified = excluded.modified,
                modified_gmt = excluded.modified_gmt,
                slug = excluded.slug,
                status = excluded.status,
                post_type = excluded.post_type,
                author = excluded.author,
                comment_status = excluded.comment_status,
                ping_status = excluded.ping_status,
                template = excluded.template,
                alt_text = excluded.alt_text,
                media_type = excluded.media_type,
                mime_type = excluded.mime_type,
                source_url = excluded.source_url,
                post_id = excluded.post_id,
                guid_rendered = excluded.guid_rendered,
                title_rendered = excluded.title_rendered,
                caption_rendered = excluded.caption_rendered,
                description_rendered = excluded.description_rendered,
                media_details = excluded.media_details,
                additional_fields = excluded.additional_fields,
                last_fetched_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
            RETURNING rowid
            "#,
            Self::table_name()
        );

        let media_rowid: i64 = tx
            .query_row(
                &upsert_sql,
                rusqlite::named_params! {
                    ":db_site_id": site.row_id,
                    ":id": media.id.0,
                    ":date": media.date.value,
                    ":date_gmt": media.date_gmt.to_string(),
                    ":link": media.link,
                    ":modified": media.modified.value,
                    ":modified_gmt": media.modified_gmt.to_string(),
                    ":slug": media.slug,
                    ":status": media.status.to_string(),
                    ":post_type": media.post_type,
                    ":author": media.author.0,
                    ":comment_status": media.comment_status.to_string(),
                    ":ping_status": media.ping_status.to_string(),
                    ":template": media.template,
                    ":alt_text": media.alt_text,
                    ":media_type": media.media_type.to_string(),
                    ":mime_type": media.mime_type,
                    ":source_url": media.source_url,
                    ":post_id": media.post_id.map(|p| p.0),
                    ":guid_rendered": media.guid.rendered,
                    ":title_rendered": media.title.rendered,
                    ":caption_rendered": media.caption.rendered,
                    ":description_rendered": media.description.rendered,
                    ":media_details": media.media_details.payload.get(),
                    ":additional_fields": serialize_value_to_json(&media.additional_fields)?,
                },
                |row| row.get(0),
            )
            .map_err(SqliteDbError::from)?;
        let media_rowid = RowId(media_rowid);

        tx.commit().map_err(SqliteDbError::from)?;
        Ok(EntityId::new(*site, ViewContext::table(), media_rowid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MigrationManager,
        db_types::{row_ext::ColumnIndex, self_hosted_site::SelfHostedSite},
        repository::sites::SiteRepository,
        test_fixtures::{get_table_column_names, media::MediaBuilder},
    };
    use rusqlite::Connection;
    use wp_api::{
        jetpack::videopress::{JetpackVideoPress, JetpackVideoPressExtension},
        media::{MediaId, MediaStatus},
        posts::PostTitleWithViewContext,
    };

    fn setup_db() -> (Connection, DbSite) {
        let mut conn = Connection::open_in_memory().expect("open in-memory db");
        let mut mgr = MigrationManager::new(&conn).expect("migration manager");
        mgr.perform_migrations().expect("migrations");
        let db_site = SiteRepository
            .upsert_self_hosted_site(
                &mut conn,
                &SelfHostedSite {
                    url: "https://test.local".into(),
                    api_root: "https://test.local/wp-json".into(),
                },
            )
            .expect("upsert site")
            .db_site;
        (conn, db_site)
    }

    /// Verify that MediaViewContextColumn enum values match the actual database schema.
    /// Protects against column reordering in migrations breaking positional index mapping.
    #[test]
    fn test_media_view_context_column_enum_matches_schema() {
        use MediaViewContextColumn::*;

        let (conn, _site) = setup_db();
        let columns = get_table_column_names(&conn, "media_view_context");

        assert_eq!(columns[Rowid.as_index()], "rowid");
        assert_eq!(columns[DbSiteId.as_index()], "db_site_id");
        assert_eq!(columns[Id.as_index()], "id");
        assert_eq!(columns[Date.as_index()], "date");
        assert_eq!(columns[DateGmt.as_index()], "date_gmt");
        assert_eq!(columns[Link.as_index()], "link");
        assert_eq!(columns[Modified.as_index()], "modified");
        assert_eq!(columns[ModifiedGmt.as_index()], "modified_gmt");
        assert_eq!(columns[Slug.as_index()], "slug");
        assert_eq!(columns[Status.as_index()], "status");
        assert_eq!(columns[PostType.as_index()], "post_type");
        assert_eq!(columns[Author.as_index()], "author");
        assert_eq!(columns[CommentStatus.as_index()], "comment_status");
        assert_eq!(columns[PingStatus.as_index()], "ping_status");
        assert_eq!(columns[Template.as_index()], "template");
        assert_eq!(columns[AltText.as_index()], "alt_text");
        assert_eq!(columns[MediaType.as_index()], "media_type");
        assert_eq!(columns[MimeType.as_index()], "mime_type");
        assert_eq!(columns[SourceUrl.as_index()], "source_url");
        assert_eq!(columns[PostId.as_index()], "post_id");
        assert_eq!(columns[GuidRendered.as_index()], "guid_rendered");
        assert_eq!(columns[TitleRendered.as_index()], "title_rendered");
        assert_eq!(columns[CaptionRendered.as_index()], "caption_rendered");
        assert_eq!(
            columns[DescriptionRendered.as_index()],
            "description_rendered"
        );
        assert_eq!(columns[MediaDetails.as_index()], "media_details");
        assert_eq!(columns[LastFetchedAt.as_index()], "last_fetched_at");
        assert_eq!(columns[AdditionalFields.as_index()], "additional_fields");

        assert_eq!(columns.len(), AdditionalFields.as_index() + 1);
    }

    #[test]
    fn select_by_media_id_returns_none_when_empty() {
        let (conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        let result = repo
            .select_by_media_id(&conn, &site, MediaId(42))
            .expect("select returns ok");
        assert!(result.is_none(), "expected None on empty table");
    }

    #[test]
    fn upsert_then_select_by_media_id_round_trips_fields_without_additional_fields() {
        let (mut conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        let media = MediaBuilder::full()
            .with_id(42)
            .with_slug("media-42")
            .build();

        let entity_id = repo.upsert(&mut conn, &site, &media).expect("upsert");

        let by_media_id = repo
            .select_by_media_id(&conn, &site, MediaId(42))
            .expect("select")
            .expect("row should exist");
        assert_eq!(by_media_id.data.media, media);
        assert!(by_media_id.data.media.additional_fields.is_none());

        let by_entity_id = repo
            .select_by_entity_id(&conn, &entity_id)
            .expect("select by entity_id")
            .expect("row should exist");
        assert_eq!(by_entity_id.data.media, media);

        let all = repo.select_all(&conn, &site).expect("select_all");
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].data.media, media);
    }

    #[test]
    fn upsert_and_read_round_trips_additional_fields_with_jetpack_videopress() {
        let (mut conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        let additional = WpAdditionalFields::from_json_string(
            r#"{"jetpack_videopress":{"guid":"AbCd1234","needs_playback_token":true}}"#.to_string(),
        )
        .expect("valid json");
        let media = MediaBuilder::minimal()
            .with_id(77)
            .with_additional_fields(additional)
            .build();

        repo.upsert(&mut conn, &site, &media).expect("upsert");
        let retrieved = repo
            .select_by_media_id(&conn, &site, MediaId(77))
            .expect("select")
            .expect("row should exist");

        assert_eq!(retrieved.data.media, media);
        assert_eq!(
            retrieved
                .data
                .media
                .additional_fields
                .as_ref()
                .and_then(|f| f.parse_jetpack_videopress()),
            Some(JetpackVideoPress {
                guid: Some("AbCd1234".to_string()),
                needs_playback_token: true,
            })
        );
    }

    #[test]
    fn upsert_twice_with_same_id_updates_in_place_no_duplicate_rows() {
        let (mut conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();

        let first = MediaBuilder::minimal().with_id(7).build();
        repo.upsert(&mut conn, &site, &first).expect("first upsert");

        let mut second = MediaBuilder::minimal().with_id(7).build();
        second.title = PostTitleWithViewContext {
            rendered: "Updated rendered".into(),
        };
        repo.upsert(&mut conn, &site, &second)
            .expect("second upsert");

        assert_eq!(repo.count(&conn, &site).expect("count"), 1);
        let retrieved = repo
            .select_by_media_id(&conn, &site, MediaId(7))
            .expect("select")
            .expect("row should exist");
        assert_eq!(retrieved.data.media.title.rendered, "Updated rendered");
        assert_eq!(retrieved.data.media.status, MediaStatus::Inherit);
    }

    #[test]
    fn count_returns_number_of_rows_for_site() {
        let (mut conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        for id in 1..=3 {
            let media = MediaBuilder::minimal().with_id(id).build();
            repo.upsert(&mut conn, &site, &media).expect("upsert");
        }
        assert_eq!(repo.count(&conn, &site).expect("count"), 3);
    }

    #[test]
    fn delete_by_media_id_returns_one_and_removes_row() {
        let (mut conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        let media = MediaBuilder::minimal().with_id(1).build();
        repo.upsert(&mut conn, &site, &media).expect("upsert");

        let deleted = repo
            .delete_by_media_id(&conn, &site, MediaId(1))
            .expect("delete");
        assert_eq!(deleted, 1);
        assert!(
            repo.select_by_media_id(&conn, &site, MediaId(1))
                .expect("select")
                .is_none()
        );
    }

    #[test]
    fn delete_by_media_id_non_existent_returns_zero() {
        let (conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        let deleted = repo
            .delete_by_media_id(&conn, &site, MediaId(999))
            .expect("delete");
        assert_eq!(deleted, 0);
    }

    #[test]
    fn select_by_entity_id_rejects_wrong_table_name() {
        let (conn, site) = setup_db();
        let repo = MediaRepository::<ViewContext>::new();
        let bad_entity_id = EntityId::new(site, DbTable::PostsEditContext, RowId(1));
        let result = repo.select_by_entity_id(&conn, &bad_entity_id);
        match result {
            Err(SqliteDbError::TableNameMismatch { expected, actual }) => {
                assert_eq!(expected, DbTable::MediaViewContext);
                assert_eq!(actual, DbTable::PostsEditContext);
            }
            Err(other) => panic!("expected TableNameMismatch error, got error {:?}", other),
            Ok(_) => panic!("expected TableNameMismatch error, got Ok(_)"),
        }
    }
}
