import Foundation
import WordPressAPIInternal

extension ImageClient {
    /// Downloads `imageURL`, resized to `options` where the server can resize it.
    ///
    /// Pass `site` when the caller knows which kind of site the image belongs to. When it's `nil`,
    /// the client works it out and remembers the answer.
    ///
    /// Cancelling the calling task cancels the download, unless another caller is waiting for it
    /// too, and throws `CancellationError`. Use this instead of `fetch(imageUrl:options:site:)`,
    /// which can't be cancelled.
    public func fetch(_ imageURL: URL, options: PhotonOptions, site: ImageSite? = nil) async throws -> ImageData {
        let cancellation = ImageFetchCancellation()
        do {
            return try await withTaskCancellationHandler {
                try await fetchCancellable(
                    imageUrl: imageURL.absoluteString,
                    options: options,
                    site: site,
                    cancellation: cancellation
                )
            } onCancel: {
                cancellation.cancel()
            }
        } catch ImageError.Cancelled {
            // UniFFI's Swift bindings don't pass task cancellation to Rust, so the Rust error is
            // turned into the one Swift callers expect.
            throw CancellationError()
        }
    }
}
