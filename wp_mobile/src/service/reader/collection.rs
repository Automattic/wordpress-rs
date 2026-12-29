//! A Reader stream as the cache has it, and the fetching that keeps it up to date.
//!
//! This has what every stream shares, and how a stream ordered by date is fetched and stored. For the
//! streams kept in the server's order, see [`super::server_order`].
//!
//! For a stream ordered by date, the server is asked for posts older than a date. Four things about its
//! answers shape the fetching in [`ReaderStreamCollection::fetch`]:
//!
//! - **Posts can share a date.** The posts older than the last post's date leave out any others with
//!   that date. So a later page is asked for from just past the date, and starts with posts the
//!   stream may already have. When it has nothing older, there may be others with that date that didn't
//!   fit, so it's asked for again with 40 posts before the call goes on to older ones. If even more
//!   posts share the date, the ones past that page are missed.
//! - **A page with nothing older isn't always the end.** The server leaves out posts it can't show, such
//!   as those of a site that was deleted, and a page can lose all of its posts that way. So the call
//!   then asks for 40 posts older than the date, or for the newest 40 in a refresh. If there's no post
//!   to show among them either, and they aren't 40 that couldn't be read, it's the end. When the server
//!   leaves out more posts in a row than that page covers, it still looks like the end.
//! - **A page can end at the date of the post below a gap, without that post.** Posts with that date may
//!   still be missing, so the call goes on from the date before it closes the gap.
//! - **A page's older posts can all be ones that couldn't be read.** If the page says how far it
//!   reaches, the next page is fetched too.
//!
//! What a call fetches is stored in one transaction, so an app never shows half of it.

use super::server_order::{NextPage, ReaderStreamCard, card_from_json};
use super::stream::{StreamPage, UnreadablePost};
use super::{ReaderContext, ReaderError, ReaderStream};
use futures::lock::Mutex as AsyncMutex;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use wp_api::date::WpGmtDateTime;
use wp_api::prelude::WpApiError;
use wp_api::wp_com::language::WPComLanguage;
use wp_api::wp_com::reader_posts::ReaderPost;
use wp_api::wp_com::reader_saved::{
    ReaderSavedKey, reader_saved_key_for_post, reader_saved_keys_for_post,
};
use wp_mobile_cache::db_types::reader::{
    DbReaderPageItem, DbReaderStream, ReaderPostRecord, reader_date_from_text, reader_date_text,
    reader_saved_key_text,
};
use wp_mobile_cache::list_metadata::ListState;
use wp_mobile_cache::repository::QueryExecutor;
use wp_mobile_cache::repository::reader::{
    ReaderPostRepository, ReaderSavedRepository, ReaderStreamRepository,
    ReaderUnreadablePostRepository,
};
use wp_mobile_cache::repository::wordpress_com_accounts::ReaderOwner;
use wp_mobile_cache::{DbTable, RowId, SqliteDbError, UpdateHook};

/// How many posts a page asks for.
const PAGE_SIZE: u32 = 20;

/// The largest page that every stream gives. A site's and a feed's posts come in larger ones too.
const LARGEST_PAGE_SIZE: u32 = 40;

/// The most requests one call sends. It takes a run of pages with no post to show to reach it.
pub(super) const MAX_REQUESTS: usize = 8;

/// The most posts a stream ordered by date keeps. A refresh removes the oldest past it, and they can be
/// loaded again.
const MAX_POSTS: u64 = 500;

/// The tables a stream is read from. The saved posts are among them because each item says whether
/// it's saved.
const STREAM_TABLES: [DbTable; 7] = [
    DbTable::ReaderPosts,
    DbTable::ReaderStreams,
    DbTable::ReaderStreamItems,
    DbTable::ReaderStreamCards,
    DbTable::ReaderUnreadablePosts,
    DbTable::ReaderSavedPosts,
    DbTable::ReaderSavedPostUrls,
];

