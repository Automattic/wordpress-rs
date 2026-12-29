//! The streams kept in the order the server sends their posts, such as a tag's posts, a search and
//! Discover: how each one is fetched, and how its pages are stored.
//!
//! Each page leads to the next one with a handle, and the stream has ended when a page has none. The
//! handle is stored with the stream, so [`ReaderStreamCollection::load_more`] goes on from it. A refresh
//! replaces the stream with its first page, because the later pages follow from that one.
//!
//! **A page can bring nothing, and not be the last.** The server leaves out posts it can't show, and a
//! later page can repeat posts of an earlier one. So a call goes on to the next page until one has
//! a post the stream doesn't have, up to [`MAX_REQUESTS`] pages. The next call goes on from there. Cards
//! don't count: Discover and the first posts can send a page that has a card and no posts.
//!
//! **A tag's posts are asked for by page number.** The server's own handle for them skips posts: it asks
//! for the posts that the server found before the publish date of the page's last post, though the
//! server finds a post some time after it's published. It also takes an empty page as the end. So the
//! handle here is a [`TagPage`]. The server stops at some page even when a tag has older posts: on
//! 2026-12-29, page 999 of the tag `news` had posts, and page 1000 was empty.

use super::collection::{
    MAX_REQUESTS, ReaderStreamCollection, ReaderStreamPageResult, StoredUnreadable, nothing_loaded,
};
use super::stream::{POST_META, UnreadablePost, has_key, posts_language, without_key};
use super::{ReaderError, ReaderStream};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use wp_api::date::WpGmtDateTime;
use wp_api::wp_com::WpComSiteId;
use wp_api::wp_com::client::WpComApiClient;
use wp_api::wp_com::language::WPComLanguage;
use wp_api::wp_com::reader_post::ReaderRelatedPostsParams;
use wp_api::wp_com::reader_posts::{
    ReaderCard, ReaderCardSite, ReaderCardTag, ReaderDiscoverParams, ReaderFirstPostsParams,
    ReaderListPostsParams, ReaderPost, ReaderSearchPostsParams, ReaderTagPostsParams,
    ReaderTagPostsResponse, ReaderTagPostsSort, ReaderTagSlug, ReaderTagsPostsParams,
    ReaderUnreadableCard, ReaderUnreadablePost,
};
use wp_api::wp_com::reader_saved::{
    ReaderFeedId, ReaderPostSaveIdentity, ReaderSavedKey, reader_saved_key_for_post,
};
use wp_mobile_cache::SqliteDbError;
use wp_mobile_cache::db_types::reader::{
    DbReaderPageEntry, DbReaderPageItem, reader_date_from_text, reader_date_text,
    reader_saved_key_text,
};
use wp_mobile_cache::list_metadata::ListState;
use wp_mobile_cache::repository::reader::ReaderStreamRepository;

/// How many search results a page asks for, which is the most the server gives.
const SEARCH_PAGE_SIZE: u32 = 20;

/// How many related posts are asked for from the post's own site, and how many from other sites.
const RELATED_POSTS_OF_EACH_KIND: u32 = 2;

/// How many empty pages in a row end a tag's posts. The server looks at 20 posts for a page, and each
/// page starts 10 after the one before it. So the stream ends when none of 60 posts can be shown. On
/// 2026-12-29, the tag `dailyprompt` had three empty pages in a row between pages with posts.
const EMPTY_PAGES_AT_END: u32 = 5;

/// A card in a stream that isn't a post, such as Discover's recommended sites.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ReaderStreamCard {
    pub card: ReaderStreamCardKind,
    /// The [`ReaderPostRecord::key`](wp_mobile_cache::db_types::reader::ReaderPostRecord::key) of the
    /// post that the card comes after, or `None` if it comes before them all.
    #[uniffi(default = None)]
    pub after_post: Option<ReaderSavedKey>,
}

/// What a card that isn't a post shows. It has at least one site or tag.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum ReaderStreamCardKind {
    /// Sites the user may want to follow.
    RecommendedSites { sites: Vec<ReaderCardSite> },
    /// Sites that have just started.
    NewSites { sites: Vec<ReaderCardSite> },
    /// Tags the user may want to follow.
    SuggestedTags { tags: Vec<ReaderCardTag> },
}

