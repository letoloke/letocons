package com.letobank.letocons

import android.content.Context
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.text.Normalizer
import java.time.Instant
import java.time.LocalDate
import java.time.temporal.ChronoUnit
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

// ------------------------------------------------------------------ data model

data class Reading(
    var id: Long,
    var date: String,
    var value: Double,
    var source: String,
    var ocrValue: Double? = null,
    var note: String? = null,
    var confirmed: Boolean = true,
    var createdAt: String,
    var updatedAt: String,
    var photoId: Long? = null,
)

data class Target(
    var metric: String,
    var period: String,
    var amount: Double,
    var enabled: Boolean = true,
)

data class Register(
    var id: Long,
    var meterId: Long,
    var name: String,
    var role: String,
    var enabled: Boolean = true,
    var sortOrder: Int = 0,
    var readings: MutableList<Reading> = mutableListOf(),
    var targets: MutableList<Target> = mutableListOf(),
)

data class TariffBlock(var upTo: Double?, var price: Double)

data class Tariff(
    var name: String,
    var kind: String,
    var currency: String,
    var taxPct: Double,
    var fixedCharge: Double,
    var flatPrice: Double? = null,
    var feedInPrice: Double? = null,
    var cycleAnchor: String,
    var cycleDays: Int = 60,
    var active: Boolean = true,
    var updatedAt: String = "",
    var blocks: MutableList<TariffBlock> = mutableListOf(),
)

data class BillingPeriod(
    var startDate: String,
    var endDate: String,
    var note: String? = null,
)

data class Meter(
    var id: Long,
    var name: String,
    var kind: String,
    var serial: String? = null,
    var location: String? = null,
    var meterType: String = "digital",
    var readingDecimals: Int = 0,
    var notes: String? = null,
    var color: String? = null,
    var sortOrder: Int = 0,
    var archived: Boolean = false,
    var createdAt: String = "",
    var updatedAt: String = "",
    var registers: MutableList<Register> = mutableListOf(),
    var tariff: Tariff? = null,
    var billingPeriods: MutableList<BillingPeriod> = mutableListOf(),
)

data class PhotoAsset(
    var id: Long,
    var originalName: String,
    var storedPath: String,
    var sha256: String,
    var takenAt: String? = null,
    var importedAt: String = "",
    var byteSize: Long = 0,
    var ocrText: String? = null,
    var ocrCandidate: Double? = null,
    var purgeAfter: String = "",
    var meterId: Long? = null,
    var registerId: Long? = null,
    var readingDate: String? = null,
)

data class AppData(
    var meters: MutableList<Meter> = mutableListOf(),
    var photos: MutableList<PhotoAsset> = mutableListOf(),
    var nextId: Long = 1,
    var groups: MutableList<String> = mutableListOf(),
)

data class ImportReport(
    var metersCreated: Int = 0,
    var metersUpdated: Int = 0,
    var registersCreated: Int = 0,
    var tariffsUpdated: Int = 0,
    var readingsNew: Int = 0,
    var readingsUpdated: Int = 0,
    var readingsUnchanged: Int = 0,
    var photosAdded: Int = 0,
    var photosLinked: Int = 0,
    var otherUpdates: Int = 0,
    var sourceName: String = "",
) {
    fun summary(): String =
        "$metersCreated medidor(es) nuevo(s), $metersUpdated actualizado(s) · $readingsNew lectura(s) nueva(s), $readingsUpdated actualizada(s), $readingsUnchanged sin cambio · $photosAdded foto(s) añadida(s)"
}

// ------------------------------------------------------------------ helpers

fun normKey(s: String): String {
    val n = Normalizer.normalize(s.trim().lowercase(), Normalizer.Form.NFD).replace(Regex("\\p{M}+"), "")
    return n.replace('³', '3').replace(Regex("[^a-z0-9]+"), " ").trim()
}

fun nowIso(): String = java.time.format.DateTimeFormatter.ISO_INSTANT.format(Instant.now().truncatedTo(ChronoUnit.SECONDS))

fun todayLocal(): LocalDate = LocalDate.now()

fun parseDateLoose(s: String): LocalDate? {
    val t = s.trim()
    if (t.isEmpty()) return null
    val patterns = listOf("yyyy-MM-dd", "yyyy/MM/dd", "dd/MM/yyyy", "dd-MM-yyyy", "dd.MM.yyyy", "yyyyMMdd")
    for (p in patterns) {
        try {
            return LocalDate.parse(t, java.time.format.DateTimeFormatter.ofPattern(p))
        } catch (_: Exception) {
        }
    }
    return null
}

