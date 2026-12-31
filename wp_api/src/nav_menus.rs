use crate::{
    JsonValue, WpApiParamOrder, impl_as_query_value_from_to_string,
    posts::PostId,
    url_query::{
        AppendUrlQueryPairs, FromUrlQueryPairs, QueryPairs, QueryPairsExtension, UrlQueryPairsMap,
    },
    wp_content_i64_id,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use wp_contextual::WpContextual;
use wp_derive::WpDeriveParamsField;

#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    uniffi::Enum,
    strum_macros::EnumString,
    strum_macros::Display,
)]
#[strum(serialize_all = "snake_case")]
pub enum WpApiParamNavMenusOrderBy {
    Id,
    Include,
    #[default]
    Name,
    Slug,
    IncludeSlugs,
    TermGroup,
    Description,
    Count,
}

impl_as_query_value_from_to_string!(WpApiParamNavMenusOrderBy);

#[derive(Debug, Default, PartialEq, Eq, uniffi::Record, WpDeriveParamsField)]
#[supports_pagination(true)]
pub struct NavMenuListParams {
    /// Current page of the collection.
    /// Default: `1`
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// Maximum number of items to be returned in result set.
    /// Default: `10`
    #[uniffi(default = None)]
    pub per_page: Option<u32>,
    /// Limit results to those matching a string.
    #[uniffi(default = None)]
    pub search: Option<String>,
    /// Ensure result set excludes specific IDs.
    #[uniffi(default = [])]
    pub exclude: Vec<NavMenuId>,
    /// Limit result set to specific IDs.
    #[uniffi(default = [])]
    pub include: Vec<NavMenuId>,
    /// Offset the result set by a specific number of items.
    #[uniffi(default = None)]
    pub offset: Option<u32>,
    /// Order sort attribute ascending or descending.
    /// Default: asc
    /// One of: asc, desc
    #[uniffi(default = None)]
    pub order: Option<WpApiParamOrder>,
    /// Sort collection by term attribute.
    /// Default: name
    /// One of: id, include, name, slug, include_slugs, term_group, description, count
    #[uniffi(default = None)]
    #[field_name("orderby")]
    pub orderby: Option<WpApiParamNavMenusOrderBy>,
    /// Whether to hide terms not assigned to any posts.
    #[uniffi(default = None)]
    pub hide_empty: Option<bool>,
    /// Limit result set to terms assigned to a specific post.
    /// This param must be a valid nav_menu_item ID.
    #[uniffi(default = None)]
    pub post: Option<PostId>,
    /// Limit result set to terms with one or more specific slugs.
    #[uniffi(default = [])]
    pub slug: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, uniffi::Record)]
pub struct NavMenuDeleteResponse {
    pub deleted: bool,
    pub previous: NavMenuWithEditContext,
}

#[derive(Debug, Default, Serialize, uniffi::Record)]
pub struct NavMenuCreateParams {
    /// HTML description of the term.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// HTML title for the term.
    /// Required
    pub name: String,
    /// An alphanumeric identifier for the term unique to its type.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// The locations assigned to the menu.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locations: Option<Vec<String>>,
    /// Whether to automatically add top level pages to this menu.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_add: Option<bool>,
    /// Meta fields.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Arc<NavMenuMeta>>,
}

#[derive(Debug, Default, Serialize, uniffi::Record)]
pub struct NavMenuUpdateParams {
    /// HTML description of the term.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// HTML title for the term.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The locations assigned to the menu.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locations: Option<Vec<String>>,
    /// Whether to automatically add top level pages to this menu.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_add: Option<bool>,
    /// Meta fields.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Arc<NavMenuMeta>>,
    //
    // Note that even though the documentation states `slug` is updatable, it's not:
    // https://github.com/WordPress/WordPress/blob/b27e369cb25445784bc014d6fa731558beaf320d/wp-includes/nav-menu.php#L325
}

/// Lossless wrapper around a nav menu's `meta` JSON payload.
///
/// WordPress term meta can contain heterogeneous values registered by plugins
/// and themes. Wrapping `serde_json::Value` preserves the wire payload without
/// coupling this crate to specific meta keys.
#[derive(Debug, Clone, Eq, PartialEq, Hash, Serialize, Deserialize, uniffi::Object)]
#[uniffi::export(Eq, Hash)]
#[serde(transparent)]
pub struct NavMenuMeta {
    pub(crate) inner: serde_json::Value,
}

