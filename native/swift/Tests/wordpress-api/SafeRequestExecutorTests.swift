import Foundation
import Testing
@testable import WordPressAPI
@testable import WordPressAPIInternal

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

@Suite("SafeRequestExecutor")
struct SafeRequestExecutorTests {

    // Regression test for #1513: `sleep(millis:)` converted milliseconds to nanoseconds with the
    // wrong factor (`millis * 1_000` instead of `* 1_000_000`), so it slept 1000× too short and
    // `RetryAfterMiddleware` never actually honored a `Retry-After` backoff.
    @Test("sleep(millis:) waits for approximately the requested duration")
    func testSleepHonorsMillisecondDuration() async {
        let executor = WpRequestExecutor(urlSession: .shared)

        let requestedMillis: UInt64 = 200
        let clock = ContinuousClock()
        let start = clock.now
        await executor.sleep(millis: requestedMillis)
        let elapsed = start.duration(to: clock.now)

        // `Task.sleep` waits *at least* the requested duration, so bound both sides. The 150 ms
        // floor catches the old 1000×-too-short bug (~0.2 ms for a 200 ms request); the 2 s
        // ceiling catches the symmetric slip (e.g. `.seconds` in place of `.milliseconds`, ~200 s)
        // while staying well clear of scheduling jitter, which is milliseconds, not seconds.
        #expect(elapsed >= .milliseconds(150))
        #expect(elapsed < .seconds(2))
    }

    // A Reader page view carries the app's User-Agent. A site's stats don't count a view sent with the
    // library's, so the executor mustn't add its own.
    @Test("A request that names its own User-Agent keeps it")
    func testRequestKeepsItsOwnUserAgent() throws {
        let appUserAgent = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) Mobile/15E148 wp-iphone/26.4"
        let view = ReaderPageView(
            siteId: 123,
            postId: 456,
            siteUrl: "https://example.wordpress.com",
            siteIsPrivate: false,
            userAgent: appUserAgent
        )
        let request = try #require(readerPageViewRequest(view: view))

        let urlRequest = try request.buildURLRequest(
            additionalHeaders: ["User-Agent": "the library's", "X-Extra": "1"]
        )

