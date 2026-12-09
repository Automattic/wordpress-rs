import Foundation
import WordPressAPIInternal

extension ReaderPageView {
    /// The request that counts this view in its site's stats, or `nil` if `siteId` or `postId` isn't a positive
    /// ID, `siteUrl` has no host, or `userAgent` isn't one that's counted. Send it with the app's request executor.
    ///
    /// Don't build a view for a post whose `isFeedItem` is `true`: RSS posts have no stats, but an RSS post can come
    /// with a site ID and a post ID, and a request is still built.
    public var request: WpNetworkRequest? {
        readerPageViewRequest(view: self)
    }

    /// Whether a site's stats count a view sent with this `User-Agent`: it isn't blank, it's a valid header value,
    /// and it doesn't contain `wordpress`.
    public static func userAgentCounts(_ userAgent: String) -> Bool {
        readerPageViewUserAgentCounts(userAgent: userAgent)
    }
}
