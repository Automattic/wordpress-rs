//! An account's WordPress.com notifications (notes), stored as the API sent them, and how far their
//! sync has got.
//!
//! The server keeps a hash for each note. A sync lists the notes' IDs and hashes, then downloads the
//! notes whose hash isn't the stored one. Two things about hashes matter to a sync:
//!
//! - A different hash doesn't have to mean that the note changed. Building a note again can give it a
//!   new hash when nothing the user sees changed. Asking for notes in a different language from the
//!   account's previous request, from any client, gives them new hashes too.
//! - The same hash doesn't mean that nothing changed. A new event, such as another like, and marking
//!   a note read leave the hash as it was until the server builds the note again. Until then, the
//!   stored note is out of date. Two signs of it are a stored time that doesn't fit where the note is
//!   in a list, which is newest first, and a note stored as read in a list of unread notes.
//!
//! A note's text is in the language it was requested in, which the cache keeps with it. After a change
//! of language, the server gives new hashes to 200 notes at most, so the stored language is what shows
//! that a note is still in the old one.
//!
//! A stored note can stop coming when it's asked for: the server failed to build it this time, the user
//! lost access to its site, or they turned its type off. The API's answer is the same for all three. So
//! the cache can keep the note and since when it's been missing ([`NotificationRepository::mark_missing`]),
//! and a sync decides how long to keep it.
//!
//! Some listed notes can't be stored: the API doesn't send them when asked, or they can't be parsed.
//! These are the listed-only notes. The cache keeps two things for each, so that a sync doesn't ask
//! for it every time:
//!
//! - The hash it was listed with. A different hash can mean that the note changed. But a note the
//!   server has no hash for gets a new one in every list.
//! - The time it was last asked for. When the hash is always new, it says whether enough time has
//!   passed to ask again. When the hash stays the same, it says when to ask anyway: the server leaves
//!   out a note it fails to build, and can keep listing it with the same hash. If the time
//!   is after now, the device's clock was changed, so ask again.
//!
//! Times are in seconds since 1970. A note with no date has the time 0, so it sorts last.

use crate::{
    RowId, SqliteDbError,
    repository::{InTransaction, QueryExecutor},
};
use rusqlite::{OptionalExtension, Row, params, params_from_iter, types::Value};
use std::collections::{HashMap, HashSet};
use wp_api::wp_com::{
    language::WPComLanguage,
    notifications::{NotificationId, NotificationTab, NotificationType, NotificationWithJson},
};

/// How many IDs one statement looks up. SQLite limits how many values a statement takes.
const IDS_PER_STATEMENT: usize = 500;

/// A stored note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbNotification {
    pub note_id: NotificationId,
    /// The note's JSON object, as the API sent it.
    pub json: String,
}

/// What the cache has of a note, to tell whether to download it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbKnownNote {
    /// The note is stored.
    Stored {
        /// The hash it came with.
        hash: u64,
        /// The language it was requested in. `None` when this version of the library doesn't have
        /// that language, so it isn't the one the app uses now.
        language: Option<WPComLanguage>,
        /// The first time that asking for it again didn't bring it, or it couldn't be parsed. `None`
        /// when it came the last time.
        missing_since: Option<i64>,
    },
    /// The note is listed-only.
    ListedOnly {
        /// The hash it was listed with. `None` when it was asked for without listing it first.
        hash: Option<u64>,
        /// When it was last asked for.
        asked_at: i64,
    },
}

/// Which stored notes to pick. The default picks every note.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DbNotificationFilter {
    /// Only notes the user hasn't read.
    pub unread_only: bool,
    /// Only notes of these types. Empty for every type.
    pub types: Vec<NotificationType>,
}

impl DbNotificationFilter {
    /// The filter as SQL conditions, each starting with ` AND`, and the values they take.
    fn conditions(&self) -> (String, Vec<Value>) {
        let unread = if self.unread_only {
            " AND is_read = 0"
        } else {
            ""
        };
        let types = if self.types.is_empty() {
            String::new()
        } else {
            format!(" AND note_type IN ({})", placeholders(self.types.len()))
        };
        let values = self
            .types
            .iter()
            .map(|note_type| Value::Text(note_type.as_str().to_string()))
            .collect();
        (format!("{unread}{types}"), values)
    }
}

impl From<NotificationTab> for DbNotificationFilter {
    /// The notes the tab shows.
    fn from(tab: NotificationTab) -> Self {
        Self {
            unread_only: tab.unread_only(),
            types: tab.types(),
        }
    }
}

/// The span of time in which a list from the server had every note. The default is all of time.
///
/// The list has to come from `list_hashes` or `list_ids`, with a `number` of 200 at most. The methods
/// that return whole notes leave out the ones the server can't show.
///
/// - A list shorter than asked for had every note from its start back, so it has no `after`.
/// - A full list may have left out notes that share its oldest note's second, so `after` is that
///   second. The list has no times, and a stored one can be out of date: see
///   [`NotificationRepository::times`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DbNotificationWindow {
    /// Only notes after this second.
    pub after: Option<i64>,
    /// Only notes at or before this second: the `before` the list was asked for with.
    pub before: Option<i64>,
}

impl DbNotificationWindow {
    /// The window as SQL conditions, each starting with ` AND`, and the values they take.
    fn conditions(&self) -> (String, Vec<Value>) {
        let bounds = [
            (" AND timestamp > ?", self.after),
            (" AND timestamp <= ?", self.before),
        ];
        bounds
            .into_iter()
            .filter_map(|(condition, bound)| bound.map(|bound| (condition, Value::Integer(bound))))
            .unzip()
    }
}

