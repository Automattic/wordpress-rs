use crate::{
    request::endpoint::{AsNamespace, DerivedRequest},
    wp_com::{
        WpComNamespace,
        support_feedback::{SendFeedbackParams, SendFeedbackResponse, SendSignedOutFeedbackParams},
        support_tickets::{
            AddMessageToSupportConversationParams, ConversationId, CreateSupportTicketParams,
            SupportConversation, SupportConversationSummary,
        },
    },
};
use wp_derive_request_builder::WpDerivedRequest;

#[derive(WpDerivedRequest)]
enum SupportTicketsRequest {
    #[post(url = "/mobile-support/conversations", params = &CreateSupportTicketParams, output = SupportConversation, multipart = true)]
    CreateSupportTicket,
    #[get(url = "/mobile-support/conversations", output = Vec<SupportConversationSummary>)]
    GetSupportConversationList,
    #[get(url = "/mobile-support/conversations/<conversation_id>", output = SupportConversation)]
    GetSupportConversation,
    #[post(url = "/mobile-support/conversations/<conversation_id>", params = &AddMessageToSupportConversationParams, output = SupportConversation, multipart = true)]
    AddMessageToSupportConversation,
    #[post(url = "/mobile-support/feedback", params = &SendFeedbackParams, output = SendFeedbackResponse, multipart = true)]
    SendFeedback,
    #[post(url = "/mobile-support/feedback", params = &SendSignedOutFeedbackParams, output = SendFeedbackResponse)]
    SendSignedOutFeedback,
}

impl DerivedRequest for SupportTicketsRequest {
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

    #[rstest]
    fn send_feedback(endpoint: SupportTicketsRequestEndpoint) {
        validate_wp_com_v2_endpoint(endpoint.send_feedback(), "/mobile-support/feedback");
    }

    #[rstest]
    fn send_signed_out_feedback(endpoint: SupportTicketsRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.send_signed_out_feedback(),
            "/mobile-support/feedback",
        );
    }

    #[fixture]
    fn endpoint(
        fixture_wp_com_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> SupportTicketsRequestEndpoint {
        SupportTicketsRequestEndpoint::new(fixture_wp_com_api_url_resolver)
    }
}
