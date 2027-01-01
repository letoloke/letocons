package com.letobank.letocons

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.util.Locale

const val GEMINI_DEFAULT_MODEL = "gemini-3.5-flash-lite"
const val GEMINI_LEGACY_MODEL = "gemini-2.5-flash"

const val AI_PROVIDER_GEMINI = "gemini"
const val AI_PROVIDER_OPENROUTER = "openrouter"
const val OPENROUTER_DEFAULT_MODEL = "google/gemma-4-31b-it:free"
const val OPENROUTER_URL = "https://openrouter.ai/api/v1/chat/completions"
val OPENROUTER_FREE_VISION_MODELS = listOf(
    "google/gemma-4-31b-it:free",
    "google/gemma-4-26b-a4b-it:free",
    "nvidia/nemotron-3.5-super-vl:free",
    "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free",
    "particle-ai/particle-1:free",
)

/** Normalize a model id and migrate the old default to the current default. */
fun normalizeGeminiModel(raw: String): String {
    val m = raw.trim().removePrefix("models/")
    return if (m.isEmpty() || m == GEMINI_LEGACY_MODEL) GEMINI_DEFAULT_MODEL else m
}

fun normalizeOpenRouterModel(raw: String): String {
    val m = raw.trim()
    return m.ifEmpty { OPENROUTER_DEFAULT_MODEL }
}

/** The app only allows OpenRouter free models (ids ending in :free, or the free router). */
fun isOpenRouterFreeModel(raw: String): Boolean {
    val m = raw.trim()
    return m.endsWith(":free") || m == "openrouter/free"
}

private const val AI_PREFS = "letocons_settings"
private const val KEY_GEMINI_API = "gemini_api_key"
private const val KEY_GEMINI_MODEL = "gemini_model"
private const val KEY_OPENROUTER_API = "openrouter_api_key"
private const val KEY_OPENROUTER_MODEL = "openrouter_model"
private const val KEY_AI_PROVIDER = "ai_provider"
private const val KEY_AI_FALLBACK_OPENROUTER = "ai_fallback_openrouter"

/** Suggestion returned by the AI for one meter photo (always editable by the user). */
data class GeminiAnalysis(
    val serial: String = "",
    val reading: String = "",
    val registerCode: String = "",
    val registerRole: String = "",
    val meterKind: String = "",
    val meterType: String = "",
    val confidence: String = "",
    val explanation: String = "",
)

/** Result of an AI call including which provider/model answered. */
data class AiCallResult(
    val analysis: GeminiAnalysis,
    val providerLabel: String,
    val model: String,
    val usedFallback: Boolean,
)

/** Raw Gemini API key stored on this device (empty if none). */
fun storedGeminiKey(ctx: Context): String =
    ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).getString(KEY_GEMINI_API, "")?.trim().orEmpty()

/** Gemini model configured on this device, or the default. */
fun storedGeminiModel(ctx: Context): String {
    val m = ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).getString(KEY_GEMINI_MODEL, "")?.trim().orEmpty()
    return normalizeGeminiModel(m)
}

/** Raw OpenRouter API key stored on this device (empty if none). */
fun storedOpenRouterKey(ctx: Context): String =
    ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).getString(KEY_OPENROUTER_API, "")?.trim().orEmpty()

fun storedOpenRouterModel(ctx: Context): String {
    val m = ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).getString(KEY_OPENROUTER_MODEL, "")?.trim().orEmpty()
    return normalizeOpenRouterModel(m)
}

fun storedAiProvider(ctx: Context): String {
    val p = ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).getString(KEY_AI_PROVIDER, "")?.trim()?.lowercase(Locale.US).orEmpty()
    return if (p == AI_PROVIDER_OPENROUTER) AI_PROVIDER_OPENROUTER else AI_PROVIDER_GEMINI
}

fun storedOpenRouterFallback(ctx: Context): Boolean =
    ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).getBoolean(KEY_AI_FALLBACK_OPENROUTER, true)

/** Effective Gemini key: stored setting, then optional GEMINI_API_KEY environment (useful for tests). */
fun geminiKey(ctx: Context): String =
    storedGeminiKey(ctx).ifEmpty { System.getenv("GEMINI_API_KEY")?.trim().orEmpty() }

