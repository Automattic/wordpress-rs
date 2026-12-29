package rs.wordpress.example.shared.di

import org.koin.dsl.module
import rs.wordpress.api.kotlin.DebugMiddleware
import rs.wordpress.api.kotlin.EmptyAppNotifier
import rs.wordpress.api.kotlin.NetworkAvailabilityProvider
import rs.wordpress.api.kotlin.WpApiClient
import rs.wordpress.api.kotlin.WpRequestExecutor
import rs.wordpress.cache.kotlin.WordPressApiCache
import rs.wordpress.example.shared.ui.welcome.WelcomeViewModel
import rs.wordpress.api.kotlin.WpComApiClient
import rs.wordpress.api.kotlin.WpRequestResult
import rs.wordpress.api.kotlin.fromLocale
import uniffi.wp_api.WpApiClientDelegate
import uniffi.wp_api.WpApiMiddlewarePipeline
import uniffi.wp_api.WpAuthentication
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.wpAuthenticationFromUsernameAndPassword
import uniffi.wp_mobile.Account
import uniffi.wp_mobile.AccountRepository
import uniffi.wp_mobile.ReaderSavedService
import uniffi.wp_api.ParsedUrl
import uniffi.wp_api.ReaderSavedSource
import uniffi.wp_api.WpComBaseUrl
import uniffi.wp_api.WpComDotOrgApiUrlResolver
import uniffi.wp_api.WpComLanguage
import uniffi.wp_api.WpLanguagePreference
import uniffi.wp_api.WpLanguageProvider
import uniffi.wp_mobile.SiteInfo
import uniffi.wp_mobile.WpService
import java.io.File
import java.net.URI
import java.util.Locale

/** The default locale's language, if WordPress.com has it. */
object DeviceLanguageProvider : WpLanguageProvider {
    override fun languagePreference() =
        WpLanguagePreference(language = WpComLanguage.fromLocale(Locale.getDefault()))
}

val cacheModule = module {
    single {
        // Create temporary file for disk-based database testing
        val tempFile = File.createTempFile("wordpress_cache_", ".db")
        tempFile.deleteOnExit()
        println("📁 Using disk-based DB: ${tempFile.absolutePath}")

        WordPressApiCache(tempFile.toPath()).apply {
            performMigrations()
        }
    }
}

val viewModelModule = module {
    single { WelcomeViewModel(get()) }
}

fun createWpService(
    account: Account.SelfHostedSite,
    cache: WordPressApiCache,
    networkAvailabilityProvider: NetworkAvailabilityProvider = NetworkAvailabilityProvider { true }
): WpService {
    val auth = if (account.siteApiRoot.startsWith("https://public-api.wordpress.com/")) {
        WpAuthentication.Bearer(token = account.password)
    } else {
        wpAuthenticationFromUsernameAndPassword(account.username, account.password)
    }
    return WpService(
        siteInfo = SiteInfo.SelfHosted(
            siteUrl = ParsedUrl.parse(account.domain),
            apiRoot = ParsedUrl.parse(account.siteApiRoot)
        ),
        delegate = WpApiClientDelegate(
            WpAuthenticationProvider.staticWithAuth(auth),
            requestExecutor = WpRequestExecutor(emptyList(), networkAvailabilityProvider),
            middlewarePipeline = WpApiMiddlewarePipeline(listOf(DebugMiddleware())),
            appNotifier = EmptyAppNotifier(),
            languageProvider = DeviceLanguageProvider
        ),
        cache = cache.cache
    )
}

fun createWpService(
    account: Account.WpCom,
    cache: WordPressApiCache,
    networkAvailabilityProvider: NetworkAvailabilityProvider = NetworkAvailabilityProvider { true }
): WpService {
    val siteId = account.siteApiRoot.toULong()
    return WpService(
        siteInfo = SiteInfo.WordPressCom(
            siteId = siteId
        ),
        delegate = WpApiClientDelegate(
            WpAuthenticationProvider.staticWithAuth(
                WpAuthentication.Bearer(token = account.token)
            ),
            requestExecutor = WpRequestExecutor(emptyList(), networkAvailabilityProvider),
            middlewarePipeline = WpApiMiddlewarePipeline(listOf(DebugMiddleware())),
            appNotifier = EmptyAppNotifier(),
            languageProvider = DeviceLanguageProvider
        ),
        cache = cache.cache
    )
}

