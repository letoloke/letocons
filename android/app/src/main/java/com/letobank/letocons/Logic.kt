package com.letobank.letocons

import java.time.DayOfWeek
import java.time.LocalDate
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.roundToInt

// ------------------------------------------------------------------ formatting

private val MONTHS_SHORT = arrayOf("ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic")
private val MONTHS_LONG = arrayOf("Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre")

fun monthNameEs(m: Int): String = MONTHS_LONG.getOrElse(m - 1) { "" }

fun decimalsFor(kind: String): Int = if (kind == "water") 3 else 1

fun fmtQty(v: Double, decimals: Int): String {
    val neg = v < 0
    val s = String.format(Locale.US, "%.${decimals}f", abs(v))
    val parts = s.split(".")
    val sb = StringBuilder()
    for ((i, c) in parts[0].withIndex()) {
        if (i > 0 && (parts[0].length - i) % 3 == 0) sb.append(',')
        sb.append(c)
    }
    if (parts.size > 1) sb.append('.').append(parts[1])
    return (if (neg) "-" else "") + sb
}

fun fmtMoney(v: Double): String {
    val neg = v < 0
    return (if (neg) "-" else "") + "$" + fmtQty(abs(v), 2)
}

fun fmtPrice(v: Double): String = "$" + fmtQty(v, 4).trimEnd('0').trimEnd('.')
fun fmtDm(d: LocalDate): String = "%02d %s".format(d.dayOfMonth, MONTHS_SHORT[d.monthValue - 1])
fun fmtDateEs(d: LocalDate): String = "%02d %s %d".format(d.dayOfMonth, MONTHS_SHORT[d.monthValue - 1], d.year)
fun fmtMy(d: LocalDate): String = "%s %02d".format(MONTHS_SHORT[d.monthValue - 1], d.year % 100)
fun kindUnit(kind: String) = if (kind == "water") "m³" else "kWh"
fun roleLabel(role: String) = when (role) {
    "consumption" -> "Consumo"
    "export" -> "Exportación"
    else -> "Otro"
}
fun periodLabel(p: String) = when (p) {
    "daily" -> "diario"
    "weekly" -> "semanal"
    "monthly" -> "mensual"
    "cycle" -> "ciclo"
    else -> p
}
fun metricLabel(m: String) = if (m == "cost") "costo" else "consumo"
fun granLabel(g: String) = when (g) { "week" -> "semana"; "month" -> "mes"; else -> "día" }
fun sourceLabel(s: String) = when (s) { "photo" -> "foto"; "import" -> "importado"; else -> "manual" }
fun stateLabel(s: String) = when (s) {
    "exceeded" -> "EXCEDIDA"
    "warning" -> "ATENCIÓN ≥90%"
    else -> "en orden"
}

// ------------------------------------------------------------------ readings and interpolation

data class DailyPoint(
    val date: LocalDate,
    val consumption: Double?,
    val cumulative: Double?,
    val cumEstimated: Boolean,
    val consumptionEstimated: Boolean,
)

/** Consumption for date d is the usage between the reading on d and the next known reading. */
fun dailySeries(readings: List<Reading>, start: LocalDate, end: LocalDate): List<DailyPoint> {
    if (end < start) return emptyList()
    val sorted = readings.mapNotNull { r -> parseDateLoose(r.date)?.let { it to r } }.sortedBy { it.first }.distinctBy { it.first }
    val known = sorted.toMap()
    val first = sorted.firstOrNull()?.first
    val last = sorted.lastOrNull()?.first
    fun cumAt(d: LocalDate): Triple<Double, Boolean, Long?>? {
        if (first == null || last == null || d < first || d > last) return null
        known[d]?.let { return Triple(it.value, false, it.id) }
        val prev = sorted.lastOrNull { it.first < d } ?: return null
        val next = sorted.firstOrNull { it.first > d } ?: return null
        val span = ChronoUnit.DAYS.between(prev.first, next.first).toDouble()
        if (span <= 0.0) return Triple(prev.second.value, true, null)
        val frac = ChronoUnit.DAYS.between(prev.first, d) / span
        return Triple(prev.second.value + (next.second.value - prev.second.value) * frac, true, null)
    }
    val out = ArrayList<DailyPoint>()
    var d = start
    while (d <= end) {
        val cur = cumAt(d)
        val next = cumAt(d.plusDays(1))
        val consumption = if (cur != null && next != null) max(0.0, next.first - cur.first) else null
        out.add(
            DailyPoint(
                date = d,
                consumption = consumption,
                cumulative = cur?.first,
                cumEstimated = cur?.second ?: false,
                consumptionEstimated = if (consumption != null) cur!!.second || next!!.second else false,
            )
        )
        d = d.plusDays(1)
    }
    return out
}

fun fullPoints(register: Register, today: LocalDate): List<DailyPoint> {
    val first = register.readings.mapNotNull { parseDateLoose(it.date) }.minOrNull() ?: return emptyList()
    return dailySeries(register.readings, first, today)
}

fun sumRange(points: List<DailyPoint>, start: LocalDate, end: LocalDate): Double =
    points.filter { it.date >= start && it.date <= end }.sumOf { it.consumption ?: 0.0 }

fun dataDays(points: List<DailyPoint>, start: LocalDate, end: LocalDate): Int =
    points.count { it.date >= start && it.date <= end && it.consumption != null }

fun estimatedDays(points: List<DailyPoint>, start: LocalDate, end: LocalDate): Int =
    points.count { it.date >= start && it.date <= end && it.consumption != null && it.consumptionEstimated }

fun weekRange(d: LocalDate): Pair<LocalDate, LocalDate> {
    val s = d.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
    return s to s.plusDays(6)
}

fun monthRange(d: LocalDate): Pair<LocalDate, LocalDate> {
    val s = d.withDayOfMonth(1)
    return s to s.with(TemporalAdjusters.lastDayOfMonth())
}

// ------------------------------------------------------------------ aggregation

