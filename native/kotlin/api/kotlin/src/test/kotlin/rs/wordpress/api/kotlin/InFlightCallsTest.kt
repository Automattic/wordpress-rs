package rs.wordpress.api.kotlin

import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class InFlightCallsTest {
    private val client = OkHttpClient()
    private var time = 0L
    private val calls = InFlightCalls { time }

    @Test
    fun cancellingARequestCancelsItsCall() {
        val call = newCall()
        calls.start("a", call)

        calls.cancel(listOf("a"))

        assertTrue(call.isCanceled())
    }

    @Test
    fun otherRequestsAreLeftRunning() {
        val call = newCall()
        calls.start("a", call)

        calls.cancel(listOf("b"))

        assertFalse(call.isCanceled())
    }

    @Test
    fun aRequestCancelledBeforeItStartsIsCancelledWhenItStarts() {
        calls.cancel(listOf("a"))
        val call = newCall()

        calls.start("a", call)

        assertTrue(call.isCanceled())
    }

    @Test
    fun anEarlyCancelIsForgottenAfterAMinute() {
        calls.cancel(listOf("a"))
        time += 61_000_000_000L
        calls.cancel(listOf("b"))
        val call = newCall()

        calls.start("a", call)

        assertFalse(call.isCanceled())
    }

    @Test
    fun aFinishedRequestIsNotCancelled() {
        val call = newCall()
        calls.start("a", call)
        calls.finish("a")

        calls.cancel(listOf("a"))

        assertFalse(call.isCanceled())
    }

    private fun newCall(): Call = client.newCall(Request.Builder().url("https://example.com/").build())
}
