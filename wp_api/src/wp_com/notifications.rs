//! The user's WordPress.com notifications: listing them, fetching one, and marking them read,
//! unread and seen.
//!
//! A notification (the API calls it a note) is made of text blocks: a subject, an optional
//! header, and a body. Each block's ranges and media point into its text, counting positions in
//! UTF-16 units, and ranges can nest and can be empty.
//!
//! The API has many note types and adds more. So each kind of thing a note holds, such as its
//! type or a range's type, has a case for each name the library knows, and `Other` for the rest.
//! `Other` keeps the name as the API sent it.
//!
//! A note that can't be parsed doesn't fail its page: it's listed in the page's
//! `unparsable_notes`.
//!
//! The server keeps a seen time for the account, which apps set to the time of the newest note
//! the user has seen.
//! The notifications bell, the icon that shows there are new notes, is lit while a note is newer
//! than the seen time. Each page of notes comes with it as `last_seen_time`.
//!
//! Every request needs a token.

use crate::{
    comments::CommentId,
    date::WpGmtDateTime,
    posts::PostId,
    url_query::{AppendUrlQueryPairs, AsQueryValue, QueryPairs, QueryPairsExtension},
    wp_com::{WpComSiteId, language::WPComLanguage, me::WpComUserId},
    wp_content_u64_id,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::HashMap;
use wp_serde_helper::LenientVec;

wp_content_u64_id!(NotificationId);

/// Defines a kind the API sends as a name: a case for each name the library knows, and
/// `Other` for the rest. It reads from and writes to the name.
macro_rules! notification_kind {
    (
        $(#[$enum_meta:meta])*
        $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident => $raw:literal, )*
        }
    ) => {
        $(#[$enum_meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
        pub enum $name {
            $( $(#[$variant_meta])* $variant, )*
            /// A name without a case of its own, as the API sent it.
            Other(String),
        }

        impl $name {
            /// Returns the name the API uses for this kind.
            pub fn as_str(&self) -> &str {
                match self {
                    $( Self::$variant => $raw, )*
                    Self::Other(raw) => raw,
                }
            }
        }

        impl From<String> for $name {
            fn from(raw: String) -> Self {
                match raw.as_str() {
                    $( $raw => Self::$variant, )*
                    _ => Self::Other(raw),
                }
            }
        }

        impl From<&str> for $name {
            fn from(raw: &str) -> Self {
                Self::from(raw.to_string())
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer).map(Self::from)
            }
        }
    };
}

notification_kind! {
    /// What a notification is about. Every type without a case here is `Other`, with the name
    /// the API sent.
    NotificationType {
        /// A comment: one on a post, a reply to a comment, a mention in a comment, a product
        /// review or a pingback.
        Comment => "comment",
        /// Someone liked the user's comment.
        CommentLike => "comment_like",
        /// Someone liked the user's post.
        Like => "like",
        /// Someone followed the user's site.
        Follow => "follow",
        /// A post that mentions the user, or a term the user watches.
        Automattcher => "automattcher",
        /// A site the user follows published a post.
        NewPost => "new_post",
        /// Someone reblogged the user's post.
        Reblog => "reblog",
        /// The user's site reached a number of views.
        ViewMilestone => "view_milestone",
        /// A blogging prompt.
        BloggingPrompt => "blogging_prompts_note",
        /// Someone on the fediverse followed the user's site.
        ActivityPubFollowed => "activitypub_followed_note",
        /// Someone on the fediverse interacted with the user's post.
        ActivityPubInteraction => "activitypub_interaction_note",
    }
}

impl AsQueryValue for NotificationType {
    fn as_query_value(&self) -> impl AsRef<str> {
        self.as_str()
    }
}

notification_kind! {
    /// What a body block shows. Most blocks have no type.
    NotificationBlockKind {
        /// A person or a site, such as who commented, or the site a pingback came from.
        User => "user",
        /// A comment, which the actions in the block act on.
        Comment => "comment",
        /// A post, which the actions in the block act on.
        Post => "post",
    }
}

notification_kind! {
    /// What a range of a block's text is.
    ///
    /// Many ranges are named after HTML elements and mark up the text the way that element
    /// would. Elements that only group text, such as `p`, `div` and `span`, have no case and are
    /// `Other`. The text has a line break after each `p` but the last.
    NotificationRangeKind {
        /// A person. When they have a WordPress.com account, the range's `id` is their user ID,
        /// and its `site_id` their site.
        User => "user",
        /// A post. When the range names one, its `id` is the post's ID, and its `site_id` the
        /// post's site.
        Post => "post",
        Page => "page",
        /// A site. The range's `id` is the site's ID.
        Site => "site",
        /// A comment. The range's `id` is the comment's ID, and its `post_id` and `site_id`
        /// the post and site it's on.
        Comment => "comment",
        /// A link into the site's dashboard, usually its stats.
        Stat => "stat",
        /// A link to a security scan's results.
        Scan => "scan",
        /// Quoted text.
        Blockquote => "blockquote",
        Follow => "follow",
        /// An icon from the Noticons font, whose character is the range's `value`.
        Noticon => "noticon",
        Like => "like",
        /// The text that matched a term the user watches.
        Match => "match",
        Media => "media",
        /// A link to the range's `url`.
        Link => "link",
        /// An HTML link to the range's `url`.
        Anchor => "a",
        Bold => "b",
        Italic => "i",
        Emphasis => "em",
        Code => "code",
        /// Text whose spaces and line breaks are kept.
        Preformatted => "pre",
        Strikethrough => "s",
        /// Deleted text, shown struck through.
        Deleted => "del",
        Superscript => "sup",
        Subscript => "sub",
        /// The title of a work.
        Citation => "cite",
        Heading1 => "h1",
        Heading2 => "h2",
        Heading3 => "h3",
        Heading4 => "h4",
        Heading5 => "h5",
        Heading6 => "h6",
        /// A numbered list, whose items are the [`Self::ListItem`] ranges inside it.
        OrderedList => "ol",
        /// A bulleted list, whose items are the [`Self::ListItem`] ranges inside it.
        UnorderedList => "ul",
        ListItem => "li",
        /// A line break. It covers no text.
        LineBreak => "br",
        /// A line across the text, between two parts of it. It covers no text.
        HorizontalRule => "hr",
        /// A button that opens the range's `url`.
        Button => "button",
        /// A link with a `context`, which the server sends for tracking clicks on it.
        Tracks => "tracks",
        RewindDownloadReady => "rewind_download_ready",
    }
}

notification_kind! {
    /// What a medium in a block is.
    NotificationMediaKind {
        Image => "image",
        /// An image shown as a badge, such as an achievement's.
        Badge => "badge",
    }
}

notification_kind! {
    /// Something the user can do from a body block.
    NotificationActionKind {
        ApproveComment => "approve-comment",
        EditComment => "edit-comment",
        LikeComment => "like-comment",
        LikePost => "like-post",
        ReplyToComment => "replyto-comment",
        SpamComment => "spam-comment",
        TrashComment => "trash-comment",
        /// Follow the block's site.
        Follow => "follow",
        /// Write a post that answers a blogging prompt.
        AnswerPrompt => "answer-prompt",
    }
}

/// A notification.
///
/// Every note has an ID, a type, a read state, a time and a subject, which can be empty. The
/// header and body come only when [`NotificationsParams::include_body`] is set, and the note
/// context in [`Self::meta`] only when [`NotificationsParams::include_context`] is.
//
// Not called `Notification`: in Swift that name would hide Foundation's `Notification`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct WpComNotification {
    pub id: NotificationId,
    #[serde(rename = "type")]
    pub note_type: NotificationType,
    /// A finer type within some types, such as `store_review` on a comment that's a product
    /// review.
    #[serde(default)]
    #[uniffi(default = None)]
    pub subtype: Option<String>,
    /// Which version of a note's wording it has, for types that are worded more than one way.
    #[serde(default)]
    #[uniffi(default = None)]
    pub variant: Option<String>,
    /// Whether the user has read it.
    #[serde(deserialize_with = "de::flag_number")]
    pub read: bool,
    /// When it happened. A note with no date of its own has a time at the very start of 1970.
    pub timestamp: WpGmtDateTime,
    /// An image for the note, such as the avatar of who it's from. Empty when it has none.
    pub icon: String,
    /// A character in the Noticons font that shows the note's type. Empty when it has none.
    pub noticon: String,
    /// A short title, such as "Comment" or "3 Likes".
    #[serde(default)]
    #[uniffi(default = None)]
    pub title: Option<String>,
    /// Where the note leads, such as the comment's address. Empty when it has none.
    pub url: String,
    /// Changes when the server builds the whole note again and something in it changed,
    /// including whether it was read.
    ///
    /// The server keeps one hash per note for every client of the account, and stores it when
    /// it builds the whole note with its body. Building it with or without the note context can
    /// give it a new hash. A request in a different language from the account's previous request,
    /// from any client, gives new hashes to the notes it matches, up to 200.
    pub note_hash: u64,
    /// What the note says, in a line or two.
    #[serde(deserialize_with = "de::list_or_empty_object")]
    pub subject: Vec<NotificationText>,
    /// A line above the body, such as the post a comment is on. Many notes have none.
    #[serde(default)]
    #[uniffi(default = [])]
    pub header: Vec<NotificationText>,
    /// The note's details: who it's from, what they wrote, and what can be done about it.
    #[serde(default)]
    #[uniffi(default = [])]
    pub body: Vec<NotificationBlock>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub meta: Option<NotificationMeta>,
}

/// A line of text with its ranges and media: a note's subject or header, or a context summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationText {
    /// Plain text. It can be empty while its ranges and media still say something.
    pub text: String,
    #[serde(default)]
    #[uniffi(default = [])]
    pub ranges: Vec<NotificationRange>,
    #[serde(default)]
    #[uniffi(default = [])]
    pub media: Vec<NotificationMedia>,
}