data class UsageBucket(val start: LocalDate, val value: Double, val estimatedDays: Int)

fun bucketStart(d: LocalDate, gran: String): LocalDate = when (gran) {
    "week" -> d.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
    "month" -> d.withDayOfMonth(1)
    else -> d
}

fun aggregate(points: List<DailyPoint>, gran: String): List<UsageBucket> {
    val map = sortedMapOf<LocalDate, UsageBucket>()
    for (p in points) {
        val v = p.consumption ?: continue
        val bs = bucketStart(p.date, gran)
        val cur = map[bs]
        map[bs] = if (cur == null) UsageBucket(bs, v, if (p.consumptionEstimated) 1 else 0)
        else cur.copy(value = cur.value + v, estimatedDays = cur.estimatedDays + if (p.consumptionEstimated) 1 else 0)
    }
    return map.values.toList()
}

fun bucketLabel(start: LocalDate, gran: String): String = if (gran == "month") fmtMy(start) else fmtDm(start)

// ------------------------------------------------------------------ tariff and cycles

data class Cycle(val start: LocalDate, val endExclusive: LocalDate) {
    val lastDay: LocalDate get() = endExclusive.minusDays(1)
    fun contains(d: LocalDate): Boolean = !d.isBefore(start) && d.isBefore(endExclusive)
}

fun fixedCycle(t: Tariff, date: LocalDate): Cycle {
    val days = max(1, t.cycleDays).toLong()
    val anchor = parseDateLoose(t.cycleAnchor) ?: LocalDate.of(2026, 1, 1)
    val diff = ChronoUnit.DAYS.between(anchor, date)
    val k = Math.floorDiv(diff, days)
    val start = anchor.plusDays(k * days)
    return Cycle(start, start.plusDays(days))
}

fun cycleFor(t: Tariff, periods: List<BillingPeriod>, date: LocalDate): Cycle {
    for (p in periods) {
        val s = parseDateLoose(p.startDate) ?: continue
        val e = parseDateLoose(p.endDate) ?: continue
        if (!date.isBefore(s) && date.isBefore(e)) return Cycle(s, e)
    }
    return fixedCycle(t, date)
}

fun cycleForMeter(m: Meter, date: LocalDate): Cycle? {
    val t = m.tariff ?: return null
    return cycleFor(t, m.billingPeriods, date)
}

fun allocateBlocks(blocks: List<TariffBlock>, usedBefore: Double, amount: Double): Double {
    if (amount <= 0.0 || blocks.isEmpty()) return 0.0
    var remaining = amount
    var cost = 0.0
    var prevCap = 0.0
    val lastPrice = blocks.last().price
    for (b in blocks) {
        val upTo = b.upTo
        if (upTo == null) {
            cost += remaining * b.price
            remaining = 0.0
            break
        }
        val widthEnd = max(upTo, prevCap)
        val capLeft = max(0.0, widthEnd - max(usedBefore, prevCap))
        val slice = minOf(remaining, capLeft)
        cost += slice * b.price
        remaining -= slice
        prevCap = widthEnd
        if (remaining <= 0.0) break
    }
    if (remaining > 0.0) cost += remaining * lastPrice
    return cost
}

data class CostBreakdown(
    val usage: Double = 0.0,
    val energy: Double = 0.0,
    val tax: Double = 0.0,
    val fixed: Double = 0.0,
    val credit: Double = 0.0,
    val total: Double = 0.0,
    val byDay: Map<LocalDate, Double> = emptyMap(),
)

fun meterCostForRange(meter: Meter, start: LocalDate, end: LocalDate): CostBreakdown {
    if (end < start) return CostBreakdown()
    val tariff = meter.tariff ?: return CostBreakdown()
    // Distinct cycles overlapping the range.
    val cycles = ArrayList<Cycle>()
    var d = start
    while (d <= end) {
        val c = cycleFor(tariff, meter.billingPeriods, d)
        if (cycles.none { it == c }) cycles.add(c)
        d = if (c.endExclusive > d) c.endExclusive else d.plusDays(1)
    }
    cycles.sortBy { it.start }
    if (cycles.isEmpty()) return CostBreakdown()
    val earliest = cycles.minOf { it.start }
    val consumptionByDay = sortedMapOf<LocalDate, Double?>()
    for (r in meter.registers.filter { it.enabled && it.role == "consumption" }) {
        for (p in dailySeries(r.readings, earliest, end)) {
            if (!consumptionByDay.containsKey(p.date)) consumptionByDay[p.date] = p.consumption
            else {
                val prev = consumptionByDay[p.date]
                consumptionByDay[p.date] = if (prev != null && p.consumption != null) prev + p.consumption else null
            }
        }
    }
    val exportByDay = sortedMapOf<LocalDate, Double?>()
    for (r in meter.registers.filter { it.enabled && it.role == "export" }) {
        for (p in dailySeries(r.readings, earliest, end)) {
            if (!exportByDay.containsKey(p.date)) exportByDay[p.date] = p.consumption
            else {
                val prev = exportByDay[p.date]
                exportByDay[p.date] = if (prev != null && p.consumption != null) prev + p.consumption else null
            }
        }
    }
    var usage = 0.0
    var energy = 0.0
    var tax = 0.0
    var fixed = 0.0
    var credit = 0.0
    val byDay = sortedMapOf<LocalDate, Double>()
    val taxRate = tariff.taxPct / 100.0
    val feedIn = tariff.feedInPrice ?: 0.0
    for (c in cycles) {
        var usedBefore = 0.0
        var day = c.start
        while (day.isBefore(c.endExclusive) && !day.isAfter(end)) {
            val dayUse = consumptionByDay[day]
            val dayExport = exportByDay[day] ?: 0.0
            if (dayUse != null) {
                val e = if (tariff.kind == "block") allocateBlocks(tariff.blocks, usedBefore, dayUse) else (tariff.flatPrice ?: 0.0) * dayUse
                if (!day.isBefore(start)) {
                    val tx = e * taxRate
                    val cr = dayExport * feedIn
                    usage += dayUse; energy += e; tax += tx; credit += cr
                    byDay[day] = (byDay[day] ?: 0.0) + e + tx - cr
                }
                usedBefore += dayUse
            } else if (!day.isBefore(start)) {
                val cr = dayExport * feedIn
                if (cr != 0.0) {
                    credit += cr
                    byDay[day] = (byDay[day] ?: 0.0) - cr
                }
            }
            day = day.plusDays(1)
        }
        if (!c.start.isBefore(start) && !c.start.isAfter(end)) fixed += tariff.fixedCharge
    }
    return CostBreakdown(usage, energy, tax, fixed, credit, energy + tax + fixed - credit, byDay)
}

