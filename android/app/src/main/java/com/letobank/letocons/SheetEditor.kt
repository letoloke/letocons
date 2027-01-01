package com.letobank.letocons

import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/**
 * Spreadsheet-style editor for meter and reading data. Each existing reading is a row with
 * clickable cells: Medidor (name), Grupo, Serie, Registro, Fecha, Valor, Nota. Editing meter/register
 * cells updates the selected meter/register; date/value/note update the reading. Add/delete rows
 * are available at the bottom / row end. Every committed edit is saved immediately.
 */
@Composable
fun SheetsScreen(data: AppData) {
    SheetEditorContent(data, null, null, onClose = null, modifier = Modifier.fillMaxSize().padding(10.dp))
}

@Composable
fun EditSheetDialog(
    data: AppData,
    initialMeterId: Long?,
    initialRegisterId: Long?,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(modifier = Modifier.fillMaxSize(), color = Bg) {
            SheetEditorContent(
                data, initialMeterId, initialRegisterId, onClose = onDismiss,
                modifier = Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(10.dp),
            )
        }
    }
}

@Composable
private fun SheetEditorContent(
    data: AppData,
    initialMeterId: Long?,
    initialRegisterId: Long?,
    onClose: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val ctx = LocalContext.current
    val active = data.meters.filter { !it.archived }
    var tick by remember { mutableIntStateOf(0) }
    var meterId by remember { mutableStateOf(initialMeterId ?: active.firstOrNull()?.id ?: -1L) }
    val meter = active.firstOrNull { it.id == meterId } ?: active.firstOrNull()
    var registerId by remember(meter?.id) {
        mutableStateOf(
            initialRegisterId?.takeIf { id -> meter?.registers?.any { it.id == id } == true }
                ?: meter?.let { Store.defaultRegister(it)?.id } ?: -1L
        )
    }
    val reg = meter?.registers?.firstOrNull { it.id == registerId } ?: meter?.let { Store.defaultRegister(it) }
    var cell by remember { mutableStateOf<SheetCellRef?>(null) }
    var showAdd by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf<Reading?>(null) }
    val readings = remember(tick, meter?.id, reg?.id) { reg?.readings?.sortedBy { it.date } ?: emptyList() }

            Column(modifier = modifier) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Mono("▦ Hoja de cálculo", color = Accent, size = 18, bold = true, modifier = Modifier.weight(1f))
                    if (onClose != null) {
                        TextButton(onClick = onClose) { Mono("Cerrar ✓", color = Accent, size = 13, bold = true) }
                    }
                }
                Mono("Toca una celda para editarla. Medidor/Grupo/Serie/Registro afectan al medidor o registro actual; Fecha/Valor/Nota a esa lectura. Desliza horizontalmente para ver todas las columnas.", color = Muted, size = 11)
                Spacer(Modifier.height(6.dp))
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    for (m in active) Chip(m.name, m.id == meter?.id) {
                        meterId = m.id
                        registerId = Store.defaultRegister(m)?.id ?: -1L
                        tick++
                    }
                }
                if ((meter?.registers?.size ?: 0) > 1) {
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        for (r in meter?.registers ?: emptyList()) Chip(r.name, r.id == reg?.id) {
                            registerId = r.id; tick++
                        }
                    }
                }
                Spacer(Modifier.height(4.dp))
                Row(modifier = Modifier.fillMaxWidth().weight(1f).horizontalScroll(rememberScrollState())) {
                    Column {
                        Row(Modifier.background(Surface2)) {
                            SheetCellBox("Medidor", 150.dp, true) {}
                            SheetCellBox("Grupo", 115.dp, true) {}
                            SheetCellBox("Serie", 120.dp, true) {}
                            SheetCellBox("Registro", 105.dp, true) {}
                            SheetCellBox("Fecha", 105.dp, true) {}
                            SheetCellBox("Valor", 85.dp, true) {}
                            SheetCellBox("Nota", 150.dp, true) {}
                            SheetCellBox("", 52.dp, true) {}
                        }
                        if (meter == null || reg == null) {
                            Mono("Sin medidores. Crea uno primero.", color = Muted, size = 12, modifier = Modifier.padding(12.dp))
                        }
                        for (r in readings) {
                            key(r.id, tick) {
                                Row {
                                    SheetCellBox(meter?.name ?: "", 150.dp) { cell = SheetCellRef(0, r.id) }
                                    SheetCellBox(meter?.let { groupName(it) } ?: "", 115.dp) { cell = SheetCellRef(1, r.id) }
                                    SheetCellBox(meter?.serial ?: "—", 120.dp) { cell = SheetCellRef(2, r.id) }
                                    SheetCellBox(reg?.name ?: "", 105.dp) { cell = SheetCellRef(3, r.id) }
                                    SheetCellBox(r.date, 105.dp) { cell = SheetCellRef(4, r.id) }
                                    SheetCellBox(fmtQty(r.value, meter?.readingDecimals ?: 0), 85.dp) { cell = SheetCellRef(5, r.id) }
                                    SheetCellBox(r.note ?: "", 150.dp) { cell = SheetCellRef(6, r.id) }
                                    SheetCellBox("🗑", 52.dp) { deleting = r }
                                }
                            }
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth().background(SurfaceCol).clickable { showAdd = true }.padding(12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Mono("＋ Añadir lectura (fecha, valor, nota)", color = Accent, size = 12, bold = true)
                        }
                    }
                }
            }

    val c = cell
    val reading = c?.readingId?.let { id -> reg?.readings?.firstOrNull { it.id == id } }
    if (c != null && c.col == 1 && meter != null) {
        SheetGroupDialog(
            current = groupName(meter), options = meterGroupOptions(data, meter.kind),
            onDismiss = { cell = null },
            onSave = { value ->
                val err = applySheetGroupEdit(ctx, data, meter, value)
                if (err == null) { tick++; cell = null }
                err
            },
        )
    } else if (c != null && meter != null && reg != null && reading != null) {
        val (title, label, initial) = when (c.col) {
            0 -> Triple("Nombre del medidor", "Nombre", meter.name)
            2 -> Triple("Serie del medidor", "Serie (con o sin CFE)", meter.serial ?: "")
            3 -> Triple("Nombre del registro", "Registro", reg.name)
            4 -> Triple("Fecha de la lectura", "Fecha (AAAA-MM-DD)", reading.date)
            5 -> Triple("Valor de la lectura", if (meter.kind == "water") "Valor (m³)" else "Valor (kWh)", reading.value.toString())
            else -> Triple("Nota de la lectura", "Nota (vacío = sin nota)", reading.note ?: "")
        }
        SheetCellDialog(title, label, initial, onDismiss = { cell = null }, onSave = { value ->
            val err = applySheetCellEdit(ctx, data, meter, reg, reading, c.col, value)
            if (err == null) { tick++; cell = null }
            err
        })
    }
    if (showAdd && meter != null && reg != null) {
        AddReadingDialog(
            data = data, initialMeterId = meter.id, initialRegisterId = reg.id, editing = null,
            onDismiss = { showAdd = false },
            onSaved = { msg ->
                Store.save(ctx, data)
                showAdd = false
                tick++
                Toast.makeText(ctx, msg, Toast.LENGTH_SHORT).show()
            },
        )
    }
    deleting?.let { r ->
        AlertDialog(
            onDismissRequest = { deleting = null }, containerColor = SurfaceCol,
            title = { Mono("Borrar lectura", color = Accent, size = 16, bold = true) },
            text = { Mono("¿Borrar la lectura de ${reg?.name ?: ""} del ${r.date} (${fmtQty(r.value, meter?.readingDecimals ?: 0)})?", color = Fg, size = 12) },
            confirmButton = {
                TextButton(onClick = {
                    reg?.readings?.removeAll { it.id == r.id }
                    Store.save(ctx, data)
                    deleting = null
                    tick++
                    Toast.makeText(ctx, "Lectura eliminada", Toast.LENGTH_SHORT).show()
                }) { Mono("Borrar", color = Red, size = 13, bold = true) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Mono("Cancelar", color = Muted, size = 13) } },
        )
    }
}

