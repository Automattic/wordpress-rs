//! A WordPress.com or Jetpack site's Activity Log: what happened on the site, newest first.
//!
//! Each activity has a summary, such as "Plugin updated", and a description as plain text plus
//! ranges over it, as a notification's text has. [`activity_log_content_styled_runs`] turns the
//! description into runs to show.
//!
//! A value that's missing, empty or of an unexpected type reads as `None` (or an empty list)
//! rather than failing the activity. An activity that still can't be read doesn't fail its page:
//! it's listed in the page's `unreadable_activities`.
//!
//! Every request needs a token for a user who can see the site's Activity Log.

use crate::{
    date::WpGmtDateTime,
    posts::PostId,
    url_query::{AppendUrlQueryPairs, QueryPairs, QueryPairsExtension},
    wp_com::{
        WpComSiteId,
        me::WpComUserId,
        notifications::{lenient, notification_kind},
    },
};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::collections::BTreeMap;
use wp_serde_helper::LenientVec;

notification_kind! {
    /// What a range of an activity's text is. Every other name is `Other`, and is a link when the
    /// range has a `url`.
    ActivityLogRangeKind {
        /// A person. The range's `id` is their user ID on WordPress.com.
        User => "user",
        /// A post or a page. The range's `id` is the post's ID, and its `site_id` the post's site.
        Post => "post",
        /// A comment. The range's `id` is the comment's ID, and its `post_id` or `root_id` the
        /// post it's on.
        Comment => "comment",
        /// A site. The range's `id` is the site's ID.
        Site => "site",
        /// A plugin. The range's `slug` is the plugin's, and its `site_slug` the site's.
        Plugin => "plugin",
        /// A theme. The range's `slug` is the theme's, its `site_slug` the site's, and its `uri`
        /// the theme's web page.
        Theme => "theme",
        /// A link to the range's `url`.
        Link => "link",
        /// An HTML link to the range's `url`.
        Anchor => "a",
        Bold => "b",
        Strong => "strong",
        Italic => "i",
        Emphasis => "em",
        Code => "code",
        /// Text whose spaces and line breaks are kept.
        Preformatted => "pre",
        /// The path of a file, shown as code.
        FilePath => "filepath",
    }
}

notification_kind! {
    /// How an activity turned out, which the apps show as its color.
    ActivityLogStatus {
        Success => "success",
        Warning => "warning",
        Error => "error",
        Info => "info",
    }
}

notification_kind! {
    /// Who or what did an activity.
    ActivityLogActorKind {
        /// A person with an account on the site.
        Person => "Person",
        /// Software, such as Jetpack or WordPress itself.
        Application => "Application",
        /// WordPress.com support.
        HappinessEngineer => "Happiness Engineer",
    }
}

/// One thing that happened on a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct WpComActivity {
    /// The activity's ID, as text.
    #[serde(deserialize_with = "required_text")]
    pub activity_id: String,
    /// A short title, such as "Plugin updated".
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub summary: Option<String>,
    /// What happened, as text with ranges. Show it with [`activity_log_content_styled_runs`].
    #[serde(default, deserialize_with = "lenient::object")]
    #[uniffi(default = None)]
    pub content: Option<ActivityLogContent>,
    /// What kind of activity it is, such as `plugin__updated`. The part before `__` is its
    /// group.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub name: Option<String>,
    /// The name of the Gridicon to show next to it, such as `plugins`.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub gridicon: Option<String>,
    #[serde(default, deserialize_with = "lenient::kind")]
    #[uniffi(default = None)]
    pub status: Option<ActivityLogStatus>,
    /// When it happened.
    #[serde(default, deserialize_with = "lenient::date")]
    #[uniffi(default = None)]
    pub published: Option<WpGmtDateTime>,
    /// Whether the site can be restored to how it was at this activity, with `rewind_id`.
    #[serde(default, deserialize_with = "lenient::flag")]
    #[uniffi(default = None)]
    pub is_rewindable: Option<bool>,
    /// The point to restore the site to, for a rewindable activity.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub rewind_id: Option<String>,
    #[serde(default, deserialize_with = "lenient::object")]
    #[uniffi(default = None)]
    pub actor: Option<ActivityLogActor>,
}