/// A block of a note's body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationBlock {
    /// Plain text. It can be empty while its ranges and media still say something.
    pub text: String,
    #[serde(default)]
    #[uniffi(default = [])]
    pub ranges: Vec<NotificationRange>,
    #[serde(default)]
    #[uniffi(default = [])]
    pub media: Vec<NotificationMedia>,
    /// `None` for most blocks, such as a block of text.
    #[serde(rename = "type", default)]
    #[uniffi(default = None)]
    pub kind: Option<NotificationBlockKind>,
    /// What the user can do with what the block shows, in the order the API sent them.
    #[serde(default, deserialize_with = "de::actions")]
    #[uniffi(default = [])]
    pub actions: Vec<NotificationAction>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub meta: Option<NotificationBlockMeta>,
    /// 0 for a comment on the post, and 1 for a reply to a comment, however deep in its thread.
    #[serde(default)]
    #[uniffi(default = None)]
    pub nest_level: Option<u32>,
    /// Where a comment can be edited. Empty when the user can't edit it.
    #[serde(default)]
    #[uniffi(default = None)]
    pub edit_comment_link: Option<String>,
    /// Where the site's comments can be moderated in its dashboard.
    #[serde(default)]
    #[uniffi(default = None)]
    pub moderate_comments_link: Option<String>,
    /// Where to start a new post, such as one that answers a blogging prompt.
    #[serde(default)]
    #[uniffi(default = None)]
    pub new_post_link: Option<String>,
}

/// Something the user can do from a block, and its state now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationAction {
    pub kind: NotificationActionKind,
    /// Its state now, such as whether the comment is approved or liked, the post liked or the
    /// site followed. For replying, whether the post takes comments.
    pub is_on: bool,
}

/// A part of a block's text that's styled, linked or stands for something.
///
/// Ranges can overlap and nest, and one can cover no text at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationRange {
    #[serde(rename = "type")]
    pub kind: NotificationRangeKind,
    /// Where it is in the text.
    pub indices: NotificationIndices,
    #[serde(default)]
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// What the API calls the range's ID, as text. For a person, site, post or comment range
    /// that names one, it's that thing's ID, and a link can carry an ID from its HTML. Otherwise
    /// it's a number the server counts up while it builds the response, which means nothing
    /// outside the response. Don't keep it, and don't compare notes by it.
    #[serde(default, deserialize_with = "de::number_or_text")]
    #[uniffi(default = None)]
    pub id: Option<String>,
    /// The number the server gave the element this range is inside, in the same block. It can
    /// match no range there: a range that names a person, post, comment or site, or a link with
    /// an ID of its own, is sent with that ID instead. It means nothing outside the response.
    #[serde(default, deserialize_with = "de::number_or_text")]
    #[uniffi(default = None)]
    pub parent: Option<String>,
    /// The site the range refers to or is on, such as a person's own site. Some links have one
    /// too.
    #[serde(default)]
    #[uniffi(default = None)]
    pub site_id: Option<WpComSiteId>,
    /// The post a comment range is on.
    #[serde(default)]
    #[uniffi(default = None)]
    pub post_id: Option<PostId>,
    /// The character a [`NotificationRangeKind::Noticon`] range shows.
    #[serde(default)]
    #[uniffi(default = None)]
    pub value: Option<String>,
    /// CSS classes for the range's element.
    #[serde(rename = "class", default)]
    #[uniffi(default = None)]
    pub class_name: Option<String>,
    /// CSS for the range's element.
    #[serde(default)]
    #[uniffi(default = None)]
    pub style: Option<String>,
    /// A name the server sends with some links, such as a [`NotificationRangeKind::Tracks`]
    /// range, for tracking clicks on them.
    #[serde(default)]
    #[uniffi(default = None)]
    pub context: Option<String>,
}

/// Where a range or medium is in its block's text, in UTF-16 units: from `start` up to, but not
/// including, `end`. They're equal for one that covers no text. Sent as `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "(u32, u32)", into = "(u32, u32)")]
pub struct NotificationIndices {
    pub start: u32,
    pub end: u32,
}

impl From<(u32, u32)> for NotificationIndices {
    fn from((start, end): (u32, u32)) -> Self {
        Self { start, end }
    }
}

impl From<NotificationIndices> for (u32, u32) {
    fn from(indices: NotificationIndices) -> Self {
        (indices.start, indices.end)
    }
}

/// An image in a block, such as an avatar or a badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationMedia {
    #[serde(rename = "type")]
    pub kind: NotificationMediaKind,
    /// Where it goes in the text. It usually covers no text, or the text it replaces.
    pub indices: NotificationIndices,
    #[serde(default)]
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// As the HTML had it: usually a number of pixels, but it can be a percentage or a word.
    #[serde(default)]
    #[uniffi(default = None)]
    pub width: Option<String>,
    /// As the HTML had it: usually a number of pixels, but it can be a percentage or a word.
    #[serde(default)]
    #[uniffi(default = None)]
    pub height: Option<String>,
    /// Like a range's `id`, it means nothing outside the response.
    #[serde(default, deserialize_with = "de::number_or_text")]
    #[uniffi(default = None)]
    pub id: Option<String>,
    /// Like a range's `parent`, it means nothing outside the response.
    #[serde(default, deserialize_with = "de::number_or_text")]
    #[uniffi(default = None)]
    pub parent: Option<String>,
    /// Whether it's an emoji drawn as an image, to be shown at the size of the text.
    #[serde(default)]
    #[uniffi(default = None)]
    pub emoji: Option<bool>,
}

