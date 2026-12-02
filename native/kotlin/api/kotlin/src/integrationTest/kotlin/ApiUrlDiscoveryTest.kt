package rs.wordpress.api.kotlin

import kotlinx.coroutines.test.runTest
import okhttp3.OkHttpClient
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.condition.EnabledIfEnvironmentVariable
import org.junit.jupiter.api.parallel.Execution
import org.junit.jupiter.api.parallel.ExecutionMode
import uniffi.wp_api.ApiDiscoveryAuthenticationMiddleware
import uniffi.wp_api.RetryAfterMiddleware
import uniffi.wp_api.WpApiMiddlewarePipeline
import uniffi.wp_api.WpNetworkResponse
import kotlin.test.assertEquals
import org.junit.jupiter.api.Assertions.assertInstanceOf
import uniffi.wp_api.ApplicationPasswordsNotSupportedReason
import uniffi.wp_api.ApplicationPasswordsNotSupportedReason.ApplicationPasswordsDisabledForHttpSite
import uniffi.wp_api.ApplicationPasswordsNotSupportedReason.SiteIsLocalDevelopmentEnvironment
import uniffi.wp_api.AutoDiscoveryAttemptFailure
import uniffi.wp_api.AutoDiscoveryAttemptSuccess
import uniffi.wp_api.applicationPasswordsUrl
import uniffi.wp_api.FetchAndParseApiRootFailure
import uniffi.wp_api.FindApiRootFailure
import uniffi.wp_api.InvalidSslErrorReason
import uniffi.wp_api.ParseUrlException
import uniffi.wp_api.RequestExecutionErrorReason
import uniffi.wp_api.RequestExecutionException
import kotlin.test.assertContains
import kotlin.test.assertNotNull

// Where the TLS tests find the copy of badssl.com that `scripts/badssl-server.sh` runs, such as
// `badssl.localhost`. They need its root trusted: OkHttp only reports a name mismatch once it
// trusts the chain.
private val badsslDomain: String? = System.getenv("BADSSL_DOMAIN")

@Execution(ExecutionMode.CONCURRENT)
class ApiUrlDiscoveryTest {
    private val loginClient: WpLoginClient = WpLoginClient(emptyList(), NetworkAvailabilityProvider { true })

