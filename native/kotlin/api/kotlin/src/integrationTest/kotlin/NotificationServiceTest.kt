package rs.wordpress.api.kotlin

import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rs.wordpress.cache.kotlin.WordPressApiCache
import uniffi.wp_api.NotificationTab
import uniffi.wp_api.RequestMethod
import uniffi.wp_api.WpAuthenticationProvider
import uniffi.wp_api.WpComLanguage
import uniffi.wp_api.WpNetworkHeaderMap
import uniffi.wp_api.WpNetworkResponse
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** Syncs an invented account's notes from stubs, as an app does. Nothing reaches a server. */
class NotificationServiceTest {
    private fun json(body: String) = WpNetworkResponse(
        body.toByteArray(),
        200u,
        WpNetworkHeaderMap.fromMap(mapOf("Content-Type" to "application/json")),
        "",
        RequestMethod.GET,
        WpNetworkHeaderMap.empty
    )

    private val hashes = json(
        """{"last_seen_time":1800000000,"notes":[{"id":10000000002,"note_hash":2},{"id":10000000001,"note_hash":1}]}"""
    )
    private val newest = json(
        """{"last_seen_time":1800000000,"notes":[
            {"id":10000000002,"type":"like","read":0,"timestamp":"2027-01-15T08:00:02+00:00",
             "icon":"","noticon":"","url":"","note_hash":2,"subject":[]},
            {"id":10000000001,"type":"comment","read":1,"timestamp":"2027-01-15T08:00:01+00:00",
             "icon":"","noticon":"","url":"","note_hash":1,"subject":[]}
        ]}"""
    )

    private val executor = MockRequestExecutor(
        listOf(
            Stub({ it.url().contains("fields=id%2Cnote_hash") }, hashes),
            Stub({ it.url().contains("/notifications?") }, newest),
        )
    )

    @Test
    fun aSyncedNoteShowsInItsTabsUntilItIsRemoved() = runTest {
        val cache = WordPressApiCache()
        cache.performMigrations()
        val service = WpComApiClient(WpAuthenticationProvider.none(), executor)
            .makeNotificationService(cache, 1uL, WpComLanguage.ENGLISH)
        fun shown(tab: NotificationTab) = service.cachedNotes(tab).map { it.id }

        assertEquals(2uL, service.sync(NotificationTab.ALL).downloadedCount)
        assertEquals(listOf(10_000_000_002uL, 10_000_000_001uL), shown(NotificationTab.ALL))
        assertEquals(listOf(10_000_000_002uL), shown(NotificationTab.UNREAD))
        assertEquals(listOf(10_000_000_001uL), shown(NotificationTab.COMMENTS))
        assertTrue(shown(NotificationTab.SUBSCRIBERS).isEmpty())

        assertTrue(service.removeNote(10_000_000_002uL))
        assertFalse(service.removeNote(10_000_000_002uL))
        assertTrue(shown(NotificationTab.UNREAD).isEmpty())
    }
}