/// An activity's description: text with ranges that style it or link parts of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ActivityLogContent {
    #[serde(default, deserialize_with = "lenient::text_or_empty")]
    pub text: String,
    #[serde(default, deserialize_with = "lenient::list")]
    #[uniffi(default = [])]
    pub ranges: Vec<ActivityLogRange>,
}

/// A part of an activity's text that's styled or linked.
///
/// Ranges can overlap and nest, and one can cover no text at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ActivityLogRange {
    #[serde(rename = "type", default, deserialize_with = "lenient::kind")]
    #[uniffi(default = None)]
    pub kind: Option<ActivityLogRangeKind>,
    /// Where it is in the text.
    #[serde(default, deserialize_with = "indices")]
    #[uniffi(default = None)]
    pub indices: Option<ActivityLogIndices>,
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// A theme range's web page for the theme.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub uri: Option<String>,
    /// What the API calls the range's ID, as text. For a person, site, post or comment range,
    /// it's that thing's ID.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub id: Option<String>,
    /// The `id` of the range this one is inside, in the same activity.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub parent: Option<String>,
    /// The site a site, post or comment range is on.
    #[serde(default, deserialize_with = "lenient::id")]
    #[uniffi(default = None)]
    pub site_id: Option<WpComSiteId>,
    /// The post a comment range is on.
    #[serde(default, deserialize_with = "lenient::id")]
    #[uniffi(default = None)]
    pub post_id: Option<PostId>,
    /// The post a comment range is on, as some activities send it instead of `post_id`.
    #[serde(default, deserialize_with = "lenient::id")]
    #[uniffi(default = None)]
    pub root_id: Option<PostId>,
    /// A plugin or theme range's slug.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub slug: Option<String>,
    /// The slug of the site a plugin or theme range is on, such as `example.wordpress.com`.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub site_slug: Option<String>,
    /// The part of the site a range without a type is about, such as `post`, `comment`, `user`
    /// or `media`.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub section: Option<String>,
    /// What following the range's link is for, such as `edit`.
    #[serde(default, deserialize_with = "lenient::text")]
    #[uniffi(default = None)]
    pub intent: Option<String>,
}

/// Where a range is in its activity's text, in UTF-16 units: from `start` up to, but not
/// including, `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ActivityLogIndices {
    pub start: u32,
    pub end: u32,
}

/// Who or what did an activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawActivityActor")]
pub struct ActivityLogActor {
    #[uniffi(default = None)]
    pub kind: Option<ActivityLogActorKind>,
    /// The name to show, such as the person's display name or "Jetpack".
    #[uniffi(default = None)]
    pub name: Option<String>,
    /// The person's WordPress.com user ID, when they have one.
    #[uniffi(default = None)]
    pub wpcom_user_id: Option<WpComUserId>,
    #[uniffi(default = None)]
    pub avatar_url: Option<String>,
    /// The person's role on the site, such as `administrator`.
    #[uniffi(default = None)]
    pub role: Option<String>,
    /// Whether an AI agent did it through MCP, on the person's behalf.
    #[uniffi(default = None)]
    pub is_mcp_agent: Option<bool>,
    /// The MCP client the agent used, such as `claude`.
    #[uniffi(default = None)]
    pub mcp_client: Option<String>,
}

