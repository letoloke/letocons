package com.letobank.letocons

import android.content.Context
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLDecoder
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

// ------------------------------------------------------------------ LAN sync with the desktop app

private const val SYNC_PREFS = "letocons_sync"
private const val KEY_SYNC_URL = "sync_url"
private const val KEY_SYNC_TOKEN = "sync_token"
private const val KEY_SYNC_AUTO = "sync_auto"
private const val KEY_SYNC_LAST_STATUS = "sync_last_status"
private const val KEY_SYNC_LAST_TIME = "sync_last_time"

const val SYNC_DEFAULT_PORT = 8788
private val SYNC_LOCK = Any()

fun storedSyncUrl(ctx: Context): String =
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).getString(KEY_SYNC_URL, "")?.trim().orEmpty()

fun storedSyncToken(ctx: Context): String =
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).getString(KEY_SYNC_TOKEN, "")?.trim().orEmpty()

fun storedSyncAuto(ctx: Context): Boolean =
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).getBoolean(KEY_SYNC_AUTO, true)

fun storedSyncLastStatus(ctx: Context): String =
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).getString(KEY_SYNC_LAST_STATUS, "")?.trim().orEmpty()

fun storedSyncLastTime(ctx: Context): String =
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).getString(KEY_SYNC_LAST_TIME, "")?.trim().orEmpty()

fun saveSyncSettings(ctx: Context, url: String, token: String, auto: Boolean = true) {
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).edit()
        .putString(KEY_SYNC_URL, normalizeSyncUrl(url))
        .putString(KEY_SYNC_TOKEN, token.trim())
        .putBoolean(KEY_SYNC_AUTO, auto)
        .apply()
}

fun clearSyncSettings(ctx: Context) {
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).edit().clear().apply()
}

fun saveSyncAuto(ctx: Context, auto: Boolean) {
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).edit()
        .putBoolean(KEY_SYNC_AUTO, auto)
        .apply()
}

