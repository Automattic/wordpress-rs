use super::{AsNamespace, DerivedRequest, WpNamespace};
use wp_derive_request_builder::WpDerivedRequest;

// The Abilities API's run route, `wp-abilities/v1/abilities/<name>/run`, which
// executes one ability. See
// <https://developer.wordpress.org/rest-api/reference/abilities/>.
//
// There is one variant per ability rather than a single variant taking an
// ability name, because what the route accepts is a property of the ability and
// not of the route. Core registers the route for every HTTP method and then
// narrows it per ability in `validate_request_method()`: GET for an ability
// annotated `readonly`, PUT or DELETE for one that is `destructive` and
// `idempotent`, POST for anything else. A caller that guessed wrong gets
// `405 rest_ability_invalid_method`, and would have put the input in the wrong
// place — core reads it from the query string on GET and DELETE, and from the
// body on POST and PUT.
//
// The route is registered with `data_processing => false`, so a response is the
// ability's raw output: it isn't wrapped in anything, and `_fields` and
// `_embed` don't apply to it.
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        abilities::{AbilityGetSiteInfoField, AbilityGetSiteInfoParams},
        request::endpoint::{
            ApiUrlResolver,
            tests::{fixture_wp_org_site_api_url_resolver, validate_wp_abilities_endpoint},
        },
    };
    use rstest::*;
    use std::sync::Arc;

    #[rstest]
    #[case(
        AbilityGetSiteInfoParams::default(),
        "/abilities/core/get-site-info/run?"
    )]
    #[case(
        AbilityGetSiteInfoParams { fields: vec![AbilityGetSiteInfoField::Version] },
        "/abilities/core/get-site-info/run?input%5Bfields%5D%5B%5D=version"
    )]
    #[case(
        AbilityGetSiteInfoParams {
            fields: vec![AbilityGetSiteInfoField::Name, AbilityGetSiteInfoField::Version],
        },
        "/abilities/core/get-site-info/run?input%5Bfields%5D%5B%5D=name&input%5Bfields%5D%5B%5D=version"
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
