//! How to show a note: one of five layouts, built from the note context and modelled on
//! WordPress.com's web notifications panel.

use super::{
    NotificationActionKind, NotificationActor, NotificationBlock, NotificationBlockKind,
    NotificationIds, NotificationMeta, NotificationParentComment, NotificationPostContext,
    NotificationRangeId, NotificationRangeKind, NotificationSiteContext, NotificationText,
    NotificationType, WpComNotification,
    styled_text::{
        names_its_site, notification_block_styled_paragraphs, notification_text_styled_paragraphs,
    },
};
use crate::{
    date::WpGmtDateTime,
    wp_com::{WpComSiteId, styled_text::StyledParagraph},
};
use wp_localization::{MessageBundle, WpMessages, WpSupportsLocalization};
use wp_localization_macro::WpDeriveLocalizable;

// The Noticons characters the server sets on a fediverse interaction note: a star for a like,
// and a reblog icon for a repost.
const STAR_NOTICON: &str = "\u{f408}";
const REBLOG_NOTICON: &str = "\u{f805}";

/// Picks the layout for a note and builds it. The layouts are modelled on WordPress.com's web
/// notifications panel.
///
/// A note needs its note context (`include_context` when it was fetched) to get any layout but
/// the notice. Without the person it's from, it's shown as a
/// [`NotificationLayoutContent::Notice`] built from its header and body, and
/// [`NotificationLayout::fallback`] says why. This never fails.
///
/// The content also needs the note's header and body (`include_body`). The title and preview don't.
#[uniffi::export]
pub fn notification_layout(note: &WpComNotification) -> NotificationLayout {
    let preview = preview(note);
    let Some((meta, actor)) = note
        .meta
        .as_ref()
        .and_then(|meta| meta.actor.as_ref().map(|actor| (meta, actor)))
    else {
        return NotificationLayout {
            title: note.title.clone().map(NotificationLayoutText::from),
            preview,
            content: NotificationLayoutContent::Notice {
                layout: notice_from_blocks(note),
            },
            fallback: Some(NotificationLayoutFallback::NoContext),
        };
    };
    let title = context_title(note);
    let mut fallback = None;
    let content = match &note.note_type {
        NotificationType::Comment => NotificationLayoutContent::Comment {
            layout: comment(note, meta, actor),
        },
        NotificationType::Automattcher => {
            let mentions_post = meta.post.is_some()
                && meta.site.is_some()
                && meta.ids.as_ref().and_then(|ids| ids.comment).is_none();
            if mentions_post {
                NotificationLayoutContent::NewPost {
                    layout: new_post(note, meta),
                }
            } else {
                NotificationLayoutContent::Comment {
                    layout: comment(note, meta, actor),
                }
            }
        }
        NotificationType::Like | NotificationType::CommentLike | NotificationType::Reblog => {
            NotificationLayoutContent::Reactions {
                layout: reactions(note, meta, title.as_ref()),
            }
        }
        NotificationType::Follow
        | NotificationType::ActivityPubFollowed
        | NotificationType::ActivityPubInteraction => NotificationLayoutContent::Follow {
            layout: NotificationFollowLayout {
                site: header_site(&note.header),
                reactions: reactions(note, meta, title.as_ref()),
            },
        },
        NotificationType::NewPost => NotificationLayoutContent::NewPost {
            layout: new_post(note, meta),
        },
        _ => {
            fallback = Some(NotificationLayoutFallback::NoLayoutForType);
            NotificationLayoutContent::Notice {
                layout: notice(note, meta),
            }
        }
    };
    NotificationLayout {
        title,
        preview,
        content,
        fallback,
    }
}

/// How to show a note. Build it with [`notification_layout`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationLayout {
    /// The title above the note, such as "12 likes on your post". `None` when the note has no
    /// title and the library writes none for its type.
    pub title: Option<NotificationLayoutText>,
    /// A line to show under the note in a list: the second line of a `comment` or `automattcher`
    /// note's subject, the liked comment, or the post's title. Text the API wrote.
    pub preview: Option<String>,
    pub content: NotificationLayoutContent,
    /// Why the note is shown as a notice rather than in a layout of its own. `None` for a note
    /// in its own layout.
    pub fallback: Option<NotificationLayoutFallback>,
}

/// The note's content, in one of five layouts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationLayoutContent {
    /// A comment, under the comment it replies to. For a comment note, and for a mention that
    /// doesn't get [`Self::NewPost`], such as one in a comment.
    Comment { layout: NotificationCommentLayout },
    /// People who liked or reblogged a post or comment.
    Reactions { layout: NotificationReactionsLayout },
    /// People who subscribed to a site, or followed or interacted from the fediverse.
    Follow { layout: NotificationFollowLayout },
    /// A post: a new post on a site the user follows, or a post that mentions them.
    NewPost { layout: NotificationNewPostLayout },
    /// Anything else: a headline over the note's body.
    Notice { layout: NotificationNoticeLayout },
}

/// Why a note is shown as a [`NotificationLayoutContent::Notice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum NotificationLayoutFallback {
    /// The note context names no person the note is from, such as when the note context wasn't
    /// asked for. The notice is the note's header and its whole body.
    NoContext,
    /// The note's type has no layout of its own.
    NoLayoutForType,
}

/// Text to show: either what the API wrote, or a label the library wrote.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationLayoutText {
    /// Text the API wrote, as it sent it.
    Text { text: String },
    /// A label to show in the user's language: pass it to `localize_notification_label`.
    Label { label: NotificationLabel },
}

impl From<String> for NotificationLayoutText {
    fn from(text: String) -> Self {
        Self::Text { text }
    }
}

impl From<NotificationLabel> for NotificationLayoutText {
    fn from(label: NotificationLabel) -> Self {
        Self::Label { label }
    }
}

/// A comment, under the comment it replies to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationCommentLayout {
    /// The post the comment is on, as a card above the thread.
    pub post: Option<NotificationPostCard>,
    /// The comment this one replies to, shown short above it.
    pub replied_to: Option<NotificationQuotedComment>,
    /// Who wrote the comment.
    pub commenter: NotificationActor,
    /// The time and follow offer beside the commenter's name.
    pub meta_line: NotificationMetaLine,
    /// A badge beside the commenter: `Pending` when the comment waits for approval.
    pub status: Option<NotificationLabel>,
    /// The comment itself, without the blocks about people.
    pub body: Vec<NotificationLayoutBlock>,
}

/// People who reacted to a post or comment.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationReactionsLayout {
    /// The post they reacted to, as a card.
    pub post: Option<NotificationPostCard>,
    /// The comment they reacted to.
    pub comment: Option<NotificationQuotedComment>,
    /// Whether the body is a list of people, to space evenly. True for likes, comment likes and
    /// subscribers.
    pub is_people_list: bool,
    /// A heading over the body. Text the API wrote. Never set for a list of people.
    pub heading: Option<String>,
    /// The people, and what the API wrote about them. Without the post's block when there's a
    /// card for it, and without the text blocks when [`Self::others`] is set.
    pub body: Vec<NotificationLayoutBlock>,
    /// A line for the people the body doesn't list: the API lists ten at most. `None` when the
    /// body lists no one, such as in a note fetched without its body.
    pub others: Option<NotificationOthers>,
}