/// A post in a stream.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReaderStreamItem {
    /// What the cache has of the post, without its content, which can be long. For the content, see
    /// [`ReaderService::cached_post`](super::ReaderService::cached_post).
    pub post: ReaderPostRecord,
    /// The date the stream orders the post by: when the user liked it in Liked, when it was featured
    /// in Freshly Pressed, and when it was published in the others. `None` in a stream kept in the
    /// server's order.
    #[uniffi(default = None)]
    pub sort_date: Option<WpGmtDateTime>,
    /// Posts may be missing between this one and the one above it.
    /// [`ReaderStreamCollection::fill_gap`] loads them. Always `false` in a stream kept in the server's
    /// order.
    pub gap_before: bool,
    /// Whether the reader saved the post, as far as this device knows.
    pub is_saved: bool,
}

/// What loading part of a stream did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReaderStreamPageResult {
    /// How many posts came that could be read. Some of them can be posts the stream already had.
    pub post_count: u64,
    /// How many of them the stream didn't have.
    pub new_post_count: u64,
    /// How many posts came that couldn't be read. One whose IDs couldn't be read either can be counted
    /// more than once.
    pub unreadable_post_count: u64,
    /// Whether [`ReaderStreamCollection::load_more`] may find posts past the stream's last one. In a
    /// stream ordered by date, it's also `false` when a call gave up because too many in a row couldn't
    /// be read or shown, since asking again would bring the same ones.
    pub has_more: bool,
}

/// Whether a stream is loading, and where it's up to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReaderStreamInfo {
    /// It's [`ListState::FetchingNextPage`] while a gap is filled too, not only while more loads.
    pub state: ListState,
    /// Why the last call to fetch part of the stream failed. `None` if it didn't, and once another one
    /// starts.
    #[uniffi(default = None)]
    pub error_message: Option<String>,
    /// As [`ReaderStreamPageResult::has_more`]. `None` until the stream first loads.
    #[uniffi(default = None)]
    pub has_more: Option<bool>,
    #[uniffi(default = None)]
    pub last_refreshed_at: Option<WpGmtDateTime>,
    /// How many posts the server sent that couldn't be read, and haven't been since. The stream
    /// shows one of them only if it had the post from before. In a stream kept in the server's order, a
    /// refresh that replaces the stream also starts this count again.
    pub unreadable_post_count: u64,
}

/// Makes the calls that fetch a stream take turns. Every collection of the stream shares it.
#[derive(Default)]
pub(super) struct StreamTurns {
    /// Held by the call whose turn it is. It has what the last refresh did, or `None` if it failed.
    last_refresh: AsyncMutex<Option<ReaderStreamPageResult>>,
    /// How many refreshes have ended, so one that waited for another knows it needn't run.
    refreshes: AtomicU64,
}

/// Where a page starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageStart {
    Newest,
    /// The posts with this date, and the older ones.
    From(WpGmtDateTime),
    /// The posts older than this date.
    Before(WpGmtDateTime),
}

impl PageStart {
    fn date(self) -> Option<WpGmtDateTime> {
        match self {
            Self::Newest => None,
            Self::From(date) | Self::Before(date) => Some(date),
        }
    }

    /// The `before` to send. The server's dates are in whole seconds.
    fn sent(self) -> Option<WpGmtDateTime> {
        match self {
            Self::From(date) => Some(WpGmtDateTime(date.0 + chrono::Duration::seconds(1))),
            _ => self.date(),
        }
    }

    /// The `before` of [`ReaderStreamRepository::apply_dated_page`]. It's just past the date rather
    /// than a second past it, which another post can have as its date.
    fn sort_key(self) -> Option<String> {
        let before = match self {
            Self::From(date) => Some(WpGmtDateTime(date.0 + chrono::Duration::milliseconds(1))),
            _ => self.date(),
        };
        before.as_ref().map(reader_date_text)
    }

    /// Whichever of the two starts nearer the top of the stream.
    fn higher(self, other: Self) -> Self {
        match (self.sort_key(), other.sort_key()) {
            (None, _) => self,
            (Some(own), Some(others)) if own >= others => self,
            _ => other,
        }
    }
}

