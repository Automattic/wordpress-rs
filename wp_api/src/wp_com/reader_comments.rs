//! A post's comments, writing one, and the user's subscription to them.
//!
//! A comment ID is only unique within its site: comment `10` on one site is a different comment
//! from comment `10` on another. A site ID and a comment ID together identify a comment.
//!
//! Listing a public site's comments works signed out. Everything else needs a signed-in user:
//! reading or changing the subscription, and writing a comment or a reply.

use crate::{
    comments::CommentId,
    date::{WpGmtDateTime, deserialize_optional_wp_gmt_date_time},
    impl_as_query_value_from_to_string,
    posts::PostId,
    url_query::{
        AppendUrlQueryPairs, FromUrlQueryPairs, QueryPairs, QueryPairsExtension, UrlQueryPairsMap,
    },
    users::UserId,
    wp_com::{WpComSiteId, me::WpComUserId},
};
use serde::{Deserialize, Deserializer, Serialize};
use wp_derive::WpDeriveParamsField;
use wp_serde_helper::{
    LenientVec, deserialize_non_empty_string_or_none, deserialize_optional_bool_or_int,
};

/// The order of a post's comments.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    uniffi::Enum,
    strum_macros::EnumString,
    strum_macros::Display,
)]
#[serde(rename_all = "UPPERCASE")]
#[strum(serialize_all = "UPPERCASE")]
pub enum ReaderCommentsOrder {
    /// Newest first. The API's default.
    Desc,
    /// Oldest first.
    Asc,
}

impl_as_query_value_from_to_string!(ReaderCommentsOrder);

/// The kinds of comment to return.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    uniffi::Enum,
    strum_macros::EnumString,
    strum_macros::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ReaderCommentsTypeFilter {
    /// Every kind. Unlike leaving the type out, this includes the Fediverse likes, reposts and
    /// quotes that some sites store as comments.
    Any,
    /// Only regular comments: no pingbacks or trackbacks.
    Comment,
    Trackback,
    Pingback,
    /// Trackbacks and pingbacks.
    Pings,
}

impl_as_query_value_from_to_string!(ReaderCommentsTypeFilter);

/// The moderation statuses of comment to return.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    uniffi::Enum,
    strum_macros::EnumString,
    strum_macros::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ReaderCommentsStatusFilter {
    /// The API's default, and the only status a user who can't edit the site's posts may ask for.
    Approved,
    Unapproved,
    Spam,
    Trash,
    All,
}

impl_as_query_value_from_to_string!(ReaderCommentsStatusFilter);

/// Query parameters for a post's comments.
///
/// To page through every comment, use `offset` or `page`: the last page is followed by an empty
/// one, and [`ReaderCommentsResponse::found`] gives the total. Each reply has its parent in
/// [`ReaderComment::parent_id`], so threads can be rebuilt from the flat list.
#[derive(Debug, Default, PartialEq, Eq, uniffi::Record, WpDeriveParamsField)]
#[supports_pagination(false)] // The response has no `Link` header to read the next page from.
pub struct ReaderCommentsParams {
    /// The number of comments per page: 20 by default, 100 at most (more is a 400
    /// `invalid_number`). With `hierarchical`, it counts only top-level comments.
    #[uniffi(default = None)]
    pub number: Option<u32>,
    /// The number of comments to skip. Ignored with `hierarchical`.
    #[uniffi(default = None)]
    pub offset: Option<u32>,
    /// The page to return, counting from 1. Takes precedence over `offset`.
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// The order of the comments. The API's default is [`ReaderCommentsOrder::Desc`].
    #[uniffi(default = None)]
    pub order: Option<ReaderCommentsOrder>,
    /// Return comments grouped by thread: each top-level comment is followed by all of its
    /// replies, at any depth. The list stays flat, and a page holds `number` top-level comments
    /// plus their replies.
    ///
    /// Only `page` works with it: `offset`, `before` and `after` are ignored. Asking for a page
    /// past the last one returns all the comments again, not an empty page. So stop at a page
    /// with fewer than `number` top-level comments, or once you have
    /// [`ReaderCommentsResponse::found`] comments.
    #[uniffi(default = None)]
    pub hierarchical: Option<bool>,
    /// Only return comments from this time or later. Ignored with `hierarchical`.
    #[uniffi(default = None)]
    pub after: Option<WpGmtDateTime>,
    /// Only return comments from this time or earlier. Ignored with `hierarchical`.
    #[uniffi(default = None)]
    pub before: Option<WpGmtDateTime>,
    /// The kinds of comment to return. [`ReaderCommentsResponse::found`] counts only those.
    #[uniffi(default = None)]
    #[field_name("type")]
    pub comment_type: Option<ReaderCommentsTypeFilter>,
    /// The moderation statuses to return. Anything other than approved comments is a 403
    /// `unauthorized` when signed out, or for a user who can't edit the site's posts.
    #[uniffi(default = None)]
    pub status: Option<ReaderCommentsStatusFilter>,
    /// Add [`ReaderCommentAuthor::wpcom_id`] and [`ReaderCommentAuthor::wpcom_login`] to each
    /// author with a WordPress.com account. On a WordPress.com site they're the same as the
    /// author's ID and login.
    #[uniffi(default = None)]
    pub author_wpcom_data: Option<bool>,
    /// Set to `wpcom` to read a Jetpack site's comments from WordPress.com's copy, as the apps and
    /// the web Reader do. Without it, a Jetpack site's comments come without
    /// [`ReaderComment::like_count`] and [`ReaderComment::i_like`]. It makes no difference for a
    /// WordPress.com site.
    #[uniffi(default = None)]
    pub force: Option<String>,
    /// Return only these fields of each comment, comma-separated, such as `ID,date,parent`.
    /// Include `ID`: a comment without it can't be parsed, and ends up in
    /// [`ReaderCommentsResponse::unreadable_comments`].
    #[uniffi(default = None)]
    pub fields: Option<String>,
}

