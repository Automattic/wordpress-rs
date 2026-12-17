//! The users who liked a post or a comment, and liking and unliking one.
//!
//! Both lists answer without a token for a public site. For a private site they're then a 403
//! `unauthorized`. Liking and unliking act for the user, so they need a token.

use crate::{
    date::{WpGmtDateTime, deserialize_optional_wp_gmt_date_time},
    posts::PostId,
    url_query::{AppendUrlQueryPairs, QueryPairs, QueryPairsExtension},
    wp_com::{WpComSiteId, me::WpComUserId},
};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use wp_serde_helper::deserialize_non_empty_string_or_none;

/// Query parameters for the users who liked something. For the next page, use
/// [`ReaderLikesResponse::next_page_params`].
#[derive(Debug, Default, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReaderLikesParams {
    /// The number of likes to return: 20 by default, and 90 at most, whatever is asked for.
    #[uniffi(default = None)]
    pub number: Option<u32>,
    /// Only return likes from before this time, to the second.
    #[uniffi(default = None)]
    pub before: Option<WpGmtDateTime>,
    /// Users whose likes to leave out. [`ReaderLikesResponse::found`] still counts them.
    #[uniffi(default = [])]
    pub exclude: Vec<WpComUserId>,
}

impl AppendUrlQueryPairs for ReaderLikesParams {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        query_pairs_mut
            .append_option_query_value_pair("number", self.number.as_ref())
            .append_option_query_value_pair("before", self.before.as_ref());
        // One `exclude[]` for each user: of a comma-separated list, the API only leaves out the
        // first.
        for user in &self.exclude {
            query_pairs_mut.append_query_value_pair("exclude[]", user);
        }
    }
}

/// A page of the users who liked something, newest like first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderLikesResponse {
    /// The page's likes.
    pub likes: Vec<ReaderLike>,
    /// How many likes there are in all, on every page.
    pub found: u64,
    /// Whether the user is one of them. `false` signed out.
    pub i_like: bool,
}

impl ReaderLikesResponse {
    /// The parameters for the page after this one, where `params` asked for this one. `None` when
    /// this is the last page: it has fewer likes than were asked for, or its last like has no date
    /// to page from.
    ///
    /// The list pages by the date of the last like. `before` leaves out every like in the second
    /// it names, so the next page asks for likes before the second after the last one. It leaves
    /// out every user `params` leaves out, and the users whose likes in that second are on this
    /// page, so a like that shares a second with the last like of a page is neither skipped nor
    /// listed again, however many pages that second spans.
    ///
    /// `exclude` keeps every user it gains, so it grows by at least one user per page.
    pub fn next_page_params(&self, params: &ReaderLikesParams) -> Option<ReaderLikesParams> {
        // The API returns 20 unless more than 0 is asked for, and 90 at most.
        let page_size = params
            .number
            .filter(|number| *number > 0)
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .min(MAX_PAGE_SIZE);
        if (self.likes.len() as u64) < u64::from(page_size) {
            return None;
        }
        let last = self.likes.last()?.date_liked?;
        let exclude = params
            .exclude
            .iter()
            .copied()
            .chain(
                self.likes
                    .iter()
                    .filter(|like| like.date_liked == Some(last))
                    .map(|like| like.user.id),
            )
            .collect();
        Some(ReaderLikesParams {
            number: params.number,
            before: Some(WpGmtDateTime(last.0 + Duration::seconds(1))),
            exclude,
        })
    }
}

/// The parameters for the page after `response`, where `params` asked for `response`, or `None`
/// when it's the last page. It's [`ReaderLikesResponse::next_page_params`], for Swift and Kotlin,
/// which can't call a method of a record.
#[uniffi::export]
pub fn reader_likes_next_page_params(
    response: &ReaderLikesResponse,
    params: &ReaderLikesParams,
) -> Option<ReaderLikesParams> {
    response.next_page_params(params)
}

/// How many likes the API returns in a page when `number` isn't given.
const DEFAULT_PAGE_SIZE: u32 = 20;

/// The most likes the API returns in a page.
const MAX_PAGE_SIZE: u32 = 90;

