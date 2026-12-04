import Foundation
import WordPressAPIInternal

extension ImageClient {
    /// Downloads `imageURL`, resized to `options` where the server can resize it, for an image that
    /// belongs to no site, such as an avatar. Use `forSite(site:kind:)` for a site's images.
    ///
    /// Cancelling the calling task cancels the download, unless another caller is waiting for it
    /// too, and throws `CancellationError`. Use this instead of `fetch(imageUrl:options:)`, which
    /// can't be cancelled.
    public func fetch(_ imageURL: URL, options: PhotonOptions) async throws -> ImageData {
        try await cancellingWithTask { cancellation in
            try await fetchCancellable(imageUrl: imageURL.absoluteString, options: options, cancellation: cancellation)
        }
    }
}

extension SiteImageClient {
    /// Downloads `imageURL`, resized to `options` where the server can resize it.
    ///
    /// Cancelling the calling task cancels the download, unless another caller is waiting for it
    /// too, and throws `CancellationError`. Use this instead of `fetch(imageUrl:options:)`, which
    /// can't be cancelled.
    public func fetch(_ imageURL: URL, options: PhotonOptions) async throws -> ImageData {
        try await cancellingWithTask { cancellation in
            try await fetchCancellable(imageUrl: imageURL.absoluteString, options: options, cancellation: cancellation)
        }
    }
}

extension ImageData {
    /// The image file. See `path` for how long it stays there.
    public var fileURL: URL {
        URL(fileURLWithPath: path)
    }
}

/// Runs `fetch`, cancelling it through an `ImageFetchCancellation` when the calling task is
/// cancelled. UniFFI's Swift bindings don't pass task cancellation to Rust.
private func cancellingWithTask(
    _ fetch: (ImageFetchCancellation) async throws -> ImageData
) async throws -> ImageData {
    let cancellation = ImageFetchCancellation()
    do {
        return try await withTaskCancellationHandler {
            try await fetch(cancellation)
        } onCancel: {
            cancellation.cancel()
        }
    } catch ImageError.Cancelled {
        throw CancellationError()
    }
}