        #expect(urlRequest.value(forHTTPHeaderField: "User-Agent") == appUserAgent)
        #expect(urlRequest.value(forHTTPHeaderField: "X-Extra") == "1")
    }

    // Regression test for #1491: a URLSession timeout (`URLError.timedOut`) had no branch in
    // `perform(_:)`, so it fell through to `.genericError` and `HttpTimeoutError` was unreachable on
    // Apple platforms — even though reqwest (`is_timeout()`) and Kotlin (`SocketTimeoutException`)
    // both classify their equivalent. Drive a real request through a `URLProtocol` that never
    // responds so URLSession's own timeout fires, and assert the reason is `.httpTimeoutError`.
    //
    // Compiled out on Linux: the stub leans on `URLProtocol`/`URLSession` timeout machinery that
    // swift-corelibs-foundation handles differently, and the classification bug is Apple-only.
    // `.timeLimit` bounds a hang if a future toolchain ever stops enforcing the request timeout.
    //
    // Excluded on watchOS (this test and its end-to-end companion below): on the watchOS 27.2
    // simulator the session's `protocolClasses` stub isn't dependably consulted when the full suite
    // runs, so the request reaches the real `example.com` and gets a 404 instead of timing out. The
    // classification is platform-agnostic and stays covered on macOS, iOS, and tvOS. The watchOS
    // simulator leg of build #6883 caught this.
    #if !os(Linux)
    #if !os(watchOS)
    @Test("A URLSession timeout is classified as .httpTimeoutError", .timeLimit(.minutes(1)))
    func testTimeoutIsClassifiedAsHttpTimeoutError() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [NeverRespondingURLProtocol.self]
        // Fail fast instead of waiting URLSession's 60 s default request timeout.
        configuration.timeoutIntervalForRequest = 0.3
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }
        let executor = WpRequestExecutor(urlSession: session)

        let result = await executor.perform(TimingOutRequest())

        guard case .failure(let error) = result,
            case .RequestExecutionFailed(_, _, let reason, _, _) = error
        else {
            Issue.record("Expected a RequestExecutionFailed failure, got \(result)")
            return
        }

        guard case .httpTimeoutError = reason else {
            Issue.record("Expected .httpTimeoutError, got \(reason)")
            return
        }
    }

    // End-to-end companion to the test above. The test above drives the classification switch in
    // isolation; this one drives a real `WordPressAPI` request through the production
    // `WpNetworkRequest.perform` machinery (the `withCheckedContinuation` +
    // `dataTask(completionHandler:)` + `withTaskCancellationHandler` path) and back through the
    // Rust client, asserting the timeout surfaces to the caller as a `WpApiError` carrying
    // `.httpTimeoutError`. It guards the whole chain the stub cannot reach — so a future refactor of
    // the continuation/completion path that re-drops a timeout to `.genericError` is caught here.
    // Mirrors Kotlin's `MockWebServer` + `SocketPolicy.NO_RESPONSE` end-to-end test.
    @Test("A URLSession timeout surfaces end-to-end as .httpTimeoutError", .timeLimit(.minutes(1)))
    func testTimeoutSurfacesEndToEndAsHttpTimeoutError() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [NeverRespondingURLProtocol.self]
        configuration.timeoutIntervalForRequest = 0.3
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }

        let api = try WordPressAPI(
            siteInfo: .selfHosted(
                siteUrl: ParsedUrl.parse(input: "https://example.com"),
                apiRoot: ParsedUrl.parse(input: "https://example.com/wp-json")
            ),
            authenticationProvider: .none(),
            languageProvider: TestLanguageProvider(),
            executor: WpRequestExecutor(urlSession: session),
            middlewarePipeline: .default,
            appNotifier: nil
        )

        do {
            _ = try await api.apiRoot.get()
            Issue.record("Expected the request to time out, but it succeeded")
        } catch {
            let reason = (error as? CarriesRequestExecutionErrorReason)?.executionErrorReason
            guard case .some(.httpTimeoutError) = reason else {
                Issue.record("Expected .httpTimeoutError, got \(String(describing: reason)) (error: \(error))")
                return
            }
        }
    }
    #endif // !os(watchOS)

    // End-to-end companion for `MediaFileUnreadable` (#1546), mirroring the timeout test above and
    // Kotlin's `MockWebServer` executor test. A directory at the upload path passes field
    // construction (`attributesOfItem` is a `stat`, needing no read permission) but fails the stream
    // read (EISDIR) — the deterministic, uid-independent sibling of a genuine mid-read. Serialization
    // happens before any network I/O, so no `URLProtocol` is needed. This guards the chain the
    // isolated `MultipartFormTests` can't reach — `WpMultipartFormRequest.perform`'s do/catch, the
    // `asRequestExecutionError` mapping, and the Rust round-trip — so a future refactor that re-drops
    // the failure to `.genericError` is caught here.
    @Test("A mid-read serialization failure surfaces end-to-end as .MediaFileUnreadable", .timeLimit(.minutes(1)))
    func testMediaFileUnreadableSurfacesEndToEnd() async throws {
        // A directory opens (`stat` succeeds) yet can't be read as a file. `chmod 000` would be
        // bypassed when tests run as root (common in CI); a directory's EISDIR is enforced for every uid.
        let directoryPath = FileManager.default.temporaryDirectory
            .appendingPathComponent(UUID().uuidString, isDirectory: true).path
        try FileManager.default.createDirectory(atPath: directoryPath, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(atPath: directoryPath) }

        // Serialization fails before the upload, so the session is never used for I/O; the short
        // request timeout only bounds a hang if a regression ever lets the request reach the network.
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 0.3
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }

        let api = try WordPressAPI(
            siteInfo: .selfHosted(
                siteUrl: ParsedUrl.parse(input: "https://example.com"),
                apiRoot: ParsedUrl.parse(input: "https://example.com/wp-json")
            ),
            authenticationProvider: .none(),
            languageProvider: TestLanguageProvider(),
            executor: WpRequestExecutor(urlSession: session),
            middlewarePipeline: .default,
            appNotifier: nil
        )

        await #expect(
            throws: WpApiError.MediaFileUnreadable(filePath: directoryPath),
            performing: {
                _ = try await api.media.create(params: .init(filePath: directoryPath))
            }
        )
    }

    // Regression test for #1501: three `URLError` codes that mean the device can't use the network
    // right now — cellular data disallowed (`.dataNotAllowed`), international roaming off
    // (`.internationalRoamingOff`), and an active call holding a single-radio device
    // (`.callIsActive`) — had no branch in `errorIsDeviceIsOffline`, so they fell through to the
    // catch-all `.genericError` instead of `.deviceIsOfflineError`. Drive each code through the real
    // URLSession completion path via a `URLProtocol` that fails the request with it, and assert the
    // reason is `.deviceIsOfflineError`. These codes are produced by device state a test can't set
    // (cellular policy, roaming, an in-progress call), so injecting the `URLError` is the only way to
    // exercise the branch.
    //
    // Excluded on watchOS: watchOS's URL loading system does not faithfully deliver these
    // cellular-radio codes when they are *injected* via `URLProtocolClient`, so the stub can't drive
    // the branch on that platform. The classifier
    // itself is platform-agnostic (`errorIsDeviceIsOffline` has no `#if`), and is exercised on macOS,
    // iOS, and tvOS. The watchOS simulator leg of build #6181 caught this.
    #if !os(watchOS)
    @Test(
        "OS 'can't use the network right now' codes are classified as .deviceIsOfflineError",
        arguments: [URLError.Code.dataNotAllowed, .internationalRoamingOff, .callIsActive]
    )
    func testDeviceCannotUseNetworkCodesAreClassifiedAsDeviceIsOffline(code: URLError.Code) async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [FailingURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }
        let executor = WpRequestExecutor(urlSession: session)

        let result = await executor.perform(FailingRequest(code: code))

        guard case .failure(let error) = result,
            case .RequestExecutionFailed(_, _, let reason, _, _) = error
        else {
            Issue.record("Expected a RequestExecutionFailed failure for \(code), got \(result)")
            return
        }

        guard case .deviceIsOfflineError = reason else {
            Issue.record("Expected .deviceIsOfflineError for \(code), got \(reason)")
            return
        }
    }

    @Test("A request with no User-Agent of its own gets the executor's")
    func testRequestWithoutUserAgentGetsTheExecutors() throws {
        let urlRequest = try TimingOutRequest().buildURLRequest(additionalHeaders: ["User-Agent": "the library's"])

        #expect(urlRequest.value(forHTTPHeaderField: "User-Agent") == "the library's")
    }
    #endif // !os(watchOS)

    // `example.test` redirects to `www.example.test`, whose `Link` header is relative, so the API root
    // is only found on `www` if the executor reports where the redirect ended. Excluded on watchOS,
    // where the `protocolClasses` stub isn't dependably consulted (see the timeout tests above).
    #if !os(watchOS)
    @Test("Login discovery resolves a relative link against where a redirect ended")
    func testRelativeLinkResolvesAgainstWhereARedirectEnded() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [RedirectingURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }

        let details = try await WordPressLoginClient(urlSession: session)
            .details(ofSite: "https://example.test")

        #expect(details.apiRootUrl.url() == "https://www.example.test/wp-json/")
    }
    #endif // !os(watchOS)
    #endif

    // Regression test for #1746: `buildURLRequest` force-unwrapped `URL(string:)`, which returns `nil` for
    // characters the Rust `url` crate leaves unencoded, such as `{` in a host (on every OS version) or `|` and
    // `^` in a path or query (before iOS 17 and macOS 14). The app crashed instead of the request failing.
    @Test(
        "buildURLRequest percent-encodes characters URL(string:) rejects",
        arguments: [
            ("https://{cdn}/wp-json/", "https://%7Bcdn%7D/wp-json/"),
            ("https://example.com/wp-json/a|b?q[0]=^", "https://example.com/wp-json/a%7Cb?q%5B0%5D=%5E"),
            // `URL(string:)` alone would send `a%2520b%7Cc` on iOS 17 and macOS 14 and later.
            ("https://example.com/wp-json/a%20b|c", "https://example.com/wp-json/a%20b%7Cc"),
            ("https://example.com/wp-json/", "https://example.com/wp-json/"),
            ("https://example.com/wp-json/?search=a%20b", "https://example.com/wp-json/?search=a%20b")
        ]
    )
    func testBuildURLRequestEncodesCharactersURLRejects(url: String, expected: String) throws {
        let request = try StubRequest(url: url).buildURLRequest(additionalHeaders: [:])
        #expect(request.url?.absoluteString == expected)
    }

    @Test("buildURLRequest throws .badURL when the address isn't a URL")
    func testBuildURLRequestThrowsForInvalidURL() {
        let error = #expect(throws: URLError.self) {
            try StubRequest(url: "not a url").buildURLRequest(additionalHeaders: [:])
        }
        #expect(error?.code == .badURL)
    }

    // The executor reports a request it can't make a `URL` for as `.nonExistentSiteError`, its nearest fit
    // for an invalid address (see `errorIsNonExistentSiteError`), rather than crashing.
    @Test("A request with an address that isn't a URL fails with .nonExistentSiteError")
    func testInvalidURLIsClassifiedAsNonExistentSiteError() async {
        let executor = WpRequestExecutor(urlSession: .shared)

        let result = await executor.perform(StubRequest(url: "not a url"))

        guard case .failure(let error) = result,
            case .RequestExecutionFailed(_, _, let reason, let requestUrl, _) = error
        else {
            Issue.record("Expected a RequestExecutionFailed failure, got \(result)")
            return
        }

        guard case .nonExistentSiteError = reason else {
            Issue.record("Expected .nonExistentSiteError, got \(reason)")
            return
        }
        #expect(requestUrl == "not a url")
    }

    // Regression test for #1759: the certificate-mismatch error re-parsed the request's address with
    // `URL(string:)`, which rejects some addresses, and so named the host "unknown host". It also named the original
    // host after a redirect, when the certificate came from the redirect target. It now reads the host from the
    // error's `failingURL`, the address URLSession checked the certificate against. The request here starts on
    // another host, as after a redirect.
    #if !os(Linux)
    @Test(
        "A certificate-mismatch error names the host the certificate was checked against",
        arguments: [
            ("https://wrong.example/wp-json/", "wrong.example"),
            ("https://%7Bcdn%7D/wp-json/", "{cdn}")
        ]
    )
    func testCertificateMismatchNamesFailingHost(failingURL: String, expected: String) throws {
        let error = URLError(
            .serverCertificateUntrusted,
            userInfo: [
                NSURLErrorFailingURLErrorKey: try #require(URL(string: failingURL)),
                NSURLErrorFailingURLPeerTrustErrorKey: try exampleComTrust()
            ]
        )

        #expect(certificateMismatchHostname(for: error, requestURL: "http://127.0.0.1/start") == expected)
    }

    // URLSession sets `failingURL` on these errors, but an error built by hand, such as by an app's own
    // `URLProtocol`, may not. The error then names the request's host, read from the RFC 3986 form
    // `buildURLRequest` sends, as `URL(string:)` rejects some addresses as given.
    @Test(
        "A certificate-mismatch error without a failing URL names the request's host",
        arguments: [
            ("https://{cdn}/wp-json/", "{cdn}"),
            ("https://example.com/wp-json/a|b?q[0]=^", "example.com"),
            ("https://example.com/wp-json/", "example.com")
        ]
    )
    func testCertificateMismatchWithoutFailingURLNamesRequestHost(url: String, expected: String) throws {
        let error = URLError(
            .serverCertificateUntrusted,
            userInfo: [NSURLErrorFailingURLPeerTrustErrorKey: try exampleComTrust()]
        )

        #expect(certificateMismatchHostname(for: error, requestURL: url) == expected)
    }

    /// The host named by the certificate-mismatch error `handleHttpsError` makes from `error`, or `nil` if it makes
    /// another error.
    private func certificateMismatchHostname(for error: URLError, requestURL: String) -> String? {
        let executor = WpRequestExecutor(urlSession: .shared)
        let result = executor.handleHttpsError(error, for: StubRequest(url: requestURL))

        guard case .failure(.RequestExecutionFailed(_, _, let reason, _, _)) = result,
            case .invalidSslError(.certificateNotValidForName(let hostname, let presentedHostnames)) = reason
        else {
            Issue.record("Expected .certificateNotValidForName, got \(result)")
            return nil
        }
        #expect(presentedHostnames.contains("example.com"))
        return hostname
    }

    /// A `SecTrust` for a self-signed certificate for `example.com`, standing in for the chain a server presents.
    private func exampleComTrust() throws -> SecTrust {
        let der = [
            "MIIBejCCASCgAwIBAgIUC0qmNwyABN9Sg/5QF+Rr+xulnUswCgYIKoZIzj0EAwIwFjEUMBIGA1UEAwwLZXhhbXBsZS5jb20w",
            "IBcNMjYxMTE5MjAzNzI5WhgPMjEyNjEwMjYyMDM3MjlaMBYxFDASBgNVBAMMC2V4YW1wbGUuY29tMFkwEwYHKoZIzj0CAQYI",
            "KoZIzj0DAQcDQgAEaSdlBLYwfAZgkDBgMBNPkjFci+nfJ00K65NrnyAHLUZ415FH8teEpA9LuTdijuJDc22r386XbIms+gnI",
            "2c8JX6NKMEgwHQYDVR0OBBYEFKD4xx0T45zoa1ouSe/m4txf/A5BMA8GA1UdEwEB/wQFMAMBAf8wFgYDVR0RBA8wDYILZXhh",
            "bXBsZS5jb20wCgYIKoZIzj0EAwIDSAAwRQIhAOR7tGepLSZ2S7c/dwi60k61h1xe5On7VWhGsbOvdUAqAiA5ayrtBwCgYqRN",
            "4Adz4i+jQElINq4eN9Irqkanpyfaew=="
        ]
        .joined()
        let data = try #require(Data(base64Encoded: der))
        let certificate = try #require(SecCertificateCreateWithData(nil, data as CFData))
        var trust: SecTrust?
        let status = SecTrustCreateWithCertificates(certificate, SecPolicyCreateSSL(true, nil), &trust)
        #expect(status == errSecSuccess)
        return try #require(trust)
    }
    #endif
}