fun geminiModel(ctx: Context): String {
    val stored = storedGeminiModel(ctx)
    if (stored != GEMINI_DEFAULT_MODEL) return stored
    return normalizeGeminiModel(System.getenv("GEMINI_MODEL") ?: GEMINI_DEFAULT_MODEL)
}

/** Effective OpenRouter key: stored setting, then optional OPENROUTER_API_KEY environment. */
fun openRouterKey(ctx: Context): String =
    storedOpenRouterKey(ctx).ifEmpty { System.getenv("OPENROUTER_API_KEY")?.trim().orEmpty() }

fun openRouterModel(ctx: Context): String {
    val stored = storedOpenRouterModel(ctx)
    if (stored != OPENROUTER_DEFAULT_MODEL) return stored
    return normalizeOpenRouterModel(System.getenv("OPENROUTER_MODEL") ?: OPENROUTER_DEFAULT_MODEL)
}

/** True when at least one provider route (primary or OpenRouter fallback) has a key. */
fun isAiConfigured(ctx: Context): Boolean {
    return if (storedAiProvider(ctx) == AI_PROVIDER_OPENROUTER) {
        openRouterKey(ctx).isNotBlank()
    } else {
        geminiKey(ctx).isNotBlank() || (storedOpenRouterFallback(ctx) && openRouterKey(ctx).isNotBlank())
    }
}

/** Human-readable default provider/model route for UI hints before the first result arrives. */
fun aiRouteLabel(ctx: Context): String {
    return when (storedAiProvider(ctx)) {
        AI_PROVIDER_OPENROUTER -> "OpenRouter gratis · ${openRouterModel(ctx)}"
        else -> {
            val g = "Gemini · ${geminiModel(ctx)}"
            if (storedOpenRouterFallback(ctx) && openRouterKey(ctx).isNotBlank()) "$g + respaldo OpenRouter gratis" else g
        }
    }
}

/** Validate settings; returns an error message or null when valid. Pure for tests. */
fun validateAiSettings(
    provider: String,
    geminiKey: String,
    geminiModel: String,
    openRouterKey: String,
    openRouterModel: String,
): String? {
    val orModel = normalizeOpenRouterModel(openRouterModel)
    if ((provider == AI_PROVIDER_OPENROUTER || openRouterKey.isNotBlank()) && !isOpenRouterFreeModel(orModel)) {
        return "Usa un modelo gratuito de OpenRouter (debe terminar en :free; ej. $OPENROUTER_DEFAULT_MODEL)."
    }
    if (provider == AI_PROVIDER_OPENROUTER && openRouterKey.isBlank()) {
        return "Escribe tu API key de OpenRouter para usar OpenRouter como proveedor."
    }
    if (geminiModel.trim().isNotEmpty() && normalizeGeminiModel(geminiModel).isBlank()) {
        return "Modelo de Gemini inválido."
    }
    return null
}

fun saveAiSettings(
    ctx: Context,
    provider: String,
    geminiKey: String,
    geminiModel: String,
    openRouterKey: String,
    openRouterModel: String,
    useOpenRouterFallback: Boolean,
) {
    val cleanProvider = if (provider == AI_PROVIDER_OPENROUTER) AI_PROVIDER_OPENROUTER else AI_PROVIDER_GEMINI
    val cleanGeminiModel = normalizeGeminiModel(geminiModel)
    val cleanOrModel = normalizeOpenRouterModel(openRouterModel)
    ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).edit()
        .putString(KEY_AI_PROVIDER, cleanProvider)
        .putString(KEY_GEMINI_API, geminiKey.trim())
        .putString(KEY_GEMINI_MODEL, cleanGeminiModel)
        .putString(KEY_OPENROUTER_API, openRouterKey.trim())
        .putString(KEY_OPENROUTER_MODEL, cleanOrModel)
        .putBoolean(KEY_AI_FALLBACK_OPENROUTER, useOpenRouterFallback)
        .apply()
}