/// A page of a stream kept in the server's order.
struct Page {
    entries: Vec<Entry>,
    unreadable: Vec<UnreadablePost>,
    /// Leads to the next page. `None` on the last one.
    next: Option<String>,
}

#[allow(clippy::large_enum_variant)] // Nearly every entry is a post.
enum Entry {
    Post(ReaderPost),
    Card(ReaderStreamCardKind),
}

impl Page {
    fn new(
        posts: impl IntoIterator<Item = ReaderPost>,
        unreadable: Vec<ReaderUnreadablePost>,
        next: Option<String>,
    ) -> Self {
        let mut page = Self {
            entries: Vec::new(),
            unreadable: unreadable
                .into_iter()
                .map(|post| (post.identity, post.error))
                .collect(),
            next,
        };
        posts.into_iter().for_each(|post| page.push_post(post));
        page
    }

    fn of_cards(
        cards: Vec<ReaderCard>,
        unreadable: Vec<ReaderUnreadableCard>,
        next: Option<String>,
    ) -> Self {
        let mut page = Self {
            entries: Vec::new(),
            // A site or a tag that couldn't be read isn't a missing post.
            unreadable: unreadable
                .into_iter()
                .filter(|card| card.card_type.as_deref().is_none_or(|kind| kind == "post"))
                .map(|card| (card.post, card.error))
                .collect(),
            next,
        };
        for card in cards {
            let card = match card {
                ReaderCard::Post { post } => {
                    page.push_post(post);
                    continue;
                }
                ReaderCard::RecommendedSites { sites } if !sites.is_empty() => {
                    ReaderStreamCardKind::RecommendedSites { sites }
                }
                ReaderCard::NewSites { sites } if !sites.is_empty() => {
                    ReaderStreamCardKind::NewSites { sites }
                }
                ReaderCard::SuggestedTags { tags } if !tags.is_empty() => {
                    ReaderStreamCardKind::SuggestedTags { tags }
                }
                // There's nothing to show for an empty card, or for one of an unknown kind.
                _ => continue,
            };
            page.entries.push(Entry::Card(card));
        }
        page
    }

    fn push_post(&mut self, post: ReaderPost) {
        if has_key(&post) {
            self.entries.push(Entry::Post(post));
        } else {
            self.unreadable.push(without_key());
        }
    }
}

/// The handle of a page of a tag's posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TagPage {
    /// Counts from 1.
    number: u32,
    /// How many pages in a row had nothing on them just before this one.
    empty_pages: u32,
    /// Every page past the first is asked for with the same `before`, so that posts published since the
    /// first one don't move the others to later pages.
    before: WpGmtDateTime,
}

impl TagPage {
    fn from_handle(handle: &str) -> Result<Self, SqliteDbError> {
        let mut parts = handle.splitn(3, ' ');
        let mut number = || parts.next()?.parse().ok();
        let numbers = (number(), number());
        match (numbers, parts.next()) {
            ((Some(number), Some(empty_pages)), Some(before)) => Ok(Self {
                number,
                empty_pages,
                before: reader_date_from_text(before)?,
            }),
            _ => Err(SqliteDbError::SqliteError(format!(
                "Invalid page of a tag's posts: {handle}"
            ))),
        }
    }

    fn handle(&self) -> String {
        let before = reader_date_text(&self.before);
        format!("{} {} {before}", self.number, self.empty_pages)
    }

    /// The page after `this`, or after the first page for `None`. `None` at the end.
    fn after(
        this: Option<Self>,
        response: &ReaderTagPostsResponse,
        now: WpGmtDateTime,
    ) -> Option<Self> {
        let is_empty = response.posts.is_empty() && response.unreadable_posts.is_empty();
        let empty_pages = if is_empty {
            this.map_or(0, |page| page.empty_pages) + 1
        } else {
            0
        };
        let before = this.map_or_else(
            || {
                // The first page is of the newest posts. If the device's clock is behind, the date of
                // the newest one is nearer to when that was. The minute is for posts that the server
                // found after they were published. Too late a time misses nothing, but later pages can
                // repeat posts, and bring some that are newer than the first page.
                let newest = response
                    .posts
                    .iter()
                    .filter_map(|post| post.date)
                    .max_by_key(|date| date.0);
                let latest = newest.map_or(now.0, |newest| newest.0.max(now.0));
                WpGmtDateTime(latest + chrono::Duration::minutes(1))
            },
            |page| page.before,
        );
        (empty_pages < EMPTY_PAGES_AT_END).then(|| Self {
            number: this.map_or(1, |page| page.number) + 1,
            empty_pages,
            before,
        })
    }
}

