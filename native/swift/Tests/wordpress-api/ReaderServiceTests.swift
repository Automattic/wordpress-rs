import Foundation
import Testing
import WordPressAPI
import WordPressApiCache

/// Uses the Reader service the way an app does, through `WordPressAPI` and `WordPressApiCache` only.
/// None of these calls reach a server.
@Suite
struct ReaderServiceTests {

    private func openCache() throws -> WordPressApiCache {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("reader-\(UUID().uuidString).sqlite")
        let cache = try WordPressApiCache(path: url.path)
        _ = try cache.performMigrations()
        return cache
    }

    @Test
    func aStreamThatHasNotLoadedIsEmpty() async throws {
        let cache = try openCache()
        let service: ReaderService = try WPComApiClient(authentication: .none)
            .makeReaderService(cache: cache, owner: .account(userId: 1), language: .english)

        let stream: ReaderStreamCollection = service.stream(stream: .site(siteId: 123))
        let items: [ReaderStreamItem] = try await stream.loadItems()
        #expect(items.isEmpty)
        let info: ReaderStreamInfo = try stream.info()
        #expect(info.state == .idle)
        #expect(info.hasMore == nil)
        #expect(try cache.removeReaderData(owner: .account(userId: 1)))
    }

    @Test
    func aStreamOfCardsThatHasNotLoadedIsEmpty() async throws {
        let service = try WPComApiClient(authentication: .none)
            .makeReaderService(cache: try openCache(), owner: .signedOut, language: .english)
        service.setLanguage(language: .french)

        let stream = service.stream(stream: .discover(tags: ["art"]))
        let cards: [ReaderStreamCard] = try await stream.loadCards()
        #expect(cards.isEmpty)
    }

    @Test
    func followingNeedsAnAccount() async throws {
        let service = try WPComApiClient(authentication: .none)
            .makeReaderService(cache: try openCache(), owner: .signedOut, language: .english)

        do {
            _ = try await service.stream(stream: .following).refresh()
            Issue.record("Following loaded without an account")
        } catch ReaderError.NeedsAccount {
            // Expected.
        }
    }
}