/// Which part of the stream a call loads.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// The newest posts.
    Newest,
    /// The posts from the stream's last one down.
    Older(WpGmtDateTime),
    /// The posts from the one above a gap down.
    Gap {
        above: WpGmtDateTime,
        /// The post below the gap, with its row and its date.
        below: ReaderSavedKey,
        below_row: RowId,
        below_date: WpGmtDateTime,
    },
}

/// What a call fetched.
struct Fetched {
    /// The pages in the order they were fetched, from the newest down, with where each starts.
    pages: Vec<(PageStart, StreamPage)>,
    stopped: Stopped,
}

/// Why a call stopped fetching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stopped {
    /// It has posts to show.
    MayHaveMore,
    /// The server has nothing older.
    AtEnd,
    /// Asking again would get the same pages. Either the last page is full of posts that couldn't be
    /// read and doesn't say how far it reaches, so there's no date to go on from, or
    /// [`MAX_REQUESTS`] brought nothing to show.
    Stuck,
}

/// A Reader stream's posts, as the cache has them.
///
/// Read them with [`Self::load_items`], which doesn't use the network, and again when
/// [`Self::is_relevant_update`] says that a change to the cache can show. [`Self::refresh`] fetches the
/// newest posts, [`Self::load_more`] the ones after the last, and [`Self::fill_gap`] the ones missing in
/// between. Calls that fetch the same stream take turns.
///
/// It keeps the language that the service had when it was made. After
/// [`ReaderService::set_language`](super::ReaderService::set_language), get the stream again.
#[derive(uniffi::Object)]
pub struct ReaderStreamCollection {
    pub(super) context: Arc<ReaderContext>,
    pub(super) stream: ReaderStream,
    pub(super) language: WPComLanguage,
    /// The stream's key in the cache.
    key: String,
    turns: Arc<StreamTurns>,
}

#[uniffi::export]
impl ReaderStreamCollection {
    pub fn stream(&self) -> ReaderStream {
        self.stream.clone()
    }

    /// The stream's posts from the cache: newest first by [`ReaderStreamItem::sort_date`], or in the
    /// server's order.
    pub async fn load_items(&self) -> Result<Vec<ReaderStreamItem>, ReaderError> {
        let (items, saved) = self.context.cache.execute(|connection| {
            let Some(stream) = self.select_stream(&*connection)? else {
                return Ok((Vec::new(), HashSet::new()));
            };
            Ok::<_, SqliteDbError>((
                ReaderStreamRepository::select_items_without_content(&*connection, stream.row_id)?,
                ReaderSavedRepository::select_saved_key_texts(
                    &*connection,
                    self.context.owner_row,
                )?,
            ))
        })?;
        items
            .into_iter()
            .map(|item| {
                Ok(ReaderStreamItem {
                    sort_date: self
                        .stream
                        .is_ordered_by_date()
                        .then(|| reader_date_from_text(&item.sort_key))
                        .transpose()?,
                    gap_before: item.gap_before,
                    // A post can be saved under any of its keys.
                    is_saved: reader_saved_keys_for_post(item.post.identity.clone())
                        .iter()
                        .any(|key| saved.contains(&reader_saved_key_text(key))),
                    post: item.post,
                })
            })
            .collect()
    }

    /// The stream's cards from the cache, in the stream's order. Only [`ReaderStream::Discover`] and
    /// [`ReaderStream::FirstPosts`] have any. Read them together with [`Self::load_items`], which has
    /// the posts they come after.
    pub async fn load_cards(&self) -> Result<Vec<ReaderStreamCard>, ReaderError> {
        let cards = self.context.cache.execute(|connection| {
            let Some(stream) = self.select_stream(&*connection)? else {
                return Ok(Vec::new());
            };
            ReaderStreamRepository::select_cards(&*connection, stream.row_id)
        })?;
        Ok(cards
            .into_iter()
            .filter_map(|stored| match card_from_json(&stored.card) {
                Ok(card) => Some(ReaderStreamCard {
                    card,
                    after_post: stored.after_post,
                }),
                // Another version of the library can have stored it.
                Err(error) => {
                    log::warn!(
                        "Couldn't read a card of the Reader stream {}: {error}",
                        self.key
                    );
                    None
                }
            })
            .collect())
    }