/// What a body block refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationBlockMeta {
    #[serde(default)]
    #[uniffi(default = None)]
    pub ids: Option<NotificationIds>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub links: Option<NotificationLinks>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub titles: Option<NotificationTitles>,
    /// Whether a mobile app should show the block's link as a button.
    #[serde(default)]
    #[uniffi(default = None)]
    pub is_mobile_button: Option<bool>,
}

/// The titles of a block's site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationTitles {
    /// The site's name, or its address when it has no name. For a recommended site, why it's
    /// recommended, such as "3 of your readers follow this". For a pingback, the linking site's
    /// name as the pingback gave it, which can be empty.
    pub home: String,
    #[serde(default)]
    #[uniffi(default = None)]
    pub tagline: Option<String>,
}

/// What a note, or one of its blocks, refers to, by ID. Each ID is sent as a number or as text,
/// and one that isn't a number fails the note. [`Self::prompt`] is a flag, not an ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(try_from = "HashMap<String, de::IdEntry>")]
pub struct NotificationIds {
    #[uniffi(default = None)]
    pub site: Option<WpComSiteId>,
    #[uniffi(default = None)]
    pub post: Option<PostId>,
    #[uniffi(default = None)]
    pub comment: Option<CommentId>,
    #[uniffi(default = None)]
    pub user: Option<WpComUserId>,
    /// The comment that [`Self::comment`] replies to.
    #[uniffi(default = None)]
    pub parent_comment: Option<CommentId>,
    /// The user's own reply to [`Self::comment`].
    #[uniffi(default = None)]
    pub reply_comment: Option<CommentId>,
    /// Set on a blogging prompt's block.
    #[uniffi(default = None)]
    pub prompt: Option<bool>,
    /// Other IDs some types send, such as an order's, by the API's name for them.
    pub other: HashMap<String, u64>,
}

/// Addresses of what a note, or one of its blocks, refers to. A site, post, comment or user has
/// its REST API URL, and `home` is a web address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "HashMap<String, String>")]
pub struct NotificationLinks {
    #[uniffi(default = None)]
    pub site: Option<String>,
    #[uniffi(default = None)]
    pub post: Option<String>,
    #[uniffi(default = None)]
    pub comment: Option<String>,
    #[uniffi(default = None)]
    pub user: Option<String>,
    #[uniffi(default = None)]
    pub parent_comment: Option<String>,
    #[uniffi(default = None)]
    pub reply_comment: Option<String>,
    /// A web address for what the block shows, such as a person's website.
    #[uniffi(default = None)]
    pub home: Option<String>,
    /// Other addresses some types send, by the API's name for them.
    pub other: HashMap<String, String>,
}

/// What a note refers to, and, when the note context was asked for, a summary of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationMeta {
    #[serde(default)]
    #[uniffi(default = None)]
    pub ids: Option<NotificationIds>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub links: Option<NotificationLinks>,
    /// The person most relevant to the note, such as who commented. Note context, and only for
    /// the types that have one.
    #[serde(default)]
    #[uniffi(default = None)]
    pub actor: Option<NotificationActor>,
    /// How many people the note is from. Sent with [`Self::actor`].
    #[serde(default)]
    #[uniffi(default = None)]
    pub actor_count: Option<u64>,
    /// A line that sums up the note. Note context, and only some types have one.
    #[serde(default)]
    #[uniffi(default = None)]
    pub summary: Option<NotificationText>,
    /// A label for the people the body lists, such as "14 Likes". Note context, and only some
    /// types have one.
    #[serde(default)]
    #[uniffi(default = None)]
    pub heading: Option<String>,
    /// The post the note is about. Note context.
    #[serde(default)]
    #[uniffi(default = None)]
    pub post: Option<NotificationPostContext>,
    /// The site the note is about. Note context.
    #[serde(default)]
    #[uniffi(default = None)]
    pub site: Option<NotificationSiteContext>,
    /// The comment that a comment replies to, or the comment that was liked. Note context.
    #[serde(default)]
    #[uniffi(default = None)]
    pub parent_comment: Option<NotificationParentComment>,
}

/// Who a note is from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationActor {
    /// Their name, as plain text. It can be empty.
    pub name: String,
    #[uniffi(default = None)]
    pub avatar: Option<String>,
    /// Their WordPress.com profile, or else the website they gave.
    #[uniffi(default = None)]
    pub url: Option<String>,
}

/// The post a note is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationPostContext {
    /// As plain text.
    pub title: String,
    pub url: String,
    /// When it was published. `None` when the post has no date.
    #[serde(deserialize_with = "crate::date::deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub date: Option<WpGmtDateTime>,
    /// As plain text. It can be empty.
    pub author_name: String,
    #[uniffi(default = None)]
    pub author_avatar: Option<String>,
}

/// The site a note is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationSiteContext {
    /// As plain text.
    pub name: String,
    #[uniffi(default = None)]
    pub icon: Option<String>,
    #[uniffi(default = None)]
    pub url: Option<String>,
}

/// The comment a comment replies to, or the comment that was liked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationParentComment {
    /// The comment as plain text, cut short with an ellipsis when it's long.
    pub text: String,
    /// The start of the comment, with its ranges and media.
    pub content: NotificationBlock,
    pub url: String,
    /// When it was posted. `None` when the comment has no date.
    #[serde(deserialize_with = "crate::date::deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub date: Option<WpGmtDateTime>,
    /// As plain text. It can be empty.
    pub author_name: String,
    #[uniffi(default = None)]
    pub author_avatar: Option<String>,
    /// Their WordPress.com profile, or else the website they gave.
    #[uniffi(default = None)]
    pub author_url: Option<String>,
}

/// Which kind of client is asking, sent as a request's `source`. The API uses it for its stats
/// only, and counts a request without one as from an unknown client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationsSource {
    /// A mobile app.
    Mobile,
    /// WordPress.com's web notifications panel.
    NotificationsPanel,
    /// The Reader's conversations inbox.
    ReaderConversations,
}

impl NotificationsSource {
    /// Returns the name the API uses for this kind of client.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mobile => "mobile",
            Self::NotificationsPanel => "notifications-panel",
            Self::ReaderConversations => "reader-conversations",
        }
    }
}

impl AsQueryValue for NotificationsSource {
    fn as_query_value(&self) -> impl AsRef<str> {
        self.as_str()
    }
}

/// Which notes to list, newest first.
///
/// To ask for older notes, set `before` to the time of the page's oldest dated note. `before`
/// includes that second, so that note comes back again. When more notes share that second than
/// fit on a page, the next page can be the same page again. Ask for a larger `number`, up to
/// 200, so they fit on one page.
///
/// A page of whole notes with fewer notes than asked for, or none, doesn't mean there are no
/// older ones. The API picks the notes first, then leaves out the ones it can't show: notes on a
/// site the user can no longer read, notes of a type the user turned off, and notes it fails to
/// build. A list of IDs or hashes doesn't leave any out, so with `number` at 200 or less, one
/// with fewer than asked for is the last page.
#[derive(Debug, Default, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationsQuery {
    /// How many notes to return: 200 at most. The API returns 9 without it.
    #[uniffi(default = None)]
    pub number: Option<u32>,
    /// Only notes from this second or earlier. Sent as seconds since 1970.
    #[uniffi(default = None)]
    pub before: Option<WpGmtDateTime>,
    /// Only notes after this second. Sent as seconds since 1970.
    #[uniffi(default = None)]
    pub since: Option<WpGmtDateTime>,
    /// Only these notes.
    #[uniffi(default = [])]
    pub ids: Vec<NotificationId>,
    /// Notes of these types. The API matches each type against a name it keeps for each note,
    /// so a type can bring other types' notes, such as `like` bringing `comment_like` notes. A
    /// type can also miss its own notes: `activitypub_interaction_note` brings none. Check each
    /// note's [`WpComNotification::note_type`] as well.
    #[uniffi(default = [])]
    pub types: Vec<NotificationType>,
    /// Only notes the user hasn't read. With [`Self::read`] set too, the API lists only these.
    #[uniffi(default = false)]
    pub unread: bool,
    /// Only notes the user has read.
    #[uniffi(default = false)]
    pub read: bool,
    /// The language to write the notes in, instead of the client's. A request in a different
    /// language from the account's previous request, from any client, gives new hashes to the
    /// notes it matches. Without one, the API uses the client's language, or the account's when
    /// the client has none.
    #[uniffi(default = None)]
    pub locale: Option<WPComLanguage>,
    #[uniffi(default = None)]
    pub source: Option<NotificationsSource>,
}

