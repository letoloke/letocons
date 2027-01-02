package com.letobank.letocons

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import androidx.exifinterface.media.ExifInterface
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.time.LocalDate
import java.time.temporal.ChronoUnit
import kotlin.math.abs
import kotlin.math.max

// ------------------------------------------------------------------ palette & small UI pieces

val Bg = Color(0xFF11111B)
val SurfaceCol = Color(0xFF1E1E2E)
val Surface2 = Color(0xFF313244)
val Fg = Color(0xFFCDD6F4)
val Muted = Color(0xFF7F849C)
val Accent = Color(0xFFFAB387)
val Blue = Color(0xFF89B4FA)
val Green = Color(0xFFA6E3A1)
val Yellow = Color(0xFFF9E2AF)
val Red = Color(0xFFF38BA8)
val Mauve = Color(0xFFCBA6F7)
val BorderC = Color(0xFF45475A)

private val LetoColors = darkColorScheme(
    primary = Accent, onPrimary = Bg, secondary = Blue, onSecondary = Bg,
    background = Bg, onBackground = Fg, surface = SurfaceCol, onSurface = Fg,
    surfaceVariant = Surface2, onSurfaceVariant = Fg, outline = BorderC, error = Red, onError = Bg,
)

@Composable
fun LetoconsTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = LetoColors, content = content)
}

@Composable
fun Mono(
    text: String, color: Color = Fg, size: Int = 13, bold: Boolean = false,
    modifier: Modifier = Modifier, align: TextAlign? = null,
    maxLines: Int = Int.MAX_VALUE, overflow: TextOverflow = TextOverflow.Ellipsis,
) {
    Text(
        text = tr(text), color = color, fontSize = size.sp, fontFamily = FontFamily.Monospace,
        fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal,
        lineHeight = (size + 3).sp, modifier = modifier, textAlign = align,
        maxLines = maxLines, overflow = overflow,
    )
}

@Composable
fun Chip(text: String, selected: Boolean, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .padding(end = 6.dp, bottom = 6.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(if (selected) Accent else Surface2)
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp)
    ) {
        Mono(text, color = if (selected) Bg else Fg, size = 12, bold = selected)
    }
}

@Composable
fun Panel(title: String? = null, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(bottom = 10.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(SurfaceCol)
            .border(1.dp, BorderC, RoundedCornerShape(12.dp))
            .padding(12.dp)
    ) {
        if (title != null) {
            Mono(" $title", color = Accent, size = 12, bold = true, modifier = Modifier.padding(bottom = 6.dp))
        }
        content()
    }
}

@Composable
fun MeterChips(
    meters: List<Meter>,
    configuredGroups: List<String> = METER_GROUPS,
    selectedId: Long?,
    selectedGroup: String? = null,
    onSelect: (Long) -> Unit,
    onSelectGroup: ((String) -> Unit)? = null,
) {
    // Callers pass one kind's meters/groups; defensively keep the selected meter's kind only so
    // electricity and water can never share a group chip or count.
    val kind = meters.firstOrNull { it.id == selectedId }?.kind ?: meters.firstOrNull()?.kind
    val active = meters.filter { !it.archived && it.kind == kind }
    if (active.isEmpty()) return
    val groups = orderedActiveGroups(active, configuredGroups)
    val current = active.firstOrNull { it.id == selectedId }?.let { groupName(it) } ?: groups.firstOrNull() ?: UNGROUPED
    val curCanon = groups.firstOrNull { it.equals(current, ignoreCase = true) } ?: current
    val activeGroup = selectedGroup?.let { sg -> groups.firstOrNull { it.equals(sg, ignoreCase = true) } ?: sg } ?: curCanon
    Column(modifier = Modifier.padding(bottom = 2.dp)) {
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Mono("Grupo ", color = Muted, size = 10)
            for (g in groups) {
                val count = active.count { groupName(it).equals(g, ignoreCase = true) }
                val selected = selectedGroup != null && g.equals(activeGroup, ignoreCase = true)
                Chip("$g ($count)", selected) {
                    if (onSelectGroup != null) {
                        onSelectGroup(g)
                    } else {
                        val first = active.firstOrNull { groupName(it).equals(g, ignoreCase = true) }
                        if (first != null && first.id != selectedId) onSelect(first.id)
                    }
                }
            }
        }
        Row(modifier = Modifier.horizontalScroll(rememberScrollState())) {
            for (m in active.filter { groupName(it).equals(activeGroup, ignoreCase = true) }) {
                Chip(m.name, selectedGroup == null && m.id == selectedId) { onSelect(m.id) }
            }
        }
    }
}

@Composable
fun RegisterChips(meter: Meter?, selectedId: Long?, onSelect: (Long) -> Unit) {
    val regs = meter?.registers?.filter { it.enabled } ?: emptyList()
    if (regs.size > 1) {
        Row(modifier = Modifier.horizontalScroll(rememberScrollState())) {
            for (r in regs) Chip(r.name + " · " + roleLabel(r.role), r.id == selectedId) { onSelect(r.id) }
        }
    }
}

private fun createCameraUri(ctx: Context): Uri {
    val dir = File(ctx.cacheDir, "camera").apply { mkdirs() }
    val file = File.createTempFile("foto_", ".jpg", dir)
    return FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
}