/// The people a list leaves out.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationOthers {
    /// How many people aren't listed.
    pub count: u64,
    /// The line to show, such as "And 3 others liked your post.".
    pub label: NotificationLabel,
    /// Where the line leads: the first link in the note's first body block that isn't about a
    /// person, or else the note's address.
    pub url: Option<String>,
}

/// People who subscribed or followed, under the site they did it on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationFollowLayout {
    /// The site, as a card above the people.
    pub site: Option<NotificationSiteCard>,
    pub reactions: NotificationReactionsLayout,
}

/// A post.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationNewPostLayout {
    /// What's above the post's title: its site and author, or a headline.
    pub byline: Option<NotificationNewPostByline>,
    /// The post's title, linking to it.
    pub post: Option<NotificationPostLink>,
    /// The post's content, without the block about its author when only one person is behind
    /// the note.
    pub body: Vec<NotificationLayoutBlock>,
}

/// What's above a post's title.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationNewPostByline {
    /// The site, linking to [`NotificationSiteContext::url`], with the author and time below it.
    Site {
        site: NotificationSiteContext,
        /// Who wrote the post. `None` when the API sent no name.
        author: Option<NotificationActor>,
        meta_line: NotificationMetaLine,
    },
    /// The note's headline, when it has no post or no site.
    Headline { headline: NotificationHeadline },
}

/// A post's title, linking to the post.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationPostLink {
    /// Text the API wrote. `None` when the post has no title.
    pub title: Option<String>,
    pub url: String,
}

/// A headline, the post or comment the note is about, and the note's body.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationNoticeLayout {
    pub headline: Option<NotificationHeadline>,
    /// The post the note is about, as a card.
    pub post: Option<NotificationPostCard>,
    /// The comment the note is about.
    pub comment: Option<NotificationQuotedComment>,
    /// The note's body. For a note with note context, without the block about the person when
    /// only one person is behind the note, and without the post's block when there's a card
    /// for it.
    pub body: Vec<NotificationLayoutBlock>,
}

/// The line at the top of a note.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationHeadline {
    /// The note context's one-line summary, beside the note's icon.
    Summary {
        /// The note's icon, usually the avatar of who it's from.
        icon: Option<String>,
        /// Where the icon leads: the person's WordPress.com profile, or else the website they
        /// gave.
        actor_url: Option<String>,
        /// The summary, which the API wrote, with its people and posts linked.
        summary: Vec<StyledParagraph>,
        meta_line: NotificationMetaLine,
    },
    /// A card for the site the note's header names.
    Site { card: NotificationSiteCard },
    /// The note's header, as the API wrote it: the paragraphs of its lines, in order. A line with
    /// nothing to show has none, and a header with no paragraphs gives no headline.
    Header { paragraphs: Vec<StyledParagraph> },
}

/// The time a note happened, and an offer to follow the one person behind it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationMetaLine {
    /// When the note happened. A time at the very start of 1970 means the note has no date.
    pub timestamp: WpGmtDateTime,
    /// Where the time leads.
    pub url: Option<String>,
    /// Set when one person is behind a note that isn't a comment note, and the note offers to
    /// follow their site.
    pub follow: Option<NotificationFollowOffer>,
}

/// An offer to follow a person's site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct NotificationFollowOffer {
    pub site_id: WpComSiteId,
    /// Whether the user follows the site already.
    pub is_following: bool,
}

/// A card for the post a note is about, linking to it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationPostCard {
    /// Text the API wrote. `None` when the post has no title.
    pub title: Option<String>,
    pub url: String,
    /// The post's site, shown with the title. When it's `None`, the card is only the title,
    /// and has no author or date.
    pub site: Option<NotificationSiteContext>,
    pub author_name: Option<String>,
    pub author_avatar: Option<String>,
    /// When the post was published.
    pub date: Option<WpGmtDateTime>,
}

/// A card for a site, from the first line of a note's header.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationSiteCard {
    /// The site's name.
    pub name: String,
    pub icon: Option<String>,
    /// The site's address. The card leads here, or to the post when there is one.
    pub url: String,
    /// A post on the site the header's second line names, shown under the site.
    pub post: Option<NotificationPostLink>,
}

/// A comment shown above or beside a note: the one a reply answers, or the one people liked.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationQuotedComment {
    pub author_name: Option<String>,
    pub author_avatar: Option<String>,
    pub author_url: Option<String>,
    /// When the comment was written.
    pub date: Option<WpGmtDateTime>,
    pub url: String,
    /// The start of the comment, as its author wrote it. The API cuts a long comment at the end
    /// of a block, after about 400 characters.
    pub content: Vec<StyledParagraph>,
    /// How much of the comment to show.
    pub style: NotificationQuoteStyle,
    /// A label for screen readers, such as "In reply to Sam".
    pub accessibility_label: Option<NotificationLabel>,
}

/// How much of a quoted comment to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum NotificationQuoteStyle {
    /// A small preview on one or two lines, with its author's name and time on one line.
    Preview,
    /// The comment, to cut at a word after about 300 characters.
    Excerpt,
}

/// A block of a note's body, with what it is and its text as paragraphs.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationLayoutBlock {
    pub role: NotificationBlockRole,
    pub block: NotificationBlock,
    /// The block's text as paragraphs to show.
    pub paragraphs: Vec<StyledParagraph>,
}

/// What a body block is, by what it refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum NotificationBlockRole {
    /// Text.
    Text,
    /// The user's own reply to the comment.
    Reply,
    /// A blogging prompt.
    Prompt,
    Comment,
    Post,
    /// A person.
    User,
    /// A block of a type this version doesn't know.
    Other,
}

/// A label the library writes for a note.
///
/// Show it with `localize_notification_label(value, locale)`, which returns it in the given
/// language, or English when there's no translation yet. Swift has `localizedText`, and Kotlin
/// `localizedDescription()`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum, WpDeriveLocalizable)]
pub enum NotificationLabel {
    /// "Likes".
    Likes,
    /// "12 likes on your comment".
    LikesOnYourComment { count: u64 },
    /// "12 likes on your post".
    LikesOnYourPost { count: u64 },
    /// "12 people subscribed".
    PeopleSubscribed { count: u64 },
    /// "Subscribers".
    Subscribers,
    /// "Followers".
    Followers,
    /// "Reposts".
    Reposts,
    /// "And 3 others liked your comment."
    OthersLikedYourComment { count: u64 },
    /// "And 3 others subscribed."
    OthersSubscribed { count: u64 },
    /// "And 3 others liked your post."
    OthersLikedYourPost { count: u64 },
    /// "In reply to Sam".
    InReplyTo { name: String },
    /// "Pending", for a comment waiting for approval.
    Pending,
}