impl AppendUrlQueryPairs for NotificationsQuery {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        query_pairs_mut
            .append_option_query_value_pair("number", self.number.as_ref())
            .append_option_query_value_pair(
                "before",
                self.before.map(|before| before.0.timestamp()).as_ref(),
            )
            .append_option_query_value_pair(
                "since",
                self.since.map(|since| since.0.timestamp()).as_ref(),
            )
            .append_vec_query_value_pair("ids", &self.ids)
            .append_vec_query_value_pair("type", &self.types)
            .append_if_true("unread", self.unread)
            .append_if_true("read", self.read)
            .append_option_query_value_pair("locale", self.locale.as_ref())
            .append_option_query_value_pair("source", self.source.as_ref());
    }
}

/// Which notes to list, and what to send of each.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationsParams {
    pub query: NotificationsQuery,
    /// Send each note's header and body. Leave it off when the subject is enough, such as for a
    /// list: the page is smaller.
    #[uniffi(default = true)]
    pub include_body: bool,
    /// Send the note context in each note's [`WpComNotification::meta`]: who it's from, and a
    /// summary of the post, site and comment it's about.
    #[uniffi(default = false)]
    pub include_context: bool,
}

impl Default for NotificationsParams {
    fn default() -> Self {
        Self {
            query: NotificationsQuery::default(),
            include_body: true,
            include_context: false,
        }
    }
}

impl AppendUrlQueryPairs for NotificationsParams {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        self.query.append_query_pairs(query_pairs_mut);
        query_pairs_mut.append_pair(
            "fields",
            &note_fields(self.include_body, self.include_context),
        );
    }
}

/// What to send of the one note asked for.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationParams {
    /// Send the note's header and body.
    #[uniffi(default = true)]
    pub include_body: bool,
    /// Send the note context in [`WpComNotification::meta`].
    #[uniffi(default = false)]
    pub include_context: bool,
    /// The language to write the note in, instead of the client's.
    #[uniffi(default = None)]
    pub locale: Option<WPComLanguage>,
    #[uniffi(default = None)]
    pub source: Option<NotificationsSource>,
}

impl Default for NotificationParams {
    fn default() -> Self {
        Self {
            include_body: true,
            include_context: false,
            locale: None,
            source: None,
        }
    }
}

impl AppendUrlQueryPairs for NotificationParams {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        query_pairs_mut
            .append_option_query_value_pair("locale", self.locale.as_ref())
            .append_option_query_value_pair("source", self.source.as_ref())
            .append_pair(
                "fields",
                &note_fields(self.include_body, self.include_context),
            );
    }
}

/// The `fields` value for whole notes. `note_hash` and `note_context` aren't fields: each turns
/// on what it names, and only when asked for.
pub(crate) fn note_fields(include_body: bool, include_context: bool) -> String {
    let mut fields = String::from(
        "id,type,subtype,variant,read,timestamp,icon,noticon,title,url,subject,meta,note_hash",
    );
    if include_body {
        fields.push_str(",header,body");
    }
    if include_context {
        fields.push_str(",note_context");
    }
    fields
}

/// The `fields` value for a list of IDs.
pub(crate) const NOTE_ID_FIELDS: &str = "id";
/// The `fields` value for a list of IDs and hashes.
pub(crate) const NOTE_HASH_FIELDS: &str = "id,note_hash";

/// A page of notes, or the one note asked for.
///
/// Asking for a note that doesn't exist, or that the user can't see, isn't an error: the page
/// has no notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawNotificationsResponse")]
pub struct NotificationsResponse {
    /// The notes, newest first, without any in [`Self::unparsable_notes`].
    pub notes: Vec<WpComNotification>,
    /// The notes on the page that couldn't be parsed. Almost always empty.
    #[uniffi(default = [])]
    pub unparsable_notes: Vec<UnparsableNotification>,
    /// The account's seen time, which apps set to the time of the newest note the user has seen.
    pub last_seen_time: WpGmtDateTime,
    /// Whether the server ran low on time or memory and stopped early. The notes it left out come
    /// after these: ask again, or page on from the last note, to get them. When the page has no notes,
    /// ask for the notes one at a time: the server doesn't stop early for a single note.
    #[uniffi(default = false)]
    pub incomplete: bool,
}

#[derive(Deserialize)]
struct RawNotificationsResponse {
    notes: LenientVec<WpComNotification>,
    last_seen_time: WpGmtDateTime,
    /// Sent only when it's true.
    #[serde(default)]
    incomplete: bool,
}

impl From<RawNotificationsResponse> for NotificationsResponse {
    fn from(raw: RawNotificationsResponse) -> Self {
        let (notes, unparsable_notes) = sort_notes(raw.notes);
        Self {
            notes,
            unparsable_notes,
            last_seen_time: raw.last_seen_time,
            incomplete: raw.incomplete,
        }
    }
}

/// A page of notes, each with its JSON as the API sent it, for a cache that stores notes.
///
/// Store the JSON rather than the parsed note: a later version of the library can then read fields
/// from it that this version doesn't have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawNotificationsWithJsonResponse")]
pub struct NotificationsWithJsonResponse {
    /// The notes, newest first, without any in [`Self::unparsable_notes`].
    pub notes: Vec<NotificationWithJson>,
    /// The notes on the page that couldn't be parsed. Almost always empty.
    #[uniffi(default = [])]
    pub unparsable_notes: Vec<UnparsableNotification>,
    /// The account's seen time, which apps set to the time of the newest note the user has seen.
    pub last_seen_time: WpGmtDateTime,
    /// Whether the server ran low on time or memory and stopped early. The notes it left out come
    /// after these: ask again, or page on from the last note, to get them. When the page has no notes,
    /// ask for the notes one at a time: the server doesn't stop early for a single note.
    #[uniffi(default = false)]
    pub incomplete: bool,
}

/// A note, and the JSON it was parsed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct NotificationWithJson {
    pub note: WpComNotification,
    /// The note's JSON object, exactly as the API sent it.
    pub json: String,
}

/// Reads the note's own JSON object, not the `note` and `json` pair that `Serialize` writes.
impl<'de> Deserialize<'de> for NotificationWithJson {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let json = Box::<RawValue>::deserialize(deserializer)?;
        let note = serde_json::from_str(json.get()).map_err(serde::de::Error::custom)?;
        Ok(Self {
            note,
            json: json.get().to_string(),
        })
    }
}

#[derive(Deserialize)]
struct RawNotificationsWithJsonResponse {
    notes: LenientVec<NotificationWithJson>,
    last_seen_time: WpGmtDateTime,
    /// Sent only when it's true.
    #[serde(default)]
    incomplete: bool,
}