/** Backwards-compatible helper (saves Gemini fields while keeping provider/OpenRouter settings). */
fun saveGeminiSettings(ctx: Context, apiKey: String, model: String) {
    val cleanModel = normalizeGeminiModel(model)
    ctx.getSharedPreferences(AI_PREFS, Context.MODE_PRIVATE).edit()
        .putString(KEY_GEMINI_API, apiKey.trim())
        .putString(KEY_GEMINI_MODEL, cleanModel)
        .apply()
}

/** Normalize a reading returned by the model so it is safe to prefill in the value field. */
fun normalizeAiReading(raw: String): String? {
    var s = raw.trim().filter { it in '0'..'9' || it == '.' || it == ',' }
    if (s.isEmpty()) return null
    val hasDot = s.contains('.')
    val hasComma = s.contains(',')
    when {
        hasDot && hasComma -> {
            val lastDot = s.lastIndexOf('.')
            val lastComma = s.lastIndexOf(',')
            s = if (lastComma > lastDot) s.replace(".", "").replace(',', '.') else s.replace(",", "")
        }
        hasComma -> {
            val parts = s.split(',')
            s = if (parts.size == 2 && parts[1].length <= 3) s.replace(',', '.') else s.replace(",", "")
        }
        hasDot -> {
            val parts = s.split('.')
            if (parts.size > 2 && parts.drop(1).all { it.length == 3 }) {
                s = s.replace(".", "")
            } else if (parts.size > 2) {
                val last = parts.last()
                val intPart = parts.dropLast(1).joinToString("")
                s = "$intPart.$last"
            }
        }
    }
    s = s.trim('.')
    if (s.isEmpty() || s.all { it == '.' } || s.length > 12) return null
    return s
}

/** Parse the JSON text returned by any provider (tolerates markdown code fences). Pure. */
fun parseGeminiAnalysisText(text: String): GeminiAnalysis? {
    val clean = text.trim()
    val start = clean.indexOf('{')
    val end = clean.lastIndexOf('}')
    if (start < 0 || end <= start) return null
    val obj = try { JSONObject(clean.substring(start, end + 1)) } catch (_: Exception) { return null }
    fun get(vararg keys: String): String {
        for (k in keys) {
            val v = obj.optString(k, "").trim()
            if (v.isNotEmpty()) return v
        }
        return ""
    }
    var role = get("register_role", "registerRole", "rol_registro", "role").lowercase(Locale.US)
    val code = get("register_code", "registerCode", "codigo_registro", "code")
    if (role.isEmpty() && code.isNotEmpty()) role = bidirRegisterRole(code) ?: ""
    val serial = get("serial", "serial_number", "serie")
    val serialClean = if (serial.filter { it.isLetterOrDigit() }.length < 3) "" else serial
    return GeminiAnalysis(
        serial = serialClean,
        reading = normalizeAiReading(get("reading", "lectura", "value")) ?: "",
        registerCode = code,
        registerRole = role,
        meterKind = get("meter_kind", "meterKind", "kind").lowercase(Locale.US),
        meterType = get("meter_type", "meterType", "type").lowercase(Locale.US),
        confidence = get("confidence", "confianza").lowercase(Locale.US),
        explanation = get("explanation", "explicacion", "explicación", "notes"),
    )
}

/** Extract the model text from a Gemini generateContent JSON response and parse the suggestion. */
fun parseGeminiHttpBody(body: String): GeminiAnalysis? {
    val root = try { JSONObject(body) } catch (_: Exception) { return null }
    val cands = root.optJSONArray("candidates") ?: return null
    val first = cands.optJSONObject(0) ?: return null
    val parts = first.optJSONObject("content")?.optJSONArray("parts") ?: return null
    val text = buildString {
        for (i in 0 until parts.length()) {
            val t = parts.optJSONObject(i)?.optString("text", "") ?: ""
            if (t.isNotEmpty()) append(t)
        }
    }
    if (text.isBlank()) return null
    return parseGeminiAnalysisText(text)
}

