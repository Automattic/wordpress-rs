use rusqlite::functions::FunctionFlags;
use rusqlite::hooks::Action;
use rusqlite::types::{FromSql, FromSqlResult, ToSql, ToSqlOutput};
use rusqlite::{Connection, Result as SqliteResult, Transaction, TransactionBehavior, params};
use std::sync::{Arc, Mutex};

use crate::repository::entity_state::EntityStateRepository;
use crate::repository::list_metadata::ListMetadataRepository;
use crate::repository::reader::ReaderStreamRepository;
use crate::repository::sites::SiteRepository;
use crate::repository::wordpress_com_accounts::WordPressComAccountRepository;
use wp_api::parsed_url::ParsedUrl;
use wp_api::wp_com::WpComSiteId;
use wp_api::wp_com::me::WpComUserId;

pub mod context;
pub mod db_types;
pub mod entity;
pub mod list_metadata;
pub mod repository;
pub mod term_relationships;

#[cfg(any(test, feature = "test-helpers"))]
pub mod test_fixtures;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum SqliteDbError {
    SqliteError(String),
    ConstraintViolation(String),
    ForeignKeysUnavailable,
    TableNameMismatch { expected: DbTable, actual: DbTable },
    PerPageMismatch { expected: i64, actual: i64 },
}

impl std::fmt::Display for SqliteDbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SqliteDbError::SqliteError(message) => write!(f, "SqliteDbError: message={}", message),
            SqliteDbError::ConstraintViolation(message) => {
                write!(f, "Constraint violation: {}", message)
            }
            SqliteDbError::ForeignKeysUnavailable => {
                write!(
                    f,
                    "Foreign key enforcement could not be enabled on the connection"
                )
            }
            SqliteDbError::TableNameMismatch { expected, actual } => {
                write!(
                    f,
                    "Table mismatch: expected '{}', but got '{}'",
                    expected.table_name(),
                    actual.table_name()
                )
            }
            SqliteDbError::PerPageMismatch { expected, actual } => {
                write!(
                    f,
                    "per_page mismatch: expected {}, but list has {}",
                    expected, actual
                )
            }
        }
    }
}

impl From<rusqlite::Error> for SqliteDbError {
    fn from(err: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(sqlite_err, _) = &err
            && sqlite_err.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return SqliteDbError::ConstraintViolation(err.to_string());
        }
        SqliteDbError::SqliteError(err.to_string())
    }
}

/// Database table identifier.
///
/// Represents all tables tracked in the cache database. This enum provides
/// a single source of truth for table names, ensuring consistency across
/// the codebase and preventing typos.
///
/// Note: uniffi::Enum makes this type available to platform bindings but
/// without exposing any methods (which is intentional - we don't want
/// Kotlin/Swift to access table names directly).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
#[non_exhaustive]
pub enum DbTable {
    /// Posts with edit context (full data for editing)
    PostsEditContext,
    /// Posts with view context (public viewing data)
    PostsViewContext,
    /// Posts with embed context (minimal data for embeds)
    PostsEmbedContext,
    /// Post types with edit context (post type configuration data)
    PostTypesEditContext,
    /// Media with view context (media data for library listing and display)
    MediaViewContext,
    /// Self-hosted WordPress sites
    SelfHostedSites,
    /// Database sites mapping table
    DbSites,
    /// Term relationships (post-category, post-tag associations)
    TermRelationships,
    /// List metadata headers (pagination, version)
    ListMetadata,
    /// List metadata items (entity IDs with ordering)
    ListMetadataItems,
    /// List metadata sync state (idle, fetching, error)
    ListMetadataState,
    /// Entity state tracking (missing, fetching, cached, stale, failed)
    EntityState,
    /// WordPress.com sites
    WordPressComSites,
    /// WordPress.com accounts, which own account-level data such as the Reader
    WordPressComAccounts,
    /// Reader posts, one per post per account
    ReaderPosts,
    /// Reader streams (pagination and sync state)
    ReaderStreams,
    /// Posts in Reader streams, with their order
    ReaderStreamItems,
    /// What the saved posts service knows about an account besides its saved posts
    ReaderSavedState,
    /// Saved posts, one per save on the server, with what the user wants for each
    ReaderSavedPosts,
    /// The URLs the server stores as a saved post
    ReaderSavedPostUrls,
    /// WordPress.com notifications, one per note per account
    Notifications,
    /// Notes the server lists that didn't come when asked for, or couldn't be parsed
    NotificationListedOnly,
    /// When each account's notifications were last synced, and its seen time
    NotificationSyncState,
    /// Where each tab of an account's notifications is up to in loading older notes
    NotificationTabState,
}

impl DbTable {
    /// Get the database table name as a string.
    ///
    /// This is the only place where table names are defined as strings,
    /// ensuring single source of truth for all SQL queries.
    pub fn table_name(&self) -> &'static str {
        match self {
            DbTable::PostsEditContext => "posts_edit_context",
            DbTable::PostsViewContext => "posts_view_context",
            DbTable::PostsEmbedContext => "posts_embed_context",
            DbTable::PostTypesEditContext => "post_types_edit_context",
            DbTable::MediaViewContext => "media_view_context",
            DbTable::SelfHostedSites => "self_hosted_sites",
            DbTable::DbSites => "db_sites",
            DbTable::TermRelationships => "term_relationships",
            DbTable::ListMetadata => "list_metadata",
            DbTable::ListMetadataItems => "list_metadata_items",
            DbTable::ListMetadataState => "list_metadata_state",
            DbTable::EntityState => "entity_state",
            DbTable::WordPressComSites => "wordpress_com_sites",
            DbTable::WordPressComAccounts => "wordpress_com_accounts",
            DbTable::ReaderPosts => "reader_posts",
            DbTable::ReaderStreams => "reader_streams",
            DbTable::ReaderStreamItems => "reader_stream_items",
            DbTable::ReaderSavedState => "reader_saved_state",
            DbTable::ReaderSavedPosts => "reader_saved_posts",
            DbTable::ReaderSavedPostUrls => "reader_saved_post_urls",
            DbTable::Notifications => "notifications",
            DbTable::NotificationListedOnly => "notification_listed_only",
            DbTable::NotificationSyncState => "notification_sync_state",
            DbTable::NotificationTabState => "notification_tab_state",
        }
    }
}

impl std::fmt::Display for DbTable {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.table_name())
    }
}