private data class SheetCellRef(val col: Int, val readingId: Long?)

@Composable
private fun SheetCellBox(text: String, width: Dp, header: Boolean = false, onClick: () -> Unit) {
    Box(
        modifier = Modifier.width(width).height(42.dp).border(0.5.dp, BorderC)
            .background(if (header) Surface2 else SurfaceCol)
            .clickable(enabled = !header, onClick = onClick).padding(horizontal = 6.dp, vertical = 4.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Mono(text.ifEmpty { " " }, color = if (header) Accent else Fg, size = 11, bold = header, maxLines = 2)
    }
}

@Composable
private fun SheetCellDialog(
    title: String,
    label: String,
    initial: String,
    onDismiss: () -> Unit,
    onSave: (String) -> String?,
) {
    var value by remember(initial, title) { mutableStateOf(initial) }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = SurfaceCol,
        title = { Mono(title, color = Accent, size = 16, bold = true) },
        text = {
            Column {
                OutlinedTextField(value = value, onValueChange = { value = it; error = null }, label = { Text(tr(label)) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val err = onSave(value)
                if (err != null) error = err
            }) { Mono("Guardar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

@Composable
private fun SheetGroupDialog(
    current: String,
    options: List<String>,
    onDismiss: () -> Unit,
    onSave: (String) -> String?,
) {
    var selected by remember(current, options) { mutableStateOf(current) }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = SurfaceCol,
        title = { Mono("Grupo del medidor", color = Accent, size = 16, bold = true) },
        text = {
            Column {
                Mono("Elige el grupo / ubicación del medidor.", color = Muted, size = 11, modifier = Modifier.padding(bottom = 6.dp))
                for (g in options) {
                    Row(
                        Modifier.fillMaxWidth().clickable { selected = g; error = null }.padding(vertical = 5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Chip(g, selected.equals(g, ignoreCase = true)) { selected = g; error = null }
                    }
                }
                if (error != null) Mono("✖ $error", color = Red, size = 11, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val err = onSave(selected)
                if (err != null) error = err
            }) { Mono("Guardar", color = Accent, size = 13, bold = true) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Mono("Cancelar", color = Muted, size = 13) } },
    )
}

private fun applySheetGroupEdit(ctx: android.content.Context, data: AppData, meter: Meter, raw: String): String? {
    val text = raw.trim()
    meter.location = if (text.isEmpty() || text.equals(UNGROUPED, ignoreCase = true)) null else text
    ensureGroup(data, meter.kind, meter.location)
    meter.updatedAt = nowIso()
    return try {
        Store.save(ctx, data)
        null
    } catch (e: Exception) {
        "No se pudo guardar: ${e.message ?: "error"}"
    }
}

/** Apply one spreadsheet cell edit (mutates data and saves the JSON store). Returns an error string or null. */
private fun applySheetCellEdit(
    ctx: android.content.Context,
    data: AppData,
    meter: Meter,
    reg: Register,
    reading: Reading,
    col: Int,
    raw: String,
): String? {
    val text = raw.trim()
    when (col) {
        0 -> {
            if (text.isEmpty()) return "El nombre del medidor no puede estar vacío"
            meter.name = text
            meter.updatedAt = nowIso()
        }
        1 -> {
            meter.location = text.ifEmpty { null }
            meter.updatedAt = nowIso()
        }
        2 -> {
            meter.serial = text.ifEmpty { null }
            meter.updatedAt = nowIso()
        }
        3 -> {
            if (text.isEmpty()) return "El nombre del registro no puede estar vacío"
            if (meter.registers.any { it.id != reg.id && normKey(it.name) == normKey(text) }) {
                return "Ya existe un registro con ese nombre"
            }
            reg.name = text
            meter.updatedAt = nowIso()
        }
        4 -> {
            val d = parseDateLoose(text) ?: return "Fecha inválida (usa AAAA-MM-DD)"
            val ds = d.toString()
            if (reg.readings.any { it.id != reading.id && it.date == ds }) return "Ya existe una lectura en esa fecha para este registro"
            reading.date = ds
            reading.updatedAt = nowIso()
            reg.readings.sortBy { it.date }
        }
        5 -> {
            val v = text.replace(',', '.').toDoubleOrNull() ?: return "Valor inválido"
            if (v < 0.0) return "El valor no puede ser negativo"
            reading.value = v
            reading.updatedAt = nowIso()
        }
        else -> {
            reading.note = text.ifEmpty { null }
            reading.updatedAt = nowIso()
        }
    }
    return try {
        Store.save(ctx, data)
        null
    } catch (e: Exception) {
        "No se pudo guardar: ${e.message ?: "error"}"
    }
}
