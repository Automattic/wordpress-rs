package rs.wordpress.api.kotlin

import org.junit.jupiter.api.Test
import uniffi.wp_api.ActivityLogContent
import uniffi.wp_api.ActivityLogIndices
import uniffi.wp_api.ActivityLogRange
import uniffi.wp_api.ActivityLogRangeKind
import uniffi.wp_api.TextRunLink
import uniffi.wp_api.TextRunStyle
import uniffi.wp_api.activityLogContentStyledRuns
import java.awt.font.TextAttribute
import java.text.AttributedString
import kotlin.test.assertEquals

class ActivityLogStyledRunsTest {
    // "😀 Example Plugin updated, Example Theme activated": a plugin in italics, then a theme.
    private val content = ActivityLogContent(
        text = "😀 Example Plugin updated, Example Theme activated",
        ranges = listOf(
            ActivityLogRange(
                kind = ActivityLogRangeKind.Plugin,
                indices = ActivityLogIndices(3u, 17u),
                slug = "example-plugin",
                siteSlug = "example.wordpress.com"
            ),
            ActivityLogRange(kind = ActivityLogRangeKind.Italic, indices = ActivityLogIndices(3u, 17u)),
            ActivityLogRange(
                kind = ActivityLogRangeKind.Theme,
                indices = ActivityLogIndices(27u, 40u),
                uri = "https://example.com/themes/example-theme",
                slug = "example-theme"
            ),
            // Ends past the text, which must not fail.
            ActivityLogRange(kind = ActivityLogRangeKind.Bold, indices = ActivityLogIndices(41u, 90u)),
        )
    )

    @Test
    fun buildsAttributedText() {
        // Offsets count UTF-16 units, as a Kotlin `String` does, so they index the content's text.
        val text = AttributedString(content.text)
        for (run in activityLogContentStyledRuns(content)) {
            if (TextRunStyle.Italic in run.styles) {
                val start = run.utf16Offset.toInt()
                val end = start + run.utf16Length.toInt()
                text.addAttribute(TextAttribute.POSTURE, TextAttribute.POSTURE_OBLIQUE, start, end)
            }
        }

        val iterator = text.iterator
        iterator.index = content.text.indexOf("Example Plugin")
        assertEquals(TextAttribute.POSTURE_OBLIQUE, iterator.getAttribute(TextAttribute.POSTURE))
        assertEquals("Example Plugin".length, iterator.runLimit - iterator.index)
    }

    @Test
    fun readsRuns() {
        val runs = activityLogContentStyledRuns(content)

        assertEquals(
            listOf("😀 ", "Example Plugin", " updated, ", "Example Theme", " ", "activated"),
            runs.map { it.text }
        )
        assertEquals(content.text, runs.joinToString("") { it.text })
        assertEquals(listOf<TextRunStyle>(TextRunStyle.Italic), runs[1].styles)
        assertEquals(
            TextRunLink.Plugin(slug = "example-plugin", siteSlug = "example.wordpress.com", url = null),
            runs[1].link
        )
        assertEquals(
            TextRunLink.Theme(
                slug = "example-theme",
                siteSlug = null,
                url = "https://example.com/themes/example-theme"
            ),
            runs[3].link
        )
        // The bold range is cut at the end of the text.
        assertEquals(listOf<TextRunStyle>(TextRunStyle.Bold), runs.last().styles)
    }
}
