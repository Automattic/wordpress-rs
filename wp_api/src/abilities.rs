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

use crate::{
    impl_as_query_value_from_to_string,
    url_query::{AppendUrlQueryPairs, AsQueryValue, QueryPairs},
};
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

impl AppendUrlQueryPairs for AbilityGetSiteInfoParams {
    fn append_query_pairs(&self, query_pairs_mut: &mut QueryPairs) {
        // Not `append_vec_query_value_pair`: that joins a list into one
        // comma-separated pair, and the ability's input schema wants a JSON
        // array. The run route reads its `input` from the query string on GET,
        // and PHP reads a repeated `input[fields][]=version&input[fields][]=url`
        // as `input => ['fields' => ['version', 'url']]`, which is that array.
        // Sending no pair at all leaves `input` unset, which the ability reads
        // as "every field".
        self.fields.iter().for_each(|field| {
            query_pairs_mut.append_pair("input[fields][]", field.as_query_value().as_ref());
        });
    }
}

/// A field of the `core/get-site-info` ability's output, as named by its input
/// schema's `fields` enum.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    uniffi::Enum,
    strum_macros::EnumString,
    strum_macros::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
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

impl_as_query_value_from_to_string!(AbilityGetSiteInfoField);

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
        assert_expected_query_pairs(params, expected_query);
    }

    #[rstest]
    #[case("tests/abilities/response-01-version-only.json")]
    #[case("tests/abilities/response-02-all-fields.json")]
    #[case("tests/abilities/response-03-empty-strings.json")]
    #[case("tests/abilities/response-04-empty.json")]
    fn test_ability_get_site_info_response_deserialization(#[case] json_file_path: &str) {
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let _response: AbilityGetSiteInfoResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");
    }

    /// The shape CMM-3000 is for: a request that asked for `version` alone gets
    /// a response carrying nothing else, and the fields it didn't ask for read
    /// as absent.
    #[test]
    fn test_ability_get_site_info_response_version_only() {
        let json_file_path = "tests/abilities/response-01-version-only.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: AbilityGetSiteInfoResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.version.as_deref(), Some("7.2"));
        assert_eq!(response.name, None);
        assert_eq!(response.description, None);
        assert_eq!(response.url, None);
        assert_eq!(response.wpurl, None);
        assert_eq!(response.admin_email, None);
        assert_eq!(response.charset, None);
        assert_eq!(response.language, None);
    }

    /// Asking for no field in particular returns all eight. `url` and `wpurl`
    /// are separate values, so a caller mustn't read one for the other.
    #[test]
    fn test_ability_get_site_info_response_all_fields() {
        let json_file_path = "tests/abilities/response-02-all-fields.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: AbilityGetSiteInfoResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.name.as_deref(), Some("My WordPress Site"));
        assert_eq!(
            response.description.as_deref(),
            Some("Just another WordPress site")
        );
        assert_eq!(response.url.as_deref(), Some("https://example.com"));
        assert_eq!(response.wpurl.as_deref(), Some("https://example.com/wp"));
        assert_eq!(response.admin_email.as_deref(), Some("admin@example.com"));
        assert_eq!(response.charset.as_deref(), Some("UTF-8"));
        assert_eq!(response.language.as_deref(), Some("en-US"));
        assert_eq!(response.version.as_deref(), Some("7.2"));
    }

    /// An empty string is data rather than an absence: the ability reads its
    /// values out of the options table, and a site with no tagline set has an
    /// empty `description` rather than a missing one. A caller deciding whether
    /// it got an answer must not treat `Some("")` as `None`.
    #[test]
    fn test_ability_get_site_info_response_empty_strings() {
        let json_file_path = "tests/abilities/response-03-empty-strings.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: AbilityGetSiteInfoResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.name.as_deref(), Some(""));
        assert_eq!(response.description.as_deref(), Some(""));
        assert_eq!(response.version.as_deref(), Some("7.2"));
    }

    /// Every field is optional, so a response carrying none of them parses
    /// instead of failing. Core returns all eight today, but this keeps a
    /// future version that drops or renames one from becoming a parse error.
    #[test]
    fn test_ability_get_site_info_response_empty() {
        let json_file_path = "tests/abilities/response-04-empty.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: AbilityGetSiteInfoResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.name, None);
        assert_eq!(response.version, None);
    }

    /// The query-string form of each field has to match the name in the
    /// ability's input schema, or the run route answers
    /// `400 ability_invalid_input`.
    #[rstest]
    #[case(AbilityGetSiteInfoField::Name, "name")]
    #[case(AbilityGetSiteInfoField::Description, "description")]
    #[case(AbilityGetSiteInfoField::Url, "url")]
    #[case(AbilityGetSiteInfoField::Wpurl, "wpurl")]
    #[case(AbilityGetSiteInfoField::AdminEmail, "admin_email")]
    #[case(AbilityGetSiteInfoField::Charset, "charset")]
    #[case(AbilityGetSiteInfoField::Language, "language")]
    #[case(AbilityGetSiteInfoField::Version, "version")]
    fn test_ability_get_site_info_field_query_value(
        #[case] field: AbilityGetSiteInfoField,
        #[case] expected: &str,
    ) {
        assert_eq!(field.as_query_value().as_ref(), expected);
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
