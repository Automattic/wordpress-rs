import Foundation
import Testing
import WordPressAPI

struct NotificationStyledTextTests {

    // "Sam 😀 liked your post": a person, then a post, with bold inside the post's link.
    let block = NotificationBlock(
        text: "Sam 😀 liked your post",
        ranges: [
            NotificationRange(
                kind: .user,
                indices: NotificationIndices(start: 0, end: 3),
                url: "https://sam.example.org",
                id: .id(id: 701)
            ),
            NotificationRange(
                kind: .post,
                indices: NotificationIndices(start: 18, end: 22),
                id: .id(id: 601),
                siteId: 801
            ),
            NotificationRange(kind: .bold, indices: NotificationIndices(start: 18, end: 22))
        ]
    )

    // `AttributedString` has no `inlinePresentationIntent` in Linux's Foundation.
    #if !os(Linux)
    @Test
    func buildsAttributedText() throws {
        var text = AttributedString()
        for paragraph in block.styledParagraphs {
            for run in paragraph.runs {
                var part = AttributedString(run.text)
                if run.styles.contains(.bold) {
                    part.inlinePresentationIntent = .stronglyEmphasized
                }
                if case .web(let url)? = run.link {
                    part.link = URL(string: url)
                }
                text.append(part)
            }
        }

        #expect(String(text.characters) == block.text)
        let bold = try #require(text.range(of: "post"))
        #expect(text[bold].inlinePresentationIntent == .stronglyEmphasized)
    }
    #endif

    @Test
    func readsRuns() throws {
        let paragraph = try #require(block.styledParagraphs.first)
        #expect(paragraph.kind == .body)
        let runs = paragraph.runs
        #expect(runs.map(\.text) == ["Sam", " 😀 liked your ", "post"])

        let post = try #require(runs.last)
        #expect(post.styles == [.bold])
        #expect(post.link == .post(siteId: 801, postId: 601, url: nil))
        #expect(runs.first?.link == .user(userId: 701, siteId: nil, url: "https://sam.example.org"))
    }

    @Test
    func readsListItemsAsParagraphs() {
        // Two items of a bulleted list, which the API can send with no line break between them.
        let list = NotificationBlock(
            text: "onetwo",
            ranges: [
                NotificationRange(kind: .unorderedList, indices: NotificationIndices(start: 0, end: 6)),
                NotificationRange(kind: .listItem, indices: NotificationIndices(start: 0, end: 3)),
                NotificationRange(kind: .listItem, indices: NotificationIndices(start: 3, end: 6))
            ]
        )
        let paragraphs = list.styledParagraphs
        #expect(paragraphs.map { $0.runs.map(\.text).joined() } == ["one", "two"])
        #expect(paragraphs.map(\.marker) == [.bullet, .bullet])
        #expect(paragraphs.map(\.listDepth) == [1, 1])
    }
}
