import Foundation
import WordPressAPIInternal

extension ReaderPageView {
    /// The request that counts this view in its site's stats, or `nil` if `siteUrl` has no host or `userAgent` is
    /// one a view isn't counted with. Send it with the app's request executor.
    public var request: WpNetworkRequest? {
        readerPageViewRequest(view: self)
    }

    /// Whether a site's stats count a view sent with this `User-Agent`: it isn't blank, it can be sent as a header,
    /// and it doesn't have `wordpress` in it.
    public static func userAgentCounts(_ userAgent: String) -> Bool {
        readerPageViewUserAgentCounts(userAgent: userAgent)
    }
}
