package rs.wordpress.api.kotlin

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Interceptor
import rs.wordpress.cache.kotlin.WordPressApiCache
import uniffi.wp_api.RequestExecutor
import uniffi.wp_api.UniffiWpComApiClient
import uniffi.wp_api.WpApiClientDelegate
import uniffi.wp_api.WpApiException
import uniffi.wp_api.WpApiMiddlewarePipeline
import uniffi.wp_api.WpAppNotifier
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.WpComLanguage
import uniffi.wp_api.WpComLanguageProvider
import uniffi.wp_mobile.ReaderService
import uniffi.wp_mobile_cache.ReaderOwner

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
    private val languageProvider: WpComLanguageProvider? = null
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
        languageProvider: WpComLanguageProvider? = null
    ) : this(
        authProvider,
        requestExecutor = WpRequestExecutor(interceptors, networkAvailabilityProvider),
        appNotifier,
        dispatcher,
        errorLogger,
        languageProvider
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

    /**
     * Creates the service that keeps one person's Reader streams in [cache], so an app can show them
     * offline and as soon as it opens.
     *
     * [owner] is the account, or [ReaderOwner.SignedOut] for whoever uses the app without signing in.
     * For [ReaderOwner.SignedOut], use a client whose `authProvider` sends no authentication.
     * [language] is the one the reader wants posts in, for the streams that depend on it, such as a
     * tag's posts: pass the app's.
     *
     * The cache's migrations must have run. Call `cache.cache.removeReaderData(owner)` to delete what it
     * stores, such as on sign-out.
     *
     * Create one per owner and share it: two calls for the same stream take turns, and a second
     * instance would send alongside it.
     */
    fun makeReaderService(
        cache: WordPressApiCache,
        owner: ReaderOwner,
        language: WpComLanguage
    ): ReaderService = ReaderService(delegate, cache.cache, owner, language)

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
}