impl ReaderStream {
    /// Fetches the page that `handle` leads to, or the first one for `None`. For a stream kept in the
    /// server's order.
    async fn fetch_in_order(
        &self,
        client: &WpComApiClient,
        handle: Option<&str>,
        language: WPComLanguage,
        now: WpGmtDateTime,
    ) -> Result<Page, ReaderError> {
        let posts = client.reader_posts();
        let language = Some(posts_language(language).to_string());
        let page_handle = handle.map(str::to_string);
        let meta = Some(POST_META.to_string());
        Ok(match self {
            Self::Tag { .. } | Self::Tags { .. } => {
                let page = handle.map(TagPage::from_handle).transpose()?;
                let number = page.map(|page| page.number);
                let before = page.map(|page| page.before);
                let sort = Some(ReaderTagPostsSort::Date);
                let response = match self {
                    Self::Tags { slugs } => {
                        let params = ReaderTagsPostsParams {
                            tags: slugs.clone(),
                            page: number,
                            before,
                            sort,
                            locale: language,
                            ..Default::default()
                        };
                        posts.tags_posts(&params).await?.data
                    }
                    Self::Tag { slug } => {
                        let params = ReaderTagPostsParams {
                            page: number,
                            before,
                            sort,
                            locale: language,
                            ..Default::default()
                        };
                        posts.tag_posts(slug, &params).await?.data
                    }
                    _ => unreachable!("{self:?} isn't a tag's posts"),
                };
                let next = TagPage::after(page, &response, now).map(|page| page.handle());
                Page::new(response.posts, response.unreadable_posts, next)
            }
            Self::Search { query, sort } => {
                let params = ReaderSearchPostsParams {
                    q: query.clone(),
                    number: Some(SEARCH_PAGE_SIZE),
                    page_handle,
                    sort: Some(*sort),
                    lang: language,
                    meta,
                    ..Default::default()
                };
                let page = posts.search(&params).await?.data;
                let results = page.posts.into_iter().map(|result| result.post);
                Page::new(results, page.unreadable_posts, page.next_page_handle)
            }
            Self::ReaderList { owner, slug } => {
                let params = ReaderListPostsParams {
                    page_handle,
                    ..Default::default()
                };
                let page = posts.list_posts(owner, slug, &params).await?.data;
                Page::new(page.posts, page.unreadable_posts, page.next_page_handle)
            }
            Self::Discover { tags } => {
                let params = ReaderDiscoverParams {
                    page_handle,
                    tags: tags.clone(),
                    locale: language,
                    ..Default::default()
                };
                let page = posts.discover(&params).await?.data;
                Page::of_cards(page.cards, page.unreadable_cards, page.next_page_handle)
            }
            Self::FirstPosts => {
                let params = ReaderFirstPostsParams {
                    page_handle,
                    locale: language,
                    ..Default::default()
                };
                let page = posts.first_posts(&params).await?.data;
                Page::of_cards(page.cards, page.unreadable_cards, page.next_page_handle)
            }
            Self::Related { site_id, post_id } => {
                let params = ReaderRelatedPostsParams {
                    size_local: Some(RELATED_POSTS_OF_EACH_KIND),
                    size_global: Some(RELATED_POSTS_OF_EACH_KIND),
                    meta,
                    ..Default::default()
                };
                let related = client.reader_post();
                let page = related.related_posts(site_id, post_id, &params).await?.data;
                Page::new(page.posts, page.unreadable_posts, None)
            }
            Self::Following
            | Self::Liked
            | Self::Automattic
            | Self::P2
            | Self::FreshlyPressed
            | Self::Site { .. }
            | Self::Feed { .. } => unreachable!("{self:?} is ordered by date"),
        })
    }
}