    /// Whether the stream is loading, and where it's up to. Doesn't use the network.
    pub fn info(&self) -> Result<ReaderStreamInfo, ReaderError> {
        Ok(self.context.cache.execute(|connection| {
            let Some(stream) = self.select_stream(&*connection)? else {
                return Ok::<_, SqliteDbError>(ReaderStreamInfo {
                    state: ListState::Idle,
                    error_message: None,
                    has_more: None,
                    last_refreshed_at: None,
                    unreadable_post_count: 0,
                });
            };
            Ok(ReaderStreamInfo {
                unreadable_post_count: ReaderUnreadablePostRepository::count(
                    &*connection,
                    stream.row_id,
                )?,
                state: stream.state,
                error_message: stream.error_message,
                has_more: stream.has_more,
                last_refreshed_at: stream.last_refreshed_at,
            })
        })?)
    }

    /// Fetches the start of the stream again.
    ///
    /// - **In a stream ordered by date**, the newest posts are merged into what the cache has. The older
    ///   posts the cache had stay. If the new ones don't reach them, the first of them gets
    ///   [`ReaderStreamItem::gap_before`]. Past 500 posts, the oldest are removed.
    /// - **In a stream kept in the server's order**, the first page replaces what the cache has. If
    ///   posts came and none of them could be read, the cache keeps what it had.
    ///
    /// If the server has no posts for the stream, all of the stream's posts are removed.
    ///
    /// A call made while another refresh is running waits for it. If that one works, this returns what
    /// it did, without fetching again.
    pub async fn refresh(&self) -> Result<ReaderStreamPageResult, ReaderError> {
        self.check_account()?;
        let ended = self.turns.refreshes.load(Ordering::SeqCst);
        let mut turn = self.turns.last_refresh.lock().await;
        if self.turns.refreshes.load(Ordering::SeqCst) != ended
            && let Some(result) = turn.as_ref()
        {
            return Ok(result.clone());
        }
        self.refresh_in_turn(&mut turn).await
    }

    /// Fetches the posts after the stream's last one. Refreshes the stream if it hasn't loaded yet, and
    /// does nothing when it has no more.
    ///
    /// In a stream kept in the server's order, a call can bring no new posts though there are more. The
    /// next call goes on from there.
    pub async fn load_more(&self) -> Result<ReaderStreamPageResult, ReaderError> {
        self.check_account()?;
        let mut turn = self.turns.last_refresh.lock().await;
        let (stream, last) = self.context.cache.execute(|connection| {
            let stream = self.get_or_create_stream(&*connection)?;
            let last = ReaderStreamRepository::select_last_sort_key(&*connection, stream.row_id)?;
            Ok::<_, SqliteDbError>((stream, last))
        })?;
        if stream.has_more == Some(false) {
            return Ok(nothing_loaded(&stream));
        }
        match (last, stream.next_page_handle) {
            (Some(last), _) if self.stream.is_ordered_by_date() => {
                let last = reader_date_from_text(&last)?;
                self.load_dated(Part::Older(last)).await
            }
            (_, Some(handle)) => {
                let version = stream.version;
                let next = NextPage { handle, version };
                self.load(ListState::FetchingNextPage, self.load_in_order(Some(next)))
                    .await
            }
            _ => self.refresh_in_turn(&mut turn).await,
        }
    }