/// Error type for DbTable conversion failures
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DbTableError {
    #[error("Unknown table: {0}")]
    UnknownTable(String),
}

impl TryFrom<&str> for DbTable {
    type Error = DbTableError;

    fn try_from(table_name: &str) -> Result<Self, Self::Error> {
        match table_name {
            "posts_edit_context" => Ok(DbTable::PostsEditContext),
            "posts_view_context" => Ok(DbTable::PostsViewContext),
            "posts_embed_context" => Ok(DbTable::PostsEmbedContext),
            "post_types_edit_context" => Ok(DbTable::PostTypesEditContext),
            "media_view_context" => Ok(DbTable::MediaViewContext),
            "self_hosted_sites" => Ok(DbTable::SelfHostedSites),
            "db_sites" => Ok(DbTable::DbSites),
            "term_relationships" => Ok(DbTable::TermRelationships),
            "list_metadata" => Ok(DbTable::ListMetadata),
            "list_metadata_items" => Ok(DbTable::ListMetadataItems),
            "list_metadata_state" => Ok(DbTable::ListMetadataState),
            "entity_state" => Ok(DbTable::EntityState),
            "wordpress_com_sites" => Ok(DbTable::WordPressComSites),
            "wordpress_com_accounts" => Ok(DbTable::WordPressComAccounts),
            "reader_posts" => Ok(DbTable::ReaderPosts),
            "reader_streams" => Ok(DbTable::ReaderStreams),
            "reader_stream_items" => Ok(DbTable::ReaderStreamItems),
            "reader_saved_state" => Ok(DbTable::ReaderSavedState),
            "reader_saved_posts" => Ok(DbTable::ReaderSavedPosts),
            "reader_saved_post_urls" => Ok(DbTable::ReaderSavedPostUrls),
            "notifications" => Ok(DbTable::Notifications),
            "notification_listed_only" => Ok(DbTable::NotificationListedOnly),
            "notification_sync_state" => Ok(DbTable::NotificationSyncState),
            "notification_tab_state" => Ok(DbTable::NotificationTabState),
            _ => Err(DbTableError::UnknownTable(table_name.to_string())),
        }
    }
}

uniffi::custom_newtype!(RowId, i64);

/// Represents a database row ID (autoincrement field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RowId(pub i64);

impl ToSql for RowId {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.0))
    }
}

impl FromSql for RowId {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> FromSqlResult<Self> {
        i64::column_result(value).map(|i| {
            debug_assert!(i >= 0, "RowId should be non-negative, got: {}", i);
            RowId(i)
        })
    }
}

impl From<i64> for RowId {
    fn from(value: i64) -> Self {
        debug_assert!(value >= 0, "RowId should be non-negative, got: {}", value);
        RowId(value)
    }
}

