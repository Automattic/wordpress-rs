package rs.wordpress.api.kotlin

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Interceptor
import uniffi.wp_api.ImageSite
import uniffi.wp_api.PhotonFormat
import uniffi.wp_api.RequestExecutor
import uniffi.wp_api.UniffiWpComApiClient
import uniffi.wp_api.WpApiClientDelegate
import uniffi.wp_api.WpApiException
import uniffi.wp_api.WpApiMiddlewarePipeline
import uniffi.wp_api.WpAppNotifier
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.WpComLanguageProvider
import uniffi.wp_mobile.ByteSize
import uniffi.wp_mobile.ImageClient
import uniffi.wp_mobile.ImageDiskCache
import uniffi.wp_mobile.SiteImageClient
import uniffi.wp_mobile.SiteInfo
import java.io.File

// Trailing params are all optional config with defaults; the count is benign here.
@Suppress("LongParameterList")
class WpComApiClient(
    authProvider: WpAuthenticationProvider,
    private val requestExecutor: RequestExecutor,
    private val appNotifier: WpAppNotifier = EmptyAppNotifier(),
    private val dispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val errorLogger: RequestErrorLogger? = null,
    /**
     * Supplies the language every request asks WordPress.com to localize its response to.
     * Leave it `null` to send no locale and let the server choose.
     */
    private val languageProvider: WpComLanguageProvider? = null,
    /**
     * Keeps the images [images] and [imagesFor] download. Share one cache between every client in the app: each
     * account's images are kept apart. Call its `clearSite` when a site is removed, and
     * `images().clearCache()` when the account signs out. When it's `null`, the client uses
     * [defaultImageCache].
     */
    private val imageCache: ImageDiskCache? = null
) {

    /**
     * Convenience constructor that accepts a list of OkHttp interceptors.
     * Uses [WpRequestExecutor] internally with the provided interceptors.
     */
    // Trailing params are all optional config with defaults; the count is benign here.
    @Suppress("LongParameterList")
    constructor(
        authProvider: WpAuthenticationProvider,
        interceptors: List<Interceptor>,
        networkAvailabilityProvider: NetworkAvailabilityProvider,
        appNotifier: WpAppNotifier = EmptyAppNotifier(),
        dispatcher: CoroutineDispatcher = Dispatchers.IO,
        errorLogger: RequestErrorLogger? = null,
        languageProvider: WpComLanguageProvider? = null,
        imageCache: ImageDiskCache? = null
    ) : this(
        authProvider,
        requestExecutor = WpRequestExecutor(interceptors, networkAvailabilityProvider),
        appNotifier,
        dispatcher,
        errorLogger,
        languageProvider,
        imageCache
    )

    private val delegate by lazy {
        WpApiClientDelegate(
            authProvider,
            requestExecutor = requestExecutor,
            middlewarePipeline = WpApiMiddlewarePipeline(emptyList()),
            appNotifier,
            languageProvider = languageProvider
        )
    }

    // Don't expose `WpRequestBuilder` directly so we can control how it's used
    private val requestBuilder by lazy { UniffiWpComApiClient(delegate) }

    private val imageClient by lazy { ImageClient(delegate, imageCache ?: defaultImageCache) }

    /**
     * Returns a client for remote images that belong to no site, such as avatars, resized where
     * the server can resize them. Use [imagesFor] for a site's images.
     *
     * Photon sends images in [format]. Ask for [PhotonFormat.WEBP] only where the image view can
     * animate WebP, because animated GIFs arrive as animated WebP.
     *
     * The client sends this client's token only to WordPress.com, and only when the token is a
     * WordPress.com account's. It keeps downloaded images in [imageCache], or in
     * [defaultImageCache]. Every client returned here shares downloads and what it has learned
     * about sites, so getting one is cheap.
     */
    fun images(format: PhotonFormat = PhotonFormat.JPEG): ImageClient = imageClient.withFormat(format)

    /**
     * Returns a client for the images shown for [site], keeping them in the image cache under
     * that site so its `clearSite` deletes them. Pass [kind] when the app knows which kind of site
     * it is, such as a private Atomic site; otherwise the client works it out. [format] is as for
     * [images].
     */
    fun imagesFor(
        site: SiteInfo,
        kind: ImageSite? = null,
        format: PhotonFormat = PhotonFormat.JPEG
    ): SiteImageClient = images(format).forSite(site, kind)

    // Provides the _only_ way to execute authenticated requests using our Kotlin wrapper.
    //
    // It makes sure that the errors are wrapped in `WpRequestResult` type instead of forcing
    // clients to try/catch the errors.
    //
    // It'll also help make sure any breaking changes to the API will end up as a compiler error.
    suspend fun <T> request(
        executeRequest: suspend (UniffiWpComApiClient) -> T
    ): WpRequestResult<T> = withContext(dispatcher) {
        try {
            WpRequestResult.Success(response = executeRequest(requestBuilder))
        } catch (exception: WpApiException) {
            errorLogger?.logFailedRequest(exception)
            mapWpApiExceptionToWpRequestResult<T>(exception)
        }
    }

    companion object {
        /**
         * The image cache clients use when the app doesn't pass one: up to 250 MB in the system's
         * temporary folder, shared by every client. On Android that's the app's cache folder.
         */
        val defaultImageCache: ImageDiskCache by lazy {
            ImageDiskCache(
                File(System.getProperty("java.io.tmpdir"), "wordpress-rs-images").path,
                ByteSize.Megabytes(250u)
            )
        }
    }
}