impl WpSupportsLocalization for NotificationLabel {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            Self::Likes => WpMessages::notification_likes(),
            Self::LikesOnYourComment { count } => {
                WpMessages::notification_likes_on_your_comment(*count)
            }
            Self::LikesOnYourPost { count } => WpMessages::notification_likes_on_your_post(*count),
            Self::PeopleSubscribed { count } => WpMessages::notification_people_subscribed(*count),
            Self::Subscribers => WpMessages::notification_subscribers(),
            Self::Followers => WpMessages::notification_followers(),
            Self::Reposts => WpMessages::notification_reposts(),
            Self::OthersLikedYourComment { count } => {
                WpMessages::notification_others_liked_your_comment(*count)
            }
            Self::OthersSubscribed { count } => WpMessages::notification_others_subscribed(*count),
            Self::OthersLikedYourPost { count } => {
                WpMessages::notification_others_liked_your_post(*count)
            }
            Self::InReplyTo { name } => WpMessages::notification_in_reply_to(name.as_str()),
            Self::Pending => WpMessages::notification_pending(),
        }
    }
}

/// The title for a note with note context.
fn context_title(note: &WpComNotification) -> Option<NotificationLayoutText> {
    let count = note
        .meta
        .as_ref()
        .and_then(|meta| meta.actor_count)
        .filter(|count| *count > 0);
    let label = match &note.note_type {
        NotificationType::Like => Some(count.map_or(NotificationLabel::Likes, |count| {
            NotificationLabel::LikesOnYourPost { count }
        })),
        NotificationType::CommentLike => Some(count.map_or(NotificationLabel::Likes, |count| {
            NotificationLabel::LikesOnYourComment { count }
        })),
        NotificationType::Follow => Some(count.map_or(NotificationLabel::Subscribers, |count| {
            NotificationLabel::PeopleSubscribed { count }
        })),
        NotificationType::ActivityPubFollowed => Some(NotificationLabel::Followers),
        NotificationType::ActivityPubInteraction => match note.noticon.as_str() {
            STAR_NOTICON => Some(NotificationLabel::Likes),
            REBLOG_NOTICON => Some(NotificationLabel::Reposts),
            _ => None,
        },
        _ => None,
    };
    label
        .map(NotificationLayoutText::from)
        .or_else(|| note.title.clone().map(NotificationLayoutText::from))
}

fn preview(note: &WpComNotification) -> Option<String> {
    let meta = note.meta.as_ref();
    let text = match &note.note_type {
        NotificationType::Comment | NotificationType::Automattcher => {
            note.subject.get(1).map(|line| &line.text)
        }
        NotificationType::CommentLike => meta
            .and_then(|meta| meta.parent_comment.as_ref())
            .map(|comment| &comment.text),
        _ => meta
            .and_then(|meta| meta.post.as_ref())
            .map(|post| &post.title),
    };
    text.and_then(|text| non_empty(text))
}

fn comment(
    note: &WpComNotification,
    meta: &NotificationMeta,
    actor: &NotificationActor,
) -> NotificationCommentLayout {
    let replied_to = meta.parent_comment.as_ref().map(|parent| {
        let mut quoted = quoted_comment(parent, NotificationQuoteStyle::Preview);
        quoted.accessibility_label =
            (!parent.author_name.is_empty()).then(|| NotificationLabel::InReplyTo {
                name: parent.author_name.clone(),
            });
        quoted
    });
    NotificationCommentLayout {
        post: post_card(meta),
        replied_to,
        commenter: actor.clone(),
        meta_line: meta_line(note),
        status: is_pending_approval(note).then_some(NotificationLabel::Pending),
        body: body(note, Hide::PEOPLE),
    }
}

fn reactions(
    note: &WpComNotification,
    meta: &NotificationMeta,
    title: Option<&NotificationLayoutText>,
) -> NotificationReactionsLayout {
    let has_post_card = meta.post.is_some();
    // Likes and new subscribers list the people.
    let people_list: Option<fn(u64) -> NotificationLabel> = match &note.note_type {
        NotificationType::Like => Some(|count| NotificationLabel::OthersLikedYourPost { count }),
        NotificationType::CommentLike => {
            Some(|count| NotificationLabel::OthersLikedYourComment { count })
        }
        NotificationType::Follow => Some(|count| NotificationLabel::OthersSubscribed { count }),
        _ => None,
    };
    let Some(others_label) = people_list else {
        let heading = meta
            .heading
            .clone()
            .or_else(|| note.title.clone())
            .filter(|heading| match title {
                Some(NotificationLayoutText::Text { text }) => heading != text,
                // The title is a label, so a heading that's only the note's own title would say
                // it again in the API's words.
                Some(NotificationLayoutText::Label { .. }) => {
                    meta.heading.is_some() && note.title.as_ref() != Some(heading)
                }
                None => true,
            });
        return NotificationReactionsLayout {
            post: post_card(meta),
            comment: meta
                .parent_comment
                .as_ref()
                .map(|comment| quoted_comment(comment, NotificationQuoteStyle::Excerpt)),
            is_people_list: false,
            heading,
            body: body(
                note,
                Hide {
                    post: has_post_card,
                    ..Hide::NOTHING
                },
            ),
            others: None,
        };
    };

    let people = note
        .body
        .iter()
        .filter(|block| block.kind == Some(NotificationBlockKind::User))
        .count() as u64;
    let others = meta.actor_count.unwrap_or(0).saturating_sub(people);
    // Without anyone listed, such as in a note fetched without its body, there are no "others".
    let others = (people > 0 && others > 0).then(|| NotificationOthers {
        count: others,
        label: others_label(others),
        url: note
            .body
            .iter()
            .find(|block| block.kind != Some(NotificationBlockKind::User))
            .and_then(|block| block.ranges.iter().find_map(|range| range.url.clone()))
            .or_else(|| non_empty(&note.url)),
    });
    NotificationReactionsLayout {
        post: post_card(meta),
        comment: meta
            .parent_comment
            .as_ref()
            .map(|comment| quoted_comment(comment, NotificationQuoteStyle::Preview)),
        is_people_list: true,
        heading: None,
        body: body(
            note,
            Hide {
                post: has_post_card,
                text: others.is_some(),
                ..Hide::NOTHING
            },
        ),
        others,
    }
}

fn new_post(note: &WpComNotification, meta: &NotificationMeta) -> NotificationNewPostLayout {
    let byline = match (&meta.post, &meta.site) {
        (Some(_), Some(site)) => Some(NotificationNewPostByline::Site {
            site: site.clone(),
            author: meta.actor.clone().filter(|actor| !actor.name.is_empty()),
            meta_line: meta_line(note),
        }),
        _ => headline(note).map(|headline| NotificationNewPostByline::Headline { headline }),
    };
    NotificationNewPostLayout {
        byline,
        post: meta.post.as_ref().map(|post| NotificationPostLink {
            title: non_empty(&post.title),
            url: post.url.clone(),
        }),
        body: body(
            note,
            Hide {
                people: meta.actor_count == Some(1),
                ..Hide::NOTHING
            },
        ),
    }
}

