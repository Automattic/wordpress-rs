package rs.wordpress.api.kotlin

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import okio.Buffer
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import uniffi.wp_api.ImageFileFormat
import uniffi.wp_api.PhotonFormat
import uniffi.wp_api.PhotonOptions
import uniffi.wp_api.PhotonSize
import uniffi.wp_api.RequestExecutionErrorReason
import uniffi.wp_api.RequestExecutionException
import uniffi.wp_api.WpAuthentication
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_mobile.ByteSize
import uniffi.wp_mobile.ImageClient
import uniffi.wp_mobile.ImageDiskCache
import uniffi.wp_mobile.ImageException
import uniffi.wp_mobile.SiteInfo
import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.Socket
import java.net.SocketAddress
import java.net.UnknownHostException
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.TimeUnit
import javax.net.SocketFactory
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Runs `ImageClient` through the real OkHttp request executor. A local HTTPS server answers for
 * every host, so OkHttp follows real redirects and nothing reaches the network.
 */
class ImageClientTest {
    private val hosts = FakeHosts()

    // Each test gets its own cache, so one test's downloads never answer another's.
    @TempDir
    lateinit var folder: File
    private val cache by lazy { ImageDiskCache(folder.path, ByteSize.Megabytes(1u)) }

    @AfterEach
    fun tearDown() {
        hosts.close()
    }

    @Test
    fun `a cached image is loaded without a request until the cache is cleared`() = runBlocking {
        hosts.respond { jpeg() }
        val client = images()

        val downloaded = client.fetch("https://example.com/a.jpg", WIDTH_400)
        val cached = client.fetch("https://example.com/a.jpg", WIDTH_400)
        assertEquals(downloaded, cached)
        assertTrue(cached.path.startsWith(folder.path))
        assertContentEquals(JPEG, File(cached.path).readBytes())
        assertEquals(1, hosts.requests.size)

        cache.clear()
        assertEquals(0uL, cache.sizeInBytes())
        client.fetch("https://example.com/a.jpg", WIDTH_400)
        assertEquals(2, hosts.requests.size)
    }

    @Test
    fun `clearing a site deletes the images fetched for it`() = runBlocking {
        hosts.respond { jpeg() }
        val wpcom = apiClient(hosts.client, isNetworkAvailable = true)
        val site = SiteInfo.WordPressCom(siteId = 1uL)

        wpcom.imagesFor(site).fetch("https://example.com/a.jpg", WIDTH_400)
        wpcom.images().fetch("https://example.com/a.jpg", WIDTH_400)
        cache.clearSite(site)
        wpcom.images().fetch("https://example.com/a.jpg", WIDTH_400)
        wpcom.imagesFor(site).fetch("https://example.com/a.jpg", WIDTH_400)

        // The image without a site stayed cached; the site's copy was downloaded again.
        assertEquals(3, hosts.requests.size)
    }

    @Test
    fun `WebP is asked for when the client is for WebP`() = runBlocking {
        hosts.respond { jpeg() }

        apiClient(hosts.client, isNetworkAvailable = true)
            .images(PhotonFormat.WEBP)
            .fetch("https://example.com/a.jpg", WIDTH_400)

        assertEquals("image/webp,image/*", hosts.requests.single().getHeader("Accept"))
    }

    @Test
    fun `a public image loads through Photon without the token`() = runBlocking {
        hosts.respond { jpeg() }

        val image = images().fetch("https://example.com/a.jpg", WIDTH_400)

        assertContentEquals(JPEG, File(image.path).readBytes())
        assertEquals(ImageFileFormat.JPEG, image.format)
        val request = hosts.requests.single()
        assertEquals("i0.wp.com", request.host)
        assertEquals("/example.com/a.jpg?quality=80&strip=info&w=400&ssl=1", request.path)
        assertEquals("image/*", request.getHeader("Accept"))
        assertNull(request.getHeader("Authorization"))
    }

    @Test
    fun `a WordPress com image is sent the token`() = runBlocking {
        hosts.respond { jpeg() }

        images().fetch("https://site.wordpress.com/wp-content/uploads/a.jpg", WIDTH_400)

        val request = hosts.requests.single()
        assertEquals("site.wordpress.com", request.host)
        assertEquals("Bearer $TOKEN", request.getHeader("Authorization"))
    }