    /// Fetches posts missing before a post that has [`ReaderStreamItem::gap_before`]. `below` is the
    /// post's [`ReaderPostRecord::key`].
    ///
    /// One call usually loads about 20 posts, from the top of the gap. Until they reach the post, it
    /// keeps `gap_before`, and they go above it. The gap can also stay when the posts that came
    /// couldn't be read. Does nothing if the post has no gap before it.
    pub async fn fill_gap(
        &self,
        below: ReaderSavedKey,
    ) -> Result<ReaderStreamPageResult, ReaderError> {
        self.check_account()?;
        let _turn = self.turns.last_refresh.lock().await;
        let (stream, above) = self.context.cache.execute(|connection| {
            let stream = self.get_or_create_stream(&*connection)?;
            let post = ReaderPostRepository::select_row_id_by_key(
                &*connection,
                self.context.owner_row,
                &below,
            )?;
            let place: Option<(RowId, String, bool)> = match post {
                Some(post) => {
                    ReaderStreamRepository::select_item_place(&*connection, stream.row_id, post)?
                        .map(|(sort_key, gap_before)| (post, sort_key, gap_before))
                }
                None => None,
            };
            let above = match place {
                None => Err(ReaderError::PostNotInStream),
                Some((_, _, false)) => Ok(None),
                Some((post, sort_key, true)) => {
                    let above = ReaderStreamRepository::select_sort_key_above(
                        &*connection,
                        stream.row_id,
                        post,
                    )?;
                    if above.is_none() {
                        // It's the stream's first post, so a refresh is what finds newer ones.
                        ReaderStreamRepository::clear_gap(&*connection, stream.row_id, post)?;
                    }
                    Ok(above.map(|above| (above, post, sort_key)))
                }
            };
            Ok::<_, SqliteDbError>((stream, above))
        })?;
        match above? {
            Some((above, below_row, sort_key)) => {
                let part = Part::Gap {
                    above: reader_date_from_text(&above)?,
                    below: below.normalized(),
                    below_row,
                    below_date: reader_date_from_text(&sort_key)?,
                };
                self.load_dated(part).await
            }
            None => Ok(nothing_loaded(&stream)),
        }
    }

    /// Whether a change to the cache can change what [`Self::load_items`], [`Self::load_cards`] or
    /// [`Self::info`] returns.
    pub fn is_relevant_update(&self, hook: &UpdateHook) -> bool {
        STREAM_TABLES.contains(&hook.table)
    }
}

impl ReaderStreamCollection {
    pub(super) fn new(
        context: Arc<ReaderContext>,
        stream: ReaderStream,
        language: WPComLanguage,
        turns: Arc<StreamTurns>,
    ) -> Self {
        Self {
            key: stream.key(language),
            context,
            stream,
            language,
            turns,
        }
    }

    /// Fails for a stream that needs an account when the reader has none, before anything is sent.
    fn check_account(&self) -> Result<(), ReaderError> {
        if self.stream.needs_account() && self.context.owner == ReaderOwner::SignedOut {
            return Err(ReaderError::NeedsAccount);
        }
        Ok(())
    }

    fn select_stream(
        &self,
        executor: &impl QueryExecutor,
    ) -> Result<Option<DbReaderStream>, SqliteDbError> {
        ReaderStreamRepository::select(executor, self.context.owner_row, &self.key)
    }

    pub(super) fn get_or_create_stream(
        &self,
        executor: &impl QueryExecutor,
    ) -> Result<DbReaderStream, SqliteDbError> {
        ReaderStreamRepository::get_or_create(executor, self.context.owner_row, &self.key)
    }

    async fn refresh_in_turn(
        &self,
        last_refresh: &mut Option<ReaderStreamPageResult>,
    ) -> Result<ReaderStreamPageResult, ReaderError> {
        let result = if self.stream.is_ordered_by_date() {
            self.load_dated(Part::Newest).await
        } else {
            self.load(ListState::FetchingFirstPage, self.load_in_order(None))
                .await
        };
        *last_refresh = result.as_ref().ok().cloned();
        self.turns.refreshes.fetch_add(1, Ordering::SeqCst);
        // The refresh worked, so a failure to clean up is only logged.
        if result.is_ok()
            && let Err(error) = self.context.clean_up()
        {
            log::error!("Couldn't clean up the Reader cache: {error}");
        }
        result
    }

    /// Fetches a part of a stream ordered by date, and stores it.
    async fn load_dated(&self, part: Part) -> Result<ReaderStreamPageResult, ReaderError> {
        let state = match part {
            Part::Newest => ListState::FetchingFirstPage,
            Part::Older(_) | Part::Gap { .. } => ListState::FetchingNextPage,
        };
        self.load(state, async {
            let fetched = self.fetch(&part).await?;
            Ok(self.store(part, fetched)?)
        })
        .await
    }