fun JSONObject.optStr(key: String): String? = if (!has(key) || isNull(key)) null else optString(key)
fun JSONObject.optDbl(key: String): Double? = if (!has(key) || isNull(key)) null else optDouble(key)
fun JSONObject.putNotNull(key: String, value: Any?): JSONObject {
    if (value != null) put(key, value)
    return this
}

private fun sha256(bytes: ByteArray): String {
    val md = MessageDigest.getInstance("SHA-256")
    return md.digest(bytes).joinToString("") { "%02x".format(it) }
}

// ------------------------------------------------------------------ storage

object Store {
    const val DATA_FILE = "letocons.json"

    fun photosDir(ctx: Context): File = File(ctx.filesDir, "photos").apply { mkdirs() }

    fun load(ctx: Context): AppData {
        val f = File(ctx.filesDir, DATA_FILE)
        if (f.exists()) {
            try {
                val data = appDataFromJson(JSONObject(f.readText()))
                purgeExpired(ctx, data)
                return data
            } catch (_: Exception) {
                // Corrupt store: fall through to the seed if available, but keep the old file.
                f.renameTo(File(ctx.filesDir, "letocons.corrupt.json"))
            }
        }
        val data = AppData()
        try {
            ctx.assets.open("seed.letocons.zip").use { importBundle(ctx, data, it, "seed.letocons.zip") }
            if (data.groups.isEmpty()) data.groups = initialGroups(data)
            purgeExpired(ctx, data)
            save(ctx, data)
        } catch (_: Exception) {
        }
        return data
    }

    fun save(ctx: Context, data: AppData) {
        val f = File(ctx.filesDir, DATA_FILE)
        val tmp = File(ctx.filesDir, "$DATA_FILE.tmp")
        tmp.writeText(appDataToJson(data).toString())
        if (f.exists()) f.delete()
        tmp.renameTo(f)
    }

    /** Remove audit photos past their 90-day purge date; readings are kept. */
    fun purgeExpired(ctx: Context, data: AppData) {
        val now = nowIso()
        val dir = photosDir(ctx)
        val it = data.photos.iterator()
        while (it.hasNext()) {
            val p = it.next()
            if (p.purgeAfter <= now) {
                File(dir, p.storedPath).delete()
                for (m in data.meters) for (r in m.registers) for (rd in r.readings) {
                    if (rd.photoId == p.id) rd.photoId = null
                }
                it.remove()
            }
        }
    }

    fun findMeterBySerialOrName(data: AppData, serial: String?, name: String): Meter? {
        val s = serial?.trim().orEmpty()
        if (s.isNotEmpty()) data.meters.firstOrNull { normKey(it.serial ?: "") == normKey(s) }?.let { return it }
        return data.meters.firstOrNull { normKey(it.name) == normKey(name) }
    }

    fun defaultRegister(meter: Meter): Register? =
        meter.registers.firstOrNull { it.enabled && it.role == "consumption" }
            ?: meter.registers.firstOrNull { it.enabled }
            ?: meter.registers.firstOrNull()

    fun newId(data: AppData): Long {
        data.nextId += 1
        return data.nextId
    }

    fun defaultTariff(kind: String): Tariff {
        return if (kind == "water") {
            Tariff(
                name = "Agua (tarifa plana — editar precio en escritorio)",
                kind = "flat",
                currency = "MXN",
                taxPct = 0.0,
                fixedCharge = 0.0,
                flatPrice = 0.0,
                feedInPrice = null,
                cycleAnchor = "2026-01-01",
                cycleDays = 60,
            )
        } else {
            Tariff(
                name = "CFE 1D (predeterminada)",
                kind = "block",
                currency = "MXN",
                taxPct = 16.0,
                fixedCharge = 148.22,
                flatPrice = null,
                feedInPrice = 0.0,
                cycleAnchor = "2026-01-01",
                cycleDays = 60,
                blocks = mutableListOf(
                    TariffBlock(350.0, 1.010),
                    TariffBlock(800.0, 1.171),
                    TariffBlock(1200.0, 1.505),
                    TariffBlock(null, 4.016),
                ),
            )
        }
    }