fun meterUsageForRange(meter: Meter, start: LocalDate, end: LocalDate): Double =
    meter.registers.filter { it.enabled && it.role == "consumption" }
        .sumOf { sumRange(dailySeries(it.readings, start, end), start, end) }

// ------------------------------------------------------------------ forecast, anomalies, targets

data class Forecast(val start: LocalDate, val end: LocalDate, val toDate: Double, val projected: Double, val remainingDays: Int, val basisDays: Int, val dailyAverage: Double)

fun periodForecast(points: List<DailyPoint>, start: LocalDate, end: LocalDate, today: LocalDate, lookbackDays: Int = 14): Forecast? {
    if (today.isBefore(start)) return null
    val effective = if (today.isAfter(end)) end else today
    val toDate = sumRange(points, start, effective)
    val remaining = max(0L, ChronoUnit.DAYS.between(effective, end)).toInt()
    val candidateStart = effective.minusDays((lookbackDays - 1).toLong())
    val windowStart = if (start.isAfter(candidateStart)) start else candidateStart
    val complete = ArrayList<Double>()
    val all = ArrayList<Double>()
    for (p in points) {
        if (p.date.isBefore(windowStart) || p.date.isAfter(effective)) continue
        val v = p.consumption ?: continue
        all.add(v)
        if (!p.consumptionEstimated) complete.add(v)
    }
    val basis = if (complete.isNotEmpty()) complete else all
    if (basis.isEmpty()) return null
    val avg = basis.sum() / basis.size
    return Forecast(start, end, toDate, toDate + avg * remaining, remaining, basis.size, avg)
}

data class Anomaly(val date: LocalDate, val value: Double, val baselineMedian: Double, val score: Double)

