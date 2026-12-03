package rs.wordpress.api.kotlin

import uniffi.wp_api.RequestContext
import uniffi.wp_api.RequestExecutor
import uniffi.wp_api.WpApiMiddleware
import uniffi.wp_api.WpNetworkRequest
import uniffi.wp_api.WpNetworkResponse
import uniffi.wp_api.WpRequestUrlLogDetail
import uniffi.wp_api.redactHeaderValueForLog
import uniffi.wp_api.redactJsonBodyForLog
import uniffi.wp_api.redactRequestUrlForLog

/**
 * Used in a middleware pipeline to print each request and its response to standard error, which
 * Android sends to the log. For debugging only: don't add it to a release build.
 *
 * It leaves out what grants access to an account:
 * - The value of a header that carries a credential, such as `Authorization` or `Cookie`, on the
 *   request and on the response. The header's name is printed, with `REDACTED` in place of its
 *   value (see `redactHeaderValueForLog`).
 * - In the URL: user name and password, the fragment, and the value of any query parameter whose
 *   name marks it as a secret, such as `token` or `password` (see `redactRequestUrlForLog`).
 * - In a JSON response body: the value of any member whose name marks it as a secret, such as
 *   `access_token` or `password` (see `redactJsonBodyForLog`). A JSON body is printed compactly.
 *   A body that starts with `{` or `[` but doesn't parse is printed as its size only, and so is
 *   any other body that may contain a JSON object, such as one after a PHP notice.
 *
 * It still prints everything else as it was sent or received, which can include personal data:
 * the rest of the query, any other response body, and every other header and member.
 * The request body is not printed.
 */
class DebugMiddleware : WpApiMiddleware {
    override suspend fun process(
        requestExecutor: RequestExecutor,
        response: WpNetworkResponse,
        request: WpNetworkRequest,
        context: RequestContext?
    ): WpNetworkResponse {
        debugLogLines(request, response).forEach { line -> System.err.println("$TAG: $line") }
        return response
    }
}

private const val TAG = "WpDebug"

private fun debugLogLines(request: WpNetworkRequest, response: WpNetworkResponse): List<String> =
    buildList {
        add("===== REQUEST =====")
        add("${request.method()} ${redactRequestUrlForLog(request.url(), WpRequestUrlLogDetail.FULL)}")
        add("--- Request Headers ---")
        addAll(headerLines(request.headerMap().toMap()))
        add("===== RESPONSE =====")
        add("Status: ${response.statusCode}")
        add("--- Response Headers ---")
        addAll(headerLines(response.responseHeaderMap.toMap()))
        add("--- Response Body ---")
        add(redactJsonBodyForLog(String(response.body)))
        add("====================")
    }

private fun headerLines(headers: Map<String, List<String>>): List<String> =
    headers.flatMap { (name, values) ->
        values.map { value -> "  $name: ${redactHeaderValueForLog(name, value)}" }
    }
