import Foundation
import WordPressAPIInternal

extension ReaderLikesResponse {
    /// The parameters for the page after this one, where `params` asked for this one, or `nil` when this is the
    /// last page.
    public func nextPageParams(from params: ReaderLikesParams) -> ReaderLikesParams? {
        readerLikesNextPageParams(response: self, params: params)
    }
}

extension ReaderSubscriptionsResponse {
    /// The parameters for the page after this one, where `params` asked for this one, or `nil` when this is the
    /// last page. A short or empty page isn't the last.
    public func nextPageParams(from params: ReaderSubscriptionsParams) -> ReaderSubscriptionsParams? {
        readerSubscriptionsNextPageParams(response: self, params: params)
    }
}
