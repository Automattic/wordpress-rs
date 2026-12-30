import Foundation
import WordPressApiCache
@preconcurrency import WordPressAPIInternal

#if os(Linux)
import FoundationNetworking
#endif

#if canImport(Combine)
import Combine
#endif

public final class WordPressAPI: Sendable {

    enum Errors: Error {
        case unableToParseResponse
    }

    private let siteInfo: SiteInfo
    private let urlSession: URLSession

    let requestExecutor: SafeRequestExecutor
    private let apiClientDelegate: WpApiClientDelegate
    package let requestBuilder: UniffiWpApiClient

    public convenience init(
        urlSession: URLSession,
        notifyingDelegate: URLSessionTaskDelegate? = nil,
        siteInfo: SiteInfo,
        authentication: WpAuthentication,
        languageProvider: WpLanguageProvider,
        middlewarePipeline: MiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil
    ) {
        self.init(
            siteInfo: siteInfo,
            authenticationProvider: .staticWithAuth(auth: authentication),
            languageProvider: languageProvider,
            executor: WpRequestExecutor(urlSession: urlSession, notifyingDelegate: notifyingDelegate),
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier
        )
    }

    public convenience init(
        urlSession: URLSession,
        siteInfo: SiteInfo,
        authenticationProvider: WpAuthenticationProvider,
        languageProvider: WpLanguageProvider,
        middlewarePipeline: MiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil
    ) {
        self.init(
            siteInfo: siteInfo,
            authenticationProvider: authenticationProvider,
            languageProvider: languageProvider,
            executor: WpRequestExecutor(urlSession: urlSession),
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier
        )
    }

    public convenience init(
        urlSession: URLSession,
        notifyingDelegate: URLSessionTaskDelegate? = nil,
        siteInfo: SiteInfo,
        authenticationProvider: WpAuthenticationProvider,
        languageProvider: WpLanguageProvider,
        middlewarePipeline: MiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil
    ) {
        self.init(
            siteInfo: siteInfo,
            authenticationProvider: authenticationProvider,
            languageProvider: languageProvider,
            executor: WpRequestExecutor(urlSession: urlSession, notifyingDelegate: notifyingDelegate),
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier
        )
    }

    public convenience init(
        urlSession: URLSession,
        notifyingDelegate: URLSessionTaskDelegate? = nil,
        siteUrl: ParsedUrl,
        apiRootUrl: ParsedUrl,
        username: String,
        password: String,
        languageProvider: WpLanguageProvider,
        middlewarePipeline: MiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil
    ) {
        let siteInfo = SiteInfo.selfHosted(siteUrl: siteUrl, apiRoot: apiRootUrl)
        let executor = WpRequestExecutor(urlSession: urlSession, notifyingDelegate: notifyingDelegate)
        let provider = CookiesNonceAuthenticationProvider.withSiteUrl(
            url: siteUrl.url(),
            username: username,
            password: password,
            requestExecutor: executor
        )
        self.init(
            siteInfo: siteInfo,
            authenticationProvider: .dynamic(dynamicAuthenticationProvider: provider),
            languageProvider: languageProvider,
            executor: executor,
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier
        )
    }

    public convenience init(
        urlSession: URLSession,
        notifyingDelegate: URLSessionTaskDelegate? = nil,
        details: AutoDiscoveryAttemptSuccess,
        username: String,
        password: String,
        languageProvider: WpLanguageProvider,
        middlewarePipeline: MiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil
    ) {
        let siteInfo = SiteInfo.selfHosted(
            siteUrl: details.parsedSiteUrl,
            apiRoot: details.apiRootUrl
        )
        let executor = WpRequestExecutor(urlSession: urlSession, notifyingDelegate: notifyingDelegate)
        let provider = CookiesNonceAuthenticationProvider(
            username: username,
            password: password,
            details: details,
            requestExecutor: executor
        )
        self.init(
            siteInfo: siteInfo,
            authenticationProvider: .dynamic(dynamicAuthenticationProvider: provider),
            languageProvider: languageProvider,
            executor: executor,
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier
        )
    }

