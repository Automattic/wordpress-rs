-- One row per WordPress.com notification (a note) per account, stored as the JSON the API sent. The
-- note is read back from `json`, so a later version of the library can read fields from it that this
-- one doesn't have. The other columns are copies of what a list sorts, filters and compares by.
CREATE TABLE `notifications` (
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,
  `account_id` INTEGER NOT NULL,
  `note_id` INTEGER NOT NULL,
  `note_type` TEXT NOT NULL,          -- as the API sent it, e.g. comment
  `is_read` INTEGER NOT NULL,         -- 1 read, 0 unread
  `timestamp` INTEGER NOT NULL,       -- seconds since 1970. 0 for a note with no date
  `note_hash` INTEGER NOT NULL,       -- the hash the note came with. It depends on how the note was requested, so compare it only with hashes requested the same way
  `language` TEXT NOT NULL,           -- the language the note was requested in, as the slug the request sent, e.g. pt-br
  `json` TEXT NOT NULL,               -- the note's JSON object, as the API sent it
  `missing_since` INTEGER,            -- the first time that asking for the note again didn't bring it, or it couldn't be parsed, in seconds since 1970. NULL when it came the last time

  FOREIGN KEY (account_id) REFERENCES wordpress_com_accounts(rowid) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX idx_notifications_note ON notifications(account_id, note_id);
CREATE INDEX idx_notifications_timestamp ON notifications(account_id, timestamp);

-- A note the server lists by ID that can't be stored: it didn't come when it was asked for, or it
-- came and couldn't be parsed. `note_hash` and `asked_at` say when to ask for it again. The hash isn't
-- enough: a note the server has no hash for gets a new one in every list.
-- A note is in this table or in `notifications`, never in both.
CREATE TABLE `notification_listed_only` (
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,
  `account_id` INTEGER NOT NULL,
  `note_id` INTEGER NOT NULL,
  `note_hash` INTEGER,                -- the hash the server listed it with. NULL when it was asked for without listing it first
  `parse_error` TEXT,                 -- why it couldn't be parsed. NULL when it didn't come
  `asked_at` INTEGER NOT NULL,        -- when it was last asked for, in seconds since 1970

  FOREIGN KEY (account_id) REFERENCES wordpress_com_accounts(rowid) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX idx_notification_listed_only_note ON notification_listed_only(account_id, note_id);

-- When an account's notifications were last synced, and its seen time.
CREATE TABLE `notification_sync_state` (
  `account_id` INTEGER PRIMARY KEY,
  `last_synced_at` INTEGER,           -- when the newest notes of the All tab were last synced, in seconds since 1970
  `last_seen_time` INTEGER,           -- the seen time, as the server last sent it, in seconds since 1970. Apps set it to the time of the newest note the user has seen

  FOREIGN KEY (account_id) REFERENCES wordpress_com_accounts(rowid) ON DELETE CASCADE
) STRICT;

-- Where each tab of an account's notifications is up to in loading older notes. The notes themselves
-- are in `notifications`, once each, however many tabs show them.
CREATE TABLE `notification_tab_state` (
  `account_id` INTEGER NOT NULL,
  `tab` TEXT NOT NULL,                -- all, unread, comments, subscribers or likes
  `older_before` INTEGER,             -- the `before` of the tab's next older page, in seconds since 1970. NULL to start from the newest notes
  `older_number` INTEGER,             -- the `number` of the tab's next older page, which grows when more notes share one second than fit on a page. NULL when the tab has no place yet
  `reached_end` INTEGER NOT NULL DEFAULT 0, -- 1 once the tab's oldest note has been reached
  `newest_time` INTEGER,              -- the time of the newest note the tab's last sync listed, in seconds since 1970. If the next sync's list doesn't reach back to it, there may be notes in between that neither had

  PRIMARY KEY (account_id, tab),
  FOREIGN KEY (account_id) REFERENCES wordpress_com_accounts(rowid) ON DELETE CASCADE
) STRICT;