impl From<RawNotificationsWithJsonResponse> for NotificationsWithJsonResponse {
    fn from(raw: RawNotificationsWithJsonResponse) -> Self {
        let (notes, unparsable_notes) = sort_notes(raw.notes);
        Self {
            notes,
            unparsable_notes,
            last_seen_time: raw.last_seen_time,
            incomplete: raw.incomplete,
        }
    }
}

/// A page of notes' IDs and hashes, newest first. Comparing them with the hashes your app stored
/// from an earlier request shows which notes to fetch again. It can miss a change: a new event, such
/// as another like, leaves a note's hash as it was until the server builds the whole note again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawNotificationHashesResponse")]
pub struct NotificationHashesResponse {
    pub notes: Vec<NotificationHash>,
    /// The notes on the page that couldn't be parsed. Almost always empty.
    #[uniffi(default = [])]
    pub unparsable_notes: Vec<UnparsableNotification>,
    /// The account's seen time, which apps set to the time of the newest note the user has seen.
    pub last_seen_time: WpGmtDateTime,
}

/// A note's ID and hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NotificationHash {
    pub id: NotificationId,
    /// See [`WpComNotification::note_hash`]. A note whose hash the server doesn't have gets a
    /// new one on every request, so it looks changed until the server stores one.
    pub note_hash: u64,
}

#[derive(Deserialize)]
struct RawNotificationHashesResponse {
    notes: LenientVec<NotificationHash>,
    last_seen_time: WpGmtDateTime,
}

impl From<RawNotificationHashesResponse> for NotificationHashesResponse {
    fn from(raw: RawNotificationHashesResponse) -> Self {
        let (notes, unparsable_notes) = sort_notes(raw.notes);
        Self {
            notes,
            unparsable_notes,
            last_seen_time: raw.last_seen_time,
        }
    }
}

/// A page of notes' IDs, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawNotificationIdsResponse")]
pub struct NotificationIdsResponse {
    pub ids: Vec<NotificationId>,
    /// The notes on the page that couldn't be parsed. Almost always empty.
    #[uniffi(default = [])]
    pub unparsable_notes: Vec<UnparsableNotification>,
    /// The account's seen time, which apps set to the time of the newest note the user has seen.
    pub last_seen_time: WpGmtDateTime,
}

#[derive(Deserialize)]
struct NoteIdOnly {
    id: NotificationId,
}

#[derive(Deserialize)]
struct RawNotificationIdsResponse {
    notes: LenientVec<NoteIdOnly>,
    last_seen_time: WpGmtDateTime,
}

impl From<RawNotificationIdsResponse> for NotificationIdsResponse {
    fn from(raw: RawNotificationIdsResponse) -> Self {
        let (notes, unparsable_notes) = sort_notes(raw.notes);
        Self {
            ids: notes.into_iter().map(|note| note.id).collect(),
            unparsable_notes,
            last_seen_time: raw.last_seen_time,
        }
    }
}

/// A note on a page that couldn't be parsed. It doesn't fail the page: the page keeps the notes
/// it can parse, and lists the others as these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UnparsableNotification {
    /// Which note it is. `None` when its ID couldn't be parsed either.
    #[uniffi(default = None)]
    pub id: Option<NotificationId>,
    /// The note's type, as the API sent it, when that could be parsed.
    #[uniffi(default = None)]
    pub note_type: Option<String>,
    /// Why it couldn't be parsed. Each value the message quotes, in double quotes or backticks,
    /// is replaced by `…`, so it can be logged or reported without the note's text. Field names
    /// and positions stay, and so does a date that couldn't be read. When it gives a line
    /// and column, they count from the start of the note's JSON, not the page's.
    pub error: String,
}

/// Sorts a page's notes into the ones that parsed and the ones that didn't.
fn sort_notes<T>(notes: LenientVec<T>) -> (Vec<T>, Vec<UnparsableNotification>) {
    let unparsable = notes
        .invalid
        .into_iter()
        .map(|note| {
            // Whatever of the note's ID and type can be parsed, to say which note it was.
            let identity = serde_json::from_str::<serde_json::Value>(note.json.get()).ok();
            let field = |name| identity.as_ref().and_then(|note| note.get(name));
            UnparsableNotification {
                id: field("id")
                    .and_then(serde_json::Value::as_u64)
                    .map(NotificationId),
                note_type: field("type")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string),
                error: without_values(&note.error.to_string()),
            }
        })
        .collect();
    (notes.valid, unparsable)
}

/// A parse error's message with the values it quotes from the note replaced by `…`.
///
/// A value is text in double quotes, such as `string "Sam Example wrote"`, or text in
/// backticks, such as ``integer `2` ``. Text in backticks right after `field ` is a field's
/// name, such as ``missing field `read` ``, and stays.
fn without_values(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut characters = message.chars();
    while let Some(character) = characters.next() {
        out.push(character);
        let is_value = match character {
            '"' => true,
            // The text before the backtick just pushed.
            '`' => !out[..out.len() - 1].ends_with("field "),
            _ => continue,
        };
        let mut name = String::new();
        let mut escaped = false;
        // serde writes a string as Rust does, with a quote inside it escaped by `\`. Backticked
        // text isn't escaped.
        for inner in characters.by_ref() {
            if escaped {
                escaped = false;
            } else if inner == '\\' && character == '"' {
                escaped = true;
            } else if inner == character {
                break;
            }
            if !is_value {
                name.push(inner);
            }
        }
        out.push_str(if is_value { "…" } else { &name });
        out.push(character);
    }
    out
}

/// The answer to `GET /me?fields=has_unseen_notes`: whether the notifications bell should be
/// lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct WpComUnseenNotes {
    /// Whether the account has a note newer than its seen time. The server answers from a cached
    /// record of the account's newest note and seen time, and answers `false` when that record is
    /// missing. So it can be `false` while a note newer than the seen time exists.
    pub has_unseen_notes: bool,
}

/// Readers for values the API sends in a form serde doesn't read on its own.
mod de {
    use super::{NotificationAction, NotificationIds, NotificationLinks};
    use crate::{
        comments::CommentId,
        posts::PostId,
        wp_com::{WpComSiteId, me::WpComUserId},
    };
    use serde::{
        Deserialize, Deserializer,
        de::{self, MapAccess, Unexpected, Visitor},
    };
    use std::{collections::HashMap, fmt, marker::PhantomData};

    /// A flag sent as the number `0` or `1`.
    pub(super) fn flag_number<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        match u64::deserialize(d)? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(de::Error::invalid_value(
                Unexpected::Unsigned(other),
                &"0 or 1",
            )),
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumberOrText {
        Number(i64),
        Text(String),
    }

    /// A value the API sends as a number or as text, as text. `null` reads as `None`.
    pub(super) fn number_or_text<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<String>, D::Error> {
        Ok(
            Option::<NumberOrText>::deserialize(d)?.map(|value| match value {
                NumberOrText::Number(number) => number.to_string(),
                NumberOrText::Text(text) => text,
            }),
        )
    }

    /// An object with nothing in it.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct EmptyObject {}

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ListOrEmptyObject<T> {
        List(Vec<T>),
        Empty(EmptyObject),
    }

