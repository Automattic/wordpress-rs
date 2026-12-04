//! Blocked sites: sites whose posts the user doesn't want the Reader to show.
//!
//! A block belongs to the account. The Reader's streams leave out a blocked site's posts.

use crate::{
    url_query::{
        AppendUrlQueryPairs, FromUrlQueryPairs, QueryPairs, QueryPairsExtension, UrlQueryPairsMap,
    },
    wp_com::WpComSiteId,
};
use serde::{Deserialize, Serialize};
use wp_derive::WpDeriveParamsField;

/// The answer to blocking or unblocking a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderBlockSiteResponse {
    /// Whether the block changed. `false`, still with a 200, when the site was already in the
    /// state asked for, when the server can't find the site, and for a site that can't be
    /// blocked.
    pub success: bool,
    /// Whether the change followed or unfollowed the site: blocking a followed site unfollows it,
    /// and unblocking a site the user followed when they blocked it follows it again.
    #[serde(rename = "modified_sub")]
    pub follow_changed: bool,
}

/// Query parameters for the list of blocked sites.
#[derive(Debug, Default, PartialEq, Eq, uniffi::Record, WpDeriveParamsField)]
#[supports_pagination(false)] // The page number is a plain parameter: the answer has no paging headers to follow.
pub struct ReaderBlockedSitesParams {
    /// The page to return, from 1.
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// How many sites a page has. The API's default is 100.
    #[uniffi(default = None)]
    pub per_page: Option<u32>,
}

/// A page of the sites the user blocked.
///
/// A page can have fewer sites than `per_page` without being the last: a blocked site the server
/// can no longer find is left out of its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderBlockedSitesResponse {
    pub sites: Vec<ReaderBlockedSite>,
    /// The page this is, from 1.
    pub page: u64,
    /// How many sites this page has.
    pub count: u64,
}

/// A site the user blocked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderBlockedSite {
    #[serde(rename = "ID")]
    pub id: WpComSiteId,
    /// Can be empty.
    pub name: String,
    #[serde(rename = "URL")]
    pub url: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_the_answer_to_a_block() {
        let changed: ReaderBlockSiteResponse =
            serde_json::from_value(json!({ "success": true, "modified_sub": true }))
                .expect("a block that unfollowed the site");
        let unchanged: ReaderBlockSiteResponse =
            serde_json::from_value(json!({ "success": false, "modified_sub": false }))
                .expect("a block that changed nothing");
        assert!(changed.success && changed.follow_changed);
        assert!(!unchanged.success && !unchanged.follow_changed);
    }

    #[test]
    fn test_the_blocked_sites() {
        let page: ReaderBlockedSitesResponse = serde_json::from_value(json!({
            "sites": [{ "ID": 123, "name": "A site", "URL": "https://example.com" }],
            "page": 1,
            "count": 1,
        }))
        .expect("a page with a site");
        assert_eq!(page.sites[0].id, WpComSiteId(123));
        assert_eq!(page.sites[0].name, "A site");
        assert_eq!(page.count, 1);

        let none: ReaderBlockedSitesResponse =
            serde_json::from_value(json!({ "sites": [], "page": 1, "count": 0 }))
                .expect("an empty page");
        assert!(none.sites.is_empty());
    }
}