    init(
        urlSession: URLSession = .shared,
        siteInfo: SiteInfo,
        authenticationProvider: WpAuthenticationProvider,
        languageProvider: WpLanguageProvider,
        executor: SafeRequestExecutor,
        middlewarePipeline: MiddlewarePipeline,
        appNotifier: WpAppNotifier?
    ) {
        self.urlSession = urlSession
        self.siteInfo = siteInfo
        self.apiClientDelegate = WpApiClientDelegate(
            authProvider: authenticationProvider,
            requestExecutor: executor,
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier ?? EmptyAppNotifier(),
            languageProvider: languageProvider
        )
        self.requestBuilder = UniffiWpApiClient(
            apiUrlResolver: siteInfo.apiUrlResolver(),
            delegate: self.apiClientDelegate
        )
        self.requestExecutor = executor
    }

    public func createService(cache: WordPressApiCache) throws -> WpService {
        try WpService(siteInfo: siteInfo, delegate: apiClientDelegate, cache: cache.cache)
    }

    public var users: UsersRequestExecutor {
        self.requestBuilder.users()
    }

    public var plugins: PluginsRequestExecutor {
        self.requestBuilder.plugins()
    }

    public var apiRoot: ApiRootRequestExecutor {
        self.requestBuilder.apiRoot()
    }

    public var applicationPasswords: ApplicationPasswordsRequestExecutor {
        self.requestBuilder.applicationPasswords()
    }

    public var siteHealthTests: WpSiteHealthTestsRequestExecutor {
        self.requestBuilder.wpSiteHealthTests()
    }

    public var postTypes: PostTypesRequestExecutor {
        self.requestBuilder.postTypes()
    }

    public var posts: PostsRequestExecutor {
        self.requestBuilder.posts()
    }

    public var postStatuses: PostStatusesRequestExecutor {
        self.requestBuilder.postStatuses()
    }

    public var revisions: RevisionsRequestExecutor {
        self.requestBuilder.postRevisions()
    }

    public var comments: CommentsRequestExecutor {
        self.requestBuilder.comments()
    }

    public var media: MediaRequestExecutor {
        self.requestBuilder.media()
    }

    public var siteSettings: SiteSettingsRequestExecutor {
        self.requestBuilder.siteSettings()
    }

    public var taxonomies: TaxonomiesRequestExecutor {
        self.requestBuilder.taxonomies()
    }

    public var terms: TermsRequestExecutor {
        self.requestBuilder.terms()
    }

    public var themes: ThemesRequestExecutor {
        self.requestBuilder.themes()
    }

    public var blockEditor: WpBlockEditorRequestExecutor {
        self.requestBuilder.wpBlockEditor()
    }

    public var navigations: NavigationRequestExecutor {
        self.requestBuilder.navigations()
    }

    public var navMenus: NavMenusRequestExecutor {
        self.requestBuilder.navMenus()
    }

    public var navMenuItems: NavMenuItemsRequestExecutor {
        self.requestBuilder.navMenuItems()
    }

    public var navMenuAutosaves: NavMenuItemAutosavesRequestExecutor {
        self.requestBuilder.navMenuItemAutosaves()
    }

    public var menuLocations: MenuLocationsRequestExecutor {
        self.requestBuilder.menuLocations()
    }

    #if PROGRESS_REPORTING_ENABLED
    /// Track the progress of the given HTTP API calls in the `apiCall` closure.
    ///
    /// Note: pass the `RequestContext` parameter in `apiCall` to one and only one HTTP API call.
    public func fulfill<R: Sendable>(
        progress: Progress,
        withApiCall apiCall: sending @escaping (RequestContext) async throws -> R
    ) async throws -> R {
        try await requestExecutor.fulfill(progress: progress, withApiCall: apiCall)
    }

    public func uploadMedia(
        params: MediaCreateParams,
        fulfilling progress: Progress
    ) async throws -> MediaRequestCreateResponse {
        try progress.setTotalUnitCountToFileSizeIfUnset(filePath: params.filePath)
        return try await fulfill(progress: progress) { [media] in
            try await media.createCancellation(params: params, context: $0)
        }
    }
    #endif

    enum ParseError: Error {
        case invalidUrl
        case invalidHtml
    }
}

#if PROGRESS_REPORTING_ENABLED

