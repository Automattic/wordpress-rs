import Foundation
import WordPressAPI

extension WordPressAPI {

    static func instance(loginManager: LoginManager) async throws -> WordPressAPI {

        guard let defaultSiteUrl = try await loginManager.getApiRootUrl() else {
            throw CocoaError(.validationMissingMandatoryProperty)
        }

        let apiRootUrl = try ParsedUrl.parse(input: defaultSiteUrl)

        guard let loginCredentials = try await loginManager.getLoginCredentials() else {
            throw CocoaError(.xpcConnectionInvalid)
        }

        let siteUrl = try ParsedUrl.parse(input: apiRootUrl.asURL().deletingLastPathComponent().absoluteString)
        return WordPressAPI(
            urlSession: .shared,
            siteInfo: .selfHosted(
                siteUrl: siteUrl,
                apiRoot: apiRootUrl
            ),
            authentication: loginCredentials,
            languageProvider: DeviceLanguageProvider(),
            middlewarePipeline: MiddlewarePipeline(middlewares: [
                DebugMiddleware()
            ])
        )
    }

}

/// The device's first preferred language, if WordPress.com has it.
///
/// `Locale.current` has the language the app is shown in, which is always English here because this app
/// has no other localization.
final class DeviceLanguageProvider: WpLanguageProvider {
    func languagePreference() -> WpLanguagePreference {
        let locale = Locale.preferredLanguages.first.map(Locale.init(identifier:))
        return WpLanguagePreference(language: locale.flatMap(WPComLanguage.init(locale:)))
    }
}

extension WPComApiClient {
    static func instance(loginManager: LoginManager) async throws -> WPComApiClient {
        guard let loginCredentials = try await loginManager.getWpComLoginCredentials() else {
            preconditionFailure("Don't access `globalInstance` unless you're logged into WP.com")
        }

        return WPComApiClient(
            authentication: loginCredentials,
            languageProvider: DeviceLanguageProvider(),
            middlewarePipeline: MiddlewarePipeline(middlewares: [
                DebugMiddleware()
            ])
        )
    }
}
