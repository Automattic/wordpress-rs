CREATE TABLE `media_view_context` (
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,
  `db_site_id` INTEGER NOT NULL REFERENCES db_sites(id) ON DELETE CASCADE,

  -- Top-level fields (mirror MediaWithViewContext)
  `id` INTEGER NOT NULL,
  `date` TEXT NOT NULL,
  `date_gmt` TEXT NOT NULL,
  `link` TEXT NOT NULL,
  `modified` TEXT NOT NULL,
  `modified_gmt` TEXT NOT NULL,
  `slug` TEXT NOT NULL,
  `status` TEXT NOT NULL,
  `post_type` TEXT NOT NULL,
  `author` INTEGER NOT NULL,
  `comment_status` TEXT NOT NULL,
  `ping_status` TEXT NOT NULL,
  `template` TEXT NOT NULL,
  `alt_text` TEXT NOT NULL,
  `media_type` TEXT NOT NULL,
  `mime_type` TEXT NOT NULL,
  `source_url` TEXT NOT NULL,
  `post_id` INTEGER,

  -- Nested rendered fields (view context has no raw fields)
  `guid_rendered` TEXT NOT NULL,
  `title_rendered` TEXT NOT NULL,
  `caption_rendered` TEXT NOT NULL,
  `description_rendered` TEXT NOT NULL,

  -- Opaque media_details payload, stored as raw JSON, parsed lazily on read.
  `media_details` TEXT NOT NULL,

  -- Cache metadata
  `last_fetched_at` TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  `additional_fields` TEXT,

  FOREIGN KEY (db_site_id) REFERENCES db_sites(id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX idx_media_view_context_unique_db_site_id_and_id ON media_view_context(db_site_id, id);
CREATE INDEX idx_media_view_context_db_site_id ON media_view_context(db_site_id);

DROP TABLE `media_edit_context`;

-- EntityType::MediaEditContext had persisted value 1 (now retired).
DELETE FROM `entity_state` WHERE `entity_type` = 1;

-- Clear edit-context media list headers. Items and state rows cascade via foreign keys.
DELETE FROM `list_metadata` WHERE `key` GLOB 'site_RowId(' || `db_site_id` || '):edit:media:*';