    /// A list, or the empty object the API sends in its place when there's nothing in it.
    pub(super) fn list_or_empty_object<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Ok(match ListOrEmptyObject::deserialize(d)? {
            ListOrEmptyObject::List(list) => list,
            ListOrEmptyObject::Empty(_) => Vec::new(),
        })
    }

    /// A block's actions: an object of each action's name and whether it's on, kept in the
    /// order the API sent them.
    pub(super) fn actions<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<NotificationAction>, D::Error> {
        struct ActionsVisitor(PhantomData<NotificationAction>);

        impl<'de> Visitor<'de> for ActionsVisitor {
            type Value = Vec<NotificationAction>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object of action names and flags")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut actions = Vec::new();
                while let Some((name, is_on)) = map.next_entry::<String, bool>()? {
                    actions.push(NotificationAction {
                        kind: name.into(),
                        is_on,
                    });
                }
                Ok(actions)
            }
        }

        d.deserialize_map(ActionsVisitor(PhantomData))
    }

    /// A value in a note's or block's `ids`: an ID as a number or as text, or a flag.
    #[derive(Deserialize)]
    #[serde(untagged)]
    pub(super) enum IdEntry {
        Number(u64),
        Text(String),
        Flag(bool),
    }

    impl TryFrom<HashMap<String, IdEntry>> for NotificationIds {
        type Error = String;

        fn try_from(mut entries: HashMap<String, IdEntry>) -> Result<Self, Self::Error> {
            fn id(name: &str, entry: IdEntry) -> Result<u64, String> {
                match entry {
                    IdEntry::Number(id) => Ok(id),
                    IdEntry::Text(text) => text
                        .parse()
                        .map_err(|_| format!("field `{name}` is text that isn't an ID")),
                    IdEntry::Flag(_) => Err(format!("field `{name}` is a flag, not an ID")),
                }
            }
            let mut take = |name: &str| {
                entries
                    .remove(name)
                    .map(|entry| id(name, entry))
                    .transpose()
            };
            // Post and comment IDs are signed.
            let signed = |name: &str, id: Option<u64>| {
                id.map(|id| i64::try_from(id).map_err(|_| format!("field `{name}` is too large")))
                    .transpose()
            };
            let site = take("site")?.map(WpComSiteId);
            let user = take("user")?.map(WpComUserId);
            let post = signed("post", take("post")?)?.map(PostId);
            let comment = signed("comment", take("comment")?)?.map(CommentId);
            let parent_comment = signed("parent_comment", take("parent_comment")?)?.map(CommentId);
            let reply_comment = signed("reply_comment", take("reply_comment")?)?.map(CommentId);
            let prompt = match entries.remove("prompt") {
                None => None,
                Some(IdEntry::Flag(flag)) => Some(flag),
                Some(_) => return Err("field `prompt` isn't a flag".to_string()),
            };
            let other = entries
                .into_iter()
                .map(|(name, entry)| id(&name, entry).map(|id| (name, id)))
                .collect::<Result<_, _>>()?;
            Ok(Self {
                site,
                post,
                comment,
                user,
                parent_comment,
                reply_comment,
                prompt,
                other,
            })
        }
    }

    impl From<HashMap<String, String>> for NotificationLinks {
        fn from(mut entries: HashMap<String, String>) -> Self {
            Self {
                site: entries.remove("site"),
                post: entries.remove("post"),
                comment: entries.remove("comment"),
                user: entries.remove("user"),
                parent_comment: entries.remove("parent_comment"),
                reply_comment: entries.remove("reply_comment"),
                home: entries.remove("home"),
                other: entries,
            }
        }
    }
}

mod tab;
pub use tab::NotificationTab;