/// Where a later page starts.
pub(super) struct NextPage {
    pub(super) handle: String,
    /// The stream's version when the handle was read. A refresh raises it, and the handle then leads on
    /// from posts that the stream no longer has.
    pub(super) version: i64,
}

fn key_text(identity: &ReaderPostSaveIdentity) -> Option<String> {
    reader_saved_key_for_post(identity.clone()).map(|key| reader_saved_key_text(&key))
}

impl ReaderStreamCollection {
    /// Fetches and stores the first page for `None`, and otherwise the page `next` leads to, with the
    /// ones after it that are needed to bring a new post.
    pub(super) async fn load_in_order(
        &self,
        next: Option<NextPage>,
    ) -> Result<ReaderStreamPageResult, ReaderError> {
        let shown: HashSet<String> = match next {
            Some(_) => self.shown_keys()?,
            None => HashSet::new(),
        };
        let is_new = |entry: &Entry| match entry {
            Entry::Post(post) => key_text(&post.identity).is_some_and(|key| !shown.contains(&key)),
            Entry::Card(_) => false,
        };
        let mut handle = next.as_ref().map(|next| next.handle.clone());
        let mut pages = Vec::new();
        loop {
            let page = self
                .stream
                .fetch_in_order(
                    &self.context.client,
                    handle.as_deref(),
                    self.language,
                    self.context.now(),
                )
                .await?;
            handle = page.next.clone();
            let has_new = page.entries.iter().any(is_new);
            pages.push(page);
            if has_new || handle.is_none() || pages.len() == MAX_REQUESTS {
                break;
            }
        }
        Ok(self.store_in_order(next, pages, handle)?)
    }

    /// The keys of the posts the stream has.
    fn shown_keys(&self) -> Result<HashSet<String>, SqliteDbError> {
        self.context.cache.execute(|connection| {
            let stream = self.get_or_create_stream(&*connection)?.row_id;
            let posts = ReaderStreamRepository::select_item_identities(&*connection, stream)?;
            Ok(posts
                .iter()
                .filter_map(|(_, post)| key_text(post))
                .collect())
        })
    }

    /// Stores what a call fetched, in one transaction. `handle` leads to the page after the last one.
    fn store_in_order(
        &self,
        next: Option<NextPage>,
        pages: Vec<Page>,
        handle: Option<String>,
    ) -> Result<ReaderStreamPageResult, SqliteDbError> {
        self.context.cache.execute(|connection| {
            let transaction = connection.transaction()?;
            let stream = self.get_or_create_stream(&transaction)?;
            let row = stream.row_id;
            if next
                .as_ref()
                .is_some_and(|next| next.version != stream.version)
            {
                // Another service refreshed the stream meanwhile.
                ReaderStreamRepository::set_state(&transaction, row, ListState::Idle, None)?;
                transaction.commit()?;
                return Ok(nothing_loaded(&stream));
            }

            let mut unreadable = StoredUnreadable::default();
            let mut posts = HashSet::new();
            let mut entries = Vec::new();
            for page in pages {
                unreadable.add(self.store_unreadable(&transaction, row, &page.unreadable)?);
                for entry in page.entries {
                    entries.extend(match entry {
                        Entry::Post(post) => {
                            self.store_post(&transaction, row, &post)?.map(|stored| {
                                posts.insert(stored);
                                DbReaderPageEntry::Post(DbReaderPageItem {
                                    post: stored,
                                    sort_key: String::new(),
                                    railcar: post.railcar,
                                })
                            })
                        }
                        Entry::Card(card) => Some(DbReaderPageEntry::Card(card_json(card)?)),
                    });
                }
            }

            let is_refresh = next.is_none();
            // A refresh that found no post to show, and that isn't the end, says nothing about the posts
            // the stream has.
            let keeps_stream = is_refresh
                && posts.is_empty()
                && (handle.is_some() || unreadable.count() > 0)
                && ReaderStreamRepository::count_items(&transaction, row)? > 0;
            let (new_post_count, handle, has_more) = if keeps_stream {
                (0, stream.next_page_handle, stream.has_more)
            } else {
                let added = if is_refresh {
                    self.forget_other_unreadable(&transaction, row, &unreadable)?;
                    ReaderStreamRepository::replace_entries(&transaction, row, &entries)?
                } else {
                    ReaderStreamRepository::append_entries(&transaction, row, &entries)?
                };
                let has_more = handle.is_some();
                (added, handle, Some(has_more))
            };
            let now = self.context.now();
            ReaderStreamRepository::finish_page(
                &transaction,
                row,
                has_more,
                handle.as_deref(),
                is_refresh.then_some(&now),
            )?;
            transaction.commit()?;
            Ok(ReaderStreamPageResult {
                post_count: posts.len() as u64,
                new_post_count,
                unreadable_post_count: unreadable.count(),
                has_more: has_more.unwrap_or(false),
            })
        })
    }
}