/** Build a fresh .letocons.zip in cache/exports and hand it to LocalSend (or the share sheet). */
private fun shareBundleViaLocalSend(ctx: Context, data: AppData): String {
    val dir = File(ctx.cacheDir, "exports").apply { mkdirs() }
    dir.listFiles()?.forEach { if (it.isFile) it.delete() }
    val file = File(dir, "letocons-${LocalDate.now()}.letocons.zip")
    file.outputStream().use { Store.exportBundle(ctx, data, it) }
    val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
    val send = Intent(Intent.ACTION_SEND).apply {
        type = "application/zip"
        putExtra(Intent.EXTRA_STREAM, uri)
        putExtra(Intent.EXTRA_SUBJECT, file.name)
        clipData = ClipData.newUri(ctx.contentResolver, "letocons", uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    return try {
        // LocalSend's Android package handles ACTION_SEND directly; bypass the
        // chooser when it is installed. Otherwise offer the normal share sheet.
        val direct = Intent(send).setPackage("org.localsend.localsend_app")
        ctx.startActivity(direct)
        "Paquete enviado a LocalSend (${data.meters.size} medidores, sin fotos)."
    } catch (e: ActivityNotFoundException) {
        ctx.startActivity(Intent.createChooser(send, "Enviar paquete con LocalSend"))
        "Elige LocalSend para enviar el paquete (${data.meters.size} medidores, sin fotos)."
    }
}

// ------------------------------------------------------------------ activity

class MainActivity : ComponentActivity() {
    companion object {
        const val ACTION_QUICK_READING = "com.letobank.letocons.QUICK_READING"
    }

    private var dataState by mutableStateOf(AppData())
    private var openQuick by mutableStateOf(false)
    private var quickMeterId by mutableStateOf<Long?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        initLanguage(applicationContext)
        dataState = Store.load(applicationContext)
        handleIntent(intent)
        setContent {
            LetoconsTheme {
                LetoconsApp(
                    data = dataState,
                    openQuick = openQuick,
                    quickMeterId = quickMeterId,
                    onQuickConsumed = { openQuick = false; quickMeterId = null },
                    onReload = { reload() },
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    private fun handleIntent(intent: Intent?) {
        if (intent?.action == Intent.ACTION_VIEW && intent.data?.scheme?.equals("letocons", ignoreCase = true) == true) {
            parseSyncPairingLink(intent.dataString.orEmpty())?.let { (url, token) ->
                saveSyncSettings(applicationContext, url, token, storedSyncAuto(applicationContext))
            }
        }
        if (intent?.action == ACTION_QUICK_READING || intent?.getBooleanExtra("open_add_reading", false) == true) {
            val id = intent.getLongExtra("meter_id", -1L)
            quickMeterId = if (id > 0) id else null
            openQuick = true
        }
    }

    private fun reload() {
        Store.purgeExpired(applicationContext, dataState)
        Store.save(applicationContext, dataState)
        dataState = Store.load(applicationContext)
        LetoconsWidgetProvider.refreshAll(applicationContext)
    }
}

// ------------------------------------------------------------------ app shell

@Composable
fun LetoconsApp(data: AppData, openQuick: Boolean, quickMeterId: Long?, onQuickConsumed: () -> Unit, onReload: () -> Unit) {
    val ctx = LocalContext.current
    setProtectedStrings(buildList {
        for (m in data.meters) {
            add(m.name)
            m.serial?.let { add(it) }
            m.location?.let { add(it) }
        }
        for (p in data.photos) add(p.originalName)
    })
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val activeMeters = data.meters.filter { !it.archived }
    var selectedMeterId by rememberSaveable { mutableLongStateOf(activeMeters.firstOrNull()?.id ?: -1L) }
    var selectedGroup by rememberSaveable { mutableStateOf<String?>(null) }
    val meter = activeMeters.firstOrNull { it.id == selectedMeterId } ?: activeMeters.firstOrNull()
    LaunchedEffect(meter?.id) { if (meter != null && selectedMeterId != meter.id) selectedMeterId = meter.id }
    val activeGroup = selectedGroup?.takeIf { g -> meter != null && activeMeters.any { it.kind == meter.kind && groupName(it).equals(g, ignoreCase = true) } }
    val selectMeterAction: (Long) -> Unit = { id -> selectedGroup = null; selectedMeterId = id }
    val selectGroupAction: (String) -> Unit = { g -> selectedGroup = g }

    // Optional automatic LAN sync with the desktop app (push phone changes, pull desktop changes).
    val latestData by rememberUpdatedState(data)
    LaunchedEffect(Unit) {
        while (true) {
            if (storedSyncAuto(ctx) && syncConfigured(ctx)) {
                val res = withContext(Dispatchers.IO) { runCatching { syncWithDesktop(ctx, latestData) } }
                if (res.isSuccess) onReload()
            }
            delay(30_000)
        }
    }

    var showAddDialog by remember { mutableStateOf(false) }
    var addMeterId by remember { mutableStateOf<Long?>(null) }
    var editingReading by remember { mutableStateOf<Pair<Meter, Pair<Register, Reading>>?>(null) }
    LaunchedEffect(openQuick, data.meters.size) {
        if (openQuick && data.meters.isNotEmpty()) {
            addMeterId = quickMeterId ?: meter?.id
            editingReading = null
            showAddDialog = true
            onQuickConsumed()
        }
    }

    Column(modifier = Modifier.fillMaxSize().background(Bg).statusBarsPadding()) {
        // Header.
        Row(modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Mono("▌letocons", color = Accent, size = 18, bold = true, modifier = Modifier.weight(1f))
            Mono("${fmtDateEs(LocalDate.now())} · v${BuildConfig.VERSION_NAME}", color = Muted, size = 11)
        }
        Box(modifier = Modifier.weight(1f)) {
            when (tab) {
                0 -> DashboardScreen(data, meter, selectedGroup = activeGroup, onSelectMeter = selectMeterAction, onSelectGroup = selectGroupAction, onAdd = { addMeterId = meter?.id; editingReading = null; showAddDialog = true }, onGoPhotos = { tab = 4 })
                1 -> ChartsScreen(data, meter, selectedGroup = activeGroup, onSelectMeter = selectMeterAction, onSelectGroup = selectGroupAction)
                2 -> SheetsScreen(data)
                3 -> HistoryScreen(data, meter, selectedGroup = activeGroup, onSelectMeter = selectMeterAction, onSelectGroup = selectGroupAction, onReload = onReload, onEdit = { m, r, rd -> addMeterId = m.id; editingReading = m to (r to rd); showAddDialog = true })
                4 -> PhotoScreen(data, meter, onSelectMeter = selectMeterAction, onReload = onReload)
                5 -> SettingsScreen(data, onReload = onReload)
            }
        }
        // Bottom navigation.
        Row(modifier = Modifier.fillMaxWidth().background(SurfaceCol).border(1.dp, BorderC).padding(vertical = 6.dp).navigationBarsPadding()) {
            val tabs = listOf("▰" to "Inicio", "⠿" to "Gráficas", "▦" to "Hojas", "☰" to "Historial", "◉" to "Foto", "⚙" to "Ajustes")
            for ((i, t) in tabs.withIndex()) {
                val active = tab == i
                Column(
                    modifier = Modifier.weight(1f).clickable { tab = i }.padding(vertical = 2.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Mono(t.first, color = if (active) Accent else Muted, size = 16, bold = active)
                    Mono(t.second, color = if (active) Accent else Muted, size = 10, bold = active)
                }
            }
        }
    }

    if (showAddDialog && data.meters.isNotEmpty()) {
        val editing = editingReading
        AddReadingDialog(
            data = data,
            initialMeterId = editing?.first?.id ?: addMeterId ?: meter?.id,
            editing = editing?.second,
            onDismiss = { showAddDialog = false; editingReading = null },
            onSaved = { msg ->
                showAddDialog = false; editingReading = null
                onReload()
                Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
            },
        )
    }
}

// ------------------------------------------------------------------ Dashboard (Inicio)

@Composable
fun DashboardScreen(data: AppData, meter: Meter?, selectedGroup: String? = null, onSelectMeter: (Long) -> Unit, onSelectGroup: ((String) -> Unit)? = null, onAdd: () -> Unit, onGoPhotos: () -> Unit) {
    val active = data.meters.filter { !it.archived }
    if (meter == null) {
        EmptyState("Aún no hay medidores.\nAbre Ajustes para añadir uno o importa un paquete desde el escritorio.")
        return
    }
    if (selectedGroup != null) {
        DashboardGroupScreen(data, meter.kind, selectedGroup, active, selectedGroup, onSelectMeter, onSelectGroup, onAdd, onGoPhotos)
        return
    }
    var selectedRegId by remember(meter.id) { mutableStateOf(Store.defaultRegister(meter)?.id ?: -1L) }
    val reg = meter.registers.firstOrNull { it.id == selectedRegId } ?: Store.defaultRegister(meter)
    val today = LocalDate.now()
    val points = remember(reg?.readings?.size, reg?.id, today) { reg?.let { fullPoints(it, today) } ?: emptyList() }
    val unit = kindUnit(meter.kind)
    val tariff = meter.tariff
    val readings = reg?.readings ?: emptyList()
    val last = readings.maxByOrNull { it.date }
    val lastDate = last?.let { parseDateLoose(it.date) }
    val missingDates = remember(lastDate, today) {
        val out = ArrayList<LocalDate>()
        if (lastDate != null && lastDate.isBefore(today)) {
            var d = lastDate.plusDays(1)
            while (!d.isAfter(today)) {
                out.add(d)
                d = d.plusDays(1)
            }
        }
        out
    }

    Column(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        MeterChips(active.filter { it.kind == meter.kind }, groupsFor(data, meter.kind), meter.id, selectedGroup, onSelectMeter, onSelectGroup)
        RegisterChips(meter, reg?.id) { selectedRegId = it }
        Panel("Medidor") {
            Mono("${meter.name} · ${groupName(meter)} · ${if (meter.kind == "water") "Agua" else "Electricidad"} · ${meter.meterType}", color = Accent, size = 14, bold = true)
            Mono(
                if (last != null) "Registro ${reg?.name ?: "—"} · última lectura ${fmtQty(last.value, meter.readingDecimals)} $unit el ${lastDate?.let { fmtDateEs(it) } ?: last.date}"
                else "Registro ${reg?.name ?: "—"} · sin lecturas todavía",
                color = Fg, size = 12, modifier = Modifier.padding(top = 3.dp),
            )
            val status = when {
                last == null -> "⚠ Sin lecturas: pulsa 'Registrar lectura' o 'Foto' para empezar."
                missingDates.isNotEmpty() -> "⚠ Faltan ${missingDates.size} fecha(s) de lectura."
                else -> "✓ Lectura de hoy registrada."
            }
            Mono(status, color = if (last == null || missingDates.isNotEmpty()) Yellow else Green, size = 12, bold = true, modifier = Modifier.padding(top = 3.dp))
        }
        Row(modifier = Modifier.fillMaxWidth()) {
            Button(onClick = onAdd, modifier = Modifier.weight(1f).padding(end = 5.dp), colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) { Mono("＋ Lectura", color = Bg, size = 12, bold = true) }
            Button(onClick = onGoPhotos, modifier = Modifier.weight(1f).padding(start = 5.dp), colors = ButtonDefaults.buttonColors(containerColor = Surface2, contentColor = Fg)) { Mono("◉ Foto IA", color = Fg, size = 12, bold = true) }
        }
        Spacer(Modifier.height(10.dp))

        // Cards 2x2.
        val month = monthRange(today)
        val last7 = today.minusDays(6)
        val weekSum = sumRange(points, last7, today)
        val monthSum = sumRange(points, month.first, today)
        val monthFc = periodForecast(points, month.first, month.second, today)
        val lastDay = points.lastOrNull { it.consumption != null }
        val cycle = cycleForMeter(meter, today)
        val hasCycleUsage = cycle != null && (meterCostForRange(meter, cycle.start, today).usage > 0.0 || meterCostForRange(meter, cycle.start, today).credit > 0.0)
        val monthCost = meterCostForRange(meter, month.first, today)
        Row(Modifier.fillMaxWidth()) {
            StatCard("Último día", lastDay?.let { fmtQty(it.consumption ?: 0.0, decimalsFor(meter.kind)) + " $unit" } ?: "—", lastDay?.let { (if (it.consumptionEstimated) "≈ " else "") + fmtDateEs(it.date) } ?: "requiere 2 lecturas", Modifier.weight(1f).padding(end = 5.dp))
            StatCard("Últimos 7 días", fmtQty(weekSum, decimalsFor(meter.kind)) + " $unit", "prom ${fmtQty(weekSum / 7.0, 2)} /día", Modifier.weight(1f).padding(start = 5.dp))
        }
        Spacer(Modifier.height(10.dp))
        Row(Modifier.fillMaxWidth()) {
            StatCard("Mes actual", fmtQty(monthSum, decimalsFor(meter.kind)) + " $unit", "proy. ${monthFc?.let { fmtQty(it.projected, decimalsFor(meter.kind)) } ?: "—"} · costo ${if (dataDays(points, month.first, today) > 0) fmtMoney(monthCost.total) else "—"}", Modifier.weight(1f).padding(end = 5.dp))
            val cycText = if (cycle != null) fmtDm(cycle.start) + " – " + fmtDm(cycle.lastDay) else "—"
            if (cycle != null && hasCycleUsage) {
                val cost = meterCostForRange(meter, cycle.start, today)
                StatCard("Ciclo actual", "costo " + fmtMoney(cost.total), fmtQty(cost.usage, decimalsFor(meter.kind)) + " $unit · " + cycText, Modifier.weight(1f).padding(start = 5.dp))
            } else {
                StatCard("Ciclo actual", cycText, "sin consumo aún", Modifier.weight(1f).padding(start = 5.dp))
            }
        }
        Spacer(Modifier.height(4.dp))

        // Last 7 days bar chart.
        val windowStart = today.minusDays(6)
        var vals: List<Double?> = (0..6).map { i -> points.firstOrNull { it.date == windowStart.plusDays(i.toLong()) }?.consumption }
        if (vals.all { it == null } && points.any { it.consumption != null }) {
            vals = points.filter { it.consumption != null }.takeLast(7).map { it.consumption }
        }
        Panel("Consumo diario · últimos 7 días") {
            if (vals.all { it == null }) {
                Mono("Aún no hay consumo calculable. Necesitas al menos dos lecturas del registro.", color = Muted, size = 12)
            } else {
                val maxV = max(0.001, vals.filterNotNull().maxOrNull() ?: 0.0)
                BrailleChart(
                    series = listOf(vals), mode = "bars", max = niceMax(maxV * 1.05),
                    labels = listOf(fmtDm(windowStart), fmtDm(today)),
                    colors = listOf(Blue),
                )
            }
        }

        // Alerts and targets.
        Panel("Alertas y metas") {
            var any = false
            if (last == null) {
                any = true
                Mono("⚠ Sin lecturas para este registro.", color = Yellow, size = 12)
            } else if (missingDates.isNotEmpty()) {
                any = true
                Mono("⚠ Faltan ${missingDates.size} fecha(s) de lectura en ${reg?.name ?: "el registro"}:", color = Yellow, size = 12, bold = true)
                val shown = missingDates.take(31)
                for ((i, d) in shown.withIndex()) {
                    Mono("  ${i + 1}. ${fmtDateEs(d)}", color = Yellow, size = 11)
                }
                if (missingDates.size > shown.size) {
                    Mono("  … y ${missingDates.size - shown.size} fecha(s) más (total ${missingDates.size})", color = Muted, size = 11)
                }
            }
            for (a in detectAnomalies(points).takeLast(2).reversed()) {
                any = true
                Mono("▲ Salto el ${fmtDateEs(a.date)}: ${fmtQty(a.value, decimalsFor(meter.kind))} $unit (habitual ${fmtQty(a.baselineMedian, decimalsFor(meter.kind))}).", color = Yellow, size = 12)
            }
            for (t in evaluateTargets(data, today).filter { it.registerName == reg?.name && it.state != "ok" }.take(2)) {
                any = true
                Mono("${if (t.state == "exceeded") "✖" else "⚠"} Meta ${metricLabel(t.target.metric)} ${periodLabel(t.target.period)}: ${fmtQty(t.pct, 0)}% (${fmtQty(t.current, 2)} / ${fmtQty(t.target.amount, 2)} ${if (t.target.metric == "cost") "$" else unit})", color = if (t.state == "exceeded") Red else Yellow, size = 12)
            }
            if (!any) Mono("Sin alertas. Lecturas y metas en orden.", color = Green, size = 12)
            if (tariff == null) Mono("Sin tarifa configurada para este medidor.", color = Yellow, size = 12)
        }
    }
}

@Composable
fun DashboardGroupScreen(
    data: AppData,
    kind: String,
    group: String,
    active: List<Meter>,
    selectedGroup: String?,
    onSelectMeter: (Long) -> Unit,
    onSelectGroup: ((String) -> Unit)?,
    onAdd: () -> Unit,
    onGoPhotos: () -> Unit,
) {
    val kindMeters = active.filter { it.kind == kind }
    val meters = kindMeters.filter { groupName(it).equals(group, ignoreCase = true) }
    val unit = kindUnit(kind)
    val today = LocalDate.now()
    val readingsKey = meters.sumOf { m -> m.registers.sumOf { it.readings.size } }
    val points = remember(kind, group, readingsKey, today) { groupPoints(meters, today) }
    val month = monthRange(today)
    val last7 = today.minusDays(6)
    val weekSum = sumRange(points, last7, today)
    val monthSum = sumRange(points, month.first, today)
    val monthFc = periodForecast(points, month.first, month.second, today)
    val lastDay = points.lastOrNull { it.consumption != null }
    val monthCost = groupCostForRange(meters, month.first, today)
    val hasTariff = meters.any { it.tariff != null }
    var cycleCost = 0.0
    var cycleUsage = 0.0
    var cycleMeters = 0
    var cycleText = "—"
    for (m in meters) {
        val c = cycleForMeter(m, today) ?: continue
        val cb = meterCostForRange(m, c.start, today)
        cycleCost += cb.total
        cycleUsage += cb.usage
        cycleMeters++
        if (cycleText == "—") cycleText = fmtDm(c.start) + " – " + fmtDm(c.lastDay)
    }
    val regStatuses = meters.flatMap { m ->
        m.registers.filter { it.enabled }.map { r ->
            val last = r.readings.maxByOrNull { it.date }?.let { parseDateLoose(it.date) }
            Triple(m, r, missingReadingDates(last, today))
        }
    }
    val anyMissing = regStatuses.any { it.third.isNotEmpty() || it.first.registers.none { r -> r.enabled && r.readings.isNotEmpty() } }

    Column(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        MeterChips(kindMeters, groupsFor(data, kind), meters.firstOrNull()?.id, selectedGroup, onSelectMeter, onSelectGroup)
        Panel("Grupo") {
            Mono("${group} · ${if (kind == "water") "Agua" else "Electricidad"} · ${meters.size} medidor(es)", color = Accent, size = 14, bold = true)
            Mono("Datos combinados de: ${meters.joinToString(", ") { it.name }}", color = Fg, size = 11, modifier = Modifier.padding(top = 3.dp))
            val status = when {
                meters.isEmpty() -> "Sin medidores en este grupo."
                regStatuses.all { it.third.isEmpty() && it.second.readings.isEmpty() } -> "⚠ Sin lecturas para este grupo."
                anyMissing -> "⚠ Faltan fechas de lectura en el grupo."
                else -> "✓ Lecturas del grupo al día."
            }
            Mono(status, color = if (meters.isEmpty() || anyMissing) Yellow else Green, size = 12, bold = true, modifier = Modifier.padding(top = 3.dp))
        }
        Row(modifier = Modifier.fillMaxWidth()) {
            Button(onClick = onAdd, modifier = Modifier.weight(1f).padding(end = 5.dp), colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) { Mono("＋ Lectura", color = Bg, size = 12, bold = true) }
            Button(onClick = onGoPhotos, modifier = Modifier.weight(1f).padding(start = 5.dp), colors = ButtonDefaults.buttonColors(containerColor = Surface2, contentColor = Fg)) { Mono("◉ Foto IA", color = Fg, size = 12, bold = true) }
        }
        Spacer(Modifier.height(10.dp))
        Row(Modifier.fillMaxWidth()) {
            StatCard("Último día", lastDay?.let { fmtQty(it.consumption ?: 0.0, decimalsFor(kind)) + " $unit" } ?: "—", lastDay?.let { (if (it.consumptionEstimated) "≈ " else "") + fmtDateEs(it.date) } ?: "requiere 2 lecturas", Modifier.weight(1f).padding(end = 5.dp))
            StatCard("Últimos 7 días", fmtQty(weekSum, decimalsFor(kind)) + " $unit", "prom ${fmtQty(weekSum / 7.0, 2)} /día · ${meters.size} med.", Modifier.weight(1f).padding(start = 5.dp))
        }
        Spacer(Modifier.height(10.dp))
        Row(Modifier.fillMaxWidth()) {
            StatCard("Mes actual", fmtQty(monthSum, decimalsFor(kind)) + " $unit", "proy. ${monthFc?.let { fmtQty(it.projected, decimalsFor(kind)) } ?: "—"} · costo ${if (hasTariff && dataDays(points, month.first, today) > 0) fmtMoney(monthCost.total) else "—"}", Modifier.weight(1f).padding(end = 5.dp))
            if (cycleMeters > 0 && cycleUsage > 0.0) {
                StatCard("Ciclo actual", "costo " + fmtMoney(cycleCost), fmtQty(cycleUsage, decimalsFor(kind)) + " $unit · $cycleText · $cycleMeters med.", Modifier.weight(1f).padding(start = 5.dp))
            } else {
                StatCard("Ciclo actual", cycleText, if (cycleMeters > 0) "sin consumo aún" else "sin tarifa", Modifier.weight(1f).padding(start = 5.dp))
            }
        }
        Spacer(Modifier.height(4.dp))
        val windowStart = today.minusDays(6)
        var vals: List<Double?> = (0..6).map { i -> points.firstOrNull { it.date == windowStart.plusDays(i.toLong()) }?.consumption }
        if (vals.all { it == null } && points.any { it.consumption != null }) {
            vals = points.filter { it.consumption != null }.takeLast(7).map { it.consumption }
        }
        Panel("Consumo diario combinado · últimos 7 días") {
            if (vals.all { it == null }) {
                Mono("Aún no hay consumo calculable en el grupo.", color = Muted, size = 12)
            } else {
                val maxV = max(0.001, vals.filterNotNull().maxOrNull() ?: 0.0)
                BrailleChart(
                    series = listOf(vals), mode = "bars", max = niceMax(maxV * 1.05),
                    labels = listOf(fmtDm(windowStart), fmtDm(today)),
                    colors = listOf(Blue),
                )
            }
        }
        Panel("Alertas y metas del grupo") {
            var any = false
            for ((m, r, missing) in regStatuses) {
                if (r.readings.isEmpty()) {
                    any = true
                    Mono("⚠ ${m.name} · ${r.name}: sin lecturas.", color = Yellow, size = 12)
                } else if (missing.isNotEmpty()) {
                    any = true
                    Mono("⚠ ${m.name} · ${r.name}: faltan ${missing.size} fecha(s):", color = Yellow, size = 12, bold = true)
                    val shown = missing.take(31)
                    for ((i, d) in shown.withIndex()) Mono("  ${i + 1}. ${fmtDateEs(d)}", color = Yellow, size = 11)
                    if (missing.size > shown.size) Mono("  … y ${missing.size - shown.size} fecha(s) más (total ${missing.size})", color = Muted, size = 11)
                }
            }
            for (a in detectAnomalies(points).takeLast(2).reversed()) {
                any = true
                Mono("▲ Salto el ${fmtDateEs(a.date)}: ${fmtQty(a.value, decimalsFor(kind))} $unit (habitual ${fmtQty(a.baselineMedian, decimalsFor(kind))}).", color = Yellow, size = 12)
            }
            for (t in evaluateTargets(data, today).filter { t -> t.state != "ok" && meters.any { m -> m.registers.any { r -> r.enabled && r.name == t.registerName && r.targets.any { it == t.target } } } }.take(4)) {
                any = true
                Mono("${if (t.state == "exceeded") "✖" else "⚠"} Meta ${metricLabel(t.target.metric)} ${periodLabel(t.target.period)}: ${fmtQty(t.pct, 0)}% (${fmtQty(t.current, 2)} / ${fmtQty(t.target.amount, 2)} ${if (t.target.metric == "cost") "$" else unit})", color = if (t.state == "exceeded") Red else Yellow, size = 12)
            }
            if (!any) Mono("Sin alertas en este grupo. Lecturas y metas en orden.", color = Green, size = 12)
            if (!hasTariff) Mono("Sin tarifa configurada para los medidores de este grupo.", color = Yellow, size = 12)
        }
    }
}

@Composable
fun StatCard(title: String, value: String, sub: String, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier.clip(RoundedCornerShape(12.dp)).background(SurfaceCol).border(1.dp, BorderC, RoundedCornerShape(12.dp)).padding(10.dp)
    ) {
        Mono(title.uppercase(), color = Muted, size = 10, bold = true)
        Mono(value, color = Accent, size = 15, bold = true, modifier = Modifier.padding(top = 4.dp))
        Mono(sub, color = Muted, size = 10, modifier = Modifier.padding(top = 2.dp))
    }
}

@Composable
fun EmptyState(text: String) {
    Box(modifier = Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Mono(text, color = Muted, size = 13, align = TextAlign.Center)
    }
}

// ------------------------------------------------------------------ Braille chart composable

@Composable
fun BrailleChart(series: List<List<Double?>>, mode: String, max: Double, labels: List<String>, colors: List<Color> = listOf(Blue), heightCells: Int = 8) {
    val n = series.firstOrNull()?.size ?: 0
    // Choose how many cells fit the screen width. Monospace 11sp ≈ 6.6dp per cell → derive a conservative width.
    val grid = remember(series, mode, max, heightCells, colors) {
        val cells = 46
        if (mode == "bars" && series.size == 1) barChart(series[0], cells, heightCells, 0.0, max) else lineChart(series, cells, heightCells, 0.0, max)
    }
    val lines = remember(grid) { grid.lines() }
    val color = colors.firstOrNull() ?: Blue
    Row(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.width(44.dp)) {
            Mono(fmtQty(max, 1), color = Muted, size = 9)
            Spacer(Modifier.height(((heightCells - 2) * 4.2).dp.coerceAtLeast(4.dp)))
            Mono(fmtQty(max / 2, 1), color = Muted, size = 9)
            Spacer(Modifier.height(((heightCells - 2) * 4.2).dp.coerceAtLeast(4.dp)))
            Mono("0", color = Muted, size = 9)
        }
        Column(modifier = Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
            for (line in lines) Mono(line, color = color, size = 11, modifier = Modifier.fillMaxWidth())
            if (labels.isNotEmpty()) {
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Mono(labels.first(), color = Muted, size = 9)
                    Mono(labels.last(), color = Muted, size = 9)
                }
            }
        }
    }
}

// ------------------------------------------------------------------ Gráficas

@Composable
fun ChartsScreen(data: AppData, meter: Meter?, selectedGroup: String? = null, onSelectMeter: (Long) -> Unit, onSelectGroup: ((String) -> Unit)? = null) {
    val active = data.meters.filter { !it.archived }
    if (meter == null) { EmptyState("Sin medidores."); return }
    var selectedRegId by remember(meter.id) { mutableStateOf(Store.defaultRegister(meter)?.id ?: -1L) }
    val reg = meter.registers.firstOrNull { it.id == selectedRegId } ?: Store.defaultRegister(meter)
    var gran by rememberSaveable { mutableStateOf("day") }
    var mode by rememberSaveable { mutableStateOf("line") }
    var compare by rememberSaveable { mutableStateOf(false) }
    var offset by rememberSaveable { mutableIntStateOf(0) }
    val today = LocalDate.now()
    val anchor = when (gran) { "week" -> today.minusWeeks(offset.toLong()); "month" -> today.minusMonths(offset.toLong()); else -> today.minusDays(offset.toLong()) }
    val cutoff = bucketStart(anchor, gran)
    val nBuckets = if (gran == "day") 30 else 12
    val kind = meter.kind
    val unit = kindUnit(kind)
    val inGroup = selectedGroup != null
    val groupMetersList = if (inGroup) active.filter { it.kind == kind && groupName(it).equals(selectedGroup, ignoreCase = true) } else emptyList()
    val readingsKey = groupMetersList.sumOf { m -> m.registers.sumOf { it.readings.size } }
    val groupPts = remember(selectedGroup, kind, readingsKey, today) { if (inGroup) groupPoints(groupMetersList, today) else emptyList() }
    val compareView = compare && !inGroup

    data class Series(val label: String, val values: List<Double?>, val total: Double, val avg: Double, val est: Int)
    val chartSeries: List<Series>
    val starts: List<LocalDate>
    if (inGroup) {
        val buckets = aggregate(groupPts, gran).filter { !it.start.isAfter(cutoff) }.takeLast(nBuckets)
        starts = buckets.map { it.start }
        val values = buckets.map { it.value }
        val total = values.sum()
        chartSeries = listOf(Series("Grupo $selectedGroup · ${groupMetersList.size} medidor(es)", values, total, if (values.isEmpty()) 0.0 else total / values.size, buckets.sumOf { it.estimatedDays }))
    } else if (compare) {
        val maps = ArrayList<Pair<String, Map<LocalDate, UsageBucket>>>()
        val allStarts = sortedSetOf<LocalDate>()
        for (m in active.filter { it.kind == kind }) for (r in m.registers.filter { it.enabled && it.role == "consumption" }) {
            val buckets = aggregate(fullPoints(r, today), gran).associateBy { it.start }
            allStarts.addAll(buckets.keys.filter { !it.isAfter(cutoff) })
            maps.add((m.name + " · " + r.name) to buckets)
        }
        starts = allStarts.toList().takeLast(nBuckets)
        chartSeries = maps.map { (label, buckets) ->
            val values = starts.map { buckets[it]?.value }
            val total = values.filterNotNull().sum()
            val count = values.count { it != null }
            Series(label, values, total, if (count > 0) total / count else 0.0, starts.sumOf { buckets[it]?.estimatedDays ?: 0 })
        }
    } else {
        val buckets = aggregate(fullPoints(reg!!, today), gran).filter { !it.start.isAfter(cutoff) }.takeLast(nBuckets)
        starts = buckets.map { it.start }
        val values = buckets.map { it.value }
        val total = values.sum()
        chartSeries = listOf(Series(meter.name + " · " + (reg?.name ?: ""), values, total, if (values.isEmpty()) 0.0 else total / values.size, buckets.sumOf { it.estimatedDays }))
    }
    val labels = starts.map { bucketLabel(it, gran) }
    val allNone = chartSeries.all { s -> s.values.all { it == null } }

    Column(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        MeterChips(active.filter { it.kind == meter.kind }, groupsFor(data, meter.kind), meter.id, selectedGroup, onSelectMeter, onSelectGroup)
        if (!inGroup) RegisterChips(meter, reg?.id) { selectedRegId = it }
        Panel {
            Mono(
                if (inGroup) "Grupo: $selectedGroup · ${groupMetersList.size} medidor(es) · datos combinados"
                else "Medidor: ${meter.name}" + if (compare) " · comparando ${chartSeries.size} registro(s) de ${if (kind == "water") "agua" else "electricidad"}" else " · ${reg?.name ?: ""}",
                color = Accent, size = 12, bold = true,
            )
            Spacer(Modifier.height(6.dp))
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                Chip("Día", gran == "day") { gran = "day"; offset = 0 }
                Chip("Semana", gran == "week") { gran = "week"; offset = 0 }
                Chip("Mes", gran == "month") { gran = "month"; offset = 0 }
                Spacer(Modifier.width(8.dp))
                Chip(if (mode == "line") "Vista: Línea" else "Vista: Barras", false) { mode = if (mode == "line") "bars" else "line" }
                if (!inGroup) Chip(if (compare) "Comparar ✓" else "Comparar", compare) { compare = !compare }
            }
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.horizontalScroll(rememberScrollState())) {
                TextButton(onClick = { offset += 1 }) { Mono("◀ anterior", color = Blue, size = 12) }
                Mono(if (offset == 0) "hoy" else "−$offset ${if (gran == "day") "día(s)" else if (gran == "week") "semana(s)" else "mes(es)"}", color = Fg, size = 12)
                TextButton(onClick = { if (offset > 0) offset -= 1 }) { Mono("siguiente ▶", color = if (offset > 0) Blue else Muted, size = 12) }
                if (offset > 0) TextButton(onClick = { offset = 0 }) { Mono("Hoy", color = Accent, size = 12) }
            }
            Mono("Ventana: ${labels.firstOrNull() ?: "—"} → ${labels.lastOrNull() ?: "—"}", color = Muted, size = 11)
        }
        Panel(if (compareView) "Comparación por ${granLabel(gran)}" else if (inGroup) "Consumo del grupo por ${granLabel(gran)}" else "Consumo por ${granLabel(gran)}") {
            if (allNone || chartSeries.isEmpty()) {
                Mono("Sin datos en esta ventana. Añade lecturas o mueve la ventana con ◀ ▶.", color = Muted, size = 12)
            } else {
                val maxV = max(0.001, chartSeries.flatMap { it.values }.filterNotNull().maxOrNull() ?: 0.0)
                BrailleChart(
                    series = chartSeries.map { it.values }, mode = if (compareView) "line" else mode,
                    max = niceMax(maxV * 1.08), labels = labels,
                    colors = listOf(Blue, Green, Mauve, Yellow, Accent, Red),
                    heightCells = 9,
                )
            }
        }
        Panel(if (compareView) "Series comparadas" else "Estadísticas de la ventana") {
            if (compareView) {
                for ((i, s) in chartSeries.withIndex()) {
                    Mono("● ${s.label}", color = listOf(Blue, Green, Mauve, Yellow, Accent, Red)[i % 6], size = 11, bold = true)
                    Mono("  total ${fmtQty(s.total, decimalsFor(kind))} $unit · prom ${fmtQty(s.avg, decimalsFor(kind))} $unit", color = Muted, size = 11)
                }
            } else {
                val s = chartSeries.first()
                Mono("Total ventana: ${fmtQty(s.total, decimalsFor(kind))} $unit", color = Blue, size = 12, bold = true)
                Mono("Promedio: ${fmtQty(s.avg, decimalsFor(kind))} $unit · días estimados: ${s.est}", color = Muted, size = 11)
                val pts = if (inGroup) groupPts else (reg?.let { fullPoints(it, today) } ?: emptyList())
                periodForecast(pts, monthRange(today).first, monthRange(today).second, today)?.let {
                    Mono("Proyección del mes: ${fmtQty(it.projected, decimalsFor(kind))} $unit", color = Muted, size = 11)
                }
                val anom = detectAnomalies(pts).lastOrNull { ChronoUnit.DAYS.between(it.date, today) <= 30 }
                if (anom != null) Mono("▲ Salto el ${fmtDateEs(anom.date)}: ${fmtQty(anom.value, decimalsFor(kind))} $unit (habitual ${fmtQty(anom.baselineMedian, decimalsFor(kind))})", color = Yellow, size = 11)
                else Mono("Sin saltos anómalos recientes (28 días, mediana + MAD).", color = Green, size = 11)
            }
        }
        // Calendar heatmap (selected register or combined group, anchor month).
        val ptsCal = if (inGroup) groupPts else (reg?.let { fullPoints(it, today) } ?: emptyList())
        Panel("Calor · ${monthNameEs(anchor.monthValue)} ${anchor.year}") {
            val (cells, _) = monthCells(anchor)
            val valsByDate = ptsCal.associateBy { it.date }
            val maxMonth = cells.mapNotNull { valsByDate[it.second]?.consumption }.maxOrNull() ?: 0.001
            val firstWd = anchor.withDayOfMonth(1).dayOfWeek.value - 1
            Row(Modifier.fillMaxWidth()) { for (d in listOf("Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom")) Mono(d, color = Muted, size = 9, modifier = Modifier.weight(1f), align = TextAlign.Center) }
            val totalSlots = ((firstWd + cells.size + 6) / 7) * 7
            for (row in 0 until totalSlots / 7) {
                Row(Modifier.fillMaxWidth().padding(top = 3.dp)) {
                    for (col in 0..6) {
                        val slot = row * 7 + col
                        val cell = cells.firstOrNull { it.first == slot }
                        if (cell == null) {
                            Spacer(Modifier.weight(1f).aspectRatio(1f).padding(1.dp))
                        } else {
                            val p = valsByDate[cell.second]
                            val v = p?.consumption
                            val bg = if (v != null) mixColor(Bg, Blue, 0.25 + 0.18 * heatLevel(v, maxMonth)) else mixColor(Bg, Fg, 0.08)
                            val fgC = if (v != null && v / maxMonth > 0.6) Bg else Fg
                            Box(
                                modifier = Modifier.weight(1f).aspectRatio(1f).padding(1.dp).clip(RoundedCornerShape(4.dp)).background(bg)
                                    .then(if (cell.second == anchor) Modifier.border(1.dp, Accent, RoundedCornerShape(4.dp)) else Modifier),
                                contentAlignment = Alignment.Center,
                            ) {
                                Mono("${cell.second.dayOfMonth}${if (p?.consumptionEstimated == true) "~" else ""}", color = fgC, size = 9, bold = p?.consumption != null)
                            }
                        }
                    }
                }
            }
            Mono("Escala: más azul = más consumo (máx ${fmtQty(maxMonth, decimalsFor(kind))} $unit) · ~ estimado", color = Muted, size = 10, modifier = Modifier.padding(top = 4.dp))
        }
    }
}

fun mixColor(a: Color, b: Color, t: Double): Color {
    val tt = t.coerceIn(0.0, 1.0).toFloat()
    return Color(
        red = a.red + (b.red - a.red) * tt,
        green = a.green + (b.green - a.green) * tt,
        blue = a.blue + (b.blue - a.blue) * tt,
        alpha = 1f,
    )
}

// ------------------------------------------------------------------ Historial

@Composable
fun HistoryScreen(
    data: AppData,
    meter: Meter?,
    selectedGroup: String? = null,
    onSelectMeter: (Long) -> Unit,
    onSelectGroup: ((String) -> Unit)? = null,
    onReload: () -> Unit,
    onEdit: (Meter, Register, Reading) -> Unit,
) {
    val ctx = LocalContext.current
    val active = data.meters.filter { !it.archived }
    if (meter == null) { EmptyState("Sin medidores."); return }
    var selectedRegId by remember(meter.id) { mutableStateOf(Store.defaultRegister(meter)?.id ?: -1L) }
    val reg = meter.registers.firstOrNull { it.id == selectedRegId } ?: Store.defaultRegister(meter)
    var showAdd by remember { mutableStateOf(false) }
    var showSheet by remember { mutableStateOf(false) }
    val unit = kindUnit(meter.kind)
    val today = LocalDate.now()
    val inGroup = selectedGroup != null
    val groupMetersList = if (inGroup) active.filter { it.kind == meter.kind && groupName(it).equals(selectedGroup, ignoreCase = true) } else emptyList()
    val points = remember(reg?.readings?.size, reg?.id, today) { reg?.let { fullPoints(it, today) } ?: emptyList() }
    val rows = reg?.readings?.sortedByDescending { it.date } ?: emptyList()
    data class GroupRow(val meter: Meter, val reg: Register, val reading: Reading)
    val groupRows: List<GroupRow> = if (inGroup) {
        groupMetersList.flatMap { m ->
            m.registers.filter { it.enabled }.flatMap { r ->
                r.readings.map { rd -> GroupRow(m, r, rd) }
            }
        }.sortedByDescending { parseDateLoose(it.reading.date) ?: LocalDate.MIN }
    } else emptyList()
    val groupPointsList = remember(selectedGroup, meter.kind, groupMetersList.sumOf { m -> m.registers.sumOf { it.readings.size } }, today) {
        if (inGroup) groupPoints(groupMetersList, today) else emptyList()
    }

    Column(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        MeterChips(active.filter { it.kind == meter.kind }, groupsFor(data, meter.kind), meter.id, selectedGroup, onSelectMeter, onSelectGroup)
        if (!inGroup) RegisterChips(meter, reg?.id) { selectedRegId = it }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Mono(
                if (inGroup) "Historial del grupo $selectedGroup · ${groupRows.size} lectura(s)" else "Historial · ${rows.size} lectura(s)",
                color = Accent, size = 13, bold = true, modifier = Modifier.weight(1f),
            )
            if (!inGroup) OutlinedButton(onClick = { showSheet = true }, modifier = Modifier.padding(end = 6.dp)) { Mono("▦ Hoja", color = Fg, size = 11) }
            Button(onClick = { showAdd = true }, colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) { Mono("＋ Añadir", color = Bg, size = 11, bold = true) }
        }
        Spacer(Modifier.height(8.dp))
        if (inGroup) {
            if (groupRows.isEmpty()) Panel { Mono("Sin lecturas para los medidores de este grupo.", color = Muted, size = 12) }
            for (row in groupRows) {
                val m = row.meter; val r = row.reg; val rd = row.reading
                val rowUnit = kindUnit(m.kind)
                val pts = remember(rd.id, m.id, r.id, today) { fullPoints(r, today) }
                val pt = pts.firstOrNull { it.date == (parseDateLoose(rd.date) ?: today) }
                Panel {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Mono("${fmtDateEs(parseDateLoose(rd.date) ?: today)} · ${fmtQty(rd.value, m.readingDecimals)} $rowUnit", color = Fg, size = 13, bold = true)
                            Mono("${m.name} · ${r.name} · uso/día: " + (pt?.consumption?.let { fmtQty(it, decimalsFor(m.kind)) + " $rowUnit" + (if (pt.consumptionEstimated) " ~" else "") } ?: "—") + " · ${sourceLabel(rd.source)}", color = Muted, size = 11)
                            if (!rd.note.isNullOrBlank()) Mono(rd.note ?: "", color = Muted, size = 11)
                        }
                        TextButton(onClick = { onEdit(m, r, rd) }) { Mono("✎", color = Blue, size = 15) }
                        TextButton(onClick = {
                            r.readings.removeAll { it.id == rd.id }
                            Store.save(ctx, data)
                            onReload()
                            Toast.makeText(ctx, "Lectura eliminada", Toast.LENGTH_SHORT).show()
                        }) { Mono("🗑", color = Red, size = 14) }
                    }
                }
            }
        } else {
            if (rows.isEmpty()) Panel { Mono("Sin lecturas para este registro. Añade una manualmente o usa la pestaña Foto.", color = Muted, size = 12) }
            for (r in rows) {
                val pt = points.firstOrNull { it.date == (parseDateLoose(r.date) ?: today) }
                Panel {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Mono("${fmtDateEs(parseDateLoose(r.date) ?: today)} · ${fmtQty(r.value, meter.readingDecimals)} $unit", color = Fg, size = 13, bold = true)
                            val cons = pt?.consumption
                            Mono("Uso/día: " + (cons?.let { fmtQty(it, decimalsFor(meter.kind)) + " $unit" + (if (pt.consumptionEstimated) " ~" else "") } ?: "—") + " · fuente ${sourceLabel(r.source)}", color = Muted, size = 11)
                            if (!r.note.isNullOrBlank()) Mono(r.note ?: "", color = Muted, size = 11)
                        }
                        TextButton(onClick = { onEdit(meter, reg!!, r) }) { Mono("✎", color = Blue, size = 15) }
                        TextButton(onClick = {
                            reg?.readings?.removeAll { it.id == r.id }
                            Store.save(ctx, data)
                            onReload()
                            Toast.makeText(ctx, "Lectura eliminada", Toast.LENGTH_SHORT).show()
                        }) { Mono("🗑", color = Red, size = 14) }
                    }
                }
            }
        }
    }
    if (showAdd) {
        val addMeter = if (inGroup) groupMetersList.firstOrNull() ?: meter else meter
        val addReg = if (inGroup) Store.defaultRegister(addMeter)?.id else reg?.id
        AddReadingDialog(
            data = data, initialMeterId = addMeter.id, initialRegisterId = addReg, editing = null,
            onDismiss = { showAdd = false },
            onSaved = { msg -> showAdd = false; onReload(); Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show() },
        )
    }
    if (showSheet && !inGroup) {
        EditSheetDialog(data, meter.id, reg?.id, onDismiss = { showSheet = false; onReload() })
    }
}