/// A page of a post's comments.
///
/// It doesn't tell you whether the post accepts new comments: the response is the same either
/// way. Use the post's `comments_open` for that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawReaderCommentsResponse")]
pub struct ReaderCommentsResponse {
    /// The page's comments, except those in [`Self::unreadable_comments`].
    pub comments: Vec<ReaderComment>,
    /// The comments on the page that couldn't be parsed.
    #[uniffi(default = [])]
    pub unreadable_comments: Vec<ReaderUnreadableComment>,
    /// How many comments match the request across all pages, replies included, with
    /// `hierarchical` too.
    pub found: u64,
}

#[derive(Deserialize)]
struct RawReaderCommentsResponse {
    comments: LenientVec<ReaderComment>,
    found: u64,
}

impl From<RawReaderCommentsResponse> for ReaderCommentsResponse {
    fn from(raw: RawReaderCommentsResponse) -> Self {
        let comments = raw.comments;
        let unreadable_comments = comments
            .invalid
            .into_iter()
            .map(|comment| ReaderUnreadableComment {
                id: serde_json::from_str::<CommentIdOnly>(comment.json.get())
                    .ok()
                    .and_then(|comment| comment.id),
                error: comment.error.to_string(),
            })
            .collect();
        Self {
            comments: comments.valid,
            unreadable_comments,
            found: raw.found,
        }
    }
}

#[derive(Deserialize)]
struct CommentIdOnly {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_optional_id")]
    id: Option<CommentId>,
}

/// A comment that couldn't be parsed. The rest of its page is still returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderUnreadableComment {
    /// The comment's ID, or `None` if that couldn't be parsed either.
    #[uniffi(default = None)]
    pub id: Option<CommentId>,
    /// The parse error. Line and column numbers in it count from the start of the comment.
    pub error: String,
}

/// A comment on a post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawReaderComment")]
pub struct ReaderComment {
    /// The comment's ID, which is only unique within its site.
    pub id: CommentId,
    /// The post it's on.
    #[uniffi(default = None)]
    pub post_id: Option<PostId>,
    /// The comment it replies to, which can itself be a reply. `None` for a top-level comment.
    #[uniffi(default = None)]
    pub parent_id: Option<CommentId>,
    #[uniffi(default = None)]
    pub author: Option<ReaderCommentAuthor>,
    /// When it was posted.
    #[uniffi(default = None)]
    pub date: Option<WpGmtDateTime>,
    /// The comment's URL on the site.
    #[uniffi(default = None)]
    pub url: Option<String>,
    #[uniffi(default = None)]
    pub short_url: Option<String>,
    /// The comment as HTML, ready to display: paragraphs are marked up, and characters such as
    /// `’` are character references.
    #[uniffi(default = None)]
    pub content: Option<String>,
    /// The comment as the author typed it, before it was turned into [`Self::content`]. It can
    /// contain HTML the author typed.
    #[uniffi(default = None)]
    pub raw_content: Option<String>,
    #[uniffi(default = None)]
    pub status: Option<ReaderCommentStatus>,
    #[uniffi(default = None)]
    pub comment_type: Option<ReaderCommentType>,
    /// The number of likes. `None` for a Jetpack site's comment requested without `force=wpcom`.
    #[uniffi(default = None)]
    pub like_count: Option<u64>,
    /// Whether the signed-in user likes it: `false` when signed out. `None` for a Jetpack site's
    /// comment requested without `force=wpcom`, as [`Self::like_count`] is.
    #[uniffi(default = None)]
    pub i_like: Option<bool>,
    /// Whether the signed-in user has replied to it. When signed out, it says whether anyone
    /// without an account has.
    #[uniffi(default = None)]
    pub i_replied: Option<bool>,
    /// Whether the signed-in user can moderate it. `false` when signed out.
    #[uniffi(default = None)]
    pub can_moderate: Option<bool>,
}