extension Progress {
    /// Defaults an unset total (0) to the byte size of the file at `filePath`.
    ///
    /// Media upload callers otherwise have to stat the file themselves just to satisfy
    /// `fulfill`'s requirement that the total be greater than zero. A missing or unreadable
    /// file throws rather than leaving the total unset, so the failure surfaces here instead
    /// of as a confusing zero-total upload.
    func setTotalUnitCountToFileSizeIfUnset(filePath: String) throws {
        guard totalUnitCount == 0 else { return }
        let attributes = try FileManager.default.attributesOfItem(atPath: filePath)
        let size = (attributes[.size] as? NSNumber)?.int64Value ?? 0
        // A zero-byte file (or an unreadable size) would leave the total at 0 and trip
        // `fulfill`'s precondition. Use 1 as a placeholder so the request proceeds and the
        // caller gets the server's "file is empty" error instead of a crash.
        totalUnitCount = max(size, 1)
    }
}

extension SafeRequestExecutor {
    func fulfill<R: Sendable>(
        progress: Progress,
        withApiCall apiCall: sending @escaping (RequestContext) async throws -> R
    ) async throws -> R {
        precondition(progress.completedUnitCount == 0 && progress.totalUnitCount > 0)
        precondition(progress.cancellationHandler == nil)

        let context = RequestContext()

        let uploadTask = Task {
            try await withTaskCancellationHandler {
                try await apiCall(context)
            } onCancel: {
                cancel(context: context)
            }
        }

        let progressObserver = Task {
            for await task in progresses(for: context).values {
                // For one single request call, the Rust layer should send HTTP requests sequentially.
                // For example, the retry mechanism in the Rust layer only send the retry call when the initial
                // call fails.
                //
                // Since we can't know how many HTTP requests will be sent, the best we can do is make the `progress`
                // starts from zero to complete for each HTTP request.
                progress.completedUnitCount = 0
                progress.addChild(task, withPendingUnitCount: progress.totalUnitCount)
            }
        }

        progress.cancellationHandler = {
            uploadTask.cancel()
            progressObserver.cancel()
        }

        defer { progressObserver.cancel() }

        return try await withTaskCancellationHandler {
            try await uploadTask.value
        } onCancel: {
            progress.cancel()
        }
    }
}

#endif

public extension WpNetworkHeaderMap {
    func toFlatMap() -> [String: String] {
        self.toMap().mapValues { $0.joined(separator: ",") }
    }
}

public extension WpNetworkRequest {

    #if DEBUG
    /// Prints the request for debugging, leaving out what grants access to an account.
    ///
    /// - A header that carries a credential, such as `Authorization` or `Cookie`, is printed with `REDACTED` in
    ///   place of its value (see `redactHeaderValueForLog`).
    /// - The URL is printed without its user info, its fragment and its secret query values, such as `token`
    ///   (see `redactRequestUrlForLog`).
    /// - The body is printed as its size only, since a form body can carry a password or an OAuth client secret.
    func debugPrint() {
        let lines = DebugLogRedaction.requestLines(
            method: method().rawValue,
            url: redactRequestUrlForLog(url: self.url(), detail: .full),
            headers: self.headerMap().toMap(),
            body: self.bodyAsString()
        )
        for line in lines {
            print(line)
        }
    }
    #endif
}

extension Result {
    @inlinable public func tryMap<NewSuccess>(
        _ transform: (Success) throws -> NewSuccess
    ) -> Result<NewSuccess, any Error> {
        switch self {
        case .success(let success):
            do {
                return .success(try transform(success))
            } catch let err {
                return .failure(err)
            }

        case .failure(let error): return .failure(error)
        }
    }
}

extension HTTPURLResponse {

    var httpHeaders: [String: String] {
        allHeaderFields.reduce(into: [String: String]()) {
            guard
                let key = $1.key as? String,
                let value = $1.value as? String
            else {
                return
            }

            $0.updateValue(value, forKey: key)
        }
    }
}

// Note: Everything below this line should be moved into the Rust layer
public extension WpAuthentication {
    init(username: String, password: String) {
        self = .authorizationHeader(token: "\(username):\(password)".data(using: .utf8)!.base64EncodedString())
    }
}

extension RequestMethod {
    var rawValue: String {
        switch self {
        case .get: "GET"
        case .post: "POST"
        case .put: "PUT"
        case .delete: "DELETE"
        case .head: "HEAD"
        }
    }
}

public extension ParsedUrl {
    static func from(url: URL) throws -> ParsedUrl {
        try parse(input: url.absoluteString)
    }
}