    /// Runs `work`, which fetches a part of the stream and stores it, with the stream in `state`
    /// meanwhile. If it fails, the stream keeps the error.
    async fn load(
        &self,
        state: ListState,
        work: impl Future<Output = Result<ReaderStreamPageResult, ReaderError>>,
    ) -> Result<ReaderStreamPageResult, ReaderError> {
        self.set_state(state, None)?;
        let mut fetching = Fetching {
            collection: self,
            ended: false,
        };
        let result = work.await;
        fetching.ended = true;
        if let Err(error) = &result {
            self.set_state_or_log(ListState::Error, Some(&ReaderError::to_string(error)));
        }
        result
    }

    /// Fetches pages until one has a post older than where it starts, or there are no more. See the
    /// module's documentation for why one page may not be enough.
    async fn fetch(&self, part: &Part) -> Result<Fetched, WpApiError> {
        let mut start = match part {
            Part::Newest => PageStart::Newest,
            Part::Older(date) | Part::Gap { above: date, .. } => PageStart::From(*date),
        };
        let mut number = PAGE_SIZE;
        let mut pages = Vec::new();
        let stopped = loop {
            let page = self
                .stream
                .fetch(&self.context.client, start.sent(), number)
                .await?;
            // A page can start with posts the stream has, so only older ones are progress.
            let is_older = |other: &WpGmtDateTime| start.date().is_none_or(|date| other.0 < date.0);
            let has_older = page.posts.iter().any(|post| is_older(&post.sort_date));
            let is_full = page.posts.len() + page.unreadable.len() >= number as usize;
            let reached = page.oldest.filter(is_older);
            let ends_at_gap = match &part {
                Part::Gap {
                    below, below_date, ..
                } => {
                    page.oldest_post_date() == Some(*below_date)
                        && is_older(below_date)
                        && !page.has_post(below)
                }
                _ => false,
            };
            pages.push((start, page));
            if has_older && !ends_at_gap {
                break Stopped::MayHaveMore;
            }
            if pages.len() == MAX_REQUESTS {
                break Stopped::Stuck;
            }
            match (reached, start) {
                (Some(reached), _) => {
                    start = PageStart::From(reached);
                    number = PAGE_SIZE;
                }
                (None, PageStart::From(date)) if number == LARGEST_PAGE_SIZE => {
                    start = PageStart::Before(date);
                    number = LARGEST_PAGE_SIZE;
                }
                (None, _) if number < LARGEST_PAGE_SIZE => number = LARGEST_PAGE_SIZE,
                (None, _) if is_full => break Stopped::Stuck,
                (None, _) => break Stopped::AtEnd,
            }
        };
        Ok(Fetched { pages, stopped })
    }

