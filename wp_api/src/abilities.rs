//! Types for the [Abilities API](https://developer.wordpress.org/rest-api/reference/abilities/),
//! the `wp-abilities/v1` namespace WordPress 6.9 added.
//!
//! An ability is a named unit of work a site exposes, and the run route —
//! `wp-abilities/v1/abilities/<name>/run` — executes one. Only the abilities
//! this crate models are reachable, because the HTTP method the route accepts
//! is a property of the ability and not of the route: see
//! [`crate::request::endpoint::abilities_endpoint`].
//!
//! `wp-abilities/v1` appears in the REST API root's `namespaces` from 6.9
//! onwards, so [`crate::login::WpApiDetails::has_namespace`] tells a caller
//! whether to ask at all; a site without it answers
//! [`crate::api_error::WpErrorCode::NoRoute`]. The namespace is not a guarantee that a
//! particular ability is there, though: a plugin can unregister a core ability,
//! and the standalone Abilities API feature plugin can register the namespace
//! on an older core that has no core abilities behind it. Either way the run
//! route answers [`crate::api_error::WpErrorCode::AbilityNotFound`].

use crate::url_query::{AppendUrlQueryPairs, QueryPairs};
use serde::{Deserialize, Serialize};

/// Input for the `core/get-site-info` ability.
#[derive(Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct AbilityGetSiteInfoParams {
    /// The fields to return. An empty list returns all of them.
    ///
    /// This is the ability's own input, not the REST API's `_fields`: the run
    /// route is registered with `data_processing => false`, so the response is
    /// the ability's raw output and the REST API's field filtering never sees
    /// it.
    #[uniffi(default = [])]
    pub fields: Vec<AbilityGetSiteInfoField>,
}

impl AppendUrlQueryPairs for &AbilityGetSiteInfoParams {
    fn append_query_pairs(&self, query_pairs: &mut QueryPairs) {
        // The run route reads its `input` from the query string on GET, and PHP
        // reads `input[fields][]=version&input[fields][]=url` as
        // `input => ['fields' => ['version', 'url']]`, which is the shape the
        // ability's input schema expects. Sending no pair at all leaves `input`
        // unset, which the ability reads as "every field".
        self.fields.iter().for_each(|field| {
            query_pairs.append_pair("input[fields][]", field.as_str());
        });
    }
}

/// A field of the `core/get-site-info` ability's output, as named by its input
/// schema's `fields` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AbilityGetSiteInfoField {
    Name,
    Description,
    Url,
    Wpurl,
    AdminEmail,
    Charset,
    Language,
    Version,
}

impl AbilityGetSiteInfoField {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Description => "description",
            Self::Url => "url",
            Self::Wpurl => "wpurl",
            Self::AdminEmail => "admin_email",
            Self::Charset => "charset",
            Self::Language => "language",
            Self::Version => "version",
        }
    }
}

/// What the `core/get-site-info` ability returns.
///
/// Every field is optional because the ability returns only the fields
/// [`AbilityGetSiteInfoParams::fields`] asked for.
#[derive(Debug, Serialize, Deserialize, uniffi::Record)]
pub struct AbilityGetSiteInfoResponse {
    /// The site title.
    pub name: Option<String>,
    /// The site tagline.
    pub description: Option<String>,
    /// The public URL where visitors access the site. May differ from
    /// [`Self::wpurl`].
    pub url: Option<String>,
    /// The URL where WordPress core files are served. May differ from
    /// [`Self::url`].
    pub wpurl: Option<String>,
    /// The site administrator email address.
    pub admin_email: Option<String>,
    /// The site character encoding.
    pub charset: Option<String>,
    /// The site locale in dash form, such as `en-US`.
    pub language: Option<String>,
    /// The WordPress core version running on the site, such as `6.9`.
    ///
    /// This is the only place the REST API publishes the version of a
    /// self-hosted site: `/wp/v2` doesn't carry it anywhere, which is why
    /// reading it used to need `wp.getOptions` over XML-RPC.
    pub version: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit_test_common::assert_expected_query_pairs;
    use rstest::*;

    #[rstest]
    #[case(AbilityGetSiteInfoParams::default(), "")]
    #[case(
        AbilityGetSiteInfoParams { fields: vec![AbilityGetSiteInfoField::Version] },
        "input%5Bfields%5D%5B%5D=version"
    )]
    #[case(
        AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Version, AbilityGetSiteInfoField::Url],
        },
        "input%5Bfields%5D%5B%5D=version&input%5Bfields%5D%5B%5D=url"
    )]
    #[case(
        AbilityGetSiteInfoParams { fields: all_fields() },
        "input%5Bfields%5D%5B%5D=name&input%5Bfields%5D%5B%5D=description&input%5Bfields%5D%5B%5D=url&input%5Bfields%5D%5B%5D=wpurl&input%5Bfields%5D%5B%5D=admin_email&input%5Bfields%5D%5B%5D=charset&input%5Bfields%5D%5B%5D=language&input%5Bfields%5D%5B%5D=version"
    )]
    fn get_site_info_params_query_pairs(
        #[case] params: AbilityGetSiteInfoParams,
        #[case] expected_query: &str,
    ) {
        assert_expected_query_pairs(&params, expected_query);
    }

    /// Reading a response that carries only the field the request asked for.
    #[test]
    fn deserialize_version_only_response() {
        let response: AbilityGetSiteInfoResponse =
            serde_json::from_str(r#"{"version":"7.2"}"#).expect("valid ability output");
        assert_eq!(response.version.as_deref(), Some("7.2"));
        assert_eq!(response.name, None);
        assert_eq!(response.url, None);
    }

    fn all_fields() -> Vec<AbilityGetSiteInfoField> {
        vec![
            AbilityGetSiteInfoField::Name,
            AbilityGetSiteInfoField::Description,
            AbilityGetSiteInfoField::Url,
            AbilityGetSiteInfoField::Wpurl,
            AbilityGetSiteInfoField::AdminEmail,
            AbilityGetSiteInfoField::Charset,
            AbilityGetSiteInfoField::Language,
            AbilityGetSiteInfoField::Version,
        ]
    }
}
