package rs.wordpress.api.kotlin

import okio.Buffer
import okio.Source
import okio.Timeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

class DownloadBodyTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun theBodyReplacesTheFile() {
        val file = folder.newFile("download")
        file.writeText("an earlier download")
        // Bigger than one chunk, so it's copied in several.
        val body = ByteArray(BODY_BYTES) { it.toByte() }

        writeBody(Buffer().write(body), file.path)

        assertArrayEquals(body, file.readBytes())
    }

    @Test
    fun aFileThatCantBeCreatedIsTaggedWithItsPath() {
        val path = File(folder.root, "missing-folder/download").path

        val error = assertThrows(DownloadFileUnwritableException::class.java) {
            writeBody(Buffer().writeUtf8("image"), path)
        }

        assertEquals(path, error.filePath)
    }

    @Test
    fun aFailureReadingTheResponseIsNotTagged() {
        // The connection failing isn't the file's fault, so the executor classifies it as usual.
        val failing = object : Source {
            override fun read(sink: Buffer, byteCount: Long): Long = throw IOException("connection reset")
            override fun timeout(): Timeout = Timeout.NONE
            override fun close() = Unit
        }
        val path = File(folder.root, "download").path

        val error = assertThrows(IOException::class.java) { writeBody(failing, path) }

        assertFalse(error is DownloadFileUnwritableException)
    }

    @Test
    fun aDownloadThatFailsPartWayLeavesNoFile() {
        // A cancelled call fails the same way, after the caller has stopped waiting for it.
        var reads = 0
        val failing = object : Source {
            override fun read(sink: Buffer, byteCount: Long): Long {
                if (reads++ > 0) throw IOException("Canceled")
                sink.writeUtf8("part of an image")
                return sink.size
            }
            override fun timeout(): Timeout = Timeout.NONE
            override fun close() = Unit
        }
        val file = File(folder.root, "download")

        assertThrows(IOException::class.java) { writeBody(failing, file.path) }

        assertFalse(file.exists())
    }

    private companion object {
        const val BODY_BYTES = 200_000
    }
}