    @Test
    fun `the token is sent again when a redirect to another WordPress com host drops it`() = runBlocking {
        hosts.respond { request ->
            when {
                request.host == "site.wordpress.com" -> MockResponse()
                    .setResponseCode(302)
                    .setHeader("Location", "https://other.wordpress.com/wp-content/uploads/b.jpg")
                request.getHeader("Authorization") == null -> MockResponse().setResponseCode(403)
                else -> jpeg()
            }
        }

        val image = images().fetch("https://site.wordpress.com/wp-content/uploads/a.jpg", WIDTH_400)

        assertContentEquals(JPEG, File(image.path).readBytes())
        assertEquals(
            listOf(
                "site.wordpress.com" to "Bearer $TOKEN",
                // OkHttp drops `Authorization` when a redirect changes the host.
                "other.wordpress.com" to null,
                "other.wordpress.com" to "Bearer $TOKEN",
            ),
            hosts.requests.map { it.host to it.getHeader("Authorization") }
        )
    }

    @Test
    fun `an mShots screenshot is asked for again until the placeholder is replaced`() = runBlocking {
        var screenshotRequests = 0
        hosts.respond { request ->
            when {
                request.path!!.startsWith("/mshots/v1/default") -> MockResponse()
                    .setHeader("Content-Type", "image/gif")
                    .setBody(Buffer().write(GIF))
                ++screenshotRequests == 1 -> MockResponse()
                    .setResponseCode(307)
                    .setHeader("Location", "https://s0.wp.com/mshots/v1/default")
                else -> jpeg()
            }
        }

        val image = images().fetch("https://s0.wp.com/mshots/v1/https%3A%2F%2Fexample.com", WIDTH_400)

        assertContentEquals(JPEG, File(image.path).readBytes())
        assertEquals(2, screenshotRequests)
    }

    @Test
    fun `a status other than 2xx is an unexpected status`() = runBlocking {
        hosts.respond { MockResponse().setResponseCode(404) }

        val error = runCatching { images().fetch("https://example.com/a.jpg", WIDTH_400) }
            .exceptionOrNull()

        assertIs<ImageException.UnexpectedStatus>(error)
        assertEquals(404u, error.statusCode)
        // Photon's 404, then the image's own URL.
        assertEquals(listOf("i0.wp.com", "example.com"), hosts.requests.map { it.host })
    }

    @Test
    fun `an offline device is a failed request`() = runBlocking {
        val offline = OkHttpClient.Builder()
            .dns { throw UnknownHostException(it) }
            .build()
        val client = imageClient(offline, isNetworkAvailable = false)

        val error = runCatching {
            client.fetch("https://example.com/a.jpg", WIDTH_400)
        }.exceptionOrNull()

        assertIs<ImageException.RequestFailed>(error)
        val failure = assertIs<RequestExecutionException.RequestExecutionFailed>(error.v1)
        assertIs<RequestExecutionErrorReason.DeviceIsOfflineError>(failure.reason)
        Unit
    }

    @Test
    fun `a cache folder that can't be written fails the fetch`() = runBlocking {
        hosts.respond { jpeg() }
        // A folder can't be made inside a file, even by root, which CI's tests run as.
        val notAFolder = File.createTempFile("not-a-folder", null).apply { deleteOnExit() }
        val folder = "${notAFolder.path}/images"
        val client = WpComApiClient(
            WpAuthenticationProvider.staticWithAuth(WpAuthentication.Bearer(TOKEN)),
            WpRequestExecutor(WpHttpClient.CustomOkHttpClient(hosts.client), { true }),
            imageCache = ImageDiskCache(folder, ByteSize.Megabytes(1u)),
        )

        val error = runCatching { client.images().fetch("https://example.com/a.jpg", WIDTH_400) }
            .exceptionOrNull()

        assertIs<ImageException.RequestFailed>(error)
        val failure = assertIs<RequestExecutionException.DownloadFileUnwritable>(error.v1)
        assertTrue(failure.filePath.startsWith("$folder/partial/"))
    }

    @Test
    fun `cancelling the caller stops the download`() = runBlocking {
        // About 20 seconds of body, so the download is still writing when it's cancelled.
        hosts.respond {
            MockResponse()
                .setHeader("Content-Type", "image/jpeg")
                .setBody(Buffer().write(JPEG).write(ByteArray(SLOW_BODY_BYTES)))
                .throttleBody(SLOW_BODY_BYTES_PER_PERIOD, SLOW_BODY_PERIOD_MS, TimeUnit.MILLISECONDS)
        }
        val images = images()
        val partial = File(folder, "partial")
        fun partialFiles() = partial.listFiles().orEmpty().toList()

        val fetch = launch(Dispatchers.IO) { images.fetch("https://example.com/a.jpg", WIDTH_400) }
        withTimeout(WAIT_MS) { while (partialFiles().isEmpty()) delay(POLL_MS) }
        assertTrue(fetch.isActive)
        fetch.cancelAndJoin()

        // Without a cancel, OkHttp would keep the connection open to read the rest of the body.
        withTimeout(WAIT_MS) {
            while (hosts.openConnections() > 0 || partialFiles().isNotEmpty()) delay(POLL_MS)
        }
        assertEquals(1, hosts.requests.size)
    }

