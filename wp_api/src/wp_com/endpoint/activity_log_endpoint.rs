use crate::{
    request::endpoint::{AsNamespace, DerivedRequest},
    wp_com::{
        WpComNamespace, WpComSiteId,
        activity_log::{
            ActivityLogGroupCountsParams, ActivityLogGroupCountsResponse, ActivityLogParams,
            ActivityLogResponse,
        },
    },
};
use wp_derive_request_builder::WpDerivedRequest;

#[derive(WpDerivedRequest)]
enum ActivityLogRequest {
    // A page of the site's activities, newest first.
    #[get(url = "/sites/<wp_com_site_id>/activity", params = &ActivityLogParams, output = ActivityLogResponse)]
    List,
    // A page of the activities the site can be restored to, newest first.
    #[get(url = "/sites/<wp_com_site_id>/activity/rewindable", params = &ActivityLogParams, output = ActivityLogResponse)]
    ListRewindable,
    // How many activities each group has.
    #[get(url = "/sites/<wp_com_site_id>/activity/count/group", params = &ActivityLogGroupCountsParams, output = ActivityLogGroupCountsResponse)]
    GroupCounts,
}

impl DerivedRequest for ActivityLogRequest {
    fn namespace(&self) -> impl AsNamespace {
        WpComNamespace::V2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        request::endpoint::ApiUrlResolver,
        wp_com::endpoint::tests::{fixture_wp_com_api_url_resolver, validate_wp_com_v2_endpoint},
    };
    use rstest::*;
    use std::sync::Arc;

    const SITE: WpComSiteId = WpComSiteId(801);

    fn every_filter() -> ActivityLogParams {
        ActivityLogParams {
            number: Some(50),
            page: Some(2),
            after: Some("2026-01-02T00:00:00Z".parse().unwrap()),
            before: Some("2026-03-04T05:06:07Z".parse().unwrap()),
            groups: vec!["post".to_string(), "plugin".to_string()],
            excluded_groups: vec!["rewind".to_string()],
            text_search: Some("hello world".to_string()),
        }
    }

    const EVERY_FILTER: &str = "number=50&page=2&after=2026-01-02T00%3A00%3A00%2B00%3A00&before=2026-03-04T05%3A06%3A07%2B00%3A00&group%5B%5D=post&group%5B%5D=plugin&not_group%5B%5D=rewind&text_search=hello+world";

    #[rstest]
    #[case::default(ActivityLogParams::default(), "/sites/801/activity?".to_string())]
    #[case::every_filter(every_filter(), format!("/sites/801/activity?{EVERY_FILTER}"))]
    fn list(
        endpoint: ActivityLogRequestEndpoint,
        #[case] params: ActivityLogParams,
        #[case] expected_path: String,
    ) {
        validate_wp_com_v2_endpoint(endpoint.list(&SITE, &params), &expected_path);
    }

    #[rstest]
    #[case::default(ActivityLogParams::default(), "/sites/801/activity/rewindable?".to_string())]
    #[case::every_filter(every_filter(), format!("/sites/801/activity/rewindable?{EVERY_FILTER}"))]
    fn list_rewindable(
        endpoint: ActivityLogRequestEndpoint,
        #[case] params: ActivityLogParams,
        #[case] expected_path: String,
    ) {
        validate_wp_com_v2_endpoint(endpoint.list_rewindable(&SITE, &params), &expected_path);
    }

    #[rstest]
    #[case::default(
        ActivityLogGroupCountsParams::default(),
        "/sites/801/activity/count/group?"
    )]
    #[case::every_filter(
        ActivityLogGroupCountsParams {
            after: Some("2026-01-02T00:00:00Z".parse().unwrap()),
            before: None,
            excluded_groups: vec!["rewind".to_string(), "scan".to_string()],
        },
        "/sites/801/activity/count/group?after=2026-01-02T00%3A00%3A00%2B00%3A00&not_group%5B%5D=rewind&not_group%5B%5D=scan"
    )]
    fn group_counts(
        endpoint: ActivityLogRequestEndpoint,
        #[case] params: ActivityLogGroupCountsParams,
        #[case] expected_path: &str,
    ) {
        validate_wp_com_v2_endpoint(endpoint.group_counts(&SITE, &params), expected_path);
    }

    #[fixture]
    fn endpoint(
        fixture_wp_com_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> ActivityLogRequestEndpoint {
        ActivityLogRequestEndpoint::new(fixture_wp_com_api_url_resolver)
    }
}