/// When an account's notifications were last synced, and its seen time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DbNotificationSyncState {
    /// When the newest notes of [`NotificationTab::All`] were last synced.
    pub last_synced_at: Option<i64>,
    /// The account's seen time, as the server last sent it. Apps set it to the time of the newest
    /// note the user has seen.
    pub last_seen_time: Option<i64>,
}

/// Where one tab of an account's notifications is up to in loading older notes. `before` and `number`
/// are the parameters of [`NotificationsQuery`](wp_api::wp_com::notifications::NotificationsQuery).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DbNotificationTabState {
    /// The `before` of the next older page. `None` to start from the newest notes. A time taken from
    /// a stored note can be out of date, and one that's too old skips the notes in between: see
    /// [`NotificationRepository::times`].
    pub older_before: Option<i64>,
    /// The `number` of the next older page. It has to grow when more notes share one second than fit
    /// on a page. `None` when the tab has no place yet.
    pub older_number: Option<u32>,
    /// Whether the tab's oldest note has been reached.
    pub reached_end: bool,
    /// The time of the newest note the tab's last sync listed. If the next sync's list doesn't reach
    /// back to it, there may be notes in between that neither list had.
    pub newest_time: Option<i64>,
}

/// The notifications of WordPress.com accounts. Each row belongs to an account's row in
/// `wordpress_com_accounts` and is deleted with it.
pub struct NotificationRepository;

impl NotificationRepository {
    /// Stores a note, replacing what the cache has of it. `language` is the language the request asked
    /// for. When the note is already stored exactly like this, it writes nothing, so observers of the
    /// table don't hear of a change.
    pub fn upsert(
        transaction: &impl InTransaction,
        account: RowId,
        note: &NotificationWithJson,
        language: WPComLanguage,
    ) -> Result<(), SqliteDbError> {
        let NotificationWithJson { note, json } = note;
        transaction.execute(
            "INSERT INTO notifications (account_id, note_id, note_type, is_read, timestamp, note_hash, language, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(account_id, note_id) DO UPDATE SET
               note_type = excluded.note_type,
               is_read = excluded.is_read,
               timestamp = excluded.timestamp,
               note_hash = excluded.note_hash,
               language = excluded.language,
               json = excluded.json,
               missing_since = NULL
             WHERE missing_since IS NOT NULL
               OR (note_type, is_read, timestamp, note_hash, language, json)
                 IS NOT (excluded.note_type, excluded.is_read, excluded.timestamp,
                   excluded.note_hash, excluded.language, excluded.json)",
            params![
                account,
                note.id.0,
                note.note_type.as_str(),
                note.read,
                note.timestamp.0.timestamp(),
                hash_to_db(note.note_hash),
                language.slug_str(),
                json,
            ],
        )?;
        Self::delete_from(transaction, "notification_listed_only", account, note.id)?;
        Ok(())
    }

    /// Keeps a stored note that was asked for at `asked_at` and didn't come, or couldn't be parsed.
    /// Returns since when it's been missing, or `None` when the note isn't stored.
    ///
    /// [`Self::upsert`] ends it when the note comes again. To stop keeping the note, call
    /// [`Self::record_listed_only`]. A time after `asked_at` means the device's clock was changed, and
    /// becomes `asked_at`.
    pub fn mark_missing(
        transaction: &impl InTransaction,
        account: RowId,
        note_id: NotificationId,
        asked_at: i64,
    ) -> Result<Option<i64>, SqliteDbError> {
        transaction.execute(
            "UPDATE notifications SET missing_since = ?3
             WHERE account_id = ?1 AND note_id = ?2 AND IFNULL(missing_since > ?3, 1)",
            params![account, note_id.0, asked_at],
        )?;
        let mut statement = transaction.prepare(
            "SELECT missing_since FROM notifications WHERE account_id = ?1 AND note_id = ?2",
        )?;
        Ok(statement
            .query_row(params![account, note_id.0], |row| row.get(0))
            .optional()?)
    }

    /// Records a note as listed-only: it was asked for at `asked_at`, and it didn't come or couldn't be
    /// parsed.
    ///
    /// `hash` is the one the server listed it with, or `None` when it was asked for without listing it
    /// first. `parse_error` is why it couldn't be parsed, or `None` when it didn't come.
    ///
    /// Deletes the stored note, if there is one. To keep it for a while, call [`Self::mark_missing`]
    /// instead. Don't call it for a note missing from a page whose `incomplete` is `true`: the server
    /// may not have got to that note.
    pub fn record_listed_only(
        transaction: &impl InTransaction,
        account: RowId,
        note_id: NotificationId,
        hash: Option<u64>,
        parse_error: Option<&str>,
        asked_at: i64,
    ) -> Result<(), SqliteDbError> {
        transaction.execute(
            "INSERT INTO notification_listed_only (account_id, note_id, note_hash, parse_error, asked_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(account_id, note_id) DO UPDATE SET
               note_hash = excluded.note_hash,
               parse_error = excluded.parse_error,
               asked_at = excluded.asked_at",
            params![
                account,
                note_id.0,
                hash.map(hash_to_db),
                parse_error,
                asked_at
            ],
        )?;
        Self::delete_from(transaction, "notifications", account, note_id)?;
        Ok(())
    }

