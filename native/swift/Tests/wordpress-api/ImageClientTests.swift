// `URLProtocol` stubs only intercept reliably on macOS and iOS. Elsewhere a request can reach the
// real server.
#if os(macOS) || os(iOS)
import Foundation
import Testing
import WordPressAPI

/// Runs `ImageClient` through the real `URLSession` request executor. `StubImageServer` answers
/// every request, so nothing reaches the network.
@Suite(.serialized)
final class ImageClientTests {

    private static let token = "test-token"
    private static let jpeg = Data([0xFF, 0xD8, 0xFF, 0xE0, 0, 1, 2, 3])
    private static let width400 = PhotonOptions(size: .width(width: 400), quality: nil)

    /// Each test gets its own cache, so one test's downloads never answer another's.
    private let folder = FileManager.default.temporaryDirectory.appendingPathComponent("images-\(UUID().uuidString)")
    private lazy var cache = ImageDiskCache(directory: folder.path, maxSize: .megabytes(1))

    deinit {
        try? FileManager.default.removeItem(at: folder)
    }

    private func apiClient(answering respond: @escaping @Sendable (URLRequest) -> StubbedResponse) -> WPComApiClient {
        StubImageServer.reset(respond)
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [StubImageServer.self]
        return WPComApiClient(
            urlSession: URLSession(configuration: configuration),
            authentication: .bearer(token: Self.token),
            imageCache: cache
        )
    }

    private func images(
        format: PhotonFormat = .jpeg,
        answering respond: @escaping @Sendable (URLRequest) -> StubbedResponse
    ) -> ImageClient {
        apiClient(answering: respond).images(format: format)
    }

    @Test
    func aCachedImageIsLoadedWithoutARequestUntilTheCacheIsCleared() async throws {
        let client = images { _ in .image(Self.jpeg, contentType: "image/jpeg") }
        let url = try #require(URL(string: "https://example.com/a.jpg"))

        let downloaded = try await client.fetch(url, options: Self.width400)
        let cached = try await client.fetch(url, options: Self.width400)
        #expect(cached == downloaded)
        #expect(cached.fileURL.path.hasPrefix(folder.path))
        #expect(StubImageServer.requests.count == 1)

        try await cache.clear()
        #expect(try await cache.sizeInBytes() == 0)
        _ = try await client.fetch(url, options: Self.width400)
        #expect(StubImageServer.requests.count == 2)
    }

    @Test
    func clearingASiteDeletesTheImagesFetchedForIt() async throws {
        let wpcom = apiClient { _ in .image(Self.jpeg, contentType: "image/jpeg") }
        let url = try #require(URL(string: "https://example.com/a.jpg"))
        let site = SiteInfo.wordPressCom(siteId: 1)

        _ = try await wpcom.imagesFor(site: site).fetch(url, options: Self.width400)
        _ = try await wpcom.images().fetch(url, options: Self.width400)
        try await cache.clearSite(site: site)
        _ = try await wpcom.images().fetch(url, options: Self.width400)
        _ = try await wpcom.imagesFor(site: site).fetch(url, options: Self.width400)

        // The image without a site stayed cached; the site's copy was downloaded again.
        #expect(StubImageServer.requests.count == 3)
    }

    @Test
    func webPIsAskedForWhenTheClientIsForWebP() async throws {
        let client = images(format: .webp) { _ in .image(Self.jpeg, contentType: "image/webp") }

        _ = try await client.fetch(URL(string: "https://example.com/a.jpg")!, options: Self.width400)

        #expect(StubImageServer.requests.first?.value(forHTTPHeaderField: "Accept") == "image/webp,image/*")
    }