    @Test
    fun testLocalSite() = runTest {
        assertEquals(
            "http://localhost/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("http://localhost")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 1
    fun testValidSiteWorksCorrectly() = runTest {
        assertEquals(
            "https://vanilla.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://vanilla.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 2
    fun testLocalDevelopmentEnvironment() = runTest {
        val executor = MockRequestExecutor(
            listOf(
                Stub.forUrl(
                    "http://localhost/",
                    WpNetworkResponse.withApiRoot("http://localhost/wp-json")
                ),
                Stub.forUrl(
                    "https://localhost/",
                    WpNetworkResponse.withApiRoot("http://localhost/wp-json")
                ),
                Stub.forUrl(
                    "http://localhost/wp-json",
                    WpNetworkResponse.jsonResponse("/localhost-json-root.json")
                ),
                Stub.forUrl(
                    "https://localhost/wp-json",
                    WpNetworkResponse.jsonResponse("/localhost-json-root.json")
                ),
            )
        )

        val client = WpLoginClient(executor)
        val reason = client.apiDiscovery("http://localhost").assertFailureFetchAndParseApiRoot()
            .getApplicationPasswordsNotSupportedReason()
        assertInstanceOf(SiteIsLocalDevelopmentEnvironment::class.java, reason)
    }

    @Test // Spec Example 3
    fun testAdminUrlProvided() = runTest {
        assertEquals(
            "https://vanilla.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://vanilla.wpmt.co/wp-login.php")
                .assertSuccess().assertApplicationPasswordsUrl()
        )

        assertEquals(
            "https://vanilla.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://vanilla.wpmt.co/wp-admin")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 4
    fun testAutoHttpsSupport() = runTest {
        assertEquals(
            "https://vanilla.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("http://vanilla.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 5
    fun testHttpOnlySite() = runTest {
        val reason = loginClient.apiDiscovery("http://no-https.wpmt.co").assertFailureFetchAndParseApiRoot()
            .getApplicationPasswordsNotSupportedReason()
        assertInstanceOf(ApplicationPasswordsDisabledForHttpSite::class.java, reason)
    }

    @Test // Spec Example 6
    fun testHttpOnlySiteWithApplicationPasswordsEnabled() = runTest {
        assertEquals(
            "http://no-https-with-application-passwords.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("http://no-https-with-application-passwords.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 7
    fun testAggressivelyCachedSiteWithNoLinkHeader() = runTest {
        assertEquals(
            "https://aggressive-caching.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://aggressive-caching.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 8
    fun testSiteWithApplicationPasswordsDisabledByWordFence() = runTest {
        val reason = loginClient.apiDiscovery("https://wordfence.wpmt.co")
            .assertFailureFetchAndParseApiRoot()
            .getApplicationPasswordsNotSupportedReason()
        assertInstanceOf(
            ApplicationPasswordsNotSupportedReason.ApplicationPasswordBlockedByPlugin::class.java,
            reason
        )
        val plugin =
            (reason as ApplicationPasswordsNotSupportedReason.ApplicationPasswordBlockedByPlugin).plugin
        assertEquals(plugin.name, "Wordfence")
    }

    @Test // Spec Example 9
    fun testNotWordPressSite() = runTest {
        val reason = loginClient.apiDiscovery("https://google.com").assertFailureFindApiRoot()
        assertInstanceOf(FindApiRootFailure.ProbablyNotAWordPressSite::class.java, reason)
    }

    @Test // Spec Example 10
    fun testWordPressSubdirectoryWithLinkHeader() = runTest {
        assertEquals(
            "https://subdirectory.wpmt.co/wordpress/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://subdirectory.wpmt.co/index.php?link_header=true")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 11
    fun testWordPressSubdirectoryWithLinkTag() = runTest {
        assertEquals(
            "https://subdirectory.wpmt.co/wordpress/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://subdirectory.wpmt.co?link_tag=true")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 12
    fun testWordPressSubdirectoryWithRedirect() = runTest {
        assertEquals(
            "https://subdirectory.wpmt.co/wordpress/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://subdirectory.wpmt.co/index.php?redirect=true")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 13 (with no credentials)
    fun testWordPressHttpBasicWithMissingCredentials() = runTest {
        val reason =
            loginClient.apiDiscovery("https://basic-auth.wpmt.co").assertFailureFindApiRoot()
                .getRequestExecutionErrorReason()
        assertInstanceOf(
            RequestExecutionErrorReason.HttpAuthenticationRequiredError::class.java,
            reason
        )
    }

    @Test // Spec Example 13 (with invalid credentials)
    fun testWordPressHttpBasicWithInvalidCredentials() = runTest {
        val invalid =
            ApiDiscoveryAuthenticationMiddleware(username = "invalid", password = "invalid")
        val client = WpLoginClient(
            WpRequestExecutor(emptyList(), NetworkAvailabilityProvider { true }), WpApiMiddlewarePipeline(middlewares = listOf(invalid))
        )
        val reason = client.apiDiscovery("https://basic-auth.wpmt.co")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(
            RequestExecutionErrorReason.HttpAuthenticationRejectedError::class.java,
            reason
        )
    }

    @Test // Spec Example 13 (with valid credentials)
    fun testWordPressHttpBasicWithValidCredentials() = runTest {
        val valid = ApiDiscoveryAuthenticationMiddleware(
            username = "test@example.com",
            password = "str0ngp4ssw0rd!"
        )

        val client = WpLoginClient(
            WpRequestExecutor(emptyList(), NetworkAvailabilityProvider { true }), WpApiMiddlewarePipeline(middlewares = listOf(valid))
        )

        assertEquals(
            "https://basic-auth.wpmt.co/wp-admin/authorize-application.php",
            client.apiDiscovery("https://basic-auth.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 14
    fun testWordPressCustomRestApiPrefix() = runTest {
        assertEquals(
            "https://custom-rest-prefix.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://custom-rest-prefix.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 15
    fun testWordPressHeavyRateLimiting() = runTest {
        assertEquals(
            "https://aggressive-rate-limiting.wpmt.co/wp-admin/authorize-application.php",
            loginClient.apiDiscovery("https://aggressive-rate-limiting.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }

    @Test // Spec Example 15
    fun testWordPressHeavyRateLimitingThatNeverSucceeds() = runTest {
        val executor = MockRequestExecutor(
            listOf(
                Stub.forHost(
                    "aggressive-rate-limiting.wpmt.co",
                    WpNetworkResponse.retryResponse(1u)
                )
            )
        )

        val middleware = RetryAfterMiddleware(maxRetries = 3u, maxRetryWaitSeconds = 1u)

        val client =
            WpLoginClient(executor, WpApiMiddlewarePipeline(middlewares = listOf(middleware)))
        val reason = client.apiDiscovery("https://aggressive-rate-limiting.wpmt.co")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(
            RequestExecutionErrorReason.MisconfiguredRateLimitError::class.java,
            reason
        )
    }

    @Test // Spec Example 16
    fun testInvalidUrl() = runTest {
        val reason = loginClient.apiDiscovery("https://valid-looking-url-but-not-actually.foo")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(RequestExecutionErrorReason.NonExistentSiteError::class.java, reason)
    }

    @Test // Spec Example 17
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testInvalidHTTPsFails() = runTest {
        val domain = assertNotNull(badsslDomain)
        val reason = loginClient.apiDiscovery("https://self-signed.$domain")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(RequestExecutionErrorReason.InvalidSslError::class.java, reason)
    }

    // `wrong.host.<badssl domain>` serves a valid `*.<badssl domain>` certificate on a host
    // it doesn't cover — a genuine name mismatch whose identities live in the SANs.
    // The old code reported only the Common Name; assert the `<badssl domain>` SAN is
    // now included too.
    @Test
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testNameMismatchReportsAllPresentedNames() = runTest {
        val domain = assertNotNull(badsslDomain)
        val sslError = certificateNotValidForName("wrong.host.$domain")

        assertEquals("wrong.host.$domain", sslError.hostname)
        assertContains(sslError.presentedHostnames, domain)
    }

    // `no-common-name-mismatch.<badssl domain>` serves a certificate with no Common Name and
    // a single SAN, `no-common-name.<badssl domain>`, on a host it doesn't cover. That SAN is
    // the whole list of presented names.
    @Test
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testCommonNameLessCertificateReportsSan() = runTest {
        val domain = assertNotNull(badsslDomain)
        val sslError = certificateNotValidForName("no-common-name-mismatch.$domain")

        assertEquals("no-common-name-mismatch.$domain", sslError.hostname)
        assertEquals(listOf("no-common-name.$domain"), sslError.presentedHostnames)
    }

    private suspend fun certificateNotValidForName(host: String): InvalidSslErrorReason.CertificateNotValidForName {
        val reason = loginClient.apiDiscovery("https://$host")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(RequestExecutionErrorReason.InvalidSslError::class.java, reason)

        val sslError = (reason as RequestExecutionErrorReason.InvalidSslError).reason
        assertInstanceOf(InvalidSslErrorReason.CertificateNotValidForName::class.java, sslError)
        return sslError as InvalidSslErrorReason.CertificateNotValidForName
    }

    @Test // Spec Example 17 (with exception)
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testAllowedHostnamesDoesNotBreakValidSites() = runTest {
        val domain = assertNotNull(badsslDomain)
        val httpClient = WpHttpClient.DefaultHttpClient(emptyList())
        val executor = WpRequestExecutor(httpClient, NetworkAvailabilityProvider { true })
        val loginClient = WpLoginClient(requestExecutor = executor)
        httpClient.addAllowedAlternativeNamesForHostname("*.$domain", listOf("wrong.host.$domain"))

        // Failing as "not a WordPress site" shows the request got past the handshake.
        val overrideReason = loginClient.apiDiscovery("https://wrong.host.$domain").assertFailureFindApiRoot()
        assertInstanceOf(FindApiRootFailure.ProbablyNotAWordPressSite::class.java, overrideReason)

        // Sites the exception doesn't name still get OkHttp's own hostname verification.
        val reason = loginClient.apiDiscovery("https://google.com").assertFailureFindApiRoot()
        assertInstanceOf(FindApiRootFailure.ProbablyNotAWordPressSite::class.java, reason)
    }

    // The alternative-name exception waives only the name check, so a self-signed certificate is
    // rejected even when its host is allow-listed.
    @Test
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testAllowedHostnamesStillValidatesCertificateChain() = runTest {
        val domain = assertNotNull(badsslDomain)
        val httpClient = WpHttpClient.DefaultHttpClient(emptyList())
        val executor = WpRequestExecutor(httpClient, NetworkAvailabilityProvider { true })
        httpClient.addAllowedAlternativeNamesForHostname("*.$domain", listOf("self-signed.$domain"))

        val reason = WpLoginClient(requestExecutor = executor)
            .apiDiscovery("https://self-signed.$domain")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(RequestExecutionErrorReason.InvalidSslError::class.java, reason)
    }

    // Disabling validation for a host accepts any certificate, even a self-signed one.
    @Test
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testDisableCertificateValidationWorks() = runTest {
        val domain = assertNotNull(badsslDomain)
        val httpClient = WpHttpClient.DefaultHttpClient(emptyList())
        val executor = WpRequestExecutor(httpClient, NetworkAvailabilityProvider { true })
        httpClient.disableCertificateValidation("self-signed.$domain")

        // Failing as "not a WordPress site" shows the request got past the handshake.
        val reason = WpLoginClient(requestExecutor = executor)
            .apiDiscovery("https://self-signed.$domain").assertFailureFindApiRoot()
        assertInstanceOf(FindApiRootFailure.ProbablyNotAWordPressSite::class.java, reason)
    }

    // The opt-out applies only to the host it names, whatever its case. Another host on the same
    // client still has its certificate checked.
    @Test
    @EnabledIfEnvironmentVariable(named = "BADSSL_DOMAIN", matches = ".+")
    fun testDisableCertificateValidationIsLimitedToTheHost() = runTest {
        val domain = assertNotNull(badsslDomain)
        val httpClient = WpHttpClient.DefaultHttpClient(emptyList())
        val loginClient = WpLoginClient(
            requestExecutor = WpRequestExecutor(httpClient, NetworkAvailabilityProvider { true })
        )
        httpClient.disableCertificateValidation("SELF-SIGNED.${domain.uppercase()}")

        val optedOut = loginClient.apiDiscovery("https://self-signed.$domain").assertFailureFindApiRoot()
        assertInstanceOf(FindApiRootFailure.ProbablyNotAWordPressSite::class.java, optedOut)

        val other = loginClient.apiDiscovery("https://wrong.host.$domain")
            .assertFailureFindApiRoot().getRequestExecutionErrorReason()
        assertInstanceOf(RequestExecutionErrorReason.InvalidSslError::class.java, other)
    }

    @Test
    fun testCustomOkHttpClient() = runTest {
        val executor =
            WpRequestExecutor(httpClient = WpHttpClient.CustomOkHttpClient(client = OkHttpClient()), networkAvailabilityProvider = NetworkAvailabilityProvider { true })
        assertEquals(
            "https://vanilla.wpmt.co/wp-admin/authorize-application.php",
            WpLoginClient(requestExecutor = executor).apiDiscovery("https://vanilla.wpmt.co")
                .assertSuccess().assertApplicationPasswordsUrl()
        )
    }
}

private fun ApiDiscoveryResult.assertSuccess(): AutoDiscoveryAttemptSuccess {
    assert(this is ApiDiscoveryResult.Success)
    return (this as ApiDiscoveryResult.Success).success
}

private fun AutoDiscoveryAttemptSuccess.assertApplicationPasswordsUrl(): String {
    val parsedUrl = assertNotNull(
        uniffi.wp_api.applicationPasswordsUrl(this.authentication),
        "Expected application passwords authentication"
    )
    return parsedUrl.url()
}

private fun ApiDiscoveryResult.assertFailure(): AutoDiscoveryAttemptFailure {
    assert(this is ApiDiscoveryResult.Failure)
    return (this as ApiDiscoveryResult.Failure).failure
}

private fun ApiDiscoveryResult.assertFailureParseSiteUrl(): ParseUrlException {
    val failure = assertFailure()
    assert(failure is AutoDiscoveryAttemptFailure.ParseSiteUrl)
    return (failure as AutoDiscoveryAttemptFailure.ParseSiteUrl).error
}

private fun ApiDiscoveryResult.assertFailureFindApiRoot(): FindApiRootFailure {
    val failure = assertFailure()
    assert(failure is AutoDiscoveryAttemptFailure.FindApiRoot)
    return (failure as AutoDiscoveryAttemptFailure.FindApiRoot).findApiRootFailure
}

private fun ApiDiscoveryResult.assertFailureFetchAndParseApiRoot(): FetchAndParseApiRootFailure {
    val failure = assertFailure()
    assert(failure is AutoDiscoveryAttemptFailure.FetchAndParseApiRoot)
    return (failure as AutoDiscoveryAttemptFailure.FetchAndParseApiRoot).fetchAndParseApiRootFailure
}

private fun FetchAndParseApiRootFailure.getApplicationPasswordsNotSupportedReason(): ApplicationPasswordsNotSupportedReason? {
    return when (this) {
        is FetchAndParseApiRootFailure.ApplicationPasswordsNotSupported -> this.reason
        else -> null
    }
}

private fun FindApiRootFailure.getRequestExecutionErrorReason(): RequestExecutionErrorReason? =
    when (this) {
        is FindApiRootFailure.FetchHomepage -> this.error.reason()
        else -> null
    }

private fun FetchAndParseApiRootFailure.getRequestExecutionErrorReason(): RequestExecutionErrorReason? =
    when (this) {
        is FetchAndParseApiRootFailure.FetchApiRoot -> this.error.reason()
        else -> null
    }

private fun RequestExecutionException.reason(): RequestExecutionErrorReason? {
    return when (this) {
        is RequestExecutionException.RequestExecutionFailed -> this.reason
        is RequestExecutionException.MediaFileNotFound -> null
        is RequestExecutionException.MediaFileUnreadable -> null
    }
}
