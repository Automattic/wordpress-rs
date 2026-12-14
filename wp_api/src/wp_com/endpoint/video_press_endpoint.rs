use crate::{
    request::endpoint::{AsNamespace, DerivedRequest},
    wp_com::{
        WpComNamespace, WpComSiteId,
        video_press::{VideoPressPlaybackToken, VideoPressVideo},
    },
};
use wp_derive_request_builder::WpDerivedRequest;

type Guid = String;

#[derive(WpDerivedRequest)]
enum VideoPressRequest {
    // Issues a 48-hour playback JWT bound to one VideoPress GUID. Answers for
    // public videos too; an unknown GUID returns 404 `missing-video`.
    #[post(url = "/sites/<wp_com_site_id>/media/videopress-playback-jwt/<guid>", output = VideoPressPlaybackToken)]
    PlaybackToken,
    // Returns the VideoPress video record (`original` and `poster` URLs) for a
    // GUID. An unknown GUID returns 404 `unknown_media`.
    #[get(url = "/videos/<guid>", output = VideoPressVideo)]
    Video,
}

impl DerivedRequest for VideoPressRequest {
    fn namespace(&self) -> impl AsNamespace {
        match self {
            Self::PlaybackToken => WpComNamespace::V2,
            Self::Video => WpComNamespace::RestV1_1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        request::endpoint::ApiUrlResolver,
        wp_com::endpoint::tests::{
            fixture_wp_com_api_url_resolver, validate_wp_com_rest_v1_1_endpoint,
            validate_wp_com_v2_endpoint,
        },
    };
    use rstest::*;
    use std::sync::Arc;

    #[rstest]
    fn playback_token_url(endpoint: VideoPressRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.playback_token(&WpComSiteId(123456), &"AbCd1234".to_string()),
            "/sites/123456/media/videopress-playback-jwt/AbCd1234",
        );
    }

    #[rstest]
    fn video_url(endpoint: VideoPressRequestEndpoint) {
        validate_wp_com_rest_v1_1_endpoint(
            endpoint.video(&"AbCd1234".to_string()),
            "/videos/AbCd1234",
        );
    }

    #[fixture]
    fn endpoint(
        fixture_wp_com_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> VideoPressRequestEndpoint {
        VideoPressRequestEndpoint::new(fixture_wp_com_api_url_resolver)
    }
}
