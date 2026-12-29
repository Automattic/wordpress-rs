package rs.wordpress.api.kotlin

import kotlinx.coroutines.test.runTest
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import uniffi.wp_api.ParsedUrl
import uniffi.wp_api.UniffiWpApiClient
import uniffi.wp_api.UserListParams
import uniffi.wp_api.WpApiClientDelegate
import uniffi.wp_api.WpApiMiddlewarePipeline
import uniffi.wp_api.WpAuthentication
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.WpOrgSiteApiUrlResolver
import java.io.ByteArrayOutputStream
import java.io.PrintStream
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Runs [DebugMiddleware] on real requests, with the `Authorization` header the client adds, and
 * checks what it prints. The redaction rules themselves are tested in Rust, in `log_redaction`.
 */
class DebugMiddlewareIntegrationTest {
    private lateinit var mockWebServer: MockWebServer

    @BeforeEach
    fun setUp() {
        mockWebServer = MockWebServer()
        mockWebServer.start()
    }

    @AfterEach
    fun tearDown() {
        mockWebServer.shutdown()
    }

    @Test
    fun `a request's credentials are sent but not printed`() = runTest {
        val output = printedForUserList(
            MockResponse()
                .setResponseCode(200)
                .addHeader("Set-Cookie", "session=$SECRET; HttpOnly")
                .setBody("[]")
        )

        // The header was on the request the middleware saw.
        assertEquals("Bearer $SECRET", mockWebServer.takeRequest().getHeader("Authorization"))

        assertFalse(output.contains(SECRET), output)
        // Header names arrive in lower case, as `http::HeaderMap` stores them.
        assertTrue(output.contains("  authorization: Bearer REDACTED"), output)
        assertTrue(output.contains("  set-cookie: REDACTED"), output)
        assertTrue(output.contains("per_page=1"), output)
        assertTrue(output.contains("WpDebug: []"), output)
    }

    @Test
    fun `a secret in a JSON response body is not printed`() = runTest {
        val output = printedForUserList(
            MockResponse()
                .setResponseCode(200)
                .setBody("""[{"id":1,"password":"$SECRET"}]""")
        )

        assertFalse(output.contains(SECRET), output)
        assertTrue(output.contains("""WpDebug: [{"id":1,"password":"REDACTED"}]"""), output)
    }

    /**
     * Returns what [DebugMiddleware] prints while a client lists users and gets [response] back.
     *
     * The list's own result is left out: a body made up for the middleware may not be a list of
     * users the client can read, and only what the middleware printed is under test.
     */
    private suspend fun printedForUserList(response: MockResponse): String {
        mockWebServer.enqueue(response)

        val client = UniffiWpApiClient(
            WpOrgSiteApiUrlResolver(ParsedUrl.parse(mockWebServer.url("/wp-json").toString())),
            WpApiClientDelegate(
                WpAuthenticationProvider.staticWithAuth(WpAuthentication.Bearer(token = SECRET)),
                requestExecutor = WpRequestExecutor(
                    httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
                    networkAvailabilityProvider = NetworkAvailabilityProvider { true }
                ),
                middlewarePipeline = WpApiMiddlewarePipeline(listOf(DebugMiddleware())),
                appNotifier = EmptyAppNotifier(),
                languageProvider = TestLanguageProvider
            )
        )

        // The middleware prints to standard error, so that's where its output is read from.
        val captured = ByteArrayOutputStream()
        val originalErr = System.err
        System.setErr(PrintStream(captured, true, Charsets.UTF_8))
        try {
            runCatching { client.users().listWithEditContext(params = UserListParams(perPage = 1u)) }
        } finally {
            System.setErr(originalErr)
        }

        return captured.toString(Charsets.UTF_8).lines().filter { it.startsWith("WpDebug:") }.joinToString("\n")
    }

    companion object {
        private const val SECRET = "not-a-real-token"
    }
}
