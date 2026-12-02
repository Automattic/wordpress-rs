package rs.wordpress.api.kotlin

import uniffi.wp_api.RequestExecutionErrorReason
import uniffi.wp_api.requestExecutionErrorReasonIsDeviceOffline
import uniffi.wp_api.requestExecutionErrorReasonIsSiteUnreachable

/**
 * Extension properties for classifying connectivity failures.
 *
 * The request executor maps the underlying platform errors onto
 * [RequestExecutionErrorReason.NonExistentSiteError],
 * [RequestExecutionErrorReason.ConnectionError], and
 * [RequestExecutionErrorReason.DeviceIsOfflineError]. These properties expose
 * those distinctions without requiring callers to match the variants themselves.
 *
 * The reason is available as `reason` on `WpRequestResult.RequestExecutionFailed`
 * and on `WpApiException.RequestExecutionFailed`.
 */

/**
 * Whether the site couldn't be reached: its host did not resolve
 * ([RequestExecutionErrorReason.NonExistentSiteError]), or the connection to it
 * failed ([RequestExecutionErrorReason.ConnectionError]).
 *
 * For a DNS failure, or a connection that couldn't be established, this is
 * portable: every executor classifies both the same way. To tell them apart — a
 * domain that doesn't resolve vs. a server that's down — match the two variants
 * directly.
 *
 * On Kotlin, [RequestExecutionErrorReason.ConnectionError] also covers a
 * connection that broke after it opened, such as a reset mid-upload, so this is
 * `true` for that too. The request may then already have reached the server.
 * Other executors report such a break as a different variant.
 *
 * Distinct from [isDeviceOffline]: this indicates a problem reaching *this
 * particular site*, not a loss of device connectivity. A connect timeout is not
 * included (it stays [RequestExecutionErrorReason.HttpTimeoutError]); a malformed
 * site URL never reaches this predicate either — it surfaces as
 * `WpApiException.SiteUrlParsingException`.
 */
val RequestExecutionErrorReason.isSiteUnreachable: Boolean
    get() = requestExecutionErrorReasonIsSiteUnreachable(this)

/**
 * Whether the request failed because the device has no network connection.
 *
 * Distinct from [isSiteUnreachable]: the site itself may be perfectly healthy.
 *
 * This is only reported when the [NetworkAvailabilityProvider] supplied to the
 * executor reports the device offline, and only when a DNS lookup fails or the
 * executor would otherwise report a
 * [RequestExecutionErrorReason.ConnectionError]. It is therefore best-effort:
 * with no real provider wired in (the default reports the device as always
 * available) this never returns `true`, and a request that times out after the
 * device goes offline is not detected here either.
 */
val RequestExecutionErrorReason.isDeviceOffline: Boolean
    get() = requestExecutionErrorReasonIsDeviceOffline(this)