    @Test
    func aPublicImageLoadsThroughPhotonWithoutTheToken() async throws {
        let client = images { _ in .image(Self.jpeg, contentType: "image/jpeg") }

        let image = try await client.fetch(
            URL(string: "https://example.com/a.jpg")!,
            options: Self.width400
        )

        #expect(try Data(contentsOf: image.fileURL) == Self.jpeg)
        #expect(image.format == .jpeg)
        let requests = StubImageServer.requests
        #expect(requests.count == 1)
        #expect(
            requests.first?.url?.absoluteString
                == "https://i0.wp.com/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1"
        )
        #expect(requests.first?.value(forHTTPHeaderField: "Accept") == "image/*")
        #expect(requests.first?.value(forHTTPHeaderField: "Authorization") == nil)
    }

    @Test
    func aWordPressComImageIsSentTheToken() async throws {
        let client = images { _ in .image(Self.jpeg, contentType: "image/jpeg") }

        _ = try await client.fetch(
            URL(string: "https://site.wordpress.com/wp-content/uploads/a.jpg")!,
            options: Self.width400
        )

        let requests = StubImageServer.requests
        #expect(requests.map { $0.url?.host } == ["site.wordpress.com"])
        #expect(requests.first?.value(forHTTPHeaderField: "Authorization") == "Bearer \(Self.token)")
    }

    @Test
    func theTokenIsSentAgainWhenARedirectDropsIt() async throws {
        let client = images { request in
            if request.url?.host == "site.wordpress.com" {
                return .redirect(location: "https://other.wordpress.com/wp-content/uploads/b.jpg")
            }
            if request.value(forHTTPHeaderField: "Authorization") == nil {
                return .status(403)
            }
            return .image(Self.jpeg, contentType: "image/jpeg")
        }

        let image = try await client.fetch(
            URL(string: "https://site.wordpress.com/wp-content/uploads/a.jpg")!,
            options: Self.width400
        )

        #expect(try Data(contentsOf: image.fileURL) == Self.jpeg)
        let requests = StubImageServer.requests.map {
            HostAndToken(host: $0.url?.host, authorization: $0.value(forHTTPHeaderField: "Authorization"))
        }
        #expect(
            requests == [
                HostAndToken(host: "site.wordpress.com", authorization: "Bearer \(Self.token)"),
                HostAndToken(host: "other.wordpress.com", authorization: nil),
                HostAndToken(host: "other.wordpress.com", authorization: "Bearer \(Self.token)")
            ]
        )
    }

    @Test
    func anMShotsScreenshotIsAskedForAgainUntilThePlaceholderIsReplaced() async throws {
        let screenshotRequests = Counter()
        let client = images { request in
            if request.url?.path == "/mshots/v1/default" {
                return .image(Data("GIF89a".utf8), contentType: "image/gif")
            }
            if screenshotRequests.increment() == 1 {
                return .redirect(location: "https://s0.wp.com/mshots/v1/default", status: 307)
            }
            return .image(Self.jpeg, contentType: "image/jpeg")
        }

        let image = try await client.fetch(
            URL(string: "https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com")!,
            options: Self.width400
        )

        #expect(try Data(contentsOf: image.fileURL) == Self.jpeg)
        #expect(screenshotRequests.value == 2)
    }

    @Test
    func aStatusOtherThan2xxIsAnUnexpectedStatus() async throws {
        let client = images { _ in .status(404) }

        await #expect {
            _ = try await client.fetch(
                URL(string: "https://example.com/a.jpg")!,
                options: Self.width400
            )
        } throws: { error in
            guard case .UnexpectedStatus(let statusCode) = error as? ImageError else { return false }
            return statusCode == 404
        }
    }

    @Test
    func anOfflineDeviceIsAFailedRequest() async throws {
        let client = images { _ in .offline }

        await #expect {
            _ = try await client.fetch(
                URL(string: "https://example.com/a.jpg")!,
                options: Self.width400
            )
        } throws: { error in
            guard
                case .RequestFailed(let failure) = error as? ImageError,
                case .RequestExecutionFailed(_, _, let reason, _, _) = failure,
                case .deviceIsOfflineError = reason
            else { return false }
            return true
        }
    }

    @Test
    func aCacheFolderThatCantBeWrittenFailsTheFetch() async throws {
        StubImageServer.reset { _ in .image(Self.jpeg, contentType: "image/jpeg") }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [StubImageServer.self]
        let client = WPComApiClient(
            urlSession: URLSession(configuration: configuration),
            authentication: .bearer(token: Self.token),
            imageCache: ImageDiskCache(directory: "/nonexistent-wordpress-rs-test/images", maxSize: .megabytes(1))
        )

        await #expect {
            _ = try await client.images().fetch(URL(string: "https://example.com/a.jpg")!, options: Self.width400)
        } throws: { error in
            guard
                case .RequestFailed(let failure) = error as? ImageError,
                case .DownloadFileUnwritable(let filePath) = failure
            else { return false }
            return filePath.hasPrefix("/nonexistent-wordpress-rs-test/images/partial/")
        }
    }

    @Test
    func cancellingTheCallerCancelsTheRequest() async throws {
        let client = images { _ in .hold }

        let fetch = Task {
            try await client.fetch(URL(string: "https://example.com/a.jpg")!, options: Self.width400)
        }
        try await waitUntil { StubImageServer.requests.count == 1 }
        fetch.cancel()

        try await waitUntil { StubImageServer.stoppedHeldRequests == 1 }
        guard case .failure(let error) = await fetch.result, error is CancellationError else {
            Issue.record("Expected the call to throw CancellationError")
            return
        }
    }

    /// Polls `condition` for up to five seconds.
    private func waitUntil(_ condition: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(5)
        while !condition() {
            guard Date() < deadline else {
                Issue.record("Timed out waiting for the condition")
                return
            }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }
}

