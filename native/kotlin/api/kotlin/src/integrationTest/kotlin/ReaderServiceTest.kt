package rs.wordpress.api.kotlin

import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rs.wordpress.cache.kotlin.WordPressApiCache
import uniffi.wp_api.RequestMethod
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.WpComLanguage
import uniffi.wp_api.WpNetworkHeaderMap
import uniffi.wp_api.WpNetworkResponse
import uniffi.wp_mobile.ReaderException
import uniffi.wp_mobile.ReaderStream
import uniffi.wp_mobile_cache.ReaderOwner
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/** Loads a stream from stubs, as an app does. Nothing reaches a server. */
class ReaderServiceTest {
    private val page = WpNetworkResponse(
        """{"posts":[
            {"ID":2,"site_ID":123,"is_external":false,"title":"Second","date":"2026-11-18T11:00:00+00:00"},
            {"ID":1,"site_ID":123,"is_external":false,"title":"First","date":"2026-11-18T10:00:00+00:00"}
        ]}""".toByteArray(),
        200u,
        WpNetworkHeaderMap.fromMap(mapOf("Content-Type" to "application/json")),
        "",
        RequestMethod.GET,
        WpNetworkHeaderMap.empty
    )

    private fun service(cache: WordPressApiCache, owner: ReaderOwner) = WpComApiClient(
        WpAuthenticationProvider.none(),
        MockRequestExecutor(listOf(Stub({ it.url().contains("/read/sites/123/posts") }, page)))
    ).makeReaderService(cache, owner, WpComLanguage.ENGLISH)

    private fun cache() = WordPressApiCache().also { it.performMigrations() }

    @Test
    fun aRefreshedStreamShowsItsPostsUntilTheReadersDataIsRemoved() = runTest {
        val cache = cache()
        val site = ReaderStream.Site(123uL)
        val stream = service(cache, ReaderOwner.SignedOut).stream(site)

        assertEquals(2uL, stream.refresh().newPostCount)
        assertEquals(listOf("Second", "First"), stream.loadItems().map { it.post.title })

        assertTrue(cache.cache.removeReaderData(ReaderOwner.SignedOut))
        assertTrue(service(cache, ReaderOwner.SignedOut).stream(site).loadItems().isEmpty())
    }

    @Test
    fun followingNeedsAnAccount() = runTest {
        val stream = service(cache(), ReaderOwner.SignedOut).stream(ReaderStream.Following)
        assertFailsWith<ReaderException.NeedsAccount> { stream.refresh() }
    }
}