/// Who wrote a [`ReaderComment`]. Text fields the API sends as empty strings are `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderCommentAuthor {
    /// The author's user ID on the comment's site. On a WordPress.com site that's their
    /// WordPress.com user ID; a Jetpack site queried without `force=wpcom` sends its own local ID.
    /// `None` for a comment from someone without an account and for a pingback, which the API
    /// sends as `0`.
    #[serde(rename = "ID", default, deserialize_with = "deserialize_optional_id")]
    #[uniffi(default = None)]
    pub id: Option<UserId>,
    /// The author's username. Only authors with an account have one.
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub login: Option<String>,
    /// The name to display. For a pingback, it's the title of the page that links to the post, as
    /// HTML, so it can contain character references such as `&laquo;`.
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub first_name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub last_name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub nice_name: Option<String>,
    /// The author's website, as they entered it. For a pingback, it's the page that links to the
    /// post.
    #[serde(
        rename = "URL",
        default,
        deserialize_with = "deserialize_non_empty_string_or_none"
    )]
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// The author's avatar. Often `None` for a pingback.
    #[serde(
        rename = "avatar_URL",
        default,
        deserialize_with = "deserialize_non_empty_string_or_none"
    )]
    #[uniffi(default = None)]
    pub avatar_url: Option<String>,
    /// The author's Gravatar profile.
    #[serde(rename = "profile_URL")]
    pub profile_url: String,
    /// The author's primary site. Only some authors with an account have one.
    #[serde(
        rename = "site_ID",
        default,
        deserialize_with = "deserialize_optional_id"
    )]
    #[uniffi(default = None)]
    pub site_id: Option<WpComSiteId>,
    /// Whether the author's primary site may be shown.
    #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
    #[uniffi(default = None)]
    pub site_visible: Option<bool>,
    /// The author's WordPress.com user ID. Only sent when asked for with `author_wpcom_data`,
    /// for an author with an account.
    #[serde(default, deserialize_with = "deserialize_optional_id")]
    #[uniffi(default = None)]
    pub wpcom_id: Option<WpComUserId>,
    /// The author's WordPress.com username. Sent with [`Self::wpcom_id`].
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    #[uniffi(default = None)]
    pub wpcom_login: Option<String>,
}

/// A comment's moderation status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReaderCommentStatus {
    Approved,
    /// Waiting for a moderator.
    Unapproved,
    Spam,
    Trash,
    /// A status this version doesn't know, as the API sent it.
    Other(String),
}

/// What kind of comment a [`ReaderComment`] is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReaderCommentType {
    /// What a reader wrote.
    Comment,
    /// A notice, sent by another site, that one of its pages links to the post.
    Pingback,
    Trackback,
    /// A kind this version doesn't know, as the API sent it.
    Other(String),
}

/// Every field a comment can arrive with, before the ones that are nested are flattened.
#[derive(Deserialize)]
struct RawReaderComment {
    #[serde(rename = "ID", deserialize_with = "deserialize_id")]
    id: CommentId,
    #[serde(default, deserialize_with = "deserialize_object_or_none")]
    post: Option<RawReference<PostId>>,
    /// `false` for a top-level comment.
    #[serde(default, deserialize_with = "deserialize_object_or_none")]
    parent: Option<RawReference<CommentId>>,
    #[serde(default, deserialize_with = "deserialize_object_or_none")]
    author: Option<ReaderCommentAuthor>,
    #[serde(default, deserialize_with = "deserialize_optional_wp_gmt_date_time")]
    date: Option<WpGmtDateTime>,
    #[serde(
        rename = "URL",
        default,
        deserialize_with = "deserialize_non_empty_string_or_none"
    )]
    url: Option<String>,
    #[serde(
        rename = "short_URL",
        default,
        deserialize_with = "deserialize_non_empty_string_or_none"
    )]
    short_url: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    raw_content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    status: Option<String>,
    #[serde(
        rename = "type",
        default,
        deserialize_with = "deserialize_non_empty_string_or_none"
    )]
    comment_type: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_count")]
    like_count: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
    i_like: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
    i_replied: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
    can_moderate: Option<bool>,
}

