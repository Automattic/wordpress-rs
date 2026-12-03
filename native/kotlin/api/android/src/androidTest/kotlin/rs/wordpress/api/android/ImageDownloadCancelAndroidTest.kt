package rs.wordpress.api.android

import androidx.test.platform.app.InstrumentationRegistry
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
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import rs.wordpress.api.kotlin.WpComApiClient
import rs.wordpress.api.kotlin.WpHttpClient
import rs.wordpress.api.kotlin.WpRequestExecutor
import uniffi.wp_api.PhotonOptions
import uniffi.wp_api.PhotonSize
import uniffi.wp_api.WpAuthentication
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_mobile.ByteSize
import uniffi.wp_mobile.ImageDiskCache
import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.Socket
import java.net.SocketAddress
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.TimeUnit
import javax.net.SocketFactory

class ImageDownloadCancelAndroidTest {
    private val loopback = InetAddress.getByName("127.0.0.1")
    private val sockets = ConcurrentLinkedQueue<Socket>()
    private val requests = ConcurrentLinkedQueue<RecordedRequest>()
    private val certificate = HeldCertificate.Builder()
        .addSubjectAlternativeName("example.com")
        .addSubjectAlternativeName("*.wp.com")
        .build()
    private val server = MockWebServer().apply {
        useHttps(HandshakeCertificates.Builder().heldCertificate(certificate).build().sslSocketFactory(), false)
        protocols = listOf(Protocol.HTTP_1_1)
        dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                requests.add(request)
                return MockResponse()
                    .setHeader("Content-Type", "image/jpeg")
                    .setBody(Buffer().write(JPEG).write(ByteArray(200_000)))
                    .throttleBody(1_000, 100, TimeUnit.MILLISECONDS)
            }
        }
        start(loopback, 0)
    }
    private val folder = File(
        InstrumentationRegistry.getInstrumentation().targetContext.cacheDir,
        "image-cancel-test-${System.nanoTime()}",
    ).apply { mkdirs() }

    @After
    fun tearDown() {
        server.shutdown()
        folder.deleteRecursively()
    }

    @Test
    fun cancellingTheCallerStopsTheDownload() = runBlocking {
        val trust = HandshakeCertificates.Builder().addTrustedCertificate(certificate.certificate).build()
        val okHttp = OkHttpClient.Builder()
            .proxy(Proxy.NO_PROXY)
            .dns { listOf(loopback) }
            .socketFactory(LoopbackSocketFactory(loopback, server.port, sockets))
            .sslSocketFactory(trust.sslSocketFactory(), trust.trustManager)
            .protocols(listOf(Protocol.HTTP_1_1))
            .build()
        val images = WpComApiClient(
            WpAuthenticationProvider.staticWithAuth(WpAuthentication.Bearer("test-token")),
            WpRequestExecutor(WpHttpClient.CustomOkHttpClient(okHttp), { true }),
            imageCache = ImageDiskCache(folder.path, ByteSize.Megabytes(1u)),
        ).images()
        val partial = File(folder, "partial")
        fun partialFiles() = partial.listFiles().orEmpty().toList()
        fun openConnections() = sockets.count { !it.isClosed }

        val fetch = launch(Dispatchers.IO) {
            images.fetch("https://example.com/a.jpg", PhotonOptions(PhotonSize.Width(400u), null))
        }
        withTimeout(WAIT_MS) { while (partialFiles().isEmpty()) delay(POLL_MS) }
        assertTrue(fetch.isActive)
        assertEquals(1, openConnections())
        fetch.cancelAndJoin()

        withTimeout(WAIT_MS) { while (openConnections() > 0 || partialFiles().isNotEmpty()) delay(POLL_MS) }
        assertEquals(1, requests.size)
    }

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

        override fun createSocket(host: String, port: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int): Socket =
            throw UnsupportedOperationException()
        override fun createSocket(host: InetAddress, port: Int): Socket = throw UnsupportedOperationException()
        override fun createSocket(address: InetAddress, port: Int, localAddress: InetAddress, localPort: Int): Socket =
            throw UnsupportedOperationException()
    }

    private companion object {
        val JPEG = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte(), 0, 1, 2, 3)
        const val WAIT_MS = 5_000L
        const val POLL_MS = 20L
    }
}