    /// What the cache has of each of `ids`, to compare with what the server lists. An ID the cache has
    /// nothing of is left out.
    pub fn known_notes(
        executor: &impl QueryExecutor,
        account: RowId,
        ids: &[NotificationId],
    ) -> Result<HashMap<NotificationId, DbKnownNote>, SqliteDbError> {
        let stored = Self::select_by_ids(
            executor,
            account,
            ids,
            "SELECT note_id, note_hash, language, missing_since FROM notifications",
            |row| {
                Ok(DbKnownNote::Stored {
                    hash: hash_from_db(row.get(1)?),
                    language: WPComLanguage::from_slug(&row.get::<_, String>(2)?),
                    missing_since: row.get(3)?,
                })
            },
        )?;
        let listed_only = Self::select_by_ids(
            executor,
            account,
            ids,
            "SELECT note_id, note_hash, asked_at FROM notification_listed_only",
            |row| {
                Ok(DbKnownNote::ListedOnly {
                    hash: row.get::<_, Option<i64>>(1)?.map(hash_from_db),
                    asked_at: row.get(2)?,
                })
            },
        )?;
        Ok(stored.into_iter().chain(listed_only).collect())
    }

    /// The time of each of `ids` that's stored. The server's time for a note can be different even when
    /// its hash is the same: a new event changes the time at once, and leaves the hash as it was until
    /// the server builds the note again. Download a note again to be sure of its time.
    pub fn times(
        executor: &impl QueryExecutor,
        account: RowId,
        ids: &[NotificationId],
    ) -> Result<HashMap<NotificationId, i64>, SqliteDbError> {
        let select = "SELECT note_id, timestamp FROM notifications";
        Self::select_by_ids(executor, account, ids, select, |row| row.get(1))
    }

    /// Whether the user has read each of `ids` that's stored. As with [`Self::times`], this can be
    /// different on the server even when the note's hash is the same.
    pub fn read_states(
        executor: &impl QueryExecutor,
        account: RowId,
        ids: &[NotificationId],
    ) -> Result<HashMap<NotificationId, bool>, SqliteDbError> {
        let select = "SELECT note_id, is_read FROM notifications";
        Self::select_by_ids(executor, account, ids, select, |row| row.get(1))
    }

    /// Runs `select`, whose first column is the note's ID, for the account's rows of `ids`. `read`
    /// reads what's wanted from each row.
    fn select_by_ids<T>(
        executor: &impl QueryExecutor,
        account: RowId,
        ids: &[NotificationId],
        select: &str,
        read: impl Fn(&Row) -> rusqlite::Result<T>,
    ) -> Result<HashMap<NotificationId, T>, SqliteDbError> {
        let mut found = HashMap::new();
        for chunk in ids.chunks(IDS_PER_STATEMENT) {
            let mut statement = executor.prepare(&format!(
                "{select} WHERE account_id = ? AND note_id IN ({})",
                placeholders(chunk.len())
            ))?;
            let values = std::iter::once(account.0 as u64).chain(chunk.iter().map(|id| id.0));
            let rows = statement.query_map(params_from_iter(values), |row| {
                Ok((NotificationId(row.get(0)?), read(row)?))
            })?;
            for row in rows {
                let (id, value) = row?;
                found.insert(id, value);
            }
        }
        Ok(found)
    }

