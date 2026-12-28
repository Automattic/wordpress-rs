//! The Reader's streams: which endpoint each one reads, and which date orders its posts.

use wp_api::date::WpGmtDateTime;
use wp_api::prelude::WpApiError;
use wp_api::wp_com::WpComSiteId;
use wp_api::wp_com::client::WpComApiClient;
use wp_api::wp_com::reader_posts::{
    ReaderFreshlyPressedParams, ReaderLikedPostsParams, ReaderOrganizationPostsParams, ReaderPost,
    ReaderPostsResponse, ReaderStreamParams,
};
use wp_api::wp_com::reader_saved::{
    ReaderFeedId, ReaderPostSaveIdentity, ReaderSavedKey, reader_saved_key_for_post,
};

/// What a stream asks for with each post: the post's site, and an RSS post's feed. The site's language
/// only comes with them, and so does the icon of some sites and feeds.
const POST_META: &str = "site,feed";

/// A stream of posts the Reader shows, newest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReaderStream {
    /// Posts from the sites and feeds the user follows. Needs an account.
    ///
    /// When the user follows another site, its older posts can be missing from the part of the stream
    /// that has already loaded. There's no gap to show it, and loading more doesn't bring them. After
    /// the user unfollows a site, its posts stay here until the part of the stream they're in is
    /// fetched again.
    Following,
    /// The posts the user liked, newest like first. Needs an account.
    ///
    /// After the user unlikes a post, it stays here until the part of the stream it's in is fetched
    /// again.
    Liked,
    /// Posts from Automattic's sites, for Automatticians. Needs an account.
    Automattic,
    /// Posts from the P2s the user follows. Needs an account.
    ///
    /// What [`Self::Following`] says about following and unfollowing a site goes for a P2 here.
    P2,
    /// Freshly Pressed: the posts WordPress.com's editors picked, newest pick first.
    FreshlyPressed,
    /// A WordPress.com or Jetpack site's posts.
    ///
    /// A post can be missing with no gap to show it, if it was published around the time the site's
    /// clock went back, such as when daylight saving time ended. The server sorts a site's posts by
    /// their local dates, and finds the older ones by their GMT dates. The two orders differ there, so
    /// a page that ends there can leave out a post that the next page doesn't have either.
    Site { site_id: WpComSiteId },
    /// A feed's posts, such as an RSS feed's.
    Feed { feed_id: ReaderFeedId },
}

impl ReaderStream {
    /// The stream's key in the cache. A stream's key never changes, since the cache finds the
    /// stream's posts by it.
    pub(super) fn key(&self) -> String {
        match self {
            Self::Following => "following".to_string(),
            Self::Liked => "liked".to_string(),
            Self::Automattic => "a8c".to_string(),
            Self::P2 => "p2".to_string(),
            Self::FreshlyPressed => "freshly-pressed".to_string(),
            Self::Site { site_id } => format!("site:{}", site_id.0),
            Self::Feed { feed_id } => format!("feed:{}", feed_id.0),
        }
    }

    pub(super) fn needs_account(&self) -> bool {
        match self {
            Self::Following | Self::Liked | Self::Automattic | Self::P2 => true,
            Self::FreshlyPressed | Self::Site { .. } | Self::Feed { .. } => false,
        }
    }

    /// The date the stream orders a post by, and pages by.
    fn sort_date(&self, post: &ReaderPost) -> Option<WpGmtDateTime> {
        match self {
            Self::Liked => post.date_liked,
            Self::FreshlyPressed => post.editorial_displayed_on,
            Self::Following
            | Self::Automattic
            | Self::P2
            | Self::Site { .. }
            | Self::Feed { .. } => post.date,
        }
    }

    /// Whether [`Self::sort_date`] is when a post was published.
    fn is_ordered_by_publish_date(&self) -> bool {
        !matches!(self, Self::Liked | Self::FreshlyPressed)
    }