/// A `NetworkRequestContent` with a given URL, for testing how a `URLRequest` is built from it. Like
/// `WpNetworkRequest`, `perform` builds its request with `buildURLRequest`, so an address it can't make a `URL`
/// for fails before anything is sent.
private struct StubRequest: NetworkRequestContent {
    let stubURL: String

    init(url: String) {
        self.stubURL = url
    }

    func requestId() -> String { "1746-url-regression" }
    func method() -> RequestMethod { .get }
    func url() -> WpEndpointUrl { stubURL }
    func headerMap() -> WpNetworkHeaderMap { .empty }
    func encodeBody(into _: inout URLRequest) throws {}

    func perform(
        in session: URLSession,
        withAdditionalHeaders headers: [String: String],
        delegate _: URLSessionTaskDelegate?
    ) async throws -> (Data, URLResponse) {
        try await session.data(for: buildURLRequest(additionalHeaders: headers))
    }
}

#if !os(Linux)
// Only used by the watchOS-excluded tests above, so gated identically to avoid unused-type warnings.
#if !os(watchOS)
/// A `NetworkRequestContent` that issues its request through the executor's session, so the
/// session's own timeout produces the `URLError.timedOut` under test.
private struct TimingOutRequest: NetworkRequestContent {
    func requestId() -> String { "1491-timeout-regression" }
    func method() -> RequestMethod { .get }
    func url() -> WpEndpointUrl { "https://example.com/wp-json/" }
    func headerMap() -> WpNetworkHeaderMap { .empty }
    func encodeBody(into _: inout URLRequest) throws {}