// ------------------------------------------------------------------ Add / edit reading dialog

@Composable
fun AddReadingDialog(
    data: AppData,
    initialMeterId: Long?,
    initialRegisterId: Long? = null,
    editing: Pair<Register, Reading>? = null,
    onDismiss: () -> Unit,
    onSaved: (String) -> Unit,
) {
    val ctx = LocalContext.current
    val active = data.meters.filter { !it.archived }
    var meterId by remember { mutableStateOf(initialMeterId ?: active.firstOrNull()?.id ?: -1L) }
    val meter = active.firstOrNull { it.id == meterId } ?: active.firstOrNull()
    val initialReg = initialRegisterId ?: editing?.first?.id ?: meter?.let { Store.defaultRegister(it)?.id } ?: -1L
    var registerId by remember { mutableStateOf(initialReg) }
    val register = meter?.registers?.firstOrNull { it.id == registerId } ?: meter?.let { Store.defaultRegister(it) }
    var date by remember { mutableStateOf(editing?.second?.date ?: LocalDate.now().toString()) }
    var value by remember { mutableStateOf(editing?.second?.let { fmtQty(it.value, max(meter?.readingDecimals ?: 0, 0)) } ?: "") }
    var note by remember { mutableStateOf(editing?.second?.note ?: "") }
    var error by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = SurfaceCol,
        title = { Mono(if (editing != null) "Editar lectura" else "Nueva lectura", color = Accent, size = 16, bold = true) },
        text = {
            Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                if (editing == null) {
                    Mono("Medidor", color = Muted, size = 11)
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        for (m in active) Chip(m.name, m.id == meter?.id) {
                            meterId = m.id
                            registerId = Store.defaultRegister(m)?.id ?: -1L
                            value = ""; error = null
                        }
                    }
                    if ((meter?.registers?.count { it.enabled } ?: 0) > 1) {
                        Mono("Registro", color = Muted, size = 11)
                        Row(Modifier.horizontalScroll(rememberScrollState())) {
                            for (r in meter?.registers?.filter { it.enabled } ?: emptyList()) Chip(r.name, r.id == register?.id) {
                                registerId = r.id; value = ""; error = null
                            }
                        }
                    }
                    OutlinedTextField(value = date, onValueChange = { date = it; error = null }, label = { Text(tr("Fecha (AAAA-MM-DD)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    Spacer(Modifier.height(6.dp))
                } else {
                    Mono("${meter?.name ?: ""} · ${register?.name ?: ""} · ${fmtDateEs(parseDateLoose(editing.second.date) ?: LocalDate.now())}", color = Muted, size = 11, modifier = Modifier.padding(bottom = 6.dp))
                }
                OutlinedTextField(value = value, onValueChange = { value = it; error = null }, label = { Text(tr(if (meter?.kind == "water") "Valor (m³)" else "Valor (kWh)")) }, singleLine = true, keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(value = note, onValueChange = { note = it }, label = { Text(tr("Nota (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val d = parseDateLoose(date)
                val v = value.trim().replace(',', '.').replace(" ", "").toDoubleOrNull()
                if (meter == null || register == null) { error = "Selecciona medidor y registro"; return@TextButton }
                if (d == null) { error = "Fecha inválida (usa AAAA-MM-DD)"; return@TextButton }
                if (d.isAfter(LocalDate.now().plusDays(1))) { error = "La fecha está en el futuro"; return@TextButton }
                if (v == null || v < 0) { error = "Valor inválido"; return@TextButton }
                val existed = register.readings.any { it.date == d.toString() }
                Store.upsertReading(
                    data, register, d.toString(), v, if (editing != null) "manual" else "manual",
                    if (editing != null) editing.second.ocrValue else null,
                    note.trim().ifEmpty { null },
                )
                onSaved(if (existed) "Lectura actualizada" else "Lectura guardada")
            }) { Mono("Guardar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

// ------------------------------------------------------------------ Fotos + OCR

@Composable
fun PhotoScreen(data: AppData, meter: Meter?, onSelectMeter: (Long) -> Unit, onReload: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()

    // Batch state: idle -> review (AI reads serial/meter + reading; human confirms on one screen).
    var batch by remember { mutableStateOf<List<Uri>>(emptyList()) }
    var stage by remember { mutableStateOf("idle") }
    var index by remember { mutableIntStateOf(0) }
    var rotations by remember { mutableStateOf<Map<Int, Int>>(emptyMap()) }
    var photoTaken by remember { mutableStateOf<Map<Int, String>>(emptyMap()) }
    var duplicates by remember { mutableStateOf<Map<Int, DuplicatePhoto>>(emptyMap()) }
    var aiResults by remember { mutableStateOf<Map<Int, GeminiAnalysis>>(emptyMap()) }
    var aiSources by remember { mutableStateOf<Map<Int, String>>(emptyMap()) }
    var aiStamps by remember { mutableStateOf<Map<Int, Int>>(emptyMap()) }
    var aiErrors by remember { mutableStateOf<Map<Int, String>>(emptyMap()) }
    var aiLoadingIndex by remember { mutableStateOf<Int?>(null) }
    var aiRefresh by remember { mutableIntStateOf(0) }
    var savedCount by remember { mutableIntStateOf(0) }
    var skippedCount by remember { mutableIntStateOf(0) }
    var metersVersion by remember { mutableIntStateOf(0) }
    var notice by remember { mutableStateOf<String?>(null) }
    var cameraUri by remember { mutableStateOf<Uri?>(null) }
    val active = remember(metersVersion, data.meters) { data.meters.filter { !it.archived } }
    val currentUri = batch.getOrNull(index)

    fun startBatch(uris: List<Uri>) {
        if (uris.isEmpty()) return
        batch = uris.take(100)
        stage = "review"
        index = 0
        rotations = emptyMap()
        photoTaken = emptyMap()
        duplicates = emptyMap()
        aiResults = emptyMap()
        aiSources = emptyMap()
        aiStamps = emptyMap()
        aiErrors = emptyMap()
        aiLoadingIndex = null
        aiRefresh = 0
        savedCount = 0
        skippedCount = 0
        notice = null
    }

    val cameraLauncher = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        if (ok) {
            val uri = cameraUri
            if (uri != null) startBatch(listOf(uri))
        }
    }
    val galleryLauncher = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(50)) { uris ->
        if (uris.isNotEmpty()) startBatch(uris)
    }

    // EXIF date + duplicate check + AI (Gemini) analysis when a photo opens (or after rotating/retrying).
    // AI is the only photo meter reader on this branch. If the photo was already registered, we show
    // the duplicate banner and wait for the user (skip, or press Analyze to continue).
    LaunchedEffect(stage, index, currentUri, aiRefresh) {
        val uri = currentUri ?: return@LaunchedEffect
        if (stage == "idle") return@LaunchedEffect
        val idx = index
        if (!photoTaken.containsKey(idx)) {
            val taken = withContext(Dispatchers.IO) {
                try { photoTakenDateTime(ctx, uri) } catch (_: Exception) { null }
            }
            photoTaken = photoTaken + (idx to (taken ?: ""))
        }
        if (!duplicates.containsKey(idx)) {
            val photosSnap = data.photos.toList()
            val metersSnap = data.meters.toList()
            val dup = withContext(Dispatchers.IO) {
                try { findDuplicatePhoto(ctx, photosSnap, metersSnap, uri) } catch (_: Exception) { null }
            }
            if (dup != null) duplicates = duplicates + (idx to dup) else duplicates = duplicates - idx
            if (dup != null && aiRefresh == 0) {
                aiLoadingIndex = null
                return@LaunchedEffect
            }
        } else if (aiRefresh == 0) {
            aiLoadingIndex = null
            return@LaunchedEffect
        }
        if (!isAiConfigured(ctx)) {
            aiLoadingIndex = null
            aiErrors = aiErrors + (idx to "Configura tu clave de Gemini o de OpenRouter en Ajustes → Análisis con IA.")
            return@LaunchedEffect
        }
        aiLoadingIndex = idx
        aiErrors = aiErrors - idx
        val rot = rotations[idx] ?: 0
        try {
            val result = withContext(Dispatchers.IO) {
                analyzePhotoWithAi(ctx, uri, rot)
            }
            val nextStamp = (aiStamps.values.maxOrNull() ?: 0) + 1
            aiResults = aiResults + (idx to result.analysis)
            aiSources = aiSources + (idx to "${result.providerLabel} · ${result.model}")
            aiStamps = aiStamps + (idx to nextStamp)
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            aiErrors = aiErrors + (idx to (e.message ?: "error"))
        } finally {
            if (aiLoadingIndex == idx) aiLoadingIndex = null
        }
    }

    fun cancelBatch() {
        val done = savedCount
        val skipped = skippedCount
        batch = emptyList()
        stage = "idle"
        index = 0
        rotations = emptyMap()
        photoTaken = emptyMap()
        duplicates = emptyMap()
        aiResults = emptyMap()
        aiSources = emptyMap()
        aiStamps = emptyMap()
        aiErrors = emptyMap()
        aiLoadingIndex = null
        savedCount = 0
        skippedCount = 0
        notice = if (done > 0) "Lote detenido: $done lectura(s) guardadas, $skipped omitida(s); el resto se canceló." else "Lote cancelado; no se guardó ninguna lectura."
        if (done > 0) onReload()
    }

    fun saveCurrent(m: Meter, r: Register, d: LocalDate, v: Double, note: String, topValue: Double?, topDigits: String?): String? {
        val uri = currentUri ?: return "No hay foto en este paso"
        return try {
            val takenAt = photoTaken[index]?.takeIf { it.isNotBlank() }
            val photo = Store.savePhoto(ctx, data, uri, topValue, topDigits, takenAt)
            val reading = Store.upsertReading(data, r, d.toString(), v, "photo", topValue, note.trim().ifEmpty { null }, photo.id)
            photo.meterId = m.id
            photo.registerId = r.id
            photo.readingDate = d.toString()
            if (photo.ocrText == null && !topDigits.isNullOrBlank()) photo.ocrText = topDigits.take(400)
            reading.photoId = photo.id
            Store.purgeExpired(ctx, data)
            Store.save(ctx, data)
            savedCount += 1
            if (index + 1 < batch.size) {
                aiRefresh = 0
                index += 1
                null
            } else {
                val total = batch.size
                val saved = savedCount
                val skipped = skippedCount
                batch = emptyList()
                stage = "idle"
                index = 0
                rotations = emptyMap()
                photoTaken = emptyMap()
                duplicates = emptyMap()
                aiResults = emptyMap()
                aiSources = emptyMap()
                aiStamps = emptyMap()
                aiErrors = emptyMap()
                aiLoadingIndex = null
                savedCount = 0
                skippedCount = 0
                notice = "Lote completado: $saved/$total lectura(s) guardadas, $skipped omitida(s)."
                onReload()
                Toast.makeText(ctx, "Lote completado: $saved guardadas, $skipped omitidas", Toast.LENGTH_SHORT).show()
                null
            }
        } catch (e: Exception) {
            "No se pudo guardar la foto: ${e.message ?: "error"}"
        }
    }

    fun skipCurrent() {
        val idx = index
        skippedCount += 1
        if (idx + 1 < batch.size) {
            aiRefresh = 0
            index = idx + 1
        } else {
            val total = batch.size
            val saved = savedCount
            val skipped = skippedCount
            batch = emptyList()
            stage = "idle"
            index = 0
            rotations = emptyMap()
            photoTaken = emptyMap()
            duplicates = emptyMap()
            aiResults = emptyMap()
            aiSources = emptyMap()
            aiStamps = emptyMap()
            aiErrors = emptyMap()
            aiLoadingIndex = null
            savedCount = 0
            skippedCount = 0
            notice = "Lote completado: $saved/$total lectura(s) guardadas, $skipped omitida(s)."
            if (saved > 0) onReload()
            Toast.makeText(ctx, "Lote completado: $saved guardadas, $skipped omitidas", Toast.LENGTH_SHORT).show()
        }
    }

    val aiConfigured = isAiConfigured(ctx)
    val aiDefaultSource = aiRouteLabel(ctx)
    Column(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        if (notice != null) Panel("Aviso") { Mono(notice ?: "", color = Green, size = 12) }
        if (stage == "idle") {
            Panel("Fotos · solo IA (Gemini / OpenRouter)") {
                Mono("Esta rama lee las fotos de medidores únicamente con IA (Gemini u OpenRouter gratis). No se usa OCR local (ni ML Kit ni Tesseract).", color = Fg, size = 12)
                Spacer(Modifier.height(8.dp))
                Row(Modifier.fillMaxWidth()) {
                    Button(onClick = {
                        val uri = createCameraUri(ctx); cameraUri = uri; cameraLauncher.launch(uri)
                    }, modifier = Modifier.weight(1f).padding(end = 5.dp), colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) { Mono("◉ Tomar foto", color = Bg, size = 12, bold = true) }
                    Button(onClick = { galleryLauncher.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, modifier = Modifier.weight(1.4f).padding(start = 5.dp), colors = ButtonDefaults.buttonColors(containerColor = Surface2, contentColor = Fg)) { Mono("🖼 Elegir fotos (lote)", color = Fg, size = 12, bold = true) }
                }
                Mono("Configura en Ajustes → Análisis con IA tu clave de Gemini, de OpenRouter gratis, o ambas con respaldo automático. Cada foto se envía automáticamente a la IA configurada para leer serie/medidor, lectura y código de registro; tú revisas y confirmas antes de guardar.", color = Muted, size = 11, modifier = Modifier.padding(top = 8.dp))
                Mono("Nada se guarda sin tu confirmación. Las fotos confirmadas se guardan como auditoría 90 días y no se incluyen en el paquete .letocons.zip.", color = Muted, size = 11, modifier = Modifier.padding(top = 4.dp))
            }
            Panel("Fotos recientes · ${data.photos.size}") {
                val recent = data.photos.sortedByDescending { it.importedAt }.take(10)
                if (recent.isEmpty()) Mono("Aún no hay fotos guardadas.", color = Muted, size = 12)
                for (p in recent) {
                    val m = p.meterId?.let { id -> data.meters.firstOrNull { it.id == id } }
                    Mono("● ${p.originalName.take(26)} · ${m?.name ?: "sin medidor"} · se purga ${p.purgeAfter.take(10)}" + (p.ocrCandidate?.let { " · IA ${fmtQty(it, 0)}" } ?: ""), color = Muted, size = 11, modifier = Modifier.padding(vertical = 2.dp))
                }
            }
        } else {
            val total = batch.size
            Panel("Lote · foto ${index + 1}/$total · solo IA") {
                Mono("● La IA lee la foto · medidor y lectura en un solo paso", color = Accent, size = 11, bold = true)
                Spacer(Modifier.height(4.dp))
                val dup = duplicates[index]
                if (dup != null) {
                    DuplicatePhotoBanner(dup, onSkip = { skipCurrent() })
                }
                val uri = currentUri
                if (uri != null) {
                    key(index) {
                        BatchReviewStep(
                            data = data,
                            active = active,
                            uri = uri,
                            index = index,
                            total = total,
                            rotation = rotations[index] ?: 0,
                            defaultMeterId = meter?.id,
                            photoTakenAt = photoTaken[index]?.takeIf { it.isNotBlank() },
                            onRotate = {
                                if (aiLoadingIndex != index) {
                                    val idx = index
                                    val nextRot = ((rotations[idx] ?: 0) + 90) % 360
                                    rotations = rotations + (idx to nextRot)
                                    aiResults = aiResults - idx
                                    aiSources = aiSources - idx
                                    aiErrors = aiErrors - idx
                                    aiRefresh += 1
                                }
                            },
                            onSave = { m, r, d, v, note, topValue, topDigits -> saveCurrent(m, r, d, v, note, topValue, topDigits) },
                            onCancel = { cancelBatch() },
                            onSkip = { skipCurrent() },
                            onMetersChanged = { metersVersion += 1 },
                            photoDuplicate = dup != null,
                            aiResult = aiResults[index],
                            aiStamp = aiStamps[index] ?: 0,
                            aiError = aiErrors[index],
                            aiLoading = aiLoadingIndex == index,
                            aiConfigured = aiConfigured,
                            aiSource = aiSources[index] ?: aiDefaultSource,
                            onAnalyzeAi = {
                                if (aiLoadingIndex != index) {
                                    aiErrors = aiErrors - index
                                    aiRefresh += 1
                                }
                            },
                        )
                    }
                }
            }
        }
    }
}

private data class PhotoFocus(val x: Float = 0.5f, val y: Float = 0.62f, val zoom: Float = 2f)


internal fun loadNormalizedBitmap(ctx: Context, uri: Uri): android.graphics.Bitmap? {
    val raw = try {
        ctx.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it) }
    } catch (_: Exception) { null } ?: return null
    val orientation = try {
        ctx.contentResolver.openInputStream(uri)?.use {
            ExifInterface(it).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        } ?: ExifInterface.ORIENTATION_NORMAL
    } catch (_: Exception) { ExifInterface.ORIENTATION_NORMAL }
    val m = android.graphics.Matrix()
    when (orientation) {
        ExifInterface.ORIENTATION_ROTATE_90 -> m.postRotate(90f)
        ExifInterface.ORIENTATION_ROTATE_180 -> m.postRotate(180f)
        ExifInterface.ORIENTATION_ROTATE_270 -> m.postRotate(270f)
        ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> m.postScale(-1f, 1f)
        ExifInterface.ORIENTATION_FLIP_VERTICAL -> m.postScale(1f, -1f)
        ExifInterface.ORIENTATION_TRANSPOSE -> { m.postRotate(90f); m.postScale(-1f, 1f) }
        ExifInterface.ORIENTATION_TRANSVERSE -> { m.postRotate(270f); m.postScale(-1f, 1f) }
        else -> return raw
    }
    return try {
        android.graphics.Bitmap.createBitmap(raw, 0, 0, raw.width, raw.height, m, true)
    } catch (_: Exception) { raw }
}

internal fun rotateBitmapClockwise(bmp: android.graphics.Bitmap, degrees: Int): android.graphics.Bitmap {
    val d = ((degrees % 360) + 360) % 360
    if (d == 0) return bmp
    val m = android.graphics.Matrix().apply { postRotate(d.toFloat()) }
    return try {
        android.graphics.Bitmap.createBitmap(bmp, 0, 0, bmp.width, bmp.height, m, true)
    } catch (_: Exception) { bmp }
}

@Composable
private fun PhotoPreview(
    uri: Uri,
    rotationDegrees: Int = 0,
    modifier: Modifier = Modifier,
    focus: PhotoFocus = PhotoFocus(0.5f, 0.5f, 1f),
) {
    val ctx = LocalContext.current
    var bmp by remember(uri, rotationDegrees) { mutableStateOf<ImageBitmap?>(null) }
    var boxSize by remember { mutableStateOf(IntSize.Zero) }
    var scale by remember(uri, rotationDegrees, focus) { mutableStateOf(focus.zoom.coerceIn(1f, 6f)) }
    var offset by remember(uri, rotationDegrees, focus) { mutableStateOf(Offset.Zero) }
    var centered by remember(uri, rotationDegrees, focus) { mutableStateOf(false) }

    LaunchedEffect(uri, rotationDegrees) {
        bmp = withContext(Dispatchers.IO) {
            try {
                val base = loadNormalizedBitmap(ctx, uri) ?: return@withContext null
                rotateBitmapClockwise(base, rotationDegrees).asImageBitmap()
            } catch (_: Exception) { null }
        }
    }

    fun fit(): Pair<Float, Float> {
        val b = bmp ?: return 0f to 0f
        if (boxSize.width <= 0 || boxSize.height <= 0) return 0f to 0f
        val fit = minOf(boxSize.width.toFloat() / b.width, boxSize.height.toFloat() / b.height)
        return b.width * fit to b.height * fit
    }
    fun clampOffset(o: Offset, s: Float): Offset {
        val (fw, fh) = fit()
        if (fw <= 0f || fh <= 0f) return Offset.Zero
        val maxX = maxOf(0f, (fw * s - boxSize.width) / 2f)
        val maxY = maxOf(0f, (fh * s - boxSize.height) / 2f)
        return Offset(o.x.coerceIn(-maxX, maxX), o.y.coerceIn(-maxY, maxY))
    }
    fun focusOffset(s: Float): Offset {
        val (fw, fh) = fit()
        val raw = Offset(-(focus.x - 0.5f) * fw * s, -(focus.y - 0.5f) * fh * s)
        return clampOffset(raw, s)
    }

    LaunchedEffect(bmp, boxSize, focus) {
        if (bmp != null && boxSize.width > 0 && !centered) {
            scale = focus.zoom.coerceIn(1f, 6f)
            offset = focusOffset(scale)
            centered = true
        }
    }

    Box(
        modifier = modifier.clip(RoundedCornerShape(8.dp)).background(Bg)
            .onSizeChanged { boxSize = it }
            .pointerInput(uri, rotationDegrees, boxSize, bmp) {
                detectTransformGestures { centroid, pan, gestureZoom, _ ->
                    val newScale = (scale * gestureZoom).coerceIn(1f, 6f)
                    val center = Offset(boxSize.width / 2f, boxSize.height / 2f)
                    val c = centroid - center
                    val zoomed = (offset - c) * (newScale / scale) + c + pan
                    scale = newScale
                    offset = clampOffset(zoomed, newScale)
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        val b = bmp
        if (b != null) {
            Image(
                bitmap = b, contentDescription = "Foto del medidor", contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize().graphicsLayer(
                    scaleX = scale, scaleY = scale, translationX = offset.x, translationY = offset.y,
                ),
            )
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                androidx.compose.material3.CircularProgressIndicator(color = Accent, modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Mono("Cargando vista previa…", color = Muted, size = 11)
            }
        }
    }
}

private fun displayNameOf(ctx: Context, uri: Uri): String {
    try {
        ctx.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val idx = c.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) {
                    val n = c.getString(idx)
                    if (!n.isNullOrBlank()) return n
                }
            }
        }
    } catch (_: Exception) {
    }
    return uri.lastPathSegment?.substringAfterLast('/')?.ifBlank { "foto.jpg" } ?: "foto.jpg"
}

private fun dateFromName(name: String): LocalDate? {
    val m = Regex("(20\\d{2})(\\d{2})(\\d{2})").find(name) ?: return null
    return try {
        LocalDate.of(m.groupValues[1].toInt(), m.groupValues[2].toInt(), m.groupValues[3].toInt())
    } catch (_: Exception) {
        null
    }
}

/** Parse an EXIF "yyyy:MM:dd HH:mm:ss" value into an ISO local datetime string. */
private fun parseExifDateTime(raw: String?): String? {
    val t = raw?.trim().orEmpty()
    val m = Regex("(\\d{4}):(\\d{2}):(\\d{2})[ T](\\d{2}):(\\d{2}):(\\d{2})").find(t) ?: return null
    return try {
        val d = LocalDate.of(m.groupValues[1].toInt(), m.groupValues[2].toInt(), m.groupValues[3].toInt())
        val time = java.time.LocalTime.of(m.groupValues[4].toInt(), m.groupValues[5].toInt(), m.groupValues[6].toInt())
        java.time.LocalDateTime.of(d, time).toString() + if (java.time.LocalDateTime.of(d, time).second == 0 && java.time.LocalDateTime.of(d, time).toString().length == 16) ":00" else ""
    } catch (_: Exception) {
        null
    }
}

/** Read the date/time the photo was taken from EXIF (DateTimeOriginal → DateTimeDigitized → DateTime). */
private fun photoTakenDateTime(ctx: Context, uri: Uri): String? {
    try {
        ctx.contentResolver.openInputStream(uri)?.use { input ->
            val exif = ExifInterface(input)
            val raw = exif.getAttribute(ExifInterface.TAG_DATETIME_ORIGINAL)
                ?: exif.getAttribute(ExifInterface.TAG_DATETIME_DIGITIZED)
                ?: exif.getAttribute(ExifInterface.TAG_DATETIME)
            return parseExifDateTime(raw)
        }
    } catch (_: Exception) {
    }
    return null
}

private data class DuplicatePhoto(
    val originalName: String,
    val importedAt: String,
    val meterName: String?,
    val readingDate: String?,
    val readingValue: Double?,
)

private fun findDuplicatePhoto(ctx: Context, photos: List<PhotoAsset>, meters: List<Meter>, uri: Uri): DuplicatePhoto? {
    val sha = Store.uriSha256(ctx, uri) ?: return null
    val p = photos.firstOrNull { it.sha256 == sha } ?: return null
    val meter = p.meterId?.let { id -> meters.firstOrNull { it.id == id } }
    val allRegs = meters.flatMap { it.registers }
    val reg = p.registerId?.let { rid -> allRegs.firstOrNull { it.id == rid } }
    val reading = reg?.readings?.firstOrNull { it.date == p.readingDate }
        ?: allRegs.flatMap { it.readings }.firstOrNull { it.photoId == p.id }
    return DuplicatePhoto(
        originalName = p.originalName,
        importedAt = p.importedAt.take(10),
        meterName = meter?.name,
        readingDate = reading?.date ?: p.readingDate,
        readingValue = reading?.value ?: p.ocrCandidate,
    )
}

@Composable
private fun DuplicatePhotoBanner(dup: DuplicatePhoto, onSkip: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(bottom = 8.dp).clip(RoundedCornerShape(8.dp))
            .background(Yellow.copy(alpha = 0.12f)).border(1.dp, Yellow, RoundedCornerShape(8.dp)).padding(10.dp)
    ) {
        Mono("⚠ Esta foto ya fue analizada y registrada", color = Yellow, size = 13, bold = true)
        val parts = ArrayList<String>()
        dup.meterName?.let { parts.add("Medidor: $it") }
        dup.readingDate?.let { parts.add("Fecha: $it") }
        dup.readingValue?.let { parts.add("Lectura: ${fmtQty(it, 3)}") }
        if (dup.importedAt.isNotBlank()) parts.add("Guardada: ${dup.importedAt}")
        if (parts.isNotEmpty()) Mono(parts.joinToString(" · "), color = Fg, size = 11, modifier = Modifier.padding(top = 2.dp))
        Spacer(Modifier.height(6.dp))
        Button(
            onClick = onSkip,
            colors = ButtonDefaults.buttonColors(containerColor = Yellow, contentColor = Bg),
        ) { Mono("Saltar esta foto", color = Bg, size = 12, bold = true) }
    }
}

@Composable
private fun AiAssistPanel(
    aiResult: GeminiAnalysis?,
    aiError: String?,
    aiLoading: Boolean,
    aiConfigured: Boolean,
    aiSource: String,
    onAnalyze: () -> Unit,
) {
    Panel("Asistente IA") {
        Mono("Proveedor: $aiSource", color = Muted, size = 11)
        Spacer(Modifier.height(4.dp))
        if (aiLoading) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 6.dp)) {
                androidx.compose.material3.CircularProgressIndicator(color = Accent, modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Mono("Analizando la foto con IA…", color = Fg, size = 12)
            }
        } else {
            OutlinedButton(onClick = onAnalyze, modifier = Modifier.fillMaxWidth()) {
                Mono(
                    when {
                        aiResult != null -> "Analizar de nuevo con IA (Gemini)"
                        aiError != null -> "Reintentar con IA (Gemini)"
                        else -> "Analizar con IA (Gemini)"
                    },
                    color = Accent, size = 12, bold = true,
                )
            }
        }
        if (!aiConfigured) {
            Mono("Sin clave de IA: configúrala en Ajustes → Análisis con IA.", color = Yellow, size = 11, modifier = Modifier.padding(top = 4.dp))
        }
        Mono("La foto se envía automáticamente a la IA configurada (Gemini u OpenRouter gratis) al abrirla o girarla para leer serie/medidor, lectura y código de registro. Revisa la sugerencia; nunca se guarda automáticamente.", color = Muted, size = 10, modifier = Modifier.padding(top = 4.dp))
        if (aiError != null) {
            Mono("✖ $aiError", color = Red, size = 11, modifier = Modifier.padding(top = 4.dp))
        }
        if (aiResult != null) {
            Spacer(Modifier.height(4.dp))
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp)).background(SurfaceCol)
                    .border(1.dp, Green, RoundedCornerShape(6.dp)).padding(8.dp)
            ) {
                Mono("Sugerencia IA · confianza: ${aiResult.confidence.ifBlank { "—" }}", color = Green, size = 12, bold = true)
                if (aiResult.serial.isNotBlank()) Mono("Serie: ${aiResult.serial}", color = Fg, size = 12, modifier = Modifier.padding(top = 2.dp))
                if (aiResult.reading.isNotBlank()) Mono("Lectura: ${aiResult.reading}", color = Fg, size = 12, modifier = Modifier.padding(top = 2.dp))
                if (aiResult.registerCode.isNotBlank() || aiResult.registerRole.isNotBlank()) {
                    val roleLabel = when (aiResult.registerRole) {
                        "export" -> "Exportación"
                        "consumption" -> "Consumo"
                        else -> aiResult.registerRole
                    }
                    Mono("Código de registro: ${aiResult.registerCode} → $roleLabel", color = Fg, size = 12, modifier = Modifier.padding(top = 2.dp))
                }
                if (aiResult.meterKind.isNotBlank() || aiResult.meterType.isNotBlank()) {
                    Mono("Tipo: ${aiResult.meterKind} ${aiResult.meterType}".trim(), color = Muted, size = 11, modifier = Modifier.padding(top = 2.dp))
                }
                if (aiResult.explanation.isNotBlank()) Mono(aiResult.explanation, color = Muted, size = 11, modifier = Modifier.padding(top = 2.dp))
                Spacer(Modifier.height(2.dp))
                Mono("Si Gemini detectó serie/medidor, lectura o código de registro, se aplicaron automáticamente a los campos editables; revisa y corrige antes de guardar.", color = Muted, size = 10)
            }
        }
    }
}

