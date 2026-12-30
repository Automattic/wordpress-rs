import Foundation
import WordPressAPIInternal

#if os(Linux)
import FoundationNetworking
#endif

extension JetpackConnectionClient {
    public convenience init(
        apiRootUrl: ParsedUrl,
        urlSession: URLSession,
        authentication: WpAuthentication,
        languageProvider: WpLanguageProvider,
        middlewarePipeline: MiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil
    ) {
        self.init(
            apiRootUrl: apiRootUrl,
            delegate: .init(
                authProvider: .staticWithAuth(auth: authentication),
                requestExecutor: WpRequestExecutor(urlSession: urlSession),
                middlewarePipeline: middlewarePipeline,
                appNotifier: appNotifier ?? EmptyAppNotifier(),
                languageProvider: languageProvider
            )
        )
    }
}