    fun addMeter(
        data: AppData,
        name: String,
        kind: String,
        serial: String?,
        location: String?,
        meterType: String,
        readingDecimals: Int,
        notes: String?,
    ): Meter {
        val now = nowIso()
        val m = Meter(
            id = newId(data),
            name = name.trim(),
            kind = kind,
            serial = serial?.trim()?.takeIf { it.isNotEmpty() },
            location = location?.trim()?.takeIf { it.isNotEmpty() },
            meterType = meterType,
            readingDecimals = readingDecimals,
            notes = notes?.trim()?.takeIf { it.isNotEmpty() },
            sortOrder = (data.meters.maxOfOrNull { it.sortOrder } ?: 0) + 1,
            createdAt = now,
            updatedAt = now,
        )
        val reg = Register(id = newId(data), meterId = m.id, name = "Consumo", role = "consumption")
        m.registers.add(reg)
        m.tariff = defaultTariff(kind)
        data.meters.add(m)
        ensureGroup(data, m.location)
        return m
    }

    fun addRegister(data: AppData, meter: Meter, name: String, role: String): Register {
        val reg = Register(id = newId(data), meterId = meter.id, name = name.trim(), role = role, sortOrder = meter.registers.size)
        meter.registers.add(reg)
        meter.updatedAt = nowIso()
        return reg
    }

    /** Insert or update (by date) a reading on a register. */
    fun upsertReading(
        data: AppData,
        register: Register,
        date: String,
        value: Double,
        source: String,
        ocrValue: Double?,
        note: String?,
        photoId: Long? = null,
    ): Reading {
        val now = nowIso()
        val existing = register.readings.firstOrNull { it.date == date }
        val reading: Reading
        if (existing != null) {
            existing.value = value
            existing.source = source
            existing.ocrValue = ocrValue
            existing.note = note
            existing.confirmed = true
            existing.updatedAt = now
            if (photoId != null) existing.photoId = photoId
            reading = existing
        } else {
            reading = Reading(
                id = newId(data), date = date, value = value, source = source, ocrValue = ocrValue,
                note = note, confirmed = true, createdAt = now, updatedAt = now, photoId = photoId,
            )
            register.readings.add(reading)
        }
        register.readings.sortBy { it.date }
        return reading
    }

    /** Copy the picked photo into the app's audit folder and register it. */
    fun savePhoto(ctx: Context, data: AppData, uri: Uri, candidate: Double?, ocrText: String?, takenAt: String? = null): PhotoAsset {
        val bytes = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: throw IllegalStateException("No se pudo leer la foto")
        val sha = sha256(bytes)
        val mime = ctx.contentResolver.getType(uri).orEmpty()
        val ext = when {
            mime.contains("png") -> "png"
            mime.contains("webp") -> "webp"
            mime.contains("heic") || mime.contains("heif") -> "heic"
            else -> "jpg"
        }
        val stored = "$sha.$ext"
        val dir = photosDir(ctx)
        val dest = File(dir, stored)
        if (!dest.exists()) dest.writeBytes(bytes)
        data.photos.firstOrNull { it.sha256 == sha }?.let { return it }
        val now = Instant.now()
        val p = PhotoAsset(
            id = newId(data),
            originalName = "foto_${LocalDate.now()}.$ext",
            storedPath = stored,
            sha256 = sha,
            takenAt = takenAt?.takeIf { it.isNotBlank() } ?: now.toString().take(19),
            importedAt = nowIso(),
            byteSize = bytes.size.toLong(),
            ocrText = ocrText,
            ocrCandidate = candidate,
            purgeAfter = java.time.format.DateTimeFormatter.ISO_INSTANT.format(now.plus(90, ChronoUnit.DAYS).truncatedTo(ChronoUnit.SECONDS)),
        )
        data.photos.add(p)
        return p
    }

    // -------------------------------------------------------------- app JSON

    private fun appDataToJson(data: AppData): JSONObject {
        val root = JSONObject()
        root.put("nextId", data.nextId)
        val groups = JSONArray()
        for (g in normalizeGroupList(data.groups)) groups.put(g)
        root.put("groups", groups)
        val meters = JSONArray()
        for (m in data.meters) meters.put(meterToJson(m, data))
        root.put("meters", meters)
        val photos = JSONArray()
        for (p in data.photos) photos.put(photoToJson(p))
        root.put("photos", photos)
        return root
    }

