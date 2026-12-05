use crate::{
    request::endpoint::{AsNamespace, DerivedRequest},
    wp_com::{
        WpComNamespace,
        me::WpComUserId,
        reader_users::{
            ReaderUserProfile, ReaderUserSuggestionsParams, ReaderUserSuggestionsResponse,
            WpComUserLogin,
        },
    },
};
use wp_derive_request_builder::WpDerivedRequest;

#[derive(WpDerivedRequest)]
enum ReaderUsersRequest {
    // A user's public profile, by ID. Needs a signed-in user: signed out it's a 403
    // `authorization_required`. A user who isn't there is a 404 `unknown_user`, and so is user 1,
    // which the API refuses.
    //
    // It sends `find_by_id=true`. Without it the API reads the number as a login first, and a few
    // users have a login that is a number, so asking for user 5 would find the user whose login is
    // `5`.
    #[get(url = "/users/<wp_com_user_id>", output = ReaderUserProfile)]
    ProfileById,
    // A user's public profile, by login, in upper or lower case. Needs a signed-in user, as by ID.
    // Text that is no user's login is looked up as an ID, and a login of `1` is refused with a 404
    // `unknown_user`, as user 1 is.
    #[get(url = "/users/<wp_com_user_login>", output = ReaderUserProfile)]
    ProfileByLogin,
    // The people of a site to suggest when a reader types `@` in a comment, as both WordPress apps
    // and the web's notifications panel ask for them. It answers with the site's users when the
    // account is an author, editor or administrator of the site, or, on a P2, can read it, and 200
    // with no one otherwise. Measured on 2026-11-21: only the owner on a site of one, 2 on a site
    // of two, and 175 on the WordPress.com Blog. On 2026-11-20, 4 sites the account wasn't a member
    // of answered with no one, and signed out, every site tried did.
    #[get(url = "/users/suggest", params = &ReaderUserSuggestionsParams, output = ReaderUserSuggestionsResponse)]
    Suggestions,
}

impl DerivedRequest for ReaderUsersRequest {
    fn additional_query_pairs(&self) -> Vec<(&str, String)> {
        match self {
            Self::ProfileById => vec![("find_by_id", true.to_string())],
            Self::ProfileByLogin | Self::Suggestions => vec![],
        }
    }

    fn namespace(&self) -> impl AsNamespace {
        // The newest version: `rest/v1.2` and `rest/v1.3` have no user profile, and no
        // suggestions (a 404). `rest/v1` answers suggestions as `rest/v1.1` does.
        WpComNamespace::RestV1_1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        request::endpoint::ApiUrlResolver,
        wp_com::{
            WpComSiteId,
            endpoint::tests::{
                fixture_wp_com_api_url_resolver, validate_wp_com_rest_v1_1_endpoint,
            },
        },
    };
    use rstest::*;
    use std::sync::Arc;

    #[rstest]
    fn profile_by_id(endpoint: ReaderUsersRequestEndpoint) {
        validate_wp_com_rest_v1_1_endpoint(
            endpoint.profile_by_id(&WpComUserId(5001)),
            "/users/5001?find_by_id=true",
        );
    }

    #[rstest]
    fn profile_by_login(endpoint: ReaderUsersRequestEndpoint) {
        validate_wp_com_rest_v1_1_endpoint(
            endpoint.profile_by_login(&WpComUserLogin("example".to_string())),
            "/users/example",
        );
    }

    #[rstest]
    fn suggestions(endpoint: ReaderUsersRequestEndpoint) {
        validate_wp_com_rest_v1_1_endpoint(
            endpoint.suggestions(&ReaderUserSuggestionsParams::default()),
            "/users/suggest?",
        );
        validate_wp_com_rest_v1_1_endpoint(
            endpoint.suggestions(&ReaderUserSuggestionsParams {
                site_id: Some(WpComSiteId(100000001)),
                site: Some("example.com".to_string()),
                filter: Some("ja".to_string()),
                image_size: Some(48),
                client: Some("an-app".to_string()),
            }),
            "/users/suggest?site_id=100000001&site=example.com&filter=ja&image_size=48&client=an-app",
        );
    }

    #[fixture]
    fn endpoint(
        fixture_wp_com_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> ReaderUsersRequestEndpoint {
        ReaderUsersRequestEndpoint::new(fixture_wp_com_api_url_resolver)
    }
}
