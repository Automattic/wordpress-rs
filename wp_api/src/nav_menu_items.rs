use crate::{
    JsonValue, WpApiParamOrder,
    date::WpGmtDateTime,
    impl_as_query_value_from_to_string,
    nav_menus::NavMenuId,
    posts::{WpApiParamPostsOrderBy, WpApiParamPostsSearchColumn, WpApiParamPostsTaxRelation},
    url_query::{
        AppendUrlQueryPairs, FromUrlQueryPairs, QueryPairs, QueryPairsExtension, UrlQueryPairsMap,
    },
    wp_content_i64_id,
};
use serde::{Deserialize, Serialize};
use std::{str::FromStr, sync::Arc};
use wp_contextual::WpContextual;
use wp_derive::WpDeriveParamsField;

wp_content_i64_id!(NavMenuItemId);

/// Status of a nav menu item.
///
/// WordPress only supports two statuses for nav menu items: `publish` and `draft`.
/// Any other status values will be coerced to one of these by WordPress core.
///
/// See:
/// https://github.com/WordPress/WordPress/blob/b27e369cb25445784bc014d6fa731558beaf320d/wp-includes/nav-menu.php#L548
/// https://github.com/WordPress/WordPress/blob/b27e369cb25445784bc014d6fa731558beaf320d/wp-includes/nav-menu.php#L612
#[derive(
    Debug,
    Default,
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
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum NavMenuItemStatus {
    #[default]
    Publish,
    Draft,
}

impl_as_query_value_from_to_string!(NavMenuItemStatus);

#[derive(Debug, Default, PartialEq, Eq, uniffi::Record, WpDeriveParamsField)]
#[supports_pagination(true)]
pub struct NavMenuItemListParams {
    /// Current page of the collection.
    /// Default: `1`
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// Maximum number of items to be returned in result set.
    /// Default: `100`
    #[uniffi(default = None)]
    pub per_page: Option<u32>,
    /// Limit results to those matching a string.
    #[uniffi(default = None)]
    pub search: Option<String>,
    /// Limit response to posts published after a given ISO8601 compliant date.
    #[uniffi(default = None)]
    pub after: Option<WpGmtDateTime>,
    /// Limit response to posts modified after a given ISO8601 compliant date.
    #[uniffi(default = None)]
    pub modified_after: Option<WpGmtDateTime>,
    /// Limit response to posts published before a given ISO8601 compliant date.
    #[uniffi(default = None)]
    pub before: Option<WpGmtDateTime>,
    /// Limit response to posts modified before a given ISO8601 compliant date.
    #[uniffi(default = None)]
    pub modified_before: Option<WpGmtDateTime>,
    /// Ensure result set excludes specific IDs.
    #[uniffi(default = [])]
    pub exclude: Vec<NavMenuItemId>,
    /// Limit result set to specific IDs.
    #[uniffi(default = [])]
    pub include: Vec<NavMenuItemId>,
    /// Offset the result set by a specific number of items.
    #[uniffi(default = None)]
    pub offset: Option<u32>,
    /// Order sort attribute ascending or descending.
    /// Default: asc
    /// One of: asc, desc
    #[uniffi(default = None)]
    pub order: Option<WpApiParamOrder>,
    /// Sort collection by object attribute.
    /// Default: menu_order
    /// One of: author, date, id, include, modified, parent, relevance, slug, include_slugs, title, menu_order
    #[uniffi(default = None)]
    #[field_name("orderby")]
    pub orderby: Option<WpApiParamPostsOrderBy>,
    /// Array of column names to be searched.
    #[uniffi(default = [])]
    pub search_columns: Vec<WpApiParamPostsSearchColumn>,
    /// Limit result set to posts with one or more specific slugs.
    #[uniffi(default = [])]
    pub slug: Vec<String>,
    /// Limit result set to posts assigned one or more statuses.
    /// Default: publish
    #[uniffi(default = [])]
    pub status: Vec<NavMenuItemStatus>,
    /// Limit result set based on relationship between multiple taxonomies.
    /// One of: AND, OR
    #[uniffi(default = None)]
    pub tax_relation: Option<WpApiParamPostsTaxRelation>,
    /// Limit result set to items with specific terms assigned in the menus taxonomy.
    #[uniffi(default = [])]
    pub menus: Vec<NavMenuId>,
    /// Limit result set to items except those with specific terms assigned in the menus taxonomy.
    #[uniffi(default = [])]
    pub menus_exclude: Vec<NavMenuId>,
    /// Limit result set to posts with a specific menu_order value.
    #[uniffi(default = None)]
    pub menu_order: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, uniffi::Record)]