    private fun appDataFromJson(root: JSONObject): AppData {
        val data = AppData(nextId = root.optLong("nextId", 1))
        val meters = root.optJSONArray("meters") ?: JSONArray()
        for (i in 0 until meters.length()) data.meters.add(meterFromJson(meters.getJSONObject(i)))
        val photos = root.optJSONArray("photos") ?: JSONArray()
        for (i in 0 until photos.length()) data.photos.add(photoFromJson(photos.getJSONObject(i)))
        val savedGroups = root.optJSONArray("groups")
        if (savedGroups != null) {
            val items = ArrayList<String>()
            for (i in 0 until savedGroups.length()) items.add(savedGroups.optString(i))
            data.groups = normalizeGroupList(items)
            for (m in data.meters) ensureGroup(data, m.location)
        } else {
            data.groups = initialGroups(data)
        }
        if (data.nextId <= 1) data.nextId = (data.meters.flatMap { m -> listOf(m.id) + m.registers.flatMap { r -> listOf(r.id) + r.readings.map { it.id } } } + data.photos.map { it.id }).maxOrNull() ?: 1
        return data
    }

    private fun targetToJson(t: Target): JSONObject = JSONObject()
        .put("metric", t.metric).put("period", t.period).put("amount", t.amount).put("enabled", t.enabled)

    private fun targetFromJson(o: JSONObject): Target = Target(
        metric = o.optString("metric", "usage"), period = o.optString("period", "monthly"),
        amount = o.optDouble("amount", 0.0), enabled = o.optBoolean("enabled", true),
    )

    private fun readingToJson(r: Reading): JSONObject = JSONObject()
        .put("date", r.date).put("value", r.value).put("source", r.source)
        .putNotNull("ocr_value", r.ocrValue).putNotNull("note", r.note)
        .put("confirmed", r.confirmed).put("created_at", r.createdAt).put("updated_at", r.updatedAt)

    private fun readingFromJson(o: JSONObject): Reading {
        val r = Reading(
            id = 0, date = o.optString("date"), value = o.optDouble("value", 0.0),
            source = o.optString("source", "manual"), ocrValue = o.optDbl("ocr_value"),
            note = o.optStr("note"), confirmed = o.optBoolean("confirmed", true),
            createdAt = o.optString("created_at", o.optString("updated_at")),
            updatedAt = o.optString("updated_at", o.optString("created_at")),
        )
        return r
    }

    private fun registerCoreToJson(r: Register): JSONObject = JSONObject()
        .put("name", r.name).put("role", r.role).put("enabled", r.enabled).put("sort_order", r.sortOrder)

    private fun registerToJson(r: Register): JSONObject {
        val o = registerCoreToJson(r)
        val readings = JSONArray(); for (x in r.readings) readings.put(readingToJson(x)); o.put("readings", readings)
        val targets = JSONArray(); for (x in r.targets) targets.put(targetToJson(x)); o.put("targets", targets)
        return o
    }

    private fun registerFromJson(o: JSONObject, meterId: Long): Register {
        val r = Register(
            id = 0, meterId = meterId, name = o.optString("name"), role = o.optString("role", "consumption"),
            enabled = o.optBoolean("enabled", true), sortOrder = o.optInt("sort_order", 0),
        )
        val readings = o.optJSONArray("readings") ?: JSONArray()
        for (i in 0 until readings.length()) r.readings.add(readingFromJson(readings.getJSONObject(i)))
        val targets = o.optJSONArray("targets") ?: JSONArray()
        for (i in 0 until targets.length()) r.targets.add(targetFromJson(targets.getJSONObject(i)))
        return r
    }

    private fun tariffToJson(t: Tariff): JSONObject {
        val o = JSONObject()
            .put("name", t.name).put("kind", t.kind).put("currency", t.currency)
            .put("tax_pct", t.taxPct).put("fixed_charge", t.fixedCharge)
            .putNotNull("flat_price", t.flatPrice).putNotNull("feed_in_price", t.feedInPrice)
            .put("cycle_anchor", t.cycleAnchor).put("cycle_days", t.cycleDays)
            .put("active", t.active).put("updated_at", t.updatedAt)
        val blocks = JSONArray()
        for (b in t.blocks) blocks.put(JSONObject().put("up_to", b.upTo ?: JSONObject.NULL).put("price", b.price))
        o.put("blocks", blocks)
        return o
    }

