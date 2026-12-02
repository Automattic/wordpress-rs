import Foundation
import Testing

@testable import WordPressAPI

/// The redaction rules themselves are tested in Rust, in `log_redaction`.
@Suite("Debug log redaction")
struct DebugLogRedactionTests {
    private static let secret = "not-a-real-token"

    @Test("A request's credentials are not printed, but their header names are")
    func credentialsAreNotPrinted() {
        let lines = DebugLogRedaction.requestLines(
            method: "GET",
            url: "https://example.com/wp-json/wp/v2/posts",
            headers: [
                "authorization": ["Bearer \(Self.secret)"],
                "Cookie": ["wordpress_logged_in=\(Self.secret)"],
                "X-WP-Nonce": [Self.secret],
                "accept": ["application/json"]
            ],
            body: "password=\(Self.secret)"
        )
        let output = lines.joined(separator: "\n")

        #expect(!output.contains(Self.secret))
        #expect(lines.contains("authorization: Bearer REDACTED"))
        #expect(lines.contains("Cookie: REDACTED"))
        #expect(lines.contains("X-WP-Nonce: REDACTED"))
        #expect(lines.contains("accept: application/json"))
        #expect(lines.contains("<body of 25 bytes, not printed>"))
    }
}
