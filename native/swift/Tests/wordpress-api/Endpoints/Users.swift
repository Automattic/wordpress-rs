import Foundation
import Testing
@testable import WordPressAPI
@testable import WordPressAPIInternal

struct UsersTests {

    @Test
    func testRetrieveUser() async throws {
        let response = """
              {
                "id": 1,
                "name": "User Name",
                "url": "",
                "description": "",
                "link": "https://profiles.wordpress.org/user/",
                "slug": "poliuk",
                "avatar_urls": {
                  "24": "https://secure.gravatar.com/avatar/uuid?s=24&d=mm&r=g",
                  "48": "https://secure.gravatar.com/avatar/uuid?s=48&d=mm&r=g",
                  "96": "https://secure.gravatar.com/avatar/uuid?s=96&d=mm&r=g"
                },
                "meta": [],
                "_links": {
                  "self": [
                    {
                      "href": "https://wordpress.org/wp-json/wp/v2/users/1"
                    }
                  ],
                  "collection": [
                    {
                      "href": "https://wordpress.org/wp-json/wp/v2/users"
                    }
                  ]
                }
              }
            """
        let stubs = HTTPStubs(stubs: [
            try HTTPStubs.stub(path: "/wp-json/wp/v2/users/1", with: .json(response))
        ])

        let api = try WordPressAPI(
            siteInfo: .selfHosted(
                siteUrl: ParsedUrl.parse(input: "https://wordpress.org"),
                apiRoot: ParsedUrl.parse(input: "https://wordpress.org/wp-json")
            ),
            authenticationProvider: .none(),
            languageProvider: TestLanguageProvider(),
            executor: stubs,
            middlewarePipeline: .default,
            appNotifier: nil
        )
        let user = try await api.users.retrieveWithViewContext(userId: 1)
        #expect(user.data.name == "User Name")
    }
}
