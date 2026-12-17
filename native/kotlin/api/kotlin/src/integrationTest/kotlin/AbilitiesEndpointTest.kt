package rs.wordpress.api.kotlin

import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import uniffi.wp_api.AbilityGetSiteInfoField
import uniffi.wp_api.AbilityGetSiteInfoParams
import uniffi.wp_api.WpErrorCode
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val ABILITIES_NAMESPACE = "wp-abilities/v1"

class AbilitiesEndpointTest {
    private val client = defaultApiClient()

    /**
     * Reads the site's WordPress version, the one field `/wp/v2` publishes nowhere.
     *
     * The Abilities API arrived in WordPress 6.9 and the test server runs the version in
     * `.buildkite/pipeline.yml`'s matrix, so this asserts both sides of what the REST API
     * root's `namespaces` promises.
     */
    @Test
    fun testRunGetSiteInfoVersion() = runTest {
        val result = client.request { requestBuilder ->
            requestBuilder.abilities().runGetSiteInfo(
                params = AbilityGetSiteInfoParams(
                    fields = listOf(AbilityGetSiteInfoField.VERSION)
                )
            )
        }

        if (hasAbilitiesNamespace()) {
            val siteInfo = result.assertSuccessAndRetrieveData().data
            val version = assertNotNull(siteInfo.version)
            assertTrue(version.isNotEmpty())
            // The ability returns only the fields the request asked for.
            assertNull(siteInfo.name)
        } else {
            assert(result.wpErrorCode() is WpErrorCode.NoRoute)
        }
    }

    private suspend fun hasAbilitiesNamespace(): Boolean =
        client.request { requestBuilder -> requestBuilder.apiRoot().get() }
            .assertSuccessAndRetrieveData().data.hasNamespace(ABILITIES_NAMESPACE)
}
