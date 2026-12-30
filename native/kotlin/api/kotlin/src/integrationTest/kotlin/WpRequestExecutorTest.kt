package rs.wordpress.api.kotlin

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import okhttp3.Call
import okhttp3.EventListener
import okhttp3.Interceptor
import okhttp3.OkHttp
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okhttp3.mockwebserver.SocketPolicy
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import uniffi.wp_api.CloudflareErrorKind
import uniffi.wp_api.MediaCreateParams
import uniffi.wp_api.ReaderPageView
import uniffi.wp_api.RequestExecutionErrorReason
import uniffi.wp_api.UserListParams
import uniffi.wp_api.WpAuthentication
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.WpErrorCode
import uniffi.wp_api.defaultUserAgent
import uniffi.wp_api.readerPageViewRequest
import java.io.File
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URI
import java.nio.file.Path
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLException
import kotlin.concurrent.thread
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class WpRequestExecutorTest {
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
    fun `timeout exception is mapped to HttpTimeoutError`() = runTest {
        // Configure the mock server to not respond (causing a timeout)
        mockWebServer.enqueue(
            MockResponse()
                .setSocketPolicy(SocketPolicy.NO_RESPONSE)
        )

        // Create an OkHttp client with a very short timeout
        val client = OkHttpClient.Builder()
            .connectTimeout(100, TimeUnit.MILLISECONDS)
            .readTimeout(100, TimeUnit.MILLISECONDS)
            .writeTimeout(100, TimeUnit.MILLISECONDS)
            .build()

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(client),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        // Make a request that will timeout
        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        // Verify the error is categorized as HttpTimeoutError
        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        assertIs<RequestExecutionErrorReason.HttpTimeoutError>(
            (result as WpRequestResult.RequestExecutionFailed<*>).reason
        )
    }

    @Test
    fun `whole-call callTimeout is mapped to HttpTimeoutError, not CancellationError`() = runTest {
        // OkHttp's `callTimeout` bounds the entire call and, on expiry, cancels the call internally
        // and throws `InterruptedIOException`. Because that cancel flips `call.isCanceled()` to true,
        // the executor must classify it as a timeout *before* the `isCanceled()` cancellation check —
        // otherwise a genuine timeout would be mislabeled as a user `CancellationError`.
        mockWebServer.enqueue(
            MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE)
        )

        // Only `callTimeout` is short; leave connect/read/write at their defaults so the whole-call
        // deadline (not a socket read timeout) is what fires.
        val client = OkHttpClient.Builder()
            .callTimeout(300, TimeUnit.MILLISECONDS)
            .build()

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(client),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        assertIs<RequestExecutionErrorReason.HttpTimeoutError>(
            (result as WpRequestResult.RequestExecutionFailed<*>).reason
        )
    }

    @Test
    fun `cancelling an in-flight request via CancellableCall is mapped to CancellationError`() = runTest {
        // `CancellableCall` is only surfaced through the upload path's `onUploadStarted` callback,
        // so cancellation is exercised via a media upload. Cancelling here — before `call.execute()`
        // runs — makes OkHttp throw `IOException("Canceled")`, which must be classified as
        // `CancellationError` rather than falling through to `GenericError` (matching Swift's
        // `URLError.cancelled` handling).
        val cancellingUploadListener = object : WpRequestExecutor.UploadListener {
            override fun onProgressUpdate(uploadedBytes: Long, totalBytes: Long) {
                // Not relevant to this test.
            }

            override fun onUploadStarted(cancellableUpload: WpRequestExecutor.CancellableUpload) {
                cancellableUpload.cancel()
            }
        }

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true },
            fileResolver = ClasspathFileResolver(),
            uploadListener = cancellingUploadListener
        )

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.media().create(
                params = MediaCreateParams(title = "Cancelled upload", filePath = "test_media.jpg")
            )
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        assertIs<RequestExecutionErrorReason.CancellationError>(
            (result as WpRequestResult.RequestExecutionFailed<*>).reason
        )
    }

    @Test
    fun `a CancellationException thrown synchronously by an upload callback is mapped to CancellationError`() =
        runTest {
            // The executor runs inside UniFFI's callback scope. A `CancellationException` thrown
            // synchronously by a client callback must NOT be rethrown — UniFFI would treat it as an
            // unexpected error and panic, surfacing as an uncaught `InternalException` out of
            // `WpApiClient.request`. It must instead be classified as `CancellationError` so `request`
            // still returns a result. This guards against "fixing" the executor's catch back to a
            // `throw` (the usual Kotlin idiom), which would reintroduce that crash path.
            val throwingUploadListener = object : WpRequestExecutor.UploadListener {
                override fun onProgressUpdate(uploadedBytes: Long, totalBytes: Long) {
                    // Not relevant to this test.
                }

                override fun onUploadStarted(cancellableUpload: WpRequestExecutor.CancellableUpload) {
                    throw CancellationException("cancelled synchronously from callback")
                }
            }

            val executor = WpRequestExecutor(
                httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
                networkAvailabilityProvider = NetworkAvailabilityProvider { true },
                fileResolver = ClasspathFileResolver(),
                uploadListener = throwingUploadListener
            )

            val apiClient = WpApiClient(
                wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
                authProvider = WpAuthenticationProvider.none(),
                requestExecutor = executor
            )

            val result = apiClient.request { requestBuilder ->
                requestBuilder.media().create(
                    params = MediaCreateParams(title = "Cancelled upload", filePath = "test_media.jpg")
                )
            }

            assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
            assertIs<RequestExecutionErrorReason.CancellationError>(
                (result as WpRequestResult.RequestExecutionFailed<*>).reason
            )
        }

    @Test
    fun `cancelling the enclosing coroutine propagates cancellation instead of a RequestExecutionFailed`() =
        runBlocking {
            // Stall the response body so the request is in-flight when we cancel. Cancelling the
            // enclosing coroutine must surface as cancellation out of `WpApiClient.request`, not a
            // returned `RequestExecutionFailed`. That guarantee is caller-side: `request` catches only
            // `WpApiException`, so a `CancellationException` propagates instead of being mapped to a
            // result. The tests below check that the HTTP call itself stops too.
            mockWebServer.enqueue(
                MockResponse()
                    .setBody("[]")
                    .setBodyDelay(500, TimeUnit.MILLISECONDS)
            )

            val loggedErrors = mutableListOf<String>()
            val executor = WpRequestExecutor(
                httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
                networkAvailabilityProvider = NetworkAvailabilityProvider { true }
            )
            val apiClient = WpApiClient(
                wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
                authProvider = WpAuthenticationProvider.none(),
                requestExecutor = executor,
                errorLogger = WpRequestErrorLogger { message -> loggedErrors.add(message) }
            )

            var observedResult: WpRequestResult<*>? = null
            val job = launch(Dispatchers.IO) {
                observedResult = apiClient.request { requestBuilder ->
                    requestBuilder.users().listWithEditContext(params = UserListParams())
                }
            }

            // Block until the request reaches the server, guaranteeing the executor is mid-flight
            // before we cancel.
            assertNotNull(
                mockWebServer.takeRequest(5, TimeUnit.SECONDS),
                "request should have reached the mock server"
            )
            job.cancelAndJoin()

            // A cancelled coroutine must not produce a returned result, and cancellation must not be
            // logged as a request failure.
            assertNull(observedResult, "cancellation should not yield a returned WpRequestResult")
            assertTrue(loggedErrors.isEmpty(), "cancellation should not be logged as an error: $loggedErrors")
        }

    @Test
    fun `cancelling the enclosing coroutine cancels the HTTP call`() = runBlocking {
        // The server never answers, so the call can only end within the test's wait if it's cancelled.
        mockWebServer.enqueue(MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE))

        val callEvents = CallEventRecorder()
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = WpRequestExecutor(
                httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient.Builder().eventListener(callEvents).build()),
                networkAvailabilityProvider = NetworkAvailabilityProvider { true }
            )
        )

        val job = launch(Dispatchers.IO) {
            apiClient.request { requestBuilder ->
                requestBuilder.users().listWithEditContext(params = UserListParams())
            }
        }
        assertNotNull(mockWebServer.takeRequest(5, TimeUnit.SECONDS), "request should have reached the mock server")
        job.cancelAndJoin()

        assertTrue(callEvents.canceled.await(5, TimeUnit.SECONDS), "the HTTP call should be cancelled")
        assertTrue(callEvents.failed.await(5, TimeUnit.SECONDS), "the HTTP call should stop")
    }

    @Test
    fun `cancelling the enclosing coroutine stops an upload partway through`() = runBlocking {
        mockWebServer.enqueue(MockResponse().setBody("{}"))

        val largeFile = File.createTempFile("large-upload", ".bin").apply {
            deleteOnExit()
            writeBytes(ByteArray(1024 * 1024))
        }
        val callEvents = CallEventRecorder()
        val uploadStarted = CountDownLatch(1)
        val uploadedEverything = AtomicBoolean(false)
        val uploadListener = object : WpRequestExecutor.UploadListener {
            override fun onProgressUpdate(uploadedBytes: Long, totalBytes: Long) {
                if (uploadedBytes >= totalBytes) uploadedEverything.set(true)
                uploadStarted.countDown()
                // Holds the upload here, partway through, until the call is cancelled.
                callEvents.canceled.await(5, TimeUnit.SECONDS)
            }

            override fun onUploadStarted(cancellableUpload: WpRequestExecutor.CancellableUpload) {
                // Not relevant to this test.
            }
        }

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = WpRequestExecutor(
                httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient.Builder().eventListener(callEvents).build()),
                networkAvailabilityProvider = NetworkAvailabilityProvider { true },
                fileResolver = object : FileResolver {
                    override fun getFile(path: String): File = largeFile
                },
                uploadListener = uploadListener
            )
        )

        val job = launch(Dispatchers.IO) {
            apiClient.request { requestBuilder ->
                requestBuilder.media().create(
                    params = MediaCreateParams(title = "Cancelled upload", filePath = largeFile.path)
                )
            }
        }
        assertTrue(uploadStarted.await(5, TimeUnit.SECONDS), "the upload should have started")
        job.cancelAndJoin()

        assertTrue(callEvents.canceled.await(5, TimeUnit.SECONDS), "the upload should be cancelled")
        assertTrue(callEvents.failed.await(5, TimeUnit.SECONDS), "the upload should stop")
        assertFalse(uploadedEverything.get(), "the whole file should not have been sent")
    }

    @Test
    fun `refused connection is mapped to ConnectionError`() = runTest {
        // Reserve a port with a throwaway server, then shut it down so nothing is
        // listening — a connection to it is refused (ConnectException). That must
        // classify as ConnectionError, not the generic HttpError and not
        // NonExistentSiteError (which is reserved for DNS failures).
        val closedServer = MockWebServer()
        closedServer.start()
        val refusedUrl = closedServer.url("/wp-json")
        closedServer.shutdown()

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(refusedUrl.toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        assertIs<RequestExecutionErrorReason.ConnectionError>(
            (result as WpRequestResult.RequestExecutionFailed<*>).reason
        )
    }

    @Test
    fun `no route to host is mapped to ConnectionError`() = runTest {
        // OkHttp passes `NoRouteToHostException` through unchanged. The JVM throws it whenever
        // `connect()` fails with EHOSTUNREACH; Android does only when the client has no connect
        // timeout (with one, it throws a `ConnectException`). A real one depends on the machine's
        // network, so an interceptor throws it. No connection was made, so it must classify as
        // ConnectionError, not the generic HttpError.
        val reason = requestFailingWith(NoRouteToHostException("Host unreachable"))

        assertIs<RequestExecutionErrorReason.ConnectionError>(reason)
        assertTrue(reason.isSiteUnreachable)
        // Passed through without a prefix: the localized message already says the connection failed.
        assertEquals("Host unreachable", reason.reason)
    }

    @Test
    fun `a connection failure without a message reports the exception type`() = runTest {
        // A message-less exception must not render as the literal text "null".
        val reason = requestFailingWith(NoRouteToHostException())

        assertIs<RequestExecutionErrorReason.ConnectionError>(reason)
        assertEquals("java.net.NoRouteToHostException", reason.reason)
    }

    @Test
    fun `no route to host while the device is offline is mapped to DeviceIsOfflineError`() = runTest {
        // The address can be known without a DNS lookup (cached, or an IP address), so the connect
        // is the first thing to fail. With no network, that is the cause, not the site.
        val reason = requestFailingWith(NoRouteToHostException("Host unreachable"), networkAvailable = false)

        assertIs<RequestExecutionErrorReason.DeviceIsOfflineError>(reason)
        assertTrue(reason.isDeviceOffline)
        assertFalse(reason.isSiteUnreachable)
    }

    @Test
    fun `refused connection while the device is offline is mapped to DeviceIsOfflineError`() = runTest {
        // A real refused connection (nothing listening on the port), with the provider reporting
        // no network. Android reports most failed connects this way, including no route to host
        // when the client has a connect timeout.
        val closedServer = MockWebServer()
        closedServer.start()
        val refusedUrl = closedServer.url("/wp-json")
        closedServer.shutdown()

        val reason = requestFailingWith(url = refusedUrl.toString(), networkAvailable = false)

        assertIs<RequestExecutionErrorReason.DeviceIsOfflineError>(reason)
        assertTrue(reason.isDeviceOffline)
        assertFalse(reason.isSiteUnreachable)
    }

    @Test
    fun `a connection the server drops mid-upload is mapped to ConnectionError`(@TempDir tempDir: Path) = runTest {
        // The server closes the socket partway through the request body, so the next write fails
        // with a `SocketException` ("Broken pipe" or "Connection reset").
        mockWebServer.enqueue(MockResponse().setSocketPolicy(SocketPolicy.DISCONNECT_DURING_REQUEST_BODY))

        val reason = uploadFailing(largeFile(tempDir))

        assertIs<RequestExecutionErrorReason.ConnectionError>(reason)
    }

    @Test
    fun `a connection dropped mid-upload while the device is offline is mapped to DeviceIsOfflineError`(
        @TempDir tempDir: Path
    ) = runTest {
        // Losing the network mid-upload ("Software caused connection abort" on Android) can't be
        // reproduced here, so the server drops the connection and the provider reports no network.
        mockWebServer.enqueue(MockResponse().setSocketPolicy(SocketPolicy.DISCONNECT_DURING_REQUEST_BODY))

        val reason = uploadFailing(largeFile(tempDir), networkAvailable = false)

        assertIs<RequestExecutionErrorReason.DeviceIsOfflineError>(reason)
    }

    @Test
    fun `cancelling an upload mid-transfer is mapped to CancellationError`(@TempDir tempDir: Path) = runTest {
        // Cancelling closes the socket, so the next write throws `SocketException: Socket closed`.
        // It must not be reported as a dropped connection.
        mockWebServer.enqueue(MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE))
        val cancelOnFirstProgress = object : WpRequestExecutor.UploadListener {
            private var upload: WpRequestExecutor.CancellableUpload? = null

            override fun onUploadStarted(cancellableUpload: WpRequestExecutor.CancellableUpload) {
                upload = cancellableUpload
            }

            override fun onProgressUpdate(uploadedBytes: Long, totalBytes: Long) {
                upload?.cancel()
                upload = null
            }
        }

        val reason = uploadFailing(largeFile(tempDir), uploadListener = cancelOnFirstProgress)

        assertIs<RequestExecutionErrorReason.CancellationError>(reason)
    }

    @Test
    fun `an SSLException after the TLS handshake is mapped to ConnectionError`() = runTest {
        // Android reports a connection reset on an HTTPS connection as a plain `SSLException`; the JVM
        // reports it as a `SocketException`. A network interceptor runs once the handshake is done,
        // so it throws Android's exception at the point a real one would occur.
        val message = "Read error: ssl=0x7b: I/O error during system call, Connection reset by peer"
        httpsServer().use { server ->
            server.enqueue(MockResponse())

            val client = trustingClient().newBuilder().addNetworkInterceptor { throw SSLException(message) }.build()
            val reason = requestFailingWith(client = client, url = server.url("/wp-json").toString())

            assertIs<RequestExecutionErrorReason.ConnectionError>(reason)
            assertEquals(message, reason.reason)
        }
    }

    @Test
    fun `an SSLException during the TLS handshake stays GenericError`() = runTest {
        // An HTTPS request to a server that only speaks plain HTTP. The JVM fails the handshake with a
        // plain `SSLException`, not an `SSLHandshakeException`, so it must not be read as a dropped
        // connection. Bound to 127.0.0.1 and addressed by IP, so a refused IPv6 attempt can't take
        // the exception's place.
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            val replyInPlainHttp = thread {
                server.accept().use { socket ->
                    socket.getInputStream().read(ByteArray(1024))
                    val reply = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n"
                    socket.getOutputStream().write(reply.toByteArray())
                    socket.getOutputStream().flush()
                    Thread.sleep(500)
                }
            }

            val reason = requestFailingWith(url = "https://127.0.0.1:${server.localPort}/wp-json")

            assertIs<RequestExecutionErrorReason.GenericError>(reason)
            replyInPlainHttp.join()
        }
    }

    @Test
    fun `a certificate the client doesn't trust stays GenericError`() = runTest {
        // The handshake fails with an `SSLHandshakeException`, which must not be read as a dropped
        // connection. Addressed by IP, so a refused IPv6 attempt can't take the exception's place.
        httpsServer().use { server ->
            val url = server.url("/wp-json").newBuilder().host("127.0.0.1").build()

            val reason = requestFailingWith(url = url.toString())

            assertIs<RequestExecutionErrorReason.GenericError>(reason)
        }
    }

    private fun largeFile(directory: Path): File =
        directory.resolve("large-upload.bin").toFile().apply { writeBytes(ByteArray(8 * 1024 * 1024)) }

    private suspend fun uploadFailing(
        file: File,
        networkAvailable: Boolean = true,
        uploadListener: WpRequestExecutor.UploadListener? = null
    ): RequestExecutionErrorReason {
        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { networkAvailable },
            uploadListener = uploadListener
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.media().create(params = MediaCreateParams(title = "Upload", filePath = file.path))
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        return result.reason
    }

    private val localhostCertificate = HeldCertificate.Builder().addSubjectAlternativeName("localhost").build()

    private fun httpsServer(): MockWebServer = MockWebServer().apply {
        val certificates = HandshakeCertificates.Builder().heldCertificate(localhostCertificate).build()
        useHttps(certificates.sslSocketFactory(), false)
        start()
    }

    private fun trustingClient(): OkHttpClient {
        val certificates = HandshakeCertificates.Builder()
            .addTrustedCertificate(localhostCertificate.certificate)
            .build()
        return OkHttpClient.Builder()
            .sslSocketFactory(certificates.sslSocketFactory(), certificates.trustManager)
            .build()
    }

    private suspend fun requestFailingWith(
        exception: IOException? = null,
        url: String = mockWebServer.url("/wp-json").toString(),
        networkAvailable: Boolean = true,
        client: OkHttpClient = OkHttpClient.Builder().apply {
            if (exception != null) addInterceptor { throw exception }
        }.build()
    ): RequestExecutionErrorReason {

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(client),
            networkAvailabilityProvider = NetworkAvailabilityProvider { networkAvailable }
        )

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(url).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        return result.reason
    }

    @Test
    fun `a file that fails while its bytes are read is mapped to MediaFileUnreadable`() = runTest {
        // A file that passes the pre-upload check (`exists()`/`isFile`/`canRead()`) but then fails
        // when OkHttp reads its bytes to stream the body — e.g. deleted after the check, or a storage
        // read error. This drives the whole executor -> caller chain that `MediaFileRequestBodyTest`
        // only covers in isolation: `MediaFileRequestBody` tags the read failure as
        // `MediaFileUnreadableException`, `executeRequestSafely` catches it *before* the generic
        // `IOException`, and it surfaces as `WpRequestResult.MediaFileUnreadable` carrying the path.
        // Guards against dropping/reordering that catch, which would re-drop it to `GenericError`.
        // The body write fails before any response is read, so an enqueued response is never used —
        // it only keeps a regression that lets the request complete from blocking on an empty queue.
        mockWebServer.enqueue(MockResponse())

        val filePath = "/tmp/wp-rs-test/gone-after-check.jpg"
        // Lies about being present and readable so `canBeUploaded()` passes, but points at a path with
        // no file, so okio's `file.source()` throws `FileNotFoundException` exactly where OkHttp
        // streams the request body — a deterministic, uid-independent stand-in for a mid-upload read
        // failure (a genuine one is a non-deterministic TOCTOU race against the pre-upload check).
        val unreadableFileResolver = object : FileResolver {
            override fun getFile(path: String): File = object : File(filePath) {
                override fun exists() = true
                override fun isFile() = true
                override fun canRead() = true
                override fun length() = 8L
            }
        }

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true },
            fileResolver = unreadableFileResolver
        )

        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.media().create(
                params = MediaCreateParams(title = "Unreadable upload", filePath = filePath)
            )
        }

        assertIs<WpRequestResult.MediaFileUnreadable<*>>(result)
        assertEquals(filePath, (result as WpRequestResult.MediaFileUnreadable<*>).filePath)
    }

    @Test
    fun `a missing upload file is mapped to MediaFileNotFound`() = runTest {
        val result = uploadResult(File("/tmp/wp-rs-test/${java.util.UUID.randomUUID()}/missing.jpg"))

        assertIs<WpRequestResult.MediaFileNotFound<*>>(result)
    }

    @Test
    fun `a directory at the upload path is mapped to MediaFileUnreadable`() = runTest {
        // Regression test for #1558: something is at the path, so "not found" is wrong — and the
        // Swift executor reports `MediaFileUnreadable` for the same input.
        val directory = kotlin.io.path.createTempDirectory().toFile()
        try {
            assertIs<WpRequestResult.MediaFileUnreadable<*>>(uploadResult(directory))
        } finally {
            directory.delete()
        }
    }

    @Test
    fun `an upload file without read permission is mapped to MediaFileUnreadable`() = runTest {
        // Regression test for #1558. `canRead()` is stubbed rather than using `chmod 000`, which is
        // bypassed when tests run as root (common in CI).
        val file = File.createTempFile("unreadable", ".jpg")
        try {
            val unreadable = object : File(file.path) {
                override fun canRead() = false
            }
            assertIs<WpRequestResult.MediaFileUnreadable<*>>(uploadResult(unreadable))
        } finally {
            file.delete()
        }
    }

    /** Uploads [file] through the executor, which fails its pre-upload check before any request. */
    private suspend fun uploadResult(file: File): WpRequestResult<*> {
        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true },
            fileResolver = object : FileResolver {
                override fun getFile(path: String): File = file
            }
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )
        return apiClient.request { requestBuilder ->
            requestBuilder.media().create(params = MediaCreateParams(title = "Upload", filePath = file.path))
        }
    }

    /**
     * OkHttp only requests `http` and `https` addresses. Anything else must fail the request with
     * `GenericError` (as reqwest and the Swift executor do), not escape the UniFFI callback as
     * OkHttp's `IllegalArgumentException`, which makes `WpApiClient.request` throw an `InternalException`.
     */
    @Test
    fun `a non-web address is mapped to GenericError`() = runTest {
        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(NON_WEB_API_ROOT).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        assertIs<RequestExecutionErrorReason.GenericError>(
            (result as WpRequestResult.RequestExecutionFailed<*>).reason
        )
    }

    @Test
    fun `an upload to a non-web address is mapped to GenericError`() = runTest {
        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true },
            fileResolver = ClasspathFileResolver()
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(NON_WEB_API_ROOT).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.media().create(
                params = MediaCreateParams(title = "Non-web upload", filePath = "test_media.jpg")
            )
        }

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        assertIs<RequestExecutionErrorReason.GenericError>(
            (result as WpRequestResult.RequestExecutionFailed<*>).reason
        )
    }

    /**
     * Cloudflare only sends its JSON error body when the request carries `Accept-Encoding`
     * alongside `Accept: application/json`. OkHttp adds `Accept-Encoding` itself; this guards
     * against anything removing it, and checks the Kotlin path classifies the JSON body.
     */
    @Test
    fun `a Cloudflare JSON error is mapped to CloudflareError`() = runTest {
        mockWebServer.enqueue(
            MockResponse()
                .setResponseCode(522)
                .setHeader("Content-Type", "application/json; charset=utf-8")
                .setHeader("Server", "cloudflare")
                .setHeader("CF-RAY", "a50c80a41cb4ff4c-SEA")
                .setHeader("Retry-After", "120")
                .setBody(
                    """{"title":"Error 522: Connection timed out","status":522,""" +
                        """"error_code":522,"error_category":"origin",""" +
                        """"ray_id":"a50c80a41cb4ff4c","cloudflare_error":true,"retry_after":120}"""
                )
        )

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        val request = mockWebServer.takeRequest()
        assertEquals("application/json", request.getHeader("Accept"))
        assertNotNull(request.getHeader("Accept-Encoding"))

        assertIs<WpRequestResult.RequestExecutionFailed<*>>(result)
        val reason = (result as WpRequestResult.RequestExecutionFailed<*>).reason
        assertIs<RequestExecutionErrorReason.CloudflareError>(reason)
        assertEquals(CloudflareErrorKind.ORIGIN_TIMEOUT, reason.kind)
        assertEquals(522u, reason.cloudflareCode)
        assertEquals("a50c80a41cb4ff4c", reason.rayId)
        assertEquals(120uL, reason.retryAfter)
    }

    /**
     * A non-ASCII header value must reach the site as UTF-8, as reqwest sends it. OkHttp's `addHeader`
     * throws for one, and `WpApiClient.request` then throws an `InternalException`.
     */
    @Test
    fun `a nonce with a byte-order mark is sent as UTF-8`() = runTest {
        // An example nonce with a byte-order mark at the start.
        val nonce = "\uFEFFabc123def0"
        mockWebServer.enqueue(MockResponse().setResponseCode(200).setBody("[]"))

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.staticWithAuth(WpAuthentication.Nonce(nonce = nonce)),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        assertEquals(nonce, mockWebServer.takeRequest().getHeader("X-WP-Nonce"))
        assertIs<WpRequestResult.Success<*>>(result)
    }

    @Test
    fun `an upload with a non-ASCII token is sent as UTF-8`() = runTest {
        mockWebServer.enqueue(
            MockResponse()
                .setResponseCode(401)
                .setHeader("Content-Type", "application/json; charset=UTF-8")
                .setBody(
                    """{"code":"rest_not_logged_in","message":"You are not currently logged in.",""" +
                        """"data":{"status":401}}"""
                )
        )

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true },
            fileResolver = ClasspathFileResolver()
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.staticWithAuth(WpAuthentication.Bearer(token = "tökén")),
            requestExecutor = executor
        )

        val result = apiClient.request { requestBuilder ->
            requestBuilder.media().create(
                params = MediaCreateParams(title = "Non-ASCII token", filePath = "test_media.jpg")
            )
        }

        assertEquals("Bearer tökén", mockWebServer.takeRequest().getHeader("Authorization"))
        assertIs<WpRequestResult.WpError<*>>(result)
        assertIs<WpErrorCode.Unauthorized>((result as WpRequestResult.WpError<*>).errorCode)
    }

    @Test
    fun `a relative link resolves against where a redirect ended`() = runTest {
        // The homepage at `/start` redirects to `/blog/`, whose `Link` header is relative.
        val home = mockWebServer.url("/blog").toString()
        val apiRoot = """{"name":"Site","description":"","url":"$home","home":"$home","gmt_offset":0,""" +
            """"timezone_string":"","namespaces":["wp/v2"],"authentication":{"application-passwords":""" +
            """{"endpoints":{"authorization":"$home/wp-admin/authorize-application.php"}}},"routes":{}}"""
        mockWebServer.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse = when (request.path) {
                "/start" -> MockResponse().setResponseCode(301).setHeader("Location", "/blog/")
                "/blog/" -> MockResponse().setHeader("Link", "<wp-json/>; rel=\"https://api.w.org/\"")
                "/blog/wp-json/" -> MockResponse().setHeader("Content-Type", "application/json").setBody(apiRoot)
                else -> MockResponse().setResponseCode(404)
            }
        }

        // Discovery also tries `https://` on this port. MockWebServer only speaks plain HTTP, and a TLS
        // handshake with it can stall until the read timeout, so refuse it, like a site without HTTPS.
        val refuseHttps = Interceptor { chain ->
            if (chain.request().url.isHttps) throw ConnectException("This test site has no HTTPS")
            chain.proceed(chain.request())
        }
        val result = WpLoginClient(listOf(refuseHttps), NetworkAvailabilityProvider { true })
            .apiDiscovery(mockWebServer.url("/start").toString())

        assertIs<ApiDiscoveryResult.Success>(result)
        assertEquals(mockWebServer.url("/blog/wp-json/").toString(), result.success.apiRootUrl.url())
    }

    /**
     * A Reader page view is sent with the app's `User-Agent`, because a site's stats don't count a
     * view sent with the library's.
     */
    @Test
    fun `a request that names its own User-Agent is sent with only that one`() = runTest {
        val appUserAgent = "Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 Mobile wp-android/26.4"
        mockWebServer.enqueue(MockResponse().setResponseCode(200))
        val pageView = assertNotNull(
            readerPageViewRequest(
                ReaderPageView(
                    siteId = 3584907uL,
                    postId = 1L,
                    siteUrl = "https://en.blog.wordpress.com",
                    siteIsPrivate = false,
                    userAgent = appUserAgent
                )
            )
        )
        // Header names reach the executor in lower case, so this also checks that the name is matched
        // regardless of case.
        assertEquals(listOf(appUserAgent), pageView.headerMap().toMap()["user-agent"])

        // The view goes to WordPress.com's pixel; send it to the mock server instead.
        val client = OkHttpClient.Builder()
            .addInterceptor { chain ->
                chain.proceed(chain.request().newBuilder().url(mockWebServer.url("/g.gif")).build())
            }
            .build()
        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(client),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )

        executor.execute(pageView)

        assertEquals(listOf(appUserAgent), mockWebServer.takeRequest().headers.values("User-Agent"))
    }

    @Test
    fun `a request that names no User-Agent is sent with only the library's`() = runTest {
        mockWebServer.enqueue(MockResponse().setResponseCode(200).setBody("[]"))

        val executor = WpRequestExecutor(
            httpClient = WpHttpClient.CustomOkHttpClient(OkHttpClient()),
            networkAvailabilityProvider = NetworkAvailabilityProvider { true }
        )
        val apiClient = WpApiClient(
            wpOrgSiteApiRootUrl = URI(mockWebServer.url("/wp-json").toString()).toURL(),
            authProvider = WpAuthenticationProvider.none(),
            requestExecutor = executor
        )

        apiClient.request { requestBuilder ->
            requestBuilder.users().listWithEditContext(params = UserListParams())
        }

        assertEquals(
            listOf(defaultUserAgent("kotlin-okhttp/${OkHttp.VERSION}")),
            mockWebServer.takeRequest().headers.values("User-Agent")
        )
    }

    /**
     * Resolves media fixtures (e.g. `test_media.jpg`) from the test classpath so uploads can be
     * built without touching the real filesystem layout.
     */
    private class ClasspathFileResolver : FileResolver {
        override fun getFile(path: String): File? =
            this::class.java.classLoader?.getResource(path)?.file?.let { File(it) }
    }

    private class CallEventRecorder : EventListener() {
        val canceled = CountDownLatch(1)
        val failed = CountDownLatch(1)

        override fun canceled(call: Call) = canceled.countDown()

        override fun callFailed(call: Call, ioe: IOException) = failed.countDown()
    }

    private companion object {
        // Has a path, so the request reaches the executor. `data:,` would not (#1781).
        const val NON_WEB_API_ROOT = "file:///tmp/wp-json"
    }
}
