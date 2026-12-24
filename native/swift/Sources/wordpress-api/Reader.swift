import Foundation
import WordPressAPIInternal

extension ReaderPost {
    /// The summary to show on the post's card: plain text on one line, 500 characters at most, or `nil` when the
    /// post has no text to summarize.
    public var summary: String? {
        readerPostSummary(post: self)
    }

    /// How many minutes the post takes to read, rounded up, or `nil` when it has no words to read.
    public var readingTimeMinutes: UInt32? {
        readerPostReadingTimeMinutes(post: self)
    }

    /// Which layout the post gets in a stream.
    public var cardType: ReaderPostCardType {
        readerPostCardType(post: self)
    }

    /// The images to show when `cardType` is `.gallery`, out of the post's content: 10 at most.
    public var galleryImageUrls: [String] {
        content.map { readerPostGalleryImageUrls(content: $0) } ?? []
    }

    /// The addresses of the images in the post's content, once each, to store so the post can be read with no
    /// connection.
    public var contentImageUrls: [String] {
        content.map { readerPostContentImageUrls(content: $0) } ?? []
    }

    /// The post's content with each image in `stored`, which maps an address from `contentImageUrls` to where its
    /// copy is, pointing at that copy. `nil` when the post has no content.
    public func contentWithStoredImages(_ stored: [String: String]) -> String? {
        content.map { readerPostContentWithStoredImages(content: $0, stored: stored) }
    }
}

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