#[derive(Deserialize)]
struct RawActivityActor {
    #[serde(rename = "type", default, deserialize_with = "lenient::kind")]
    kind: Option<ActivityLogActorKind>,
    #[serde(default, deserialize_with = "lenient::text")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient::id")]
    wpcom_user_id: Option<WpComUserId>,
    #[serde(default, deserialize_with = "lenient::object")]
    icon: Option<RawActivityIcon>,
    #[serde(default, deserialize_with = "lenient::text")]
    role: Option<String>,
    #[serde(default, deserialize_with = "lenient::flag")]
    is_mcp_agent: Option<bool>,
    #[serde(default, deserialize_with = "lenient::text")]
    mcp_client: Option<String>,
}

#[derive(Deserialize)]
struct RawActivityIcon {
    #[serde(default, deserialize_with = "lenient::text")]
    url: Option<String>,
}

impl From<RawActivityActor> for ActivityLogActor {
    fn from(raw: RawActivityActor) -> Self {
        Self {
            kind: raw.kind,
            name: raw.name,
            wpcom_user_id: raw.wpcom_user_id,
            avatar_url: raw.icon.and_then(|icon| icon.url),
            role: raw.role,
            is_mcp_agent: raw.is_mcp_agent,
            mcp_client: raw.mcp_client,
        }
    }
}

/// Which activities to list, newest first.
#[derive(Debug, Default, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ActivityLogParams {
    /// How many activities a page has. The API sends 20 when it's not set.
    #[uniffi(default = None)]
    pub number: Option<u32>,
    /// Which page to send, counting from 1.
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// Only activities from this time on.
    #[uniffi(default = None)]
    pub after: Option<WpGmtDateTime>,
    /// Only activities up to this time.
    #[uniffi(default = None)]
    pub before: Option<WpGmtDateTime>,
    /// Only activities in these groups, such as `post` or `plugin`. The group counts list the
    /// groups a site has.
    #[uniffi(default = [])]
    pub groups: Vec<String>,
    /// No activities in these groups.
    #[uniffi(default = [])]
    pub excluded_groups: Vec<String>,
    /// Only activities that mention this text.
    #[uniffi(default = None)]
    pub text_search: Option<String>,
}

impl AppendUrlQueryPairs for ActivityLogParams {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        query_pairs_mut
            .append_option_query_value_pair("number", self.number.as_ref())
            .append_option_query_value_pair("page", self.page.as_ref());
        append_dates_and_groups(
            query_pairs_mut,
            self.after.as_ref(),
            self.before.as_ref(),
            &self.groups,
            &self.excluded_groups,
        );
        query_pairs_mut.append_option_query_value_pair("text_search", self.text_search.as_ref());
    }
}

/// Which activities to count by group.
#[derive(Debug, Default, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ActivityLogGroupCountsParams {
    /// Only activities from this time on.
    #[uniffi(default = None)]
    pub after: Option<WpGmtDateTime>,
    /// Only activities up to this time.
    #[uniffi(default = None)]
    pub before: Option<WpGmtDateTime>,
    /// Leave out these groups.
    #[uniffi(default = [])]
    pub excluded_groups: Vec<String>,
}

impl AppendUrlQueryPairs for ActivityLogGroupCountsParams {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        append_dates_and_groups(
            query_pairs_mut,
            self.after.as_ref(),
            self.before.as_ref(),
            &[],
            &self.excluded_groups,
        );
    }
}

/// Groups go as `group[]=post&group[]=plugin`, which the API reads as a list.
fn append_dates_and_groups(
    query_pairs_mut: &mut QueryPairs,
    after: Option<&WpGmtDateTime>,
    before: Option<&WpGmtDateTime>,
    groups: &[String],
    excluded_groups: &[String],
) {
    query_pairs_mut
        .append_option_query_value_pair("after", after)
        .append_option_query_value_pair("before", before);
    for group in groups {
        query_pairs_mut.append_pair("group[]", group);
    }
    for group in excluded_groups {
        query_pairs_mut.append_pair("not_group[]", group);
    }
}