impl RowId {
    /// Convert a slice of RowIds to a comma-separated string for use in SQL IN clauses.
    ///
    /// This helper is used when building dynamic SQL queries with arrays of IDs.
    /// Since RowIds are internal database IDs (not user input), this is safe from SQL injection.
    ///
    /// # Example
    /// ```ignore
    /// let row_ids = vec![RowId(1), RowId(2), RowId(3)];
    /// let ids_str = RowId::to_sql_list(&row_ids); // "1, 2, 3"
    /// let sql = format!("SELECT * FROM table WHERE id IN ({})", ids_str);
    /// ```
    pub fn to_sql_list(row_ids: &[RowId]) -> String {
        row_ids
            .iter()
            .map(|id| id.0.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl From<RowId> for i64 {
    fn from(row_id: RowId) -> Self {
        row_id.0
    }
}

/// Get the SQLite version string from the database.
///
/// This function queries the database for its SQLite version using `SELECT sqlite_version()`.
/// Clients can use this to check compatibility or log version information.
///
/// # Example
/// ```ignore
/// use wp_mobile_cache::get_sqlite_version;
///
/// let version = get_sqlite_version(&connection)?;
/// println!("SQLite version: {}", version);
/// ```
pub fn get_sqlite_version(
    executor: &impl repository::QueryExecutor,
) -> Result<String, SqliteDbError> {
    let mut stmt = executor.prepare("SELECT sqlite_version()")?;
    stmt.query_row([], |row| row.get(0))
        .map_err(SqliteDbError::from)
}

/// Check if a SQLite version supports the RETURNING clause.
///
/// The RETURNING clause was added in SQLite 3.35.0. This function parses the version
/// string and returns true if the version is >= 3.35.0.
///
/// # Arguments
/// * `version` - SQLite version string in the format "X.Y.Z" (e.g., "3.45.0")
///
/// # Returns
/// * `true` if the version supports RETURNING (>= 3.35.0)
/// * `false` if the version is too old or if the version string cannot be parsed
///
/// # Example
/// ```ignore
/// use wp_mobile_cache::{get_sqlite_version, does_sqlite_support_returning};
///
/// let version = get_sqlite_version(&connection)?;
/// if does_sqlite_support_returning(&version) {
///     // Safe to use RETURNING clause
/// }
/// ```
pub fn does_sqlite_support_returning(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() < 2 {
        return false;
    }

    let Ok(major) = parts[0].parse::<i32>() else {
        return false;
    };
    let Ok(minor) = parts[1].parse::<i32>() else {
        return false;
    };

    // RETURNING was added in SQLite 3.35.0
    if major > 3 {
        return true;
    }
    if major == 3 && minor >= 35 {
        return true;
    }

    false
}

#[derive(uniffi::Object)]
pub struct WpApiCache {
    inner: DBManager,
}

#[uniffi::export]
impl WpApiCache {
    #[uniffi::constructor]
    pub fn new(path: Option<String>) -> Result<Self, SqliteDbError> {
        Ok(Self {
            inner: DBManager::new(&path)?,
        })
    }

    pub fn perform_migrations(&self) -> Result<i64, SqliteDbError> {
        self.execute(|connection| {
            let mut mgr = MigrationManager::new(connection)?;
            let version = mgr.perform_migrations().map_err(SqliteDbError::from)?;

            // Reset stale fetching states after migrations complete.
            // Errors are logged but not propagated: this is a best-effort cleanup,
            // and failure doesn't affect core functionality (worst case: UI shows
            // stale loading state).
            if let Err(e) = ListMetadataRepository::reset_stale_fetching_states(connection) {
                log::warn!("Failed to reset stale fetching states: {}", e);
            }
            if let Err(e) = ReaderStreamRepository::reset_stale_fetching_states(connection) {
                log::warn!("Failed to reset stale Reader stream states: {}", e);
            }

            // Clear abandoned fetch operations after migrations complete.
            // Deletes Fetching states to prevent stuck loading indicators while
            // preserving Fresh states to avoid unnecessary refetching.
            if let Err(e) = EntityStateRepository::clear_abandoned_fetches(connection) {
                log::warn!("Failed to clear abandoned fetches: {}", e);
            }

            Ok(version)
        })
    }

    pub fn start_listening_for_updates(&self, delegate: std::sync::Arc<dyn DatabaseDelegate>) {
        self.execute(|connection| {
            if let Err(e) = connection.update_hook(Some(
                move |action: Action, db_name: &str, table_name: &str, row_id: i64| {
                    match DbTable::try_from(table_name) {
                        Ok(table) => {
                            let hook_data = UpdateHook {
                                action: action.into(),
                                db_name: db_name.to_string(),
                                table,
                                row_id,
                            };
                            delegate.did_update(hook_data);
                        }
                        Err(_) => {
                            // Ignore SQLite system tables (sqlite_sequence, sqlite_master, etc.)
                            // and migration tracking table (_migrations)
                            if !table_name.starts_with("sqlite_") && table_name != "_migrations" {
                                log::warn!("Unknown table in update hook: {}", table_name);
                            }
                        }
                    }
                },
            )) {
                log::warn!("Failed to register update hook: {}", e);
            }
        });
    }

    pub fn stop_listening_for_updates(&self) {
        self.execute(|connection| {
            if let Err(e) = connection.update_hook(None::<fn(Action, &str, &str, i64)>) {
                log::warn!("Failed to clear update hook: {}", e);
            }
        });
    }

    /// Remove a self-hosted site and all its cached data from the database.
    ///
    /// Returns `true` if the site was found and removed, `false` if no site
    /// with the given URL exists.
    pub fn remove_self_hosted_site(&self, url: Arc<ParsedUrl>) -> Result<bool, SqliteDbError> {
        self.execute(|connection| {
            let Some(full_entity) =
                SiteRepository.select_self_hosted_site_by_url(connection, &url.url())?
            else {
                return Ok(false);
            };
            SiteRepository.delete_site(connection, &full_entity.data.0)
        })
    }

    /// Remove a WordPress.com site and all its cached data from the database.
    ///
    /// Returns `true` if the site was found and removed, `false` if no site
    /// with the given site ID exists.
    pub fn remove_wordpress_com_site(&self, site_id: WpComSiteId) -> Result<bool, SqliteDbError> {
        self.execute(|connection| {
            SiteRepository.delete_wordpress_com_site_by_site_id(connection, site_id)
        })
    }

    /// Remove a WordPress.com account and everything cached for it, such as its Reader posts,
    /// saved posts and notifications. Call it when the user signs out.
    ///
    /// Returns `true` if the account was found and removed, `false` if nothing was cached for it.
    pub fn remove_wordpress_com_account(
        &self,
        user_id: WpComUserId,
    ) -> Result<bool, SqliteDbError> {
        self.execute(|connection| WordPressComAccountRepository::delete(connection, user_id))
    }
}

impl WpApiCache {
    /// Execute a database operation with scoped access to the connection.
    ///
    /// This is the **only** way to access the database. The provided closure
    /// receives a mutable reference to the connection that is only valid within
    /// the closure scope.
    ///
    /// This design prevents deadlocks by ensuring that:
    /// 1. The connection cannot be held across multiple `execute()` calls
    /// 2. The closure scope naturally encourages grouping related operations
    /// 3. The lock is automatically released when the closure returns
    ///
    /// # Example
    /// ```ignore
    /// // Read operation
    /// let post = cache.execute(|conn| {
    ///     repo.select_by_id(conn, post_id)
    /// })?;
    ///
    /// // Write operation
    /// cache.execute(|conn| {
    ///     repo.upsert(conn, &site, &post)
    /// })?;
    /// ```
    ///
    /// # Preventing Deadlocks
    ///
    /// **Safe** - Lock is released between calls:
    /// ```ignore
    /// let data = cache.execute(|conn| read(conn))?;
    /// cache.execute(|conn| write(conn, data))?;  // ✅ OK
    /// ```
    ///
    /// **Unsafe** - Nested calls (requires explicit Arc clone, unlikely to write accidentally):
    /// ```ignore
    /// let cache2 = cache.clone();
    /// cache.execute(|conn| {
    ///     cache2.execute(|conn2| { ... })  // ⚠️ Deadlock!
    /// })?;
    /// ```
    pub fn execute<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut Connection) -> R,
    {
        let mut conn = self.inner.connection.lock().unwrap();
        f(&mut conn)
    }

    /// Runs `change` in a transaction, and commits it unless `change` fails.
    ///
    /// The transaction takes the write lock at its start. Use it to write something worked out from
    /// what's stored: when another connection to the same file is writing, this waits for it, up to the
    /// connection's busy timeout. A transaction that only locks at its first write can fail after its
    /// reads, without waiting.
    pub fn write<R>(
        &self,
        change: impl FnOnce(&Transaction) -> Result<R, SqliteDbError>,
    ) -> Result<R, SqliteDbError> {
        self.execute(|connection| {
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = change(&transaction)?;
            transaction.commit()?;
            Ok(result)
        })
    }
}

impl TryFrom<Connection> for WpApiCache {
    type Error = SqliteDbError;

    /// Create a WpApiCache from an existing connection.
    ///
    /// This is typically used in tests to create a cache from an already-migrated
    /// in-memory database connection.
    fn try_from(connection: Connection) -> Result<Self, Self::Error> {
        enable_foreign_keys(&connection)?;
        register_url_functions(&connection)?;
        Ok(Self {
            inner: DBManager {
                connection: Mutex::new(connection),
            },
        })
    }
}

static MIGRATION_QUERIES: [&str; 17] = [
    include_str!("../migrations/0001-create-sites-table.sql"),
    include_str!("../migrations/0002-create-posts-table.sql"),
    include_str!("../migrations/0003-create-term-relationships.sql"),
    include_str!("../migrations/0004-create-posts-view-context-table.sql"),
    include_str!("../migrations/0005-create-posts-embed-context-table.sql"),
    include_str!("../migrations/0006-create-self-hosted-sites-table.sql"),
    include_str!("../migrations/0007-create-list-metadata-tables.sql"),
    include_str!("../migrations/0008-create-post-types-table.sql"),
    include_str!("../migrations/0009-create-entity-state-table.sql"),
    include_str!("../migrations/0010-create-wordpress-com-sites-table.sql"),
    include_str!("../migrations/0011-add-additional-fields-to-posts-tables.sql"),
    include_str!("../migrations/0012-invalidate-post-entity-states.sql"),
    include_str!("../migrations/0013-invalidate-post-entity-states-for-meta.sql"),
    include_str!("../migrations/0014-create-media-edit-context-table.sql"),
    include_str!("../migrations/0015-create-wordpress-com-account-and-reader-tables.sql"),
    include_str!("../migrations/0016-replace-media-edit-context-with-view-context.sql"),
    include_str!("../migrations/0017-create-notifications-tables.sql"),
];

pub struct MigrationManager<'a> {
    connection: &'a Connection,
}

impl<'a> MigrationManager<'a> {
    pub fn new(connection: &'a Connection) -> Result<Self, SqliteDbError> {
        // Cover raw-connection paths that bypass WpApiCache construction
        // (test fixtures that hand a Connection straight to the repository
        // layer). Both calls are idempotent, so connections that were already
        // prepared by DBManager / TryFrom<Connection> are unaffected.
        enable_foreign_keys(connection)?;
        register_url_functions(connection)?;
        Ok(Self { connection })
    }

