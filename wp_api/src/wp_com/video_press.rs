use serde::{Deserialize, Serialize};
use wp_serde_helper::deserialize_non_empty_string_or_none;

/// Response from `POST /wpcom/v2/sites/<site_id>/media/videopress-playback-jwt/<guid>`.
///
/// A playback token is bound to one VideoPress GUID and valid for 48 hours.
/// The library does not cache tokens or append them to URLs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct VideoPressPlaybackToken {
    pub metadata_token: String,
}

/// Video record returned by `GET /rest/v1.1/videos/<guid>`.
///
/// Only the original file URL and poster URL are modeled. Other fields of the
/// record (title, sizes, renditions, transcoding state) are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct VideoPressVideo {
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    pub original: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_empty_string_or_none")]
    pub poster: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_error::{ParsedRequestError, WpApiError, WpErrorCode};
    use crate::request::{
        RequestMethod, WpNetworkHeaderMap, WpNetworkResponse, endpoint::WpEndpointUrl,
    };
    use rstest::*;
    use std::sync::Arc;

    #[test]
    fn playback_token_fixture_parses() {
        let json = include_str!("../../tests/wpcom/videopress/playback_token.json");
        let response: VideoPressPlaybackToken =
            serde_json::from_str(json).expect("playback_token.json should parse");
        assert_eq!(response.metadata_token, "placeholder-playback-token");
    }

    #[test]
    fn video_fixture_parses() {
        let json = include_str!("../../tests/wpcom/videopress/video.json");
        let response: VideoPressVideo =
            serde_json::from_str(json).expect("video.json should parse");
        assert_eq!(
            response.original.as_deref(),
            Some("https://videos.files.wordpress.com/AbCd1234/sample.mp4")
        );
        assert_eq!(
            response.poster.as_deref(),
            Some("https://videos.files.wordpress.com/AbCd1234/sample_mp4_hd_poster.jpg")
        );
    }

    #[test]
    fn video_without_poster_fixture_parses() {
        let json = include_str!("../../tests/wpcom/videopress/video_no_poster.json");
        let response: VideoPressVideo =
            serde_json::from_str(json).expect("video_no_poster.json should parse");
        assert_eq!(
            response.original.as_deref(),
            Some("https://videos.files.wordpress.com/EfGh5678/no_poster.mp4")
        );
        assert_eq!(response.poster, None);
    }

    #[rstest]
    #[case::omitted(r#"{"poster": "https://videos.files.wordpress.com/AbCd1234/poster.jpg"}"#)]
    #[case::null(
        r#"{"original": null, "poster": "https://videos.files.wordpress.com/AbCd1234/poster.jpg"}"#
    )]
    #[case::false_bool(
        r#"{"original": false, "poster": "https://videos.files.wordpress.com/AbCd1234/poster.jpg"}"#
    )]
    #[case::empty_string(
        r#"{"original": "", "poster": "https://videos.files.wordpress.com/AbCd1234/poster.jpg"}"#
    )]
    fn video_original_reads_absent_forms_as_none(#[case] json: &str) {
        let response: VideoPressVideo = serde_json::from_str(json).expect("should parse");
        assert_eq!(response.original, None);
        assert_eq!(
            response.poster.as_deref(),
            Some("https://videos.files.wordpress.com/AbCd1234/poster.jpg")
        );
    }

    #[rstest]
    #[case::omitted(r#"{"original": "https://videos.files.wordpress.com/AbCd1234/sample.mp4"}"#)]
    #[case::null(
        r#"{"original": "https://videos.files.wordpress.com/AbCd1234/sample.mp4", "poster": null}"#
    )]
    #[case::false_bool(
        r#"{"original": "https://videos.files.wordpress.com/AbCd1234/sample.mp4", "poster": false}"#
    )]
    #[case::empty_string(
        r#"{"original": "https://videos.files.wordpress.com/AbCd1234/sample.mp4", "poster": ""}"#
    )]
    fn video_poster_reads_absent_forms_as_none(#[case] json: &str) {
        let response: VideoPressVideo = serde_json::from_str(json).expect("should parse");
        assert_eq!(
            response.original.as_deref(),
            Some("https://videos.files.wordpress.com/AbCd1234/sample.mp4")
        );
        assert_eq!(response.poster, None);
    }

    #[rstest]
    #[case::playback_token_missing_video(
        r#"{"code":"missing-video","message":"Video not found.","data":{"status":404}}"#,
        "missing-video",
        RequestMethod::POST,
        "https://public-api.wordpress.com/wpcom/v2/sites/12345/media/videopress-playback-jwt/NoSuchId"
    )]
    #[case::video_record_unknown_media(
        r#"{"error":"unknown_media","message":"Unknown media"}"#,
        "unknown_media",
        RequestMethod::GET,
        "https://public-api.wordpress.com/rest/v1.1/videos/NoSuchId"
    )]
    fn unknown_guid_404_parses_as_wp_error(
        #[case] body: &str,
        #[case] expected_code: &str,
        #[case] method: RequestMethod,
        #[case] url: &str,
    ) {
        let response = WpNetworkResponse {
            body: body.as_bytes().to_vec(),
            status_code: 404,
            response_header_map: Arc::new(WpNetworkHeaderMap::default()),
            request_url: WpEndpointUrl(url.to_string()),
            response_url: None,
            request_method: method,
            request_header_map: Arc::new(WpNetworkHeaderMap::default()),
        };

        let err =
            WpApiError::try_parse(&response).expect("404 response should parse as WpApiError");
        match err {
            WpApiError::WpError {
                error_code,
                status_code,
                ..
            } => {
                assert_eq!(status_code, 404);
                assert_eq!(
                    error_code,
                    WpErrorCode::CustomError(expected_code.to_string())
                );
            }
            other => panic!("expected WpApiError::WpError, got {other:?}"),
        }
    }
}
