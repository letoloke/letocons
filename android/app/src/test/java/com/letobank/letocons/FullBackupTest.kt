package com.letobank.letocons

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files

class FullBackupTest {
    @Test fun backupZipRoundTripsAndDetectsCorruption() {
        val dir = Files.createTempDirectory("letocons-backup-test").toFile()
        val data = AppData(
            groups = MeterGroups(mutableListOf("Casa"), mutableListOf("Jardín")),
            meters = mutableListOf(
                Meter(
                    id = 1, name = "Demo", kind = "electricity", serial = "DEMO-1", location = "Casa",
                    registers = mutableListOf(
                        Register(
                            id = 2, meterId = 1, name = "Consumo", role = "consumption",
                            readings = mutableListOf(
                                Reading(id = 3, date = "2026-01-01", value = 100.0, source = "manual", createdAt = nowIso(), updatedAt = nowIso()),
                            ),
                        ),
                    ),
                ),
            ),
            photos = mutableListOf(
                PhotoAsset(id = 4, originalName = "f.jpg", storedPath = "abc.jpg", sha256 = "hash", importedAt = nowIso(), byteSize = 8),
            ),
            nextId = 5,
        )
        File(dir, "abc.jpg").writeBytes(byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8))
        val out = ByteArrayOutputStream()
        val written = FullBackup.writeZipFiles(data, dir, out)
        assertEquals(1, written.meters)
        assertEquals(1, written.readings)
        assertEquals(1, written.photos)
        assertEquals(2, written.groups)

        val bytes = out.toByteArray()
        val verified = FullBackup.verifyZip(ByteArrayInputStream(bytes))
        assertEquals(written, verified)

        val tampered = bytes.copyOf()
        tampered[0] = (tampered[0].toInt() xor 0xFF).toByte()
        var failed = false
        try {
            FullBackup.verifyZip(ByteArrayInputStream(tampered))
        } catch (_: Exception) {
            failed = true
        }
        assertTrue(failed)
        dir.deleteRecursively()
    }
}