/** Extract the model text from an OpenRouter (OpenAI-compatible) chat completion response. Pure. */
fun parseOpenRouterHttpBody(body: String): GeminiAnalysis? {
    val root = try { JSONObject(body) } catch (_: Exception) { return null }
    val choices = root.optJSONArray("choices") ?: return null
    val message = choices.optJSONObject(0)?.optJSONObject("message") ?: return null
    val text = when (val content = message.opt("content")) {
        is String -> content
        is JSONArray -> buildString {
            for (i in 0 until content.length()) {
                val part = content.opt(i)
                when (part) {
                    is String -> append(part)
                    is JSONObject -> append(part.optString("text", ""))
                }
            }
        }
        else -> ""
    }
    if (text.isBlank()) return null
    return parseGeminiAnalysisText(text)
}

fun geminiFinishReason(body: String): String? = try {
    JSONObject(body).optJSONArray("candidates")?.optJSONObject(0)?.optString("finishReason", "")?.ifEmpty { null }
} catch (_: Exception) { null }

private fun geminiPrompt(): String = """
Eres un asistente experto en leer fotografías de medidores de electricidad y agua (CFE, MIAL, medidores digitales, analógicos y bidireccionales).
Examina la imagen y devuelve SOLO un objeto JSON válido, sin texto adicional, con exactamente estas claves:
{"serial":"","reading":"","register_code":"","register_role":"","meter_kind":"","meter_type":"","confidence":"","explanation":""}

Reglas:
- "serial": la serie impresa en la etiqueta/placa del medidor (por ejemplo "CFE ABC123" o "ABC123" o la serie numérica del medidor de agua). Copia los caracteres exactamente como se ven; conserva el prefijo CFE si aparece. Vacío si no se ve.
- "reading": los dígitos de la lectura principal del LCD/dial, sin separadores de miles ni unidades. Conserva los ceros a la izquierda (por ejemplo "012345"). Si hay decimales visibles usa punto. Vacío si no se puede leer.
- "register_code": el código pequeño del registro que aparece cerca de "kW" en medidores bidireccionales (1, 01, 23, 2, 2.8.0, etc.). Vacío si no hay.
- "register_role": "consumption" para 1/01 (importación/consumo) o "export" para 23/2/2.8.0 (exportación/entregado). Vacío si no aplica.
- "meter_kind": "electricity" o "water". "meter_type": "digital", "bidirectional", "analog" o "mechanical" según lo que veas.
- "confidence": "high", "medium" o "low" según la claridad de la lectura.
- "explanation": breve explicación en español de dónde leíste cada dato y cualquier duda (máximo 2 frases).
No inventes valores: si un dígito no es claro, indícalo en explanation y usa confidence "low". No devuelvas markdown ni bloques de código.
""".trim()

private fun apiErrorMessage(body: String): String {
    return try {
        JSONObject(body).optJSONObject("error")?.optString("message", "")?.ifEmpty { body.take(300) } ?: body.take(300)
    } catch (_: Exception) { body.take(300) }
}

private fun encodePhotoBase64(ctx: Context, uri: Uri, rotation: Int): String {
    val base = loadNormalizedBitmap(ctx, uri) ?: throw IllegalStateException("No se pudo abrir la foto")
    var bmp = rotateBitmapClockwise(base, rotation)
    val maxSide = 2048
    if (bmp.width > maxSide || bmp.height > maxSide) {
        val scale = maxSide.toFloat() / maxOf(bmp.width, bmp.height).toFloat()
        val nw = maxOf(1, (bmp.width * scale).toInt())
        val nh = maxOf(1, (bmp.height * scale).toInt())
        bmp = Bitmap.createScaledBitmap(bmp, nw, nh, true)
    }
    val bytes = ByteArrayOutputStream().use { out ->
        bmp.compress(Bitmap.CompressFormat.JPEG, 86, out)
        out.toByteArray()
    }
    if (bytes.size > 15 * 1024 * 1024) throw IllegalStateException("La foto es demasiado grande para enviarla a la IA")
    return Base64.encodeToString(bytes, Base64.NO_WRAP)
}

