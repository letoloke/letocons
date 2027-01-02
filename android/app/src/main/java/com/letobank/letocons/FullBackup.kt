package com.letobank.letocons

import android.content.Context
import android.net.Uri
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

/**
 * Full Android backup + verified wipe:
 * ZIP contains manifest.json (hashes/counts), bundle.json (portable exchange bundle),
 * letocons.json (exact app data file) and photos/... audit photo files.
 */
object FullBackup {
    const val FORMAT = "letocons-full-backup"

    data class Report(
        val meters: Int,
        val registers: Int,
        val readings: Int,
        val photos: Int,
        val groups: Int,
    )

    private fun sha256Bytes(bytes: ByteArray): String {
        val md = MessageDigest.getInstance("SHA-256")
        return md.digest(bytes).joinToString("") { "%02x".format(it) }
    }

    private fun sha256File(file: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        FileInputStream(file).use { input ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                md.update(buf, 0, n)
            }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    private fun counts(data: AppData): Report {
        var registers = 0
        var readings = 0
        for (m in data.meters) {
            for (r in m.registers) {
                registers++
                readings += r.readings.size
            }
        }
        val groups = data.groups.electricity.size + data.groups.water.size
        return Report(data.meters.size, registers, readings, data.photos.size, groups)
    }

    private fun putEntry(zip: ZipOutputStream, name: String, bytes: ByteArray) {
        zip.putNextEntry(ZipEntry(name))
        zip.write(bytes)
        zip.closeEntry()
    }

    private fun buildManifest(data: AppData, entries: Map<String, String>, photosIncluded: Int): JSONObject {
        val counts = counts(data)
        val entryObj = JSONObject()
        for ((k, v) in entries) entryObj.put(k, v)
        return JSONObject()
            .put("format", FORMAT)
            .put("version", 1)
            .put("app", "letocons")
            .put("platform", "android")
            .put("app_version", BuildConfig.VERSION_NAME)
            .put("exported_at", nowIso())
            .put("meters", counts.meters)
            .put("registers", counts.registers)
            .put("readings", counts.readings)
            .put("photos", photosIncluded)
            .put("groups", counts.groups)
            .put("entries", entryObj)
    }

    /** Write the complete backup zip to [out] using [photoDir] for audit photo files. */
    fun writeZipFiles(data: AppData, photoDir: File, out: OutputStream): Report {
        val counts = counts(data)
        val bundleBytes = Store.buildBundle(data).toString().toByteArray(Charsets.UTF_8)
        val dataBytes = Store.appDataToJson(data).toString().toByteArray(Charsets.UTF_8)
        val entries = LinkedHashMap<String, String>()
        entries["bundle.json"] = sha256Bytes(bundleBytes)
        entries["letocons.json"] = sha256Bytes(dataBytes)

        val photoFiles = ArrayList<Pair<String, File>>()
        for (p in data.photos) {
            val rel = p.storedPath.trim().trimStart('/').replace('\\', '/')
            if (rel.isEmpty() || rel.contains("..")) continue
            val f = File(photoDir, rel)
            if (f.isFile) {
                val entryName = "photos/$rel"
                entries[entryName] = sha256File(f)
                photoFiles.add(entryName to f)
            }
        }
        val manifest = buildManifest(data, entries, photoFiles.size)
        val manifestBytes = manifest.toString(2).toByteArray(Charsets.UTF_8)
        ZipOutputStream(out).use { zip ->
            putEntry(zip, "manifest.json", manifestBytes)
            putEntry(zip, "bundle.json", bundleBytes)
            putEntry(zip, "letocons.json", dataBytes)
            for ((name, file) in photoFiles) {
                zip.putNextEntry(ZipEntry(name))
                FileInputStream(file).use { it.copyTo(zip) }
                zip.closeEntry()
            }
        }
        return Report(counts.meters, counts.registers, counts.readings, photoFiles.size, counts.groups)
    }

    /** Write the complete backup zip to [out]. Returns the expected/backed-up report. */
    fun writeZip(ctx: Context, data: AppData, out: OutputStream): Report =
        writeZipFiles(data, Store.photosDir(ctx), out)

    /** Verify a backup stream completely (hashes, counts, portable bundle and app data JSON). */
    fun verifyZip(input: InputStream): Report {
        var manifest: JSONObject? = null
        val hashes = HashMap<String, String>()
        var bundleBytes: ByteArray? = null
        var dataBytes: ByteArray? = null
        var photoCount = 0
        ZipInputStream(input).use { zip ->
            while (true) {
                val e = zip.nextEntry ?: break
                if (e.isDirectory) continue
                val name = e.name
                val md = MessageDigest.getInstance("SHA-256")
                if (name == "manifest.json") {
                    val bytes = zip.readBytes()
                    manifest = JSONObject(String(bytes, Charsets.UTF_8))
                } else {
                    val keep = name == "bundle.json" || name == "letocons.json"
                    val gathered = if (keep) java.io.ByteArrayOutputStream() else null
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = zip.read(buf)
                        if (n <= 0) break
                        md.update(buf, 0, n)
                        gathered?.write(buf, 0, n)
                    }
                    val bytes = gathered?.toByteArray()
                    if (name == "bundle.json") bundleBytes = bytes
                    if (name == "letocons.json") dataBytes = bytes
                    if (name.startsWith("photos/")) photoCount++
                    hashes[name] = md.digest().joinToString("") { "%02x".format(it) }
                }
            }
        }
        val m = manifest ?: throw IllegalStateException("El backup no contiene manifest.json")
        if (m.optString("format") != FORMAT) throw IllegalStateException("El archivo no es un backup completo de letocons")
        val entries = m.optJSONObject("entries") ?: throw IllegalStateException("Manifest sin hashes")
        val keys = entries.keys()
        while (keys.hasNext()) {
            val name = keys.next()
            val expected = entries.optString(name)
            val actual = hashes[name] ?: throw IllegalStateException("Falta la entrada $name en el backup")
            if (expected.isNotBlank() && actual != expected) throw IllegalStateException("Hash inválido para $name")
        }
        val bundleObj = JSONObject(String(bundleBytes ?: throw IllegalStateException("Falta bundle.json"), Charsets.UTF_8))
        if (bundleObj.optString("format") != "letocons-bundle") throw IllegalStateException("bundle.json inválido")
        val dataObj = JSONObject(String(dataBytes ?: throw IllegalStateException("Falta letocons.json"), Charsets.UTF_8))
        val bundleMeters = bundleObj.optJSONArray("meters") ?: org.json.JSONArray()
        val dataMeters = dataObj.optJSONArray("meters") ?: org.json.JSONArray()
        var bundleRegisters = 0
        var bundleReadings = 0
        for (i in 0 until bundleMeters.length()) {
            val bm = bundleMeters.getJSONObject(i)
            val regs = bm.optJSONArray("registers") ?: org.json.JSONArray()
            bundleRegisters += regs.length()
            for (j in 0 until regs.length()) {
                bundleReadings += (regs.getJSONObject(j).optJSONArray("readings") ?: org.json.JSONArray()).length()
            }
        }
        val manifestMeters = m.optInt("meters", -1)
        val manifestRegisters = m.optInt("registers", -1)
        val manifestReadings = m.optInt("readings", -1)
        val manifestPhotos = m.optInt("photos", -1)
        if (bundleMeters.length() != manifestMeters || dataMeters.length() != manifestMeters) {
            throw IllegalStateException("El número de medidores no coincide con el manifest")
        }
        if (bundleRegisters != manifestRegisters || bundleReadings != manifestReadings) {
            throw IllegalStateException("Las lecturas/registros no coinciden con el manifest")
        }
        if (photoCount != manifestPhotos) {
            throw IllegalStateException("El número de fotos no coincide con el manifest")
        }
        return Report(
            manifestMeters,
            manifestRegisters,
            manifestReadings,
            manifestPhotos,
            m.optInt("groups", 0),
        )
    }

    fun writeAndVerify(ctx: Context, data: AppData, uri: Uri): Report {
        val expected = counts(data)
        val written = ctx.contentResolver.openOutputStream(uri)?.use { out ->
            writeZip(ctx, data, out)
        } ?: throw IllegalStateException("No se pudo abrir el archivo de backup para escribir")
        val verified = ctx.contentResolver.openInputStream(uri)?.use { input ->
            verifyZip(input)
        } ?: throw IllegalStateException("No se pudo releer el backup para verificar")
        if (verified.meters != expected.meters ||
            verified.readings != expected.readings ||
            verified.groups != expected.groups ||
            verified.photos != written.photos
        ) {
            throw IllegalStateException("La verificación no coincide con los datos actuales")
        }
        return verified
    }

    /** Wipe all local user data (no seed re-import) and clear LAN sync pairing. */
    fun wipeAll(ctx: Context, data: AppData) {
        data.meters.clear()
        data.photos.clear()
        data.groups.electricity.clear()
        data.groups.water.clear()
        data.nextId = 1
        Store.photosDir(ctx).listFiles()?.forEach { it.deleteRecursively() }
        Store.save(ctx, data)
        clearSyncSettings(ctx)
    }
}