    func perform(
        in session: URLSession,
        withAdditionalHeaders _: [String: String],
        delegate _: URLSessionTaskDelegate?
    ) async throws -> (Data, URLResponse) {
        var request = URLRequest(url: URL(string: url())!)
        // Belt-and-suspenders with `timeoutIntervalForRequest`: force a short per-request timeout.
        request.timeoutInterval = 0.3
        return try await session.data(for: request)
    }
}

/// A `URLProtocol` that accepts every request and then never responds, so the only way a task can
/// finish is by hitting its timeout — producing `URLError.timedOut` without touching the network.
private final class NeverRespondingURLProtocol: URLProtocol {
    override static func canInit(with request: URLRequest) -> Bool { true }
    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        // Intentionally never call the client.
    }
    override func stopLoading() {}
}

/// A `URLProtocol` that fails every request with the `URLError.Code` carried in a request header,
/// letting a test drive a specific OS error code through the real URLSession completion path
/// without depending on device state (cellular policy, roaming, an in-progress call) it can't set.
private final class FailingURLProtocol: URLProtocol {
    static let codeHeader = "X-Test-URLError-Code"

    override static func canInit(with request: URLRequest) -> Bool { true }
    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let rawCode = request.value(forHTTPHeaderField: Self.codeHeader).flatMap { Int($0) }
        let code = rawCode.map { URLError.Code(rawValue: $0) } ?? .unknown
        client?.urlProtocol(self, didFailWithError: URLError(code))
    }
    override func stopLoading() {}
}