mod writes;
pub use writes::{
    NotificationReadChange, NotificationReadChanges, NotificationsReadAllParams,
    NotificationsReadAllResponse, NotificationsReadParams, NotificationsReadResponse,
    NotificationsSeenParams, NotificationsSeenResponse,
};

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn page(json: &str) -> NotificationsResponse {
        serde_json::from_str(json).expect("the page parses")
    }

    fn note(value: serde_json::Value) -> Result<WpComNotification, serde_json::Error> {
        serde_json::from_value(value)
    }

    /// A note with only what every note has.
    fn minimal_note() -> serde_json::Value {
        json!({
            "id": 10000000001u64,
            "type": "like",
            "read": 0,
            "timestamp": "2026-01-02T03:04:05+00:00",
            "icon": "",
            "noticon": "",
            "url": "",
            "note_hash": 4000000001u64,
            "subject": [ { "text": "Kim Example liked Hello World" } ]
        })
    }

    fn date(text: &str) -> WpGmtDateTime {
        text.parse().expect("a valid date")
    }

    /// A hand-built page with a reply, a like, a type without a case of its own, and a
    /// follow with no date, asked for with the note context.
    #[test]
    fn test_deserialize_notes() {
        let page = page(include_str!("../../tests/wpcom/notifications/notes.json"));

        assert!(page.unparsable_notes.is_empty());
        assert_eq!(page.last_seen_time, date("2026-01-02T00:00:00Z"));
        let [comment, like, other, follow] = &page.notes[..] else {
            panic!("Expected four notes");
        };

        assert_eq!(comment.id, NotificationId(10_000_000_004));
        assert_eq!(comment.note_type, NotificationType::Comment);
        assert!(!comment.read);
        assert_eq!(comment.timestamp, date("2026-01-03T10:20:30Z"));
        assert_eq!(comment.title.as_deref(), Some("Reply"));
        assert_eq!(comment.note_hash, 4_000_000_001);
        assert_eq!(comment.subject.len(), 2);
        let user_range = &comment.subject[0].ranges[0];
        assert_eq!(user_range.kind, NotificationRangeKind::User);
        assert_eq!(
            user_range.indices,
            NotificationIndices { start: 0, end: 11 }
        );
        assert_eq!(user_range.id.as_deref(), Some("701"), "Sent as a number");
        assert_eq!(user_range.parent, None, "Sent as `null`");
        assert_eq!(user_range.site_id, Some(WpComSiteId(802)), "Their own site");
        let comment_range = &comment.subject[1].ranges[0];
        assert_eq!(comment_range.kind, NotificationRangeKind::Comment);
        assert_eq!(comment_range.post_id, Some(PostId(601)));
        assert_eq!(comment.header.len(), 2);
        let avatar = &comment.header[0].media[0];
        assert_eq!(avatar.kind, NotificationMediaKind::Image);
        assert_eq!(avatar.width.as_deref(), Some("256"));
        assert_eq!(avatar.id.as_deref(), Some("1"), "Sent as text");

        let [user_block, comment_block] = &comment.body[..] else {
            panic!("Expected two blocks");
        };
        assert_eq!(user_block.kind, Some(NotificationBlockKind::User));
        assert_eq!(
            user_block.actions,
            [NotificationAction {
                kind: NotificationActionKind::Follow,
                is_on: false,
            }]
        );
        let user_meta = user_block.meta.as_ref().expect("block meta");
        assert_eq!(
            user_meta.ids.as_ref().and_then(|ids| ids.user),
            Some(WpComUserId(701))
        );
        assert_eq!(
            user_meta
                .links
                .as_ref()
                .and_then(|links| links.home.as_deref()),
            Some("https://sam.example.org")
        );
        let titles = user_meta.titles.as_ref().expect("titles");
        assert_eq!(titles.home, "Sam's Garden");
        assert_eq!(titles.tagline.as_deref(), Some("Notes from the garden"));
        assert_eq!(comment_block.kind, Some(NotificationBlockKind::Comment));
        assert_eq!(comment_block.nest_level, Some(1));
        assert!(comment_block.edit_comment_link.is_some());
        let actions: Vec<_> = comment_block
            .actions
            .iter()
            .map(|action| (action.kind.clone(), action.is_on))
            .collect();
        assert_eq!(
            actions,
            [
                (NotificationActionKind::SpamComment, false),
                (NotificationActionKind::TrashComment, false),
                (NotificationActionKind::ApproveComment, true),
                (NotificationActionKind::EditComment, true),
                (NotificationActionKind::ReplyToComment, true),
                (NotificationActionKind::LikeComment, false),
            ],
            "In the order the API sent them"
        );
        let [bold, paragraph] = &comment_block.ranges[..] else {
            panic!("Expected two ranges");
        };
        assert_eq!(
            paragraph.kind,
            NotificationRangeKind::Other("p".to_string())
        );
        assert_eq!(bold.kind, NotificationRangeKind::Bold);
        assert_eq!(bold.parent.as_deref(), Some("10"));

        let meta = comment.meta.as_ref().expect("meta");
        let ids = meta.ids.as_ref().expect("ids");
        assert_eq!(ids.site, Some(WpComSiteId(801)));
        assert_eq!(ids.post, Some(PostId(601)));
        assert_eq!(ids.comment, Some(CommentId(501)));
        assert_eq!(ids.parent_comment, Some(CommentId(500)));
        assert!(ids.other.is_empty());
        let actor = meta.actor.as_ref().expect("an actor");
        assert_eq!(actor.name, "Sam Example");
        assert_eq!(actor.url, None, "Sent as `null`");
        assert_eq!(meta.actor_count, Some(1));
        assert_eq!(
            meta.summary.as_ref().map(|summary| summary.text.as_str()),
            Some("Sam Example replied to your comment")
        );
        let post = meta.post.as_ref().expect("a post");
        assert_eq!(post.title, "Hello World");
        assert_eq!(post.date, Some(date("2026-01-02T08:00:00Z")));
        assert_eq!(
            meta.site.as_ref().map(|site| site.name.as_str()),
            Some("Example Site")
        );
        let parent = meta.parent_comment.as_ref().expect("a parent comment");
        assert_eq!(parent.text, "What did everyone think?");
        assert_eq!(parent.content.ranges.len(), 1);
        assert_eq!(parent.date, Some(date("2026-01-03T09:00:00Z")));

        assert_eq!(like.note_type, NotificationType::Like);
        assert!(like.read);
        assert!(like.header.is_empty());
        let like_meta = like.body[0].meta.as_ref().expect("block meta");
        let links = like_meta.links.as_ref().expect("links");
        assert!(
            links.home.is_none() && links.other.is_empty(),
            "Sent as `{{}}`"
        );
        assert!(
            like.body[0].actions.is_empty() && like_meta.titles.is_none(),
            "A person without a site of their own has no follow action and no titles"
        );
        assert_eq!(
            like.meta.as_ref().and_then(|meta| meta.actor_count),
            Some(3)
        );

        assert_eq!(
            other.note_type,
            NotificationType::Other("example_reminder_note".to_string())
        );
        assert_eq!(other.subtype.as_deref(), Some("monthly"));
        assert_eq!(other.variant.as_deref(), Some("v2"));
        assert!(other.subject[0].ranges.is_empty());
        let reminder = &other.body[0];
        assert_eq!(reminder.kind, None);
        assert_eq!(reminder.media[0].kind, NotificationMediaKind::Badge);
        assert_eq!(reminder.media[0].height.as_deref(), Some("100%"));
        assert_eq!(reminder.ranges[0].kind, NotificationRangeKind::Tracks);
        assert_eq!(
            reminder.ranges[0].context.as_deref(),
            Some("example_reminder_clicked")
        );
        assert_eq!(
            reminder.ranges[1].kind,
            NotificationRangeKind::Other("example_highlight".to_string())
        );
        let button = &other.body[1];
        assert_eq!(button.ranges[0].kind, NotificationRangeKind::Button);
        assert_eq!(
            button.ranges[0].class_name.as_deref(),
            Some("example-button")
        );
        assert_eq!(
            button.meta.as_ref().and_then(|meta| meta.is_mobile_button),
            Some(true)
        );
        let other_meta = other.meta.as_ref().expect("meta");
        assert_eq!(
            other_meta.ids.as_ref().map(|ids| ids.other.clone()),
            Some(HashMap::from([("order".to_string(), 901)]))
        );
        assert_eq!(
            other_meta
                .links
                .as_ref()
                .and_then(|links| links.other.get("order").cloned()),
            Some("https://example.com/orders/901".to_string())
        );

        assert_eq!(follow.note_type, NotificationType::Follow);
        assert_eq!(
            follow.timestamp,
            date("1970-01-01T00:00:00Z"),
            "A note with no date"
        );
        assert!(follow.body.is_empty());
        assert_eq!(
            follow.meta.as_ref().and_then(|meta| meta.actor.clone()),
            None
        );
    }

    /// Each note keeps its JSON exactly as it came, with its spacing and the fields the model
    /// doesn't have. A note that can't be parsed is listed as on a page without JSON.
    #[test]
    fn test_deserialize_notes_with_json() {
        let kept_json = r#"{ "a_later_field": {"x": [1, 2]}, "id": 10000000002, "type": "like", "read": 1, "timestamp": "2026-01-02T03:04:05+00:00", "icon": "", "noticon": "", "url": "", "note_hash": 4000000002, "subject": [] }"#;
        let page: NotificationsWithJsonResponse = serde_json::from_str(&format!(
            r#"{{"last_seen_time":"1767312000","notes":[{kept_json},{{"id":10000000001,"type":"follow"}}]}}"#
        ))
        .expect("the page parses");

        let [kept] = &page.notes[..] else {
            panic!("Expected one note");
        };
        assert_eq!(kept.json, kept_json);
        assert_eq!(kept.note.id, NotificationId(10_000_000_002));
        assert!(kept.note.read);
        let [unparsable] = &page.unparsable_notes[..] else {
            panic!("Expected one unparsable note");
        };
        assert_eq!(unparsable.id, Some(NotificationId(10_000_000_001)));
        assert_eq!(unparsable.note_type.as_deref(), Some("follow"));
        assert_eq!(page.last_seen_time, date("2026-01-02T00:00:00Z"));
    }

    #[test]
    fn test_deserialize_note_hashes() {
        let page: NotificationHashesResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/notifications/note_hashes.json"
        ))
        .expect("the page parses");
        assert_eq!(
            page.notes,
            [
                NotificationHash {
                    id: NotificationId(10_000_000_003),
                    note_hash: 4_000_000_011,
                },
                NotificationHash {
                    id: NotificationId(10_000_000_002),
                    note_hash: 4_000_000_012,
                },
                NotificationHash {
                    id: NotificationId(10_000_000_001),
                    note_hash: 4_000_000_013,
                },
            ]
        );
        assert!(page.unparsable_notes.is_empty());
        assert_eq!(page.last_seen_time, date("2026-01-02T00:00:00Z"));
    }

    #[test]
    fn test_deserialize_note_ids() {
        let page: NotificationIdsResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/notifications/note_ids.json"
        ))
        .expect("the page parses");
        assert_eq!(
            page.ids,
            [
                NotificationId(10_000_000_003),
                NotificationId(10_000_000_002),
                NotificationId(10_000_000_001),
            ]
        );
        assert!(page.unparsable_notes.is_empty());
        assert_eq!(page.last_seen_time, date("2026-01-02T00:00:00Z"));
    }

    /// Fetching a note that doesn't exist is a success with no notes.
    #[test]
    fn test_deserialize_note_not_found() {
        let page = page(include_str!(
            "../../tests/wpcom/notifications/note_not_found.json"
        ));
        assert!(page.notes.is_empty());
        assert!(page.unparsable_notes.is_empty());
        assert_eq!(page.last_seen_time, date("2026-01-02T00:00:00Z"));
    }

    #[rstest]
    #[case::cut_short(r#"{"last_seen_time":1767312000,"notes":[],"incomplete":true}"#, true)]
    #[case::whole(r#"{"last_seen_time":1767312000,"notes":[]}"#, false)]
    fn test_a_page_says_when_the_server_cut_it_short(#[case] json: &str, #[case] expected: bool) {
        assert_eq!(page(json).incomplete, expected);
        let with_json: NotificationsWithJsonResponse =
            serde_json::from_str(json).expect("the page parses");
        assert_eq!(with_json.incomplete, expected);
    }

    /// A note that can't be parsed is listed with whatever of its ID and type could be parsed, and
    /// doesn't fail the notes around it.
    #[test]
    fn test_one_unparsable_note_does_not_fail_the_page() {
        let mut no_read_state = minimal_note();
        no_read_state["id"] = json!(10000000002u64);
        no_read_state
            .as_object_mut()
            .expect("an object")
            .remove("read");
        let mut first = minimal_note();
        first["id"] = json!(10000000003u64);
        let page = page(
            &json!({
                "last_seen_time": "1767312000",
                "notes": [
                    first,
                    no_read_state,
                    { "id": "not a number", "type": "example_type" },
                    "not a note",
                    minimal_note()
                ]
            })
            .to_string(),
        );

        let ids: Vec<_> = page.notes.iter().map(|note| note.id).collect();
        assert_eq!(
            ids,
            [
                NotificationId(10_000_000_003),
                NotificationId(10_000_000_001)
            ]
        );
        let unparsable: Vec<_> = page
            .unparsable_notes
            .iter()
            .map(|note| (note.id, note.note_type.as_deref()))
            .collect();
        assert_eq!(
            unparsable,
            [
                (Some(NotificationId(10_000_000_002)), Some("like")),
                (None, Some("example_type")),
                (None, None)
            ]
        );
        assert!(
            page.unparsable_notes
                .iter()
                .all(|note| !note.error.is_empty())
        );
    }

    #[rstest]
    #[case(json!(0), Some(false))]
    #[case(json!(1), Some(true))]
    #[case(json!(2), None)]
    #[case(json!(true), None)]
    #[case(json!("1"), None)]
    fn test_read_state_is_sent_as_0_or_1(
        #[case] read: serde_json::Value,
        #[case] expected: Option<bool>,
    ) {
        let mut value = minimal_note();
        value["read"] = read;
        assert_eq!(note(value).ok().map(|note| note.read), expected);
    }

    /// A note's subject is an empty object when its builder didn't write one.
    #[test]
    fn test_subject_sent_as_an_empty_object() {
        let mut value = minimal_note();
        value["subject"] = json!({});
        assert!(note(value).expect("the note parses").subject.is_empty());

        let mut value = minimal_note();
        value["subject"] = json!({ "text": "not a list" });
        assert!(note(value).is_err());
    }

    /// A blogging prompt's block marks itself with `prompt` among its IDs, and sends its site's
    /// ID as text.
    #[test]
    fn test_ids_as_text_and_the_prompt_flag() {
        let mut value = minimal_note();
        value["body"] = json!([ {
            "text": "",
            "actions": { "answer-prompt": true },
            "meta": { "ids": { "prompt": true, "site": "801", "order": "901" } }
        } ]);
        let note = note(value).expect("the note parses");
        let ids = note.body[0]
            .meta
            .as_ref()
            .and_then(|meta| meta.ids.as_ref())
            .expect("ids");
        assert_eq!(ids.site, Some(WpComSiteId(801)));
        assert_eq!(ids.prompt, Some(true));
        assert_eq!(ids.other, HashMap::from([("order".to_string(), 901)]));
    }

    #[rstest]
    #[case(json!({ "site": "not a number" }))]
    #[case(json!({ "site": true }))]
    #[case(json!({ "prompt": 1 }))]
    fn test_ids_that_fail_the_note(#[case] ids: serde_json::Value) {
        let mut value = minimal_note();
        value["meta"] = json!({ "ids": ids });
        assert!(note(value).is_err());
    }

    /// A range's indices are `[start, end]`.
    #[rstest]
    #[case(json!([3, 7]), true)]
    #[case(json!([3]), false)]
    #[case(json!([3, 7, 9]), false)]
    #[case(json!("3,7"), false)]
    fn test_range_indices(#[case] indices: serde_json::Value, #[case] parses: bool) {
        let mut value = minimal_note();
        value["subject"] =
            json!([ { "text": "", "ranges": [ { "type": "b", "indices": indices } ] } ]);
        assert_eq!(note(value).is_ok(), parses);
    }

    /// The last-seen time comes as a number or as text of seconds since 1970.
    #[rstest]
    #[case(json!(1767312000))]
    #[case(json!("1767312000"))]
    fn test_last_seen_time(#[case] last_seen_time: serde_json::Value) {
        let page: NotificationsResponse =
            serde_json::from_value(json!({ "last_seen_time": last_seen_time, "notes": [] }))
                .expect("the page parses");
        assert_eq!(page.last_seen_time, date("2026-01-02T00:00:00Z"));
    }

    /// A post with no date, sent as `null`, empty or as WordPress's zero date, has no date
    /// rather than failing its note.
    #[rstest]
    #[case(json!(null))]
    #[case(json!(""))]
    #[case(json!("0000-00-00 00:00:00"))]
    fn test_a_post_with_no_date(#[case] post_date: serde_json::Value) {
        let mut value = minimal_note();
        value["meta"] = json!({
            "post": {
                "title": "Hello World",
                "url": "https://example.com/2026/01/02/hello-world/",
                "date": post_date,
                "author_name": "Alex Author"
            }
        });
        let note = note(value).expect("the note parses");
        let post = note
            .meta
            .and_then(|meta| meta.post)
            .expect("the post context");
        assert_eq!(post.date, None);
    }

    #[rstest]
    #[case(
        r#"invalid type: string "Sam Example \"wrote\"", expected u64 at line 12 column 345"#,
        r#"invalid type: string "…", expected u64 at line 12 column 345"#
    )]
    #[case(
        "invalid value: integer `2`, expected 0 or 1",
        "invalid value: integer `…`, expected 0 or 1"
    )]
    #[case("missing field `read`", "missing field `read`")]
    #[case(
        "field `site` is text that isn't an ID",
        "field `site` is text that isn't an ID"
    )]
    fn test_an_error_without_the_note_values(#[case] message: &str, #[case] expected: &str) {
        assert_eq!(without_values(message), expected);
    }

    /// The error a page gives for a note it couldn't parse doesn't repeat the note's text.
    #[test]
    fn test_an_unparsable_note_error_leaves_out_its_text() {
        let mut value = minimal_note();
        // serde quotes a string it didn't expect, so this would put the text in the error.
        value["read"] = json!("Sam Example wrote about Hello World");
        let page = page(&json!({ "last_seen_time": 0, "notes": [value] }).to_string());
        let [unparsable] = &page.unparsable_notes[..] else {
            panic!("Expected one note that couldn't be parsed");
        };
        assert!(
            !unparsable.error.contains("Sam Example"),
            "{:?} repeats the note's text",
            unparsable.error
        );
    }

    #[test]
    fn test_the_unseen_flag() {
        let flag: WpComUnseenNotes =
            serde_json::from_value(json!({ "has_unseen_notes": true })).expect("the answer parses");
        assert!(flag.has_unseen_notes);
        // A missing flag is an error, not a clear bell.
        assert!(serde_json::from_value::<WpComUnseenNotes>(json!({})).is_err());
    }

    #[test]
    fn test_kinds_read_and_write_their_names() {
        assert_eq!(
            NotificationType::from("comment_like"),
            NotificationType::CommentLike
        );
        assert_eq!(
            NotificationType::from("example_type").as_str(),
            "example_type"
        );
        assert_eq!(
            serde_json::to_value(NotificationActionKind::ReplyToComment).expect("serializes"),
            json!("replyto-comment")
        );
        assert_eq!(
            serde_json::from_value::<NotificationRangeKind>(json!("a")).expect("deserializes"),
            NotificationRangeKind::Anchor
        );
    }
}