/// A like: the user who liked, when, and the details a list of likes adds about the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderLike {
    /// The user who liked it.
    #[serde(flatten)]
    pub user: ReaderLiker,
    /// When the user liked it. `None` for WordPress's zero date.
    #[serde(deserialize_with = "deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub date_liked: Option<WpGmtDateTime>,
    /// What the user says about themselves. `None` when it's empty.
    #[serde(deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub bio: Option<String>,
    /// The address of the user's main site. `None` unless [`ReaderLiker::site_visible`] is true.
    #[serde(deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub primary_blog: Option<String>,
    /// The user's preferred site. Some users have none.
    #[uniffi(default = None)]
    pub preferred_blog: Option<ReaderLikePreferredBlog>,
}

/// A user who liked something: [`ReaderLike::user`], and the user in the answer to liking or
/// unliking a post. `email` and `ip_address` are always `false`, and aren't kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderLiker {
    /// The user's ID.
    #[serde(rename = "ID")]
    pub id: WpComUserId,
    /// The user's username.
    pub login: String,
    /// The name to show for the user. Can carry character references such as `&amp;`. Decode it
    /// with `decode_html_entities` to show it as text.
    pub name: String,
    /// `None` when it's empty. Can carry character references such as `&amp;`. Decode it with
    /// `decode_html_entities` to show it as text.
    #[serde(deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub first_name: Option<String>,
    /// `None` when it's empty. Can carry character references such as `&amp;`. Decode it with
    /// `decode_html_entities` to show it as text.
    #[serde(deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub last_name: Option<String>,
    pub nice_name: String,
    /// The user's website, as they gave it. `None` when it's empty.
    #[serde(
        rename = "URL",
        deserialize_with = "deserialize_non_empty_string_or_none"
    )]
    #[uniffi(default = None)]
    pub url: Option<String>,
    #[serde(rename = "avatar_URL")]
    pub avatar_url: String,
    /// Whether [`Self::avatar_url`] is the placeholder for a user who has set no picture.
    pub default_avatar: bool,
    /// The user's Gravatar profile.
    #[serde(rename = "profile_URL")]
    pub profile_url: String,
    /// The user's main site. Some users have none.
    #[serde(rename = "site_ID", default)]
    #[uniffi(default = None)]
    pub site_id: Option<WpComSiteId>,
    /// Whether the user's main site can be shown. `None` for a user without one.
    #[serde(default)]
    #[uniffi(default = None)]
    pub site_visible: Option<bool>,
}

/// A user's preferred site, as a like carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawPreferredBlog")]
pub struct ReaderLikePreferredBlog {
    /// `None` for a site that isn't on WordPress.com, for a private site the signed-in user isn't a
    /// member of, and for a Jetpack site without the JSON API module.
    #[uniffi(default = None)]
    pub id: Option<WpComSiteId>,
    /// `None` for a site that isn't on WordPress.com, and for a private site the signed-in user
    /// isn't a member of.
    #[uniffi(default = None)]
    pub name: Option<String>,
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// The site's icon. `None` for a site that isn't on WordPress.com, for a private site the
    /// signed-in user isn't a member of, and for one without an icon.
    #[uniffi(default = None)]
    pub icon_url: Option<String>,
}

#[derive(Deserialize)]
struct RawPreferredBlog {
    id: Option<WpComSiteId>,
    name: Option<String>,
    url: Option<String>,
    icon: Option<RawIcon>,
}

#[derive(Deserialize)]
struct RawIcon {
    img: String,
}

impl From<RawPreferredBlog> for ReaderLikePreferredBlog {
    fn from(raw: RawPreferredBlog) -> Self {
        Self {
            id: raw.id,
            name: raw.name,
            url: raw.url,
            icon_url: raw.icon.map(|icon| icon.img),
        }
    }
}

/// The answer to liking or unliking a post. Both answer in the same shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderPostLikeResponse {
    /// Whether the like or unlike went through. `false`, in a 200, for an unlike of a post the
    /// user doesn't like, and for some likes WordPress.com refuses.
    pub success: bool,
    /// Whether the user likes the post now.
    pub i_like: bool,
    /// How many likes the post has now.
    pub like_count: u64,
    #[serde(rename = "site_ID")]
    pub site_id: WpComSiteId,
    #[serde(rename = "post_ID")]
    pub post_id: PostId,
    /// The signed-in user.
    pub liker: ReaderLiker,
}