/// `post` and `parent`, of which only the ID is kept.
#[derive(Deserialize)]
#[serde(bound(deserialize = "T: FromId"))]
struct RawReference<T> {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_optional_id")]
    id: Option<T>,
}

impl From<RawReaderComment> for ReaderComment {
    fn from(raw: RawReaderComment) -> Self {
        Self {
            id: raw.id,
            post_id: raw.post.and_then(|post| post.id),
            parent_id: raw.parent.and_then(|parent| parent.id),
            author: raw.author,
            date: raw.date,
            url: raw.url,
            short_url: raw.short_url,
            content: raw.content,
            raw_content: raw.raw_content,
            status: raw.status.map(|status| match status.as_str() {
                "approved" => ReaderCommentStatus::Approved,
                "unapproved" => ReaderCommentStatus::Unapproved,
                "spam" => ReaderCommentStatus::Spam,
                "trash" => ReaderCommentStatus::Trash,
                _ => ReaderCommentStatus::Other(status),
            }),
            comment_type: raw.comment_type.map(|kind| match kind.as_str() {
                "comment" => ReaderCommentType::Comment,
                "pingback" => ReaderCommentType::Pingback,
                "trackback" => ReaderCommentType::Trackback,
                _ => ReaderCommentType::Other(kind),
            }),
            like_count: raw.like_count,
            i_like: raw.i_like,
            i_replied: raw.i_replied,
            can_moderate: raw.can_moderate,
        }
    }
}

/// Request body for a new comment, on a post or in reply to another comment.
///
/// The response is the new comment, as a [`ReaderComment`] in the same shape as in the comment
/// list. Its author is the signed-in user. A reply's `parent_id` is the comment it replies to,
/// and a top-level comment's is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderNewCommentParams {
    /// The comment's text. The response has it as typed in [`ReaderComment::raw_content`], and
    /// as HTML in [`ReaderComment::content`]. Empty text is a 400 `invalid_input`.
    pub content: String,
}

/// Whether the user is subscribed to a post's comments. Both reading the subscription and
/// turning its notifications on or off return it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderPostCommentsSubscription {
    /// Whether the user is subscribed to the post's comments.
    pub i_subscribe: bool,
    /// Whether new comments notify the user. It can be `false` while the user is subscribed.
    pub receives_notifications: bool,
}

/// Request body to subscribe to a post's comments.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderSubscribeToCommentsParams {
    /// `true` also turns on notifications for the subscription. Without it, a new subscription
    /// has notifications off.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub receive_notifications: Option<bool>,
}

/// Request body to turn the notifications of a subscription to a post's comments on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderCommentsNotificationsParams {
    /// Whether new comments should notify the user. The response calls this
    /// `receives_notifications`.
    pub receive_notifications: bool,
}

/// The response to subscribing to a post's comments or unsubscribing from them: the
/// subscription as it is now, like [`ReaderPostCommentsSubscription`], plus `success`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderPostCommentsSubscriptionResponse {
    /// Whether the user is subscribed to the post's comments now.
    pub i_subscribe: bool,
    /// Whether new comments notify the user now.
    pub receives_notifications: bool,
    /// Whether the change was made. An unsubscribe with nothing to remove is `true` too.
    pub success: bool,
}

/// An ID the API sends as a number or a string.
fn deserialize_id<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: FromId,
{
    deserialize_optional_id(deserializer)?
        .ok_or_else(|| serde::de::Error::custom("expected an ID that is a number above 0"))
}

/// An ID, as a number or as text. `0`, `false`, `""`, `null` and a negative number read as
/// `None`: the API sends `0` for the author of a comment who has no account. Anything else, such
/// as text that isn't a number or an ID too large for its type, is an error.
fn deserialize_optional_id<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: FromId,
{
    use serde::de::Error;
    use serde_json::Value;

    let id = match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::String(text)) if text.is_empty() => return Ok(None),
        Some(Value::Number(number)) if number.as_i64().is_some_and(|id| id < 0) => return Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| D::Error::custom("expected an ID, a whole number"))?,
        Some(Value::String(text)) => text
            .parse()
            .map_err(|_| D::Error::custom("expected an ID, text that is a whole number"))?,
        Some(_) => return Err(D::Error::custom("expected an ID")),
    };
    if id == 0 {
        return Ok(None);
    }
    T::from_id(id)
        .map(Some)
        .ok_or_else(|| D::Error::custom("the ID is too large for its type"))
}

/// The ID types a comment holds: comment, post and site user IDs are signed, and WordPress.com
/// user and site IDs aren't.
trait FromId: Sized {
    fn from_id(id: u64) -> Option<Self>;
}