fn notice(note: &WpComNotification, meta: &NotificationMeta) -> NotificationNoticeLayout {
    NotificationNoticeLayout {
        headline: headline(note),
        post: post_card(meta),
        comment: meta
            .parent_comment
            .as_ref()
            .map(|comment| quoted_comment(comment, NotificationQuoteStyle::Excerpt)),
        body: body(
            note,
            Hide {
                people: meta.actor_count == Some(1),
                post: meta.post.is_some(),
                ..Hide::NOTHING
            },
        ),
    }
}

/// A note without note context: its header over its whole body.
fn notice_from_blocks(note: &WpComNotification) -> NotificationNoticeLayout {
    NotificationNoticeLayout {
        headline: header_lines(&note.header),
        post: None,
        comment: None,
        body: body(note, Hide::NOTHING),
    }
}

fn headline(note: &WpComNotification) -> Option<NotificationHeadline> {
    let meta = note.meta.as_ref();
    let actor = meta.and_then(|meta| meta.actor.as_ref());
    let summary = meta.and_then(|meta| meta.summary.as_ref());
    if let (Some(actor), Some(summary)) = (actor, summary) {
        return Some(NotificationHeadline::Summary {
            icon: non_empty(&note.icon),
            actor_url: actor.url.clone(),
            summary: notification_text_styled_paragraphs(summary),
            meta_line: meta_line(note),
        });
    }
    header_site(&note.header)
        .map(|card| NotificationHeadline::Site { card })
        .or_else(|| header_lines(&note.header))
}

fn header_lines(header: &[NotificationText]) -> Option<NotificationHeadline> {
    let paragraphs: Vec<StyledParagraph> = header
        .iter()
        .flat_map(notification_text_styled_paragraphs)
        .collect();
    (!paragraphs.is_empty()).then_some(NotificationHeadline::Header { paragraphs })
}

/// The site a note's header names in its first line, with the post its second line links to.
fn header_site(header: &[NotificationText]) -> Option<NotificationSiteCard> {
    let site_line = header.first()?;
    let range = site_line.ranges.first()?;
    let url = range.url.clone()?;
    let is_site = match &range.kind {
        NotificationRangeKind::Site => true,
        NotificationRangeKind::User => names_its_site(range),
        _ => false,
    };
    if site_line.text.is_empty() || !is_site {
        return None;
    }
    let post = header.get(1).and_then(|post_line| {
        let url = post_line
            .ranges
            .iter()
            .find_map(|range| range.url.clone())?;
        let title = non_empty(&post_line.text)?;
        Some(NotificationPostLink {
            title: Some(title),
            url,
        })
    });
    Some(NotificationSiteCard {
        name: site_line.text.clone(),
        icon: site_line
            .media
            .first()
            .and_then(|medium| medium.url.clone()),
        url,
        post,
    })
}

fn post_card(meta: &NotificationMeta) -> Option<NotificationPostCard> {
    let post: &NotificationPostContext = meta.post.as_ref()?;
    let site = meta.site.clone();
    let has_site = site.is_some();
    Some(NotificationPostCard {
        title: non_empty(&post.title),
        url: post.url.clone(),
        site,
        author_name: non_empty(&post.author_name).filter(|_| has_site),
        author_avatar: post.author_avatar.clone().filter(|_| has_site),
        date: post.date.filter(|_| has_site),
    })
}

fn quoted_comment(
    comment: &NotificationParentComment,
    style: NotificationQuoteStyle,
) -> NotificationQuotedComment {
    NotificationQuotedComment {
        author_name: non_empty(&comment.author_name),
        author_avatar: comment.author_avatar.clone(),
        author_url: comment.author_url.clone(),
        date: comment.date,
        url: comment.url.clone(),
        content: notification_block_styled_paragraphs(&comment.content),
        style,
        accessibility_label: None,
    }
}

fn meta_line(note: &WpComNotification) -> NotificationMetaLine {
    NotificationMetaLine {
        timestamp: note.timestamp,
        url: non_empty(&note.url),
        follow: follow_offer(note),
    }
}

/// `None` for an empty text, which the API sends for a value it doesn't have.
fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

/// An offer to follow the one person behind a note, from the first block about a person.
fn follow_offer(note: &WpComNotification) -> Option<NotificationFollowOffer> {
    if note.note_type == NotificationType::Comment
        || note.meta.as_ref().and_then(|meta| meta.actor_count) != Some(1)
    {
        return None;
    }
    let person = note
        .body
        .iter()
        .find(|block| role(note, block) == NotificationBlockRole::User)?;
    let site_id = person.meta.as_ref()?.ids.as_ref()?.site?;
    let follow = person
        .actions
        .iter()
        .find(|action| action.kind == NotificationActionKind::Follow)?;
    Some(NotificationFollowOffer {
        site_id,
        is_following: follow.is_on,
    })
}

/// Whether a comment note's comment waits for approval, as the note says it was when fetched.
fn is_pending_approval(note: &WpComNotification) -> bool {
    if note.note_type != NotificationType::Comment {
        return false;
    }
    let Some(actions) = note
        .body
        .iter()
        .rev()
        .find(|block| !block.actions.is_empty())
        .map(|block| &block.actions)
    else {
        return false;
    };
    let is_on = |kind: NotificationActionKind| {
        actions
            .iter()
            .find(|action| action.kind == kind)
            .map(|action| action.is_on)
    };
    // A comment in spam or in the trash isn't approved either, but it doesn't wait for approval.
    is_on(NotificationActionKind::ApproveComment) == Some(false)
        && is_on(NotificationActionKind::SpamComment) != Some(true)
        && is_on(NotificationActionKind::TrashComment) != Some(true)
}

/// Which body blocks to leave out.
#[derive(Clone, Copy)]
struct Hide {
    people: bool,
    post: bool,
    text: bool,
}

impl Hide {
    const NOTHING: Self = Self {
        people: false,
        post: false,
        text: false,
    };
    const PEOPLE: Self = Self {
        people: true,
        ..Self::NOTHING
    };
}

fn body(note: &WpComNotification, hide: Hide) -> Vec<NotificationLayoutBlock> {
    note.body
        .iter()
        .filter_map(|block| {
            let role = role(note, block);
            let hidden = match role {
                NotificationBlockRole::User => hide.people,
                NotificationBlockRole::Post => hide.post,
                NotificationBlockRole::Text => hide.text,
                _ => false,
            };
            (!hidden).then(|| NotificationLayoutBlock {
                role,
                block: block.clone(),
                paragraphs: notification_block_styled_paragraphs(block),
            })
        })
        .collect()
}

/// What a block is: what its IDs refer to, or else its type.
fn role(note: &WpComNotification, block: &NotificationBlock) -> NotificationBlockRole {
    let mut role = match &block.kind {
        None => NotificationBlockRole::Text,
        Some(NotificationBlockKind::User) => NotificationBlockRole::User,
        Some(NotificationBlockKind::Comment) => NotificationBlockRole::Comment,
        Some(NotificationBlockKind::Post) => NotificationBlockRole::Post,
        Some(NotificationBlockKind::Other(_)) => NotificationBlockRole::Other,
    };
    let reply_comment = note
        .meta
        .as_ref()
        .and_then(|meta| meta.ids.as_ref())
        .and_then(|ids| ids.reply_comment);
    if let Some(reply_comment) = reply_comment
        && block.ranges.len() > 1
        && block.ranges[1].id
            == Some(NotificationRangeId::Id {
                id: reply_comment.0,
            })
    {
        role = NotificationBlockRole::Reply;
    }
    let Some(ids) = block.meta.as_ref().and_then(|meta| meta.ids.as_ref()) else {
        return role;
    };
    if has_no_ids(ids) {
        role
    } else if ids.prompt.is_some() {
        NotificationBlockRole::Prompt
    } else if ids.comment.is_some() {
        NotificationBlockRole::Comment
    } else if ids.post.is_some() {
        NotificationBlockRole::Post
    } else if ids.user.is_some() {
        NotificationBlockRole::User
    } else {
        role
    }
}