    private fun tariffFromJson(o: JSONObject): Tariff {
        val t = Tariff(
            name = o.optString("name", "Tarifa"), kind = o.optString("kind", "flat"),
            currency = o.optString("currency", "MXN"), taxPct = o.optDouble("tax_pct", 0.0),
            fixedCharge = o.optDouble("fixed_charge", 0.0), flatPrice = o.optDbl("flat_price"),
            feedInPrice = o.optDbl("feed_in_price"), cycleAnchor = o.optString("cycle_anchor", "2026-01-01"),
            cycleDays = o.optInt("cycle_days", 60), active = o.optBoolean("active", true),
            updatedAt = o.optString("updated_at", ""),
        )
        val blocks = o.optJSONArray("blocks") ?: JSONArray()
        for (i in 0 until blocks.length()) {
            val b = blocks.getJSONObject(i)
            t.blocks.add(TariffBlock(if (b.isNull("up_to")) null else b.optDouble("up_to"), b.optDouble("price", 0.0)))
        }
        return t
    }

    private fun periodToJson(p: BillingPeriod): JSONObject = JSONObject()
        .put("start_date", p.startDate).put("end_date", p.endDate).putNotNull("note", p.note)

    private fun periodFromJson(o: JSONObject): BillingPeriod = BillingPeriod(
        startDate = o.optString("start_date"), endDate = o.optString("end_date"), note = o.optStr("note"),
    )

    private fun meterToJson(m: Meter, data: AppData): JSONObject {
        val o = JSONObject()
            .put("name", m.name).put("kind", m.kind).putNotNull("serial", m.serial).putNotNull("location", m.location)
            .put("meter_type", m.meterType).put("reading_decimals", m.readingDecimals).putNotNull("notes", m.notes)
            .putNotNull("color", m.color).put("sort_order", m.sortOrder).put("archived", m.archived)
            .put("created_at", m.createdAt).put("updated_at", m.updatedAt)
            .put("id", m.id)
        val regs = JSONArray(); for (r in m.registers) regs.put(registerToJson(r)); o.put("registers", regs)
        m.tariff?.let { o.put("tariff", tariffToJson(it)) }
        val periods = JSONArray(); for (p in m.billingPeriods) periods.put(periodToJson(p)); o.put("billing_periods", periods)
        return o
    }

    private fun meterFromJson(o: JSONObject): Meter {
        val m = Meter(
            id = o.optLong("id", 0), name = o.optString("name"), kind = o.optString("kind", "electricity"),
            serial = o.optStr("serial"), location = o.optStr("location"), meterType = o.optString("meter_type", "digital"),
            readingDecimals = o.optInt("reading_decimals", 0), notes = o.optStr("notes"), color = o.optStr("color"),
            sortOrder = o.optInt("sort_order", 0), archived = o.optBoolean("archived", false),
            createdAt = o.optString("created_at", ""), updatedAt = o.optString("updated_at", ""),
        )
        val regs = o.optJSONArray("registers") ?: JSONArray()
        for (i in 0 until regs.length()) {
            val r = registerFromJson(regs.getJSONObject(i), m.id)
            m.registers.add(r)
        }
        o.optJSONObject("tariff")?.let { m.tariff = tariffFromJson(it) }
        val periods = o.optJSONArray("billing_periods") ?: JSONArray()
        for (i in 0 until periods.length()) m.billingPeriods.add(periodFromJson(periods.getJSONObject(i)))
        return m
    }

    private fun photoToJson(p: PhotoAsset): JSONObject = JSONObject()
        .put("id", p.id).put("originalName", p.originalName).put("storedPath", p.storedPath).put("sha256", p.sha256)
        .putNotNull("takenAt", p.takenAt).put("importedAt", p.importedAt).put("byteSize", p.byteSize)
        .putNotNull("ocrText", p.ocrText).putNotNull("ocrCandidate", p.ocrCandidate).put("purgeAfter", p.purgeAfter)
        .putNotNull("meterId", p.meterId).putNotNull("registerId", p.registerId).putNotNull("readingDate", p.readingDate)