private fun median(sorted: List<Double>): Double {
    if (sorted.isEmpty()) return 0.0
    val n = sorted.size
    return if (n % 2 == 1) sorted[n / 2] else (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0
}

fun detectAnomalies(points: List<DailyPoint>, windowDays: Int = 28, minBaselineDays: Int = 7, scoreThreshold: Double = 3.5, minRatio: Double = 1.25): List<Anomaly> {
    val complete = points.filter { it.consumption != null && !it.consumptionEstimated }.map { it.date to it.consumption!! }.sortedBy { it.first }
    val out = ArrayList<Anomaly>()
    for (i in complete.indices) {
        val (date, value) = complete[i]
        val ws = date.minusDays(windowDays.toLong())
        val baseline = complete.subList(0, i).filter { it.first.isAfter(ws) }.map { it.second }.sorted()
        if (baseline.size < minBaselineDays) continue
        val med = median(baseline)
        val mad = median(baseline.map { abs(it - med) }.sorted())
        val scale = max(1.4826 * mad, max(abs(med) * 0.10, 1e-9))
        val score = (value - med) / scale
        val threshold = med + scoreThreshold * scale
        if (value >= threshold && value >= med * minRatio && value > med) out.add(Anomaly(date, value, med, score))
    }
    return out
}

data class TargetStatus(
    val target: Target,
    val registerName: String,
    val unit: String,
    val current: Double,
    val start: LocalDate,
    val end: LocalDate,
    val pct: Double,
    val state: String,
)

fun evaluateTargets(data: AppData, today: LocalDate): List<TargetStatus> {
    val out = ArrayList<TargetStatus>()
    for (m in data.meters) {
        if (m.archived) continue
        for (r in m.registers) {
            if (!r.enabled) continue
            for (t in r.targets) {
                if (!t.enabled) continue
                val (start, end) = when (t.period) {
                    "daily" -> today to today
                    "weekly" -> weekRange(today)
                    "cycle" -> cycleForMeter(m, today)?.let { it.start to it.lastDay } ?: (today to today)
                    else -> monthRange(today)
                }
                val current = if (t.metric == "cost") max(0.0, meterCostForRange(m, start, today).total)
                else sumRange(dailySeries(r.readings, start, today), start, today)
                val pct = if (t.amount > 0) current / t.amount * 100.0 else 0.0
                val state = if (pct >= 100.0) "exceeded" else if (pct >= 90.0) "warning" else "ok"
                out.add(TargetStatus(t, r.name, kindUnit(m.kind), current, start, end, pct, state))
            }
        }
    }
    return out
}

// ------------------------------------------------------------------ braille charts

class BrailleGrid(val width: Int, val height: Int) {
    private val masks = Array(height) { IntArray(width) }

    fun setDot(x: Int, y: Int) {
        if (x < 0 || y < 0 || x >= width * 2 || y >= height * 4) return
        val cx = x / 2; val cy = y / 4; val dx = x % 2; val dy = y % 4
        val bit = when {
            dx == 0 && dy == 0 -> 0x01
            dx == 0 && dy == 1 -> 0x02
            dx == 0 && dy == 2 -> 0x04
            dx == 1 && dy == 0 -> 0x08
            dx == 1 && dy == 1 -> 0x10
            dx == 1 && dy == 2 -> 0x20
            dx == 0 && dy == 3 -> 0x40
            else -> 0x80
        }
        masks[cy][cx] = masks[cy][cx] or bit
    }

    fun line(x0In: Int, y0In: Int, x1: Int, y1: Int) {
        var x0 = x0In; var y0 = y0In
        val dx = abs(x1 - x0); val sx = if (x0 < x1) 1 else -1
        val dy = -abs(y1 - y0); val sy = if (y0 < y1) 1 else -1
        var err = dx + dy
        while (true) {
            setDot(x0, y0)
            if (x0 == x1 && y0 == y1) break
            val e2 = 2 * err
            if (e2 >= dy) { err += dy; x0 += sx }
            if (e2 <= dx) { err += dx; y0 += sy }
        }
    }

    fun lines(): List<String> = masks.map { row ->
        row.joinToString("") { m -> if (m == 0) " " else String(Character.toChars(0x2800 + m)) }
    }
}

private fun mapY(v: Double, min: Double, max: Double, dotsH: Int): Int {
    val span = max(max - min, 1e-9)
    val t = ((v - min) / span).coerceIn(0.0, 1.0)
    return ((1.0 - t) * max(1, dotsH - 1)).roundToInt()
}

private fun mapX(i: Int, n: Int, dotsW: Int): Int = if (n <= 1) 0 else (i.toDouble() * max(1, dotsW - 1) / (n - 1)).roundToInt()

fun lineChart(series: List<List<Double?>>, width: Int, height: Int, min: Double, max: Double): BrailleGrid {
    val g = BrailleGrid(width, height)
    if (series.isEmpty() || width <= 0 || height <= 0) return g
    val n = series[0].size
    if (n == 0) return g
    for (s in series) {
        var prev: Pair<Int, Int>? = null
        for (i in 0 until minOf(n, s.size)) {
            val v = s[i]
            if (v == null) { prev = null; continue }
            val x = mapX(i, n, width * 2)
            val y = mapY(v, min, max, height * 4)
            if (prev != null) g.line(prev.first, prev.second, x, y) else g.setDot(x, y)
            prev = x to y
        }
    }
    return g
}

fun barChart(values: List<Double?>, width: Int, height: Int, min: Double, max: Double): BrailleGrid {
    val g = BrailleGrid(width, height)
    if (values.isEmpty() || width <= 0 || height <= 0) return g
    val dw = width * 2; val dh = height * 4
    val n = values.size
    val slot = max(1, dw / n)
    val barW = if (slot >= 3) max(1, slot - 1) else slot
    for ((i, v) in values.withIndex()) {
        if (v == null) continue
        val xStart = i * slot
        val xEnd = minOf(xStart + barW, dw)
        val yTop = mapY(v, min, max, dh).coerceIn(0, dh - 1)
        for (x in xStart until xEnd) for (y in yTop until dh) g.setDot(x, y)
    }
    return g
}

fun niceMax(v: Double): Double {
    if (!v.isFinite() || v <= 0.0) return 1.0
    val exp = kotlin.math.floor(kotlin.math.log10(v))
    val base = Math.pow(10.0, exp)
    val frac = v / base
    val nice = when {
        frac <= 1.0 -> 1.0
        frac <= 2.0 -> 2.0
        frac <= 2.5 -> 2.5
        frac <= 5.0 -> 5.0
        else -> 10.0
    }
    return nice * base
}

fun heatLevel(value: Double, max: Double): Int {
    if (value <= 0.0 || max <= 0.0) return 0
    val t = (value / max).coerceIn(0.0, 1.0)
    return ceil(t * 4.0).toInt().coerceIn(1, 4)
}

/** Month calendar cells: list of (position in Mon-first week grid, date). */
fun monthCells(anchor: LocalDate): Pair<List<Pair<Int, LocalDate>>, Int> {
    val first = anchor.withDayOfMonth(1)
    val days = first.lengthOfMonth()
    val offset = first.dayOfWeek.value - 1 // Monday = 0
    val cells = (0 until days).map { (offset + it) to first.plusDays(it.toLong()) }
    val weeks = (offset + days + 6) / 7
    return cells to weeks
}

// ------------------------------------------------------------------ serial matching from photo OCR

enum class SerialMatchKind(val label: String) {
    EXACT("coincidencia exacta"),
    CONFUSABLE("coincidencia con confusión OCR"),
    APPROXIMATE("coincidencia aproximada"),
}

data class SerialGuess(
    val meterId: Long,
    val serial: String,
    val score: Int,
    val kind: SerialMatchKind,
    val matchedText: String,
)

data class SerialMatchResult(
    val guesses: List<SerialGuess>,
    val confidentMeterId: Long?,
    val ambiguous: Boolean,
    val tokens: List<String>,
)

fun normalizeSerial(s: String): String =
    s.uppercase().filter { it in 'A'..'Z' || it in '0'..'9' }

/** Strip the optional leading utility prefix "CFE" from a normalized serial (CFE DEMO852 → DEMO852). */
fun stripCfePrefix(normalized: String): String =
    if (normalized.length >= 7 && normalized.startsWith("CFE")) normalized.substring(3) else normalized

/** Significant serial part used for matching: uppercase alphanumerics without an optional CFE prefix. */
fun serialCore(raw: String): String = stripCfePrefix(normalizeSerial(raw))

/** Map a small CFE bidirectional LCD register code (under kW) to a register role. */
fun bidirRegisterRole(raw: String): String? {
    val t = raw.trim().uppercase().filter { it.isLetterOrDigit() || it == '.' }.trim('.')
    return when (t) {
        "1", "01", "001" -> "consumption"
        "23", "023", "2", "02", "002", "2.8.0", "2.8", "280", "28" -> "export"
        else -> null
    }
}

fun canonicalSerial(s: String): String = buildString {
    for (c in normalizeSerial(s)) {
        append(
            when (c) {
                '0', 'O', 'Q', 'D' -> 'O'
                '1', 'I', 'L' -> 'I'
                '2', 'Z' -> 'Z'
                '5', 'S' -> 'S'
                '6', 'G' -> 'G'
                '7', 'T' -> 'T'
                '8', 'B' -> 'B'
                else -> c
            }
        )
    }
}

/** Auto-assign in a batch only after two other photos matched this meter's serial exactly (score 100). */
fun shouldAutoAssignExactSerial(confidentMeterId: Long?, topScore: Int, exactKind: Boolean, otherExactPhotos: Int): Boolean =
    confidentMeterId != null && topScore == 100 && exactKind && otherExactPhotos >= 2

fun serialTokens(text: String): List<String> =
    text.split(Regex("\\s+")).map { normalizeSerial(it) }
        .filter { it.length in 4..24 }.distinct()

fun levenshtein(a: String, b: String): Int {
    val prev = IntArray(b.length + 1) { it }
    val cur = IntArray(b.length + 1)
    for (i in a.indices) {
        cur[0] = i + 1
        for (j in b.indices) {
            val cost = if (a[i] == b[j]) 0 else 1
            cur[j + 1] = minOf(prev[j + 1] + 1, cur[j] + 1, prev[j] + cost)
        }
        for (j in prev.indices) prev[j] = cur[j]
    }
    return prev[b.length]
}

/**
 * Rank known meter serials against OCR text from one photo. Mirrors the desktop Rust matcher:
 * exact/confusable matches can preselect a meter, but only when unique; everything still needs
 * human confirmation in the UI.
 */
fun matchSerialText(text: String, meters: List<Meter>): SerialMatchResult {
    val tokens = serialTokens(text)
    val flat = normalizeSerial(text)
    val canonFlat = canonicalSerial(flat)
    val rawTokens = text.split(Regex("\\s+")).map { normalizeSerial(it) }.filter { it.isNotEmpty() }
    val windows = ArrayList<String>()
    for (start in rawTokens.indices) {
        val acc = StringBuilder()
        for (end in start until minOf(start + 4, rawTokens.size)) {
            acc.append(rawTokens[end])
            if (acc.length in 4..24) windows.add(acc.toString())
        }
    }
    val guesses = ArrayList<SerialGuess>()
    for (m in meters) {
        val rawSerial = m.serial?.trim().orEmpty()
        val serial = serialCore(rawSerial)
        if (serial.length < 4) continue
        val canon = canonicalSerial(serial)
        var best: Triple<Int, SerialMatchKind, String>? = null
        fun consider(score: Int, kind: SerialMatchKind, matched: String) {
            if (best == null || score > best!!.first) best = Triple(score, kind, matched)
        }
        for (t in tokens + windows) {
            val key = stripCfePrefix(t)
            if (key == serial) consider(100, SerialMatchKind.EXACT, t)
            else if (canonicalSerial(key) == canon) consider(96, SerialMatchKind.CONFUSABLE, t)
        }
        if (serial.length >= 6 && flat.contains(serial)) consider(100, SerialMatchKind.EXACT, serial)
        else if (canon.length >= 6 && canonFlat.contains(canon)) consider(96, SerialMatchKind.CONFUSABLE, canon)
        for (t in tokens + windows) {
            val key = stripCfePrefix(t)
            if (key.length < 4) continue
            val lenDiff = abs(key.length - serial.length)
            if (lenDiff > 1) continue
            val dist = minOf(levenshtein(key, serial), levenshtein(canonicalSerial(key), canon))
            val maxDist = if (serial.length >= 8) 2 else 1
            if (dist in 1..maxDist) {
                consider(if (dist == 1) 75 else 70, SerialMatchKind.APPROXIMATE, t)
            }
        }
        best?.let { (score, kind, matched) ->
            guesses.add(SerialGuess(m.id, rawSerial, score, kind, matched))
        }
    }
    guesses.sortWith(compareByDescending<SerialGuess> { it.score }.thenBy { it.serial }.thenBy { it.meterId })
    val top = guesses.take(6)
    val topScore = top.firstOrNull()?.score ?: 0
    val topCount = top.count { it.score == topScore }
    val ambiguous = topCount > 1
    val confident = if (topScore >= 96 && !ambiguous) top.first().meterId else null
    return SerialMatchResult(top, confident, ambiguous, tokens)
}

private fun plausibleSerialCore(core: String): Boolean {
    val len = core.length
    return len in 5..14 && core.any { it.isDigit() } && (core.any { it.isLetter() } || len >= 8)
}

/**
 * Heuristic prefill for creating a new meter from a photo whose serial is not in the database.
 * Mirrors the Rust core: prefers `CFE <core>` / `CFE<core>`, then the token before the CFE model
 * code `F623` (barcode `*<core> F623` first), then plausible serial-like tokens. Always editable.
 */
fun suggestSerialFromText(text: String): List<String> {
    val rawWords = text.split(Regex("\\s+")).filter { it.isNotEmpty() }
    val tokens = rawWords.map { normalizeSerial(it) }.filter { it.isNotEmpty() }
    val out = ArrayList<String>()

    // 1) Printed CFE serial pattern.
    for (i in tokens.indices) {
        val tok = tokens[i]
        val core = when {
            tok == "CFE" -> tokens.getOrNull(i + 1)?.let { stripCfePrefix(it) } ?: continue
            tok.startsWith("CFE") && tok.length >= 7 -> stripCfePrefix(tok)
            else -> continue
        }
        if (!plausibleSerialCore(core)) continue
        if (core.endsWith("HZ") || core.endsWith("V") || core.endsWith("A")) continue
        val full = "CFE $core"
        if (full !in out) out.add(full)
    }

    // 2) Serial immediately before the CFE model code F623; prefer a barcode token with '*'.
    val barcode = ArrayList<String>()
    val plain = ArrayList<String>()
    for (i in tokens.indices) {
        if (tokens[i] != "F623" || i == 0) continue
        val prev = tokens[i - 1]
        if (prev == "CM" || prev == "CFE") continue
        val core = stripCfePrefix(prev)
        if (!plausibleSerialCore(core) || core.endsWith("HZ") || core.endsWith("V") || core.endsWith("A")) continue
        val full = "CFE $core"
        val isBarcode = rawWords.any { normalizeSerial(it) == prev && it.contains('*') }
        if (isBarcode) { if (full !in barcode) barcode.add(full) }
        else if (full !in plain) plain.add(full)
    }
    for (full in barcode + plain) if (full !in out) out.add(full)

    // 3) Fallback: plausible tokens (letters + digits, or 8+ digit numeric serials).
    val noise = setOf(
        "MEDIDOR", "KVARH", "KILOWATTHORAS", "METERING", "SYSTEMS", "AUTOCONTENIDO",
        "UNIDIRECCIONAL", "BIDIRECCIONAL", "DISPOSITIVO", "DESCONEXION", "EXAC", "EXACT",
        "HECHO", "MEXICO", "MODELO", "SERIE", "TENSION", "CORRIENTE", "FASES", "HILOS",
        "ENERGIA", "POTENCIA",
    )
    for (tok in tokens) {
        if (out.size >= 5) break
        if (tok.length !in 5..14) continue
        val allDigits = tok.all { it.isDigit() }
        if (allDigits) {
            if (tok.length >= 8 && tok !in out) out.add(tok)
            continue
        }
        if (!tok.any { it.isDigit() } || !tok.any { it.isLetter() }) continue
        if (tok in noise) continue
        if (tok.startsWith("CP20") || tok.startsWith("JC20") || tok.startsWith("FM1") ||
            tok.endsWith("HZ") || tok.endsWith("V")) continue
        if (tok.endsWith("A") && tok.length <= 7 && tok.count { it.isLetter() } <= 1) continue
        if (tok !in out) out.add(tok)
    }
    return out
}

// ------------------------------------------------------------------ spreadsheet-style CSV (Date + one column per meter)

data class CsvImportReport(val readings: Int, val metersCreated: Int, val skipped: Int, val errors: List<String>) {
    fun summary(): String = "$readings lectura(s) importadas, $metersCreated medidor(es) nuevo(s), $skipped omitida(s)"
}

fun stripBrandSuffix(name: String): String = name.trim().replace(Regex("\\s*\\([^()]*\\)\\s*$"), "").trim()

fun exportSerialLabel(raw: String): String {
    val t = raw.trim()
    if (t.startsWith("CFE")) {
        val rest = t.substring(3).trimStart(' ', '-', '_')
        if (rest.length >= 4 && rest.length < t.length) return rest
    }
    return t
}

private fun csvColumnLabel(m: Meter, r: Register, multi: Boolean): String {
    val rawSerial = m.serial?.trim().orEmpty()
    val base = if (m.kind == "electricity" && rawSerial.isNotEmpty()) exportSerialLabel(rawSerial) else stripBrandSuffix(m.name)
    return if (multi) "$base ${r.name}" else base
}

private fun csvNumber(v: Double): String {
    val s = String.format(Locale.US, "%.6f", v).trimEnd('0').trimEnd('.')
    return if (s.isEmpty() || s == "-0") "0" else s
}

private fun csvEsc(s: String): String =
    if (s.contains(',') || s.contains('"') || s.contains('\n')) "\"" + s.replace("\"", "\"\"") + "\"" else s

/** Export all enabled registers in the spreadsheet layout: Date + one column per meter/register. */
fun csvExport(data: AppData): String {
    data class Col(val reg: Register, val label: String)
    val cols = ArrayList<Col>()
    for (m in data.meters) {
        val regs = m.registers.filter { it.enabled }
        val multi = regs.size > 1
        for (r in regs) {
            var label = csvColumnLabel(m, r, multi)
            if (cols.any { it.label == label }) label = "${stripBrandSuffix(m.name)} ${r.name}"
            val root = label
            var n = 2
            while (cols.any { it.label == label }) { label = "$root $n"; n++ }
            cols.add(Col(r, label))
        }
    }
    val sb = StringBuilder()
    sb.append((listOf("Date") + cols.map { it.label }).joinToString(",") { csvEsc(it) }).append('\n')
    if (cols.isEmpty()) return sb.toString()
    val maps = cols.map { c -> c.reg.readings.associate { it.date to it.value } }
    val dates = sortedSetOf<String>()
    for (map in maps) dates.addAll(map.keys)
    for (d in dates) {
        val row = ArrayList<String>(cols.size + 1)
        row.add(d)
        for (map in maps) {
            val v = map[d]
            row.add(if (v == null) "" else csvNumber(v))
        }
        sb.append(row.joinToString(",") { csvEsc(it) }).append('\n')
    }
    return sb.toString()
}

private fun parseCsvLine(line: String): List<String> {
    val out = ArrayList<String>()
    val cur = StringBuilder()
    var inQuotes = false
    var i = 0
    while (i < line.length) {
        val ch = line[i]
        if (inQuotes) {
            if (ch == '"') {
                if (i + 1 < line.length && line[i + 1] == '"') { cur.append('"'); i++ } else inQuotes = false
            } else cur.append(ch)
        } else {
            when (ch) {
                '"' -> inQuotes = true
                ',' -> { out.add(cur.toString()); cur.setLength(0) }
                '\r' -> {}
                else -> cur.append(ch)
            }
        }
        i++
    }
    out.add(cur.toString())
    return out
}

private fun parseCsvNumber(raw: String): Double? {
    var t = raw.trim().replace("$", "").replace("kWh", "", ignoreCase = true)
        .replace("m³", "").replace("m3", "", ignoreCase = true).replace(" ", "")
    if (t.isEmpty()) return null
    val negative = t.startsWith("-") || (t.startsWith("(") && t.endsWith(")"))
    t = t.filter { it.isDigit() || it == '.' || it == ',' }
    if (t.isEmpty()) return null
    val cleaned = when {
        t.contains('.') && t.contains(',') -> t.replace(",", "")
        t.contains(',') && !t.contains('.') -> {
            val parts = t.split(',')
            if (parts.size == 2 && parts[1].length != 3) t.replace(',', '.') else t.replace(",", "")
        }
        else -> t
    }
    val v = cleaned.toDoubleOrNull() ?: return null
    return if (negative) -abs(v) else v
}

private fun meterCsvKeys(m: Meter): List<String> {
    val keys = LinkedHashSet<String>()
    keys.add(normKey(m.name))
    keys.add(normKey(stripBrandSuffix(m.name)))
    val raw = m.serial?.trim().orEmpty()
    if (raw.isNotEmpty()) {
        keys.add(normKey(raw))
        keys.add(normKey(serialCore(raw)))
        if (m.kind == "water") {
            keys.add(normKey("agua $raw"))
            keys.add(normKey("agua ${serialCore(raw)}"))
        }
    }
    return keys.toList()
}

private fun resolveCsvColumn(data: AppData, label: String): Pair<Meter, Register>? {
    val k = normKey(label)
    if (k.isEmpty()) return null
    for (m in data.meters) {
        if (k in meterCsvKeys(m)) {
            val reg = Store.defaultRegister(m) ?: Store.addRegister(data, m, "Consumo", "consumption")
            return m to reg
        }
    }
    for (m in data.meters) {
        for (r in m.registers) {
            val rk = normKey(r.name)
            for (mk in meterCsvKeys(m)) {
                if (k == "$mk $rk".trim()) return m to r
            }
        }
    }
    return null
}

/** Import a spreadsheet-style CSV (Date column + one column per meter/register) into `data`. */
fun csvImport(data: AppData, text: String): CsvImportReport {
    val lines = text.split(Regex("\\r?\\n")).filter { it.isNotBlank() }
    val errors = ArrayList<String>()
    var readings = 0
    var metersCreated = 0
    var skipped = 0
    if (lines.isEmpty()) return CsvImportReport(0, 0, 0, listOf("Archivo vacío"))
    val rows = lines.map { parseCsvLine(it) }
    val header = rows[0]
    if (header.size < 2) return CsvImportReport(0, 0, 0, listOf("Se esperaba: Date, medidor1, medidor2, ..."))
    val dateCol = header.indexOfFirst { normKey(it) in setOf("date", "fecha", "dia") }.let { if (it >= 0) it else 0 }
    data class Col(val reg: Register, val index: Int, val label: String)
    val cols = ArrayList<Col>()
    for ((ci, raw) in header.withIndex()) {
        if (ci == dateCol) continue
        val label = raw.trim()
        if (label.isEmpty()) continue
        var found = resolveCsvColumn(data, label)
        if (found == null) {
            val nk = normKey(label)
            val isWater = nk.contains("agua") || nk.contains("water") || nk.contains("m3")
            val m = Store.addMeter(
                data = data, name = label, kind = if (isWater) "water" else "electricity",
                serial = null, location = null, meterType = if (isWater) "mechanical" else "digital",
                readingDecimals = if (isWater) 3 else 0, notes = "Creado al importar CSV",
            )
            metersCreated++
            val reg = Store.defaultRegister(m) ?: Store.addRegister(data, m, "Consumo", "consumption")
            found = m to reg
        }
        cols.add(Col(found.second, ci, label))
    }
    for (ri in 1 until rows.size) {
        val row = rows[ri]
        val ds = row.getOrNull(dateCol)?.trim().orEmpty()
        val date = parseDateLoose(ds)
        if (date == null) {
            skipped++
            if (errors.size < 8) errors.add("Fila ${ri + 1}: fecha inválida '$ds'")
            continue
        }
        for (c in cols) {
            val raw = row.getOrNull(c.index)?.trim().orEmpty()
            if (raw.isEmpty()) continue
            val v = parseCsvNumber(raw)
            if (v == null || v < 0.0) {
                skipped++
                if (errors.size < 8) errors.add("Fila ${ri + 1}, ${c.label}: valor inválido '$raw'")
                continue
            }
            Store.upsertReading(data, c.reg, date.toString(), v, "import", null, null)
            readings++
        }
    }
    return CsvImportReport(readings, metersCreated, skipped, errors)
}


// ------------------------------------------------------------------ meter groups / locations

const val UNGROUPED = "Sin grupo"
val METER_GROUPS = listOf("Casa", "Oficina", "Local", "Jardín")

fun groupName(m: Meter): String = m.location?.trim()?.takeIf { it.isNotEmpty() } ?: UNGROUPED

fun isReservedGroupName(name: String): Boolean =
    name.trim().isEmpty() || name.trim().equals(UNGROUPED, ignoreCase = true) || name.trim().equals("ungrouped", ignoreCase = true)

fun normalizeGroupList(items: List<String>): MutableList<String> {
    val out = ArrayList<String>()
    for (raw in items) {
        val t = raw.trim()
        if (isReservedGroupName(t)) continue
        if (out.none { it.equals(t, ignoreCase = true) }) out.add(t)
    }
    return out
}

/** Ordered group options for one meter kind: preset list + every location already on that kind. */
fun initialGroupsFor(data: AppData, kind: String, base: List<String> = METER_GROUPS): MutableList<String> {
    val list = ArrayList<String>(base)
    for (m in data.meters) {
        if (m.kind == kind) m.location?.trim()?.takeIf { it.isNotEmpty() }?.let { list.add(it) }
    }
    return normalizeGroupList(list)
}

/** Fresh per-kind group lists (migration from legacy/missing shared list). */
fun initialGroups(data: AppData): MeterGroups = MeterGroups(
    electricity = initialGroupsFor(data, "electricity"),
    water = initialGroupsFor(data, "water"),
)

fun groupsFor(data: AppData, kind: String): MutableList<String> = data.groups.forKind(kind)

/** Ensure a non-empty, non-reserved group name is present in that kind's group list. */
fun ensureGroup(data: AppData, kind: String, name: String?) {
    val t = name?.trim().orEmpty()
    if (isReservedGroupName(t)) return
    val list = groupsFor(data, kind)
    if (list.none { it.equals(t, ignoreCase = true) }) list.add(t)
}

/** Add a group for one kind. The same name may exist independently in the other kind. */
fun addGroup(data: AppData, kind: String, name: String): String? {
    val t = name.trim()
    if (t.isEmpty()) return "El nombre del grupo es obligatorio"
    if (isReservedGroupName(t)) return "Ese nombre de grupo está reservado"
    val list = groupsFor(data, kind)
    if (list.any { it.equals(t, ignoreCase = true) }) return "Ya existe un grupo con ese nombre"
    list.add(t)
    return null
}

/** Rename a group only in its kind; only meters of that kind are updated. */
fun renameGroup(data: AppData, kind: String, old: String, newName: String): String? {
    val fresh = newName.trim()
    if (fresh.isEmpty()) return "El nombre del grupo es obligatorio"
    if (isReservedGroupName(fresh)) return "Ese nombre de grupo está reservado"
    val list = groupsFor(data, kind)
    val idx = list.indexOfFirst { it.equals(old.trim(), ignoreCase = true) }
    if (idx < 0) return "Grupo no encontrado"
    if (list.withIndex().any { (i, g) -> i != idx && g.equals(fresh, ignoreCase = true) }) return "Ya existe un grupo con ese nombre"
    list[idx] = fresh
    val now = nowIso()
    for (m in data.meters) {
        if (m.kind == kind && m.location?.trim()?.equals(old.trim(), ignoreCase = true) == true) {
            m.location = fresh
            m.updatedAt = now
        }
    }
    return null
}

/** Delete a group only in its kind; only meters of that kind in it become ungrouped. */
fun deleteGroup(data: AppData, kind: String, name: String) {
    groupsFor(data, kind).removeAll { it.equals(name.trim(), ignoreCase = true) }
    val now = nowIso()
    for (m in data.meters) {
        if (m.kind == kind && m.location?.trim()?.equals(name.trim(), ignoreCase = true) == true) {
            m.location = null
            m.updatedAt = now
        }
    }
}

/** Group selector options for one meter kind: "Sin grupo", that kind's groups and custom locations. */
fun meterGroupOptions(data: AppData, kind: String): List<String> {
    val out = ArrayList<String>()
    fun add(raw: String) {
        val t = raw.trim()
        if (t.isNotEmpty() && out.none { it.equals(t, ignoreCase = true) }) out.add(t)
    }
    add(UNGROUPED)
    for (g in groupsFor(data, kind)) add(g)
    for (m in data.meters) if (m.kind == kind) m.location?.let { add(it) }
    return out
}

/** Non-empty groups present on active meters of the given kind, in configured order. */
fun orderedActiveGroups(meters: List<Meter>, groups: List<String>): List<String> {
    val active = meters.filter { !it.archived }
    val present = active.map { groupName(it) }.distinct()
    val opts = ArrayList<String>()
    fun add(raw: String) {
        val t = raw.trim()
        if (t.isNotEmpty() && opts.none { it.equals(t, ignoreCase = true) }) opts.add(t)
    }
    for (g in groups) add(g)
    for (m in active) m.location?.let { add(it) }
    val named = opts.mapNotNull { g -> present.firstOrNull { it.equals(g, ignoreCase = true) } }
    val ungrouped = if (present.any { it == UNGROUPED }) listOf(UNGROUPED) else emptyList()
    return (named + ungrouped).distinct()
}


/** Active meters of one kind belonging to a group (exact case-insensitive location match). */
fun groupMeters(data: AppData, kind: String, group: String): List<Meter> =
    data.meters.filter { !it.archived && it.kind == kind && groupName(it).equals(group, ignoreCase = true) }

/** Combined daily consumption of a group: sum of each meter's consumption registers per date. */
fun groupPoints(meters: List<Meter>, today: LocalDate): List<DailyPoint> {
    val sums = sortedMapOf<LocalDate, Pair<Double, Boolean>>()
    for (m in meters) {
        val regs = m.registers.filter { it.enabled && it.role == "consumption" }
            .ifEmpty { m.registers.filter { it.enabled }.take(1) }
        for (r in regs) {
            for (p in fullPoints(r, today)) {
                val v = p.consumption ?: continue
                val prev = sums[p.date]
                sums[p.date] = if (prev == null) v to p.consumptionEstimated
                else (prev.first + v) to (prev.second || p.consumptionEstimated)
            }
        }
    }
    return sums.map { (d, ve) -> DailyPoint(d, ve.first, null, false, ve.second) }
}

/** Sum cost breakdowns for every meter in a group that has a tariff. */
fun groupCostForRange(meters: List<Meter>, start: LocalDate, end: LocalDate): CostBreakdown {
    var usage = 0.0; var energy = 0.0; var tax = 0.0; var fixed = 0.0; var credit = 0.0; var total = 0.0
    val byDay = sortedMapOf<LocalDate, Double>()
    for (m in meters) {
        val c = meterCostForRange(m, start, end)
        usage += c.usage; energy += c.energy; tax += c.tax; fixed += c.fixed; credit += c.credit; total += c.total
        for ((d, v) in c.byDay) byDay[d] = (byDay[d] ?: 0.0) + v
    }
    return CostBreakdown(usage, energy, tax, fixed, credit, total, byDay)
}

/** Dates after the last reading through today (inclusive) with no reading. */
fun missingReadingDates(lastDate: LocalDate?, today: LocalDate): List<LocalDate> {
    val out = ArrayList<LocalDate>()
    if (lastDate == null) return out
    var d = lastDate.plusDays(1)
    while (!d.isAfter(today)) {
        out.add(d)
        d = d.plusDays(1)
    }
    return out
}

/** Remove a meter (its registers/readings/targets live inside it) and unlink audit photos. */
fun deleteMeter(data: AppData, meter: Meter) {
    val regIds = meter.registers.map { it.id }.toSet()
    data.meters.removeAll { it.id == meter.id }
    for (p in data.photos) {
        if (p.meterId == meter.id) p.meterId = null
        if (p.registerId != null && p.registerId in regIds) p.registerId = null
        if (p.meterId == null) p.readingDate = null
    }
}
