import Foundation
import WordPressAPIInternal
import WordPressApiCache

#if os(Linux)
import FoundationNetworking
#endif

public final class WPComApiClient: Sendable {

    private let internalClient: WordPressAPIInternal.UniffiWpComApiClient
    private let delegate: WpApiClientDelegate

    private let imageClient: ImageClient

    /// The image cache clients use when the app doesn't pass one: up to 250 MB in the app's caches
    /// folder, shared by every client.
    public static let defaultImageCache = ImageDiskCache(
        directory: FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("wordpress-rs-images").path,
        maxSize: .megabytes(250)
    )

    public static func oauthConfiguration(
        clientId: UInt64,
        clientSecret: String,
        redirectUri: String,
        scope: [WpComOauthScope]
    ) -> OAuth2Configuration {
        wordpressComOauth2Configuration(
            clientId: clientId,
            clientSecret: clientSecret,
            redirectUri: redirectUri,
            scope: scope
        )
    }

    /// `imageCache` keeps the images `images(format:)` downloads. Share one cache between every client in
    /// the app: each account's images are kept apart. Call its `clearSite(site:)` when a site is
    /// removed, and `images().clearCache()` when the account signs out. When it's `nil`, the client
    /// uses `defaultImageCache`.
    public init(delegate: WpApiClientDelegate, imageCache: ImageDiskCache? = nil) {
        self.delegate = delegate // We need to retain this ourselves because it's passed to a Rust object
        self.internalClient = UniffiWpComApiClient(delegate: delegate)
        self.imageClient = ImageClient(delegate: delegate, diskCache: imageCache ?? Self.defaultImageCache)
    }

    /// Returns a client for remote images that belong to no site, such as avatars, resized where
    /// the server can resize them. Use `imagesFor(site:kind:format:)` for a site's images.
    ///
    /// Photon sends images in `format`. Ask for `.webp` only where the image view can animate
    /// WebP, because animated GIFs arrive as animated WebP.
    ///
    /// The client sends this client's token only to WordPress.com, and only when the token is a
    /// WordPress.com account's. It keeps downloaded images in the `imageCache` passed to the
    /// initializer, or in `defaultImageCache`. Every client returned here shares downloads and
    /// what it has learned about sites, so getting one is cheap.
    public func images(format: PhotonFormat = .jpeg) -> ImageClient {
        imageClient.withFormat(format: format)
    }

    /// Returns a client for the images shown for `site`, keeping them in the image cache under
    /// that site so its `clearSite(site:)` deletes them. Pass `kind` when the app knows which kind
    /// of site it is, such as a private Atomic site; otherwise the client works it out. `format`
    /// is as for `images(format:)`.
    public func imagesFor(site: SiteInfo, kind: ImageSite? = nil, format: PhotonFormat = .jpeg) -> SiteImageClient {
        images(format: format).forSite(site: site, kind: kind)
    }

    public convenience init(
        urlSession: URLSession = .shared,
        authenticationProvider: WpAuthenticationProvider,
        middlewarePipeline: WpApiMiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil,
        notifyingDelegate: URLSessionTaskDelegate? = nil,
        imageCache: ImageDiskCache? = nil
    ) {

        let delegate = WpApiClientDelegate(
            authProvider: authenticationProvider,
            requestExecutor: WpRequestExecutor(urlSession: urlSession, notifyingDelegate: notifyingDelegate),
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier ?? EmptyAppNotifier()
        )

        self.init(delegate: delegate, imageCache: imageCache)
    }

    public convenience init(
        urlSession: URLSession = .shared,
        authentication: WpAuthentication,
        middlewarePipeline: WpApiMiddlewarePipeline = .default,
        appNotifier: WpAppNotifier? = nil,
        notifyingDelegate: URLSessionTaskDelegate? = nil,
        imageCache: ImageDiskCache? = nil
    ) {
        self.init(
            urlSession: urlSession,
            authenticationProvider: .staticWithAuth(auth: authentication),
            middlewarePipeline: middlewarePipeline,
            appNotifier: appNotifier,
            notifyingDelegate: notifyingDelegate,
            imageCache: imageCache
        )
    }

    // swiftlint:disable:next identifier_name
    public var me: MeRequestExecutor {
        internalClient.me()
    }

    public var languages: LanguagesRequestExecutor {
        internalClient.languages()
    }

    public var oauth2: Oauth2RequestExecutor {
        internalClient.oauth2()
    }

    public var jetpackConnection: JetpackConnectionRequestExecutor {
        internalClient.jetpackConnection()
    }

    public var sites: SitesRequestExecutor {
        internalClient.sites()
    }

    public var subscribers: SubscribersRequestExecutor {
        internalClient.subscribers()
    }

    /// The Reader streams: Following, and a site's or a feed's posts.
    public var readerPosts: ReaderPostsRequestExecutor {
        internalClient.readerPosts()
    }

    public var readerSaved: ReaderSavedRequestExecutor {
        internalClient.readerSaved()
    }

    /// The users who liked a post or a comment, and liking and unliking one.
    public var readerLikes: ReaderLikesRequestExecutor {
        internalClient.readerLikes()
    }

    /// Creates the account's saved Reader posts service. Prefer it over `readerSaved` for anything a
    /// user sees: a save or unsave shows straight away and survives a relaunch, and one the server
    /// hasn't got yet is sent by a later call.
    ///
    /// What it knows is kept in `cache` under `userID`. The cache's migrations must have run. Call
    /// `sync()` at launch, when the app comes to the foreground, and when the device comes back
    /// online. Call `WordPressApiCache.removeWordpressComAccount(userId:)` on sign-out to delete it.
    ///
    /// Create one per account and share it: it sends one request at a time, and a second instance
    /// would send alongside it.
    public func makeReaderSavedService(
        source: ReaderSavedSource,
        cache: WordPressApiCache,
        userID: WpComUserId
    ) throws -> ReaderSavedService {
        try ReaderSavedService(delegate: delegate, source: source, cache: cache.cache, userId: userID)
    }

    public var supportBots: SupportBotsRequestExecutor {
        internalClient.supportBots()
    }

    public var supportEligibility: SupportEligibilityRequestExecutor {
        internalClient.supportEligibility()
    }

    public var supportTickets: SupportTicketsRequestExecutor {
        internalClient.supportTickets()
    }

    public var unifiedConversations: UnifiedConversationsRequestExecutor {
        internalClient.unifiedConversations()
    }

    public var statsVisits: StatsVisitsRequestExecutor {
        internalClient.statsVisits()
    }

    public var publicize: PublicizeRequestExecutor {
        internalClient.publicize()
    }

    public var meConnections: MeConnectionsRequestExecutor {
        internalClient.meConnections()
    }
}