fn has_no_ids(ids: &NotificationIds) -> bool {
    ids.site.is_none()
        && ids.post.is_none()
        && ids.comment.is_none()
        && ids.user.is_none()
        && ids.parent_comment.is_none()
        && ids.reply_comment.is_none()
        && ids.prompt.is_none()
        && ids.other.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        comments::CommentId,
        wp_com::{
            notifications::{NotificationAction, NotificationActionKind},
            styled_text::TextRunStyle,
        },
    };
    use rstest::rstest;
    use serde_json::{Value, json};
    use wp_localization::{WpLocale, WpLocalizable};

    /// A note from `value`, with the fields every note has filled in where `value` leaves them
    /// out.
    fn note(value: Value) -> WpComNotification {
        let mut note = json!({
            "read": 0,
            "timestamp": "2026-01-03T10:20:30+00:00",
            "icon": "",
            "noticon": "",
            "url": "",
            "note_hash": 1,
            "subject": []
        });
        for (key, field) in value.as_object().expect("a note is an object") {
            note[key] = field.clone();
        }
        serde_json::from_value(note).expect("the note parses")
    }

    fn person(name: &str, user_id: u64, site_id: u64, following: Option<bool>) -> Value {
        let mut block = json!({
            "type": "user",
            "text": name,
            "ranges": [{ "type": "user", "indices": [0, name.encode_utf16().count()], "id": user_id }],
            "meta": { "ids": { "user": user_id, "site": site_id } }
        });
        if let Some(following) = following {
            block["actions"] = json!({ "follow": following });
        }
        block
    }

    fn actor(name: &str) -> Value {
        json!({ "name": name, "avatar": "https://avatar.example.com/a.png", "url": "https://sam.example.org" })
    }

    fn post_context() -> Value {
        json!({
            "title": "Winter garden",
            "url": "https://garden.example.com/winter",
            "date": "2026-01-02T03:04:05+00:00",
            "author_name": "Robin",
            "author_avatar": "https://avatar.example.com/r.png"
        })
    }

    fn site_context() -> Value {
        json!({ "name": "Garden Notes", "icon": "https://garden.example.com/icon.png", "url": "https://garden.example.com" })
    }

    fn summary() -> Value {
        json!({ "text": "Sam liked your post", "ranges": [{ "type": "user", "indices": [0, 3], "id": 701 }] })
    }

    fn label(text: &Option<NotificationLayoutText>) -> &NotificationLabel {
        match text {
            Some(NotificationLayoutText::Label { label }) => label,
            other => panic!("Expected a label, got {other:?}"),
        }
    }

    fn roles(body: &[NotificationLayoutBlock]) -> Vec<NotificationBlockRole> {
        body.iter().map(|block| block.role).collect()
    }

    /// The paragraphs' text, one paragraph per line.
    fn text(paragraphs: &[StyledParagraph]) -> String {
        paragraphs
            .iter()
            .map(|paragraph| {
                paragraph
                    .runs
                    .iter()
                    .map(|run| run.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn comment_note(parent: Value, approved: bool) -> WpComNotification {
        note(json!({
            "id": 10_000_000_001u64,
            "type": "comment",
            "title": "Comment",
            "timestamp": "2026-01-03T10:20:30+00:00",
            "url": "https://garden.example.com/winter#comment-3",
            "subject": [{ "text": "Sam replied" }, { "text": "Lovely photos" }],
            "body": [
                person("Sam", 701, 801, Some(false)),
                {
                    "text": "Lovely photos",
                    "meta": { "ids": { "comment": 3, "post": 20, "site": 801 } },
                    "actions": { "approve-comment": approved, "replyto-comment": false }
                }
            ],
            "meta": {
                "ids": { "site": 801, "post": 20, "comment": 3, "parent_comment": 2 },
                "actor": actor("Sam"),
                "actor_count": 1,
                "summary": summary(),
                "post": post_context(),
                "site": site_context(),
                "parent_comment": parent
            }
        }))
    }

    #[test]
    fn comment_shows_the_reply_under_the_comment_it_answers() {
        let parent = json!({
            "text": "First!",
            "content": { "text": "First!", "ranges": [{ "type": "b", "indices": [0, 5] }] },
            "author_name": "Robin",
            "date": "2026-01-02T03:04:05+00:00",
            "url": "https://garden.example.com/winter#comment-2"
        });
        let layout = notification_layout(&comment_note(parent, false));

        assert_eq!(layout.fallback, None);
        assert_eq!(
            layout.title,
            Some(NotificationLayoutText::Text {
                text: "Comment".to_string()
            })
        );
        assert_eq!(layout.preview.as_deref(), Some("Lovely photos"));
        let NotificationLayoutContent::Comment { layout } = layout.content else {
            panic!("Expected the comment layout");
        };
        let post = layout.post.expect("a card for the post");
        assert_eq!(post.title.as_deref(), Some("Winter garden"));
        assert_eq!(post.author_name.as_deref(), Some("Robin"));
        let replied_to = layout.replied_to.expect("the comment it replies to");
        assert_eq!(replied_to.style, NotificationQuoteStyle::Preview);
        assert_eq!(
            replied_to.accessibility_label,
            Some(NotificationLabel::InReplyTo {
                name: "Robin".to_string()
            })
        );
        assert_eq!(text(&replied_to.content), "First!");
        assert_eq!(replied_to.content[0].runs[0].styles, [TextRunStyle::Bold]);
        assert_eq!(layout.commenter.name, "Sam");
        assert_eq!(layout.status, Some(NotificationLabel::Pending));
        assert_eq!(roles(&layout.body), [NotificationBlockRole::Comment]);
        assert_eq!(
            layout.meta_line.follow, None,
            "A comment's own note never offers to follow"
        );
    }

    #[rstest]
    #[case("spam-comment")]
    #[case("trash-comment")]
    fn comment_in_spam_or_the_trash_is_not_pending(#[case] action: &str) {
        let mut note = comment_note(json!(null), false);
        note.body[1].actions.push(NotificationAction {
            kind: action.into(),
            is_on: true,
        });
        let NotificationLayoutContent::Comment { layout } = notification_layout(&note).content
        else {
            panic!("Expected the comment layout");
        };
        assert_eq!(layout.status, None);
    }

    #[test]
    fn comment_quotes_a_parent_whose_author_has_no_name() {
        let parent = json!({
            "text": "Plain words",
            "content": { "text": "Plain words" },
            "author_name": "",
            "date": null,
            "url": "https://garden.example.com/winter#comment-2"
        });
        let NotificationLayoutContent::Comment { layout } =
            notification_layout(&comment_note(parent, true)).content
        else {
            panic!("Expected the comment layout");
        };
        let replied_to = layout.replied_to.expect("the comment it replies to");
        assert_eq!(text(&replied_to.content), "Plain words");
        assert_eq!(replied_to.author_name, None);
        assert_eq!(
            replied_to.accessibility_label, None,
            "No name to say who it replies to"
        );
        assert_eq!(layout.status, None, "An approved comment isn't pending");
    }

    #[test]
    fn comment_without_a_parent_post_or_site() {
        let mut note = comment_note(json!(null), true);
        let meta = note.meta.as_mut().expect("the note has meta");
        meta.post = None;
        meta.site = None;
        let NotificationLayoutContent::Comment { layout } = notification_layout(&note).content
        else {
            panic!("Expected the comment layout");
        };
        assert_eq!(layout.post, None);
        assert_eq!(layout.replied_to, None);
    }

    #[test]
    fn comment_marks_the_users_own_reply() {
        let mut note = comment_note(json!(null), true);
        note.meta
            .as_mut()
            .expect("the note has meta")
            .ids
            .as_mut()
            .expect("the note has IDs")
            .reply_comment = Some(CommentId(4));
        note.body.push(
            serde_json::from_value(json!({
                "text": "You replied to this comment.",
                "ranges": [
                    { "type": "b", "indices": [0, 3] },
                    { "type": "comment", "indices": [4, 11], "id": 4 }
                ]
            }))
            .expect("the block parses"),
        );
        let NotificationLayoutContent::Comment { layout } = notification_layout(&note).content
        else {
            panic!("Expected the comment layout");
        };
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::Comment, NotificationBlockRole::Reply]
        );
    }

    fn likes_note(note_type: &str, actor_count: Option<u64>, people: usize) -> WpComNotification {
        note(likes_note_json(note_type, actor_count, people))
    }

    fn likes_note_json(note_type: &str, actor_count: Option<u64>, people: usize) -> Value {
        let mut body: Vec<Value> = (0..people)
            .map(|index| person(&format!("Person {index}"), 700 + index as u64, 800, None))
            .collect();
        body.push(json!({
            "text": "and others liked your post",
            "ranges": [{ "type": "link", "indices": [4, 10], "url": "https://garden.example.com/likes" }]
        }));
        body.push(
            json!({ "text": "Winter garden", "meta": { "ids": { "post": 20, "site": 801 } } }),
        );
        let mut meta = json!({
            "ids": { "site": 801, "post": 20 },
            "actor": actor("Person 0"),
            "heading": "Likes on Winter garden",
            "summary": summary(),
            "post": post_context(),
            "site": site_context()
        });
        if let Some(actor_count) = actor_count {
            meta["actor_count"] = json!(actor_count);
        }
        json!({
            "id": 10_000_000_002u64,
            "type": note_type,
            "title": "Likes",
            "url": "https://garden.example.com/winter",
            "body": body,
            "meta": meta
        })
    }

    #[test]
    fn likes_count_the_people_the_list_leaves_out() {
        let layout = notification_layout(&likes_note("like", Some(12), 2));

        assert_eq!(
            label(&layout.title),
            &NotificationLabel::LikesOnYourPost { count: 12 }
        );
        assert_eq!(layout.preview.as_deref(), Some("Winter garden"));
        let NotificationLayoutContent::Reactions { layout } = layout.content else {
            panic!("Expected the reactions layout");
        };
        assert!(layout.is_people_list);
        assert_eq!(layout.heading, None);
        assert!(layout.post.is_some());
        assert_eq!(
            layout.others,
            Some(NotificationOthers {
                count: 10,
                label: NotificationLabel::OthersLikedYourPost { count: 10 },
                url: Some("https://garden.example.com/likes".to_string()),
            })
        );
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::User, NotificationBlockRole::User],
            "The text is replaced by the count, and the post is on its card"
        );
    }

    #[test]
    fn likes_from_one_person_keep_the_text() {
        let layout = notification_layout(&likes_note("like", Some(1), 1));
        assert_eq!(
            label(&layout.title),
            &NotificationLabel::LikesOnYourPost { count: 1 }
        );
        let NotificationLayoutContent::Reactions { layout } = layout.content else {
            panic!("Expected the reactions layout");
        };
        assert_eq!(layout.others, None);
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::User, NotificationBlockRole::Text]
        );
    }

    #[test]
    fn likes_without_a_body_count_no_others() {
        let mut note = likes_note("like", Some(12), 2);
        note.body.clear();
        let layout = notification_layout(&note);
        assert_eq!(
            label(&layout.title),
            &NotificationLabel::LikesOnYourPost { count: 12 }
        );
        let NotificationLayoutContent::Reactions { layout } = layout.content else {
            panic!("Expected the reactions layout");
        };
        assert_eq!(layout.others, None);
    }

    #[rstest]
    #[case(None)]
    #[case(Some(0))]
    fn likes_without_a_count_are_titled_likes(#[case] actor_count: Option<u64>) {
        let layout = notification_layout(&likes_note("like", actor_count, 1));
        assert_eq!(label(&layout.title), &NotificationLabel::Likes);
        let NotificationLayoutContent::Reactions { layout } = layout.content else {
            panic!("Expected the reactions layout");
        };
        assert_eq!(layout.others, None);
    }

    #[test]
    fn comment_likes_quote_the_comment() {
        let mut note = likes_note("comment_like", Some(3), 1);
        let meta = note.meta.as_mut().expect("the note has meta");
        meta.post = None;
        meta.parent_comment = Some(
            serde_json::from_value(json!({
                "text": "Nice",
                "content": { "text": "Nice" },
                "author_name": "You",
                "date": null,
                "url": "https://garden.example.com/winter#comment-2"
            }))
            .expect("the comment parses"),
        );
        let layout = notification_layout(&note);
        assert_eq!(
            label(&layout.title),
            &NotificationLabel::LikesOnYourComment { count: 3 }
        );
        assert_eq!(layout.preview.as_deref(), Some("Nice"));
        let NotificationLayoutContent::Reactions { layout } = layout.content else {
            panic!("Expected the reactions layout");
        };
        let comment = layout.comment.expect("the liked comment");
        assert_eq!(comment.style, NotificationQuoteStyle::Preview);
        assert_eq!(comment.accessibility_label, None);
        assert_eq!(
            layout.others.map(|others| others.label),
            Some(NotificationLabel::OthersLikedYourComment { count: 2 })
        );
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::User, NotificationBlockRole::Post],
            "Without a card, the post's block stays"
        );
    }

    #[test]
    fn reblogs_show_a_heading_that_differs_from_the_title() {
        let mut note = likes_note("reblog", Some(5), 1);
        note.title = Some("Reblog".to_string());
        let layout = notification_layout(&note);
        assert_eq!(
            layout.title,
            Some(NotificationLayoutText::Text {
                text: "Reblog".to_string()
            })
        );
        let NotificationLayoutContent::Reactions { layout } = layout.content else {
            panic!("Expected the reactions layout");
        };
        assert!(!layout.is_people_list);
        assert_eq!(layout.heading.as_deref(), Some("Likes on Winter garden"));
        assert_eq!(layout.others, None, "Only lists of people count the rest");
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::User, NotificationBlockRole::Text]
        );

        note.meta.as_mut().expect("the note has meta").heading = None;
        let NotificationLayoutContent::Reactions { layout } = notification_layout(&note).content
        else {
            panic!("Expected the reactions layout");
        };
        assert_eq!(layout.heading, None, "The heading would repeat the title");
    }

    fn site_header() -> Value {
        json!([
            {
                "text": "Garden Notes",
                "ranges": [{ "type": "user", "indices": [0, 12], "id": 801, "site_id": 801, "url": "https://garden.example.com" }],
                "media": [{ "type": "image", "indices": [0, 0], "url": "https://garden.example.com/icon.png" }]
            },
            { "text": "Winter garden", "ranges": [{ "type": "post", "indices": [0, 13], "url": "https://garden.example.com/winter" }] }
        ])
    }

    #[test]
    fn follows_show_the_site_above_the_people() {
        let mut value = likes_note_json("follow", Some(7), 2);
        value["header"] = site_header();
        let layout = notification_layout(&note(value));

        assert_eq!(
            label(&layout.title),
            &NotificationLabel::PeopleSubscribed { count: 7 }
        );
        let NotificationLayoutContent::Follow { layout } = layout.content else {
            panic!("Expected the follow layout");
        };
        assert_eq!(
            layout.site,
            Some(NotificationSiteCard {
                name: "Garden Notes".to_string(),
                icon: Some("https://garden.example.com/icon.png".to_string()),
                url: "https://garden.example.com".to_string(),
                post: Some(NotificationPostLink {
                    title: Some("Winter garden".to_string()),
                    url: "https://garden.example.com/winter".to_string(),
                }),
            })
        );
        assert!(layout.reactions.is_people_list);
        assert_eq!(
            layout.reactions.others.map(|others| others.label),
            Some(NotificationLabel::OthersSubscribed { count: 5 })
        );
    }

    #[test]
    fn follows_without_a_count_are_titled_subscribers() {
        let layout = notification_layout(&likes_note("follow", None, 1));
        assert_eq!(label(&layout.title), &NotificationLabel::Subscribers);
    }

    #[rstest]
    #[case(
        "activitypub_followed_note",
        "\u{f801}",
        Some(NotificationLabel::Followers)
    )]
    #[case(
        "activitypub_interaction_note",
        "\u{f408}",
        Some(NotificationLabel::Likes)
    )]
    #[case(
        "activitypub_interaction_note",
        "\u{f805}",
        Some(NotificationLabel::Reposts)
    )]
    #[case("activitypub_interaction_note", "\u{f300}", None)]
    fn fediverse_notes_are_titled_by_what_happened(
        #[case] note_type: &str,
        #[case] noticon: &str,
        #[case] expected: Option<NotificationLabel>,
    ) {
        let mut note = likes_note(note_type, Some(2), 2);
        note.noticon = noticon.to_string();
        note.title = Some("Fediverse".to_string());
        let layout = notification_layout(&note);
        match expected {
            Some(expected) => assert_eq!(label(&layout.title), &expected),
            None => assert_eq!(
                layout.title,
                Some(NotificationLayoutText::Text {
                    text: "Fediverse".to_string()
                })
            ),
        }
        let NotificationLayoutContent::Follow { layout } = layout.content else {
            panic!("Expected the follow layout");
        };
        assert!(!layout.reactions.is_people_list);
        assert_eq!(layout.site, None, "The note's header names no site");
    }

    fn new_post_note(note_type: &str, comment_id: Option<i64>) -> WpComNotification {
        note(new_post_note_json(note_type, comment_id))
    }

    fn new_post_note_json(note_type: &str, comment_id: Option<i64>) -> Value {
        let mut ids = json!({ "site": 801, "post": 20 });
        if let Some(comment_id) = comment_id {
            ids["comment"] = json!(comment_id);
        }
        json!({
            "id": 10_000_000_003u64,
            "type": note_type,
            "title": "New Post",
            "icon": "https://avatar.example.com/r.png",
            "timestamp": "2026-01-03T10:20:30+00:00",
            "url": "https://garden.example.com/winter",
            "subject": [{ "text": "Robin published" }, { "text": "A mention" }],
            "body": [
                person("Robin", 702, 802, Some(true)),
                { "text": "The snow came early.", "meta": { "ids": { "site": 801, "post": 20 } } }
            ],
            "meta": {
                "ids": ids,
                "actor": actor("Robin"),
                "actor_count": 1,
                "summary": summary(),
                "post": post_context(),
                "site": site_context()
            }
        })
    }

    #[test]
    fn new_posts_show_the_site_author_and_title() {
        let layout = notification_layout(&new_post_note("new_post", None));
        assert_eq!(layout.fallback, None);
        let NotificationLayoutContent::NewPost { layout } = layout.content else {
            panic!("Expected the new post layout");
        };
        let Some(NotificationNewPostByline::Site {
            site,
            author,
            meta_line,
        }) = layout.byline
        else {
            panic!("Expected the site above the post");
        };
        assert_eq!(site.name, "Garden Notes");
        assert_eq!(author.map(|author| author.name).as_deref(), Some("Robin"));
        assert_eq!(
            meta_line.follow,
            Some(NotificationFollowOffer {
                site_id: WpComSiteId(802),
                is_following: true,
            })
        );
        assert_eq!(
            layout.post.and_then(|post| post.title).as_deref(),
            Some("Winter garden")
        );
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::Post],
            "The one author's block is left out"
        );
    }

    #[test]
    fn new_posts_without_a_site_show_the_headline() {
        let mut note = new_post_note("new_post", None);
        note.meta.as_mut().expect("the note has meta").site = None;
        let NotificationLayoutContent::NewPost { layout } = notification_layout(&note).content
        else {
            panic!("Expected the new post layout");
        };
        let Some(NotificationNewPostByline::Headline {
            headline: NotificationHeadline::Summary { summary, icon, .. },
        }) = layout.byline
        else {
            panic!("Expected the summary above the post");
        };
        assert_eq!(text(&summary), "Sam liked your post");
        assert_eq!(icon.as_deref(), Some("https://avatar.example.com/r.png"));
    }

    #[test]
    fn mentions_in_a_post_take_the_new_post_layout_and_in_a_comment_the_comment_layout() {
        let in_post = notification_layout(&new_post_note("automattcher", None));
        assert!(matches!(
            in_post.content,
            NotificationLayoutContent::NewPost { .. }
        ));
        assert_eq!(in_post.preview.as_deref(), Some("A mention"));

        let in_comment = notification_layout(&new_post_note("automattcher", Some(3)));
        let NotificationLayoutContent::Comment { layout } = in_comment.content else {
            panic!("Expected the comment layout");
        };
        assert!(
            layout.meta_line.follow.is_some(),
            "A mention offers to follow"
        );
    }

    #[test]
    fn other_types_with_context_are_notices() {
        let layout = notification_layout(&new_post_note("invented_type", None));
        assert_eq!(
            layout.fallback,
            Some(NotificationLayoutFallback::NoLayoutForType)
        );
        assert_eq!(
            layout.title,
            Some(NotificationLayoutText::Text {
                text: "New Post".to_string()
            })
        );
        let NotificationLayoutContent::Notice { layout } = layout.content else {
            panic!("Expected the notice layout");
        };
        assert!(matches!(
            layout.headline,
            Some(NotificationHeadline::Summary { .. })
        ));
        assert!(layout.post.is_some());
        assert!(
            layout.body.is_empty(),
            "The one person's block and the post's block are shown elsewhere"
        );
    }

    #[test]
    fn notes_without_context_are_notices_built_from_their_blocks() {
        let mut value = new_post_note_json("like", None);
        value["meta"] = json!({ "ids": { "site": 801 } });
        value["header"] = json!([{ "text": "Robin" }, { "text": "" }]);
        let layout = notification_layout(&note(value));

        assert_eq!(layout.fallback, Some(NotificationLayoutFallback::NoContext));
        assert_eq!(
            layout.title,
            Some(NotificationLayoutText::Text {
                text: "New Post".to_string()
            }),
            "Without context, the API's title"
        );
        let NotificationLayoutContent::Notice { layout } = layout.content else {
            panic!("Expected the notice layout");
        };
        let Some(NotificationHeadline::Header { paragraphs }) = layout.headline else {
            panic!("Expected the header");
        };
        assert_eq!(
            text(&paragraphs),
            "Robin",
            "The empty line has no paragraph"
        );
        assert_eq!(
            roles(&layout.body),
            [NotificationBlockRole::User, NotificationBlockRole::Post]
        );
    }

    #[test]
    fn a_note_with_nothing_is_an_empty_notice() {
        let layout = notification_layout(&note(json!({ "id": 1, "type": "like" })));
        assert_eq!(layout.fallback, Some(NotificationLayoutFallback::NoContext));
        assert_eq!(layout.title, None);
        assert_eq!(layout.preview, None);
        assert_eq!(
            layout.content,
            NotificationLayoutContent::Notice {
                layout: NotificationNoticeLayout {
                    headline: None,
                    post: None,
                    comment: None,
                    body: vec![],
                }
            }
        );
    }

    #[test]
    fn a_post_without_a_title_or_site() {
        let mut note = comment_note(json!(null), true);
        let meta = note.meta.as_mut().expect("the note has meta");
        meta.post.as_mut().expect("the note has a post").title = String::new();
        meta.site = None;
        let NotificationLayoutContent::Comment { layout } = notification_layout(&note).content
        else {
            panic!("Expected the comment layout");
        };
        let post = layout.post.expect("a card for the post");
        assert_eq!(post.title, None);
        assert_eq!(post.site, None);
        assert_eq!(post.author_name, None, "Without a site, only the title");
        assert_eq!(post.date, None);
    }

    #[test]
    fn a_new_post_without_a_title_has_none_in_its_link() {
        let mut note = new_post_note("new_post", None);
        let meta = note.meta.as_mut().expect("the note has meta");
        meta.post.as_mut().expect("the note has a post").title = String::new();
        let NotificationLayoutContent::NewPost { layout } = notification_layout(&note).content
        else {
            panic!("Expected the new post layout");
        };
        assert_eq!(layout.post.expect("a link to the post").title, None);
    }

    #[test]
    fn a_post_without_a_title_has_no_preview() {
        let mut note = likes_note("like", Some(1), 1);
        let meta = note.meta.as_mut().expect("the note has meta");
        meta.post.as_mut().expect("the note has a post").title = String::new();
        assert_eq!(notification_layout(&note).preview, None);
    }

    #[test]
    fn a_header_that_names_a_person_is_not_a_site() {
        let mut header = site_header();
        header[0]["ranges"][0]["id"] = json!(701);
        let header: Vec<NotificationText> =
            serde_json::from_value(header).expect("the header parses");
        assert_eq!(header_site(&header), None);
    }

    #[test]
    fn a_follow_offer_needs_the_follow_action() {
        let mut note = new_post_note("new_post", None);
        note.body[0]
            .actions
            .retain(|action| action.kind != NotificationActionKind::Follow);
        assert_eq!(follow_offer(&note), None);
    }

    fn english(label: NotificationLabel) -> String {
        label.localize(Some(WpLocale::from("en-US")))
    }

    #[rstest]
    #[case(NotificationLabel::Likes, "Likes")]
    #[case(NotificationLabel::LikesOnYourComment { count: 1 }, "\u{2068}1\u{2069} like on your comment")]
    #[case(NotificationLabel::LikesOnYourComment { count: 5 }, "\u{2068}5\u{2069} likes on your comment")]
    #[case(NotificationLabel::LikesOnYourPost { count: 1 }, "\u{2068}1\u{2069} like on your post")]
    #[case(NotificationLabel::LikesOnYourPost { count: 12 }, "\u{2068}12\u{2069} likes on your post")]
    #[case(NotificationLabel::PeopleSubscribed { count: 1 }, "\u{2068}1\u{2069} person subscribed")]
    #[case(NotificationLabel::PeopleSubscribed { count: 17 }, "\u{2068}17\u{2069} people subscribed")]
    #[case(NotificationLabel::Subscribers, "Subscribers")]
    #[case(NotificationLabel::Followers, "Followers")]
    #[case(NotificationLabel::Reposts, "Reposts")]
    #[case(NotificationLabel::OthersLikedYourComment { count: 1 }, "And \u{2068}1\u{2069} other liked your comment.")]
    #[case(NotificationLabel::OthersLikedYourComment { count: 2 }, "And \u{2068}2\u{2069} others liked your comment.")]
    #[case(NotificationLabel::OthersSubscribed { count: 1 }, "And \u{2068}1\u{2069} other subscribed.")]
    #[case(NotificationLabel::OthersSubscribed { count: 3 }, "And \u{2068}3\u{2069} others subscribed.")]
    #[case(NotificationLabel::OthersLikedYourPost { count: 1 }, "And \u{2068}1\u{2069} other liked your post.")]
    #[case(NotificationLabel::OthersLikedYourPost { count: 10 }, "And \u{2068}10\u{2069} others liked your post.")]
    #[case(NotificationLabel::InReplyTo { name: "Sam".to_string() }, "In reply to \u{2068}Sam\u{2069}")]
    #[case(NotificationLabel::Pending, "Pending")]
    fn labels_in_english(#[case] label: NotificationLabel, #[case] expected: &str) {
        assert_eq!(english(label), expected);
    }

    #[test]
    fn labels_fall_back_to_english_until_translated() {
        assert_eq!(
            NotificationLabel::LikesOnYourPost { count: 2 }.localize(Some(WpLocale::from("de"))),
            "\u{2068}2\u{2069} likes on your post"
        );
        assert_eq!(
            localize_notification_label(&NotificationLabel::Pending, None),
            "Pending"
        );
    }
}