/// A page of a site's activities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawActivityLogResponse")]
pub struct ActivityLogResponse {
    /// The activities, newest first, without any in [`Self::unreadable_activities`].
    pub activities: Vec<WpComActivity>,
    /// The activities on the page that couldn't be read. Almost always empty.
    #[uniffi(default = [])]
    pub unreadable_activities: Vec<UnreadableActivity>,
    /// Which page this is, counting from 1.
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// How many pages the activities asked for fill. There are more after this one when
    /// `page` is less than this.
    #[uniffi(default = None)]
    pub total_pages: Option<u32>,
    /// How many activities match, on every page.
    #[uniffi(default = None)]
    pub total_items: Option<u64>,
    #[uniffi(default = None)]
    pub items_per_page: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawActivityLogResponse {
    #[serde(default, deserialize_with = "lenient::object")]
    current: Option<RawActivityLogPage>,
    #[serde(default, deserialize_with = "lenient::small_unsigned")]
    page: Option<u32>,
    #[serde(default, deserialize_with = "lenient::small_unsigned")]
    total_pages: Option<u32>,
    #[serde(default, deserialize_with = "lenient::unsigned")]
    total_items: Option<u64>,
    #[serde(default, deserialize_with = "lenient::small_unsigned")]
    items_per_page: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawActivityLogPage {
    #[serde(default)]
    ordered_items: Option<LenientVec<WpComActivity>>,
}

impl From<RawActivityLogResponse> for ActivityLogResponse {
    fn from(raw: RawActivityLogResponse) -> Self {
        let items = raw
            .current
            .and_then(|current| current.ordered_items)
            .unwrap_or_default();
        let unreadable_activities = items
            .invalid
            .into_iter()
            .map(|activity| UnreadableActivity {
                activity_id: serde_json::from_str::<ActivityIdentity>(activity.json.get())
                    .ok()
                    .and_then(|identity| identity.activity_id),
                error: activity.error.to_string(),
            })
            .collect();
        Self {
            activities: items.valid,
            unreadable_activities,
            page: raw.page,
            total_pages: raw.total_pages,
            total_items: raw.total_items,
            items_per_page: raw.items_per_page,
        }
    }
}

/// An activity on a page that couldn't be read. It doesn't fail the page: the page keeps the
/// activities it can read, and lists the others as these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UnreadableActivity {
    /// Which activity it is. `None` when its ID couldn't be read either.
    #[uniffi(default = None)]
    pub activity_id: Option<String>,
    /// Why it couldn't be read. A line and column in it count from the start of the activity.
    pub error: String,
}

#[derive(Deserialize)]
struct ActivityIdentity {
    #[serde(default, deserialize_with = "lenient::text")]
    activity_id: Option<String>,
}

/// How many activities each group has, for a filter to list the groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawActivityGroupCountsResponse")]
pub struct ActivityLogGroupCountsResponse {
    /// The groups that have activities, sorted by key.
    pub groups: Vec<ActivityLogGroupCount>,
    /// How many activities there are in every group.
    #[uniffi(default = None)]
    pub total_items: Option<u64>,
}

/// A group of activities and how many there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ActivityLogGroupCount {
    /// What to put in [`ActivityLogParams::groups`] to list only this group, such as `plugin`.
    pub key: String,
    /// The group's name to show, such as "Plugins".
    #[uniffi(default = None)]
    pub name: Option<String>,
    #[uniffi(default = None)]
    pub count: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawActivityGroupCountsResponse {
    // The API sends an empty list rather than an empty object when there are no groups.
    #[serde(default, deserialize_with = "lenient::object")]
    groups: Option<BTreeMap<String, LenientObject<RawActivityGroupCount>>>,
    #[serde(default, deserialize_with = "lenient::unsigned")]
    total_items: Option<u64>,
}

#[derive(Deserialize)]
struct RawActivityGroupCount {
    #[serde(default, deserialize_with = "lenient::text")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient::unsigned")]
    count: Option<u64>,
}

impl From<RawActivityGroupCountsResponse> for ActivityLogGroupCountsResponse {
    fn from(raw: RawActivityGroupCountsResponse) -> Self {
        let groups = raw
            .groups
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(key, LenientObject(group))| {
                group.map(|group| ActivityLogGroupCount {
                    key,
                    name: group.name,
                    count: group.count,
                })
            })
            .collect();
        Self {
            groups,
            total_items: raw.total_items,
        }
    }
}

