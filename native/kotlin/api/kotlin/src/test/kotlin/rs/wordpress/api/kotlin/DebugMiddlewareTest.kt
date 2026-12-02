package rs.wordpress.api.kotlin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DebugMiddlewareTest {

    @Test
    fun secretsInAJsonBodyAreNotPrinted() {
        val body = """
            {"access_token":"$SECRET","token_type":"bearer","blog_id":"1",
             "nested":{"password" : "$SECRET","name":"Example"},
             "items":[{"refresh_token":"$SECRET"}],"expires_token":12345,
             "message":"has \"quotes\" and a password: in it"}
        """.trimIndent()

        val output = lines(body = body).joinToString("\n")

        assertFalse(output, output.contains(SECRET))
        assertFalse(output, output.contains("12345"))
        assertTrue(output, output.contains("\"access_token\":\"REDACTED\""))
        assertTrue(output, output.contains("\"password\" : \"REDACTED\""))
        assertTrue(output, output.contains("\"blog_id\":\"1\""))
        assertTrue(output, output.contains("\"name\":\"Example\""))
        assertTrue(output, output.contains("""has \"quotes\" and a password: in it"""))
    }

    @Test
    fun aBodyThatIsNotJsonIsPrintedAsItIs() {
        val body = "<html><body>Not found</body></html>"
        assertEquals(body, redactJsonSecrets(body))
    }

    @Test
    fun theRestOfTheRequestIsStillPrinted() {
        val output = lines()

        assertEquals(
            listOf(
                "WpDebug: ===== REQUEST =====",
                "WpDebug: GET https://example.com/wp-json/wp/v2/posts?per_page=1",
                "WpDebug: --- Request Headers ---",
                "WpDebug: ===== RESPONSE =====",
                "WpDebug: Status: 200",
                "WpDebug: --- Response Headers ---",
                "WpDebug: --- Response Body ---",
                "WpDebug: []",
                "WpDebug: ===================="
            ),
            output
        )
    }

    // No headers: the header rule is in the native library, which unit tests don't load.
    private fun lines(body: String = "[]") = debugLogLines(
        method = "GET",
        url = "https://example.com/wp-json/wp/v2/posts?per_page=1",
        requestHeaders = emptyMap(),
        statusCode = 200u,
        responseHeaders = emptyMap(),
        body = body
    )

    companion object {
        private const val SECRET = "not-a-real-token"
    }
}