/// A `NetworkRequestContent` that issues its request through the executor's session, tagging it with
/// the `URLError.Code` for `FailingURLProtocol` to fail with.
private struct FailingRequest: NetworkRequestContent {
    let code: URLError.Code

    func requestId() -> String { "1501-device-offline-regression" }
    func method() -> RequestMethod { .get }
    func url() -> WpEndpointUrl { "https://example.com/wp-json/" }
    func headerMap() -> WpNetworkHeaderMap { .empty }
    func encodeBody(into _: inout URLRequest) throws {}

    func perform(
        in session: URLSession,
        withAdditionalHeaders _: [String: String],
        delegate _: URLSessionTaskDelegate?
    ) async throws -> (Data, URLResponse) {
        var request = URLRequest(url: URL(string: url())!)
        request.setValue(String(code.rawValue), forHTTPHeaderField: FailingURLProtocol.codeHeader)
        return try await session.data(for: request)
    }
}

/// A `URLProtocol` for a site at `www.example.test` that `example.test` redirects to. Its homepage
/// advertises the REST API with a relative `Link` header.
private final class RedirectingURLProtocol: URLProtocol {
    static let apiRoot = """
        {
          "name": "Site", "description": "", "gmt_offset": 0, "timezone_string": "",
          "url": "https://www.example.test", "home": "https://www.example.test",
          "namespaces": ["wp/v2"], "routes": {},
          "authentication": {
            "application-passwords": {
              "endpoints": {"authorization": "https://www.example.test/wp-admin/authorize-application.php"}
            }
          }
        }
        """