    /// Fetches up to `number` posts older than `before`, or the newest for `None`.
    pub(super) async fn fetch(
        &self,
        client: &WpComApiClient,
        before: Option<WpGmtDateTime>,
        number: u32,
    ) -> Result<StreamPage, WpApiError> {
        let posts = client.reader_posts();
        let number = Some(number);
        let meta = Some(POST_META.to_string());
        let stream_params = |meta| ReaderStreamParams {
            number,
            before,
            meta,
            ..Default::default()
        };
        let organization_params = |meta| ReaderOrganizationPostsParams {
            number,
            before,
            meta,
            ..Default::default()
        };
        let response = match self {
            Self::Following => posts.following(&stream_params(meta)).await?.data,
            Self::Site { site_id } => posts.site_posts(site_id, &stream_params(meta)).await?.data,
            Self::Feed { feed_id } => posts.feed_posts(feed_id, &stream_params(meta)).await?.data,
            Self::Automattic => posts.automattic(&organization_params(meta)).await?.data,
            Self::P2 => posts.following_p_2(&organization_params(meta)).await?.data,
            Self::Liked => {
                let params = ReaderLikedPostsParams {
                    number,
                    before,
                    meta,
                    ..Default::default()
                };
                let mut response = posts.liked(&params).await?.data;
                response.posts.iter_mut().for_each(drop_excerpt_as_content);
                response
            }
            Self::FreshlyPressed => {
                let params = ReaderFreshlyPressedParams {
                    number,
                    before,
                    meta,
                    ..Default::default()
                };
                posts.freshly_pressed(&params).await?.data
            }
        };
        Ok(self.page(response))
    }

    fn page(&self, response: ReaderPostsResponse) -> StreamPage {
        let mut page = StreamPage {
            posts: Vec::new(),
            unreadable: Vec::new(),
            oldest: response.date_range.and_then(|range| range.after),
        };
        let mut reaches = |date: Option<WpGmtDateTime>| {
            let dates = page.oldest.into_iter().chain(date);
            page.oldest = dates.min_by_key(|date| date.0);
        };
        for post in response.unreadable_posts {
            if self.is_ordered_by_publish_date() {
                reaches(post.date);
            }
            page.unreadable.push((post.identity, post.error));
        }
        for post in response.posts {
            let sort_date = self.sort_date(&post);
            reaches(sort_date);
            let has_key = reader_saved_key_for_post(post.identity.clone()).is_some();
            match sort_date {
                Some(sort_date) if has_key => page.posts.push(StreamPost { post, sort_date }),
                Some(_) => page
                    .unreadable
                    .push((None, "The post has no IDs to keep it by.".to_string())),
                None => page.unreadable.push((
                    Some(post.identity),
                    "The post has no date to order it by.".to_string(),
                )),
            }
        }
        page
    }
}

/// For some sites' posts, the Liked stream sends the excerpt as the content, and says that the site
/// asks for the excerpt to be shown, whether it does or not. Both are removed, so that they don't
/// replace what another stream may have stored.
fn drop_excerpt_as_content(post: &mut ReaderPost) {
    if post.use_excerpt == Some(true) && post.content == post.excerpt {
        post.content = None;
        post.use_excerpt = None;
    }
}

/// A page of a stream.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct StreamPage {
    /// The posts that can be shown, in the order the server sent.
    pub(super) posts: Vec<StreamPost>,
    /// The posts that couldn't be read, or that have no date to order them by or no IDs to keep them
    /// by: each one's IDs, where they could be read, and why.
    pub(super) unreadable: Vec<(Option<ReaderPostSaveIdentity>, String)>,
    /// The oldest date the page is known to reach. It can be older than each of [`Self::posts`].
    pub(super) oldest: Option<WpGmtDateTime>,
}

impl StreamPage {
    /// The date of the oldest of [`Self::posts`].
    pub(super) fn oldest_post_date(&self) -> Option<WpGmtDateTime> {
        let dates = self.posts.iter().map(|post| post.sort_date);
        dates.min_by_key(|date| date.0)
    }

    /// Whether [`Self::posts`] has the post the cache keeps under `key`.
    pub(super) fn has_post(&self, key: &ReaderSavedKey) -> bool {
        self.posts.iter().any(|post| {
            reader_saved_key_for_post(post.post.identity.clone())
                .is_some_and(|other| other.normalized() == *key)
        })
    }
}

/// A post on a page, with the date its stream orders it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StreamPost {
    pub(super) post: ReaderPost,
    pub(super) sort_date: WpGmtDateTime,
}