private fun requestGemini(ctx: Context, b64: String, apiKey: String, model: String): GeminiAnalysis {
    val key = apiKey.trim()
    if (key.isEmpty()) throw IllegalStateException("Configura tu clave de Gemini en Ajustes → Análisis con IA")
    val parts = JSONArray()
        .put(JSONObject().put("text", geminiPrompt()))
        .put(JSONObject().put("inline_data", JSONObject().put("mime_type", "image/jpeg").put("data", b64)))
    val contents = JSONArray().put(JSONObject().put("role", "user").put("parts", parts))
    val generationConfig = JSONObject().put("temperature", 0.0).put("responseMimeType", "application/json")
    val requestBody = JSONObject().put("contents", contents).put("generationConfig", generationConfig).toString()
    val modelId = normalizeGeminiModel(model)
    val url = URL("https://generativelanguage.googleapis.com/v1beta/models/$modelId:generateContent")
    val conn = (url.openConnection() as HttpURLConnection)
    val code: Int
    val responseText: String
    try {
        conn.requestMethod = "POST"
        conn.connectTimeout = 15_000
        conn.readTimeout = 120_000
        conn.doOutput = true
        conn.setRequestProperty("Content-Type", "application/json; charset=utf-8")
        conn.setRequestProperty("x-goog-api-key", key)
        conn.outputStream.use { it.write(requestBody.toByteArray(Charsets.UTF_8)) }
        code = conn.responseCode
        val stream = if (code in 200..299) conn.inputStream else conn.errorStream
        responseText = stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() } ?: ""
    } catch (e: IOException) {
        throw IllegalStateException("No se pudo conectar con Gemini: ${e.message ?: "error de red"}")
    } finally {
        conn.disconnect()
    }
    if (code !in 200..299) {
        val msg = apiErrorMessage(responseText)
        val hint = when (code) {
            400, 403 -> " (revisa la API key y que la API Generative Language esté habilitada)"
            404 -> " (revisa el nombre del modelo en Ajustes)"
            429 -> " (cuota agotada; espera o revisa tu plan)"
            else -> ""
        }
        throw IllegalStateException("Gemini HTTP $code: $msg$hint")
    }
    parseGeminiHttpBody(responseText)?.let { return it }
    val reason = geminiFinishReason(responseText)
    throw IllegalStateException(
        if (reason != null) "Gemini no devolvió una lectura (finishReason=$reason)" else "No se pudo interpretar la respuesta de Gemini"
    )
}

/**
 * Send the photo (EXIF-normalized, rotated, max 2048 px JPEG) to Gemini and return its suggestion.
 * Blocking network call; invoke from a background thread (Dispatchers.IO).
 */
fun analyzePhotoWithGemini(ctx: Context, uri: Uri, rotation: Int, apiKey: String, model: String): GeminiAnalysis {
    return requestGemini(ctx, encodePhotoBase64(ctx, uri, rotation), apiKey, model)
}

private fun requestOpenRouter(ctx: Context, b64: String, apiKey: String, model: String): GeminiAnalysis {
    val key = apiKey.trim()
    if (key.isEmpty()) throw IllegalStateException("Configura tu clave de OpenRouter en Ajustes → Análisis con IA")
    val modelId = normalizeOpenRouterModel(model)
    if (!isOpenRouterFreeModel(modelId)) {
        throw IllegalStateException("OpenRouter en esta app solo usa modelos gratuitos (:free; ej. $OPENROUTER_DEFAULT_MODEL)")
    }
    val content = JSONArray()
        .put(JSONObject().put("type", "text").put("text", geminiPrompt()))
        .put(
            JSONObject().put("type", "image_url")
                .put("image_url", JSONObject().put("url", "data:image/jpeg;base64,$b64"))
        )
    val messages = JSONArray().put(JSONObject().put("role", "user").put("content", content))
    val requestBody = JSONObject()
        .put("model", modelId)
        .put("messages", messages)
        .put("temperature", 0.0)
        .toString()
    val url = URL(OPENROUTER_URL)
    val conn = (url.openConnection() as HttpURLConnection)
    val code: Int
    val responseText: String
    try {
        conn.requestMethod = "POST"
        conn.connectTimeout = 15_000
        conn.readTimeout = 120_000
        conn.doOutput = true
        conn.setRequestProperty("Content-Type", "application/json; charset=utf-8")
        conn.setRequestProperty("Authorization", "Bearer $key")
        conn.setRequestProperty("HTTP-Referer", "https://github.com/letoloke/letocons")
        conn.setRequestProperty("X-Title", "letocons")
        conn.outputStream.use { it.write(requestBody.toByteArray(Charsets.UTF_8)) }
        code = conn.responseCode
        val stream = if (code in 200..299) conn.inputStream else conn.errorStream
        responseText = stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() } ?: ""
    } catch (e: IOException) {
        throw IllegalStateException("No se pudo conectar con OpenRouter: ${e.message ?: "error de red"}")
    } finally {
        conn.disconnect()
    }
    if (code !in 200..299) {
        val msg = apiErrorMessage(responseText)
        val hint = when (code) {
            401 -> " (revisa tu API key de OpenRouter en Ajustes)"
            402 -> " (las cuentas sin saldo solo pueden usar modelos :free; revisa tu saldo o usa otro modelo gratuito)"
            404 -> " (modelo no disponible; elige otro modelo gratuito :free en Ajustes)"
            429 -> " (límite gratis de OpenRouter: 20/min y 50/día, o 1,000/día con $10 de crédito)"
            else -> ""
        }
        throw IllegalStateException("OpenRouter HTTP $code: $msg$hint")
    }
    parseOpenRouterHttpBody(responseText)?.let { return it }
    val err = try { JSONObject(responseText).optJSONObject("error")?.optString("message", "") ?: "" } catch (_: Exception) { "" }
    throw IllegalStateException(
        if (err.isNotBlank()) "OpenRouter: $err" else "No se pudo interpretar la respuesta de OpenRouter"
    )
}