    /// The account's stored notes that pass `filter`, newest first.
    pub fn select(
        executor: &impl QueryExecutor,
        account: RowId,
        filter: &DbNotificationFilter,
    ) -> Result<Vec<DbNotification>, SqliteDbError> {
        let (conditions, filter_values) = filter.conditions();
        let mut statement = executor.prepare(&format!(
            "SELECT note_id, json FROM notifications WHERE account_id = ?{conditions} \
             ORDER BY timestamp DESC, note_id DESC"
        ))?;
        let values = std::iter::once(Value::Integer(account.0)).chain(filter_values);
        let rows = statement.query_map(params_from_iter(values), |row| {
            Ok(DbNotification {
                note_id: NotificationId(row.get(0)?),
                json: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// How many notes the account has stored.
    pub fn count(executor: &impl QueryExecutor, account: RowId) -> Result<u64, SqliteDbError> {
        Self::count_rows(
            executor,
            account,
            "SELECT COUNT(*) FROM notifications WHERE account_id = ?1",
        )
    }

    /// How many of the account's notes are listed-only, for either reason.
    pub fn count_listed_only(
        executor: &impl QueryExecutor,
        account: RowId,
    ) -> Result<u64, SqliteDbError> {
        Self::count_rows(
            executor,
            account,
            "SELECT COUNT(*) FROM notification_listed_only WHERE account_id = ?1",
        )
    }

    /// How many of the account's notes are listed-only because they couldn't be parsed.
    pub fn count_unparsable(
        executor: &impl QueryExecutor,
        account: RowId,
    ) -> Result<u64, SqliteDbError> {
        Self::count_rows(
            executor,
            account,
            "SELECT COUNT(*) FROM notification_listed_only
             WHERE account_id = ?1 AND parse_error IS NOT NULL",
        )
    }

    fn count_rows(
        executor: &impl QueryExecutor,
        account: RowId,
        sql: &str,
    ) -> Result<u64, SqliteDbError> {
        Ok(executor
            .prepare(sql)?
            .query_row([account], |row| row.get(0))?)
    }

    /// The stored notes the server's list should have had and didn't, newest first: the ones in
    /// `window` that pass `filter` and aren't in `listed`. For a list that was itself filtered, such
    /// as one of unread notes, pass the same filter.
    ///
    /// The server may still have these notes, so ask it before deleting them. `list_hashes` with their
    /// IDs, and a `number` as large as their count, lists the ones it still has: 200 at most in one
    /// request. Download those again even when their hash is the stored one, because their stored time
    /// or read state is out of date. A note can be missing from the list and still exist when:
    ///
    /// - Its time moved out of the window. A new event, such as another like, moves a note's time
    ///   forward, and a withdrawn like can move it back.
    /// - The list was filtered, and the note no longer passes the filter.
    pub fn unlisted(
        executor: &impl QueryExecutor,
        account: RowId,
        window: DbNotificationWindow,
        filter: &DbNotificationFilter,
        listed: &HashSet<NotificationId>,
    ) -> Result<Vec<NotificationId>, SqliteDbError> {
        let (window_conditions, window_values) = window.conditions();
        let (filter_conditions, filter_values) = filter.conditions();
        let mut statement = executor.prepare(&format!(
            "SELECT note_id FROM notifications \
             WHERE account_id = ?{window_conditions}{filter_conditions} \
             ORDER BY timestamp DESC, note_id DESC"
        ))?;
        let values = std::iter::once(Value::Integer(account.0))
            .chain(window_values)
            .chain(filter_values);
        let ids = statement
            .query_map(params_from_iter(values), |row| {
                Ok(NotificationId(row.get(0)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids.into_iter().filter(|id| !listed.contains(id)).collect())
    }

    /// The account's listed-only notes. A note deleted on the server stays among them until
    /// [`Self::delete`], so ask the server which ones it still has, as for [`Self::unlisted`].
    pub fn listed_only_ids(
        executor: &impl QueryExecutor,
        account: RowId,
    ) -> Result<HashSet<NotificationId>, SqliteDbError> {
        Ok(executor
            .prepare("SELECT note_id FROM notification_listed_only WHERE account_id = ?1")?
            .query_map([account], |row| Ok(NotificationId(row.get(0)?)))?
            .collect::<Result<_, _>>()?)
    }

    /// Deletes what the cache has of a note, stored or listed-only. Returns whether it had any.
    pub fn delete(
        transaction: &impl InTransaction,
        account: RowId,
        note_id: NotificationId,
    ) -> Result<bool, SqliteDbError> {
        let stored = Self::delete_from(transaction, "notifications", account, note_id)?;
        let listed_only =
            Self::delete_from(transaction, "notification_listed_only", account, note_id)?;
        Ok(stored || listed_only)
    }

    fn delete_from(
        executor: &impl QueryExecutor,
        table: &str,
        account: RowId,
        note_id: NotificationId,
    ) -> Result<bool, SqliteDbError> {
        let deleted = executor.execute(
            &format!("DELETE FROM {table} WHERE account_id = ?1 AND note_id = ?2"),
            params![account, note_id.0],
        )?;
        Ok(deleted > 0)
    }

    /// The account's sync state. The default before its first sync.
    pub fn sync_state(
        executor: &impl QueryExecutor,
        account: RowId,
    ) -> Result<DbNotificationSyncState, SqliteDbError> {
        let mut statement = executor.prepare(
            "SELECT last_synced_at, last_seen_time FROM notification_sync_state WHERE account_id = ?1",
        )?;
        Ok(statement
            .query_row([account], |row| {
                Ok(DbNotificationSyncState {
                    last_synced_at: row.get(0)?,
                    last_seen_time: row.get(1)?,
                })
            })
            .optional()?
            .unwrap_or_default())
    }

    /// Replaces the account's sync state. Read the state in the same transaction, not before a
    /// request: another sync can change it in the meantime.
    pub fn set_sync_state(
        transaction: &impl InTransaction,
        account: RowId,
        state: &DbNotificationSyncState,
    ) -> Result<(), SqliteDbError> {
        transaction.execute(
            "INSERT INTO notification_sync_state (account_id, last_synced_at, last_seen_time)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET
               last_synced_at = excluded.last_synced_at,
               last_seen_time = excluded.last_seen_time",
            params![account, state.last_synced_at, state.last_seen_time],
        )?;
        Ok(())
    }

    /// Where `tab` is up to. The default when it has no place yet.
    pub fn tab_state(
        executor: &impl QueryExecutor,
        account: RowId,
        tab: NotificationTab,
    ) -> Result<DbNotificationTabState, SqliteDbError> {
        let mut statement = executor.prepare(
            "SELECT older_before, older_number, reached_end, newest_time
             FROM notification_tab_state WHERE account_id = ?1 AND tab = ?2",
        )?;
        Ok(statement
            .query_row(params![account, tab.key()], |row| {
                Ok(DbNotificationTabState {
                    older_before: row.get(0)?,
                    older_number: row.get(1)?,
                    reached_end: row.get(2)?,
                    newest_time: row.get(3)?,
                })
            })
            .optional()?
            .unwrap_or_default())
    }

    /// Replaces where `tab` is up to. Read the state in the same transaction, not before a request:
    /// another sync can change it in the meantime, and a place worked out from the old one can then
    /// skip notes.
    pub fn set_tab_state(
        transaction: &impl InTransaction,
        account: RowId,
        tab: NotificationTab,
        state: &DbNotificationTabState,
    ) -> Result<(), SqliteDbError> {
        transaction.execute(
            "INSERT INTO notification_tab_state
               (account_id, tab, older_before, older_number, reached_end, newest_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(account_id, tab) DO UPDATE SET
               older_before = excluded.older_before,
               older_number = excluded.older_number,
               reached_end = excluded.reached_end,
               newest_time = excluded.newest_time",
            params![
                account,
                tab.key(),
                state.older_before,
                state.older_number,
                state.reached_end,
                state.newest_time,
            ],
        )?;
        Ok(())
    }
}

/// A hash as SQLite stores it. SQLite's integers are signed, so a hash past their range becomes
/// negative, and [`hash_from_db`] turns it back into the same hash.
fn hash_to_db(hash: u64) -> i64 {
    hash as i64
}

fn hash_from_db(hash: i64) -> u64 {
    hash as u64
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MigrationManager;
    use crate::repository::wordpress_com_accounts::WordPressComAccountRepository;
    use chrono::DateTime;
    use rstest::rstest;
    use rusqlite::{Connection, Transaction};
    use wp_api::wp_com::me::WpComUserId;

    /// When [`store_listed_only`] says a note was asked for.
    const ASKED_AT: i64 = 1_700_000_000;

    fn conn() -> Connection {
        let conn = Connection::open_in_memory().expect("an in-memory database opens");
        MigrationManager::new(&conn)
            .expect("the migrations are set up")
            .perform_migrations()
            .expect("the migrations run");
        conn
    }

    fn account(conn: &Connection, user: u64) -> RowId {
        WordPressComAccountRepository::get_or_create(conn, WpComUserId(user))
            .expect("the account is stored")
    }

    /// Runs `change` in a transaction and commits it.
    fn commit<T>(
        conn: &Connection,
        change: impl FnOnce(&Transaction) -> Result<T, SqliteDbError>,
    ) -> T {
        let transaction = conn.unchecked_transaction().expect("a transaction starts");
        let result = change(&transaction).expect("the change succeeds");
        transaction.commit().expect("the transaction commits");
        result
    }

    fn id(n: u64) -> NotificationId {
        NotificationId(10_000_000_000 + n)
    }

    fn ids(ns: &[u64]) -> HashSet<NotificationId> {
        ns.iter().map(|n| id(*n)).collect()
    }

    /// A note to store. [`Self::new`] makes a like that the user has read, in English, with the hash
    /// `n`. Tests override the fields they're about.
    struct Note {
        n: u64,
        time: i64,
        hash: u64,
        read: bool,
        note_type: &'static str,
        language: WPComLanguage,
    }

    impl Note {
        fn new(n: u64, time: i64) -> Self {
            Self {
                n,
                time,
                hash: n,
                read: true,
                note_type: "like",
                language: WPComLanguage::English,
            }
        }

        fn store(self, conn: &Connection, account: RowId) {
            let json = format!(
                r#"{{"id":{},"type":"{}","read":{},"timestamp":"{}","note_hash":{},"icon":"","noticon":"","url":"","subject":[],"a_later_field":"kept"}}"#,
                id(self.n).0,
                self.note_type,
                u8::from(self.read),
                DateTime::from_timestamp(self.time, 0)
                    .expect("a valid time")
                    .to_rfc3339(),
                self.hash,
            );
            let note = serde_json::from_str(&json).expect("the note parses");
            commit(conn, |transaction| {
                NotificationRepository::upsert(transaction, account, &note, self.language)
            });
        }
    }

    fn store_listed_only(
        conn: &Connection,
        account: RowId,
        n: u64,
        hash: Option<u64>,
        error: Option<&str>,
    ) {
        commit(conn, |transaction| {
            NotificationRepository::record_listed_only(
                transaction,
                account,
                id(n),
                hash,
                error,
                ASKED_AT,
            )
        });
    }

    fn known_stored(hash: u64, language: WPComLanguage) -> Option<DbKnownNote> {
        Some(DbKnownNote::Stored {
            hash,
            language: Some(language),
            missing_since: None,
        })
    }

    fn known_listed_only(hash: Option<u64>) -> Option<DbKnownNote> {
        Some(DbKnownNote::ListedOnly {
            hash,
            asked_at: ASKED_AT,
        })
    }

    fn unread() -> DbNotificationFilter {
        NotificationTab::Unread.into()
    }

    /// The stored notes that pass `filter`, in order, by their `n`.
    fn stored(conn: &Connection, account: RowId, filter: &DbNotificationFilter) -> Vec<u64> {
        NotificationRepository::select(conn, account, filter)
            .expect("the notes are read")
            .iter()
            .map(|note| note.note_id.0 - id(0).0)
            .collect()
    }

    fn everything(conn: &Connection, account: RowId) -> Vec<u64> {
        stored(conn, account, &DbNotificationFilter::default())
    }

    fn known_note(conn: &Connection, account: RowId, n: u64) -> Option<DbKnownNote> {
        NotificationRepository::known_notes(conn, account, &[id(n)])
            .expect("the notes are read")
            .remove(&id(n))
    }

    /// How many notes are listed-only, and how many of them couldn't be parsed.
    fn listed_only_counts(conn: &Connection, account: RowId) -> (u64, u64) {
        (
            NotificationRepository::count_listed_only(conn, account)
                .expect("the notes are counted"),
            NotificationRepository::count_unparsable(conn, account).expect("the notes are counted"),
        )
    }

    #[test]
    fn test_notes_are_listed_newest_first_and_undated_last() {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 200_000).store(&conn, account);
        Note::new(2, 0).store(&conn, account);
        Note::new(3, 300_000).store(&conn, account);
        Note::new(4, 200_000).store(&conn, account);
        assert_eq!(everything(&conn, account), [3, 4, 1, 2]);
        assert_eq!(
            NotificationRepository::count(&conn, account).expect("the notes are counted"),
            4
        );
    }

    #[test]
    fn test_a_note_keeps_json_fields_the_model_does_not_have() {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 200_000).store(&conn, account);
        let notes = NotificationRepository::select(&conn, account, &Default::default())
            .expect("the notes are read");
        assert!(notes[0].json.contains(r#""a_later_field":"kept""#));
    }

    #[test]
    fn test_storing_a_note_again_replaces_it() {
        let conn = conn();
        let account = account(&conn, 1);
        Note {
            read: false,
            ..Note::new(1, 200_000)
        }
        .store(&conn, account);
        Note {
            hash: 12,
            note_type: "comment",
            language: WPComLanguage::PortugueseBrazil,
            ..Note::new(1, 300_000)
        }
        .store(&conn, account);
        let comments = NotificationTab::Comments.into();
        let notes =
            NotificationRepository::select(&conn, account, &comments).expect("the notes are read");
        let [note] = &notes[..] else {
            panic!("Expected one comment, got {notes:?}");
        };
        assert!(note.json.contains(r#""note_hash":12"#), "{}", note.json);
        assert_eq!(everything(&conn, account), [1]);
        assert!(stored(&conn, account, &unread()).is_empty());
        assert_eq!(
            known_note(&conn, account, 1),
            known_stored(12, WPComLanguage::PortugueseBrazil)
        );
        assert_eq!(
            NotificationRepository::times(&conn, account, &[id(1), id(2)])
                .expect("the times are read"),
            HashMap::from([(id(1), 300_000)])
        );
    }

    #[rstest]
    #[case::all(NotificationTab::All, &[5, 4, 3, 2, 1])]
    #[case::unread(NotificationTab::Unread, &[5, 2])]
    #[case::comments(NotificationTab::Comments, &[3])]
    #[case::subscribers(NotificationTab::Subscribers, &[4])]
    #[case::likes(NotificationTab::Likes, &[2, 1])]
    fn test_a_tab_shows_its_notes(#[case] tab: NotificationTab, #[case] expected: &[u64]) {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 100_000).store(&conn, account);
        Note {
            note_type: "comment_like",
            read: false,
            ..Note::new(2, 200_000)
        }
        .store(&conn, account);
        Note {
            note_type: "comment",
            ..Note::new(3, 300_000)
        }
        .store(&conn, account);
        Note {
            note_type: "follow",
            ..Note::new(4, 400_000)
        }
        .store(&conn, account);
        Note {
            note_type: "a_later_type",
            read: false,
            ..Note::new(5, 500_000)
        }
        .store(&conn, account);
        assert_eq!(stored(&conn, account, &tab.into()), expected);
    }

    #[test]
    fn test_read_states() {
        let conn = conn();
        let account = account(&conn, 1);
        Note {
            read: false,
            ..Note::new(1, 200_000)
        }
        .store(&conn, account);
        Note::new(2, 200_000).store(&conn, account);
        assert_eq!(
            NotificationRepository::read_states(&conn, account, &[id(1), id(2), id(3)])
                .expect("the read states are read"),
            HashMap::from([(id(1), false), (id(2), true)])
        );
    }

    #[test]
    fn test_a_note_is_either_stored_or_listed_only() {
        let conn = conn();
        let account = account(&conn, 1);
        assert_eq!(known_note(&conn, account, 1), None);

        store_listed_only(&conn, account, 1, Some(5), None);
        assert_eq!(known_note(&conn, account, 1), known_listed_only(Some(5)));
        assert_eq!(listed_only_counts(&conn, account), (1, 0));

        Note::new(1, 200_000).store(&conn, account);
        assert_eq!(
            known_note(&conn, account, 1),
            known_stored(1, WPComLanguage::English)
        );
        assert_eq!(listed_only_counts(&conn, account), (0, 0));

        store_listed_only(&conn, account, 1, None, Some("missing field `read`"));
        assert!(everything(&conn, account).is_empty());
        assert_eq!(known_note(&conn, account, 1), known_listed_only(None));
        assert_eq!(listed_only_counts(&conn, account), (1, 1));
    }

    #[test]
    fn test_a_missing_note_is_kept_until_it_comes_or_is_listed_only() {
        let conn = conn();
        let account = account(&conn, 1);
        let mark = |n, asked_at| {
            commit(&conn, |transaction| {
                NotificationRepository::mark_missing(transaction, account, id(n), asked_at)
            })
        };
        Note::new(1, 200_000).store(&conn, account);
        assert_eq!(mark(1, ASKED_AT), Some(ASKED_AT));
        assert_eq!(
            mark(1, ASKED_AT + 60),
            Some(ASKED_AT),
            "Since the first time"
        );
        assert_eq!(
            known_note(&conn, account, 1),
            Some(DbKnownNote::Stored {
                hash: 1,
                language: Some(WPComLanguage::English),
                missing_since: Some(ASKED_AT),
            })
        );
        assert_eq!(everything(&conn, account), [1]);
        assert_eq!(mark(1, 1_000), Some(1_000), "The clock was moved back");

        // The same note coming again ends it.
        Note::new(1, 200_000).store(&conn, account);
        assert_eq!(
            known_note(&conn, account, 1),
            known_stored(1, WPComLanguage::English)
        );

        assert_eq!(mark(1, ASKED_AT), Some(ASKED_AT));
        store_listed_only(&conn, account, 1, Some(1), None);
        assert!(everything(&conn, account).is_empty());
        assert_eq!(mark(1, ASKED_AT), None, "It isn't stored");
        assert_eq!(known_note(&conn, account, 1), known_listed_only(Some(1)));
    }

    /// Apps reload their list when the table changes, so a sync that downloads an unchanged note
    /// mustn't say that it did.
    #[test]
    fn test_storing_the_same_note_again_writes_nothing() {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 200_000).store(&conn, account);
        let writes = conn.total_changes();
        Note::new(1, 200_000).store(&conn, account);
        assert_eq!(conn.total_changes(), writes);
        Note {
            read: false,
            ..Note::new(1, 200_000)
        }
        .store(&conn, account);
        assert_eq!(conn.total_changes(), writes + 1);
    }

    #[test]
    fn test_asking_for_a_listed_only_note_again_replaces_what_is_known_of_it() {
        let conn = conn();
        let account = account(&conn, 1);
        store_listed_only(&conn, account, 1, Some(5), None);
        let later = ASKED_AT + 60;
        commit(&conn, |transaction| {
            NotificationRepository::record_listed_only(
                transaction,
                account,
                id(1),
                Some(6),
                Some("missing field `read`"),
                later,
            )
        });
        assert_eq!(
            known_note(&conn, account, 1),
            Some(DbKnownNote::ListedOnly {
                hash: Some(6),
                asked_at: later,
            })
        );
        assert_eq!(listed_only_counts(&conn, account), (1, 1));
    }

    #[test]
    fn test_a_hash_past_the_signed_range_is_kept_exactly() {
        let conn = conn();
        let account = account(&conn, 1);
        Note {
            hash: u64::MAX,
            ..Note::new(1, 200_000)
        }
        .store(&conn, account);
        store_listed_only(&conn, account, 2, Some(u64::MAX), None);
        assert_eq!(
            known_note(&conn, account, 1),
            known_stored(u64::MAX, WPComLanguage::English)
        );
        assert_eq!(
            known_note(&conn, account, 2),
            known_listed_only(Some(u64::MAX))
        );
    }

    /// A note can be stored by a later version of the app than the one that reads it.
    #[test]
    fn test_a_language_the_library_does_not_have_is_none() {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 200_000).store(&conn, account);
        conn.execute("UPDATE notifications SET language = 'a-later-language'", [])
            .expect("the language is changed");
        assert_eq!(
            known_note(&conn, account, 1),
            Some(DbKnownNote::Stored {
                hash: 1,
                language: None,
                missing_since: None,
            })
        );
    }

    #[test]
    fn test_more_ids_than_one_statement_takes() {
        let conn = conn();
        let account = account(&conn, 1);
        let last = IDS_PER_STATEMENT as u64 + 1;
        Note::new(1, 200_000).store(&conn, account);
        Note::new(last, 200_000).store(&conn, account);
        let asked: Vec<_> = (1..=last).map(id).collect();
        let known = NotificationRepository::known_notes(&conn, account, &asked)
            .expect("the notes are read");
        assert_eq!(known.into_keys().collect::<HashSet<_>>(), ids(&[1, last]));
    }

    /// Notes 1 to 6, where 2 and 3 share a second and 6 has no date.
    #[rstest]
    #[case::a_full_list_of_the_newest(Some(200_000), None, &[5, 2], &[4])]
    #[case::a_full_older_list(Some(100_000), Some(300_000), &[4, 1], &[3, 2])]
    #[case::a_short_older_list(None, Some(200_000), &[3], &[2, 1, 6])]
    #[case::a_short_list_of_the_newest(None, None, &[4], &[5, 3, 2, 1, 6])]
    fn test_a_note_the_list_should_have_had_is_unlisted(
        #[case] after: Option<i64>,
        #[case] before: Option<i64>,
        #[case] listed: &[u64],
        #[case] expected: &[u64],
    ) {
        let conn = conn();
        let account = account(&conn, 1);
        for (n, time) in [
            (1, 100_000),
            (2, 200_000),
            (3, 200_000),
            (4, 300_000),
            (5, 400_000),
            (6, 0),
        ] {
            Note::new(n, time).store(&conn, account);
        }
        let unlisted = NotificationRepository::unlisted(
            &conn,
            account,
            DbNotificationWindow { after, before },
            &DbNotificationFilter::default(),
            &ids(listed),
        )
        .expect("the notes are read");
        assert_eq!(
            unlisted,
            expected.iter().map(|n| id(*n)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_a_note_the_filter_leaves_out_is_not_unlisted() {
        let conn = conn();
        let account = account(&conn, 1);
        Note {
            read: false,
            ..Note::new(1, 100_000)
        }
        .store(&conn, account);
        Note::new(2, 200_000).store(&conn, account);
        let unlisted = NotificationRepository::unlisted(
            &conn,
            account,
            DbNotificationWindow::default(),
            &unread(),
            &HashSet::new(),
        )
        .expect("the notes are read");
        assert_eq!(unlisted, [id(1)]);
    }

    /// The window's values and the filter's go into one query, so this fails if they're mixed up.
    #[test]
    fn test_a_window_and_types_narrow_what_is_unlisted_together() {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 100_000).store(&conn, account);
        Note::new(2, 200_000).store(&conn, account);
        Note {
            note_type: "comment",
            ..Note::new(3, 200_000)
        }
        .store(&conn, account);
        Note::new(4, 300_000).store(&conn, account);
        let unlisted = NotificationRepository::unlisted(
            &conn,
            account,
            DbNotificationWindow {
                after: Some(100_000),
                before: Some(200_000),
            },
            &NotificationTab::Likes.into(),
            &HashSet::new(),
        )
        .expect("the notes are read");
        assert_eq!(unlisted, [id(2)]);
    }

    #[test]
    fn test_deleting_a_note_stored_or_listed_only() {
        let conn = conn();
        let account = account(&conn, 1);
        Note::new(1, 200_000).store(&conn, account);
        store_listed_only(&conn, account, 2, None, None);
        let delete = |n| {
            commit(&conn, |transaction| {
                NotificationRepository::delete(transaction, account, id(n))
            })
        };
        assert!(delete(1));
        assert!(delete(2));
        assert!(!delete(3), "The cache had nothing of it");
        assert!(everything(&conn, account).is_empty());
        assert_eq!(listed_only_counts(&conn, account), (0, 0));
    }

    #[test]
    fn test_the_sync_state_is_replaced() {
        let conn = conn();
        let account = account(&conn, 1);
        let read =
            || NotificationRepository::sync_state(&conn, account).expect("the sync state is read");
        assert_eq!(read(), DbNotificationSyncState::default());
        for state in [
            DbNotificationSyncState {
                last_synced_at: Some(1_700_000_100),
                last_seen_time: Some(1_700_000_050),
            },
            DbNotificationSyncState {
                last_synced_at: Some(1_700_000_200),
                last_seen_time: None,
            },
        ] {
            commit(&conn, |transaction| {
                NotificationRepository::set_sync_state(transaction, account, &state)
            });
            assert_eq!(read(), state);
        }
    }

    #[test]
    fn test_each_tab_keeps_its_own_state() {
        let conn = conn();
        let account = account(&conn, 1);
        let read = |tab| {
            NotificationRepository::tab_state(&conn, account, tab).expect("the tab state is read")
        };
        for state in [
            DbNotificationTabState {
                older_before: Some(1_700_000_000),
                older_number: Some(200),
                reached_end: false,
                newest_time: Some(1_700_000_200),
            },
            DbNotificationTabState {
                reached_end: true,
                ..Default::default()
            },
        ] {
            commit(&conn, |transaction| {
                NotificationRepository::set_tab_state(
                    transaction,
                    account,
                    NotificationTab::Likes,
                    &state,
                )
            });
            assert_eq!(read(NotificationTab::Likes), state);
        }
        assert_eq!(
            read(NotificationTab::All),
            DbNotificationTabState::default()
        );
    }

    /// Fills every notification table for `account`.
    fn fill(conn: &Connection, account: RowId) {
        Note::new(1, 200_000).store(conn, account);
        store_listed_only(conn, account, 2, Some(5), None);
        let sync_state = DbNotificationSyncState {
            last_synced_at: Some(1),
            ..Default::default()
        };
        let tab_state = DbNotificationTabState {
            reached_end: true,
            ..Default::default()
        };
        commit(conn, |transaction| {
            NotificationRepository::set_sync_state(transaction, account, &sync_state)?;
            NotificationRepository::set_tab_state(
                transaction,
                account,
                NotificationTab::Likes,
                &tab_state,
            )
        });
    }

    fn row_counts(conn: &Connection, account: RowId) -> [i64; 4] {
        [
            "notifications",
            "notification_listed_only",
            "notification_sync_state",
            "notification_tab_state",
        ]
        .map(|table| {
            conn.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE account_id = ?1"),
                [account],
                |row| row.get(0),
            )
            .expect("the rows are counted")
        })
    }

    #[test]
    fn test_accounts_share_nothing() {
        let conn = conn();
        let (first, second) = (account(&conn, 1), account(&conn, 2));
        fill(&conn, first);
        assert!(everything(&conn, second).is_empty());
        assert_eq!(known_note(&conn, second, 1), None);
        assert_eq!(known_note(&conn, second, 2), None);
        let ids_listed_only = |account| {
            NotificationRepository::listed_only_ids(&conn, account).expect("the notes are read")
        };
        assert_eq!(ids_listed_only(first), ids(&[2]));
        assert!(ids_listed_only(second).is_empty());

        fill(&conn, second);
        commit(&conn, |transaction| {
            NotificationRepository::delete(transaction, first, id(1))?;
            NotificationRepository::delete(transaction, first, id(2))
        });
        assert_eq!(row_counts(&conn, first), [0, 0, 1, 1]);
        assert_eq!(row_counts(&conn, second), [1, 1, 1, 1]);
    }

    #[test]
    fn test_removing_an_account_removes_its_notifications() {
        let conn = conn();
        let (first, second) = (account(&conn, 1), account(&conn, 2));
        fill(&conn, first);
        fill(&conn, second);
        WordPressComAccountRepository::delete(&conn, WpComUserId(1))
            .expect("the account is deleted");
        assert_eq!(row_counts(&conn, first), [0, 0, 0, 0]);
        assert_eq!(row_counts(&conn, second), [1, 1, 1, 1]);
    }
}
