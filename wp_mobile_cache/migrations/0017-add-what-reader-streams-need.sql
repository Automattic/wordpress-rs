-- A post a Reader stream's page had that couldn't be read, such as one whose date has an impossible
-- UTC offset. The page keeps its other posts, and this row is what's known of the one it couldn't:
-- enough to ask for the post on its own later, once the server sends it in a form that reads.
CREATE TABLE `reader_unreadable_posts` (
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,
  `stream_id` INTEGER NOT NULL,       -- the stream whose page had it
  `identity_key` TEXT NOT NULL,       -- as reader_posts.identity_key
  `post_id` INTEGER NOT NULL,
  `site_id` INTEGER,
  `feed_id` INTEGER,
  `feed_item_id` INTEGER,
  `is_external` INTEGER NOT NULL DEFAULT 0,
  `url` TEXT,
  `sort_key` TEXT,                    -- where it goes in a stream ordered by date: the sort_key of the post above it on the page
  `error` TEXT NOT NULL,              -- why it couldn't be read, the last time a page had it or it was asked for on its own
  `attempts` INTEGER NOT NULL DEFAULT 0, -- how many times it's been asked for on its own since
  `first_seen_at` TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  `last_attempt_at` TEXT,

  FOREIGN KEY (stream_id) REFERENCES reader_streams(rowid) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX idx_reader_unreadable_posts_key ON reader_unreadable_posts(stream_id, identity_key);

-- A card in a Reader stream that isn't a post, such as Discover's recommended sites. It has a place
-- among the stream's posts, in the same order they're kept in.
CREATE TABLE `reader_stream_cards` (
  `rowid` INTEGER PRIMARY KEY AUTOINCREMENT,
  `stream_id` INTEGER NOT NULL,
  `sort_key` TEXT NOT NULL,           -- as reader_stream_items.sort_key, which places it among the stream's posts
  `card` TEXT NOT NULL,               -- the card, as JSON

  FOREIGN KEY (stream_id) REFERENCES reader_streams(rowid) ON DELETE CASCADE
) STRICT;

CREATE INDEX idx_reader_stream_cards_order ON reader_stream_cards(stream_id, sort_key);

-- What's worked out about a post when it's stored, so both apps show the same: the summary on its
-- card, how long it takes to read, and which layout it gets in a stream. NULL for a post stored
-- before these were added, or from a source that sent too little of it to tell. The summary and
-- reading time are also NULL for a post with no text.
ALTER TABLE `reader_posts` ADD COLUMN `summary` TEXT;
ALTER TABLE `reader_posts` ADD COLUMN `reading_time_minutes` INTEGER;
ALTER TABLE `reader_posts` ADD COLUMN `card_type` INTEGER;

-- For deleting posts: each deleted post is looked for among the saved posts.
CREATE INDEX idx_reader_saved_posts_post ON reader_saved_posts(post_id);
