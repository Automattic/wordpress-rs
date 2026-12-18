CREATE TABLE `terms_view_context` (
  -- Internal DB field (auto-incrementing)
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,

  `db_site_id` INTEGER NOT NULL REFERENCES db_sites(id) ON DELETE CASCADE,

  -- WordPress term ID
  `id` INTEGER NOT NULL,

  -- Taxonomy ('category', 'post_tag', or a custom taxonomy), spelled as in term_relationships
  `taxonomy` TEXT NOT NULL,

  -- HTML-encoded, exactly as the REST API returns it
  `name` TEXT NOT NULL,
  `slug` TEXT NOT NULL,

  -- Categories only
  `parent` INTEGER,

  `description` TEXT NOT NULL,
  `link` TEXT NOT NULL,

  -- No `count` column. It changes whenever any post gains or loses the term,
  -- and rewriting the row for that would wake every observer of this table.

  FOREIGN KEY (db_site_id) REFERENCES db_sites(id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX idx_terms_view_context_unique
  ON terms_view_context(db_site_id, taxonomy, id);
