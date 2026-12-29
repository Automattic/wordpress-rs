//! The WordPress.com Reader: its streams of posts, read from the cache and kept up to date from the
//! server.

use collection::StreamTurns;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use wp_api::date::WpGmtDateTime;
use wp_api::prelude::{WpApiClientDelegate, WpApiError};
use wp_api::wp_com::client::WpComApiClient;
use wp_api::wp_com::language::WPComLanguage;
use wp_api::wp_com::reader_saved::ReaderSavedKey;
use wp_mobile_cache::db_types::reader::ReaderPostRecord;
use wp_mobile_cache::repository::reader::{ReaderPostRepository, ReaderStreamRepository};
use wp_mobile_cache::repository::wordpress_com_accounts::{
    ReaderOwner, WordPressComAccountRepository,
};
use wp_mobile_cache::{RowId, SqliteDbError, WpApiCache};

mod collection;
mod server_order;
mod stream;

pub use collection::{
    ReaderStreamCollection, ReaderStreamInfo, ReaderStreamItem, ReaderStreamPageResult,
};
pub use server_order::{ReaderStreamCard, ReaderStreamCardKind};
pub use stream::ReaderStream;

/// How long a stream that isn't refreshed is kept.
const STREAM_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How long a post that's in no stream and isn't saved is kept after it was last fetched.
const UNUSED_POST_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[allow(clippy::large_enum_variant)] // Boxing doesn't cross the FFI boundary.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ReaderError {
    #[error("{0}")]
    Api(WpApiError),

    /// The stream needs a WordPress.com account, such as Following, and the reader isn't signed in.
    /// Nothing was sent.
    #[error("Sign in to WordPress.com to use this.")]
    NeedsAccount,

    /// The post isn't in the stream, so there is no gap before it to fill.
    #[error("That post isn't in this stream.")]
    PostNotInStream,

    #[error("{0}")]
    Database(SqliteDbError),
}

impl From<WpApiError> for ReaderError {
    fn from(err: WpApiError) -> Self {
        Self::Api(err)
    }
}

impl From<SqliteDbError> for ReaderError {
    fn from(err: SqliteDbError) -> Self {
        Self::Database(err)
    }
}

type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// What a reader's streams share.
struct ReaderContext {
    client: WpComApiClient,
    cache: Arc<WpApiCache>,
    owner: ReaderOwner,
    /// The owner's row in the cache.
    owner_row: RowId,
    clock: Clock,
}

impl ReaderContext {
    fn now(&self) -> WpGmtDateTime {
        WpGmtDateTime((self.clock)().into())
    }

    fn time_ago(&self, duration: Duration) -> WpGmtDateTime {
        WpGmtDateTime(((self.clock)() - duration).into())
    }

    /// Deletes streams that haven't been refreshed in a while, and posts that are in no stream,
    /// aren't saved and weren't fetched lately.
    fn clean_up(&self) -> Result<(), SqliteDbError> {
        let stale = self.time_ago(STREAM_LIFETIME);
        let unused = self.time_ago(UNUSED_POST_LIFETIME);
        self.cache.execute(|connection| {
            let transaction = connection.transaction()?;
            ReaderStreamRepository::delete_stale(
                &transaction,
                self.owner_row,
                &stale,
                super::reader_saved::SAVED_STREAM,
            )?;
            ReaderPostRepository::delete_unused(&transaction, self.owner_row, &unused)?;
            transaction.commit().map_err(SqliteDbError::from)
        })
    }
}

/// Keeps the Reader's streams for one person: a WordPress.com account, or whoever uses the app without
/// signing in. The docs call that person the reader.
///
/// Get a stream with [`Self::stream`]. It shows the posts the cache has straight away, offline too, and
/// fetches when asked to.
///
/// Create one per reader and share it: two calls for the same stream take turns, and a second
/// instance would send alongside it. For [`ReaderOwner::SignedOut`], pass a delegate that sends no
/// authentication.
///
/// [`WpApiCache::remove_reader_data`] deletes everything it stores. The service can't store anything
/// after that, so create a new one.
#[derive(uniffi::Object)]
pub struct ReaderService {
    context: Arc<ReaderContext>,
    language: Mutex<WPComLanguage>,
    /// The turns of each stream, by the stream's key in the cache.
    turns: Mutex<HashMap<String, Arc<StreamTurns>>>,
}

#[uniffi::export]
impl ReaderService {
    /// Uses what the cache has for the reader. `cache` must have had its migrations run.
    ///
    /// `language` is the one the reader wants posts in: pass the app's. It picks the posts of the
    /// streams that [`ReaderStream`] says are in the service's language. The delegate's
    /// `language_provider` isn't used.
    #[uniffi::constructor]
    pub fn new(
        delegate: WpApiClientDelegate,
        cache: Arc<WpApiCache>,
        owner: ReaderOwner,
        language: WPComLanguage,
    ) -> Result<Self, ReaderError> {
        Self::with_clock(delegate, cache, owner, language, Arc::new(SystemTime::now))
    }

    /// Changes the language the reader wants posts in. The cache keeps each language's posts apart. A
    /// stream that was got before keeps the old language, so get it again with [`Self::stream`].
    pub fn set_language(&self, language: WPComLanguage) {
        *self.language.lock().expect("language lock poisoned") = language;
    }

    /// The reader whose streams these are.
    pub fn owner(&self) -> ReaderOwner {
        self.context.owner
    }

    /// A stream's posts, as the cache has them. Getting it doesn't use the network.
    pub fn stream(&self, stream: ReaderStream) -> Arc<ReaderStreamCollection> {
        let language = *self.language.lock().expect("language lock poisoned");
        let turns = self
            .turns
            .lock()
            .expect("stream turns lock poisoned")
            .entry(stream.key(language))
            .or_default()
            .clone();
        Arc::new(ReaderStreamCollection::new(
            self.context.clone(),
            stream,
            language,
            turns,
        ))
    }

    /// A post as the cache has it, with its content, or `None` if the cache doesn't have it. A
    /// stream's items come without their content, so this is for showing the whole post. `key` is
    /// the post's [`ReaderPostRecord::key`]. Doesn't use the network.
    pub fn cached_post(
        &self,
        key: ReaderSavedKey,
    ) -> Result<Option<ReaderPostRecord>, ReaderError> {
        let post = self.context.cache.execute(|connection| {
            ReaderPostRepository::select_by_key(connection, self.context.owner_row, &key)
        })?;
        Ok(post.map(|(_, post)| post))
    }

    /// Deletes streams that haven't been refreshed in 30 days, and posts that are in no stream,
    /// aren't saved and weren't fetched in the last week. A stream's refresh does this too, so an app
    /// only needs it for a reader who has stopped refreshing.
    pub fn clean_up(&self) -> Result<(), ReaderError> {
        Ok(self.context.clean_up()?)
    }
}

impl ReaderService {
    fn with_clock(
        delegate: WpApiClientDelegate,
        cache: Arc<WpApiCache>,
        owner: ReaderOwner,
        language: WPComLanguage,
        clock: Clock,
    ) -> Result<Self, ReaderError> {
        let owner_row = cache.execute(|connection| {
            WordPressComAccountRepository::get_or_create_owner(connection, owner)
        })?;
        Ok(Self {
            context: Arc::new(ReaderContext {
                client: WpComApiClient::new(WpApiClientDelegate {
                    language_provider: None,
                    ..delegate
                }),
                cache,
                owner,
                owner_row,
                clock,
            }),
            language: Mutex::new(language),
            turns: Mutex::default(),
        })
    }
}

#[cfg(test)]
mod tests;
