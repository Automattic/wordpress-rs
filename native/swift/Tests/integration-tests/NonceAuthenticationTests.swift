import Foundation
import WordPressAPI
import WordPressAPIInternal
import Testing

@Suite(.serialized)
struct NonceAuthenticationTests {

    @Test
    func success() async throws {
        let credentials = TestCredentials.instance()
        let client = WordPressLoginClient(urlSession: .init(configuration: .ephemeral))
        let details = try await client.details(ofSite: credentials.siteUrl)
        let api = try await client.authenticateTemporarily(
            username: credentials.adminUsername,
            password: credentials.adminAccountPassword,
            details: details,
            languageProvider: TestLanguageProvider()
        )
        let loggedIn = try await api.users.retrieveMeWithEditContext().data.username
        #expect(loggedIn == credentials.adminUsername)
    }

    @Test
    func signInWithADifferentUser() async throws {
        let credentials = TestCredentials.instance()
        let client = WordPressLoginClient(urlSession: .init(configuration: .ephemeral))
        let details = try await client.details(ofSite: credentials.siteUrl)

        // Given the URLSession is already signed in with the admin account.
        let api = try await client.authenticateTemporarily(
            username: credentials.adminUsername,
            password: credentials.adminAccountPassword,
            details: details,
            languageProvider: TestLanguageProvider()
        )
        let loggedIn = try await api.users.retrieveMeWithEditContext().data.username
        #expect(loggedIn == credentials.adminUsername)

        // When sign in with another account, an error should be returned.
        await #expect(throws: NonceRetrievalError.AlreadyLoggedIn(username: credentials.adminUsername)) {
            _ = try await client.authenticateTemporarily(
                username: credentials.authorUsername,
                password: credentials.authorPassword,
                details: details,
                languageProvider: TestLanguageProvider()
            )
        }
    }

    @Test
    func cookiesNonceAuth() async throws {
        let credentials = TestCredentials.instance()
        let client = WordPressLoginClient(urlSession: .init(configuration: .ephemeral))
        let details = try await client.details(ofSite: credentials.siteUrl)
        let api = WordPressAPI(
            urlSession: .init(configuration: .ephemeral),
            details: details,
            username: credentials.adminUsername,
            password: credentials.adminAccountPassword,
            languageProvider: TestLanguageProvider()
        )

        let loggedIn = try await api.users.retrieveMeWithEditContext().data.username
        #expect(loggedIn == credentials.adminUsername)
    }

    @Test
    func cookiesNonceAuthWithoutURLDiscovery() async throws {
        let credentials = TestCredentials.instance()
        let api = WordPressAPI(
            urlSession: .init(configuration: .ephemeral),
            siteUrl: credentials.siteURL,
            apiRootUrl: credentials.apiRootURL,
            username: credentials.adminUsername,
            password: credentials.adminAccountPassword,
            languageProvider: TestLanguageProvider()
        )

        let loggedIn = try await api.users.retrieveMeWithEditContext().data.username
        #expect(loggedIn == credentials.adminUsername)
    }

}
