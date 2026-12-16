use serde::{Deserialize, Serialize};

use crate::{WpAdditionalFields, media::MediaDetails};

#[derive(Debug, Serialize, Deserialize, uniffi::Record)]
pub struct VideoPressMediaDetails {
    pub width: u32,
    pub height: u32,
    pub videopress: VideoPressDetails,
}

#[derive(Debug, Serialize, Deserialize, uniffi::Record)]
pub struct VideoPressDetails {
    pub duration: u64,
    pub poster: String,
}

#[uniffi::export(with_foreign)]
pub trait VideoPressMediaDetailsExtension: Send + Sync {
    fn parse_videopress(&self, mime_type: String) -> Option<VideoPressMediaDetails>;
}

#[uniffi::export]
impl VideoPressMediaDetailsExtension for MediaDetails {
    fn parse_videopress(&self, mime_type: String) -> Option<VideoPressMediaDetails> {
        if mime_type != "video/videopress" {
            return None;
        }

        serde_json::from_str::<VideoPressMediaDetails>(self.payload.get()).ok()
    }
}

/// Typed representation of the top-level `jetpack_videopress` object on a WordPress
/// media item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct JetpackVideoPress {
    /// VideoPress GUID, present only when the server returns a valid 8-character
    /// ASCII alphanumeric GUID (matching Jetpack's `videopress_is_valid_guid`).
    pub guid: Option<String>,
    /// Whether the video's poster and playback URLs require a playback token.
    pub needs_playback_token: bool,
}

fn is_valid_videopress_guid(guid: &str) -> bool {
    guid.len() == 8 && guid.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[uniffi::export(with_foreign)]
pub trait JetpackVideoPressExtension: Send + Sync {
    fn parse_jetpack_videopress(&self) -> Option<JetpackVideoPress>;
}

#[uniffi::export]
impl JetpackVideoPressExtension for WpAdditionalFields {
    fn parse_jetpack_videopress(&self) -> Option<JetpackVideoPress> {
        let obj = self.raw.get("jetpack_videopress")?.as_object()?;
        let needs_playback_token = obj.get("needs_playback_token")?.as_bool()?;
        let guid = obj
            .get("guid")
            .and_then(|v| v.as_str())
            .filter(|s| is_valid_videopress_guid(s))
            .map(ToOwned::to_owned);
        Some(JetpackVideoPress {
            guid,
            needs_playback_token,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{
        MediaWithEditContext, MediaWithEmbedContext, MediaWithViewContext,
        tests::video_media_json_with_extra as media_json_with_extra,
    };
    use rstest::*;

    fn parse_view_context(json: &str) -> Option<JetpackVideoPress> {
        let media: MediaWithViewContext = serde_json::from_str(json).unwrap();
        media
            .additional_fields
            .as_ref()
            .and_then(|f| f.parse_jetpack_videopress())
    }

    #[test]
    fn parse_jetpack_videopress_guid_present_flag_true() {
        let json = media_json_with_extra(
            r#""jetpack_videopress": { "guid": "AbCd1234", "needs_playback_token": true, "is_private": true, "privacy_setting": 1 }"#,
        );

        let edit: MediaWithEditContext = serde_json::from_str(&json).unwrap();
        let view: MediaWithViewContext = serde_json::from_str(&json).unwrap();
        let embed: MediaWithEmbedContext = serde_json::from_str(&json).unwrap();

        let expected = Some(JetpackVideoPress {
            guid: Some("AbCd1234".to_string()),
            needs_playback_token: true,
        });
        assert_eq!(
            edit.additional_fields
                .as_ref()
                .and_then(|f| f.parse_jetpack_videopress()),
            expected
        );
        assert_eq!(
            view.additional_fields
                .as_ref()
                .and_then(|f| f.parse_jetpack_videopress()),
            expected
        );
        assert_eq!(
            embed
                .additional_fields
                .as_ref()
                .and_then(|f| f.parse_jetpack_videopress()),
            expected
        );
    }

    #[test]
    fn parse_jetpack_videopress_guid_present_flag_false() {
        let json = media_json_with_extra(
            r#""jetpack_videopress": { "guid": "AbCd1234", "needs_playback_token": false }"#,
        );
        assert_eq!(
            parse_view_context(&json),
            Some(JetpackVideoPress {
                guid: Some("AbCd1234".to_string()),
                needs_playback_token: false,
            })
        );
    }

    #[test]
    fn parse_jetpack_videopress_null_guid_flag_true() {
        let json = media_json_with_extra(
            r#""jetpack_videopress": { "guid": null, "needs_playback_token": true }"#,
        );
        assert_eq!(
            parse_view_context(&json),
            Some(JetpackVideoPress {
                guid: None,
                needs_playback_token: true,
            })
        );
    }

    #[test]
    fn parse_jetpack_videopress_entry_absent() {
        let json = media_json_with_extra("");
        assert_eq!(parse_view_context(&json), None);
    }

    #[rstest]
    #[case::null_entry(r#""jetpack_videopress": null"#)]
    #[case::array_entry(r#""jetpack_videopress": []"#)]
    #[case::string_entry(r#""jetpack_videopress": "AbCd1234""#)]
    #[case::bool_entry(r#""jetpack_videopress": false"#)]
    #[case::missing_flag(r#""jetpack_videopress": { "guid": "AbCd1234" }"#)]
    #[case::non_bool_flag_string(
        r#""jetpack_videopress": { "guid": "AbCd1234", "needs_playback_token": "true" }"#
    )]
    #[case::non_bool_flag_number(
        r#""jetpack_videopress": { "guid": "AbCd1234", "needs_playback_token": 1 }"#
    )]
    #[case::null_flag(
        r#""jetpack_videopress": { "guid": "AbCd1234", "needs_playback_token": null }"#
    )]
    fn parse_jetpack_videopress_malformed_entry_returns_none(#[case] extra: &str) {
        let json = media_json_with_extra(extra);
        assert_eq!(parse_view_context(&json), None);
    }

    #[rstest]
    #[case::path_traversal(r#""../x""#)]
    #[case::slash(r#""a/b""#)]
    #[case::empty_string(r#""""#)]
    #[case::non_string_number("12345678")]
    #[case::non_string_bool("true")]
    #[case::seven_chars(r#""AbCd123""#)]
    #[case::nine_chars(r#""AbCd12345""#)]
    #[case::non_alphanumeric_eight_chars(r#""AbCd123_""#)]
    #[case::non_ascii_eight_chars(r#""AbCd123é""#)]
    fn parse_jetpack_videopress_invalid_guid_drops_guid_keeps_flag(#[case] guid_json: &str) {
        let extra = format!(
            r#""jetpack_videopress": {{ "guid": {guid_json}, "needs_playback_token": true }}"#
        );
        let json = media_json_with_extra(&extra);
        assert_eq!(
            parse_view_context(&json),
            Some(JetpackVideoPress {
                guid: None,
                needs_playback_token: true,
            })
        );
    }
}