/** Send the photo to OpenRouter using a free vision model (only :free / openrouter/free allowed). */
fun analyzePhotoWithOpenRouter(ctx: Context, uri: Uri, rotation: Int, apiKey: String, model: String): GeminiAnalysis {
    return requestOpenRouter(ctx, encodePhotoBase64(ctx, uri, rotation), apiKey, model)
}

/**
 * Provider selector + fallback for Android:
 * - Primary provider is Gemini or OpenRouter (from Settings).
 * - When Gemini is primary and fails (quota/model/network), tries OpenRouter free if enabled.
 */
fun analyzePhotoWithAi(ctx: Context, uri: Uri, rotation: Int): AiCallResult {
    val provider = storedAiProvider(ctx)
    if (provider == AI_PROVIDER_OPENROUTER) {
        val key = openRouterKey(ctx)
        if (key.isBlank()) throw IllegalStateException("Configura tu clave de OpenRouter en Ajustes → Análisis con IA")
        val model = openRouterModel(ctx)
        val analysis = analyzePhotoWithOpenRouter(ctx, uri, rotation, key, model)
        return AiCallResult(analysis, "OpenRouter gratis", model, false)
    }
    val gkey = geminiKey(ctx)
    if (gkey.isNotBlank()) {
        val gmodel = geminiModel(ctx)
        return try {
            val analysis = analyzePhotoWithGemini(ctx, uri, rotation, gkey, gmodel)
            AiCallResult(analysis, "Gemini", gmodel, false)
        } catch (e: Exception) {
            if (!storedOpenRouterFallback(ctx)) throw e
            val okey = openRouterKey(ctx)
            if (okey.isBlank()) {
                throw IllegalStateException("${e.message} · Respaldo OpenRouter no configurado: añade tu API key de OpenRouter en Ajustes")
            }
            val omodel = openRouterModel(ctx)
            try {
                val analysis = analyzePhotoWithOpenRouter(ctx, uri, rotation, okey, omodel)
                AiCallResult(analysis, "OpenRouter gratis (respaldo)", omodel, true)
            } catch (e2: Exception) {
                throw IllegalStateException("Gemini falló: ${e.message} · OpenRouter también falló: ${e2.message}")
            }
        }
    }
    // No Gemini key: use OpenRouter fallback if enabled, otherwise report configuration error.
    val okey = openRouterKey(ctx)
    if (storedOpenRouterFallback(ctx) && okey.isNotBlank()) {
        val omodel = openRouterModel(ctx)
        val analysis = analyzePhotoWithOpenRouter(ctx, uri, rotation, okey, omodel)
        return AiCallResult(analysis, "OpenRouter gratis (respaldo)", omodel, true)
    }
    throw IllegalStateException("Configura tu clave de Gemini o de OpenRouter en Ajustes → Análisis con IA")
}