pub struct NavMenuItemDeleteResponse {
    pub deleted: bool,
    pub previous: NavMenuItemWithEditContext,
}

#[derive(Debug, Default, Serialize, uniffi::Record)]
pub struct NavMenuItemCreateParams {
    /// The title for the object.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The family of objects originally represented, such as "post_type" or "taxonomy".
    /// Default: custom
    /// One of: taxonomy, post_type, post_type_archive, custom
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "type")]
    pub nav_menu_item_type: Option<NavMenuItemType>,
    /// A named status for the object.
    /// Default: publish
    /// One of: publish, draft
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<NavMenuItemStatus>,
    /// The ID for the parent of the object.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<NavMenuItemId>,
    /// Text for the title attribute of the link element for this menu item.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attr_title: Option<String>,
    /// Class names for the link element of this menu item.
    #[uniffi(default = [])]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// The description of this menu item.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The DB ID of the nav_menu_item that is this item's menu parent, if any, otherwise 0.
    /// Default: 1
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu_order: Option<i64>,
    /// The type of object originally represented, such as "category", "post", or "attachment".
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// The database ID of the original object this menu item represents, for example the ID for posts or the term_id for categories.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_id: Option<i64>,
    /// The target attribute of the link element for this menu item.
    /// One of: _blank, (empty string)
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The URL to which this menu item points.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The XFN relationship expressed in the link of this menu item.
    #[uniffi(default = [])]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub xfn: Vec<String>,
    /// The terms assigned to the object in the nav_menu taxonomy.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menus: Option<NavMenuId>,
    /// Meta fields.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Arc<NavMenuItemMeta>>,
}

#[derive(Debug, Default, Serialize, uniffi::Record)]
pub struct NavMenuItemUpdateParams {
    /// The title for the object.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The family of objects originally represented, such as "post_type" or "taxonomy".
    /// One of: taxonomy, post_type, post_type_archive, custom
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "type")]
    pub nav_menu_item_type: Option<NavMenuItemType>,
    /// A named status for the object.
    /// One of: publish, draft
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<NavMenuItemStatus>,
    /// The ID for the parent of the object.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<NavMenuItemId>,
    /// Text for the title attribute of the link element for this menu item.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attr_title: Option<String>,
    /// Class names for the link element of this menu item.
    #[uniffi(default = [])]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// The description of this menu item.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The DB ID of the nav_menu_item that is this item's menu parent, if any, otherwise 0.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu_order: Option<i64>,
    /// The type of object originally represented, such as "category", "post", or "attachment".
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// The database ID of the original object this menu item represents, for example the ID for posts or the term_id for categories.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_id: Option<i64>,
    /// The target attribute of the link element for this menu item.
    /// One of: _blank, (empty string)
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The URL to which this menu item points.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The XFN relationship expressed in the link of this menu item.
    #[uniffi(default = [])]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub xfn: Vec<String>,
    /// The terms assigned to the object in the nav_menu taxonomy.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menus: Option<NavMenuId>,
    /// Meta fields.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Arc<NavMenuItemMeta>>,
}

/// Lossless wrapper around a nav menu item's `meta` JSON payload.
///
/// WordPress menu item meta can contain heterogeneous values registered by plugins
/// and themes. Wrapping `serde_json::Value` preserves the wire payload without
/// coupling this crate to specific meta keys.
#[derive(Debug, Clone, Eq, PartialEq, Hash, Serialize, Deserialize, uniffi::Object)]
#[uniffi::export(Eq, Hash)]
#[serde(transparent)]
pub struct NavMenuItemMeta {
    pub(crate) inner: serde_json::Value,
}