fun createWpApiClient(
    account: Account.SelfHostedSite,
    networkAvailabilityProvider: NetworkAvailabilityProvider = NetworkAvailabilityProvider { true }
): WpApiClient {
    val auth = if (account.siteApiRoot.startsWith("https://public-api.wordpress.com/")) {
        WpAuthentication.Bearer(token = account.password)
    } else {
        wpAuthenticationFromUsernameAndPassword(account.username, account.password)
    }
    return WpApiClient(
        wpOrgSiteApiRootUrl = URI(account.siteApiRoot).toURL(),
        authProvider = WpAuthenticationProvider.staticWithAuth(auth),
        languageProvider = DeviceLanguageProvider,
        interceptors = emptyList(),
        networkAvailabilityProvider = networkAvailabilityProvider
    )
}

fun createWpApiClient(
    account: Account.WpCom,
    networkAvailabilityProvider: NetworkAvailabilityProvider = NetworkAvailabilityProvider { true }
): WpApiClient {
    return WpApiClient(
        apiUrlResolver = WpComDotOrgApiUrlResolver(
            siteId = account.siteApiRoot,
            baseUrl = WpComBaseUrl.Production
        ),
        authProvider = WpAuthenticationProvider.staticWithAuth(
            WpAuthentication.Bearer(token = account.token)
        ),
        languageProvider = DeviceLanguageProvider,
        requestExecutor = WpRequestExecutor(emptyList(), networkAvailabilityProvider)
    )
}

fun createWpComApiClient(
    account: Account.WpCom,
    networkAvailabilityProvider: NetworkAvailabilityProvider = NetworkAvailabilityProvider { true }
): WpComApiClient {
    return WpComApiClient(
        authProvider = WpAuthenticationProvider.staticWithAuth(
            WpAuthentication.Bearer(token = account.token)
        ),
        languageProvider = DeviceLanguageProvider,
        interceptors = emptyList(),
        networkAvailabilityProvider = networkAvailabilityProvider
    )
}

/** Where the saved posts screen keeps its cache and each account's user ID, across launches. */
private val readerSavedDirectory = File(System.getProperty("java.io.tmpdir"), "reader-saved-posts")

/**
 * A cache file that lasts across launches, unlike the shared one in [cacheModule], so the saved
 * posts screen shows its list after a relaunch, offline.
 */
val readerSavedCache: WordPressApiCache by lazy {
    readerSavedDirectory.mkdirs()
    WordPressApiCache(File(readerSavedDirectory, "cache.db").toPath()).apply {
        performMigrations()
    }
}

/**
 * The account's WordPress.com user ID: from `/me` the first time, and remembered after that, as an
 * app would have it, so the saved posts screen opens offline.
 */
private suspend fun wpComUserId(account: Account.WpCom, wpComApiClient: WpComApiClient): ULong {
    val file = File(readerSavedDirectory, "user-${account.id}")
    file.takeIf { it.exists() }?.readText()?.toULongOrNull()?.let { return it }
    val userId = when (val result = wpComApiClient.request { it.me().get() }) {
        is WpRequestResult.Success -> result.response.data.id
        else -> error("Couldn't load the account's user ID: $result")
    }
    readerSavedDirectory.mkdirs()
    file.writeText(userId.toString())
    return userId
}

/**
 * The account's saved posts service, kept in [readerSavedCache] under the account's WordPress.com
 * user ID. Create one per account and share it.
 */
suspend fun createReaderSavedService(
    account: Account.WpCom,
    wpComApiClient: WpComApiClient,
    networkAvailabilityProvider: NetworkAvailabilityProvider = NetworkAvailabilityProvider { true }
): ReaderSavedService {
    val userId = wpComUserId(account, wpComApiClient)
    return ReaderSavedService(
        delegate = WpApiClientDelegate(
            WpAuthenticationProvider.staticWithAuth(
                WpAuthentication.Bearer(token = account.token)
            ),
            requestExecutor = WpRequestExecutor(emptyList(), networkAvailabilityProvider),
            middlewarePipeline = WpApiMiddlewarePipeline(listOf(DebugMiddleware())),
            appNotifier = EmptyAppNotifier(),
            languageProvider = DeviceLanguageProvider
        ),
        source = ReaderSavedSource.ANDROID,
        cache = readerSavedCache.cache,
        userId = userId
    )
}

fun commonModules(accountRepository: AccountRepository): List<org.koin.core.module.Module> {
    val accountModule = module {
        single { accountRepository }
    }

    return listOf(
        accountModule,
        cacheModule,
        viewModelModule
    )
}
