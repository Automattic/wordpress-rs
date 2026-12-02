import Foundation
import Testing

@testable import WordPressAPI

#if os(Linux)
import FoundationNetworking
#endif

/// Where the TLS tests find the copy of badssl.com that `scripts/badssl-server.sh` runs, such as
/// `badssl.localhost`. See `Documentation/local-development.md`.
private let badsslDomain = ProcessInfo.processInfo.environment["BADSSL_DOMAIN"]

/// Whether the device trusts the root that signs the badssl.com copy's certificates. CI trusts it in
/// the simulators only, so a test that needs a valid chain on a mismatched name can't run elsewhere.
private let badsslRootTrusted = ProcessInfo.processInfo.environment["BADSSL_ROOT_TRUSTED"] == "1"

// swiftlint:disable line_length
@Suite("Login Tests", .enabled(if: !isLinux()))
class LoginTests {

    let client = WordPressLoginClient(urlSession: .init(configuration: .ephemeral))

    @Test("Login Spec Example 1: Valid URL")
    func testValidURL() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://vanilla.wpmt.co")
        #expect("https://vanilla.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 2: Local Development Environment")
    func testLocalDevelopmentEnvironment() async throws {

        let stubs = HTTPStubs(stubs: [
            try HTTPStubs.stub(url: "http://localhost/", with: .withApiRoot("http://localhost/wp-json")),
            try HTTPStubs.stub(url: "http://localhost/wp-json", with: .jsonResponse(named: "localhost-json-root")),
            try HTTPStubs.stub(url: "https://localhost/", with: .withApiRoot("http://localhost/wp-json")),
            try HTTPStubs.stub(url: "https://localhost/wp-json", with: .jsonResponse(named: "localhost-json-root"))
        ])

        let client = WordPressLoginClient(requestExecutor: stubs)

        await #expect(
            performing: {
                _ = try await client.details(ofSite: "http://localhost")
            },
            throws: { error in
                let reason = try #require(try self.getApplicationPasswordsNotSupportedReason(from: error))

                guard case .siteIsLocalDevelopmentEnvironment = reason else {
                    Issue.record("The reason should be .SiteIsLocalDevelopmentEnvironment")
                    return false
                }

                return true
            }
        )
    }

    @Test(
        "Login Spec Example 3: Admin URL Provided",
        arguments: [
            ("https://vanilla.wpmt.co/wp-login.php", "https://vanilla.wpmt.co/wp-admin/authorize-application.php"),
            ("https://vanilla.wpmt.co/wp-admin", "https://vanilla.wpmt.co/wp-admin/authorize-application.php")
        ]
    )
    func testAdminUrlProvided(_ provided: String, _ expected: String) async throws {
        let parsedUrl = try await findLoginUrl(forSite: provided)
        #expect(expected == parsedUrl.url())
    }

    @Test("Login Spec Example 4: HTTP URL with HTTPS Support")
    func testAutoHttpsSupport() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "http://vanilla.wpmt.co")
        #expect("https://vanilla.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 5: HTTP-only site")
    func testHttpOnlySite() async {
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "http://no-https.wpmt.co")
            },
            throws: { error in
                let reason = try #require(try self.getApplicationPasswordsNotSupportedReason(from: error))

                guard case .applicationPasswordsDisabledForHttpSite = reason else {
                    Issue.record("The reason should be .ApplicationPasswordsDisabledForHttpSite")
                    return false
                }

                return true
            }
        )
    }

    @Test("Login Spec Example 6: HTTP-Only Site with Application Password Override")
    func testHttpOnlySiteWithApplicationPasswordsEnabled() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "http://no-https-with-application-passwords.wpmt.co")
        #expect(
            "http://no-https-with-application-passwords.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url()
        )
    }

    @Test("Login Spec Example 7: CDN-Cached Site")
    func testAggressivelyCachedSiteWithNoLinkheader() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://aggressive-caching.wpmt.co")
        #expect("https://aggressive-caching.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 8: Site with Application Passwords Disabled by WordFence")
    func testSiteWithApplicationPasswordsDisabledByWordFence() async throws {
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "https://wordfence.wpmt.co")
            },
            throws: { error in
                let reason = try #require(try self.getApplicationPasswordsNotSupportedReason(from: error))

                guard case .applicationPasswordBlockedByPlugin(plugin: let plugin) = reason else {
                    Issue.record("The reason should be .ApplicationPasswordsDisabledForHttpSite")
                    return false
                }

                #expect(plugin.name == "Wordfence")

                return true
            }
        )
    }

    @Test(
        "Login Spec Example 9: Not a WordPress Site",
        arguments: [
            "google.com",
            "https://google.com"
        ]
    )
    func testNotWordPressSite(url: String) async throws {
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: url)
            },
            throws: { error in
                try #require(error is AutoDiscoveryAttemptFailure)

                guard let failure = try self.getFindApiRootFailure(from: error) else {
                    return false
                }

                if case .probablyNotAWordPressSite = failure {
                    return true
                } else {
                    return false
                }
            }
        )
    }

    @Test("Login Spec Example 10: WordPress in a subdirectory with a link header")
    func testWordPressSubdirectoryWithLinkHeader() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://subdirectory.wpmt.co/index.php?link_header=true")
        #expect("https://subdirectory.wpmt.co/wordpress/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 11: WordPress in a subdirectory with a link tag")
    func testWordPressSubdirectoryWithLinkTag() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://subdirectory.wpmt.co/index.php?link_tag=true")
        #expect("https://subdirectory.wpmt.co/wordpress/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 12: WordPress in a subdirectory with a redirect")
    func testWordPressSubdirectory() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://subdirectory.wpmt.co/index.php?redirect=true")
        #expect("https://subdirectory.wpmt.co/wordpress/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 13: Site uses HTTP basic with no provided credentials")
    func testWordPressHttpBasic() async throws {
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "https://basic-auth.wpmt.co")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))

                guard case .httpAuthenticationRequiredError(hostname: let hostname, method: _) = reason else {
                    Issue.record("The transport error must be `httpAuthenticationRequiredError`")
                    return false
                }

                if hostname == "https://basic-auth.wpmt.co" {
                    Issue.record("Hostname shouldn't contain the scheme: \(hostname)")
                }

                return true
            }
        )
    }

    @Test("Login Spec Example 13: Site uses HTTP basic with invalid credentials provided")
    func testWordPressHttpBasicWithInvalidCredentials() async throws {
        let invalid = ApiDiscoveryAuthenticationMiddleware(username: "invalid", password: "invalid")

        await #expect(
            performing: {
                _ = try await WordPressLoginClient(
                    urlSession: .init(configuration: .ephemeral),
                    middleware: MiddlewarePipeline(middlewares: invalid)
                )
                .details(ofSite: "https://basic-auth.wpmt.co")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))

                guard case .httpAuthenticationRejectedError(hostname: let hostname, method: _) = reason else {
                    Issue.record("The transport error must be `httpAuthenticationRequiredError`")
                    return false
                }

                if hostname == "https://basic-auth.wpmt.co" {
                    Issue.record("Hostname shouldn't contain the scheme: \(hostname)")
                }

                return true
            }
        )
    }

    @Test("Login Spec Example 13: Site uses HTTP basic with correct credentials provided")
    func testWordPressHttpBasicWithValidCredentials() async throws {
        let valid = ApiDiscoveryAuthenticationMiddleware(username: "test@example.com", password: "str0ngp4ssw0rd!")

        let result = try await WordPressLoginClient(
            urlSession: .init(configuration: .ephemeral),
            middleware: MiddlewarePipeline(middlewares: valid)
        )
        .details(ofSite: "https://basic-auth.wpmt.co")

        let parsedUrl = result.authentication.applicationPasswordsUrl!
        #expect("https://basic-auth.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 14: Custom REST API Prefix")
    func testWordPressCustomRestApiPrefix() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://custom-rest-prefix.wpmt.co")
        #expect("https://custom-rest-prefix.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 15: Rate Limited")
    func testWordPressHeavyRateLimiting() async throws {
        let parsedUrl = try await findLoginUrl(forSite: "https://aggressive-rate-limiting.wpmt.co")
        #expect("https://aggressive-rate-limiting.wpmt.co/wp-admin/authorize-application.php" == parsedUrl.url())
    }

    @Test("Login Spec Example 15: Rate Limited that never succeeds")
    func testWordPressHeavyRateLimitingThatNeverSucceeds() async throws {
        let stubs = HTTPStubs(stubs: [
            try HTTPStubs.stub(host: "aggressive-rate-limiting.wpmt.co", with: .retryResponse(after: 1))
        ])

        await #expect(
            performing: {
                let retryMiddleware = RetryAfterMiddleware(maxRetries: 3, maxRetryWaitSeconds: 1)
                let client = WordPressLoginClient(
                    requestExecutor: stubs,
                    middleware: MiddlewarePipeline(middlewares: [retryMiddleware])
                )
                _ = try await client.details(ofSite: "https://aggressive-rate-limiting.wpmt.co")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))

                guard case .misconfiguredRateLimitError = reason else {
                    Issue.record("The transport error must be `misconfiguredRateLimitError`")
                    return false
                }

                return true
            }
        )
    }

    @Test("Login Spec Example 16: Non-existent website")
    func testInvalidUrl() async {
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "https://valid-looking-url-but-not-actually.foo")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))

                guard case .nonExistentSiteError = reason else {
                    Issue.record("The transport error must be `nonExistentSiteError`")
                    return false
                }

                return true
            }
        )
    }

    @Test("Login Spec Example 17: Invalid SSL Certificate", .enabled(if: badsslDomain != nil, "Needs BADSSL_DOMAIN"))
    func testInvalidHTTPsFails() async throws {
        let domain = try #require(badsslDomain)
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "https://self-signed.\(domain)")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))
                guard case .invalidSslError = reason else {
                    Issue.record("A self-signed certificate must be rejected as an `invalidSslError`")
                    return false
                }
                return true
            }
        )
    }

    /// `wrong.host.<badssl domain>` serves a valid `*.<badssl domain>` certificate on a host it
    /// doesn't cover. The chain must be trusted for the exception to apply, so this needs the
    /// copy's root trusted.
    @Test(
        "Login Spec Example 17: Invalid SSL Certificate with explicit exception",
        .enabled(if: badsslDomain != nil && badsslRootTrusted, "Needs BADSSL_DOMAIN and BADSSL_ROOT_TRUSTED")
    )
    func testInvalidHttpsWithExceptionWorks() async throws {
        let domain = try #require(badsslDomain)
        let executor = WpRequestExecutor(urlSession: .init(configuration: .ephemeral))
        executor.allowAlternativeNames(["wrong.host.\(domain)"], forCommonName: "*.\(domain)")
        let client = WordPressLoginClient(requestExecutor: executor)

        await #expect(
            performing: {
                _ = try await client.details(ofSite: "https://wrong.host.\(domain)")
            },
            throws: { error in
                // Failing as "not a WordPress site" shows the request got past the handshake.
                // "Not an SSL error" would also hold for a DNS failure or a timeout.
                guard let failure = try self.getFindApiRootFailure(from: error),
                    case .probablyNotAWordPressSite = failure
                else {
                    Issue.record("Expected discovery to reach the host and fail as .probablyNotAWordPressSite")
                    return false
                }
                return true
            }
        )
    }

    /// `allowAlternativeNames(_:forCommonName:)` waives only the name check, so a self-signed
    /// certificate is rejected even when its host is allow-listed. Regression test for
    /// https://github.com/Automattic/wordpress-rs/issues/1512.
    @Test(
        "Alternative-name exception still validates the certificate chain",
        .enabled(if: badsslDomain != nil, "Needs BADSSL_DOMAIN")
    )
    func testAllowAlternativeNamesStillValidatesChain() async throws {
        let domain = try #require(badsslDomain)
        let executor = WpRequestExecutor(urlSession: .init(configuration: .ephemeral))
        executor.allowAlternativeNames(["self-signed.\(domain)"], forCommonName: "*.\(domain)")
        let client = WordPressLoginClient(requestExecutor: executor)

        await #expect(
            performing: {
                _ = try await client.details(ofSite: "https://self-signed.\(domain)")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))
                guard case .invalidSslError = reason else {
                    Issue.record("A self-signed certificate must be rejected as an `invalidSslError`")
                    return false
                }
                return true
            }
        )
    }

    /// `disableCertificateValidation(forHost:)` accepts any certificate, even a self-signed one.
    @Test("Disable certificate validation for a host", .enabled(if: badsslDomain != nil, "Needs BADSSL_DOMAIN"))
    func testDisableCertificateValidationWorks() async throws {
        let domain = try #require(badsslDomain)
        let executor = WpRequestExecutor(urlSession: .init(configuration: .ephemeral))
        executor.disableCertificateValidation(forHost: "self-signed.\(domain)")
        let client = WordPressLoginClient(requestExecutor: executor)

        await #expect(
            performing: {
                _ = try await client.details(ofSite: "https://self-signed.\(domain)")
            },
            throws: { error in
                // Failing as "not a WordPress site" shows the request got past the handshake.
                guard let failure = try self.getFindApiRootFailure(from: error),
                    case .probablyNotAWordPressSite = failure
                else {
                    Issue.record("Expected discovery to reach the host and fail as .probablyNotAWordPressSite")
                    return false
                }
                return true
            }
        )
    }

    /// The opt-out applies only to the host it names, whatever its case. Another host on the same
    /// executor still has its certificate checked.
    @Test(
        "Disabling certificate validation for one host leaves other hosts validated",
        .enabled(if: badsslDomain != nil, "Needs BADSSL_DOMAIN")
    )
    func testDisableCertificateValidationIsLimitedToTheHost() async throws {
        let domain = try #require(badsslDomain)
        let executor = WpRequestExecutor(urlSession: .init(configuration: .ephemeral))
        executor.disableCertificateValidation(forHost: "SELF-SIGNED.\(domain.uppercased())")
        let client = WordPressLoginClient(requestExecutor: executor)

        await #expect(
            performing: {
                _ = try await client.details(ofSite: "https://self-signed.\(domain)")
            },
            throws: { error in
                guard let failure = try self.getFindApiRootFailure(from: error),
                    case .probablyNotAWordPressSite = failure
                else {
                    Issue.record("Expected the opted-out host to be reached despite the case difference")
                    return false
                }
                return true
            }
        )

        await #expect(
            performing: {
                _ = try await client.details(ofSite: "https://wrong.host.\(domain)")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))
                guard case .invalidSslError = reason else {
                    Issue.record("A host that wasn't opted out must still fail as an `invalidSslError`")
                    return false
                }
                return true
            }
        )
    }

    /// Regression for a SAN-only (Common-Name-less) leaf certificate — see #1508.
    /// `no-common-name-mismatch.<badssl domain>` serves a certificate whose subject carries no
    /// Common Name and a single SAN, `no-common-name.<badssl domain>`, so it's a name mismatch.
    /// Before the fix the leaf failed to parse, the `compactMap` dropped it, and element 0 of
    /// the survivors — the issuer CA — was reported, so `presentedHostnames` was the CA's name
    /// rather than the site's.
    @Test(
        "SAN-only certificate reports its SAN, not the issuer CA",
        .enabled(if: badsslDomain != nil, "Needs BADSSL_DOMAIN")
    )
    func testCommonNameLessCertificateReportsSan() async throws {
        let domain = try #require(badsslDomain)
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "https://no-common-name-mismatch.\(domain)")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))

                guard case .invalidSslError(let underlyingReason) = reason else {
                    Issue.record("The transport error must be `invalidSslError`")
                    return false
                }

                #if os(watchOS) // watchOS doesn't make the underlying certificate available to us
                guard case .genericSslError = underlyingReason else {
                    Issue.record("The underlying error must be `genericSslError`")
                    return false
                }
                #else
                guard case .certificateNotValidForName(let hostname, let presentedHostnames) = underlyingReason else {
                    Issue.record("The underlying error must be `certificateNotValidForName`")
                    return false
                }

                #expect(hostname == "no-common-name-mismatch.\(domain)")
                // The leaf carries no Common Name and exactly one SAN, so that SAN
                // is the entire presented-hostname list. The bug reported the
                // issuer CA's name here instead.
                #expect(presentedHostnames == ["no-common-name.\(domain)"])
                #endif

                return true
            }
        )
    }

    /// Regression for the SANs half of the same payload — see #1507.
    /// `wrong.host.<badssl domain>` serves a valid `*.<badssl domain>` certificate on a host
    /// it doesn't cover, so it's a genuine name mismatch whose identities live in the SANs.
    /// `presentedHostnames` must include them, not only the Common Name.
    @Test(
        "Name-mismatch certificate reports its SANs, not only its CN",
        .enabled(if: badsslDomain != nil, "Needs BADSSL_DOMAIN")
    )
    func testNameMismatchReportsAllPresentedNames() async throws {
        let domain = try #require(badsslDomain)
        await #expect(
            performing: {
                _ = try await self.client.details(ofSite: "https://wrong.host.\(domain)")
            },
            throws: { error in
                let reason = try #require(try self.getRequestExecutionErrorReason(from: error))

                guard case .invalidSslError(let underlyingReason) = reason else {
                    Issue.record("The transport error must be `invalidSslError`")
                    return false
                }

                #if os(watchOS) // watchOS doesn't make the underlying certificate available to us
                guard case .genericSslError = underlyingReason else {
                    Issue.record("The underlying error must be `genericSslError`")
                    return false
                }
                #else
                guard case .certificateNotValidForName(let hostname, let presentedHostnames) = underlyingReason else {
                    Issue.record("The underlying error must be `certificateNotValidForName`")
                    return false
                }

                #expect(hostname == "wrong.host.\(domain)")
                // The certificate is for `*.<badssl domain>` with SANs `*.<badssl domain>`
                // and `<badssl domain>`. The old code reported only the CN, so the
                // `<badssl domain>` SAN is the discriminator that proves SANs are now
                // included.
                #expect(presentedHostnames.contains(domain))
                #expect(presentedHostnames.contains("*.\(domain)"))
                #endif

                return true
            }
        )
    }

    @Test("Login Spec Example 18: Server drops the Authorization header")
    func testAuthorizationHeaderBlocked() async throws {
        let notLoggedIn = try WpNetworkResponse.json(
            #"{"code":"rest_not_logged_in","message":"You are not currently logged in.","data":{"status":401}}"#,
            statusCode: 401
        )
        let stubs = HTTPStubs(stubs: [
            HTTPStubs.stub(path: "/wp-json/wp/v2/users/me/application-passwords/introspect", with: notLoggedIn)
        ])
        let client = WordPressLoginClient(requestExecutor: stubs)
        let credentials = WpApiApplicationPasswordDetails(
            siteUrl: "https://example.com",
            userLogin: "demo",
            password: "abcd efgh"
        )

        await #expect(
            performing: {
                try await client.verifyIssuedApplicationPassword(
                    credentials,
                    apiRootUrl: try ParsedUrl.parse(input: "https://example.com/wp-json/")
                )
            },
            throws: { error in
                guard case .AuthorizationHeaderBlocked(let hostname, _) = error as? VerifyIssuedApplicationPasswordError
                else {
                    Issue.record("The error must be `AuthorizationHeaderBlocked`: \(error)")
                    return false
                }

                #expect(hostname == "example.com")

                return true
            }
        )
    }

    @Test("Cancel API discovery process")
    func testCancellation() async throws {
        let task = Task { [client] in
            let success = try await client.details(ofSite: "https://vanilla.wpmt.co")
            Issue.record("The function should throw. \(success)")
        }

        await #expect(
            performing: {
                try await Task.sleep(for: .milliseconds(800))
                task.cancel()

                try await task.value
            },
            throws: { error in
                error is AutoDiscoveryAttemptFailure || error is CancellationError
            },
        )
    }

    private func findLoginUrl(forSite url: String) async throws -> ParsedUrl {
        let result = try await client.details(ofSite: url)
        return result.authentication.applicationPasswordsUrl!
    }

    private func getApplicationPasswordsNotSupportedReason(
        from error: any Error
    ) throws -> ApplicationPasswordsNotSupportedReason? {
        try #require(error is AutoDiscoveryAttemptFailure)

        if let error = try getFetchAndParseApiRootFailure(from: error) {
            if case .applicationPasswordsNotSupported(_, let reason) = error {
                return reason
            }
        }

        return nil
    }

    private func getFindApiRootFailure(from error: any Error) throws -> FindApiRootFailure? {
        try #require(error is AutoDiscoveryAttemptFailure)

        if case .FindApiRoot(_, let failure) = error as? AutoDiscoveryAttemptFailure {
            return failure
        }

        return nil
    }

    private func getFetchAndParseApiRootFailure(from error: any Error) throws -> FetchAndParseApiRootFailure? {
        try #require(error is AutoDiscoveryAttemptFailure)

        if case .FetchAndParseApiRoot(parsedSiteUrl: _, apiRootUrl: _, let failure) = error
            as? AutoDiscoveryAttemptFailure
        {
            return failure
        }

        return nil
    }

    private func getRequestExecutionErrorReason(from error: any Error) throws -> RequestExecutionErrorReason? {
        try #require(error is AutoDiscoveryAttemptFailure)

        if let failure = try getFindApiRootFailure(from: error) {
            if case .fetchHomepage(let transportError) = failure {
                if case .RequestExecutionFailed(_, _, let reason, _, _) = transportError {
                    return reason
                }
            }
        }

        if let failure = try getFetchAndParseApiRootFailure(from: error) {
            if case .fetchApiRoot(let transportError) = failure {
                if case .RequestExecutionFailed(_, _, let reason, _, _) = transportError {
                    return reason
                }
            }
        }

        Issue.record("Failed to find a request execution error reason")

        return nil
    }
}

// swiftlint:enable line_length