#[uniffi::export]
impl NavMenuItemMeta {
    /// Constructs an empty `NavMenuItemMeta` with no keys held. The serialized form
    /// is `{}`.
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(NavMenuItemMeta {
            inner: serde_json::Value::Object(serde_json::Map::new()),
        })
    }

    /// Returns a new `NavMenuItemMeta` with `key` set to `value`. The receiver
    /// `Arc` is not mutated.
    ///
    /// If `inner` is not a JSON object (for example when WordPress sends `[]`
    /// for unregistered menu item meta), the result is a fresh object containing
    /// only `(key, value)`.
    pub fn with_value(self: Arc<Self>, key: String, value: JsonValue) -> Arc<Self> {
        let mut new_map = match &self.inner {
            serde_json::Value::Object(map) => map.clone(),
            _ => serde_json::Map::new(),
        };
        new_map.insert(key, value.into());
        Arc::new(NavMenuItemMeta {
            inner: serde_json::Value::Object(new_map),
        })
    }

    /// Returns the value at `key`, or `None` if `key` is absent or the inner
    /// value is not a JSON object.
    pub fn value_for_key(&self, key: &str) -> Option<JsonValue> {
        self.inner.get(key).map(JsonValue::from)
    }
}

#[derive(
    Debug,
    Default,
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
pub enum NavMenuItemType {
    Taxonomy,
    PostType,
    PostTypeArchive,
    #[default]
    Custom,
}

impl_as_query_value_from_to_string!(NavMenuItemType);

/// Converts a string to a `NavMenuItemType` enum value.
/// Returns `NavMenuItemType::Custom` if the string doesn't match any known variant.
#[uniffi::export]
fn nav_menu_item_type_from_string(value: String) -> NavMenuItemType {
    NavMenuItemType::from_str(value.as_str()).unwrap_or(NavMenuItemType::Custom)
}

#[derive(Debug, Serialize, Deserialize, uniffi::Record, WpContextual)]
pub struct SparseNavMenuItem {
    #[WpContext(edit, embed, view)]
    #[WpContextualField]
    pub title: Option<SparseNavMenuItemTitle>,
    #[WpContext(edit, embed, view)]
    pub id: Option<NavMenuItemId>,
    #[WpContext(edit, embed, view)]
    pub type_label: Option<String>,
    #[serde(rename = "type")]
    #[WpContext(edit, embed, view)]
    pub item_type: Option<NavMenuItemType>,
    #[WpContext(edit, embed, view)]
    pub status: Option<NavMenuItemStatus>,
    #[WpContext(edit, embed, view)]
    pub parent: Option<NavMenuItemId>,
    #[WpContext(edit, embed, view)]
    pub attr_title: Option<String>,
    #[WpContext(edit, embed, view)]
    pub classes: Option<Vec<String>>,
    #[WpContext(edit, embed, view)]
    pub description: Option<String>,
    #[WpContext(edit, embed, view)]
    pub menu_order: Option<i64>,
    #[WpContext(edit, embed, view)]
    pub object: Option<String>,
    #[WpContext(edit, embed, view)]
    pub object_id: Option<i64>,
    #[WpContext(edit, embed, view)]
    pub target: Option<String>,
    #[WpContext(edit, embed, view)]
    pub url: Option<String>,
    #[WpContext(edit, embed, view)]
    pub xfn: Option<Vec<String>>,
    #[WpContext(edit, embed, view)]
    pub invalid: Option<bool>,
    #[WpContext(edit, view)]
    #[WpContextualOption]
    pub menus: Option<NavMenuId>,
    /// Meta fields.
    #[WpContext(edit, view)]
    #[WpContextualOption]
    pub meta: Option<Arc<NavMenuItemMeta>>,
}