    private fun photoFromJson(o: JSONObject): PhotoAsset = PhotoAsset(
        id = o.optLong("id", 0), originalName = o.optString("originalName"), storedPath = o.optString("storedPath"),
        sha256 = o.optString("sha256"), takenAt = o.optStr("takenAt"), importedAt = o.optString("importedAt"),
        byteSize = o.optLong("byteSize", 0), ocrText = o.optStr("ocrText"), ocrCandidate = o.optDbl("ocrCandidate"),
        purgeAfter = o.optString("purgeAfter"), meterId = if (o.has("meterId") && !o.isNull("meterId")) o.optLong("meterId") else null,
        registerId = if (o.has("registerId") && !o.isNull("registerId")) o.optLong("registerId") else null,
        readingDate = o.optStr("readingDate"),
    )

    // -------------------------------------------------------------- bundle format (.letocons.zip)

    private fun bundlePhotoToJson(p: PhotoAsset, data: AppData): JSONObject {
        val o = JSONObject()
            .put("original_name", p.originalName).put("stored_path", p.storedPath).put("sha256", p.sha256)
            .putNotNull("taken_at", p.takenAt).put("byte_size", p.byteSize).putNotNull("ocr_text", p.ocrText)
            .putNotNull("ocr_candidate", p.ocrCandidate).put("purge_after", p.purgeAfter)
        val meter = p.meterId?.let { id -> data.meters.firstOrNull { it.id == id } }
        val reg = p.registerId?.let { id -> meter?.registers?.firstOrNull { it.id == id } }
        if (meter != null) {
            o.putNotNull("meter_serial", meter.serial).put("meter_name", meter.name)
            if (reg != null) o.put("register_name", reg.name)
            p.readingDate?.let { o.put("reading_date", it) }
        }
        return o
    }

    private fun bundleMeterToJson(m: Meter): JSONObject {
        val o = JSONObject()
            .put("name", m.name).put("kind", m.kind).putNotNull("serial", m.serial).putNotNull("location", m.location)
            .put("meter_type", m.meterType).put("reading_decimals", m.readingDecimals).putNotNull("notes", m.notes)
            .putNotNull("color", m.color).put("sort_order", m.sortOrder).put("archived", m.archived)
            .put("created_at", m.createdAt).put("updated_at", m.updatedAt)
        val regs = JSONArray()
        for (r in m.registers) {
            val ro = registerCoreToJson(r)
            val readings = JSONArray(); for (x in r.readings) readings.put(readingToJson(x)); ro.put("readings", readings)
            val targets = JSONArray(); for (x in r.targets) targets.put(targetToJson(x)); ro.put("targets", targets)
            regs.put(ro)
        }
        o.put("registers", regs)
        m.tariff?.let { o.put("tariff", tariffToJson(it)) }
        val periods = JSONArray(); for (p in m.billingPeriods) periods.put(periodToJson(p)); o.put("billing_periods", periods)
        return o
    }

    fun buildBundle(data: AppData): JSONObject {
        val root = JSONObject()
        root.put("format", "letocons-bundle").put("version", 1).put("exported_at", nowIso())
        val groups = JSONArray(); for (g in normalizeGroupList(data.groups)) groups.put(g)
        root.put("groups", groups)
        val meters = JSONArray(); for (m in data.meters) meters.put(bundleMeterToJson(m)); root.put("meters", meters)
        val photos = JSONArray(); for (p in data.photos) photos.put(bundlePhotoToJson(p, data)); root.put("photos", photos)
        return root
    }

    fun exportBundle(ctx: Context, data: AppData, out: OutputStream) {
        val json = buildBundle(data).toString().toByteArray(Charsets.UTF_8)
        ZipOutputStream(out).use { zip ->
            zip.putNextEntry(ZipEntry("bundle.json"))
            zip.write(json)
            zip.closeEntry()
            val dir = photosDir(ctx)
            for (p in data.photos) {
                val f = File(dir, p.storedPath)
                if (f.exists()) {
                    zip.putNextEntry(ZipEntry("photos/${p.storedPath}"))
                    f.inputStream().use { it.copyTo(zip) }
                    zip.closeEntry()
                }
            }
        }
    }

    fun exportCsv(data: AppData): String = csvExport(data)