    pub fn has_migrations_table(&self) -> SqliteResult<bool> {
        let mut statement: rusqlite::Statement<'_> = self.connection.prepare(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='_migrations'",
        )?;

        let result = statement.query_row([], |row| row.get::<_, i32>(0))?;

        Ok(result > 0)
    }

    pub fn perform_migrations(&mut self) -> SqliteResult<i64> {
        self.connection.execute("BEGIN EXCLUSIVE", ())?;

        match self.migrate() {
            Ok(count) => {
                self.connection.execute("COMMIT", ())?;
                Ok(count)
            }
            Err(e) => {
                let _ = self.connection.execute("ROLLBACK", ());
                Err(e)
            }
        }
    }

    fn migrate(&mut self) -> SqliteResult<i64> {
        if !self.has_migrations_table()? {
            self.create_migrations_table()?;
        }

        let next_migration_id = self.get_next_migration_index()?;
        if next_migration_id > MIGRATION_QUERIES.len() {
            return Err(rusqlite::Error::InvalidParameterName(format!(
                "next migration index ({next_migration_id}) exceeds available migrations ({})",
                MIGRATION_QUERIES.len()
            )));
        }
        for (index, migration) in MIGRATION_QUERIES[next_migration_id..].iter().enumerate() {
            for query in migration
                .split(";")
                .filter(|query| !query.trim().is_empty())
            {
                self.connection.execute(query, ())?;
            }

            // `.enumerate` will start the indexes from 0, so we need to add `next_migration_id`
            self.insert_migration((next_migration_id + index + 1) as i64)?;
        }

        Ok(MIGRATION_QUERIES[next_migration_id..].len() as i64)
    }

    pub fn create_migrations_table(&self) -> SqliteResult<()> {
        self.connection.execute(
            "CREATE TABLE _migrations (migration_id INTEGER PRIMARY KEY)",
            (),
        )?;
        Ok(())
    }

    pub fn insert_migration(&mut self, migration_id: i64) -> SqliteResult<()> {
        let mut insert_migration_query = self
            .connection
            .prepare("INSERT INTO _migrations (migration_id) VALUES (?)")?;
        insert_migration_query.execute(params![migration_id])?;
        Ok(())
    }

    /// Returns the index of the next migration to run in the `MIGRATION_QUERIES` array.
    /// Note that this is *not* the same as the migration ID.
    pub fn get_next_migration_index(&self) -> SqliteResult<usize> {
        let mut statement = self
            .connection
            .prepare("SELECT MAX(migration_id) FROM _migrations")?;
        let result = statement.query_row([], |row| row.get::<_, Option<usize>>(0))?;
        Ok(result.unwrap_or(0))
    }
}

