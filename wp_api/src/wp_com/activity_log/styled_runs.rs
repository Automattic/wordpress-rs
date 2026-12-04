//! An activity's text and ranges as [`StyledTextRun`]s.

use super::{ActivityLogContent, ActivityLogRange, ActivityLogRangeKind};
use crate::{
    comments::CommentId,
    posts::PostId,
    wp_com::{
        WpComSiteId,
        me::WpComUserId,
        notifications::lenient::FromId,
        styled_text::{
            StyledText, StyledTextRun, TextMark, TextRunLink, TextRunStyle, styled_runs,
        },
    },
};

/// Turns an activity's description into runs to show, in the order of its text.
///
/// The runs' text put together is the whole description. Ranges whose positions don't fit the
/// text don't fail: they're cut at the end of the text.
#[uniffi::export]
pub fn activity_log_content_styled_runs(content: &ActivityLogContent) -> Vec<StyledTextRun> {
    activity_styled_text(content).runs
}

fn activity_styled_text(content: &ActivityLogContent) -> StyledText {
    let marks: Vec<TextMark> = content.ranges.iter().map(range_mark).collect();
    styled_runs(&content.text, &marks)
}

fn range_mark(range: &ActivityLogRange) -> TextMark {
    use ActivityLogRangeKind as Kind;

    let mut mark = TextMark {
        indices: range.indices.map(|indices| (indices.start, indices.end)),
        id: range.id.clone(),
        parent: range.parent.clone(),
        ..Default::default()
    };
    // A range without a type can still say what it's about in its section.
    let kind = range
        .kind
        .clone()
        .or_else(|| range.section.as_deref().map(Kind::from));
    let web = || range.url.clone().map(|url| TextRunLink::Web { url });
    let Some(kind) = kind else {
        mark.link = web();
        return mark;
    };
    match kind {
        Kind::Bold | Kind::Strong => mark.style = Some(TextRunStyle::Bold),
        Kind::Italic | Kind::Emphasis => mark.style = Some(TextRunStyle::Italic),
        Kind::Code | Kind::FilePath => mark.style = Some(TextRunStyle::Code),
        Kind::Preformatted => mark.style = Some(TextRunStyle::Preformatted),
        Kind::User => {
            let user_id = id::<WpComUserId>(range);
            if user_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::User {
                    user_id,
                    site_id: range.site_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Site => {
            let site_id = id::<WpComSiteId>(range).or(range.site_id);
            if site_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Site {
                    site_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Post => {
            let post_id = id::<PostId>(range);
            if post_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Post {
                    site_id: range.site_id,
                    post_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Comment => {
            let comment_id = id::<CommentId>(range);
            if comment_id.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Comment {
                    site_id: range.site_id,
                    post_id: range.post_id.or(range.root_id),
                    comment_id,
                    url: range.url.clone(),
                });
            }
        }
        Kind::Plugin => {
            if range.slug.is_some() || range.url.is_some() {
                mark.link = Some(TextRunLink::Plugin {
                    slug: range.slug.clone(),
                    site_slug: range.site_slug.clone(),
                    url: range.url.clone(),
                });
            }
        }
        Kind::Theme => {
            // The apps open the theme's own page, which is its `uri`.
            let url = range.uri.clone().or_else(|| range.url.clone());
            if range.slug.is_some() || url.is_some() {
                mark.link = Some(TextRunLink::Theme {
                    slug: range.slug.clone(),
                    site_slug: range.site_slug.clone(),
                    url,
                });
            }
        }
        Kind::Link | Kind::Anchor | Kind::Other(_) => mark.link = web(),
    }
    mark
}

/// The ID in a person, site, post or comment range's `id`.
fn id<T: FromId>(range: &ActivityLogRange) -> Option<T> {
    range
        .id
        .as_deref()
        .and_then(|id| id.trim().parse::<u64>().ok())
        .filter(|id| *id != 0)
        .and_then(T::from_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn content(value: serde_json::Value) -> ActivityLogContent {
        serde_json::from_value(value).expect("the content parses")
    }

    fn runs(value: serde_json::Value) -> Vec<StyledTextRun> {
        let content = content(value);
        let runs = activity_log_content_styled_runs(&content);
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(text, content.text, "The runs' text is the activity's text");
        let mut offset = 0;
        for run in &runs {
            assert_eq!(run.utf16_offset, offset, "Runs leave no gap: {runs:?}");
            assert_eq!(run.utf16_length as usize, run.text.encode_utf16().count());
            offset += run.utf16_length;
        }
        runs
    }

    fn link(range: serde_json::Value) -> Option<TextRunLink> {
        let mut range = range;
        range["indices"] = json!([0, 4]);
        let runs = runs(json!({ "text": "abcd", "ranges": [range] }));
        assert_eq!(runs.len(), 1);
        runs[0].link.clone()
    }

    fn summary(runs: &[StyledTextRun]) -> Vec<(&str, Vec<TextRunStyle>, Option<TextRunLink>)> {
        runs.iter()
            .map(|run| (run.text.as_str(), run.styles.clone(), run.link.clone()))
            .collect()
    }

    #[test]
    fn test_a_plugin_update() {
        let runs = runs(json!({
            "text": "Example Plugin updated to 1.2.3",
            "ranges": [{
                "type": "plugin", "indices": [0, 14], "id": 1,
                "slug": "example-plugin", "site_slug": "example.wordpress.com"
            }]
        }));
        assert_eq!(
            summary(&runs),
            [
                (
                    "Example Plugin",
                    vec![],
                    Some(TextRunLink::Plugin {
                        slug: Some("example-plugin".to_string()),
                        site_slug: Some("example.wordpress.com".to_string()),
                        url: None,
                    })
                ),
                (" updated to 1.2.3", vec![], None),
            ]
        );
    }

    #[test]
    fn test_a_theme_links_to_its_own_page() {
        assert_eq!(
            link(json!({
                "type": "theme", "slug": "example-theme", "site_slug": "example.wordpress.com",
                "uri": "https://example.com/themes/example-theme",
                "url": "https://example.com/other"
            })),
            Some(TextRunLink::Theme {
                slug: Some("example-theme".to_string()),
                site_slug: Some("example.wordpress.com".to_string()),
                url: Some("https://example.com/themes/example-theme".to_string()),
            })
        );
        assert_eq!(
            link(json!({ "type": "theme", "url": "https://example.com/theme" })),
            Some(TextRunLink::Theme {
                slug: None,
                site_slug: None,
                url: Some("https://example.com/theme".to_string()),
            }),
            "Without a page of its own, the range's url"
        );
        assert_eq!(link(json!({ "type": "theme" })), None);
        assert_eq!(link(json!({ "type": "plugin" })), None);
    }

    #[test]
    fn test_styles() {
        let style = |kind: &str| {
            let runs =
                runs(json!({ "text": "ab", "ranges": [{ "type": kind, "indices": [0, 2] }] }));
            runs[0].styles.clone()
        };
        assert_eq!(style("b"), [TextRunStyle::Bold]);
        assert_eq!(style("strong"), [TextRunStyle::Bold]);
        assert_eq!(style("i"), [TextRunStyle::Italic]);
        assert_eq!(style("em"), [TextRunStyle::Italic]);
        assert_eq!(style("code"), [TextRunStyle::Code]);
        assert_eq!(style("filepath"), [TextRunStyle::Code]);
        assert_eq!(style("pre"), [TextRunStyle::Preformatted]);
        assert_eq!(style("p"), [], "An unknown type changes nothing");
    }

    #[test]
    fn test_nested_ranges() {
        // A post's title in italics inside a bold sentence, with a person's name before it.
        let runs = runs(json!({
            "text": "Sam Example published Hello World today",
            "ranges": [
                { "type": "b", "indices": [12, 33] },
                { "type": "user", "indices": [0, 11], "id": "701", "url": "https://example.com/sam" },
                { "type": "post", "indices": [22, 33], "id": 601, "site_id": 801 },
                { "type": "i", "indices": [22, 33] }
            ]
        }));
        assert_eq!(
            summary(&runs),
            [
                (
                    "Sam Example",
                    vec![],
                    Some(TextRunLink::User {
                        user_id: Some(WpComUserId(701)),
                        site_id: None,
                        url: Some("https://example.com/sam".to_string()),
                    })
                ),
                (" ", vec![], None),
                ("published ", vec![TextRunStyle::Bold], None),
                (
                    "Hello World",
                    vec![TextRunStyle::Bold, TextRunStyle::Italic],
                    Some(TextRunLink::Post {
                        site_id: Some(WpComSiteId(801)),
                        post_id: Some(PostId(601)),
                        url: None,
                    })
                ),
                (" today", vec![], None),
            ]
        );
    }

    #[test]
    fn test_out_of_range_indices_do_not_fail() {
        let content = content(json!({
            "text": "short",
            "ranges": [
                { "type": "b", "indices": [2, 40] },
                { "type": "a", "indices": [30, 40], "url": "https://example.com" },
                { "type": "i", "indices": [4, 1] },
                { "type": "plugin", "indices": [9, 99], "slug": "example-plugin" }
            ]
        }));
        let text = activity_styled_text(&content);
        assert_eq!(
            summary(&text.runs),
            [
                ("sh", vec![], None),
                ("ort", vec![TextRunStyle::Bold], None),
            ]
        );
        assert_eq!(text.adjustments.end_past_text, 1);
        assert_eq!(text.adjustments.start_past_text, 2);
        assert_eq!(text.adjustments.reversed, 1);
    }

    #[test]
    fn test_positions_count_utf16_units() {
        // "😀" and "𝄞" each take two UTF-16 units, so "café" starts at 3 and "Theme" at 11.
        let runs = runs(json!({
            "text": "😀 café 𝄞 Theme",
            "ranges": [
                { "type": "b", "indices": [3, 7] },
                { "type": "theme", "indices": [11, 16], "slug": "example-theme" }
            ]
        }));
        let positions: Vec<_> = runs
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.utf16_offset,
                    run.utf16_length,
                    run.styles.clone(),
                    run.link.is_some(),
                )
            })
            .collect();
        assert_eq!(
            positions,
            [
                ("😀 ", 0, 3, vec![], false),
                ("café", 3, 4, vec![TextRunStyle::Bold], false),
                (" 𝄞 ", 7, 4, vec![], false),
                ("Theme", 11, 5, vec![], true),
            ]
        );
    }

    #[test]
    fn test_comment_links() {
        let comment = |post_key: &str| {
            let mut range = json!({
                "type": "comment", "id": 501, "site_id": 801,
                "url": "https://example.com/hello#comment-501"
            });
            range[post_key] = json!(601);
            link(range)
        };
        let expected = Some(TextRunLink::Comment {
            site_id: Some(WpComSiteId(801)),
            post_id: Some(PostId(601)),
            comment_id: Some(CommentId(501)),
            url: Some("https://example.com/hello#comment-501".to_string()),
        });
        assert_eq!(comment("post_id"), expected);
        assert_eq!(comment("root_id"), expected);
    }

    #[test]
    fn test_site_links() {
        assert_eq!(
            link(json!({ "type": "site", "id": 801 })),
            Some(TextRunLink::Site {
                site_id: Some(WpComSiteId(801)),
                url: None
            })
        );
    }

    #[test]
    fn test_a_range_without_a_type_uses_its_section() {
        assert_eq!(
            link(
                json!({ "section": "post", "id": 601, "site_id": 801, "url": "https://example.com/p" })
            ),
            Some(TextRunLink::Post {
                site_id: Some(WpComSiteId(801)),
                post_id: Some(PostId(601)),
                url: Some("https://example.com/p".to_string()),
            })
        );
        assert_eq!(
            link(json!({ "section": "media", "id": 5, "url": "https://example.com/m" })),
            Some(TextRunLink::Web {
                url: "https://example.com/m".to_string()
            })
        );
    }

    #[test]
    fn test_web_links() {
        let web = Some(TextRunLink::Web {
            url: "https://example.com".to_string(),
        });
        for kind in ["a", "link", "backup", "media", "example_link"] {
            assert_eq!(
                link(json!({ "type": kind, "url": "https://example.com" })),
                web,
                "{kind}"
            );
        }
        assert_eq!(
            link(json!({ "url": "https://example.com" })),
            web,
            "No type"
        );
        assert_eq!(link(json!({ "type": "a" })), None, "No address");
    }
}