    /** Import/merge a `.letocons.zip` stream into `data` (seed and Android/desktop exchange use the same format). */
    fun importBundle(ctx: Context, data: AppData, input: InputStream, sourceName: String = ""): ImportReport {
        val entries = HashMap<String, ByteArray>()
        ZipInputStream(input).use { zip ->
            var e = zip.nextEntry
            while (e != null) {
                if (!e.isDirectory) entries[e.name] = zip.readBytes()
                e = zip.nextEntry
            }
        }
        val bundle = JSONObject(String(entries["bundle.json"] ?: throw IllegalStateException("El paquete no contiene bundle.json"), Charsets.UTF_8))
        if (bundle.optString("format") != "letocons-bundle") throw IllegalStateException("No es un paquete letocons")
        val report = ImportReport(sourceName = sourceName)
        val photosDir = photosDir(ctx)
        val incomingGroups = bundle.optJSONArray("groups")
        if (incomingGroups != null) {
            val items = ArrayList<String>()
            for (i in 0 until incomingGroups.length()) items.add(incomingGroups.optString(i))
            data.groups = normalizeGroupList(items)
        }

        val bms = bundle.optJSONArray("meters") ?: JSONArray()
        for (i in 0 until bms.length()) {
            val bm = bms.getJSONObject(i)
            val incomingUpdated = bm.optString("updated_at", "")
            val name = bm.optString("name")
            val serial = bm.optStr("serial")
            var meter = findMeterBySerialOrName(data, serial, name)
            if (meter != null) {
                if (incomingUpdated > meter.updatedAt) {
                    meter.name = name
                    meter.kind = bm.optString("kind", meter.kind)
                    meter.serial = serial
                    meter.location = bm.optStr("location")
                    meter.meterType = bm.optString("meter_type", meter.meterType)
                    meter.readingDecimals = bm.optInt("reading_decimals", meter.readingDecimals)
                    meter.notes = bm.optStr("notes")
                    meter.color = bm.optStr("color")
                    meter.sortOrder = bm.optInt("sort_order", meter.sortOrder)
                    meter.archived = bm.optBoolean("archived", meter.archived)
                    meter.updatedAt = incomingUpdated
                    report.metersUpdated++
                }
            } else {
                val now = nowIso()
                meter = Meter(
                    id = newId(data), name = name, kind = bm.optString("kind", "electricity"), serial = serial,
                    location = bm.optStr("location"), meterType = bm.optString("meter_type", "digital"),
                    readingDecimals = bm.optInt("reading_decimals", if (bm.optString("kind") == "water") 3 else 0),
                    notes = bm.optStr("notes"), color = bm.optStr("color"), sortOrder = bm.optInt("sort_order", 0),
                    archived = bm.optBoolean("archived", false),
                    createdAt = bm.optString("created_at", now).ifEmpty { now },
                    updatedAt = incomingUpdated.ifEmpty { now },
                )
                data.meters.add(meter)
                report.metersCreated++
            }

            val bregs = bm.optJSONArray("registers") ?: JSONArray()
            for (j in 0 until bregs.length()) {
                val br = bregs.getJSONObject(j)
                val rname = br.optString("name")
                var reg = meter.registers.firstOrNull { normKey(it.name) == normKey(rname) }
                if (reg == null) {
                    reg = Register(
                        id = newId(data), meterId = meter.id, name = rname, role = br.optString("role", "consumption"),
                        enabled = br.optBoolean("enabled", true), sortOrder = br.optInt("sort_order", meter.registers.size),
                    )
                    meter.registers.add(reg)
                    report.registersCreated++
                } else {
                    val role = br.optString("role", reg.role)
                    if (reg.role != role) reg.role = role
                    reg.enabled = br.optBoolean("enabled", reg.enabled)
                }
                val brs = br.optJSONArray("readings") ?: JSONArray()
                for (k in 0 until brs.length()) {
                    val b = brs.getJSONObject(k)
                    val date = b.optString("date")
                    val inc = Reading(
                        id = 0, date = date, value = b.optDouble("value", 0.0), source = b.optString("source", "manual"),
                        ocrValue = b.optDbl("ocr_value"), note = b.optStr("note"), confirmed = b.optBoolean("confirmed", true),
                        createdAt = b.optString("created_at", b.optString("updated_at")),
                        updatedAt = b.optString("updated_at", b.optString("created_at")),
                    )
                    val ex = reg.readings.firstOrNull { it.date == date }
                    if (ex == null) {
                        inc.id = newId(data)
                        reg.readings.add(inc)
                        report.readingsNew++
                    } else if (inc.updatedAt > ex.updatedAt) {
                        ex.value = inc.value; ex.source = inc.source; ex.ocrValue = inc.ocrValue; ex.note = inc.note
                        ex.confirmed = inc.confirmed; ex.updatedAt = inc.updatedAt
                        report.readingsUpdated++
                    } else {
                        report.readingsUnchanged++
                    }
                }
                reg.readings.sortBy { it.date }
                val bts = br.optJSONArray("targets") ?: JSONArray()
                for (k in 0 until bts.length()) {
                    val bt = bts.getJSONObject(k)
                    if (!bt.optBoolean("enabled", true)) continue
                    val metric = bt.optString("metric", "usage")
                    val period = bt.optString("period", "monthly")
                    val amount = bt.optDouble("amount", 0.0)
                    val ex = reg.targets.firstOrNull { it.metric == metric && it.period == period }
                    if (ex != null) ex.amount = amount else reg.targets.add(Target(metric, period, amount, true))
                    report.otherUpdates++
                }
            }
            bm.optJSONObject("tariff")?.let { bto ->
                val inc = tariffFromJson(bto)
                val ex = meter.tariff
                if (ex == null || inc.updatedAt > ex.updatedAt) {
                    meter.tariff = inc
                    report.tariffsUpdated++
                }
            }
            val bps = bm.optJSONArray("billing_periods") ?: JSONArray()
            for (j in 0 until bps.length()) {
                val bp = periodFromJson(bps.getJSONObject(j))
                if (bp.endDate > bp.startDate) {
                    val ex = meter.billingPeriods.firstOrNull { it.startDate == bp.startDate }
                    if (ex != null) { ex.endDate = bp.endDate; ex.note = bp.note } else meter.billingPeriods.add(bp)
                    report.otherUpdates++
                }
            }
        }

        // Photos.
        val bphotos = bundle.optJSONArray("photos") ?: JSONArray()
        for (i in 0 until bphotos.length()) {
            val bp = bphotos.getJSONObject(i)
            val sha = bp.optString("sha256")
            val stored = File(bp.optString("stored_path", "photo.bin")).name
            var photo = data.photos.firstOrNull { it.sha256 == sha }
            if (photo == null) {
                val bytes = entries["photos/${bp.optString("stored_path")}"] ?: continue
                if (sha256(bytes) != sha) continue
                val dest = File(photosDir, stored)
                if (!dest.exists()) dest.writeBytes(bytes)
                photo = PhotoAsset(
                    id = newId(data), originalName = bp.optString("original_name", stored), storedPath = stored, sha256 = sha,
                    takenAt = bp.optStr("taken_at"), importedAt = nowIso(), byteSize = bytes.size.toLong(),
                    ocrText = bp.optStr("ocr_text"), ocrCandidate = bp.optDbl("ocr_candidate"),
                    purgeAfter = bp.optString("purge_after", java.time.format.DateTimeFormatter.ISO_INSTANT.format(Instant.now().plus(90, ChronoUnit.DAYS).truncatedTo(ChronoUnit.SECONDS))),
                )
                data.photos.add(photo)
                report.photosAdded++
            }
            // Link to meter/register/date.
            val serial = bp.optStr("meter_serial")
            val mname = bp.optStr("meter_name")
            val meter = (if (serial != null) data.meters.firstOrNull { normKey(it.serial ?: "") == normKey(serial) } else null)
                ?: (if (mname != null) data.meters.firstOrNull { normKey(it.name) == normKey(mname) } else null)
            if (meter != null) {
                photo.meterId = meter.id
                val rname = bp.optStr("register_name")
                val rdate = bp.optStr("reading_date")
                if (rname != null && rdate != null) {
                    val reg = meter.registers.firstOrNull { normKey(it.name) == normKey(rname) }
                    if (reg != null) {
                        val reading = reg.readings.firstOrNull { it.date == rdate }
                        if (reading != null) {
                            photo.registerId = reg.id
                            photo.readingDate = rdate
                            if (reading.photoId == null) reading.photoId = photo.id
                            report.photosLinked++
                        }
                    }
                }
            }
        }
        data.meters.sortBy { it.sortOrder }
        if (data.groups.isEmpty() && data.meters.isNotEmpty()) {
            data.groups = initialGroups(data)
        } else {
            for (m in data.meters) ensureGroup(data, m.location)
        }
        return report
    }
}