#[uniffi::export(with_foreign)]
pub trait DatabaseDelegate: Send + Sync {
    fn did_update(&self, update_hook: UpdateHook);
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct User {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UpdateHook {
    pub action: HookAction,
    pub db_name: String,
    pub table: DbTable,
    pub row_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum HookAction {
    Insert,
    Update,
    Delete,
}

impl From<Action> for HookAction {
    fn from(action: Action) -> Self {
        match action {
            Action::SQLITE_INSERT => HookAction::Insert,
            Action::SQLITE_UPDATE => HookAction::Update,
            Action::SQLITE_DELETE => HookAction::Delete,
            _ => panic!("Invalid action: {:?}", action),
        }
    }
}

struct DBManager {
    /// Mutex-protected SQLite connection
    /// Access only through WpApiCache::execute() to prevent deadlocks
    connection: Mutex<Connection>,
}

impl DBManager {
    pub fn new(path: &Option<String>) -> Result<Self, SqliteDbError> {
        // Create the database connection
        let connection = if let Some(path) = path {
            Connection::open(path)?
        } else {
            Connection::open_in_memory()?
        };

        enable_foreign_keys(&connection)?;
        register_url_functions(&connection)?;

        Ok(Self {
            connection: Mutex::new(connection),
        })
    }
}

/// Turn on foreign key enforcement for `conn` and confirm it took effect.
///
/// The schema relies on `ON DELETE CASCADE` to clear the rows belonging to a
/// deleted parent. SQLite honours those clauses only while `foreign_keys` is
/// on — a per-connection setting whose default is not guaranteed — and when it
/// is off the delete still succeeds and silently leaves the children behind.
///
/// The value is read back rather than assumed because `PRAGMA foreign_keys` is
/// a no-op inside an open transaction and reports no error when it is ignored.
pub(crate) fn enable_foreign_keys(conn: &Connection) -> Result<(), SqliteDbError> {
    conn.pragma_update(None, "foreign_keys", true)?;

    let enabled: bool = conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    if enabled {
        Ok(())
    } else {
        Err(SqliteDbError::ForeignKeysUnavailable)
    }
}

/// Register custom SQL functions on the given connection.
///
/// Currently registers `urls_eq(a, b)`: a deterministic, UTF-8 scalar that
/// reports semantic URL equivalence (per `ParsedUrl == ParsedUrl`), with a
/// raw-string fallback when either side fails to parse.
///
/// Why: the `self_hosted_sites.url` column may legitimately hold either
/// `http://example.com` or `http://example.com/` depending on whether it
/// was inserted before or after `ParsedUrl`-based normalization landed
/// (see PR #1239). Lookups must tolerate either shape without forcing a
/// data migration on existing user caches.
pub(crate) fn register_url_functions(conn: &Connection) -> SqliteResult<()> {
    conn.create_scalar_function(
        "urls_eq",
        2,
        FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8,
        |ctx| {
            let a: String = ctx.get(0)?;
            let b: String = ctx.get(1)?;
            if a == b {
                return Ok(true);
            }
            Ok(match (ParsedUrl::parse(&a), ParsedUrl::parse(&b)) {
                (Ok(parsed_a), Ok(parsed_b)) => parsed_a == parsed_b,
                _ => false,
            })
        },
    )
}

uniffi::setup_scaffolding!();

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::get_table_column_names;

    fn foreign_keys_enabled(conn: &Connection) -> bool {
        conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("Failed to read foreign_keys pragma")
    }

    /// A connection with enforcement explicitly turned off, standing in for a
    /// SQLite build whose default leaves it off.
    fn connection_without_foreign_keys() -> Connection {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory database");
        conn.pragma_update(None, "foreign_keys", false)
            .expect("Failed to disable foreign_keys");
        assert!(!foreign_keys_enabled(&conn));
        conn
    }

    #[test]
    fn test_cache_constructor_enables_foreign_keys() {
        let cache = WpApiCache::new(None).expect("Cache creation should succeed");
        assert!(
            cache.execute(|conn| foreign_keys_enabled(conn)),
            "WpApiCache::new must enable foreign key enforcement"
        );
    }

    #[test]
    fn test_try_from_enables_foreign_keys_on_a_connection_that_had_them_off() {
        let cache = WpApiCache::try_from(connection_without_foreign_keys())
            .expect("Cache creation should succeed");
        assert!(
            cache.execute(|conn| foreign_keys_enabled(conn)),
            "WpApiCache::try_from must enable foreign key enforcement rather than \
             inherit whatever the incoming connection had"
        );
    }

    #[test]
    fn test_migration_manager_enables_foreign_keys_on_a_connection_that_had_them_off() {
        let conn = connection_without_foreign_keys();
        MigrationManager::new(&conn).expect("MigrationManager creation should succeed");
        assert!(
            foreign_keys_enabled(&conn),
            "MigrationManager::new must enable foreign key enforcement so that raw \
             connections handed straight to the repository layer are also covered"
        );
    }

    /// `SiteRepository::delete_site` deletes only the `db_sites` row and relies on
    /// `ON DELETE CASCADE` for everything else, so a child table that reaches
    /// `db_sites` without that clause leaks its rows on every site removal.
    ///
    /// `entity_state` is the deliberate exception: it carries no constraint and is
    /// cleared by an explicit `DELETE` in `delete_site`.
    #[test]
    fn test_every_table_referencing_db_sites_cascades_on_delete() {
        const NO_CASCADE_CONSTRAINT: [DbTable; 1] = [DbTable::EntityState];

        let conn = Connection::open_in_memory().expect("Failed to open in-memory database");
        let mut migration_manager =
            MigrationManager::new(&conn).expect("Failed to create MigrationManager");
        migration_manager
            .perform_migrations()
            .expect("All migrations should succeed");

        // Read the table list from the schema rather than from `DbTable`, so a
        // table added by a future migration is covered whether or not it is
        // also exposed as a `DbTable` variant.
        let exempt: Vec<&str> = NO_CASCADE_CONSTRAINT
            .iter()
            .map(|table| table.table_name())
            .collect();
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_migrations'",
            )
            .expect("Failed to prepare sqlite_master query")
            .query_map([], |row| row.get::<_, String>(0))
            .expect("Failed to execute sqlite_master query")
            .collect::<Result<Vec<_>, _>>()
            .expect("Failed to collect table names");

        let mut checked = 0;
        for table in tables {
            let has_db_site_id = get_table_column_names(&conn, &table)
                .iter()
                .any(|column| column == "db_site_id");
            if !has_db_site_id || exempt.contains(&table.as_str()) {
                continue;
            }

            // (referenced table, on_delete) for each outgoing foreign key
            let foreign_keys: Vec<(String, String)> = conn
                .prepare(&format!("PRAGMA foreign_key_list({})", table))
                .expect("Failed to prepare PRAGMA query")
                .query_map([], |row| Ok((row.get(2)?, row.get(6)?)))
                .expect("Failed to execute PRAGMA query")
                .collect::<Result<Vec<_>, _>>()
                .expect("Failed to collect foreign keys");

            assert!(
                foreign_keys.contains(&(
                    DbTable::DbSites.table_name().to_string(),
                    "CASCADE".to_string()
                )),
                "{} has a db_site_id column but no ON DELETE CASCADE foreign key to {}; \
                 its rows would survive delete_site. Foreign keys found: {:?}",
                table,
                DbTable::DbSites,
                foreign_keys
            );
            checked += 1;
        }

        assert!(checked > 0, "No tables were checked");
    }

    /// Account-level data goes with its account when the user signs out, through
    /// `ON DELETE CASCADE` on `account_id`.
    #[test]
    fn test_every_table_referencing_wordpress_com_accounts_cascades_on_delete() {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory database");
        MigrationManager::new(&conn)
            .expect("Failed to create MigrationManager")
            .perform_migrations()
            .expect("All migrations should succeed");

        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_migrations'",
            )
            .expect("Failed to prepare sqlite_master query")
            .query_map([], |row| row.get::<_, String>(0))
            .expect("Failed to execute sqlite_master query")
            .collect::<Result<Vec<_>, _>>()
            .expect("Failed to collect table names");

        let mut checked = 0;
        for table in tables {
            if !get_table_column_names(&conn, &table)
                .iter()
                .any(|column| column == "account_id")
            {
                continue;
            }
            let foreign_keys: Vec<(String, String, String)> = conn
                .prepare(&format!("PRAGMA foreign_key_list({})", table))
                .expect("Failed to prepare PRAGMA query")
                .query_map([], |row| Ok((row.get(2)?, row.get(3)?, row.get(6)?)))
                .expect("Failed to execute PRAGMA query")
                .collect::<Result<Vec<_>, _>>()
                .expect("Failed to collect foreign keys");
            assert!(
                foreign_keys.contains(&(
                    DbTable::WordPressComAccounts.table_name().to_string(),
                    "account_id".to_string(),
                    "CASCADE".to_string()
                )),
                "{} has an account_id column but no ON DELETE CASCADE foreign key to {}. \
                 Foreign keys found: {:?}",
                table,
                DbTable::WordPressComAccounts,
                foreign_keys
            );
            checked += 1;
        }
        assert!(checked > 0, "No tables were checked");
    }

