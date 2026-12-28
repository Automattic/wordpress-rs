//! A note's text, ranges and media as [`StyledParagraph`]s.

use super::{
    NotificationBlock, NotificationMedia, NotificationMediaKind, NotificationRange,
    NotificationRangeId, NotificationRangeKind, NotificationText,
};
use crate::{
    comments::CommentId,
    posts::PostId,
    wp_com::{
        WpComSiteId,
        me::WpComUserId,
        styled_text::{
            ListKind, StyledParagraph, TextBlock, TextMark, TextRunAttachment, TextRunLink,
            TextRunStyle, styled_paragraphs,
        },
    },
};

/// Turns a note's subject, header or context summary into paragraphs to show, in order.
///
/// This never fails. A range or image that ends past the end of the text is cut there, and an image
/// or icon placed past the end goes at the end.
#[uniffi::export]
pub fn notification_text_styled_paragraphs(text: &NotificationText) -> Vec<StyledParagraph> {
    notification_styled_paragraphs(&text.text, &text.ranges, &text.media)
}

/// Turns a body block's text into paragraphs to show, in order.
///
/// This never fails. A range or image that ends past the end of the text is cut there, and an image
/// or icon placed past the end goes at the end.
#[uniffi::export]
pub fn notification_block_styled_paragraphs(block: &NotificationBlock) -> Vec<StyledParagraph> {
    notification_styled_paragraphs(&block.text, &block.ranges, &block.media)
}

fn notification_styled_paragraphs(
    text: &str,
    ranges: &[NotificationRange],
    media: &[NotificationMedia],
) -> Vec<StyledParagraph> {
    // Ranges come before media, which matters for those at the same position without IDs.
    let mut marks: Vec<TextMark> = ranges.iter().map(range_mark).collect();
    marks.extend(media.iter().map(media_mark));
    styled_paragraphs(text, &marks)
}

/// The HTML elements the API sends as ranges that each hold paragraphs of their own.
const PARAGRAPH_ELEMENTS: [&str; 4] = ["p", "div", "figure", "figcaption"];