    private fun images(): ImageClient = imageClient(hosts.client, isNetworkAvailable = true)

    private fun imageClient(client: OkHttpClient, isNetworkAvailable: Boolean): ImageClient =
        apiClient(client, isNetworkAvailable).images()

    private fun apiClient(client: OkHttpClient, isNetworkAvailable: Boolean) = WpComApiClient(
        WpAuthenticationProvider.staticWithAuth(WpAuthentication.Bearer(TOKEN)),
        WpRequestExecutor(WpHttpClient.CustomOkHttpClient(client), { isNetworkAvailable }),
        imageCache = cache,
    )

    private fun jpeg() = MockResponse()
        .setHeader("Content-Type", "image/jpeg")
        .setBody(Buffer().write(JPEG))

    private companion object {
        const val TOKEN = "test-token"
        val WIDTH_400 = PhotonOptions(PhotonSize.Width(400u), null)
        val JPEG = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 0, 1, 2, 3)
        val GIF = "GIF89a".toByteArray()
        const val SLOW_BODY_BYTES = 200_000
        const val SLOW_BODY_BYTES_PER_PERIOD = 1_000L
        const val SLOW_BODY_PERIOD_MS = 100L
        const val WAIT_MS = 5_000L
        const val POLL_MS = 20L
    }
}

private val LOOPBACK: InetAddress = InetAddress.getByName("127.0.0.1")

private val RecordedRequest.host: String?
    get() = getHeader("Host")

/**
 * A local HTTPS server that answers for `example.com`, `*.wp.com` and `*.wordpress.com`. [client]
 * resolves every host to it and trusts its certificate.
 */
private class FakeHosts : AutoCloseable {
    val requests = ConcurrentLinkedQueue<RecordedRequest>()
    private val sockets = ConcurrentLinkedQueue<Socket>()
    private var responder: (RecordedRequest) -> MockResponse = { MockResponse().setResponseCode(500) }

    private val certificate = HeldCertificate.Builder()
        .addSubjectAlternativeName("example.com")
        .addSubjectAlternativeName("*.wp.com")
        .addSubjectAlternativeName("*.wordpress.com")
        .addSubjectAlternativeName("*.files.wordpress.com")
        .build()

    private val server = MockWebServer().apply {
        useHttps(HandshakeCertificates.Builder().heldCertificate(certificate).build().sslSocketFactory(), tunnelProxy = false)
        protocols = listOf(Protocol.HTTP_1_1)
        dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                requests.add(request)
                return responder(request)
            }
        }
        start(LOOPBACK, 0)
    }

    val client: OkHttpClient = HandshakeCertificates.Builder()
        .addTrustedCertificate(certificate.certificate)
        .build()
        .let { trust ->
            OkHttpClient.Builder()
                .proxy(Proxy.NO_PROXY)
                .dns { listOf(LOOPBACK) }
                .socketFactory(LoopbackSocketFactory(LOOPBACK, server.port, sockets))
                .sslSocketFactory(trust.sslSocketFactory(), trust.trustManager)
                .protocols(listOf(Protocol.HTTP_1_1))
                .build()
        }

    /** Returns how many connections [client] has open to the server. */
    fun openConnections(): Int = sockets.count { !it.isClosed }

    fun respond(responder: (RecordedRequest) -> MockResponse) {
        this.responder = responder
    }

    override fun close() {
        server.shutdown()
    }
}

/** Connects every socket to the local server, whatever address and port the URL names. */
private class LoopbackSocketFactory(
    private val serverAddress: InetAddress,
    private val serverPort: Int,
    private val created: MutableCollection<Socket>,
) : SocketFactory() {
    override fun createSocket(): Socket = object : Socket() {
        override fun connect(endpoint: SocketAddress, timeout: Int) {
            super.connect(InetSocketAddress(serverAddress, serverPort), timeout)
        }
    }.also { created.add(it) }

    override fun createSocket(host: String, port: Int): Socket = unsupported()
    override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int): Socket =
        unsupported()
    override fun createSocket(host: InetAddress, port: Int): Socket = unsupported()
    override fun createSocket(address: InetAddress, port: Int, localAddress: InetAddress, localPort: Int): Socket =
        unsupported()

    private fun unsupported(): Nothing = throw UnsupportedOperationException("OkHttp only calls createSocket()")
}