/// The current user's like state and the total number of likes on a comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderCommentLikeState {
    pub i_like: bool,
    pub like_count: u64,
}

/// The answer to liking or unliking a comment. Both answer in the same shape. Unlike a post's, it
/// has no IDs and no user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderCommentLikeResponse {
    /// Whether the like or unlike went through. `false`, in a 200, for an unlike of a comment the
    /// user doesn't like, and for some likes WordPress.com refuses.
    pub success: bool,
    /// Whether the user likes the comment now.
    pub i_like: bool,
    /// How many likes the comment has now.
    pub like_count: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn page(json: &str) -> ReaderLikesResponse {
        serde_json::from_str(json).expect("the page parses")
    }

    /// A like as the API sends it, for a user without a site.
    fn like(id: u64, date_liked: &str) -> serde_json::Value {
        json!({
            "ID": id,
            "login": format!("user{id}"),
            "email": false,
            "name": format!("User {id}"),
            "first_name": "",
            "last_name": "",
            "nice_name": format!("user{id}"),
            "URL": "",
            "avatar_URL": "https://example.com/avatar.png",
            "profile_URL": format!("https://gravatar.com/user{id}"),
            "ip_address": false,
            "default_avatar": true,
            "date_liked": date_liked,
            "bio": "",
            "primary_blog": "",
            "preferred_blog": null,
        })
    }

    fn page_of(likes: Vec<serde_json::Value>) -> ReaderLikesResponse {
        serde_json::from_value(json!({ "found": 1000, "i_like": false, "likes": likes }))
            .expect("the page parses")
    }

    fn date(text: &str) -> WpGmtDateTime {
        text.parse().expect("a valid date")
    }

    fn with_number(number: u32) -> ReaderLikesParams {
        ReaderLikesParams {
            number: Some(number),
            ..Default::default()
        }
    }

    /// The page the API returns for `params`, out of `likes` given as (user, date liked): newest
    /// first, then by user ID, before `before`, without the users in `exclude`, and as many as the
    /// endpoint allows.
    fn api_page(likes: &[(u64, &str)], params: &ReaderLikesParams) -> ReaderLikesResponse {
        let mut matching: Vec<_> = likes
            .iter()
            .filter(|(user, added)| {
                params.before.is_none_or(|before| date(added).0 < before.0)
                    && !params.exclude.contains(&WpComUserId(*user))
            })
            .collect();
        matching.sort_by(|(a_user, a_added), (b_user, b_added)| {
            date(b_added)
                .0
                .cmp(&date(a_added).0)
                .then(a_user.cmp(b_user))
        });
        let limit = match params.number {
            Some(number) if number > 0 => number.min(90),
            _ => 20,
        };
        page_of(
            matching
                .into_iter()
                .take(limit as usize)
                .map(|(user, added)| like(*user, added))
                .collect(),
        )
    }

    /// A page recorded from WordPress.com, with the users replaced. It keeps the three kinds of
    /// user seen: with a site, with a site that isn't shown, and with none.
    #[test]
    fn test_deserialize_post_likes() {
        let page = page(include_str!(
            "../../tests/wpcom/reader_likes/post_likes.json"
        ));

        assert_eq!(page.found, 1768);
        assert!(!page.i_like);
        let [with_site, hidden_site, no_site] = &page.likes[..] else {
            panic!("Expected three likes");
        };

        assert_eq!(with_site.user.id, WpComUserId(1001));
        // Sent as `2015-10-02 23:40:29`, without an offset, and read as UTC.
        assert_eq!(
            with_site.date_liked,
            Some(date("2015-10-02T23:40:29+00:00"))
        );
        assert_eq!(with_site.user.login, "exampleuser1");
        assert_eq!(with_site.user.name, "Example User One");
        assert!(!with_site.user.default_avatar);
        assert_eq!(with_site.user.site_id, Some(WpComSiteId(2001)));
        assert_eq!(with_site.user.site_visible, Some(true));
        assert_eq!(
            with_site.primary_blog.as_deref(),
            Some("http://exampleuser1.wordpress.com")
        );
        assert_eq!(
            with_site.preferred_blog,
            Some(ReaderLikePreferredBlog {
                id: Some(WpComSiteId(2001)),
                name: Some("Example Site One".to_string()),
                url: Some("http://exampleuser1.wordpress.com".to_string()),
                icon_url: Some("https://exampleuser1.wordpress.com/icon.png".to_string()),
            })
        );

        assert_eq!(hidden_site.user.site_id, Some(WpComSiteId(2002)));
        assert_eq!(hidden_site.user.site_visible, Some(false));
        assert_eq!(hidden_site.primary_blog, None, "Sent as an empty string");
        assert_eq!(hidden_site.user.first_name, None, "Sent as an empty string");
        let preferred = hidden_site.preferred_blog.as_ref().expect("a blog");
        assert_eq!((preferred.id, &preferred.name), (None, &None));
        assert_eq!(preferred.icon_url, None);

        assert_eq!(no_site.user.site_id, None);
        assert_eq!(no_site.user.site_visible, None);
        assert_eq!(no_site.preferred_blog, None);
        assert!(no_site.user.default_avatar);
    }

    /// A comment's likes, recorded from WordPress.com, with the user replaced. They arrive in the
    /// same shape as a post's.
    #[test]
    fn test_deserialize_comment_likes() {
        let page = page(include_str!(
            "../../tests/wpcom/reader_likes/comment_likes.json"
        ));

        assert_eq!(page.found, 6);
        assert!(!page.i_like);
        assert_eq!(page.likes.len(), 1);
        assert_eq!(page.likes[0].user.id, WpComUserId(1001));
        assert_eq!(
            page.likes[0].date_liked,
            Some(date("2026-04-30T16:24:55+00:00"))
        );
    }

    /// What the API sends for something nobody has liked, and past the last page.
    #[test]
    fn test_deserialize_no_likes() {
        let page = page(r#"{ "found": 0, "i_like": false, "likes": [], "meta": { "links": {} } }"#);
        assert!(page.likes.is_empty());
        assert_eq!(page.found, 0);
        assert_eq!(page.next_page_params(&ReaderLikesParams::default()), None);
    }

    #[test]
    fn test_next_page_params() {
        let page = page_of(vec![
            like(1, "2026-11-01 10:00:02"),
            like(2, "2026-11-01 10:00:01"),
            like(3, "2026-11-01 10:00:00"),
        ]);

        assert_eq!(
            page.next_page_params(&with_number(3)),
            Some(ReaderLikesParams {
                number: Some(3),
                before: Some(date("2026-11-01T10:00:01+00:00")),
                exclude: vec![WpComUserId(3)],
            })
        );
    }

    /// Two likes in the last like's second: the next page asks for that second again, without
    /// the ones this page has, so a third like in it isn't skipped.
    #[test]
    fn test_next_page_params_when_likes_share_the_last_second() {
        let page = page_of(vec![
            like(1, "2026-11-01 10:00:05"),
            like(2, "2026-11-01 10:00:00"),
            like(3, "2026-11-01 10:00:00"),
        ]);

        let next = page.next_page_params(&with_number(3)).expect("a next page");
        assert_eq!(next.before, Some(date("2026-11-01T10:00:01+00:00")));
        assert_eq!(next.exclude, [WpComUserId(2), WpComUserId(3)]);
    }

    #[rstest]
    // A page with fewer likes than were asked for is the last.
    #[case::short_page(2, Some(3), false)]
    #[case::full_page(3, Some(3), true)]
    // The API returns 90 at most, so 90 of 200 asked for is a full page.
    #[case::full_page_of_the_most(90, Some(200), true)]
    #[case::short_page_of_the_most(89, Some(200), false)]
    #[case::empty_page(0, Some(20), false)]
    // The API returns 20 when no number, or one that isn't more than 0, is asked for.
    #[case::full_default_page(20, None, true)]
    #[case::short_default_page(19, None, false)]
    #[case::full_page_for_zero(20, Some(0), true)]
    fn test_next_page_params_at_the_end(
        #[case] likes: u64,
        #[case] number: Option<u32>,
        #[case] has_next: bool,
    ) {
        let page = page_of(
            (0..likes)
                .map(|id| like(id + 1, "2026-11-01 10:00:00"))
                .collect(),
        );
        let params = ReaderLikesParams {
            number,
            ..Default::default()
        };
        assert_eq!(page.next_page_params(&params).is_some(), has_next);
    }

    #[test]
    fn test_no_next_page_when_the_last_like_has_no_date() {
        let page = page_of(vec![like(1, "0000-00-00 00:00:00")]);
        assert_eq!(page.likes[0].date_liked, None);
        assert_eq!(page.next_page_params(&with_number(1)), None);
    }

    /// The users the caller left out stay left out on the next page.
    #[test]
    fn test_next_page_params_keeps_the_excluded_users() {
        let page = page_of(vec![
            like(1, "2026-11-01 10:00:02"),
            like(2, "2026-11-01 10:00:01"),
        ]);
        let params = ReaderLikesParams {
            number: Some(2),
            exclude: vec![WpComUserId(99)],
            ..Default::default()
        };

        let next = page.next_page_params(&params).expect("a next page");
        assert_eq!(next.number, Some(2));
        assert_eq!(next.exclude, [WpComUserId(99), WpComUserId(2)]);
    }

    /// Walking every page lists each like once, in the API's order, including likes that share a
    /// second across more than one page.
    #[rstest]
    #[case::two_in_a_second_one_per_page(1, &[(1, "2026-11-01 10:00:00"), (2, "2026-11-01 10:00:00")])]
    #[case::three_in_a_second_two_per_page(
        2,
        &[(1, "2026-11-01 10:00:01"), (2, "2026-11-01 10:00:00"), (3, "2026-11-01 10:00:00"), (4, "2026-11-01 10:00:00")]
    )]
    #[case::a_second_spanning_three_pages(
        2,
        &[
            (1, "2026-11-01 10:00:02"),
            (2, "2026-11-01 10:00:01"),
            (3, "2026-11-01 10:00:01"),
            (4, "2026-11-01 10:00:01"),
            (5, "2026-11-01 10:00:01"),
            (6, "2026-11-01 10:00:01"),
            (7, "2026-11-01 10:00:00"),
        ]
    )]
    fn test_walking_every_page(#[case] number: u32, #[case] likes: &[(u64, &str)]) {
        let mut params = with_number(number);
        let mut users = Vec::new();
        for _ in 0..likes.len() + 1 {
            let page = api_page(likes, &params);
            users.extend(page.likes.iter().map(|like| like.user.id.0));
            match page.next_page_params(&params) {
                Some(next) => params = next,
                None => break,
            }
        }

        let expected: Vec<_> = likes.iter().map(|(user, _)| *user).collect();
        assert_eq!(users, expected);
    }

    /// The answer to unliking a post the user doesn't like, recorded from WordPress.com, with the
    /// user and the site replaced. It's a 200 that says nothing changed.
    #[test]
    fn test_deserialize_unlike_post() {
        let answer: ReaderPostLikeResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_likes/unlike_post.json"
        ))
        .expect("the answer parses");

        assert!(!answer.success);
        assert!(!answer.i_like);
        assert_eq!(answer.like_count, 0);
        assert_eq!(answer.site_id, WpComSiteId(100000001));
        assert_eq!(answer.post_id, PostId(3));
        assert_eq!(answer.liker.id, WpComUserId(1001));
        assert_eq!(answer.liker.login, "exampleuser1");
        assert_eq!(answer.liker.site_id, Some(WpComSiteId(2001)));
    }

    #[test]
    fn test_deserialize_comment_like_state() {
        let state: ReaderCommentLikeState =
            serde_json::from_str(r#"{ "i_like": true, "like_count": 3 }"#).unwrap();

        assert!(state.i_like);
        assert_eq!(state.like_count, 3);
    }

    /// The answer to unliking a comment the user doesn't like, recorded from WordPress.com, with
    /// the site replaced. It's a 200 that says nothing changed.
    #[test]
    fn test_deserialize_unlike_comment() {
        let answer: ReaderCommentLikeResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_likes/unlike_comment.json"
        ))
        .expect("the answer parses");

        assert_eq!(
            answer,
            ReaderCommentLikeResponse {
                success: false,
                i_like: false,
                like_count: 0,
            }
        );
    }
}
