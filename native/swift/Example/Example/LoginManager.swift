import Foundation
import WordPressAPI
import AuthenticationServices
import SwiftUI

struct WPComOAuthCredentials {
    let clientId: UInt64
    let clientSecret: String

    static func load() -> WPComOAuthCredentials? {
        fromCredentialsFile()
    }

    private static func fromCredentialsFile() -> WPComOAuthCredentials? {
        guard let credentialsURL = Bundle.main.url(forResource: "wp_com_test_credentials", withExtension: "json") else {
            return nil
        }

        guard
            let data = try? Data(contentsOf: credentialsURL),
            let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let clientId = json["client_id"] as? UInt64,
            clientId != 0,
            let clientSecret = json["client_secret"] as? String,
            !clientSecret.isEmpty
        else {
            return nil
        }

        return WPComOAuthCredentials(clientId: clientId, clientSecret: clientSecret)
    }

}

@MainActor
final class LoginManager: ObservableObject {

    private let accountsRoot = URL.applicationSupportDirectory
    private let accountStore: AccountRepository

    private let wpComOAuthCredentials = WPComOAuthCredentials.load()
    let wpComOAuthConfiguration: OAuth2Configuration?

    @Published
    var isLoggedIn: Bool = false

    @Published
    var isLoggedInToWpCom: Bool = false

    private var selfHostedAccount: Account? {
        get throws {
            try self.accountStore.all().first { $0.isSelfHosted() }
        }
    }

    private var wpComAccount: Account? {
        get throws {
            try self.accountStore.all().first { $0.isWpCom() }
        }
    }

    let oauthRegistry = OAuth2ConfigurationStore()

    private var wpComLoginTask: Task<Void, Never>?

    init() throws {
        #if DEBUG && os(macOS) // Avoids unlocking the keychain after every build during development on Mac devices
        let keyFile = accountsRoot.appendingPathComponent("keyfile.dat") // not a security risk, no key here
        let transformer = try SecureEnclavePasswordTransformer(keyFile: keyFile)
        #else
        let transformer = try SecureEnclavePasswordTransformer(applicationName: "wordpress-rs-example")
        #endif

        if let credentials = wpComOAuthCredentials {
            let configuration = WPComApiClient.oauthConfiguration(
                clientId: credentials.clientId,
                clientSecret: credentials.clientSecret,
                redirectUri: "x-wordpress-app://oauth2-callback",
                scope: [.auth, .sites, .media, .posts]
            )

            self.wpComOAuthConfiguration = configuration
            self.oauthRegistry.addConfiguration(config: configuration)
        } else {
            self.wpComOAuthConfiguration = nil
        }

        self.accountStore = try AccountRepository(
            rootPath: accountsRoot.path(percentEncoded: false),
            passwordTransformer: transformer
        )
        self.isLoggedIn = accountStore.hasSelfHostedAccount()
        self.isLoggedInToWpCom = accountStore.hasWpComAccount()

        try self.signInToWpComFromLaunchArgumentIfNeeded()
    }

    /// A WordPress.com bearer token supplied with the `-wpcom-token <token>` launch argument, used to sign a
    /// Simulator in without the OAuth flow. See `scripts/example-app-signin.sh`.
    ///
    /// Read from the raw process arguments rather than `UserDefaults`, which parses argument values as
    /// property lists and could mangle a token containing plist syntax.
    static var launchArgumentToken: String? {
        let arguments = ProcessInfo.processInfo.arguments
        guard
            let index = arguments.firstIndex(of: "-wpcom-token"),
            arguments.indices.contains(index + 1)
        else {
            return nil
        }

        let token = arguments[index + 1].trimmingCharacters(in: .whitespacesAndNewlines)
        return token.isEmpty ? nil : token
    }