#[derive(Debug, Serialize, Deserialize, uniffi::Record, WpContextual)]
pub struct SparseNavMenuItemTitle {
    #[WpContext(edit)]
    #[WpContextualOption]
    pub raw: Option<String>,
    #[WpContext(edit, embed, view)]
    pub rendered: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_menu_item_meta_new_serializes_to_empty_object() {
        let meta = NavMenuItemMeta::new();
        assert_eq!(serde_json::to_string(&*meta).unwrap(), "{}");
    }

    #[test]
    fn nav_menu_item_meta_round_trips_object_and_empty_array() {
        let object = serde_json::json!({"custom": [true, 42, {"nested": null}]});
        let meta: NavMenuItemMeta = serde_json::from_value(object.clone()).unwrap();
        assert_eq!(serde_json::to_value(meta).unwrap(), object);

        let empty_array: NavMenuItemMeta = serde_json::from_str("[]").unwrap();
        assert_eq!(serde_json::to_string(&empty_array).unwrap(), "[]");
        assert_eq!(empty_array.value_for_key("custom"), None);

        let updated = Arc::new(empty_array)
            .with_value("custom".to_string(), JsonValue::String("value".to_string()));
        assert_eq!(
            updated.value_for_key("custom"),
            Some(JsonValue::String("value".to_string()))
        );
        assert_eq!(
            serde_json::to_string(&*updated).unwrap(),
            r#"{"custom":"value"}"#
        );
    }

    #[test]
    fn nav_menu_item_meta_with_value_does_not_mutate_original() {
        let original = NavMenuItemMeta::new();
        let updated = original
            .clone()
            .with_value("enabled".to_string(), JsonValue::Bool(true));

        assert_eq!(original.value_for_key("enabled"), None);
        assert_eq!(
            updated.value_for_key("enabled"),
            Some(JsonValue::Bool(true))
        );
    }

    #[test]
    fn nav_menu_item_params_serialize_meta_optionally() {
        let without_meta = NavMenuItemCreateParams {
            title: Some("Home".to_string()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&without_meta).unwrap(),
            r#"{"title":"Home"}"#
        );

        let with_meta = NavMenuItemCreateParams {
            title: Some("Home".to_string()),
            meta: Some(
                NavMenuItemMeta::new()
                    .with_value("note".to_string(), JsonValue::String("header".to_string())),
            ),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&with_meta).unwrap(),
            r#"{"title":"Home","meta":{"note":"header"}}"#
        );

        let update_without_meta = NavMenuItemUpdateParams::default();
        assert_eq!(serde_json::to_string(&update_without_meta).unwrap(), "{}");

        let update_with_empty_meta = NavMenuItemUpdateParams {
            meta: Some(NavMenuItemMeta::new()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&update_with_empty_meta).unwrap(),
            r#"{"meta":{}}"#
        );
    }

    #[test]
    fn nav_menu_item_deserializes_optional_meta_in_sparse_and_edit_responses() {
        let mut json = serde_json::json!({
            "title": {"raw": "Home", "rendered": "Home"},
            "id": 7,
            "type_label": "Custom Link",
            "type": "custom",
            "status": "publish",
            "parent": 0,
            "attr_title": "",
            "classes": [],
            "description": "",
            "menu_order": 1,
            "object": "custom",
            "object_id": 7,
            "target": "",
            "url": "https://example.com/",
            "xfn": [],
            "invalid": false,
            "meta": {"theme_slot": "top"}
        });
        let sparse: SparseNavMenuItem = serde_json::from_value(json.clone()).unwrap();
        let item: NavMenuItemWithEditContext = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(sparse.meta, item.meta);
        assert_eq!(
            item.meta
                .as_deref()
                .and_then(|m| m.value_for_key("theme_slot")),
            Some(JsonValue::String("top".to_string()))
        );

        json.as_object_mut().unwrap().remove("meta");
        let sparse: SparseNavMenuItem = serde_json::from_value(json.clone()).unwrap();
        let item: NavMenuItemWithEditContext = serde_json::from_value(json).unwrap();
        assert_eq!(sparse.meta, None);
        assert_eq!(item.meta, None);
    }
}