/// A card as the cache stores it. [`ReaderCardSite`] can't be stored as it is: it's read from the
/// server's field names, and written with its own.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum StoredCard {
    RecommendedSites { sites: Vec<StoredSite> },
    NewSites { sites: Vec<StoredSite> },
    SuggestedTags { tags: Vec<StoredTag> },
}

#[derive(Serialize, Deserialize)]
struct StoredSite {
    site_id: WpComSiteId,
    feed_id: Option<ReaderFeedId>,
    name: String,
    description: Option<String>,
    url: String,
    feed_url: Option<String>,
    icon_url: Option<String>,
    is_private: bool,
    is_jetpack: bool,
    prefer_feed: bool,
    subscribers_count: u64,
}

#[derive(Serialize, Deserialize)]
struct StoredTag {
    slug: ReaderTagSlug,
    title: String,
    score: f64,
}

impl From<ReaderCardSite> for StoredSite {
    fn from(site: ReaderCardSite) -> Self {
        Self {
            site_id: site.site_id,
            feed_id: site.feed_id,
            name: site.name,
            description: site.description,
            url: site.url,
            feed_url: site.feed_url,
            icon_url: site.icon_url,
            is_private: site.is_private,
            is_jetpack: site.is_jetpack,
            prefer_feed: site.prefer_feed,
            subscribers_count: site.subscribers_count,
        }
    }
}

impl From<StoredSite> for ReaderCardSite {
    fn from(site: StoredSite) -> Self {
        Self {
            site_id: site.site_id,
            feed_id: site.feed_id,
            name: site.name,
            description: site.description,
            url: site.url,
            feed_url: site.feed_url,
            icon_url: site.icon_url,
            is_private: site.is_private,
            is_jetpack: site.is_jetpack,
            prefer_feed: site.prefer_feed,
            subscribers_count: site.subscribers_count,
        }
    }
}

impl From<ReaderCardTag> for StoredTag {
    fn from(tag: ReaderCardTag) -> Self {
        Self {
            slug: tag.slug,
            title: tag.title,
            score: tag.score,
        }
    }
}

impl From<StoredTag> for ReaderCardTag {
    fn from(tag: StoredTag) -> Self {
        Self {
            slug: tag.slug,
            title: tag.title,
            score: tag.score,
        }
    }
}

fn converted<T: Into<U>, U>(items: Vec<T>) -> Vec<U> {
    items.into_iter().map(Into::into).collect()
}

fn card_json(card: ReaderStreamCardKind) -> Result<String, SqliteDbError> {
    let card = match card {
        ReaderStreamCardKind::RecommendedSites { sites } => StoredCard::RecommendedSites {
            sites: converted(sites),
        },
        ReaderStreamCardKind::NewSites { sites } => StoredCard::NewSites {
            sites: converted(sites),
        },
        ReaderStreamCardKind::SuggestedTags { tags } => StoredCard::SuggestedTags {
            tags: converted(tags),
        },
    };
    serde_json::to_string(&card).map_err(|error| SqliteDbError::SqliteError(error.to_string()))
}

/// Reads a card written by [`card_json`].
pub(super) fn card_from_json(json: &str) -> Result<ReaderStreamCardKind, serde_json::Error> {
    Ok(match serde_json::from_str(json)? {
        StoredCard::RecommendedSites { sites } => ReaderStreamCardKind::RecommendedSites {
            sites: converted(sites),
        },
        StoredCard::NewSites { sites } => ReaderStreamCardKind::NewSites {
            sites: converted(sites),
        },
        StoredCard::SuggestedTags { tags } => ReaderStreamCardKind::SuggestedTags {
            tags: converted(tags),
        },
    })
}
