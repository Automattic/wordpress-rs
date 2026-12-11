use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{
    date::WpGmtDateTime,
    impl_as_query_value_for_new_type,
    request::{MultipartFormFile, RequiresMultipartForm},
};

#[derive(Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct CreateSupportTicketParams {
    pub subject: String,
    pub message: String,
    pub application: String,
    #[uniffi(default = None)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wpcom_site_id: Option<u64>,
    #[uniffi(default = [])]
    pub tags: Vec<String>,
    #[uniffi(default = [])]
    pub encrypted_log_ids: Vec<String>,
    #[uniffi(default = [])]
    #[serde(skip)]
    pub attachments: Vec<String>,
}

impl RequiresMultipartForm for CreateSupportTicketParams {
    fn multipart_form_files(&self) -> HashMap<String, MultipartFormFile> {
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

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SupportConversationSummary {
    pub id: ConversationId,
    pub title: String,
    pub description: String,
    pub status: String,
    pub created_at: WpGmtDateTime,
    pub updated_at: WpGmtDateTime,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SupportConversation {
    pub id: ConversationId,
    pub title: String,
    pub description: String,
    pub status: String,
    pub created_at: WpGmtDateTime,
    pub updated_at: WpGmtDateTime,
    pub messages: Vec<SupportMessage>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SupportMessage {
    pub id: u64,
    pub content: String,
    pub author: SupportMessageAuthor,
    pub role: String,
    pub author_is_current_user: bool,
    pub created_at: WpGmtDateTime,
    pub attachments: Vec<SupportAttachment>,
    /// Whether this message carried device logs, or `None` if the response didn't say.
    ///
    /// `None` means the server predates the field — wpcom deploys files one at a time — and not
    /// that no logs were attached; `Some(false)` is the server reporting none. The server derives
    /// the flag from a private, agent-only note, so `Some(true)` only ever lands on a
    /// user-authored message.
    #[uniffi(default = None)]
    #[serde(default)]
    pub has_attached_logs: Option<bool>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SupportUserIdentity {
    pub id: u64,
    pub email: String,
    pub display_name: String,
    pub avatar_url: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SupportAttachment {
    pub id: u64,
    pub filename: String,
    pub content_type: String,
    pub size: u64,
    pub url: String,
    pub metadata: HashMap<AttachmentMetadataKey, AttachmentMetadataValue>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(untagged)]
pub enum SupportMessageAuthor {
    User(SupportUserIdentity),
    SupportAgent(SupportAgentIdentity),
}

#[derive(
    Debug,
    Hash,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    uniffi::Enum,
    strum_macros::Display,
    strum_macros::EnumString,
)]
pub enum AttachmentMetadataKey {
    #[serde(alias = "width")]
    Width,
    #[serde(alias = "height")]
    Height,
    #[serde(untagged)]
    #[strum(default)]
    Custom(String),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(untagged)]
pub enum AttachmentMetadataValue {
    String(String),
    Number(u64),
    Boolean(bool),
}

impl AttachmentMetadataValue {
    pub fn get_number(&self) -> Option<u64> {
        match self {
            AttachmentMetadataValue::Number(number) => Some(*number),
            _ => None,
        }
    }
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AttachmentDimensions {
    pub width: u64,
    pub height: u64,
}

#[uniffi::export]
impl SupportAttachment {
    pub fn dimensions(&self) -> Option<AttachmentDimensions> {
        let metadata = &self.metadata;

        let width = metadata
            .get(&AttachmentMetadataKey::Width)
            .and_then(|v| v.get_number());
        let height = metadata
            .get(&AttachmentMetadataKey::Height)
            .and_then(|v| v.get_number());

        if let Some(width) = width
            && let Some(height) = height
        {
            return Some(AttachmentDimensions { width, height });
        }

        None
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SupportAgentIdentity {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AddMessageToSupportConversationParams {
    pub message: String,
    #[serde(skip)]
    #[uniffi(default = [])]
    pub attachments: Vec<String>,
}

impl RequiresMultipartForm for AddMessageToSupportConversationParams {
    fn multipart_form_files(&self) -> HashMap<String, MultipartFormFile> {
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

impl_as_query_value_for_new_type!(ConversationId);
uniffi::custom_newtype!(ConversationId, u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationId(pub u64);

impl std::str::FromStr for ConversationId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(Self)
    }
}

impl std::fmt::Display for ConversationId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::*;

    #[test]
    fn test_support_conversation_deserialization() {
        let json = include_str!("../../tests/wpcom/support_tickets/single-conversation.json");
        let conversation: SupportConversation =
            serde_json::from_str(json).expect("Failed to deserialize support conversation");
        assert_eq!(conversation.messages.len(), 7);
        // Logs were attached when the ticket was opened, which is the one legacy route that
        // accepts them, so only the opening message is flagged.
        let flagged: Vec<u64> = conversation
            .messages
            .iter()
            .filter(|message| message.has_attached_logs == Some(true))
            .map(|message| message.id)
            .collect();
        assert_eq!(flagged, vec![conversation.messages[0].id]);
    }

    #[test]
    fn test_support_message_without_has_attached_logs_is_none() {
        // This fixture predates the field: wpcom deploys files one at a time, so a response can
        // still omit it. That must not fail the whole conversation, and must not read as
        // "no logs attached".
        let json = include_str!(
            "../../tests/wpcom/support_tickets/single-conversation-with-attachments.json"
        );
        assert!(!json.contains("has_attached_logs"));

        let conversation: SupportConversation =
            serde_json::from_str(json).expect("Failed to deserialize support conversation");
        assert!(conversation.messages[0].has_attached_logs.is_none());
    }

    #[test]
    fn test_support_conversation_list_deserialization() {
        let json = include_str!("../../tests/wpcom/support_tickets/conversation-list.json");
        let conversation_list: Vec<SupportConversationSummary> =
            serde_json::from_str(json).expect("Failed to deserialize support conversation list");
        assert_eq!(conversation_list.len(), 11);
    }

    #[test]
    fn test_support_conversation_with_attachments_deserialization() {
        let json = include_str!(
            "../../tests/wpcom/support_tickets/single-conversation-with-attachments.json"
        );
        let conversation: SupportConversation =
            serde_json::from_str(json).expect("Failed to deserialize support conversation");
        assert_eq!(conversation.messages.len(), 1);
        assert_eq!(conversation.messages[0].attachments.len(), 2);
        assert_eq!(
            conversation.messages[0].attachments[0].filename,
            "sample-image-1.jpg"
        );
        assert_eq!(
            conversation.messages[0].attachments[0].content_type,
            "image/jpeg"
        );
        assert_eq!(conversation.messages[0].attachments[0].size, 123456);
        assert_eq!(
            conversation.messages[0].attachments[0].url,
            "https://example.com/attachments/token/token1/?name=sample-image-1.jpg"
        );

        let dimensions = conversation.messages[0].attachments[0]
            .dimensions()
            .unwrap();

        assert_eq!(dimensions.width, 1000);
        assert_eq!(dimensions.height, 800);

        assert_eq!(
            conversation.messages[0].attachments[1].filename,
            "sample-image-2.jpg"
        );
        assert_eq!(
            conversation.messages[0].attachments[1].content_type,
            "image/jpeg"
        );
        assert_eq!(conversation.messages[0].attachments[1].size, 654321);
        assert_eq!(
            conversation.messages[0].attachments[1].url,
            "https://example.com/attachments/token/token2/?name=sample-image-2.jpg"
        );

        let dimensions = conversation.messages[0].attachments[1]
            .dimensions()
            .unwrap();
        assert_eq!(dimensions.width, 2000);
        assert_eq!(dimensions.height, 1600);
    }

    #[test]
    fn test_attachment_metadata_key_custom_deserialization() {
        let json = r#"{"Custom": "test"}"#;
        let metadata: HashMap<AttachmentMetadataKey, AttachmentMetadataValue> =
            serde_json::from_str(json).expect("Failed to deserialize attachment metadata");
        assert_eq!(metadata.len(), 1);
    }

    #[rstest]
    #[case(AttachmentMetadataKey::Width, "Width")]
    #[case(AttachmentMetadataKey::Height, "Height")]
    #[case(
        AttachmentMetadataKey::Custom(String::from("testlowercase")),
        "testlowercase"
    )]
    #[case(
        AttachmentMetadataKey::Custom(String::from("testWithCamelCase")),
        "testWithCamelCase"
    )]
    #[case(
        AttachmentMetadataKey::Custom(String::from("test_with_snake_case")),
        "test_with_snake_case"
    )]
    fn test_attachment_metadata_key_to_string(
        #[case] key: AttachmentMetadataKey,
        #[case] expected_str: &str,
    ) {
        assert_eq!(key.to_string(), expected_str);
    }
}
