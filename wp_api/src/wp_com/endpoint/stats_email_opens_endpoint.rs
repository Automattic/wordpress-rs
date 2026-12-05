use crate::{
    posts::PostId,
    request::endpoint::{AsNamespace, DerivedRequest},
    wp_com::{WpComNamespace, WpComSiteId, stats_email_opens::StatsEmailOpensResponse},
};
use wp_derive_request_builder::WpDerivedRequest;

#[derive(WpDerivedRequest)]
enum StatsEmailOpensRequest {
    #[get(url = "/sites/<wp_com_site_id>/stats/opens/emails/<post_id>/rate", output = StatsEmailOpensResponse)]
    GetStatsEmailOpens,
}

impl DerivedRequest for StatsEmailOpensRequest {
    fn namespace(&self) -> impl AsNamespace {
        WpComNamespace::RestV1_1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        request::endpoint::ApiUrlResolver,
        wp_com::endpoint::tests::{
            fixture_wp_com_api_url_resolver, validate_wp_com_rest_v1_1_endpoint,
        },
    };
    use rstest::*;
    use std::sync::Arc;

    #[rstest]
    #[case::numeric_id(
        WpComSiteId(217002206),
        PostId(15014),
        "/sites/217002206/stats/opens/emails/15014/rate"
    )]
    #[case::large_ids(
        WpComSiteId(229889220),
        PostId(9007199254740991),
        "/sites/229889220/stats/opens/emails/9007199254740991/rate"
    )]
    fn get_stats_email_opens(
        endpoint: StatsEmailOpensRequestEndpoint,
        #[case] site_id: WpComSiteId,
        #[case] post_id: PostId,
        #[case] expected_path: &str,
    ) {
        validate_wp_com_rest_v1_1_endpoint(
            endpoint.get_stats_email_opens(&site_id, &post_id),
            expected_path,
        );
    }

    #[fixture]
    fn endpoint(
        fixture_wp_com_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> StatsEmailOpensRequestEndpoint {
        StatsEmailOpensRequestEndpoint::new(fixture_wp_com_api_url_resolver)
    }
}