fn range_mark(range: &NotificationRange) -> TextMark {
    use NotificationRangeKind as Kind;

    let mut mark = TextMark {
        indices: (range.indices.start, range.indices.end),
        id: match &range.id {
            Some(NotificationRangeId::Local { value }) => Some(value.clone()),
            Some(NotificationRangeId::Id { .. }) | None => None,
        },
        parent: range.parent.clone(),
        ..Default::default()
    };
    let web = || range.url.clone().map(|url| TextRunLink::Web { url });
    match &range.kind {
        Kind::Bold => mark.style = Some(TextRunStyle::Bold),
        Kind::Italic | Kind::Emphasis => mark.style = Some(TextRunStyle::Italic),
        Kind::Strikethrough | Kind::Deleted => mark.style = Some(TextRunStyle::Strikethrough),
        Kind::Superscript => mark.style = Some(TextRunStyle::Superscript),
        Kind::Subscript => mark.style = Some(TextRunStyle::Subscript),
        Kind::Code => mark.style = Some(TextRunStyle::Code),
        Kind::Citation => mark.style = Some(TextRunStyle::Citation),
        Kind::Preformatted => mark.block = Some(TextBlock::Preformatted),
        Kind::Blockquote => mark.block = Some(TextBlock::Quote),
        Kind::Heading1 => mark.block = Some(TextBlock::Heading(1)),
        Kind::Heading2 => mark.block = Some(TextBlock::Heading(2)),
        Kind::Heading3 => mark.block = Some(TextBlock::Heading(3)),
        Kind::Heading4 => mark.block = Some(TextBlock::Heading(4)),
        Kind::Heading5 => mark.block = Some(TextBlock::Heading(5)),
        Kind::Heading6 => mark.block = Some(TextBlock::Heading(6)),
        Kind::OrderedList => mark.block = Some(TextBlock::List(ListKind::Numbered)),
        Kind::UnorderedList => mark.block = Some(TextBlock::List(ListKind::Bulleted)),
        Kind::ListItem => mark.block = Some(TextBlock::ListItem),
        Kind::HorizontalRule => mark.block = Some(TextBlock::Separator),
        // Elements that only group text into paragraphs, which the model has no case for.
        Kind::Other(name) if PARAGRAPH_ELEMENTS.contains(&name.as_str()) => {
            mark.block = Some(TextBlock::Paragraph);
        }
        Kind::LineBreak => mark.attachment = Some(TextRunAttachment::LineBreak),
        Kind::Noticon => {
            mark.attachment = range
                .value
                .clone()
                .map(|character| TextRunAttachment::Icon { character });
        }
        Kind::Match => {
            mark.style = Some(TextRunStyle::Highlight);
            mark.link = web();
        }
        Kind::Button => {
            mark.style = Some(TextRunStyle::Button);
            mark.link = web();
        }
        Kind::User if names_its_site(range) => {
            mark.link = Some(TextRunLink::Site {
                site_id: range.site_id,
                url: range.url.clone(),
            });
        }
        Kind::User => {
            let user_id = user_or_site_id(range).map(WpComUserId);
            if user_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::User {
                    user_id,
                    site_id: range.site_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Site => {
            let site_id = user_or_site_id(range).map(WpComSiteId).or(range.site_id);
            if site_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Site {
                    site_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Post | Kind::Page => {
            let post_id = post_or_comment_id(range).map(PostId);
            if post_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Post {
                    site_id: range.site_id,
                    post_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Comment => {
            let comment_id = post_or_comment_id(range).map(CommentId);
            if comment_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Comment {
                    site_id: range.site_id,
                    post_id: range.post_id,
                    comment_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Stat
        | Kind::Scan
        | Kind::Follow
        | Kind::Like
        | Kind::Media
        | Kind::Link
        | Kind::Anchor
        | Kind::Tracks
        | Kind::RewindDownloadReady
        | Kind::Other(_) => mark.link = web(),
    }
    mark
}

fn media_mark(medium: &NotificationMedia) -> TextMark {
    TextMark {
        indices: (medium.indices.start, medium.indices.end),
        id: medium.id.clone(),
        parent: medium.parent.clone(),
        attachment: medium.url.clone().map(|url| TextRunAttachment::Image {
            url,
            width: pixels(medium.width.as_deref()),
            height: pixels(medium.height.as_deref()),
            is_emoji: medium.emoji == Some(true),
            is_badge: medium.kind == NotificationMediaKind::Badge,
        }),
        ..Default::default()
    }
}

/// The ID a post or comment range names. A [`NotificationRangeId::Local`] names nothing.
fn post_or_comment_id(range: &NotificationRange) -> Option<i64> {
    match range.id {
        Some(NotificationRangeId::Id { id }) => Some(id).filter(|id| *id > 0),
        _ => None,
    }
}

/// The ID a person or site range names.
fn user_or_site_id(range: &NotificationRange) -> Option<u64> {
    post_or_comment_id(range).and_then(|id| u64::try_from(id).ok())
}

/// Whether a person's range names a site, not a person. A follow note's header names the followed
/// site this way, with the site's ID as the range's ID.
pub(super) fn names_its_site(range: &NotificationRange) -> bool {
    range.site_id.is_some() && user_or_site_id(range).map(WpComSiteId) == range.site_id
}

/// A number of pixels, such as `"256"`. Anything else, such as `"100%"`, is `None`.
fn pixels(size: Option<&str>) -> Option<u32> {
    size.and_then(|size| size.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wp_com::styled_text::{StyledListMarker, StyledParagraphKind, StyledTextRun};
    use serde_json::json;

    fn block(value: serde_json::Value) -> NotificationBlock {
        serde_json::from_value(value).expect("the block parses")
    }

    fn paragraphs(value: serde_json::Value) -> Vec<StyledParagraph> {
        notification_block_styled_paragraphs(&block(value))
    }

    /// The runs of a block whose text is one paragraph.
    fn runs(value: serde_json::Value) -> Vec<StyledTextRun> {
        let block = block(value);
        let mut paragraphs = notification_block_styled_paragraphs(&block);
        assert_eq!(
            paragraphs.len(),
            1,
            "Expected one paragraph: {paragraphs:?}"
        );
        let runs = paragraphs.remove(0).runs;
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(text, block.text, "The runs' text is the block's text");
        runs
    }

    fn link(range: serde_json::Value) -> Option<TextRunLink> {
        let mut range = range;
        range["indices"] = json!([0, 4]);
        let runs = runs(json!({ "text": "abcd", "ranges": [range] }));
        assert_eq!(runs.len(), 1);
        runs[0].link.clone()
    }

    #[test]
    fn test_a_subject_with_a_noticon_and_a_person() {
        let subject: NotificationText = serde_json::from_value(json!({
            "text": "Sam Example liked your post",
            "ranges": [
                { "type": "noticon", "indices": [0, 0], "value": "\u{f408}" },
                {
                    "type": "user", "indices": [0, 11], "id": 701, "site_id": 801,
                    "url": "https://sam.example.org"
                },
                { "type": "post", "indices": [23, 27], "id": 601, "site_id": 802 }
            ]
        }))
        .expect("the subject parses");
        let mut paragraphs = notification_text_styled_paragraphs(&subject);
        assert_eq!(paragraphs.len(), 1);
        let runs = paragraphs.remove(0).runs;
        let summary: Vec<_> = runs
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.link.is_some(),
                    run.attachment.clone(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "",
                    false,
                    Some(TextRunAttachment::Icon {
                        character: "\u{f408}".to_string()
                    })
                ),
                ("Sam Example", true, None),
                (" liked your ", false, None),
                ("post", true, None),
            ]
        );
        assert_eq!(
            runs[1].link,
            Some(TextRunLink::User {
                user_id: Some(WpComUserId(701)),
                site_id: Some(WpComSiteId(801)),
                url: Some("https://sam.example.org".to_string()),
            })
        );
        assert_eq!(
            runs[3].link,
            Some(TextRunLink::Post {
                site_id: Some(WpComSiteId(802)),
                post_id: Some(PostId(601)),
                url: None,
            })
        );
    }

    /// The server names a range's parent by the number it counted up for it, sent as text. An
    /// image at the start of a link it names as its parent is inside the link.
    #[test]
    fn test_an_image_whose_parent_is_a_link_is_inside_it() {
        let runs = runs(json!({
            "text": "abcd",
            "ranges": [
                { "type": "a", "indices": [0, 4], "id": "3", "url": "https://example.com" }
            ],
            "media": [
                { "type": "image", "indices": [0, 0], "id": "4", "parent": "3", "url": "https://example.com/a.png" }
            ]
        }));
        assert!(runs[0].attachment.is_some(), "The image comes first");
        assert_eq!(
            runs[0].link,
            Some(TextRunLink::Web {
                url: "https://example.com".to_string()
            })
        );
    }

    /// `<p><img><br>caption</p>`: ranges and media come in lists of their own, so only their IDs say
    /// that the image comes before the line break.
    #[test]
    fn test_an_image_before_a_line_break_comes_first() {
        let runs = runs(json!({
            "text": "caption",
            "ranges": [
                { "type": "br", "indices": [0, 0], "id": "3", "parent": "1" },
                { "type": "p", "indices": [0, 7], "id": "1" }
            ],
            "media": [
                { "type": "image", "indices": [0, 0], "id": "2", "parent": "1", "url": "https://example.com/a.png" }
            ]
        }));
        let [image, line_break, caption] = &runs[..] else {
            panic!("Expected the image, a line break and the caption: {runs:?}");
        };
        assert!(matches!(
            image.attachment,
            Some(TextRunAttachment::Image { .. })
        ));
        assert_eq!(line_break.attachment, Some(TextRunAttachment::LineBreak));
        assert_eq!(caption.text, "caption");
    }

    /// `<blockquote><a><img></a></blockquote>` with a link to a post: the link's ID is the post's, so
    /// the image's parent is the ID of no range. The image is still in the link and the quote.
    #[test]
    fn test_an_image_in_a_link_to_a_post_is_linked() {
        let paragraphs = paragraphs(json!({
            "text": "",
            "ranges": [
                { "type": "blockquote", "indices": [0, 0], "id": "1" },
                { "type": "post", "indices": [0, 0], "id": 601, "site_id": 801, "parent": "1" }
            ],
            "media": [
                { "type": "image", "indices": [0, 0], "id": "3", "parent": "2", "url": "https://example.com/a.png" }
            ]
        }));
        let [paragraph] = &paragraphs[..] else {
            panic!("Expected one paragraph: {paragraphs:?}");
        };
        assert_eq!(paragraph.quote_depth, 1);
        assert_eq!(
            paragraph.runs[0].link,
            Some(TextRunLink::Post {
                site_id: Some(WpComSiteId(801)),
                post_id: Some(PostId(601)),
                url: None,
            })
        );
    }

    #[test]
    fn test_a_noticon_without_a_character_is_left_out() {
        let runs =
            runs(json!({ "text": "abc", "ranges": [{ "type": "noticon", "indices": [0, 0] }] }));
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].attachment, None);
    }

    #[test]
    fn test_a_comment_with_nested_markup() {
        // A paragraph with bold text and an italic link, then a quote, then a numbered list.
        let text = "Nice post! See this.\nQuoted\nfirst\nsecond\n";
        let paragraphs = paragraphs(json!({
            "text": text,
            "type": "comment",
            "ranges": [
                { "type": "p", "indices": [0, 21], "id": "1" },
                { "type": "b", "indices": [0, 10], "id": "2", "parent": "1" },
                { "type": "a", "indices": [15, 19], "id": "3", "parent": "1", "url": "https://example.com/this" },
                { "type": "em", "indices": [15, 19], "id": "4", "parent": "3" },
                { "type": "blockquote", "indices": [21, 28], "id": "5" },
                { "type": "ol", "indices": [28, 41], "id": "6" },
                { "type": "li", "indices": [28, 34], "id": "7", "parent": "6" },
                { "type": "li", "indices": [34, 41], "id": "8", "parent": "6" }
            ]
        }));
        let structure: Vec<_> = paragraphs
            .iter()
            .map(|paragraph| {
                (
                    paragraph
                        .runs
                        .iter()
                        .map(|run| run.text.as_str())
                        .collect::<String>(),
                    paragraph.quote_depth,
                    paragraph.list_depth,
                    paragraph.marker,
                )
            })
            .collect();
        assert_eq!(
            structure,
            [
                ("Nice post! See this.".to_string(), 0, 0, None),
                ("Quoted".to_string(), 1, 0, None),
                (
                    "first".to_string(),
                    0,
                    1,
                    Some(StyledListMarker::Number { number: 1 })
                ),
                (
                    "second".to_string(),
                    0,
                    1,
                    Some(StyledListMarker::Number { number: 2 })
                ),
            ]
        );
        let first: Vec<_> = paragraphs[0]
            .runs
            .iter()
            .map(|run| (run.text.as_str(), run.styles.clone(), run.link.is_some()))
            .collect();
        assert_eq!(
            first,
            [
                ("Nice post!", vec![TextRunStyle::Bold], false),
                (" See ", vec![], false),
                ("this", vec![TextRunStyle::Italic], true),
                (".", vec![], false),
            ]
        );
    }

    #[test]
    fn test_html_names_of_blocks() {
        let paragraph = |kind: &str| {
            let mut paragraphs = paragraphs(
                json!({ "text": "ab", "ranges": [{ "type": kind, "indices": [0, 2] }] }),
            );
            assert_eq!(paragraphs.len(), 1, "{kind}");
            let paragraph = paragraphs.remove(0);
            assert_eq!(paragraph.runs[0].styles, [], "{kind} has no inline style");
            (
                paragraph.kind,
                paragraph.quote_depth,
                paragraph.list_depth,
                paragraph.marker,
            )
        };
        let body = StyledParagraphKind::Body;
        assert_eq!(
            paragraph("pre"),
            (StyledParagraphKind::Preformatted, 0, 0, None)
        );
        assert_eq!(
            paragraph("h1"),
            (StyledParagraphKind::Heading { level: 1 }, 0, 0, None)
        );
        assert_eq!(
            paragraph("h6"),
            (StyledParagraphKind::Heading { level: 6 }, 0, 0, None)
        );
        assert_eq!(paragraph("blockquote"), (body, 1, 0, None));
        assert_eq!(
            paragraph("li"),
            (body, 0, 1, Some(StyledListMarker::Bullet))
        );
        for structure in ["p", "div", "span", "figure", "figcaption", "ul", "ol"] {
            assert_eq!(paragraph(structure), (body, 0, 0, None), "{structure}");
        }
    }

    #[test]
    fn test_html_names_with_a_style() {
        let style = |kind: &str| {
            let runs =
                runs(json!({ "text": "ab", "ranges": [{ "type": kind, "indices": [0, 2] }] }));
            runs[0].styles.clone()
        };
        assert_eq!(style("b"), [TextRunStyle::Bold]);
        assert_eq!(style("i"), [TextRunStyle::Italic]);
        assert_eq!(style("em"), [TextRunStyle::Italic]);
        assert_eq!(style("s"), [TextRunStyle::Strikethrough]);
        assert_eq!(style("del"), [TextRunStyle::Strikethrough]);
        assert_eq!(style("sup"), [TextRunStyle::Superscript]);
        assert_eq!(style("sub"), [TextRunStyle::Subscript]);
        assert_eq!(style("code"), [TextRunStyle::Code]);
        assert_eq!(style("cite"), [TextRunStyle::Citation]);
        assert_eq!(style("match"), [TextRunStyle::Highlight]);
    }

    #[test]
    fn test_a_line_break_and_a_separator() {
        let paragraphs = paragraphs(json!({
            "text": "onetwo",
            "ranges": [
                { "type": "br", "indices": [3, 3] },
                { "type": "hr", "indices": [6, 6] }
            ]
        }));
        let [text, separator] = &paragraphs[..] else {
            panic!("Expected the text, then a separator: {paragraphs:?}");
        };
        let runs: Vec<_> = text
            .runs
            .iter()
            .map(|run| (run.text.as_str(), run.attachment.clone()))
            .collect();
        assert_eq!(
            runs,
            [
                ("one", None),
                ("", Some(TextRunAttachment::LineBreak)),
                ("two", None),
            ]
        );
        assert_eq!(separator.kind, StyledParagraphKind::Separator);
        assert!(separator.runs.is_empty());
    }

    #[test]
    fn test_media_placement() {
        let runs = runs(json!({
            "text": "Badge earned [photo]",
            "media": [
                {
                    "type": "badge", "indices": [0, 0], "url": "https://example.com/badge.png",
                    "width": "256", "height": "100%"
                },
                { "type": "image", "indices": [13, 20], "url": "https://example.com/photo.jpg" },
                { "type": "image", "indices": [5, 5], "url": "https://example.com/e.png", "emoji": true },
                { "type": "image", "indices": [1, 1] }
            ]
        }));
        let summary: Vec<_> = runs
            .iter()
            .map(|run| (run.text.as_str(), run.attachment.clone()))
            .collect();
        let image = |url: &str, width, height, is_emoji, is_badge| {
            Some(TextRunAttachment::Image {
                url: format!("https://example.com/{url}"),
                width,
                height,
                is_emoji,
                is_badge,
            })
        };
        assert_eq!(
            summary,
            [
                ("", image("badge.png", Some(256), None, false, true)),
                ("Badge", None),
                ("", image("e.png", None, None, true, false)),
                (" earned ", None),
                ("[photo]", image("photo.jpg", None, None, false, false)),
            ],
            "An image without an address is left out"
        );
    }

    #[test]
    fn test_out_of_range_positions_do_not_fail() {
        let block = block(json!({
            "text": "short",
            "ranges": [
                { "type": "b", "indices": [2, 40] },
                { "type": "a", "indices": [30, 40], "url": "https://example.com" },
                { "type": "i", "indices": [4, 1] }
            ],
            "media": [{ "type": "image", "indices": [9, 9], "url": "https://example.com/a.png" }]
        }));
        let runs = notification_block_styled_paragraphs(&block).remove(0).runs;
        let summary: Vec<_> = runs
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.styles.clone(),
                    run.attachment.is_some(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("sh", vec![], false),
                ("ort", vec![TextRunStyle::Bold], false),
                ("", vec![], true),
            ]
        );
    }

    #[test]
    fn test_person_links() {
        assert_eq!(
            link(json!({ "type": "user", "id": 701 })),
            Some(TextRunLink::User {
                user_id: Some(WpComUserId(701)),
                site_id: None,
                url: None
            })
        );
        assert_eq!(
            link(json!({ "type": "user", "url": "https://sam.example.org" })),
            Some(TextRunLink::User {
                user_id: None,
                site_id: None,
                url: Some("https://sam.example.org".to_string())
            })
        );
        assert_eq!(link(json!({ "type": "user" })), None);
    }

    /// A follow note's header names the followed site with a person's range whose ID is the
    /// site's.
    #[test]
    fn test_a_person_range_with_the_site_id_as_its_id_links_the_site() {
        assert_eq!(
            link(json!({
                "type": "user", "id": 801, "site_id": 801, "url": "https://garden.example.com"
            })),
            Some(TextRunLink::Site {
                site_id: Some(WpComSiteId(801)),
                url: Some("https://garden.example.com".to_string())
            })
        );
    }

    /// A range the server has no ID for, such as a fediverse follower's or a pingback's, comes
    /// with a number the server counted up, sent as text. That number isn't a user, post or site
    /// ID.
    #[test]
    fn test_an_id_sent_as_text_names_nothing() {
        let url = "https://mastodon.example/@sam";
        assert_eq!(
            link(json!({ "type": "user", "id": "1804", "url": url })),
            Some(TextRunLink::User {
                user_id: None,
                site_id: None,
                url: Some(url.to_string())
            })
        );
        assert_eq!(
            link(json!({ "type": "post", "id": "2305", "url": url })),
            Some(TextRunLink::Post {
                site_id: None,
                post_id: None,
                url: Some(url.to_string())
            })
        );
        assert_eq!(
            link(json!({ "type": "site", "id": "2294", "url": url })),
            Some(TextRunLink::Site {
                site_id: None,
                url: Some(url.to_string())
            })
        );
    }

    #[test]
    fn test_site_links() {
        assert_eq!(
            link(json!({ "type": "site", "id": 801, "url": "https://example.com" })),
            Some(TextRunLink::Site {
                site_id: Some(WpComSiteId(801)),
                url: Some("https://example.com".to_string())
            })
        );
        assert_eq!(
            link(json!({ "type": "site", "site_id": 802 })),
            Some(TextRunLink::Site {
                site_id: Some(WpComSiteId(802)),
                url: None
            }),
            "Without an ID of its own, the site ID"
        );
    }

    #[test]
    fn test_post_and_page_links() {
        let post = TextRunLink::Post {
            site_id: Some(WpComSiteId(801)),
            post_id: Some(PostId(601)),
            url: Some("https://example.com/hello".to_string()),
        };
        for kind in ["post", "page"] {
            assert_eq!(
                link(json!({
                    "type": kind, "id": 601, "site_id": 801, "url": "https://example.com/hello"
                })),
                Some(post.clone())
            );
        }
    }

    #[test]
    fn test_comment_links() {
        assert_eq!(
            link(json!({
                "type": "comment", "id": 501, "post_id": 601, "site_id": 801,
                "url": "https://example.com/hello#comment-501"
            })),
            Some(TextRunLink::Comment {
                site_id: Some(WpComSiteId(801)),
                post_id: Some(PostId(601)),
                comment_id: Some(CommentId(501)),
                url: Some("https://example.com/hello#comment-501".to_string()),
            })
        );
    }

    #[test]
    fn test_web_links() {
        let web = Some(TextRunLink::Web {
            url: "https://example.com".to_string(),
        });
        for kind in [
            "a",
            "link",
            "stat",
            "scan",
            "follow",
            "like",
            "tracks",
            "rewind_download_ready",
            "example_link",
        ] {
            assert_eq!(
                link(json!({ "type": kind, "url": "https://example.com" })),
                web,
                "{kind}"
            );
        }
        assert_eq!(link(json!({ "type": "a" })), None, "No address");
        assert_eq!(
            link(json!({ "type": "b", "url": "https://example.com" })),
            None,
            "A style isn't a link"
        );
    }

    #[test]
    fn test_a_button_is_styled_and_linked() {
        let runs = runs(json!({
            "text": "Open",
            "ranges": [{ "type": "button", "indices": [0, 4], "url": "https://example.com" }]
        }));
        assert_eq!(runs[0].styles, [TextRunStyle::Button]);
        assert_eq!(
            runs[0].link,
            Some(TextRunLink::Web {
                url: "https://example.com".to_string()
            })
        );
    }
}