/// An object, or `None` for anything else.
struct LenientObject<T>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for LenientObject<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        lenient::object(d).map(LenientObject)
    }
}

fn indices<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ActivityLogIndices>, D::Error> {
    Ok(lenient::index_pair(d)?.map(|(start, end)| ActivityLogIndices { start, end }))
}

fn required_text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    lenient::text(d)?.ok_or_else(|| de::Error::custom("expected text that isn't empty"))
}

mod styled_runs;
pub use styled_runs::activity_log_content_styled_runs;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(value: serde_json::Value) -> ActivityLogResponse {
        serde_json::from_value(value).expect("the page parses")
    }

    #[test]
    fn test_a_page_of_activities() {
        let page = page(json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "summary": "Activity log",
            "type": "OrderedCollection",
            "totalItems": 41,
            "page": 2,
            "totalPages": 3,
            "itemsPerPage": 20,
            "current": {
                "type": "OrderedCollectionPage",
                "totalItems": 1,
                "orderedItems": [{
                    "summary": "Plugin updated",
                    "content": {
                        "text": "Example Plugin updated to 1.2.3",
                        "ranges": [{
                            "type": "plugin", "indices": [0, 14], "id": "1",
                            "slug": "example-plugin", "site_slug": "example.wordpress.com"
                        }]
                    },
                    "name": "plugin__updated",
                    "actor": {
                        "type": "Person", "name": "Sam Example", "external_user_id": 2,
                        "wpcom_user_id": "701", "role": "administrator",
                        "icon": {
                            "type": "Image", "url": "https://example.com/avatar.png",
                            "width": 96, "height": 96
                        }
                    },
                    "type": "Announce",
                    "published": "2026-11-30T17:04:12.345+00:00",
                    "generator": { "jetpack_version": 14.1, "blog_id": 801 },
                    "is_rewindable": true,
                    "rewind_id": "1764522252.345",
                    "gridicon": "plugins",
                    "status": "success",
                    "activity_id": "AZexample1"
                }]
            }
        }));
        assert_eq!(page.page, Some(2));
        assert_eq!(page.total_pages, Some(3));
        assert_eq!(page.total_items, Some(41));
        assert_eq!(page.items_per_page, Some(20));
        assert!(page.unreadable_activities.is_empty());

        let [activity] = &page.activities[..] else {
            panic!("Expected one activity: {:?}", page.activities);
        };
        assert_eq!(activity.activity_id, "AZexample1");
        assert_eq!(activity.summary.as_deref(), Some("Plugin updated"));
        assert_eq!(activity.name.as_deref(), Some("plugin__updated"));
        assert_eq!(activity.gridicon.as_deref(), Some("plugins"));
        assert_eq!(activity.status, Some(ActivityLogStatus::Success));
        assert_eq!(activity.is_rewindable, Some(true));
        assert_eq!(activity.rewind_id.as_deref(), Some("1764522252.345"));
        assert_eq!(
            activity.published,
            Some("2026-11-30T17:04:12.345Z".parse().unwrap())
        );
        assert_eq!(
            activity.actor,
            Some(ActivityLogActor {
                kind: Some(ActivityLogActorKind::Person),
                name: Some("Sam Example".to_string()),
                wpcom_user_id: Some(WpComUserId(701)),
                avatar_url: Some("https://example.com/avatar.png".to_string()),
                role: Some("administrator".to_string()),
                is_mcp_agent: None,
                mcp_client: None,
            })
        );
        let content = activity.content.as_ref().expect("the activity has content");
        assert_eq!(content.text, "Example Plugin updated to 1.2.3");
        assert_eq!(
            content.ranges,
            [ActivityLogRange {
                kind: Some(ActivityLogRangeKind::Plugin),
                indices: Some(ActivityLogIndices { start: 0, end: 14 }),
                url: None,
                uri: None,
                id: Some("1".to_string()),
                parent: None,
                site_id: None,
                post_id: None,
                root_id: None,
                slug: Some("example-plugin".to_string()),
                site_slug: Some("example.wordpress.com".to_string()),
                section: None,
                intent: None,
            }]
        );
    }

    #[test]
    fn test_an_empty_log_has_no_current_page() {
        let page = page(json!({ "totalItems": 0, "page": 1, "totalPages": 0, "itemsPerPage": 20 }));
        assert!(page.activities.is_empty());
        assert_eq!(page.total_items, Some(0));
    }

    #[test]
    fn test_an_activity_without_an_id_does_not_fail_the_page() {
        let page = page(json!({
            "current": {
                "orderedItems": [
                    { "activity_id": "AZexample1", "summary": "Post published" },
                    { "summary": "Missing its ID" },
                    { "activity_id": 7, "published": "not a date", "content": "text, not an object" }
                ]
            }
        }));
        let ids: Vec<_> = page
            .activities
            .iter()
            .map(|activity| activity.activity_id.as_str())
            .collect();
        assert_eq!(ids, ["AZexample1", "7"]);
        assert_eq!(page.activities[1].published, None);
        assert_eq!(page.activities[1].content, None);
        let [unreadable] = &page.unreadable_activities[..] else {
            panic!("Expected one unreadable activity");
        };
        assert_eq!(unreadable.activity_id, None);
    }

    #[test]
    fn test_unusual_values_read_as_absent() {
        let activity: WpComActivity = serde_json::from_value(json!({
            "activity_id": "AZexample1",
            "status": null,
            "is_rewindable": "1",
            "rewind_id": null,
            "content": {
                "text": "Hello",
                "ranges": [
                    { "type": "b", "indices": "0,5" },
                    "not a range",
                    { "type": "comment", "indices": [0, 5], "id": 501, "root_id": 601, "site_id": "801" }
                ]
            },
            "actor": { "type": "Application", "name": "Jetpack", "wpcom_user_id": 0, "icon": [] }
        }))
        .unwrap();
        assert_eq!(activity.status, None);
        assert_eq!(activity.is_rewindable, Some(true));
        let actor = activity.actor.unwrap();
        assert_eq!(actor.kind, Some(ActivityLogActorKind::Application));
        assert_eq!(actor.wpcom_user_id, None);
        assert_eq!(actor.avatar_url, None);
        let ranges = activity.content.unwrap().ranges;
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].indices, None);
        assert_eq!(ranges[1].id.as_deref(), Some("501"));
        assert_eq!(ranges[1].root_id, Some(PostId(601)));
        assert_eq!(ranges[1].site_id, Some(WpComSiteId(801)));
    }

    #[test]
    fn test_group_counts() {
        let counts: ActivityLogGroupCountsResponse = serde_json::from_value(json!({
            "totalItems": 12,
            "groups": {
                "post": { "name": "Posts and pages", "count": 9 },
                "plugin": { "name": "Plugins", "count": "3" },
                "broken": "not a group"
            }
        }))
        .unwrap();
        assert_eq!(counts.total_items, Some(12));
        assert_eq!(
            counts.groups,
            [
                ActivityLogGroupCount {
                    key: "plugin".to_string(),
                    name: Some("Plugins".to_string()),
                    count: Some(3),
                },
                ActivityLogGroupCount {
                    key: "post".to_string(),
                    name: Some("Posts and pages".to_string()),
                    count: Some(9),
                },
            ]
        );

        let empty: ActivityLogGroupCountsResponse =
            serde_json::from_value(json!({ "totalItems": 0, "groups": [] })).unwrap();
        assert!(empty.groups.is_empty());
    }
}
