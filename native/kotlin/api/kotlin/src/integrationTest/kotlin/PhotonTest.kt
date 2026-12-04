package rs.wordpress.api.kotlin

import org.junit.jupiter.api.Test
import uniffi.wp_api.PhotonOptions
import uniffi.wp_api.PhotonSize
import uniffi.wp_api.isMshotsUrl
import uniffi.wp_api.isPhotonUrl
import uniffi.wp_api.photonUrl
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class PhotonTest {
    @Test
    fun resizesAnImageThroughPhoton() {
        assertEquals(
            "https://i0.wp.com/example.com/a/b.JPG?quality=80&strip=info&w=800&ssl=1",
            photonUrl("https://example.com/a/b.JPG?w=100#top", PhotonOptions(size = PhotonSize.Width(800u)))
        )
    }

    @Test
    fun passesQualityAndCrop() {
        val options = PhotonOptions(
            size = PhotonSize.Crop(width = 300u, height = 200u),
            quality = 65u,
        )
        assertEquals(
            "https://i0.wp.com/example.com/a.png?quality=65&strip=info&resize=300,200",
            photonUrl("http://example.com/a.png", options)
        )
    }

    @Test
    fun leavesNonImagesUnchanged() {
        assertEquals(
            "https://example.com/page",
            photonUrl("https://example.com/page", PhotonOptions(size = PhotonSize.Width(800u)))
        )
    }

    @Test
    fun recognisesPhotonAndMshotsUrls() {
        assertTrue(isPhotonUrl("https://i12.wp.com/example.com/a.jpg"))
        assertFalse(isPhotonUrl("https://files.wp.com/a.jpg"))
        assertTrue(isMshotsUrl("https://s0.wp.com/mshots/v1/example.com"))
    }
}
