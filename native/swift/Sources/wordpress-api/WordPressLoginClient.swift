import Foundation
import WordPressAPIInternal

#if os(Linux)
import FoundationNetworking
#endif

public final class WordPressLoginClient: @unchecked Sendable {

    private let requestExecutor: SafeRequestExecutor
    private let client: UniffiWpLoginClient
    private let middleware: MiddlewarePipeline

    public convenience init(
        urlSession: URLSession,
        middleware: MiddlewarePipeline = .default
    ) {
        precondition(urlSession.configuration.httpCookieStorage != nil)
        precondition(urlSession.configuration.httpShouldSetCookies == true)
        precondition(urlSession.configuration.httpCookieAcceptPolicy != .never)

        self.init(requestExecutor: WpRequestExecutor(urlSession: urlSession), middleware: middleware)
    }

    init(
        requestExecutor: SafeRequestExecutor,
        middleware: MiddlewarePipeline = .default
    ) {
        self.requestExecutor = requestExecutor
        self.middleware = middleware
        self.client = UniffiWpLoginClient(requestExecutor: requestExecutor, middlewarePipeline: middleware)
    }

    /// Uses the proposed site URL to scan the website and return login related information about the site.
    ///
    public func details(
        ofSite proposedSiteUrl: String
    ) async throws -> AutoDiscoveryAttemptSuccess {
        let context = RequestContext()
        return try await withTaskCancellationHandler {
            let result = try await client.apiDiscovery(siteUrl: proposedSiteUrl, context: context)

            // The API discovery process looks something like this:
            // 1. Send a few requests to find the potential API root, which is typically the `/wp-json` URL.
            // 2. Getting site details:
            //    a) Send requests to the API root found in step 1 to get details.
            //    b) If step 1 fails, send requests to a hard-coded `/wp-json` path to get details.
            //
            // When cancellation happens too early at step 1, the process continues and will most likely
            // find a successful result using the hard-coded `wp-json` URL.
            //
            // Here we manually check cancellation to make sure an error is returned when cancelled.
            try Task.checkCancellation()

            return result
        } onCancel: {
            requestExecutor.cancel(context: context)
        }
    }

    /// Convert the callback URL into a set of authentication credentials
    ///
    public func credentials(from callbackUrl: URL) throws -> WpApiApplicationPasswordDetails {
        try extractLoginDetailsFromUrl(url: callbackUrl.absoluteString)
    }

    /// Sends one authenticated request with an application password the site issued moments ago, to
    /// find out whether the site's server passes the `Authorization` header to WordPress.
    ///
    /// Call this only with freshly issued credentials, such as the result of ``credentials(from:)``.
    /// Some hosts answer a revoked or wrong password the same way as a blocked header, so the result
    /// is meaningless for any other credentials.
    ///
    /// - Throws: `VerifyIssuedApplicationPasswordError`.
    public func verifyIssuedApplicationPassword(
        _ credentials: WpApiApplicationPasswordDetails,
        apiRootUrl: ParsedUrl
    ) async throws {
        let context = RequestContext()
        try await withTaskCancellationHandler {
            try await client.verifyIssuedApplicationPassword(
                apiRootUrl: apiRootUrl,
                credentials: credentials,
                context: context
            )
        } onCancel: {
            requestExecutor.cancel(context: context)
        }
    }

    public func authenticateTemporarily(
        username: String,
        password: String,
        details: AutoDiscoveryAttemptSuccess,
        languageProvider: WpLanguageProvider
    ) async throws -> WordPressAPI {
        let nonceRetrieval = WpRestNonceRetrieval(details: details, requestExecutor: requestExecutor)
        let nonce = try await nonceRetrieval.getNonce(username: username, password: password)
        return WordPressAPI(
            siteInfo: .selfHosted(
                siteUrl: details.parsedSiteUrl,
                apiRoot: details.apiRootUrl
            ),
            authenticationProvider: .staticWithAuth(auth: .nonce(nonce: nonce)),
            languageProvider: languageProvider,
            executor: requestExecutor,
            middlewarePipeline: middleware,
            appNotifier: nil
        )
    }
}

extension DiscoveredAuthenticationMechanism {

    public func loginURL(for application: Application) -> URL? {
        switch self {
        case .applicationPasswords(let authenticationUrl):
            createApplicationPasswordAuthenticationUrl(
                loginUrl: authenticationUrl,
                appName: application.name,
                appId: application.id,
                successUrl: application.successCallbackUrl,
                rejectUrl: application.failureCallbackUrl
            )
            .asURL()
        default: nil
        }
    }

    public var applicationPasswordsUrl: ParsedUrl? {
        WordPressAPIInternal.applicationPasswordsUrl(authentication: self)
    }

    public var oauthEndpoints: OAuth2Endpoints? {
        switch self {
        case .oAuth2(endpoints: let endpoints): endpoints
        default: nil
        }
    }
}

public struct Application {
    let id: WpUuid
    let name: String

    let successCallbackUrl: String
    let failureCallbackUrl: String

    public init(id: WpUuid, name: String, successCallbackUrl: String, failureCallbackUrl: String) {
        self.id = id
        self.name = name
        self.successCallbackUrl = successCallbackUrl
        self.failureCallbackUrl = failureCallbackUrl
    }

    public init(id: WpUuid, name: String, callbackUrl: String) {
        self.id = id
        self.name = name
        self.successCallbackUrl = callbackUrl
        self.failureCallbackUrl = callbackUrl
    }
}
