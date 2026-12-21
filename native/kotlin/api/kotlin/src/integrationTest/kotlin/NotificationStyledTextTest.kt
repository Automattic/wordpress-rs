package rs.wordpress.api.kotlin

import org.junit.jupiter.api.Test
import uniffi.wp_api.NotificationBlock
import uniffi.wp_api.NotificationIndices
import uniffi.wp_api.NotificationRange
import uniffi.wp_api.NotificationRangeId
import uniffi.wp_api.NotificationRangeKind
import uniffi.wp_api.StyledListMarker
import uniffi.wp_api.StyledParagraphKind
import uniffi.wp_api.TextRunLink
import uniffi.wp_api.TextRunStyle
import uniffi.wp_api.notificationBlockStyledParagraphs
import java.awt.font.TextAttribute
import java.text.AttributedString
import kotlin.test.assertEquals

class NotificationStyledTextTest {
    // "Sam 😀 liked your post": a person, then a post, with bold inside the post's link.
    private val block = NotificationBlock(
        text = "Sam 😀 liked your post",
        ranges = listOf(
            NotificationRange(
                kind = NotificationRangeKind.User,
                indices = NotificationIndices(0u, 3u),
                url = "https://sam.example.org",
                id = NotificationRangeId.Id(701L)
            ),
            NotificationRange(
                kind = NotificationRangeKind.Post,
                indices = NotificationIndices(18u, 22u),
                id = NotificationRangeId.Id(601L),
                siteId = 801uL
            ),
            NotificationRange(kind = NotificationRangeKind.Bold, indices = NotificationIndices(18u, 22u)),
        )
    )

    @Test
    fun buildsAttributedText() {
        val runs = notificationBlockStyledParagraphs(block).single().runs
        val text = AttributedString(runs.joinToString("") { it.text })
        var start = 0
        for (run in runs) {
            val end = start + run.text.length
            if (TextRunStyle.BOLD in run.styles) {
                text.addAttribute(TextAttribute.WEIGHT, TextAttribute.WEIGHT_BOLD, start, end)
            }
            start = end
        }

        val iterator = text.iterator
        iterator.setIndex(block.text.indexOf("post"))
        assertEquals(TextAttribute.WEIGHT_BOLD, iterator.getAttribute(TextAttribute.WEIGHT))
        assertEquals("post".length, iterator.runLimit - iterator.index)
    }

    @Test
    fun readsRuns() {
        val paragraph = notificationBlockStyledParagraphs(block).single()
        assertEquals(StyledParagraphKind.Body, paragraph.kind)
        val runs = paragraph.runs

        assertEquals(listOf("Sam", " 😀 liked your ", "post"), runs.map { it.text })
        assertEquals(listOf<TextRunStyle>(TextRunStyle.BOLD), runs.last().styles)
        assertEquals(TextRunLink.Post(siteId = 801uL, postId = 601L, url = null), runs.last().link)
        assertEquals(
            TextRunLink.User(userId = 701uL, siteId = null, url = "https://sam.example.org"),
            runs.first().link
        )
    }

    @Test
    fun readsListItemsAsParagraphs() {
        // Two items of a bulleted list, which the API can send with no line break between them.
        val list = NotificationBlock(
            text = "onetwo",
            ranges = listOf(
                NotificationRange(kind = NotificationRangeKind.UnorderedList, indices = NotificationIndices(0u, 6u)),
                NotificationRange(kind = NotificationRangeKind.ListItem, indices = NotificationIndices(0u, 3u)),
                NotificationRange(kind = NotificationRangeKind.ListItem, indices = NotificationIndices(3u, 6u)),
            )
        )
        val paragraphs = notificationBlockStyledParagraphs(list)
        assertEquals(listOf("one", "two"), paragraphs.map { paragraph -> paragraph.runs.joinToString("") { it.text } })
        assertEquals(listOf(StyledListMarker.Bullet, StyledListMarker.Bullet), paragraphs.map { it.marker })
        assertEquals(listOf(1u, 1u), paragraphs.map { it.listDepth })
    }
}