    #[test]
    fn test_every_table_is_a_db_table() {
        let conn = Connection::open_in_memory().expect("Failed to open in-memory database");
        MigrationManager::new(&conn)
            .expect("Failed to create MigrationManager")
            .perform_migrations()
            .expect("All migrations should succeed");
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_migrations'",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        for table in tables {
            let db_table = DbTable::try_from(table.as_str()).unwrap_or_else(|_| {
                panic!("{table} has no DbTable, so observers never hear of it")
            });
            assert_eq!(db_table.table_name(), table);
        }
    }

    /// An app updating from a version whose cache stopped at 0014 keeps its data, and gets the
    /// Reader tables working beside it.
    #[test]
    fn test_upgrading_a_cache_with_data_from_0014() {
        use crate::db_types::self_hosted_site::SelfHostedSite;
        use crate::repository::reader::ReaderPostRepository;
        use wp_api::wp_com::reader_saved::ReaderPostSaveIdentity;

        let mut conn = Connection::open_in_memory().unwrap();
        enable_foreign_keys(&conn).unwrap();
        register_url_functions(&conn).unwrap();
        let mut manager = MigrationManager::new(&conn).unwrap();
        manager.create_migrations_table().unwrap();
        for (index, migration) in MIGRATION_QUERIES[..14].iter().enumerate() {
            for query in migration
                .split(';')
                .filter(|query| !query.trim().is_empty())
            {
                conn.execute(query, ()).unwrap();
            }
            manager.insert_migration(index as i64 + 1).unwrap();
        }

        let site = SiteRepository
            .upsert_self_hosted_site(
                &mut conn,
                &SelfHostedSite {
                    url: "https://example.com".to_string(),
                    api_root: "https://example.com/wp-json".to_string(),
                },
            )
            .unwrap()
            .db_site;
        conn.execute(
            "INSERT INTO list_metadata (db_site_id, key) VALUES (?1, 'edit:posts:publish')",
            [site.row_id],
        )
        .unwrap();
        let count = |conn: &Connection, table: &str| -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
        };

        let ran = MigrationManager::new(&conn)
            .unwrap()
            .perform_migrations()
            .unwrap();

        assert_eq!(ran, MIGRATION_QUERIES.len() as i64 - 14);
        assert_eq!(count(&conn, "self_hosted_sites"), 1);
        assert_eq!(count(&conn, "list_metadata"), 1);

        let account = WordPressComAccountRepository::get_or_create(&conn, WpComUserId(1)).unwrap();
        let post =
            crate::db_types::reader::ReaderPostRecord::from_identity(ReaderPostSaveIdentity {
                id: 1,
                site_id: Some(WpComSiteId(2)),
                feed_id: None,
                feed_item_id: None,
                is_external: false,
                url: None,
            })
            .unwrap();
        ReaderPostRepository::upsert(&conn, account, &post).unwrap();

        // Removing the site still removes what's cached for it, and leaves the account's posts.
        assert!(SiteRepository.delete_site(&mut conn, &site).unwrap());
        assert_eq!(count(&conn, "list_metadata"), 0);
        assert_eq!(count(&conn, "reader_posts"), 1);
    }

    /// Upgrading from 0015 drops `media_edit_context`, creates an empty `media_view_context`,
    /// removes entity_state rows for the retired edit-context media type (1), and removes
    /// edit-context media list headers (cascading items and state rows), while leaving posts
    /// and post lists untouched.
    #[test]
    fn test_upgrading_a_cache_with_media_data_from_0015() {
        use crate::db_types::self_hosted_site::SelfHostedSite;

        let mut conn = Connection::open_in_memory().unwrap();
        enable_foreign_keys(&conn).unwrap();
        register_url_functions(&conn).unwrap();
        let mut manager = MigrationManager::new(&conn).unwrap();
        manager.create_migrations_table().unwrap();
        for (index, migration) in MIGRATION_QUERIES[..15].iter().enumerate() {
            for query in migration
                .split(';')
                .filter(|query| !query.trim().is_empty())
            {
                conn.execute(query, ()).unwrap();
            }
            manager.insert_migration(index as i64 + 1).unwrap();
        }

        let site = SiteRepository
            .upsert_self_hosted_site(
                &mut conn,
                &SelfHostedSite {
                    url: "https://example.com".to_string(),
                    api_root: "https://example.com/wp-json".to_string(),
                },
            )
            .unwrap()
            .db_site;

        // Insert an edit-context media row.
        conn.execute(
            "INSERT INTO media_edit_context (
                db_site_id, id, date, date_gmt, link, modified, modified_gmt, slug, status,
                post_type, permalink_template, generated_slug, author, comment_status,
                ping_status, template, alt_text, media_type, mime_type, source_url,
                missing_image_sizes, guid_rendered, title_rendered, caption_raw, caption_rendered,
                description_raw, description_rendered, media_details
            ) VALUES (
                ?1, 42, '2026-01-01T00:00:00', '2026-01-01T00:00:00Z', 'https://example.com/42',
                '2026-01-01T00:00:00', '2026-01-01T00:00:00Z', 'media-42', 'inherit',
                'attachment', 'https://example.com/?attachment_id=42', 'media-42', 1, 'open',
                'open', '', '', 'image', 'image/jpeg', 'https://example.com/42.jpg',
                '[]', 'https://example.com/?p=42', 'Media 42', '', '', '', '', '{}'
            )",
            [site.row_id],
        )
        .unwrap();

        // Insert a post row to verify posts are untouched.
        conn.execute(
            "INSERT INTO posts_edit_context (
                db_site_id, id, date, date_gmt, link, modified, modified_gmt, slug, status,
                post_type, template, guid_rendered, content_rendered
            ) VALUES (
                ?1, 100, '2026-01-01T00:00:00', '2026-01-01T00:00:00Z', 'https://example.com/100',
                '2026-01-01T00:00:00', '2026-01-01T00:00:00Z', 'post-100', 'publish',
                'post', '', 'https://example.com/?p=100', '<p>Hello</p>'
            )",
            [site.row_id],
        )
        .unwrap();

        // Insert entity_state rows for retired media edit context (1) and post edit context (0).
        conn.execute(
            "INSERT INTO entity_state (entity_id, db_site_id, entity_type, state, updated_at) VALUES (42, ?1, 1, 2, datetime('now'))",
            [site.row_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entity_state (entity_id, db_site_id, entity_type, state, updated_at) VALUES (100, ?1, 0, 2, datetime('now'))",
            [site.row_id],
        )
        .unwrap();

        // Insert literal stored-form list metadata headers (media edit + post edit), items, and state rows.
        let media_list_id: i64 = conn
            .query_row(
                "INSERT INTO list_metadata (db_site_id, key) VALUES (?1, 'site_RowId(1):edit:media:status=inherit') RETURNING rowid",
                [site.row_id],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO list_metadata_items (list_metadata_id, entity_id) VALUES (?1, 42)",
            [media_list_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO list_metadata_state (list_metadata_id, state) VALUES (?1, 0)",
            [media_list_id],
        )
        .unwrap();

        let post_list_id: i64 = conn
            .query_row(
                "INSERT INTO list_metadata (db_site_id, key) VALUES (?1, 'site_RowId(1):edit:post_type_posts:status=publish') RETURNING rowid",
                [site.row_id],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO list_metadata_items (list_metadata_id, entity_id) VALUES (?1, 100)",
            [post_list_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO list_metadata_state (list_metadata_id, state) VALUES (?1, 0)",
            [post_list_id],
        )
        .unwrap();

        // Also insert a malformed key whose RowId text has non-digit trailing characters
        // to verify the GLOB matches only the exact `site_RowId(<db_site_id>):edit:media:*` prefix.
        conn.execute(
            "INSERT INTO list_metadata (db_site_id, key) VALUES (?1, 'site_RowId(1foo):edit:media:status=inherit')",
            [site.row_id],
        )
        .unwrap();

        let ran = MigrationManager::new(&conn)
            .unwrap()
            .perform_migrations()
            .unwrap();
        assert_eq!(ran, MIGRATION_QUERIES.len() as i64 - 15);

        let table_exists = |name: &str| -> bool {
            conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [name],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
                > 0
        };
        let count = |table: &str| -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
        };

        // media_edit_context dropped; media_view_context created and empty.
        assert!(!table_exists("media_edit_context"));
        assert!(table_exists("media_view_context"));
        assert_eq!(count("media_view_context"), 0);

        // Retired entity_type = 1 removed; post entity_type = 0 preserved.
        let media_entity_states: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entity_state WHERE entity_type = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(media_entity_states, 0);
        let post_entity_states: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entity_state WHERE entity_type = 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(post_entity_states, 1);

        // Media list header, item, and state row deleted; post list header, item, state, post row,
        // and the non-matching malformed key are preserved.
        assert_eq!(count("posts_edit_context"), 1);
        assert_eq!(count("list_metadata"), 2);
        assert_eq!(count("list_metadata_items"), 1);
        assert_eq!(count("list_metadata_state"), 1);
        let mut stmt = conn
            .prepare("SELECT key FROM list_metadata ORDER BY key ASC")
            .unwrap();
        let remaining_keys: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            remaining_keys,
            vec![
                "site_RowId(1):edit:post_type_posts:status=publish".to_string(),
                "site_RowId(1foo):edit:media:status=inherit".to_string(),
            ]
        );
        let remaining_item: i64 = conn
            .query_row("SELECT entity_id FROM list_metadata_items", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(remaining_item, 100);
    }

    #[test]
    fn test_a_write_that_fails_leaves_nothing_behind() {
        let cache = WpApiCache::new(None).expect("the cache opens");
        cache.perform_migrations().expect("the migrations run");
        let user = WpComUserId(1);
        let failed: Result<(), _> = cache.write(|transaction| {
            WordPressComAccountRepository::get_or_create(transaction, user)?;
            Err(SqliteDbError::SqliteError(
                "a later step failed".to_string(),
            ))
        });
        assert!(failed.is_err());
        let account = || cache.execute(|conn| WordPressComAccountRepository::select(conn, user));
        assert_eq!(account(), Ok(None));

        let stored = cache
            .write(|transaction| WordPressComAccountRepository::get_or_create(transaction, user))
            .expect("the write succeeds");
        assert_eq!(account(), Ok(Some(stored)));
    }

    /// Another connection can't write from the start of the change, before it has written anything.
    #[test]
    fn test_a_write_locks_the_file_before_its_first_write() {
        let path = std::env::temp_dir().join(format!("wp_cache_write_{}.db", std::process::id()));
        let cache = WpApiCache::new(path.to_str().map(str::to_string)).expect("the cache opens");
        cache.perform_migrations().expect("the migrations run");
        let other = Connection::open(&path).expect("the file opens again");
        other
            .busy_timeout(std::time::Duration::ZERO)
            .expect("the timeout is set");
        let add = || WordPressComAccountRepository::get_or_create(&other, WpComUserId(1));

        cache
            .write(|_| {
                assert!(add().is_err(), "The change has the lock");
                Ok(())
            })
            .expect("the write succeeds");
        assert!(add().is_ok(), "The lock is gone");

        drop((cache, other));
        std::fs::remove_file(&path).expect("the file is removed");
    }

    #[test]
    fn test_migration_works() {
        let cache = WpApiCache::new(None).unwrap();
        let migrations_run = cache.perform_migrations().unwrap();
        assert_eq!(migrations_run, MIGRATION_QUERIES.len() as i64);
    }

    #[test]
    fn test_migration_numbering_should_be_sequential() {
        let connection = Connection::open_in_memory().unwrap();
        let mut migration_manager = MigrationManager::new(&connection).unwrap();

        // Create migrations table and run first migration manually
        migration_manager.create_migrations_table().unwrap();
        for query in MIGRATION_QUERIES[0]
            .split(';')
            .filter(|query| !query.trim().is_empty())
        {
            connection.execute(query, ()).unwrap();
        }
        migration_manager.insert_migration(1).unwrap();

        migration_manager
            .perform_migrations()
            .expect("Migrations should succeed");

        // Verify migration IDs are sequential
        let mut stmt = connection
            .prepare("SELECT migration_id FROM _migrations ORDER BY migration_id")
            .unwrap();
        let migration_ids: Vec<i64> = stmt
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        // Verify migration IDs are sequential and complete
        let expected_ids: Vec<i64> = (1..=MIGRATION_QUERIES.len() as i64).collect();
        assert_eq!(
            migration_ids,
            expected_ids,
            "Migration IDs should be sequential from 1 to {}",
            MIGRATION_QUERIES.len()
        );
    }

    #[test]
    fn test_bundled_sqlite_version_supports_returning() {
        let conn = Connection::open_in_memory().unwrap();
        let version = get_sqlite_version(&conn).expect("Failed to get SQLite version");

        println!("Bundled SQLite version: {}", version);

        assert!(
            does_sqlite_support_returning(&version),
            "SQLite version {} is too old for RETURNING clause (need 3.35.0+)",
            version
        );
    }

    #[test]
    fn test_does_sqlite_support_returning() {
        // Supported versions
        assert!(does_sqlite_support_returning("3.35.0"));
        assert!(does_sqlite_support_returning("3.45.0"));
        assert!(does_sqlite_support_returning("4.0.0"));

        // Unsupported versions
        assert!(!does_sqlite_support_returning("3.34.0"));
        assert!(!does_sqlite_support_returning("2.8.17"));

        // Invalid version strings
        assert!(!does_sqlite_support_returning("invalid"));
        assert!(!does_sqlite_support_returning(""));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 10)]
    async fn test_concurrent_migrations_race_condition() {
        let db_path = "/tmp/wp_cache_race_test.db";
        let _ = std::fs::remove_file(db_path);

        let num_tasks = 10;
        let mut tasks = vec![];

        for task_id in 0..num_tasks {
            let task = tokio::spawn(async move {
                let cache = WpApiCache::new(Some(db_path.to_string())).unwrap();
                let result = cache.perform_migrations();

                (task_id, result)
            });

            tasks.push(task);
        }

        let results: Vec<(usize, Result<i64, SqliteDbError>)> = futures::future::join_all(tasks)
            .await
            .into_iter()
            .map(|r| r.unwrap())
            .collect();

        let mut error_count = 0;

        for (task_id, result) in &results {
            match result {
                Ok(migrations_run) => {
                    println!(
                        "Task {} succeeded, ran {} migrations",
                        task_id, migrations_run
                    );
                }
                Err(e) => {
                    println!("Task {} failed with error: {}", task_id, e);
                    error_count += 1;
                }
            }
        }

        let migrations_run_counts: Vec<i64> = results
            .iter()
            .filter_map(|(_, result)| result.as_ref().ok())
            .copied()
            .collect();
        let full_migration_count = migrations_run_counts
            .iter()
            .filter(|&&count| count == MIGRATION_QUERIES.len() as i64)
            .count();
        let zero_migration_count = migrations_run_counts
            .iter()
            .filter(|&&count| count == 0)
            .count();

        assert_eq!(
            full_migration_count,
            1,
            "Expected exactly one task to run all {} migrations, but {} tasks did",
            MIGRATION_QUERIES.len(),
            full_migration_count
        );
        assert_eq!(
            zero_migration_count,
            migrations_run_counts.len() - 1,
            "Expected {} tasks to run zero migrations, but {} tasks did",
            migrations_run_counts.len() - 1,
            zero_migration_count
        );

        let final_cache = WpApiCache::new(Some(db_path.to_string())).unwrap();
        let migration_count = final_cache.execute(|conn| {
            let mut stmt = conn.prepare("SELECT COUNT(*) FROM _migrations").unwrap();
            stmt.query_row([], |row| row.get::<_, i64>(0))
        });

        assert_eq!(migration_count.unwrap(), MIGRATION_QUERIES.len() as i64);
        assert_eq!(
            error_count, 0,
            "Race condition detected: {} tasks failed",
            error_count
        );
    }

    #[test]
    fn test_migration_returns_error_when_index_exceeds_available_migrations() {
        let connection = Connection::open_in_memory().unwrap();
        let mut migration_manager = MigrationManager::new(&connection).unwrap();

        migration_manager.create_migrations_table().unwrap();

        // Insert a migration ID beyond the number of available migrations
        let beyond_max = MIGRATION_QUERIES.len() as i64 + 1;
        migration_manager.insert_migration(beyond_max).unwrap();

        let result = migration_manager.perform_migrations();
        assert!(
            result.is_err(),
            "Expected error when migration index exceeds available migrations"
        );
    }

    #[test]
    fn test_urls_eq_matches_across_trailing_slash() {
        let conn = Connection::open_in_memory().unwrap();
        register_url_functions(&conn).unwrap();

        for (a, b) in [
            ("https://example.com", "https://example.com/"),
            ("https://example.com/", "https://example.com"),
            ("https://example.com", "https://example.com"),
        ] {
            let result: bool = conn
                .query_row("SELECT urls_eq(?, ?)", [a, b], |row| row.get(0))
                .unwrap();
            assert!(result, "{a:?} should equal {b:?}");
        }
    }

    #[test]
    fn test_urls_eq_is_case_insensitive_in_scheme_and_host() {
        let conn = Connection::open_in_memory().unwrap();
        register_url_functions(&conn).unwrap();

        let result: bool = conn
            .query_row(
                "SELECT urls_eq(?, ?)",
                ["http://localhost", "HTTP://LOCALHOST"],
                |row| row.get(0),
            )
            .unwrap();
        assert!(result);
    }

    #[test]
    fn test_urls_eq_returns_false_for_different_hosts() {
        let conn = Connection::open_in_memory().unwrap();
        register_url_functions(&conn).unwrap();

        let result: bool = conn
            .query_row(
                "SELECT urls_eq(?, ?)",
                ["https://example.com", "https://other.example.com"],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!result);
    }

    #[test]
    fn test_urls_eq_falls_back_to_string_equality_for_unparseable_input() {
        let conn = Connection::open_in_memory().unwrap();
        register_url_functions(&conn).unwrap();

        let same: bool = conn
            .query_row("SELECT urls_eq(?, ?)", ["not a url", "not a url"], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(same, "identical unparseable strings should match");

        let different: bool = conn
            .query_row(
                "SELECT urls_eq(?, ?)",
                ["not a url", "also not a url"],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!different, "distinct unparseable strings should not match");
    }
}