fun recordSyncStatus(ctx: Context, message: String) {
    ctx.getSharedPreferences(SYNC_PREFS, Context.MODE_PRIVATE).edit()
        .putString(KEY_SYNC_LAST_STATUS, message)
        .putString(KEY_SYNC_LAST_TIME, LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")))
        .apply()
}

fun syncConfigured(ctx: Context): Boolean =
    storedSyncUrl(ctx).isNotBlank() && storedSyncToken(ctx).isNotBlank()

/** Normalize a server address: add http:// if missing and strip trailing slashes. */
fun normalizeSyncUrl(raw: String): String {
    var s = raw.trim()
    if (s.isEmpty()) return ""
    if (!s.contains("://")) s = "http://$s"
    return s.trimEnd('/')
}

/** Parse a desktop pairing link: letocons://connect?url=...&token=... */
fun parseSyncPairingLink(raw: String): Pair<String, String>? {
    val s = raw.trim()
    if (!s.startsWith("letocons://connect", ignoreCase = true)) return null
    val q = s.substringAfter('?', "")
    if (q.isEmpty()) return null
    var url = ""
    var token = ""
    for (part in q.split('&')) {
        if (part.isEmpty()) continue
        val kv = part.split('=', limit = 2)
        if (kv.size != 2) continue
        val key = URLDecoder.decode(kv[0], "UTF-8")
        val value = URLDecoder.decode(kv[1].replace("+", "%20"), "UTF-8")
        when (key) {
            "url" -> url = value
            "token" -> token = value
        }
    }
    if (url.isBlank() || token.isBlank()) return null
    return normalizeSyncUrl(url) to token.trim()
}

data class SyncResult(val pushed: String, val pulled: String, val message: String)

private fun syncErrorText(conn: HttpURLConnection, body: String): String {
    val code = conn.responseCode
    val parsed = try {
        val o = JSONObject(body)
        o.optString("error", "").ifBlank { o.optString("message", "") }
    } catch (_: Exception) {
        ""
    }
    val detail = parsed.ifBlank { body.take(200).trim() }
    return "HTTP $code" + if (detail.isNotBlank()) ": $detail" else ""
}

private fun syncJsonRequest(base: String, path: String, token: String, method: String, body: ByteArray? = null, contentType: String? = null): String {
    val conn = (URL(base.trimEnd('/') + path).openConnection() as HttpURLConnection).apply {
        requestMethod = method
        connectTimeout = 8000
        readTimeout = 30000
        setRequestProperty("X-Sync-Token", token)
        setRequestProperty("Accept", "application/json")
        if (contentType != null) setRequestProperty("Content-Type", contentType)
        if (body != null) {
            doOutput = true
            setFixedLengthStreamingMode(body.size)
            outputStream.use { it.write(body) }
        }
    }
    try {
        val code = conn.responseCode
        val stream = if (code in 200..299) conn.inputStream else conn.errorStream
        val text = stream?.use { it.readBytes().toString(Charsets.UTF_8) } ?: ""
        if (code !in 200..299) throw IllegalStateException(syncErrorText(conn, text))
        return text
    } finally {
        conn.disconnect()
    }
}

private fun syncBytesRequest(base: String, path: String, token: String): ByteArray {
    val conn = (URL(base.trimEnd('/') + path).openConnection() as HttpURLConnection).apply {
        requestMethod = "GET"
        connectTimeout = 8000
        readTimeout = 30000
        setRequestProperty("X-Sync-Token", token)
        setRequestProperty("Accept", "application/zip")
    }
    try {
        val code = conn.responseCode
        val stream = if (code in 200..299) conn.inputStream else conn.errorStream
        val bytes = stream?.use { it.readBytes() } ?: ByteArray(0)
        if (code !in 200..299) throw IllegalStateException(syncErrorText(conn, bytes.toString(Charsets.UTF_8)))
        if (bytes.isEmpty()) throw IllegalStateException("El escritorio devolvió un paquete vacío")
        return bytes
    } finally {
        conn.disconnect()
    }
}

/** Probe GET /api/ping with the given address/token; returns the desktop version string. */
fun pingSyncServer(url: String, token: String): String {
    val base = normalizeSyncUrl(url)
    val tok = token.trim()
    if (base.isBlank() || tok.isBlank()) throw IllegalStateException("Indica el servidor y el token")
    val body = syncJsonRequest(base, "/api/ping", tok, "GET")
    val o = JSONObject(body)
    if (o.optString("app") != "letocons") throw IllegalStateException("El servidor no es letocons")
    return o.optString("version", "?")
}

private fun syncWithDesktopLocked(ctx: Context, data: AppData): SyncResult {
    val base = normalizeSyncUrl(storedSyncUrl(ctx))
    val token = storedSyncToken(ctx)
    if (base.isBlank() || token.isBlank()) throw IllegalStateException("Configura el servidor y el token de sincronización")
    // 1) Push the phone bundle to the desktop (the desktop merges it by newer timestamp).
    val out = ByteArrayOutputStream()
    Store.exportBundle(ctx, data, out)
    val pushText = syncJsonRequest(base, "/api/import", token, "POST", out.toByteArray(), "application/zip")
    val pushJson = JSONObject(pushText)
    val pushed = pushJson.optString("summary", "ok")
    // 2) Pull the merged desktop bundle back into the phone.
    val remote = syncBytesRequest(base, "/api/export", token)
    val rep = Store.importBundle(ctx, data, ByteArrayInputStream(remote), "sincronización LAN")
    Store.purgeExpired(ctx, data)
    Store.save(ctx, data)
    val pulled = rep.summary()
    val msg = "Sincronizado · subido: $pushed · descargado: $pulled"
    recordSyncStatus(ctx, msg)
    return SyncResult(pushed, pulled, msg)
}

/** Push the local bundle to the desktop and pull the merged desktop bundle back. Blocking. */
fun syncWithDesktop(ctx: Context, data: AppData): SyncResult = synchronized(SYNC_LOCK) {
    try {
        syncWithDesktopLocked(ctx, data)
    } catch (e: Exception) {
        val msg = e.message ?: e.javaClass.simpleName
        recordSyncStatus(ctx, "Error: $msg")
        throw e
    }
}
