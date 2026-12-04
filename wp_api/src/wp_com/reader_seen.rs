//! Seen status: whether the user has seen a post in the stream of sites they follow.
//!
//! A post has a seen status when the stream sends `is_seen` for it, as the Following stream does.
//! A post from a WordPress.com or Jetpack site is marked by its site and post IDs, and a post from
//! an RSS feed by its feed and feed item IDs.
//! [`ReaderPostSaveIdentity::is_feed_item`](crate::wp_com::reader_saved::ReaderPostSaveIdentity::is_feed_item)
//! tells which. That includes a feed item with no post ID (`0`), which the API sends with
//! `is_external: false`.

use crate::{
    posts::PostId,
    wp_com::{
        WpComSiteId,
        reader_saved::{ReaderFeedId, ReaderFeedItemId},
    },
};
use serde::{Deserialize, Serialize};

/// The app that marks a post, which the server records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReaderSeenSource {
    #[serde(rename = "reader-android")]
    Android,
    #[serde(rename = "reader-ios")]
    Ios,
    #[serde(rename = "reader-web")]
    Web,
}

/// Request body to mark posts of a WordPress.com or Jetpack site as seen, or as unseen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderSeenSitePostsParams {
    /// The site the posts are on.
    pub blog_id: WpComSiteId,
    /// At least one. An empty list is refused with `rest_invalid_param`.
    pub post_ids: Vec<PostId>,
    /// The app marking the posts, which the server records.
    pub source: ReaderSeenSource,
}

/// Request body to mark posts of an RSS feed as seen, or as unseen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderSeenFeedItemsParams {
    /// The feed the posts are in.
    pub feed_id: ReaderFeedId,
    /// At least one.
    pub feed_item_ids: Vec<ReaderFeedItemId>,
    /// The app marking the posts, which the server records.
    pub source: ReaderSeenSource,
}

/// The response to marking posts as seen or unseen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderSeenResponse {
    /// Whether the posts were marked. Also `true` for posts already in that state. Marking as seen
    /// is `false` for posts of a site or feed the user neither follows nor belongs to, unless it's
    /// a P2.
    pub status: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_the_body_for_a_sites_posts() {
        let params = ReaderSeenSitePostsParams {
            blog_id: WpComSiteId(123),
            post_ids: vec![PostId(4), PostId(5)],
            source: ReaderSeenSource::Ios,
        };
        assert_eq!(
            serde_json::to_value(&params).expect("the body serializes"),
            json!({ "blog_id": 123, "post_ids": [4, 5], "source": "reader-ios" })
        );
    }

    #[test]
    fn test_the_body_for_a_feeds_items() {
        let params = ReaderSeenFeedItemsParams {
            feed_id: ReaderFeedId(123),
            feed_item_ids: vec![ReaderFeedItemId(4)],
            source: ReaderSeenSource::Android,
        };
        assert_eq!(
            serde_json::to_value(&params).expect("the body serializes"),
            json!({ "feed_id": 123, "feed_item_ids": [4], "source": "reader-android" })
        );
    }

    #[test]
    fn test_the_answer() {
        // Marking a site's posts as seen sends a message as well.
        let seen: ReaderSeenResponse = serde_json::from_value(
            json!({ "status": true, "message": "Feed items marked as seen." }),
        )
        .expect("the answer to marking as seen");
        let unseen: ReaderSeenResponse = serde_json::from_value(json!({ "status": true }))
            .expect("the answer to marking as unseen");
        assert!(seen.status && unseen.status);
    }
}