impl FromId for CommentId {
    fn from_id(id: u64) -> Option<Self> {
        i64::try_from(id).ok().map(Self)
    }
}

impl FromId for PostId {
    fn from_id(id: u64) -> Option<Self> {
        i64::try_from(id).ok().map(Self)
    }
}

impl FromId for UserId {
    fn from_id(id: u64) -> Option<Self> {
        i64::try_from(id).ok().map(Self)
    }
}

impl FromId for WpComUserId {
    fn from_id(id: u64) -> Option<Self> {
        Some(Self(id))
    }
}

impl FromId for WpComSiteId {
    fn from_id(id: u64) -> Option<Self> {
        Some(Self(id))
    }
}

/// A count, as a number or as text, or `null` for none. Anything else, such as a negative number
/// or text that isn't a number, is an error.
fn deserialize_optional_count<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    use serde::de::Error;
    use serde_json::Value;

    match Option::<Value>::deserialize(deserializer)? {
        None => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| D::Error::custom("expected a count, a whole number of 0 or more")),
        Some(Value::String(text)) => text
            .parse()
            .map(Some)
            .map_err(|_| D::Error::custom("expected a count, text that is a whole number")),
        Some(_) => Err(D::Error::custom("expected a count")),
    }
}

/// An object, or `None` for `false`, which the API sends for a comment with no parent, and for
/// `null` or an empty list. Anything else is an error.
fn deserialize_object_or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    use serde::de::Error;
    use serde_json::Value;

    match Option::<Value>::deserialize(deserializer)? {
        Some(value @ Value::Object(_)) => serde_json::from_value(value)
            .map(Some)
            .map_err(D::Error::custom),
        None | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Array(list)) if list.is_empty() => Ok(None),
        Some(_) => Err(D::Error::custom(
            "expected an object, `false` or an empty list",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn page(json: &str) -> ReaderCommentsResponse {
        serde_json::from_str(json).expect("the page parses")
    }

    fn comment(value: serde_json::Value) -> ReaderComment {
        serde_json::from_value(value).expect("the comment parses")
    }

    /// A page recorded from WordPress.com with `author_wpcom_data`, with the authors and what
    /// they wrote replaced. It has one comment of each kind seen: a top-level comment, a reply,
    /// a comment from someone with no account, and a pingback.
    #[test]
    fn test_deserialize_comments() {
        let page = page(include_str!(
            "../../tests/wpcom/reader_comments/comments.json"
        ));

        assert_eq!(page.found, 825);
        assert!(page.unreadable_comments.is_empty());
        let [reply, top_level, guest, pingback] = &page.comments[..] else {
            panic!("Expected four comments");
        };

        assert_eq!(reply.id, CommentId(3002));
        assert_eq!(reply.post_id, Some(PostId(6014)));
        assert_eq!(reply.parent_id, Some(CommentId(3001)));
        assert_eq!(
            reply.date,
            Some("2026-05-26T21:16:31+00:00".parse().expect("a date")),
            "Sent with the site's offset, +01:00"
        );
        assert_eq!(
            reply.url.as_deref(),
            Some("https://example.blog/2026/04/28/example-post/#comment-3002")
        );
        assert_eq!(
            reply.content.as_deref(),
            Some("<p>Hadn&#8217;t thought of that. I like it!</p>\n")
        );
        assert_eq!(
            reply.raw_content.as_deref(),
            Some("Hadn't thought of that. I like it!")
        );
        assert_eq!(reply.status, Some(ReaderCommentStatus::Approved));
        assert_eq!(reply.comment_type, Some(ReaderCommentType::Comment));
        assert_eq!(reply.like_count, Some(1));
        assert_eq!(reply.i_like, Some(false));
        assert_eq!(reply.i_replied, Some(false));
        assert_eq!(reply.can_moderate, Some(false));
        let author = reply.author.as_ref().expect("an author");
        assert_eq!(author.id, Some(UserId(1001)));
        assert_eq!(author.login.as_deref(), Some("exampleuser1"));
        assert_eq!(author.name.as_deref(), Some("Example User One"));
        assert_eq!(author.site_id, Some(WpComSiteId(2001)));
        assert_eq!(author.site_visible, Some(true));
        assert_eq!(author.wpcom_id, Some(WpComUserId(1001)));
        assert_eq!(author.wpcom_login.as_deref(), Some("exampleuser1"));

        assert_eq!(top_level.id, CommentId(3001));
        assert_eq!(top_level.parent_id, None, "Sent as `false`");

        // Someone who commented without an account: no ID or login, but a name and a picture.
        let author = guest.author.as_ref().expect("an author");
        assert_eq!(author.id, None);
        assert_eq!(author.login, None);
        assert_eq!(author.name.as_deref(), Some("Example Guest"));
        assert!(author.avatar_url.is_some());
        assert_eq!(author.wpcom_id, None);

        assert_eq!(pingback.comment_type, Some(ReaderCommentType::Pingback));
        let author = pingback.author.as_ref().expect("an author");
        assert_eq!(author.id, None);
        assert_eq!(author.name.as_deref(), Some("An Example Page"));
        assert_eq!(author.url.as_deref(), Some("https://example.org/a-page/"));
        assert_eq!(author.avatar_url, None);
    }

    /// What the API sends for a post with no comments, and past the last page of a flat list.
    #[test]
    fn test_deserialize_no_comments() {
        let page = page(r#"{ "found": 0, "site_ID": 3584907, "comments": [] }"#);
        assert!(page.comments.is_empty());
        assert_eq!(page.found, 0);
    }

    /// A Jetpack site's comment, asked for without `force=wpcom`, has no likes.
    #[test]
    fn test_a_comment_without_likes() {
        let comment = comment(json!({
            "ID": 5,
            "post": { "ID": 9, "type": "post" },
            "parent": false,
            "status": "approved",
            "type": "comment",
            "i_replied": false,
        }));
        assert_eq!(comment.like_count, None);
        assert_eq!(comment.i_like, None);
        assert_eq!(comment.i_replied, Some(false));
    }

    /// With `fields`, a comment arrives with only the fields asked for.
    #[test]
    fn test_a_comment_with_few_fields() {
        let comment = comment(json!({ "ID": 5, "date": "2011-01-13T15:27:31+00:00" }));
        assert_eq!(comment.id, CommentId(5));
        assert!(comment.date.is_some());
        assert_eq!(comment.author, None);
        assert_eq!(comment.parent_id, None);
        assert_eq!(comment.status, None);
    }

    #[rstest]
    #[case::number(json!(451843), 451843)]
    #[case::string(json!("451843"), 451843)]
    fn test_a_comment_id(#[case] sent: serde_json::Value, #[case] expected: i64) {
        let comment =
            comment(json!({ "ID": sent, "parent": { "ID": sent }, "post": { "ID": sent } }));
        assert_eq!(comment.id, CommentId(expected));
        assert_eq!(comment.parent_id, Some(CommentId(expected)));
        assert_eq!(comment.post_id, Some(PostId(expected)));
    }

    #[rstest]
    #[case::left_out(json!({}))]
    #[case::zero(json!({ "ID": 0 }))]
    #[case::false_(json!({ "ID": false }))]
    #[case::negative(json!({ "ID": -4 }))]
    #[case::not_a_number(json!({ "ID": "four" }))]
    fn test_a_comment_without_an_id_is_an_error(#[case] comment: serde_json::Value) {
        assert!(serde_json::from_value::<ReaderComment>(comment).is_err());
    }

    #[rstest]
    #[case::false_(json!(false))]
    #[case::null(json!(null))]
    #[case::empty_list(json!([]))]
    #[case::zero(json!({ "ID": 0 }))]
    fn test_a_comment_without_a_parent(#[case] parent: serde_json::Value) {
        let comment = comment(json!({ "ID": 5, "parent": parent }));
        assert_eq!(comment.parent_id, None);
    }

    /// A malformed ID, parent or count fails the comment, so a reply with a bad parent can't pass
    /// for a top-level comment.
    #[rstest]
    #[case::parent_id_not_a_number(json!({ "ID": 5, "parent": { "ID": "four" } }))]
    #[case::parent_id_true(json!({ "ID": 5, "parent": { "ID": true } }))]
    #[case::parent_not_an_object(json!({ "ID": 5, "parent": "4" }))]
    #[case::parent_true(json!({ "ID": 5, "parent": true }))]
    #[case::post_id_a_fraction(json!({ "ID": 5, "post": { "ID": 1.5 } }))]
    #[case::author_id_too_large(json!({
        "ID": 5,
        "author": { "ID": 18_446_744_073_709_551_615u64, "profile_URL": "https://gravatar.com/example" }
    }))]
    #[case::like_count_not_a_number(json!({ "ID": 5, "like_count": "many" }))]
    #[case::like_count_negative(json!({ "ID": 5, "like_count": -1 }))]
    #[case::like_count_false(json!({ "ID": 5, "like_count": false }))]
    fn test_a_malformed_value_fails_the_comment(#[case] comment: serde_json::Value) {
        assert!(serde_json::from_value::<ReaderComment>(comment).is_err());
    }

    #[rstest]
    #[case("approved", ReaderCommentStatus::Approved)]
    #[case("unapproved", ReaderCommentStatus::Unapproved)]
    #[case("spam", ReaderCommentStatus::Spam)]
    #[case("trash", ReaderCommentStatus::Trash)]
    #[case("held", ReaderCommentStatus::Other("held".to_string()))]
    fn test_comment_status(#[case] sent: &str, #[case] expected: ReaderCommentStatus) {
        let comment = comment(json!({ "ID": 5, "status": sent }));
        assert_eq!(comment.status, Some(expected));
    }

    #[rstest]
    #[case("comment", ReaderCommentType::Comment)]
    #[case("pingback", ReaderCommentType::Pingback)]
    #[case("trackback", ReaderCommentType::Trackback)]
    #[case("like", ReaderCommentType::Other("like".to_string()))]
    fn test_comment_type(#[case] sent: &str, #[case] expected: ReaderCommentType) {
        let comment = comment(json!({ "ID": 5, "type": sent }));
        assert_eq!(comment.comment_type, Some(expected));
    }

    #[test]
    fn test_author_fields_that_vary_in_shape() {
        let comment = comment(json!({
            "ID": 5,
            "author": {
                "ID": "7",
                "login": "",
                "email": false,
                "name": "Example",
                "URL": "",
                "avatar_URL": "",
                "profile_URL": "https://gravatar.com/example",
                "ip_address": false,
                "site_ID": -1,
                "site_visible": 0,
                "wpcom_id": 7,
            },
            "like_count": "3",
            "i_like": 1,
        }));
        let author = comment.author.expect("an author");
        assert_eq!(author.id, Some(UserId(7)));
        assert_eq!(author.login, None);
        assert_eq!(author.url, None);
        assert_eq!(author.avatar_url, None);
        assert_eq!(author.site_id, None);
        assert_eq!(author.site_visible, Some(false));
        assert_eq!(author.wpcom_id, Some(WpComUserId(7)));
        assert_eq!(comment.like_count, Some(3));
        assert_eq!(comment.i_like, Some(true));
    }

    #[test]
    fn test_a_page_keeps_its_comments_when_one_cannot_be_read() {
        let page = page(
            r#"{
                "found": 4,
                "comments": [
                    { "ID": 1, "date": "2026-11-17T09:00:00+00:00" },
                    { "ID": 2, "date": "2026-11-16T16:45:34+91:00" },
                    { "content": "No ID" },
                    { "ID": 4, "parent": { "ID": 1 } }
                ]
            }"#,
        );

        let ids: Vec<_> = page.comments.iter().map(|comment| comment.id).collect();
        assert_eq!(ids, [CommentId(1), CommentId(4)]);
        assert_eq!(page.found, 4);
        let unreadable: Vec<_> = page.unreadable_comments.iter().map(|c| c.id).collect();
        assert_eq!(unreadable, [Some(CommentId(2)), None]);
        assert!(
            page.unreadable_comments[0]
                .error
                .starts_with("Invalid date format"),
            "{}",
            page.unreadable_comments[0].error
        );
    }

    #[test]
    fn test_a_page_that_is_not_one_is_an_error() {
        let result =
            serde_json::from_value::<ReaderCommentsResponse>(json!({ "comments": 7, "found": 1 }));
        assert!(result.is_err());
    }

    #[rstest]
    #[case(r#"{"i_subscribe":true,"receives_notifications":false,"meta":{"links":{"site":"https://public-api.wordpress.com/rest/v1.1/sites/3584907"}}}"#, true, false)]
    #[case(
        r#"{"i_subscribe":false,"receives_notifications":false,"meta":{"links":{}}}"#,
        false,
        false
    )]
    #[case(r#"{"i_subscribe":true,"receives_notifications":true}"#, true, true)]
    fn test_deserialize_post_comments_subscription(
        #[case] json: &str,
        #[case] i_subscribe: bool,
        #[case] receives_notifications: bool,
    ) {
        let subscription: ReaderPostCommentsSubscription =
            serde_json::from_str(json).expect("it parses");
        assert_eq!(subscription.i_subscribe, i_subscribe);
        assert_eq!(subscription.receives_notifications, receives_notifications);
    }

    /// The answer to a new comment on a post, recorded from WordPress.com, with the author, the
    /// site and what was written replaced. The author is the user, on a site of their own, so it
    /// keeps the types the API sent for them: `email` and `ip_address` are strings, where a list
    /// of comments sends `false`.
    #[test]
    fn test_deserialize_new_comment() {
        let comment: ReaderComment = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_comments/new_comment.json"
        ))
        .expect("the comment parses");

        assert_eq!(comment.id, CommentId(3001));
        assert_eq!(comment.post_id, Some(PostId(3)));
        assert_eq!(comment.parent_id, None, "Sent as `false`");
        assert_eq!(
            comment.date,
            Some("2026-11-19T07:06:59+00:00".parse().expect("a date"))
        );
        assert_eq!(
            comment.content.as_deref(),
            Some("<p>An example comment.</p>\n")
        );
        assert_eq!(comment.raw_content.as_deref(), Some("An example comment."));
        assert_eq!(comment.status, Some(ReaderCommentStatus::Approved));
        assert_eq!(comment.comment_type, Some(ReaderCommentType::Comment));
        assert_eq!(comment.like_count, Some(0));
        assert_eq!(comment.i_like, Some(false));
        assert_eq!(comment.can_moderate, Some(true));
        let author = comment.author.expect("an author");
        assert_eq!(author.id, Some(UserId(1001)));
        assert_eq!(author.login.as_deref(), Some("exampleuser1"));
        assert_eq!(author.site_id, Some(WpComSiteId(2001)));
    }

    /// The answer to a reply to that comment. Its `parent` is the comment it was sent to.
    #[test]
    fn test_deserialize_new_reply() {
        let reply: ReaderComment = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_comments/new_reply.json"
        ))
        .expect("the reply parses");

        assert_eq!(reply.id, CommentId(3002));
        assert_eq!(reply.post_id, Some(PostId(3)));
        assert_eq!(reply.parent_id, Some(CommentId(3001)));
        assert_eq!(reply.raw_content.as_deref(), Some("An example reply."));
        assert_eq!(
            reply.url.as_deref(),
            Some(
                "https://example.wordpress.com/2026/11/06/example-post/comment-page-1/#comment-3002"
            )
        );
    }

    #[test]
    fn test_the_body_for_a_new_comment() {
        let params = ReaderNewCommentParams {
            content: "A <em>fine</em> post.".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&params).expect("the body serializes"),
            json!({ "content": "A <em>fine</em> post." })
        );
    }

    /// What the API sent for a subscribe and for an unsubscribe. A second unsubscribe, with
    /// nothing to remove, answered the same as the first.
    #[rstest]
    #[case::subscribed(
        r#"{"success":true,"i_subscribe":true,"receives_notifications":false,"meta":{"links":{"site":"https://public-api.wordpress.com/rest/v1.1/sites/100000001"}}}"#,
        true
    )]
    #[case::unsubscribed(
        r#"{"success":true,"i_subscribe":false,"receives_notifications":false,"meta":{"links":{"site":"https://public-api.wordpress.com/rest/v1.1/sites/100000001"}}}"#,
        false
    )]
    fn test_deserialize_post_comments_subscription_response(
        #[case] json: &str,
        #[case] i_subscribe: bool,
    ) {
        let answer: ReaderPostCommentsSubscriptionResponse =
            serde_json::from_str(json).expect("it parses");
        assert_eq!(
            answer,
            ReaderPostCommentsSubscriptionResponse {
                i_subscribe,
                receives_notifications: false,
                success: true,
            }
        );
    }

    /// Turning notifications on answers with the subscription, and no `success`.
    #[test]
    fn test_deserialize_notifications_turned_on() {
        let answer: ReaderPostCommentsSubscription = serde_json::from_str(
            r#"{"i_subscribe":true,"receives_notifications":true,"meta":{"links":{"site":"https://public-api.wordpress.com/rest/v1.1/sites/100000001"}}}"#,
        )
        .expect("it parses");
        assert!(answer.i_subscribe);
        assert!(answer.receives_notifications);
    }

    #[test]
    fn test_the_bodies_for_a_comments_subscription() {
        // With nothing set it's an empty object.
        assert_eq!(
            serde_json::to_value(ReaderSubscribeToCommentsParams::default())
                .expect("the body serializes"),
            json!({})
        );
        assert_eq!(
            serde_json::to_value(ReaderSubscribeToCommentsParams {
                receive_notifications: Some(true),
            })
            .expect("the body serializes"),
            json!({ "receive_notifications": true })
        );
        assert_eq!(
            serde_json::to_value(ReaderCommentsNotificationsParams {
                receive_notifications: false,
            })
            .expect("the body serializes"),
            json!({ "receive_notifications": false })
        );
    }

    /// The API reads `order` in upper case only: `asc` is ignored.
    #[rstest]
    #[case(ReaderCommentsOrder::Asc, "ASC")]
    #[case(ReaderCommentsOrder::Desc, "DESC")]
    fn test_order_is_sent_in_upper_case(#[case] order: ReaderCommentsOrder, #[case] sent: &str) {
        assert_eq!(order.to_string(), sent);
        assert_eq!(
            sent.parse::<ReaderCommentsOrder>().expect("an order"),
            order
        );
    }
}
