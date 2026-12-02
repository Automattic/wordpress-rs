use serde::{Deserialize, Serialize};

/// Response from the per-post email opens endpoint.
///
/// Reports how the newsletter email for one post performed: how many copies
/// went out, and how many were opened. Every field is optional, because the
/// endpoint nulls or omits them for a post it has nothing to report for.
///
/// A zero is data rather than an absence: a post that was emailed but never
/// opened comes back as `total_sends: 4` with the rest `0`.
#[derive(Debug, Serialize, Deserialize, uniffi::Record)]
pub struct StatsEmailOpensResponse {
    /// How many copies of the post's email were sent.
    pub total_sends: Option<u64>,
    /// How many recipients opened the email, counting each recipient once.
    ///
    /// Only for a post published after 2023-08-16. The API has no
    /// per-subscriber data for anything older and sends
    /// [`Self::total_opens`] in this field instead, counting repeat opens by
    /// one recipient. The backfill that would have closed that gap was
    /// abandoned, so it is permanent rather than a window that moves.
    pub unique_opens: Option<u64>,
    /// How many times the email was opened, counting repeat opens by the same
    /// recipient.
    pub total_opens: Option<u64>,
    /// [`Self::unique_opens`] divided by [`Self::total_sends`], as a
    /// **fraction** rather than a percentage. Multiply it by 100 to show one.
    ///
    /// It is normally between `0` and `1`, but the API does not cap it. A post
    /// whose email was opened more often than it was sent reports a rate above
    /// `1`, which follows from the fallback described on
    /// [`Self::unique_opens`], so don't clamp or assert on an upper bound.
    ///
    /// The field of the same name on
    /// [`StatsEmailsSummaryPost`](crate::wp_com::stats_emails_summary::StatsEmailsSummaryPost)
    /// is already a percentage (`33.33`), so a caller reading both must not
    /// treat them alike.
    ///
    /// The API sends a whole fraction as a bare integer (`0`, `1`) rather than
    /// `0.0`, which this field's type accepts.
    pub opens_rate: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::*;

    #[rstest]
    #[case("tests/wpcom/stats_email_opens/response-01-emailed-no-opens.json")]
    #[case("tests/wpcom/stats_email_opens/response-02-emailed-with-opens.json")]
    #[case("tests/wpcom/stats_email_opens/response-03-with-nulls.json")]
    #[case("tests/wpcom/stats_email_opens/response-04-empty.json")]
    fn test_stats_email_opens_response_deserialization(#[case] json_file_path: &str) {
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let _response: StatsEmailOpensResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");
    }

    /// A post that went out by email and that nobody opened. `opens_rate`
    /// arrives as the integer `0`.
    #[test]
    fn test_stats_email_opens_response_emailed_no_opens() {
        let json_file_path = "tests/wpcom/stats_email_opens/response-01-emailed-no-opens.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: StatsEmailOpensResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.total_sends, Some(4));
        assert_eq!(response.unique_opens, Some(0));
        assert_eq!(response.total_opens, Some(0));
        assert_eq!(response.opens_rate, Some(0.0));
    }

    /// `opens_rate` is a fraction, so a post opened by 1 of its 3 recipients
    /// reports `0.3333`, not `33.33`.
    #[test]
    fn test_stats_email_opens_response_emailed_with_opens() {
        let json_file_path = "tests/wpcom/stats_email_opens/response-02-emailed-with-opens.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: StatsEmailOpensResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.total_sends, Some(3));
        assert_eq!(response.unique_opens, Some(1));
        assert_eq!(response.total_opens, Some(2));
        assert_eq!(response.opens_rate, Some(0.3333));
    }

    /// Every field is nullable, and a `null` reads as absent rather than zero.
    #[test]
    fn test_stats_email_opens_response_with_nulls() {
        let json_file_path = "tests/wpcom/stats_email_opens/response-03-with-nulls.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: StatsEmailOpensResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.total_sends, None);
        assert_eq!(response.unique_opens, None);
        assert_eq!(response.total_opens, None);
        assert_eq!(response.opens_rate, None);
    }

    /// A field the endpoint leaves out entirely reads as absent too, so
    /// whichever of the two shapes it picks for a post that never went out by
    /// email, the response parses.
    #[test]
    fn test_stats_email_opens_response_empty() {
        let json_file_path = "tests/wpcom/stats_email_opens/response-04-empty.json";
        let file = std::fs::File::open(json_file_path).expect("Failed to open file");
        let response: StatsEmailOpensResponse =
            serde_json::from_reader(file).expect("Unable to parse JSON");

        assert_eq!(response.total_sends, None);
        assert_eq!(response.unique_opens, None);
        assert_eq!(response.total_opens, None);
        assert_eq!(response.opens_rate, None);
    }

    /// A whole `opens_rate` arrives as a bare integer and a fractional one as
    /// a float, so both have to read as the same type.
    #[rstest]
    #[case(r#"{"opens_rate": 0}"#, Some(0.0))]
    #[case(r#"{"opens_rate": 1}"#, Some(1.0))]
    #[case(r#"{"opens_rate": 0.5}"#, Some(0.5))]
    #[case(r#"{"opens_rate": null}"#, None)]
    #[case(r#"{}"#, None)]
    fn test_stats_email_opens_rate_accepts_integers(
        #[case] json: &str,
        #[case] expected: Option<f64>,
    ) {
        let response: StatsEmailOpensResponse =
            serde_json::from_str(json).expect("Test case should be a valid JSON");

        assert_eq!(response.opens_rate, expected);
    }
}
