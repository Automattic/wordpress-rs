import Foundation
import Testing
import WordPressAPI

struct ActivityLogStyledRunsTests {

    // "😀 Example Plugin updated, Example Theme activated": a plugin in italics, then a theme.
    let content = ActivityLogContent(
        text: "😀 Example Plugin updated, Example Theme activated",
        ranges: [
            ActivityLogRange(
                kind: .plugin,
                indices: ActivityLogIndices(start: 3, end: 17),
                slug: "example-plugin",
                siteSlug: "example.wordpress.com"
            ),
            ActivityLogRange(kind: .italic, indices: ActivityLogIndices(start: 3, end: 17)),
            ActivityLogRange(
                kind: .theme,
                indices: ActivityLogIndices(start: 27, end: 40),
                uri: "https://example.com/themes/example-theme",
                slug: "example-theme"
            ),
            // Ends past the text, which must not fail.
            ActivityLogRange(kind: .bold, indices: ActivityLogIndices(start: 41, end: 90))
        ]
    )

    // `AttributedString` has no `inlinePresentationIntent` in Linux's Foundation.
    #if !os(Linux)
    @Test
    func buildsAttributedText() throws {
        var text = AttributedString()
        for run in content.styledRuns {
            var part = AttributedString(run.text)
            if run.styles.contains(.italic) {
                part.inlinePresentationIntent = .emphasized
            }
            text.append(part)
        }

        #expect(String(text.characters) == content.text)
        let plugin = try #require(text.range(of: "Example Plugin"))
        #expect(text[plugin].inlinePresentationIntent == .emphasized)
    }
    #endif

    @Test
    func readsRuns() throws {
        let runs = content.styledRuns
        #expect(runs.map(\.text) == ["😀 ", "Example Plugin", " updated, ", "Example Theme", " ", "activated"])

        // Offsets count UTF-16 units, as `NSString` does: the emoji takes two.
        let plugin = runs[1]
        #expect(plugin.utf16Offset == 3)
        #expect((content.text as NSString).substring(with: NSRange(location: 3, length: 14)) == "Example Plugin")
        #expect(plugin.styles == [.italic])
        #expect(plugin.link == .plugin(slug: "example-plugin", siteSlug: "example.wordpress.com", url: nil))
        #expect(
            runs[3].link
                == .theme(slug: "example-theme", siteSlug: nil, url: "https://example.com/themes/example-theme")
        )
        // The bold range is cut at the end of the text.
        #expect(runs.last?.styles == [.bold])
    }
}