    /// Stores what a call fetched, in one transaction.
    fn store(&self, part: Part, fetched: Fetched) -> Result<ReaderStreamPageResult, SqliteDbError> {
        self.context.cache.execute(|connection| {
            let transaction = connection.transaction()?;
            let stream = self.get_or_create_stream(&transaction)?.row_id;
            let last_sort_key =
                || ReaderStreamRepository::select_last_sort_key(&transaction, stream);
            let last_before = last_sort_key()?;
            let started_at = fetched
                .pages
                .first()
                .and_then(|(start, _)| start.sort_key());
            // Whether posts may be missing between where the call started and the post above that.
            let gap_at_start = match &started_at {
                Some(started_at) => {
                    ReaderStreamRepository::select_gap_below(&transaction, stream, started_at)?
                        .unwrap_or(true)
                }
                None => false,
            };

            let mut posts = HashSet::new();
            let mut new_post_count = 0;
            let mut unreadable = StoredUnreadable::default();
            // Where to store the next page from. The pages follow each other, so nothing is missing
            // between them: it's from the last post that was placed, or from where the first page
            // started while none has been.
            let mut store_from = None;
            let page_count = fetched.pages.len();
            for (index, (start, page)) in fetched.pages.into_iter().enumerate() {
                let items = self.store_posts(&transaction, stream, &page)?;
                unreadable.add(self.store_unreadable(&transaction, stream, &page.unreadable)?);
                posts.extend(items.iter().map(|item| item.post));

                let start = store_from.map_or(start, |from| start.higher(from));
                let is_end = fetched.stopped == Stopped::AtEnd && index + 1 == page_count;
                if items.is_empty() && !is_end {
                    store_from = Some(start);
                    continue;
                }
                new_post_count += ReaderStreamRepository::apply_dated_page(
                    &transaction,
                    stream,
                    start.sort_key().as_deref(),
                    &items,
                    &unreadable.cached,
                )?;
                let oldest = page.oldest_post_date();
                store_from = oldest.map(PageStart::Before);
                if let Part::Gap {
                    below_row,
                    below_date,
                    ..
                } = &part
                    && oldest == Some(*below_date)
                {
                    // The page got down to the date of the post below the gap. If it has only others with
                    // that date, the next page has the rest. So the gap closes, unless the post above it
                    // is further up than where the call started: then nothing was fetched from there.
                    let above = ReaderStreamRepository::select_sort_key_above(
                        &transaction,
                        stream,
                        *below_row,
                    )?;
                    if above <= started_at {
                        ReaderStreamRepository::clear_gap(&transaction, stream, *below_row)?;
                    }
                }
            }
            let trimmed = part == Part::Newest
                && ReaderStreamRepository::trim(&transaction, stream, MAX_POSTS)? > 0;

            let last_after = last_sort_key()?;
            let has_more = match (fetched.stopped, &part) {
                // Nothing is older than where the call started. If the post there is gone, the new
                // last post is further up, and posts are only missing below it if there was a gap.
                (Stopped::AtEnd, _) => Some(gap_at_start && last_after > started_at),
                _ if trimmed => Some(true),
                // The last post moved up, and nothing says what's past the new one.
                _ if last_before.is_some() && last_after > last_before => Some(true),
                (stopped, Part::Older(_)) => Some(stopped == Stopped::MayHaveMore),
                (_, Part::Newest) if last_before.is_none() => {
                    Some(fetched.stopped == Stopped::MayHaveMore)
                }
                // It says nothing about the stream's end.
                _ => None,
            };
            let now = self.context.now();
            ReaderStreamRepository::finish_page(
                &transaction,
                stream,
                has_more,
                None,
                (part == Part::Newest).then_some(&now),
            )?;
            let has_more = self
                .get_or_create_stream(&transaction)?
                .has_more
                .unwrap_or(false);
            transaction.commit()?;
            Ok(ReaderStreamPageResult {
                post_count: posts.len() as u64,
                new_post_count,
                unreadable_post_count: unreadable.count(),
                has_more,
            })
        })
    }

    /// Stores a page's posts, and returns their places in the stream.
    fn store_posts(
        &self,
        executor: &impl QueryExecutor,
        stream: RowId,
        page: &StreamPage,
    ) -> Result<Vec<DbReaderPageItem>, SqliteDbError> {
        page.posts
            .iter()
            .filter_map(|post| {
                let row = self.store_post(executor, stream, &post.post).transpose()?;
                Some(row.map(|row| DbReaderPageItem {
                    post: row,
                    sort_key: reader_date_text(&post.sort_date),
                    railcar: post.post.railcar.clone(),
                }))
            })
            .collect()
    }

    /// Stores a post that a page of the stream had, and returns its row. `None` if the post has no IDs
    /// to keep it by.
    pub(super) fn store_post(
        &self,
        executor: &impl QueryExecutor,
        stream: RowId,
        post: &ReaderPost,
    ) -> Result<Option<RowId>, SqliteDbError> {
        let Some(record) = self.record_of(post) else {
            return Ok(None);
        };
        let row = ReaderPostRepository::upsert(executor, self.context.owner_row, &record)?;
        ReaderUnreadablePostRepository::resolve(executor, stream, &record.key)?;
        Ok(Some(row))
    }