    /// The headers and body each URL on `www.example.test` answers with. Any other URL gets a 404.
    static let routes: [String: (headers: [String: String], body: String)] = [
        "https://www.example.test/": (["Link": #"</wp-json/>; rel="https://api.w.org/""#], "<html></html>"),
        "https://www.example.test/wp-json/": (["Content-Type": "application/json"], apiRoot)
    ]

    override static func canInit(with request: URLRequest) -> Bool { true }
    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        guard let url = request.url,
            var components = URLComponents(url: url, resolvingAgainstBaseURL: false)
        else { return }

        if components.host == "example.test" {
            components.host = "www.example.test"
            let destination = components.url!
            let redirect = HTTPURLResponse(
                url: url,
                statusCode: 301,
                httpVersion: "HTTP/1.1",
                headerFields: ["Location": destination.absoluteString]
            )!
            client?.urlProtocol(self, wasRedirectedTo: URLRequest(url: destination), redirectResponse: redirect)
            client?.urlProtocolDidFinishLoading(self)
            return
        }

        let route = Self.routes[url.absoluteString]
        let response = HTTPURLResponse(
            url: url,
            statusCode: route == nil ? 404 : 200,
            httpVersion: "HTTP/1.1",
            headerFields: route?.headers
        )!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data((route?.body ?? "").utf8))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}
#endif // !os(watchOS)
#endif
