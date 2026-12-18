CREATE TABLE `term_refreshes` (
  -- Internal DB field (auto-incrementing)
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,

  -- Site identifier (foreign key to db_sites table), one row per site
  `db_site_id` INTEGER NOT NULL UNIQUE REFERENCES db_sites(id) ON DELETE CASCADE,

  -- When the last refresh of every stored term succeeded, in Unix seconds
  `last_full_refresh_at` INTEGER NOT NULL,

  FOREIGN KEY (db_site_id) REFERENCES db_sites(id) ON DELETE CASCADE
) STRICT;