    /// Records a page's unreadable posts by their IDs. One without IDs is only logged.
    pub(super) fn store_unreadable(
        &self,
        executor: &impl QueryExecutor,
        stream: RowId,
        posts: &[UnreadablePost],
    ) -> Result<StoredUnreadable, SqliteDbError> {
        let mut stored = StoredUnreadable::default();
        for (identity, error) in posts {
            let key = identity.clone().and_then(reader_saved_key_for_post);
            let (Some(identity), Some(key)) = (identity, key) else {
                log::warn!(
                    "Couldn't read a post in the Reader stream {}: {error}",
                    self.key
                );
                stored.without_key_count += 1;
                continue;
            };
            ReaderUnreadablePostRepository::record(
                executor,
                stream,
                &key,
                identity,
                None,
                error,
                &self.context.now(),
            )?;
            stored
                .cached
                .extend(ReaderPostRepository::select_row_id_by_key(
                    executor,
                    self.context.owner_row,
                    &key,
                )?);
            stored.keys.insert(reader_saved_key_text(&key));
        }
        Ok(stored)
    }

    /// Forgets the stream's unreadable posts that aren't in `current`. For a refresh that replaces the
    /// stream: the others were on pages it no longer has.
    pub(super) fn forget_other_unreadable(
        &self,
        executor: &impl QueryExecutor,
        stream: RowId,
        current: &StoredUnreadable,
    ) -> Result<(), SqliteDbError> {
        ReaderUnreadablePostRepository::select(executor, stream)?
            .into_iter()
            .filter(|post| {
                let key = reader_saved_key_for_post(post.identity.clone());
                key.is_none_or(|key| !current.keys.contains(&reader_saved_key_text(&key)))
            })
            .try_for_each(|post| ReaderUnreadablePostRepository::delete(executor, post.row_id))
    }

    /// A post as the cache keeps it for this reader, or `None` if it has no IDs to keep it by.
    ///
    /// The API sends a signed-out reader `is_seen: false`, though there's no user who could have seen
    /// the post. It's kept as `None`, which says that the post can't be marked as seen.
    fn record_of(&self, post: &ReaderPost) -> Option<ReaderPostRecord> {
        let mut record = ReaderPostRecord::from_reader_post(post)?;
        if self.context.owner == ReaderOwner::SignedOut {
            record.is_seen = None;
        }
        Some(record)
    }

    fn set_state(&self, state: ListState, error: Option<&str>) -> Result<(), SqliteDbError> {
        self.context.cache.execute(|connection| {
            let stream = self.get_or_create_stream(&*connection)?;
            ReaderStreamRepository::set_state(&*connection, stream.row_id, state, error)
        })
    }

    /// For when there's no one to return a failure to, or another error to return.
    fn set_state_or_log(&self, state: ListState, error: Option<&str>) {
        if let Err(error) = self.set_state(state, error) {
            log::error!("Couldn't record a Reader stream's state: {error}");
        }
    }
}

/// The posts that couldn't be read, of one page or of a call's pages so far.
#[derive(Default)]
pub(super) struct StoredUnreadable {
    /// A set, because a call's pages can overlap, so the same post can be on several.
    keys: HashSet<String>,
    without_key_count: usize,
    /// The ones the cache has from before. They stay in a stream ordered by date: the server still has
    /// them.
    cached: Vec<RowId>,
}

impl StoredUnreadable {
    pub(super) fn add(&mut self, page: Self) {
        self.keys.extend(page.keys);
        self.without_key_count += page.without_key_count;
        self.cached.extend(page.cached);
    }

    pub(super) fn count(&self) -> u64 {
        (self.keys.len() + self.without_key_count) as u64
    }
}

/// Sets the stream back to idle if the call that's fetching it is cancelled. Without it, the stream
/// would say that it's loading until another call ends.
struct Fetching<'a> {
    collection: &'a ReaderStreamCollection,
    ended: bool,
}

impl Drop for Fetching<'_> {
    fn drop(&mut self) {
        if !self.ended {
            self.collection.set_state_or_log(ListState::Idle, None);
        }
    }
}

pub(super) fn nothing_loaded(stream: &DbReaderStream) -> ReaderStreamPageResult {
    ReaderStreamPageResult {
        post_count: 0,
        new_post_count: 0,
        unreadable_post_count: 0,
        has_more: stream.has_more.unwrap_or(false),
    }
}
