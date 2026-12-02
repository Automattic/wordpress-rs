import Foundation
import WordPressAPIInternal

extension URL {
    /// This image resized by Photon, WordPress.com's image CDN, or this URL unchanged when Photon can't resize it.
    ///
    /// Sizes are in pixels, so multiply points by the display scale first. `quality` is 1–100 and defaults to 80.
    public func photonURL(size: PhotonSize, quality: UInt8? = nil) -> URL {
        let options = PhotonOptions(size: size, quality: quality)
        return URL(string: photonUrl(imageUrl: absoluteString, options: options)) ?? self
    }

    /// Whether this URL's host is a Photon server, such as `i0.wp.com`.
    public var isPhotonURL: Bool {
        isPhotonUrl(url: absoluteString)
    }

    /// Whether this URL is a WordPress.com site screenshot (mShots), which sizes itself.
    public var isMshotsURL: Bool {
        isMshotsUrl(url: absoluteString)
    }
}