#[uniffi::export]
impl NavMenuMeta {
    /// Constructs an empty `NavMenuMeta` with no keys held. The serialized form
    /// is `{}`.
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(NavMenuMeta {
            inner: serde_json::Value::Object(serde_json::Map::new()),
        })
    }

    /// Returns a new `NavMenuMeta` with `key` set to `value`. The receiver
    /// `Arc` is not mutated.
    ///
    /// If `inner` is not a JSON object (for example when WordPress sends `[]`
    /// for unregistered term meta), the result is a fresh object containing
    /// only `(key, value)`.
    pub fn with_value(self: Arc<Self>, key: String, value: JsonValue) -> Arc<Self> {
        let mut new_map = match &self.inner {
            serde_json::Value::Object(map) => map.clone(),
            _ => serde_json::Map::new(),
        };
        new_map.insert(key, value.into());
        Arc::new(NavMenuMeta {
            inner: serde_json::Value::Object(new_map),
        })
    }

    /// Returns the value at `key`, or `None` if `key` is absent or the inner
    /// value is not a JSON object.
    pub fn value_for_key(&self, key: &str) -> Option<JsonValue> {
        self.inner.get(key).map(JsonValue::from)
    }
}

wp_content_i64_id!(NavMenuId);

#[derive(Debug, Serialize, Deserialize, uniffi::Record, WpContextual)]
pub struct SparseNavMenu {
    /// Unique identifier for the term.
    #[WpContext(edit, embed, view)]
    pub id: Option<NavMenuId>,
    /// HTML description of the term.
    #[WpContext(edit, view)]
    pub description: Option<String>,
    /// HTML title for the term.
    #[WpContext(edit, embed, view)]
    pub name: Option<String>,
    /// An alphanumeric identifier for the term unique to its type.
    #[WpContext(edit, embed, view)]
    pub slug: Option<String>,
    /// The locations assigned to the menu.
    #[WpContext(edit, view)]
    pub locations: Option<Vec<String>>,
    /// Whether to automatically add top level pages to this menu.
    #[WpContext(edit, view)]
    pub auto_add: Option<bool>,
    /// Meta fields.
    #[WpContext(edit, view)]
    #[WpContextualOption]
    pub meta: Option<Arc<NavMenuMeta>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_menu_meta_new_serializes_to_empty_object() {
        let meta = NavMenuMeta::new();
        assert_eq!(serde_json::to_string(&*meta).unwrap(), "{}");
    }

    #[test]
    fn nav_menu_meta_round_trips_object_and_empty_array() {
        let empty_array: NavMenuMeta = serde_json::from_str("[]").unwrap();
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
    fn nav_menu_meta_with_value_does_not_mutate_original() {
        let original = NavMenuMeta::new();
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
    fn nav_menu_params_serialize_meta_optionally() {
        let without_meta = NavMenuCreateParams {
            name: "Primary".to_string(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&without_meta).unwrap(),
            r#"{"name":"Primary"}"#
        );

        let with_meta = NavMenuCreateParams {
            name: "Primary".to_string(),
            meta: Some(
                NavMenuMeta::new()
                    .with_value("note".to_string(), JsonValue::String("header".to_string())),
            ),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&with_meta).unwrap(),
            r#"{"name":"Primary","meta":{"note":"header"}}"#
        );

        let update_without_meta = NavMenuUpdateParams::default();
        assert_eq!(serde_json::to_string(&update_without_meta).unwrap(), "{}");

        let update_with_empty_meta = NavMenuUpdateParams {
            meta: Some(NavMenuMeta::new()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&update_with_empty_meta).unwrap(),
            r#"{"meta":{}}"#
        );
    }

    #[test]
    fn sparse_nav_menu_deserializes_meta_in_edit_context() {
        let json = r#"{
            "id": 7,
            "description": "",
            "name": "Primary",
            "slug": "primary",
            "locations": [],
            "auto_add": false,
            "meta": {"theme_slot": "top"}
        }"#;
        let menu: NavMenuWithEditContext = serde_json::from_str(json).unwrap();
        assert_eq!(
            menu.meta
                .as_deref()
                .and_then(|m| m.value_for_key("theme_slot")),
            Some(JsonValue::String("top".to_string()))
        );

        let json_without_meta = r#"{
            "id": 7,
            "description": "",
            "name": "Primary",
            "slug": "primary",
            "locations": [],
            "auto_add": false
        }"#;
        let menu_no_meta: NavMenuWithEditContext = serde_json::from_str(json_without_meta).unwrap();
        assert_eq!(menu_no_meta.meta, None);
    }
}