private struct HostAndToken: Equatable {
    let host: String?
    let authorization: String?
}

private final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    var value: Int { lock.withLock { count } }

    func increment() -> Int {
        lock.withLock {
            count += 1
            return count
        }
    }
}

enum StubbedResponse {
    case image(Data, contentType: String)
    case status(Int)
    /// Redirects without the original request's headers, as `URLSession` does.
    case redirect(location: String, status: Int = 302)
    case offline
    /// Never answers, so the request stays in flight until it's cancelled.
    case hold
}

/// Answers every request from the responder set by `reset(_:)`, and records what it was sent.
final class StubImageServer: URLProtocol, @unchecked Sendable {
    private static let lock = NSLock()
    private nonisolated(unsafe) static var respond: @Sendable (URLRequest) -> StubbedResponse = { _ in .status(500) }
    private nonisolated(unsafe) static var recorded: [URLRequest] = []
    private nonisolated(unsafe) static var stoppedHeld = 0

    private var isHeld = false

    static func reset(_ respond: @escaping @Sendable (URLRequest) -> StubbedResponse) {
        lock.withLock {
            Self.respond = respond
            recorded = []
            stoppedHeld = 0
        }
    }

    static var requests: [URLRequest] { lock.withLock { recorded } }

    static var stoppedHeldRequests: Int { lock.withLock { stoppedHeld } }

    override static func canInit(with request: URLRequest) -> Bool { true }

    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let respond = Self.lock.withLock {
            Self.recorded.append(request)
            return Self.respond
        }
        guard let url = request.url else { return }

        switch respond(request) {
        case .image(let data, let contentType):
            finish(
                HTTPURLResponse(
                    url: url,
                    statusCode: 200,
                    httpVersion: "HTTP/1.1",
                    headerFields: ["Content-Type": contentType]
                ),
                data
            )
        case .status(let statusCode):
            finish(
                HTTPURLResponse(url: url, statusCode: statusCode, httpVersion: "HTTP/1.1", headerFields: nil),
                Data()
            )
        case .redirect(let location, let statusCode):
            let response = HTTPURLResponse(
                url: url,
                statusCode: statusCode,
                httpVersion: "HTTP/1.1",
                headerFields: ["Location": location]
            )
            guard let response, let destination = URL(string: location) else { return }
            client?.urlProtocol(self, wasRedirectedTo: URLRequest(url: destination), redirectResponse: response)
        case .offline:
            client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
        case .hold:
            isHeld = true
        }
    }

    override func stopLoading() {
        if isHeld {
            Self.lock.withLock { Self.stoppedHeld += 1 }
        }
    }

    private func finish(_ response: HTTPURLResponse?, _ data: Data) {
        guard let response else { return }
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }
}
#endif
