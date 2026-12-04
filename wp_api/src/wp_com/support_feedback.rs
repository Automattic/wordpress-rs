use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{
    request::{MultipartFormFile, RequiresMultipartForm},
    wp_com::support_tickets::ConversationId,
};

/// The app the feedback is about. The server files the ticket under this tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum FeedbackApplication {
    Wordpress,
    Jetpack,
}

/// Feedback from a signed-in user. Send it with a client that has the user's
/// WordPress.com token, from the WordPress or Jetpack app.
#[derive(Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SendFeedbackParams {
    /// Must not be empty or only whitespace.
    pub message: String,
    pub application: FeedbackApplication,
    /// Paths of files to attach. None may be empty.
    #[uniffi(default = [])]
    #[serde(skip)]
    pub attachments: Vec<String>,
}

impl RequiresMultipartForm for SendFeedbackParams {
    fn multipart_form_files(&self) -> HashMap<String, MultipartFormFile> {
        // The server takes one file per field and refuses an array field like `files[]`.
        self.attachments
            .iter()
            .enumerate()
            .map(|(i, file_path)| {
                (
                    format!("attachment_{i}"),
                    MultipartFormFile {
                        file_path: file_path.clone(),
                        mime_type: None,
                        file_name: None,
                    },
                )
            })
            .collect()
    }
}

/// Feedback from someone who isn't signed in. Send it with a client created with
/// `WpAuthenticationProvider::none()`. With a token, the server files it as the
/// token's user and ignores `email` and `name`.
#[derive(Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SendSignedOutFeedbackParams {
    /// Must not be empty or only whitespace.
    pub message: String,
    pub application: FeedbackApplication,
    /// The address support replies to. At most 254 characters. The server can't verify it.
    pub email: String,
    /// At most 250 characters.
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SendFeedbackResponse {
    /// The support ticket the feedback was filed as.
    pub conversation_id: ConversationId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signed_in_params_send_attachments_as_files_only() {
        let params = SendFeedbackParams {
            message: "Love it".to_string(),
            application: FeedbackApplication::Jetpack,
            attachments: vec!["/tmp/a.png".to_string(), "/tmp/b.png".to_string()],
        };

        assert_eq!(
            serde_json::to_value(&params).unwrap(),
            json!({ "message": "Love it", "application": "jetpack" })
        );

        let files = params.multipart_form_files();
        assert_eq!(files.len(), 2);
        assert_eq!(files["attachment_0"].file_path, "/tmp/a.png");
        assert_eq!(files["attachment_1"].file_path, "/tmp/b.png");
    }

    #[test]
    fn signed_out_params_leave_out_a_missing_name() {
        let params = SendSignedOutFeedbackParams {
            message: "Love it".to_string(),
            application: FeedbackApplication::Wordpress,
            email: "someone@example.com".to_string(),
            name: None,
        };

        assert_eq!(
            serde_json::to_value(&params).unwrap(),
            json!({
                "message": "Love it",
                "application": "wordpress",
                "email": "someone@example.com",
            })
        );

        let with_name = SendSignedOutFeedbackParams {
            name: Some("Someone".to_string()),
            ..params
        };
        assert_eq!(serde_json::to_value(&with_name).unwrap()["name"], "Someone");
    }

    #[test]
    fn response_reads_conversation_id() {
        let response: SendFeedbackResponse =
            serde_json::from_str(r#"{"conversation_id":123}"#).unwrap();
        assert_eq!(response.conversation_id, ConversationId(123));
    }
}
