import Foundation
import WordPressAPIInternal

extension ReaderPageView {
    /// The request that counts this view in its site's stats, or `nil` if `siteId` or `postId` isn't a positive
    /// ID, `siteUrl` has no host, or `userAgent` isn't one that's counted. Send it with the app's request executor.
    public var request: WpNetworkRequest? {
        readerPageViewRequest(view: self)
    }

    /// Whether a site's stats count a view sent with this `User-Agent`: it isn't blank, it's a valid header value,
    /// and it doesn't contain `wordpress`.
    public static func userAgentCounts(_ userAgent: String) -> Bool {
        readerPageViewUserAgentCounts(userAgent: userAgent)
    }
}
