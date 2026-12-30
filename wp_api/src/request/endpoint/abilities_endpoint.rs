use super::{ApiUrlResolver, AsNamespace, DerivedRequest, WpNamespace};
use crate::language::LanguageParam;
use wp_derive_request_builder::WpDerivedRequest;

// The Abilities API's run route, `wp-abilities/v1/abilities/<name>/run`, which
// executes one ability. See
// <https://developer.wordpress.org/rest-api/reference/abilities/>.
//
// There is one variant per ability rather than a single variant taking an
// ability name, because every ability has its own input and output schema. A
// generic `run(ability_name, input)` would have to settle on one `params` and
// one `output` type for all of them, which means untyped input and untyped
// JSON handed across UniFFI — a far worse trade than one `#[get(...)]` line per
// ability.
//
// The HTTP method is a property of the ability too, and not of the route. Core
// registers the route for every method and then narrows it per ability in
// `validate_request_method()`: GET for an ability annotated `readonly`, DELETE
// for one that is both `destructive` and `idempotent`, POST for anything else.
// A caller that guessed wrong gets `405 rest_ability_invalid_method`, and would
// have put the input in the wrong place — core reads it from the query string
// on GET and DELETE, and from the body on POST. (This half happens not to bite
// for the abilities on the roadmap: `core/get-environment-info` is `readonly`
// as well, so it is also a GET.)
//
// A response is the ability's raw output: core hands what the ability returned
// straight to `rest_ensure_response()`, so it isn't wrapped in anything. From
// WordPress 7.2 the route is also registered with `data_processing => false`,
// which stops `_fields` and `_embed` applying to it; before that they do, which
// is one more reason to narrow the output through the ability's own input.
#[derive(WpDerivedRequest)]
enum AbilitiesRequest {
    // `core/get-site-info` is annotated `readonly`, so it takes a GET. It
    // requires `manage_options`; anyone else gets `rest_ability_cannot_execute`.
    #[get(url = "/abilities/core/get-site-info/run", params = &crate::abilities::AbilityGetSiteInfoParams, output = crate::abilities::AbilityGetSiteInfoResponse)]
    RunGetSiteInfo,
}

impl DerivedRequest for AbilitiesRequest {
    fn namespace(&self) -> impl AsNamespace {
        WpNamespace::WpAbilitiesV1
    }

    fn language_param(&self, _: &dyn ApiUrlResolver) -> LanguageParam {
        match self {
            // Its `language` is the site's, and WordPress.com would answer with the one asked for.
            Self::RunGetSiteInfo => LanguageParam::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        abilities::{AbilityGetSiteInfoField, AbilityGetSiteInfoParams},
        request::endpoint::tests::{
            fixture_wp_org_site_api_url_resolver, validate_wp_abilities_endpoint,
        },
    };
    use rstest::*;
    use std::sync::Arc;

    // The query-string forms themselves are covered exhaustively by
    // `abilities::tests::get_site_info_params_query_pairs`; these two cases
    // cover what that one can't — the route path, and that the params reach it.
    #[rstest]
    #[case(
        AbilityGetSiteInfoParams::default(),
        "/abilities/core/get-site-info/run?"
    )]
    #[case(
        AbilityGetSiteInfoParams { fields: vec![AbilityGetSiteInfoField::Version] },
        "/abilities/core/get-site-info/run?input%5Bfields%5D%5B%5D=version"
    )]
    fn run_get_site_info(
        endpoint: AbilitiesRequestEndpoint,
        #[case] params: AbilityGetSiteInfoParams,
        #[case] expected_path: &str,
    ) {
        validate_wp_abilities_endpoint(endpoint.run_get_site_info(&params), expected_path);
    }

    #[fixture]
    fn endpoint(
        fixture_wp_org_site_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> AbilitiesRequestEndpoint {
        AbilitiesRequestEndpoint::new(fixture_wp_org_site_api_url_resolver)
    }
}