@Composable
private fun BatchReviewStep(
    data: AppData,
    active: List<Meter>,
    uri: Uri,
    index: Int,
    total: Int,
    rotation: Int,
    defaultMeterId: Long?,
    photoTakenAt: String? = null,
    onRotate: (() -> Unit)? = null,
    onSave: (Meter, Register, LocalDate, Double, String, Double?, String?) -> String?,
    onCancel: () -> Unit,
    onSkip: () -> Unit,
    onMetersChanged: () -> Unit = {},
    photoDuplicate: Boolean = false,
    aiResult: GeminiAnalysis? = null,
    aiStamp: Int = 0,
    aiError: String? = null,
    aiLoading: Boolean = false,
    aiConfigured: Boolean = true,
    aiSource: String = "",
    onAnalyzeAi: (() -> Unit)? = null,
) {
    val ctx = LocalContext.current
    val today = LocalDate.now()
    val initialName = remember(uri) { displayNameOf(ctx, uri) }
    val fallbackId = active.firstOrNull { it.id == defaultMeterId }?.id ?: active.firstOrNull()?.id ?: -1L

    val aiSerial = aiResult?.serial?.trim().orEmpty()
    val serialRes = remember(aiSerial, active) { matchSerialText(aiSerial, active) }
    var chosenManually by remember(index) { mutableStateOf(false) }
    var meterId by remember(index) { mutableStateOf(fallbackId) }

    fun aiRole(): String {
        val ai = aiResult ?: return ""
        return ai.registerRole.ifBlank { bidirRegisterRole(ai.registerCode) ?: "" }
    }

    fun registerFor(m: Meter?): Long {
        if (m == null) return -1L
        val role = aiRole()
        if (m.meterType == "bidirectional" && role.isNotBlank()) {
            m.registers.firstOrNull { it.enabled && it.role == role }?.let { return it.id }
        }
        return Store.defaultRegister(m)?.id ?: -1L
    }

    var registerId by remember(index) { mutableStateOf(registerFor(active.firstOrNull { it.id == meterId })) }
    val formMeter = active.firstOrNull { it.id == meterId } ?: active.firstOrNull { it.id == fallbackId }
    val formReg = formMeter?.registers?.firstOrNull { it.id == registerId } ?: formMeter?.let { Store.defaultRegister(it) }
    val meterConfirmedForPhoto = chosenManually || run {
        if (aiLoading || aiResult == null) return@run false
        val selectedId = formMeter?.id ?: return@run false
        serialRes.confidentMeterId == selectedId || serialRes.guesses.any { it.meterId == selectedId && it.score >= 96 }
    }
    val exifDate = photoTakenAt?.substringBefore('T')?.let { parseDateLoose(it) }
    var date by remember(index) { mutableStateOf((exifDate ?: dateFromName(initialName) ?: today).toString()) }
    var dateEdited by remember(index) { mutableStateOf(false) }
    // EXIF is read asynchronously after the first composition; apply it as soon as it arrives
    // unless the user already changed the date field manually.
    LaunchedEffect(exifDate, index) {
        if (!dateEdited && exifDate != null) {
            date = exifDate.toString()
        }
    }
    val existingReading = if (formReg != null) {
        val d = parseDateLoose(date)?.toString()
        if (d != null) formReg.readings.firstOrNull { it.date == d } else null
    } else null
    var value by remember(index) { mutableStateOf("") }
    var note by remember(index) { mutableStateOf("") }
    var error by remember(index) { mutableStateOf<String?>(null) }
    var showNewMeter by remember(index) { mutableStateOf(false) }

    // Gemini applies serial -> meter match, reading and register code automatically (still editable).
    LaunchedEffect(aiResult, aiStamp, index) {
        val ai = aiResult ?: return@LaunchedEffect
        val role = aiRole()
        val aiMatch = if (ai.serial.isNotBlank()) matchSerialText(ai.serial, active) else null
        val matchedId = aiMatch?.confidentMeterId
        val targetMeterId = matchedId ?: meterId
        if (matchedId != null && matchedId != meterId) {
            meterId = matchedId
            chosenManually = false
            val m = active.firstOrNull { it.id == matchedId }
            registerId = registerFor(m)
            value = ""
            error = null
        }
        if (ai.reading.isNotBlank()) {
            normalizeAiReading(ai.reading)?.let { v ->
                value = v
                error = null
            }
        }
        if (role.isNotBlank()) {
            val m = active.firstOrNull { it.id == targetMeterId }
            if (m?.meterType == "bidirectional") {
                val r = m.registers.firstOrNull { it.enabled && it.role == role }
                if (r != null) registerId = r.id
            }
        }
    }

    val previewH = (LocalConfiguration.current.screenHeightDp * 0.34f).dp
    Column(Modifier.fillMaxWidth()) {
        Box(Modifier.fillMaxWidth().height(previewH)) {
            PhotoPreview(uri, rotation, Modifier.fillMaxSize(), PhotoFocus(0.5f, 0.58f, 1.35f))
            if (onRotate != null) {
                Box(
                    modifier = Modifier.align(Alignment.BottomEnd).padding(8.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(SurfaceCol.copy(alpha = 0.9f))
                        .border(1.dp, if (aiLoading) Muted else Accent, RoundedCornerShape(8.dp))
                        .clickable(enabled = !aiLoading) { onRotate() }
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                ) {
                    Mono(if (aiLoading) "…" else "⟳ 90°", color = if (aiLoading) Muted else Accent, size = 14, bold = true)
                }
            }
        }
        Spacer(Modifier.height(4.dp))
        val takenLabel = photoTakenAt?.substringBefore('T')?.let { " · fecha $it" } ?: ""
        Mono(
            "Foto ${index + 1}/$total" + takenLabel + (if (rotation != 0) " · rotada ${rotation}°" else "") +
                " · ${formMeter?.name ?: "sin medidor"} · ${formReg?.name ?: "sin registro"} · pellizca/arrastra para zoom",
            color = Muted, size = 11,
        )
        Spacer(Modifier.height(6.dp))
        if (existingReading != null && !photoDuplicate && meterConfirmedForPhoto) {
            Column(
                Modifier.fillMaxWidth().padding(bottom = 8.dp).clip(RoundedCornerShape(8.dp))
                    .background(Yellow.copy(alpha = 0.12f)).border(1.dp, Yellow, RoundedCornerShape(8.dp)).padding(10.dp)
            ) {
                Mono("⚠ Esta lectura ya fue importada/registrada", color = Yellow, size = 13, bold = true)
                val srcLabel = when (existingReading.source) { "photo" -> "foto"; "import" -> "importado"; else -> "manual" }
                val detail = "Medidor: ${formMeter?.name ?: "—"} · Registro: ${formReg?.name ?: "—"} · Fecha: ${existingReading.date} · Valor actual: ${fmtQty(existingReading.value, max(formMeter?.readingDecimals ?: 0, 0))} · Fuente: $srcLabel"
                Mono(detail, color = Fg, size = 11, modifier = Modifier.padding(top = 2.dp))
                Mono("Si guardas esta foto se actualizará esa lectura. Puedes omitir la foto para conservarla.", color = Muted, size = 10, modifier = Modifier.padding(top = 2.dp))
                Spacer(Modifier.height(6.dp))
                Button(
                    onClick = onSkip,
                    colors = ButtonDefaults.buttonColors(containerColor = Yellow, contentColor = Bg),
                ) { Mono("Saltar esta foto", color = Bg, size = 12, bold = true) }
            }
        }
        AiAssistPanel(aiResult, aiError, aiLoading, aiConfigured, aiSource) { onAnalyzeAi?.invoke() }
        Spacer(Modifier.height(4.dp))

        // ---------- Meter / serial section (from Gemini)
        Mono("Medidor y serie (IA)", color = Accent, size = 13, bold = true)
        val top = serialRes.guesses.firstOrNull()
        val confidentMeter = serialRes.confidentMeterId?.let { id -> active.firstOrNull { it.id == id } }
        when {
            aiResult == null -> Mono(if (aiLoading) "Esperando la lectura de Gemini…" else "Sin análisis de IA todavía. Configura la clave o pulsa Analizar con IA.", color = Muted, size = 12, modifier = Modifier.padding(top = 2.dp))
            aiSerial.isBlank() -> Mono("⚠ Gemini no detectó la serie. Elige el medidor mirando la foto o crea uno nuevo.", color = Yellow, size = 12, bold = true, modifier = Modifier.padding(top = 2.dp))
            top == null -> Mono("⚠ La serie de Gemini (${aiSerial}) no coincide con ningún medidor. Elige el medidor o crea uno nuevo.", color = Yellow, size = 12, bold = true, modifier = Modifier.padding(top = 2.dp))
            serialRes.confidentMeterId != null -> Mono("✓ $aiSerial → ${confidentMeter?.name ?: "?"} · ${top.kind.label} (${top.score})", color = Green, size = 12, bold = true, modifier = Modifier.padding(top = 2.dp))
            serialRes.ambiguous -> Mono("⚠ Serie ambigua: $aiSerial coincide con varios medidores. Elige mirando la foto.", color = Yellow, size = 12, bold = true, modifier = Modifier.padding(top = 2.dp))
            else -> Mono("⚠ $aiSerial no coincide con exactitud con ninguna serie (${top.kind.label}, ${top.score}). Elige mirando la foto.", color = Yellow, size = 12, bold = true, modifier = Modifier.padding(top = 2.dp))
        }
        for (g in serialRes.guesses.take(4)) {
            val tied = g.score == top?.score
            val color = if (g.score >= 96 && tied && serialRes.ambiguous) Yellow else if (g.score >= 96) Green else Muted
            val mark = if (g.score >= 96 && tied && serialRes.ambiguous) "⚠" else if (g.score >= 96) "✓" else "~"
            val nm = active.firstOrNull { it.id == g.meterId }?.name ?: "?"
            Mono("$mark ${g.matchedText} → $nm · ${g.kind.label} (${g.score})", color = color, size = 11, modifier = Modifier.padding(top = 2.dp))
        }
        Spacer(Modifier.height(6.dp))
        Mono("Medidor asignado", color = Muted, size = 11)
        Row(Modifier.horizontalScroll(rememberScrollState())) {
            for (m in active) Chip("${m.name} (${m.serial ?: "sin serie"})", m.id == formMeter?.id) {
                if (m.id != meterId) {
                    meterId = m.id
                    chosenManually = true
                    registerId = registerFor(m)
                    value = ""
                    error = null
                }
            }
        }
        val hint = when {
            confidentMeter != null && formMeter?.id == confidentMeter.id -> "✓ Medidor emparejado por IA. Puedes cambiarlo si no corresponde."
            confidentMeter != null -> "Elegido manualmente (la IA apuntaba a ${confidentMeter.name})."
            else -> "⚠ Sin coincidencia segura: elige el medidor o crea uno nuevo con la serie detectada."
        }
        Mono(hint, color = if (confidentMeter != null && formMeter?.id == confidentMeter.id) Green else Yellow, size = 11, modifier = Modifier.padding(top = 4.dp))
        Spacer(Modifier.height(4.dp))
        OutlinedButton(onClick = { showNewMeter = true }, modifier = Modifier.fillMaxWidth()) {
            Mono("＋ Crear medidor nuevo con esta serie", color = Fg, size = 12, bold = true)
        }

        // ---------- Reading section (from Gemini)
        Spacer(Modifier.height(10.dp))
        Mono("Lectura (IA)", color = Accent, size = 13, bold = true)
        val aiCode = aiResult?.registerCode?.trim().orEmpty()
        val aiRoleRaw = aiResult?.registerRole?.trim().orEmpty()
        if (aiCode.isNotBlank() || aiRoleRaw.isNotBlank()) {
            val roleLabel = when (aiRoleRaw) {
                "export" -> "Exportación"
                "consumption" -> "Consumo"
                else -> aiRoleRaw.ifBlank { "desconocido" }
            }
            Mono("Código de registro detectado por IA: ${aiCode.ifBlank { "—" }} → $roleLabel", color = Green, size = 11, modifier = Modifier.padding(top = 4.dp))
        }
        if ((formMeter?.registers?.count { it.enabled } ?: 0) > 1) {
            Spacer(Modifier.height(4.dp))
            Mono("Registro", color = Muted, size = 11)
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                for (r in formMeter?.registers?.filter { it.enabled } ?: emptyList()) Chip(r.name, r.id == formReg?.id) {
                    registerId = r.id
                    value = ""
                    error = null
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        OutlinedTextField(value = date, onValueChange = { date = it; dateEdited = true; error = null }, label = { Text(tr("Fecha (AAAA-MM-DD)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Spacer(Modifier.height(6.dp))
        OutlinedTextField(
            value = value,
            onValueChange = { value = it; error = null },
            label = { Text(tr(if (formMeter?.kind == "water") "Valor (m³)" else "Valor (kWh)")) },
            singleLine = true,
            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Decimal),
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.height(6.dp))
        OutlinedTextField(value = note, onValueChange = { note = it }, label = { Text(tr("Nota (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
        if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
        Spacer(Modifier.height(10.dp))
        Row(Modifier.fillMaxWidth()) {
            OutlinedButton(onClick = onSkip, modifier = Modifier.weight(1f).padding(end = 5.dp)) {
                Mono("Omitir foto", color = Yellow, size = 12, bold = true)
            }
            OutlinedButton(onClick = onCancel, modifier = Modifier.weight(1f).padding(start = 5.dp)) {
                Mono("Cancelar lote", color = Muted, size = 12)
            }
        }
        Spacer(Modifier.height(6.dp))
        Button(
            onClick = {
                val m = formMeter
                val r = formReg
                val d = parseDateLoose(date)
                val v = value.trim().replace(',', '.').toDoubleOrNull()
                if (m == null || r == null) { error = "Selecciona medidor y registro"; return@Button }
                if (d == null) { error = "Fecha inválida (usa AAAA-MM-DD)"; return@Button }
                if (d.isAfter(LocalDate.now().plusDays(1))) { error = "La fecha está en el futuro"; return@Button }
                if (v == null || v < 0) { error = "Valor inválido: revisa la lectura en la foto"; return@Button }
                val aiDigits = normalizeAiReading(aiResult?.reading ?: "")
                val aiValue = aiDigits?.toDoubleOrNull()
                val err = onSave(m, r, d, v, note, aiValue, aiDigits)
                if (err != null) error = err
            },
            modifier = Modifier.fillMaxWidth(),
            colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg),
        ) {
            Mono(if (index + 1 < total) "Guardar y siguiente →" else "Guardar última ✓", color = Bg, size = 13, bold = true)
        }
    }
    if (showNewMeter) {
        AddMeterFromBatchDialog(
            data = data,
            ocrText = aiSerial.ifBlank { aiResult?.explanation?.take(120).orEmpty() },
            onDismiss = { showNewMeter = false },
            onCreated = { mid ->
                showNewMeter = false
                val newM = data.meters.firstOrNull { it.id == mid }
                meterId = mid
                chosenManually = true
                registerId = newM?.let { Store.defaultRegister(it)?.id } ?: -1L
                error = null
                onMetersChanged()
            },
        )
    }
}

@Composable
private fun AddMeterFromBatchDialog(
    data: AppData,
    ocrText: String,
    onDismiss: () -> Unit,
    onCreated: (Long) -> Unit,
) {
    val ctx = LocalContext.current
    val suggestion = remember(ocrText) { suggestSerialFromText(ocrText).firstOrNull() ?: "" }
    var name by remember { mutableStateOf(suggestion) }
    var serial by remember { mutableStateOf(suggestion) }
    var kind by remember { mutableStateOf("electricity") }
    var meterType by remember { mutableStateOf("digital") }
    var decimals by remember { mutableStateOf("0") }
    var group by remember { mutableStateOf(UNGROUPED) }
    var notes by remember { mutableStateOf("Creado desde lote de fotos") }
    var error by remember { mutableStateOf<String?>(null) }
    val groupChoices = meterGroupOptions(data, kind)
    LaunchedEffect(kind) {
        if (groupChoices.none { it.equals(group, ignoreCase = true) }) group = UNGROUPED
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = SurfaceCol,
        title = { Mono("Nuevo medidor desde la foto", color = Accent, size = 16, bold = true) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Mono("Serie detectada por OCR (revísala; el prefijo CFE es opcional):", color = Muted, size = 11)
                Mono(suggestion.ifBlank { "(sin sugerencia; escribe la serie)" }, color = Accent, size = 12, bold = true, modifier = Modifier.padding(bottom = 6.dp))
                OutlinedTextField(value = name, onValueChange = { name = it; error = null }, label = { Text(tr("Nombre")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                Mono("Tipo", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    Chip("Electricidad", kind == "electricity") {
                        if (kind != "electricity") { kind = "electricity"; group = UNGROUPED }
                        if (meterType == "mechanical") meterType = "digital"
                        if (decimals == "3") decimals = "0"
                    }
                    Chip("Agua", kind == "water") {
                        if (kind != "water") { kind = "water"; group = UNGROUPED }
                        if (meterType == "digital" || meterType == "bidirectional") meterType = "mechanical"
                        if (decimals == "0") decimals = "3"
                    }
                }
                OutlinedTextField(value = serial, onValueChange = { serial = it; error = null }, label = { Text(tr("Serie (con o sin CFE)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                Mono("Tipo de medidor", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (t in listOf("digital", "bidirectional", "analog", "mechanical")) {
                        Chip(t, meterType == t) { meterType = t }
                    }
                }
                Mono("Decimales", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (dc in listOf("0", "1", "2", "3")) Chip(dc, decimals == dc) { decimals = dc }
                }
                Mono("Grupo / ubicación", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (g in groupChoices) Chip(g, group.equals(g, ignoreCase = true)) { group = g }
                }
                OutlinedTextField(value = notes, onValueChange = { notes = it }, label = { Text(tr("Notas (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                if (name.trim().isEmpty()) { error = "El nombre es obligatorio"; return@TextButton }
                if (serial.trim().isEmpty()) { error = "Escribe la serie para reconocerlo en próximas fotos"; return@TextButton }
                try {
                    val m = Store.addMeter(
                        data = data,
                        name = name.trim(),
                        kind = kind,
                        serial = serial.trim(),
                        location = if (group.equals(UNGROUPED, ignoreCase = true)) null else group,
                        meterType = meterType,
                        readingDecimals = decimals.toIntOrNull() ?: 0,
                        notes = notes.trim().ifEmpty { null },
                    )
                    Store.save(ctx, data)
                    onCreated(m.id)
                } catch (e: Exception) {
                    error = "No se pudo crear el medidor: ${e.message ?: "error"}"
                }
            }) { Mono("Crear y asignar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

@Composable
private fun AiDocLink(label: String, url: String) {
    val uriHandler = LocalUriHandler.current
    Column(Modifier.padding(top = 4.dp)) {
        Mono(label, color = Muted, size = 10)
        Text(
            text = url,
            color = Accent,
            fontSize = 12.sp,
            fontWeight = FontWeight.Bold,
            textDecoration = TextDecoration.Underline,
            modifier = Modifier
                .clickable { uriHandler.openUri(url) }
                .padding(vertical = 2.dp),
        )
    }
}

@Composable
fun SettingsScreen(data: AppData, onReload: () -> Unit) {
    val ctx = LocalContext.current
    var message by remember { mutableStateOf<String?>(null) }
    var showAddMeter by remember { mutableStateOf(false) }
    var showAddTarget by remember { mutableStateOf(false) }
    var showSheet by remember { mutableStateOf(false) }
    var editingMeter by remember { mutableStateOf<Meter?>(null) }
    var deletingMeter by remember { mutableStateOf<Meter?>(null) }
    var showAddGroup by remember { mutableStateOf(false) }
    var groupKind by rememberSaveable { mutableStateOf("electricity") }
    var editingGroup by remember { mutableStateOf<Pair<String, String>?>(null) }
    var deletingGroup by remember { mutableStateOf<Pair<String, String>?>(null) }
    var aiProvider by remember { mutableStateOf(storedAiProvider(ctx)) }
    var geminiKeyInput by remember { mutableStateOf(storedGeminiKey(ctx)) }
    var geminiModelInput by remember { mutableStateOf(storedGeminiModel(ctx)) }
    var showGeminiKey by remember { mutableStateOf(false) }
    var openRouterKeyInput by remember { mutableStateOf(storedOpenRouterKey(ctx)) }
    var openRouterModelInput by remember { mutableStateOf(storedOpenRouterModel(ctx)) }
    var showOpenRouterKey by remember { mutableStateOf(false) }
    var fallbackOpenRouter by remember { mutableStateOf(storedOpenRouterFallback(ctx)) }
    var aiSettingsError by remember { mutableStateOf<String?>(null) }
    var syncUrlInput by remember { mutableStateOf(storedSyncUrl(ctx)) }
    var syncTokenInput by remember { mutableStateOf(storedSyncToken(ctx)) }
    var syncLinkInput by remember { mutableStateOf("") }
    var syncAuto by remember { mutableStateOf(storedSyncAuto(ctx)) }
    var syncBusy by remember { mutableStateOf(false) }
    var syncPanelMessage by remember { mutableStateOf(storedSyncLastStatus(ctx)) }
    var syncPanelTime by remember { mutableStateOf(storedSyncLastTime(ctx)) }
    var showBackupWipeConfirm by remember { mutableStateOf(false) }
    var backupWipeBusy by remember { mutableStateOf(false) }
    var backupWipeMessage by remember { mutableStateOf<String?>(null) }
    val syncScope = rememberCoroutineScope()
    val qrSyncScanner = rememberLauncherForActivityResult(ScanContract()) { result ->
        val text = result.contents
        if (!text.isNullOrBlank()) {
            val pair = parseSyncPairingLink(text)
            if (pair == null) {
                syncPanelMessage = "El QR no contiene un enlace de emparejamiento de letocons."
            } else {
                syncUrlInput = pair.first
                syncTokenInput = pair.second
                saveSyncSettings(ctx, pair.first, pair.second, syncAuto)
                syncPanelMessage = "QR leído: ${pair.first}"
            }
        }
    }

    val fullBackupLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) {
            backupWipeBusy = true
            backupWipeMessage = "Creando y verificando backup…"
            syncScope.launch {
                val res = withContext(Dispatchers.IO) {
                    runCatching {
                        val rep = FullBackup.writeAndVerify(ctx, data, uri)
                        FullBackup.wipeAll(ctx, data)
                        rep
                    }
                }
                backupWipeBusy = false
                if (res.isSuccess) {
                    val r = res.getOrThrow()
                    onReload()
                    val msg = "Backup verificado (${r.meters} medidores, ${r.readings} lecturas, ${r.photos} fotos). Todos los datos de este teléfono fueron borrados; vuelve a emparejar LAN si la usas."
                    backupWipeMessage = msg
                    message = msg
                } else {
                    val err = res.exceptionOrNull()?.message ?: "error"
                    val msg = "Backup NO verificado; no se borró nada: $err"
                    backupWipeMessage = msg
                    message = msg
                }
            }
        }
    }
    val exportZipLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) {
            try {
                ctx.contentResolver.openOutputStream(uri)?.use { Store.exportBundle(ctx, data, it) }
                message = "Paquete exportado: ${data.meters.size} medidores (sin fotos; las fotos de auditoría se quedan en este dispositivo). Compártelo con el escritorio (Ajustes → i)."
            } catch (e: Exception) { message = "Error al exportar: ${e.message}" }
        }
    }
    val exportCsvLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri ->
        if (uri != null) {
            try {
                ctx.contentResolver.openOutputStream(uri)?.use { it.write(Store.exportCsv(data).toByteArray(Charsets.UTF_8)) }
                message = "CSV exportado."
            } catch (e: Exception) { message = "Error al exportar CSV: ${e.message}" }
        }
    }
    val importCsvLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            try {
                val text = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes().toString(Charsets.UTF_8) } ?: ""
                val rep = csvImport(data, text)
                Store.save(ctx, data)
                Store.purgeExpired(ctx, data)
                onReload()
                val detail = if (rep.errors.isEmpty()) "" else " · " + rep.errors.take(2).joinToString(" | ")
                message = "CSV importado: ${rep.summary()}$detail"
            } catch (e: Exception) { message = "Error al importar CSV: ${e.message}" }
        }
    }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            try {
                val rep = ctx.contentResolver.openInputStream(uri)?.use { Store.importBundle(ctx, data, it, "paquete") } ?: throw IllegalStateException("No se pudo abrir el archivo")
                Store.purgeExpired(ctx, data)
                onReload()
                message = "Paquete importado: ${rep.summary()}"
            } catch (e: Exception) { message = "Error al importar: ${e.message}" }
        }
    }

    val currentLang = appLanguage
    Column(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)) {
        // Duplicated quick export shortcut at the very top of Settings.
        Button(
            onClick = {
                try { message = shareBundleViaLocalSend(ctx, data) }
                catch (e: Exception) { message = "Error al enviar por LocalSend: ${e.message}" }
            },
            modifier = Modifier.fillMaxWidth().padding(bottom = 10.dp),
            colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg),
        ) { Mono("Exportar y enviar por LocalSend", color = Bg, size = 12, bold = true) }
        if (message != null) Panel("Aviso") { Mono(message ?: "", color = Green, size = 12) }
        Panel("Sincronización LAN con el escritorio") {
            Mono(
                "Sincroniza sin LocalSend ni nube mientras letocons esté abierto en la computadora: ambos dispositivos deben estar en la misma red. El teléfono sube sus lecturas y descarga los cambios del escritorio (mismo formato .letocons.zip). En el escritorio: Ajustes → Sincronización LAN → copia el enlace o la URL y el token. HTTP sin TLS: úsalo solo en una red de confianza.",
                color = Muted, size = 11,
            )
            Spacer(Modifier.height(6.dp))
            OutlinedTextField(
                value = syncLinkInput,
                onValueChange = { syncLinkInput = it; syncPanelMessage = storedSyncLastStatus(ctx) },
                label = { Text(tr("Enlace de emparejamiento (letocons://connect?...)")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                Button(onClick = {
                    val opts = ScanOptions()
                        .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                        .setPrompt(tr("Escanea el QR de Ajustes → Sincronización LAN en letocons"))
                        .setBeepEnabled(false)
                        .setOrientationLocked(true)
                    qrSyncScanner.launch(opts)
                }, modifier = Modifier.padding(end = 6.dp), colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) {
                    Mono("Escanear QR", color = Bg, size = 11, bold = true)
                }
                OutlinedButton(onClick = {
                    val pair = parseSyncPairingLink(syncLinkInput)
                    if (pair == null) {
                        syncPanelMessage = "Enlace no válido. Pega el enlace letocons://connect?... copiado del escritorio."
                    } else {
                        syncUrlInput = pair.first
                        syncTokenInput = pair.second
                        val server = pair.first
                        val tok = pair.second
                        syncLinkInput = ""
                        saveSyncSettings(ctx, server, tok, syncAuto)
                        syncPanelMessage = "Enlace cargado y guardado: $server"
                    }
                }, modifier = Modifier.padding(end = 6.dp)) { Mono("Usar enlace", color = Fg, size = 11) }
            }
            Spacer(Modifier.height(6.dp))
            OutlinedTextField(
                value = syncUrlInput,
                onValueChange = { syncUrlInput = it; syncPanelMessage = storedSyncLastStatus(ctx) },
                label = { Text(tr("Servidor (http://IP:8788)")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = syncTokenInput,
                onValueChange = { syncTokenInput = it; syncPanelMessage = storedSyncLastStatus(ctx) },
                label = { Text(tr("Token de sincronización")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                Chip("Sincronización automática (cada 30 s)", syncAuto) {
                    syncAuto = !syncAuto
                    saveSyncAuto(ctx, syncAuto)
                    syncPanelMessage = if (syncAuto) "Sincronización automática activada." else "Sincronización automática desactivada."
                }
            }
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                OutlinedButton(onClick = {
                    val pair = parseSyncPairingLink(syncUrlInput)
                    val rawUrl = pair?.first ?: syncUrlInput
                    val rawToken = pair?.second ?: syncTokenInput
                    val url = normalizeSyncUrl(rawUrl)
                    val tok = rawToken.trim()
                    if (url.isBlank() || tok.isBlank()) {
                        syncPanelMessage = "Indica el servidor y el token de sincronización."
                    } else {
                        syncUrlInput = url
                        syncTokenInput = tok
                        saveSyncSettings(ctx, url, tok, syncAuto)
                        syncPanelMessage = "Ajustes de sincronización guardados."
                        message = syncPanelMessage
                    }
                }, modifier = Modifier.padding(end = 6.dp)) { Mono("Guardar", color = Fg, size = 11) }
                OutlinedButton(onClick = {
                    val pair = parseSyncPairingLink(syncUrlInput)
                    val url = normalizeSyncUrl(pair?.first ?: syncUrlInput)
                    val tok = pair?.second ?: syncTokenInput.trim()
                    if (url.isBlank() || tok.isBlank()) {
                        syncPanelMessage = "Indica el servidor y el token antes de probar."
                    } else {
                        syncBusy = true
                        syncPanelMessage = "Probando conexión…"
                        syncScope.launch {
                            val res = withContext(Dispatchers.IO) { runCatching { pingSyncServer(url, tok) } }
                            syncBusy = false
                            syncPanelMessage = if (res.isSuccess) {
                                "Conexión correcta · letocons ${res.getOrNull()}"
                            } else {
                                "Error: ${res.exceptionOrNull()?.message ?: "sin conexión"}"
                            }
                        }
                    }
                }, enabled = !syncBusy, modifier = Modifier.padding(end = 6.dp)) { Mono("Probar", color = Fg, size = 11) }
                Button(onClick = {
                    val pair = parseSyncPairingLink(syncUrlInput)
                    val url = normalizeSyncUrl(pair?.first ?: syncUrlInput)
                    val tok = pair?.second ?: syncTokenInput.trim()
                    if (url.isBlank() || tok.isBlank()) {
                        syncPanelMessage = "Indica el servidor y el token de sincronización."
                    } else {
                        syncUrlInput = url
                        syncTokenInput = tok
                        saveSyncSettings(ctx, url, tok, syncAuto)
                        syncBusy = true
                        syncPanelMessage = "Sincronizando…"
                        syncScope.launch {
                            val res = withContext(Dispatchers.IO) { runCatching { syncWithDesktop(ctx, data) } }
                            syncBusy = false
                            if (res.isSuccess) {
                                val r = res.getOrThrow()
                                onReload()
                                syncPanelMessage = r.message
                                message = r.message
                            } else {
                                val err = res.exceptionOrNull()?.message ?: "sin conexión"
                                syncPanelMessage = "Error: $err"
                                message = "Error de sincronización: $err"
                            }
                            syncPanelTime = storedSyncLastTime(ctx)
                        }
                    }
                }, enabled = !syncBusy, colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) {
                    Mono(if (syncBusy) "Sincronizando…" else "Sincronizar ahora", color = Bg, size = 11, bold = true)
                }
            }
            if (syncPanelMessage.isNotBlank()) {
                Mono(
                    syncPanelMessage,
                    color = if (syncPanelMessage.startsWith("Error")) Red else if (syncPanelMessage.startsWith("Sincronizado")) Green else Muted,
                    size = 11,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
            if (syncPanelTime.isNotBlank()) {
                Mono("Última sincronización: $syncPanelTime", color = Muted, size = 10, modifier = Modifier.padding(top = 2.dp))
            }
        }
        Panel("Idioma") {
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                Chip("Español", currentLang == "es") {
                    if (currentLang != "es") { setLanguage(ctx, "es"); message = null }
                }
                Chip("English", currentLang == "en") {
                    if (currentLang != "en") { setLanguage(ctx, "en"); message = null }
                }
            }
            Mono(
                if (currentLang == "en") "The whole interface switches immediately and is saved on this device."
                else "Toda la interfaz cambia al instante y se guarda en este dispositivo.",
                color = Muted, size = 11, modifier = Modifier.padding(top = 4.dp),
            )
        }
        Panel("Análisis con IA · Gemini / OpenRouter") {
            Mono(
                "En la rama allia no hay OCR local (ML Kit/Tesseract). Elige el proveedor principal: Gemini u OpenRouter gratis. Si Gemini falla y el respaldo está activo, se usa OpenRouter gratis automáticamente. Las claves se guardan solo en este dispositivo y no se incluyen en paquetes ni respaldos.",
                color = Muted, size = 11,
            )
            Spacer(Modifier.height(6.dp))
            Mono("Proveedor principal", color = Muted, size = 11)
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                Chip("Gemini", aiProvider == AI_PROVIDER_GEMINI) { aiProvider = AI_PROVIDER_GEMINI; aiSettingsError = null; message = null }
                Chip("OpenRouter (gratis)", aiProvider == AI_PROVIDER_OPENROUTER) { aiProvider = AI_PROVIDER_OPENROUTER; aiSettingsError = null; message = null }
            }
            Chip("Respaldo: si Gemini falla, usar OpenRouter gratis", fallbackOpenRouter) {
                fallbackOpenRouter = !fallbackOpenRouter
                aiSettingsError = null
                message = null
            }
            Mono("Ruta activa: ${aiRouteLabel(ctx)}", color = Muted, size = 10, modifier = Modifier.padding(top = 2.dp))
            Mono("OpenRouter aquí solo acepta modelos gratuitos de visión (el id debe terminar en :free).", color = Muted, size = 10, modifier = Modifier.padding(top = 2.dp))

            Spacer(Modifier.height(8.dp))
            Mono("Gemini", color = Accent, size = 12, bold = true)
            OutlinedTextField(
                value = geminiKeyInput,
                onValueChange = { geminiKeyInput = it; aiSettingsError = null; message = null },
                label = { Text(tr("API key de Gemini")) },
                singleLine = true,
                visualTransformation = if (showGeminiKey) VisualTransformation.None else PasswordVisualTransformation(),
                modifier = Modifier.fillMaxWidth(),
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { showGeminiKey = !showGeminiKey }) {
                    Mono(if (showGeminiKey) "Ocultar clave" else "Mostrar clave", color = Accent, size = 11, bold = true)
                }
                Mono(if (geminiKey(ctx).isNotBlank()) "Clave configurada" else "Sin clave de Gemini", color = if (geminiKey(ctx).isNotBlank()) Green else Yellow, size = 11)
            }
            OutlinedTextField(
                value = geminiModelInput,
                onValueChange = { geminiModelInput = it; aiSettingsError = null; message = null },
                label = { Text(tr("Modelo Gemini (por defecto gemini-3.5-flash-lite)")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            AiDocLink("Obtén tu clave gratis en Google AI Studio:", "https://aistudio.google.com/apikey")

            Spacer(Modifier.height(10.dp))
            Mono("OpenRouter (modelos gratuitos con visión)", color = Accent, size = 12, bold = true)
            OutlinedTextField(
                value = openRouterKeyInput,
                onValueChange = { openRouterKeyInput = it; aiSettingsError = null; message = null },
                label = { Text(tr("API key de OpenRouter")) },
                singleLine = true,
                visualTransformation = if (showOpenRouterKey) VisualTransformation.None else PasswordVisualTransformation(),
                modifier = Modifier.fillMaxWidth(),
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { showOpenRouterKey = !showOpenRouterKey }) {
                    Mono(if (showOpenRouterKey) "Ocultar clave" else "Mostrar clave", color = Accent, size = 11, bold = true)
                }
                Mono(if (openRouterKey(ctx).isNotBlank()) "Clave configurada" else "Sin clave de OpenRouter", color = if (openRouterKey(ctx).isNotBlank()) Green else Yellow, size = 11)
            }
            OutlinedTextField(
                value = openRouterModelInput,
                onValueChange = { openRouterModelInput = it; aiSettingsError = null; message = null },
                label = { Text(tr("Modelo gratuito OpenRouter (termina en :free)")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Mono("Modelos gratuitos de visión sugeridos (toca uno):", color = Muted, size = 10, modifier = Modifier.padding(top = 4.dp))
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 2.dp)) {
                for (m in OPENROUTER_FREE_VISION_MODELS) {
                    Chip(m, openRouterModelInput.trim() == m) {
                        openRouterModelInput = m
                        aiSettingsError = null
                        message = null
                    }
                }
            }
            Mono("Los modelos :free de OpenRouter tienen límites (aprox. 20 peticiones/min y 50/día; 1,000/día tras comprar $10 de crédito). Los nombres cambian con frecuencia: el campo Modelo es editable y puedes consultar la colección actual. Revisa los términos de privacidad de OpenRouter; los modelos gratuitos pueden usar los datos según su política.", color = Muted, size = 10, modifier = Modifier.padding(top = 4.dp))
            AiDocLink("Crea tu cuenta y API key en OpenRouter:", "https://openrouter.ai/keys")
            AiDocLink("Modelos gratuitos con visión (colección OpenRouter):", "https://openrouter.ai/collections/free-models")
            AiDocLink("Documentación / inicio rápido de OpenRouter:", "https://openrouter.ai/docs/quickstart")

            if (aiSettingsError != null) {
                Mono("✖ ${aiSettingsError}", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
            Spacer(Modifier.height(8.dp))
            Button(
                onClick = {
                    val err = validateAiSettings(aiProvider, geminiKeyInput, geminiModelInput, openRouterKeyInput, openRouterModelInput)
                    if (err != null) {
                        aiSettingsError = err
                        message = null
                    } else {
                        saveAiSettings(ctx, aiProvider, geminiKeyInput, geminiModelInput, openRouterKeyInput, openRouterModelInput, fallbackOpenRouter)
                        aiProvider = storedAiProvider(ctx)
                        geminiKeyInput = storedGeminiKey(ctx)
                        geminiModelInput = storedGeminiModel(ctx)
                        openRouterKeyInput = storedOpenRouterKey(ctx)
                        openRouterModelInput = storedOpenRouterModel(ctx)
                        fallbackOpenRouter = storedOpenRouterFallback(ctx)
                        aiSettingsError = null
                        message = "Ajustes de IA guardados."
                    }
                },
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg),
            ) { Mono("Guardar ajustes de IA", color = Bg, size = 12, bold = true) }
        }
        Panel("Grupos") {
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                Chip("Electricidad", groupKind == "electricity") { groupKind = "electricity" }
                Chip("Agua", groupKind == "water") { groupKind = "water" }
            }
            val kindLabel = if (groupKind == "water") "Agua" else "Electricidad"
            val kindGroups = groupsFor(data, groupKind)
            val activeForGroups = data.meters.filter { !it.archived && it.kind == groupKind }
            if (kindGroups.isEmpty()) Mono("Sin grupos en $kindLabel. Añade uno para organizar tus medidores.", color = Muted, size = 12)
            for (g in kindGroups) {
                val count = activeForGroups.count { groupName(it).equals(g, ignoreCase = true) }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Mono("▸ $g", color = Accent, size = 12, bold = true, modifier = Modifier.weight(1f))
                    Mono("$count medidor(es)", color = Muted, size = 11, modifier = Modifier.padding(end = 4.dp))
                    TextButton(onClick = { editingGroup = groupKind to g }) { Mono("Editar", color = Accent, size = 11, bold = true) }
                    TextButton(onClick = { deletingGroup = groupKind to g }) { Mono("Borrar", color = Red, size = 11, bold = true) }
                }
            }
            Spacer(Modifier.height(4.dp))
            OutlinedButton(onClick = { showAddGroup = true }, modifier = Modifier.fillMaxWidth()) { Mono("＋ Nuevo grupo · $kindLabel", color = Fg, size = 12) }
            Mono("Los grupos de electricidad y agua son independientes: el mismo nombre puede existir en ambos sin mezclar medidores. Renombrar actualiza solo los medidores de ese tipo; borrar los deja en Sin grupo.", color = Muted, size = 11, modifier = Modifier.padding(top = 4.dp))
        }
        Panel("Datos") {
            Mono("${data.meters.count { !it.archived }} medidores activos · ${data.meters.sumOf { it.registers.sumOf { r -> r.readings.size } }} lecturas · ${data.photos.size} fotos", color = Fg, size = 12, bold = true)
            Mono("Almacenamiento privado de la app (sin servidor). Las fotos de auditoría se purgan a los 90 días; las lecturas se conservan.", color = Muted, size = 11, modifier = Modifier.padding(top = 4.dp))
            Mono("Respaldo = exportar el paquete .letocons.zip y guardarlo fuera del teléfono.", color = Muted, size = 11, modifier = Modifier.padding(top = 4.dp))
        }
        Panel("Backup completo y borrar todo") {
            Mono("Guarda un ZIP con letocons.json completo, el paquete portable bundle.json, las fotos de auditoría y un manifest con hashes. Se verifica releyéndolo; solo si es válido se borran TODOS los datos de este teléfono: medidores, grupos, registros, lecturas, tarifas, metas, periodos, fotos y el emparejamiento LAN. No afecta al escritorio. Conserva tus claves de IA.", color = Muted, size = 11)
            Spacer(Modifier.height(8.dp))
            Button(
                onClick = { showBackupWipeConfirm = true },
                enabled = !backupWipeBusy,
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = Red, contentColor = Bg),
            ) { Mono(if (backupWipeBusy) "Creando y verificando backup…" else "Crear backup completo y borrar todo…", color = Bg, size = 12, bold = true) }
            if (backupWipeMessage != null) {
                Mono(backupWipeMessage ?: "", color = if (backupWipeMessage?.startsWith("Backup verificado") == true) Green else Red, size = 11, modifier = Modifier.padding(top = 4.dp))
            }
        }
        Panel("Intercambio con el escritorio") {
            Mono("El paquete .letocons.zip lleva medidores, registros, lecturas, tarifas, metas y periodos (sin fotos: las fotos de auditoría se quedan en este dispositivo). Se combina sin duplicar: solo sobrescribe lecturas más nuevas.", color = Muted, size = 11)
            Spacer(Modifier.height(8.dp))
            Button(onClick = { exportZipLauncher.launch("letocons-${LocalDate.now()}.letocons.zip") }, modifier = Modifier.fillMaxWidth(), colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg)) { Mono("Exportar paquete .letocons.zip", color = Bg, size = 12, bold = true) }
            Spacer(Modifier.height(6.dp))
            OutlinedButton(onClick = {
                try { message = shareBundleViaLocalSend(ctx, data) }
                catch (e: Exception) { message = "Error al enviar por LocalSend: ${e.message}" }
            }, modifier = Modifier.fillMaxWidth()) { Mono("Exportar y enviar por LocalSend", color = Fg, size = 12) }
            Spacer(Modifier.height(6.dp))
            OutlinedButton(onClick = { importLauncher.launch(arrayOf("application/zip", "application/octet-stream", "*/*")) }, modifier = Modifier.fillMaxWidth()) { Mono("Importar paquete desde archivo", color = Fg, size = 12) }
            Spacer(Modifier.height(6.dp))
            OutlinedButton(onClick = { exportCsvLauncher.launch("letocons-lecturas-${LocalDate.now()}.csv") }, modifier = Modifier.fillMaxWidth()) { Mono("Exportar lecturas a CSV (Date + columnas)", color = Fg, size = 12) }
            Spacer(Modifier.height(6.dp))
            OutlinedButton(onClick = { importCsvLauncher.launch(arrayOf("text/csv", "text/comma-separated-values", "text/plain", "*/*")) }, modifier = Modifier.fillMaxWidth()) { Mono("Importar lecturas CSV (Date + columnas)", color = Fg, size = 12) }
            Mono("Formato: Date,ABC123,DEF456,...,Agua 25-15209999 — una columna por medidor; la primera fila son encabezados.", color = Muted, size = 10, modifier = Modifier.padding(top = 4.dp))
        }
        Panel("Medidores y grupos") {
            val activeMeters = data.meters.filter { !it.archived }
            for (kind in listOf("electricity", "water")) {
                val kindMeters = activeMeters.filter { it.kind == kind }
                Mono("${if (kind == "water") "Agua" else "Electricidad"} (${kindMeters.size})", color = Accent, size = 13, bold = true, modifier = Modifier.padding(top = 6.dp))
                for (g in meterGroupOptions(data, kind)) {
                    val ms = kindMeters.filter { groupName(it).equals(g, ignoreCase = true) }
                    if (ms.isEmpty() && g == UNGROUPED) continue
                    Mono("▸ $g (${ms.size})", color = if (ms.isEmpty()) Muted else Accent, size = 12, bold = true, modifier = Modifier.padding(top = 4.dp))
                    for (m in ms) {
                        Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Mono("● ${m.name}", color = Fg, size = 13, bold = true, modifier = Modifier.weight(1f))
                                TextButton(onClick = { editingMeter = m }) { Mono("Editar", color = Accent, size = 11, bold = true) }
                                TextButton(onClick = { deletingMeter = m }) { Mono("Borrar", color = Red, size = 11, bold = true) }
                            }
                            val t = m.tariff
                            Mono("${if (m.kind == "water") "Agua" else "Electricidad"} · ${m.meterType} · serie ${m.serial ?: "—"} · ${m.registers.size} registro(s)", color = Muted, size = 11)
                            Mono("Tarifa: ${t?.name ?: "sin tarifa"} · ${if (t?.kind == "flat") "plana ${t.flatPrice?.let { fmtMoney(it) } ?: "—"} /${kindUnit(m.kind)}" else "bloques CFE · IVA ${t?.taxPct ?: 0.0}% · fijo ${fmtMoney(t?.fixedCharge ?: 0.0)}"}", color = Muted, size = 11)
                        }
                    }
                }
            }
            Spacer(Modifier.height(6.dp))
            OutlinedButton(onClick = { showAddMeter = true }, modifier = Modifier.fillMaxWidth()) { Mono("＋ Nuevo medidor", color = Fg, size = 12) }
            Spacer(Modifier.height(6.dp))
            OutlinedButton(onClick = { showAddTarget = true }, modifier = Modifier.fillMaxWidth()) { Mono("＋ Nueva meta (consumo o costo)", color = Fg, size = 12) }
            OutlinedButton(onClick = { showSheet = true }, modifier = Modifier.fillMaxWidth()) { Mono("▦ Hoja de cálculo (medidores y lecturas)", color = Fg, size = 12) }
            Spacer(Modifier.height(6.dp))
            Mono("Para editar tarifas (bloques, IVA, DAP, precio de agua) y periodos facturados usa el escritorio; se sincronizan al importar el paquete.", color = Muted, size = 11, modifier = Modifier.padding(top = 6.dp))
        }
        Panel("Metas activas") {
            val targets = evaluateTargets(data, LocalDate.now())
            if (targets.isEmpty()) Mono("Sin metas. Añade una con el botón de arriba o desde el escritorio.", color = Muted, size = 12)
            for (t in targets) {
                val color = when (t.state) { "exceeded" -> Red; "warning" -> Yellow; else -> Green }
                Mono("${t.registerName} · ${metricLabel(t.target.metric)} ${periodLabel(t.target.period)}: ${fmtQty(t.current, 2)} / ${fmtQty(t.target.amount, 2)} ${if (t.target.metric == "cost") "$" else t.unit} (${fmtQty(t.pct, 0)}%) ${stateLabel(t.state)}", color = color, size = 11, modifier = Modifier.padding(vertical = 2.dp))
            }
        }
        Panel("Acerca de") {
            Mono("letocons ${BuildConfig.VERSION_NAME} · rama allia · Android con IA Gemini para leer fotos · Kotlin + Compose · base de datos local y paquetes compatibles con el escritorio en Rust.", color = Muted, size = 11)
            Mono("El widget de inicio registra una lectura en un toque. Añádelo desde la pantalla de inicio → Widgets → letocons.", color = Muted, size = 11, modifier = Modifier.padding(top = 4.dp))
        }
    }

    if (showAddMeter) {
        AddMeterDialog(data, onDismiss = { showAddMeter = false }, onSaved = { msg -> showAddMeter = false; onReload(); Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show() })
    }
    if (showAddTarget) {
        AddTargetDialog(data, onDismiss = { showAddTarget = false }, onSaved = { msg -> showAddTarget = false; onReload(); Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show() })
    }
    if (showSheet) {
        EditSheetDialog(data, data.meters.firstOrNull { !it.archived }?.id, null, onDismiss = { showSheet = false; onReload() })
    }
    editingMeter?.let { m ->
        EditMeterDialog(
            data = data, meter = m,
            onDismiss = { editingMeter = null },
            onSaved = { msg -> editingMeter = null; onReload(); Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show() },
        )
    }
    deletingMeter?.let { m ->
        AlertDialog(
            onDismissRequest = { deletingMeter = null }, containerColor = SurfaceCol,
            title = { Mono("Borrar medidor", color = Accent, size = 16, bold = true) },
            text = {
                Column {
                    Mono("¿Borrar '${m.name}' con todos sus registros, lecturas y metas?", color = Fg, size = 12)
                    Spacer(Modifier.height(6.dp))
                    Mono("Las fotos de auditoría se conservan sin vínculo. Esta acción no se puede deshacer; exporta un paquete .letocons.zip antes si quieres un respaldo.", color = Muted, size = 11)
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    deleteMeter(data, m)
                    Store.save(ctx, data)
                    deletingMeter = null
                    onReload()
                    Toast.makeText(ctx, "Medidor eliminado", Toast.LENGTH_SHORT).show()
                }) { Mono("Borrar", color = Red, size = 13, bold = true) }
            },
            dismissButton = { TextButton(onClick = { deletingMeter = null }) { Mono("Cancelar", color = Muted, size = 13) } },
        )
    }
    if (showAddGroup) {
        GroupDialog(data, kind = groupKind, initial = null, onDismiss = { showAddGroup = false }, onSaved = { msg ->
            Store.save(ctx, data); showAddGroup = false; onReload(); Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
        })
    }
    editingGroup?.let { (kind, old) ->
        GroupDialog(data, kind = kind, initial = old, onDismiss = { editingGroup = null }, onSaved = { msg ->
            Store.save(ctx, data); editingGroup = null; onReload(); Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
        })
    }
    deletingGroup?.let { (kind, g) ->
        val kindLabel = if (kind == "water") "Agua" else "Electricidad"
        AlertDialog(
            onDismissRequest = { deletingGroup = null }, containerColor = SurfaceCol,
            title = { Mono("Borrar grupo · $kindLabel", color = Accent, size = 16, bold = true) },
            text = { Mono("¿Borrar el grupo '$g' de $kindLabel? Los medidores de ese grupo quedarán en Sin grupo.", color = Fg, size = 12) },
            confirmButton = {
                TextButton(onClick = {
                    deleteGroup(data, kind, g)
                    Store.save(ctx, data)
                    deletingGroup = null
                    onReload()
                    Toast.makeText(ctx, "Grupo eliminado", Toast.LENGTH_SHORT).show()
                }) { Mono("Borrar", color = Red, size = 13, bold = true) }
            },
            dismissButton = { TextButton(onClick = { deletingGroup = null }) { Mono("Cancelar", color = Muted, size = 13) } },
        )
    }
    if (showBackupWipeConfirm) {
        AlertDialog(
            onDismissRequest = { if (!backupWipeBusy) showBackupWipeConfirm = false },
            containerColor = SurfaceCol,
            title = { Mono("Backup completo y borrar todo", color = Red, size = 16, bold = true) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    Mono("Se abrirá el selector para guardar un archivo ZIP con TODA la base de datos local (letocons.json), el paquete portable, las fotos de auditoría y un manifest con hashes.", color = Fg, size = 12)
                    Spacer(Modifier.height(6.dp))
                    Mono("Después de escribir el archivo se verifica releyéndolo. Solo si la verificación es correcta se borran TODOS los datos de esta app en el teléfono: medidores, grupos, registros, lecturas, tarifas, metas, periodos, fotos y el emparejamiento LAN. Esta acción no se puede deshacer y no afecta al escritorio.", color = Yellow, size = 12)
                    Spacer(Modifier.height(6.dp))
                    Mono("Se conservan tus claves de IA. Si el backup falla o no se verifica, no se borra nada.", color = Muted, size = 11)
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    showBackupWipeConfirm = false
                    val stamp = java.time.LocalDateTime.now().format(java.time.format.DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss"))
                    fullBackupLauncher.launch("letocons-backup-$stamp.zip")
                }) { Mono("Guardar backup y borrar todo", color = Red, size = 13, bold = true) }
            },
            dismissButton = { TextButton(onClick = { showBackupWipeConfirm = false }) { Mono("Cancelar", color = Muted, size = 13) } },
        )
    }
}

@Composable
fun GroupDialog(
    data: AppData,
    kind: String,
    initial: String?,
    onDismiss: () -> Unit,
    onSaved: (String) -> Unit,
) {
    var name by remember(initial) { mutableStateOf(initial ?: "") }
    var error by remember { mutableStateOf<String?>(null) }
    val kindLabel = if (kind == "water") "Agua" else "Electricidad"
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = SurfaceCol,
        title = { Mono((if (initial == null) "Nuevo grupo" else "Renombrar grupo") + " · $kindLabel", color = Accent, size = 16, bold = true) },
        text = {
            Column {
                OutlinedTextField(value = name, onValueChange = { name = it; error = null }, label = { Text(tr("Nombre del grupo")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val err = if (initial == null) addGroup(data, kind, name) else renameGroup(data, kind, initial, name)
                if (err != null) error = err else onSaved(if (initial == null) "Grupo creado" else "Grupo renombrado")
            }) { Mono("Guardar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

@Composable
fun EditMeterDialog(
    data: AppData,
    meter: Meter,
    onDismiss: () -> Unit,
    onSaved: (String) -> Unit,
) {
    val ctx = LocalContext.current
    var name by remember(meter.id) { mutableStateOf(meter.name) }
    var kind by remember(meter.id) { mutableStateOf(meter.kind) }
    var serial by remember(meter.id) { mutableStateOf(meter.serial ?: "") }
    var group by remember(meter.id) { mutableStateOf(groupName(meter)) }
    var meterType by remember(meter.id) { mutableStateOf(meter.meterType) }
    var decimals by remember(meter.id) { mutableStateOf(meter.readingDecimals.toString()) }
    var notes by remember(meter.id) { mutableStateOf(meter.notes ?: "") }
    var error by remember { mutableStateOf<String?>(null) }
    val groupChoices = meterGroupOptions(data, kind)
    LaunchedEffect(kind) {
        if (groupChoices.none { it.equals(group, ignoreCase = true) }) group = UNGROUPED
    }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = SurfaceCol,
        title = { Mono("Editar medidor", color = Accent, size = 16, bold = true) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    Chip("Electricidad", kind == "electricity") { if (kind != "electricity") { kind = "electricity"; group = UNGROUPED }; if (meterType == "mechanical") meterType = "digital"; if (decimals == "3") decimals = "0" }
                    Chip("Agua", kind == "water") { if (kind != "water") { kind = "water"; group = UNGROUPED }; if (meterType == "digital" || meterType == "bidirectional") meterType = "mechanical"; if (decimals == "0") decimals = "3" }
                }
                OutlinedTextField(value = name, onValueChange = { name = it; error = null }, label = { Text(tr("Nombre")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(value = serial, onValueChange = { serial = it }, label = { Text(tr("Serie (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                Mono("Grupo / ubicación", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (g in groupChoices) Chip(g, group.equals(g, ignoreCase = true)) { group = g }
                }
                Mono("Tipo de medidor", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (t in listOf("digital", "bidirectional", "analog", "mechanical")) Chip(t, meterType == t) { meterType = t }
                }
                Mono("Decimales de la lectura", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (d in listOf("0", "1", "2", "3")) Chip(d, decimals == d) { decimals = d }
                }
                OutlinedTextField(value = notes, onValueChange = { notes = it }, label = { Text(tr("Notas (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                if (name.trim().isEmpty()) { error = "El nombre es obligatorio"; return@TextButton }
                meter.name = name.trim()
                meter.kind = kind
                meter.serial = serial.trim().ifEmpty { null }
                meter.location = if (group.equals(UNGROUPED, ignoreCase = true)) null else group.trim().ifEmpty { null }
                ensureGroup(data, meter.kind, meter.location)
                meter.meterType = meterType
                meter.readingDecimals = decimals.toIntOrNull() ?: meter.readingDecimals
                meter.notes = notes.trim().ifEmpty { null }
                meter.updatedAt = nowIso()
                try {
                    Store.save(ctx, data)
                    onSaved("Medidor actualizado")
                } catch (e: Exception) {
                    error = "No se pudo guardar: ${e.message ?: "error"}"
                }
            }) { Mono("Guardar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

@Composable
fun AddMeterDialog(data: AppData, onDismiss: () -> Unit, onSaved: (String) -> Unit) {
    var name by remember { mutableStateOf("") }
    var kind by remember { mutableStateOf("electricity") }
    var serial by remember { mutableStateOf("") }
    var group by remember { mutableStateOf(UNGROUPED) }
    var meterType by remember { mutableStateOf("digital") }
    var decimals by remember { mutableStateOf("0") }
    var notes by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val groupChoices = meterGroupOptions(data, kind)
    LaunchedEffect(kind) {
        if (groupChoices.none { it.equals(group, ignoreCase = true) }) group = UNGROUPED
    }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = SurfaceCol,
        title = { Mono("Nuevo medidor", color = Accent, size = 16, bold = true) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    Chip("Electricidad", kind == "electricity") { if (kind != "electricity") { kind = "electricity"; group = UNGROUPED }; if (meterType == "mechanical") meterType = "digital"; if (decimals == "3") decimals = "0" }
                    Chip("Agua", kind == "water") { if (kind != "water") { kind = "water"; group = UNGROUPED }; if (meterType == "digital" || meterType == "bidirectional") meterType = "mechanical"; if (decimals == "0") decimals = "3" }
                }
                OutlinedTextField(value = name, onValueChange = { name = it; error = null }, label = { Text(tr("Nombre")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(value = serial, onValueChange = { serial = it }, label = { Text(tr("Serie (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(6.dp))
                Mono("Grupo / ubicación", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (g in groupChoices) Chip(g, group.equals(g, ignoreCase = true)) { group = g }
                }
                Mono("Tipo de medidor", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (t in listOf("digital", "bidirectional", "analog", "mechanical")) Chip(t, meterType == t) { meterType = t }
                }
                Mono("Decimales de la lectura", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (d in listOf("0", "1", "2", "3")) Chip(d, decimals == d) { decimals = d }
                }
                OutlinedTextField(value = notes, onValueChange = { notes = it }, label = { Text(tr("Notas (opcional)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                if (name.trim().isEmpty()) { error = "El nombre es obligatorio"; return@TextButton }
                Store.addMeter(data, name, kind, serial, if (group.equals(UNGROUPED, ignoreCase = true)) null else group, meterType, decimals.toIntOrNull() ?: 0, notes)
                onSaved("Medidor '${name.trim()}' creado")
            }) { Mono("Crear", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

@Composable
fun AddTargetDialog(data: AppData, onDismiss: () -> Unit, onSaved: (String) -> Unit) {
    val choices = data.meters.filter { !it.archived }.flatMap { m -> m.registers.filter { it.enabled }.map { m to it } }
    var choice by remember { mutableStateOf(0) }
    var metric by remember { mutableStateOf("usage") }
    var period by remember { mutableStateOf("monthly") }
    var amount by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = SurfaceCol,
        title = { Mono("Nueva meta", color = Accent, size = 16, bold = true) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (choices.isEmpty()) { Mono("No hay registros disponibles.", color = Muted, size = 12); return@Column }
                Mono("Registro", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for ((i, c) in choices.withIndex()) {
                        val label = if (c.first.registers.size > 1) c.first.name + " · " + c.second.name else c.first.name
                        Chip(label, choice == i) { choice = i; error = null }
                    }
                }
                Mono("Métrica", color = Muted, size = 11)
                Row { Chip("Consumo (unidades)", metric == "usage") { metric = "usage" }; Chip("Costo ($)", metric == "cost") { metric = "cost" } }
                Mono("Periodo", color = Muted, size = 11)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for ((k, lbl) in listOf("daily" to "Diario", "weekly" to "Semanal", "monthly" to "Mensual", "cycle" to "Ciclo")) Chip(lbl, period == k) { period = k }
                }
                OutlinedTextField(value = amount, onValueChange = { amount = it; error = null }, label = { Text(tr("Límite")) }, singleLine = true, keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val v = amount.trim().replace(',', '.').toDoubleOrNull()
                if (choices.isEmpty()) { error = "No hay registros"; return@TextButton }
                if (v == null || v <= 0.0) { error = "Límite inválido"; return@TextButton }
                val reg = choices[choice.coerceIn(0, choices.size - 1)].second
                val ex = reg.targets.firstOrNull { it.metric == metric && it.period == period }
                if (ex != null) { ex.amount = v; ex.enabled = true } else reg.targets.add(Target(metric, period, v, true))
                onSaved("Meta guardada")
            }) { Mono("Guardar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}