    /// Stores the `-wpcom-token` launch argument as the WordPress.com account, unless one is already signed in.
    ///
    /// Only called from `init`, so it runs at most once per process — signing out doesn't immediately sign the
    /// account back in with the still-present launch argument.
    private func signInToWpComFromLaunchArgumentIfNeeded() throws {
        guard let token = Self.launchArgumentToken, !isLoggedInToWpCom else {
            return
        }

        try setWpComLoginCredentials(to: token)
    }

    public func logInToWpCom(
        configuration: OAuth2Configuration,
        webAuthenticationSession: WebAuthenticationSession,
        blogId: WpComSiteIdentifier? = nil
    ) async throws {

        let state = UUID().uuidString

        let url = configuration.buildTokenRequestUrl(
            state: state,
            blog: blogId
        )

        let callbackUrl = try await webAuthenticationSession.authenticate(
            using: url.asURL(),
            callbackURLScheme: "x-wordpress-app"
        )

        let tokenResponse = try configuration.parseTokenResponse(
            url: callbackUrl.absoluteString,
            expectedState: state
        )

        let client = WPComApiClient(
            authentication: .none,
            languageProvider: DeviceLanguageProvider(),
            middlewarePipeline: MiddlewarePipeline(middlewares: [DebugMiddleware()])
        )

        let requestParams = configuration.buildTokenRequestParameters(code: tokenResponse.code)

        let response = try await client.oauth2.requestToken(params: requestParams)
        try self.setWpComLoginCredentials(to: response.data.accessToken)
    }

    public func hasStoredLoginCredentials() -> Bool {
        accountStore.hasSelfHostedAccount()
    }

    public func setLoginCredentials(to newValue: WpApiApplicationPasswordDetails, apiRootURL: URL) throws {
        _ = try accountStore.store(
            account: .selfHostedSite(
                id: 42,
                domain: newValue.siteUrl,
                username: newValue.userLogin,
                password: newValue.password,
                siteApiRoot: apiRootURL.absoluteString
            )
        )

        isLoggedIn = true
    }

    public func getApiRootUrl() throws -> String? {
        guard let account = try self.selfHostedAccount else {
            return nil
        }

        switch account {
        case .selfHostedSite(id: _, domain: _, username: _, password: _, let siteApiRoot):
            return siteApiRoot
        case .wpCom:
            preconditionFailure("This should never happen")
        }
    }

    public func getLoginCredentials() throws -> WpAuthentication? {
        guard let account = try self.accountStore.all().first(where: { $0.isSelfHosted() }) else {
            return nil
        }

        switch account {
        case .selfHostedSite(_, _, let username, let password, _):
            return WpAuthentication(username: username, password: password)
        case .wpCom:
            preconditionFailure("This should never happen")
        }
    }

    public func setWpComLoginCredentials(to newValue: String) throws {
        _ = try self.accountStore.store(
            account: .wpCom(
                id: 42,
                username: "",
                token: newValue,
                siteApiRoot: ""
            )
        )

        self.objectWillChange.send()
        self.isLoggedInToWpCom = true
    }

    /// The signed-in WordPress.com account's ID in the account store, which isn't its user ID.
    public func getWpComAccountID() throws -> UInt64? {
        try self.wpComAccount?.id()
    }

    public func getWpComLoginCredentials() throws -> WpAuthentication? {
        switch try self.wpComAccount {
        case .wpCom(_, _, let password, _):
            return WpAuthentication.bearer(token: password)
        case .selfHostedSite:
            preconditionFailure("This should never happen")
        case .none:
            return nil
        }
    }

    @MainActor
    public func logout() throws {
        guard let account = try self.selfHostedAccount else {
            return
        }

        try self.accountStore.remove(id: account.id())

        self.objectWillChange.send()
        self.isLoggedIn = false
    }

    @MainActor
    public func logoutWpCom() throws {
        guard let account = try self.wpComAccount else {
            return
        }

        try self.accountStore.remove(id: account.id())

        self.objectWillChange.send()
        self.isLoggedInToWpCom = false
    }
}
