package com.letobank.letocons

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDate

class LogicTest {
    private fun d(s: String): LocalDate = LocalDate.parse(s)

    private fun reading(date: String, value: Double) = Reading(
        id = 1, date = date, value = value, source = "manual", createdAt = "2026-01-01T00:00:00Z", updatedAt = "2026-01-01T00:00:00Z",
    )

    @Test fun interpolationBetweenReadings() {
        val reg = Register(1, 1, "Consumo", "consumption", readings = mutableListOf(reading("2026-12-01", 100.0), reading("2026-12-04", 130.0)))
        val pts = dailySeries(reg.readings, d("2026-12-01"), d("2026-12-06"))
        assertEquals(10.0, pts[0].consumption!!, 1e-9)
        assertEquals(10.0, pts[1].consumption!!, 1e-9)
        assertEquals(10.0, pts[2].consumption!!, 1e-9)
        assertEquals(null, pts[3].consumption)
        assertTrue(pts[0].consumptionEstimated)
        assertEquals(30.0, sumRange(pts, d("2026-12-01"), d("2026-12-03")), 1e-9)
    }

    @Test fun blockTariffCost() {
        val tariff = Store.defaultTariff("electricity")
        val reg = Register(1, 1, "Consumo", "consumption", readings = mutableListOf(reading("2026-01-01", 1000.0), reading("2026-02-01", 2000.0)))
        val m = Meter(1, "Casa Electricidad", "electricity", serial = "DEMO-LUZ-01", registers = mutableListOf(reg), tariff = tariff)
        val cost = meterCostForRange(m, d("2026-01-01"), d("2026-01-31"))
        assertEquals(1000.0, cost.usage, 0.01)
        assertEquals(1181.45, cost.energy, 0.02)
        assertEquals(189.032, cost.tax, 0.02)
        assertEquals(148.22, cost.fixed, 0.001)
        assertEquals(1518.702, cost.total, 0.03)
    }

    @Test fun blocksAndFlatPrice() {
        val b = listOf(TariffBlock(350.0, 1.010), TariffBlock(800.0, 1.171), TariffBlock(1200.0, 1.505), TariffBlock(null, 4.016))
        assertEquals(1181.45, allocateBlocks(b, 0.0, 1000.0), 0.01)
        assertEquals(526.95, allocateBlocks(b, 350.0, 450.0), 0.01)
        assertEquals(401.6, allocateBlocks(b, 1200.0, 100.0), 0.01)
    }

    @Test fun forecastAndAnomaly() {
        val start = d("2026-01-01")
        val pts = (0 until 20).map { DailyPoint(start.plusDays(it.toLong()), if (it == 19) 40.0 else 10.0 + (it % 3) * 0.2, null, false, false) }
        val f = periodForecast(pts, start, d("2026-01-31"), d("2026-01-20"), 28)
        assertNotNull(f)
        assertTrue(f!!.projected > f.toDate)
        val a = detectAnomalies(pts)
        assertEquals(1, a.size)
        assertEquals(40.0, a[0].value, 1e-9)
    }

    @Test fun brailleCharts() {
        val series = listOf(listOf(1.0, 2.0, 3.0, 2.0, 1.0))
        val g = lineChart(series, 30, 6, 0.0, 3.0)
        assertEquals(6, g.lines().size)
        assertTrue(g.lines().all { it.isNotEmpty() })
        val b = barChart(listOf(1.0, null, 2.0), 20, 5, 0.0, 2.0)
        assertTrue(b.lines().any { it.isNotBlank() })
        assertEquals(10.0, niceMax(7.0), 1e-9)
    }

    @Test fun targetStates() {
        val reg = Register(1, 1, "Consumo", "consumption", readings = mutableListOf(reading("2026-12-01", 100.0), reading("2026-12-15", 130.0)), targets = mutableListOf(Target("usage", "monthly", 20.0)))
        val m = Meter(1, "M", "electricity", registers = mutableListOf(reg), tariff = Store.defaultTariff("electricity"))
        val st = evaluateTargets(AppData(meters = mutableListOf(m)), d("2026-12-20"))
        assertEquals(1, st.size)
        assertEquals("exceeded", st[0].state)
    }
    private fun m(id: Long, name: String, serial: String) = Meter(
        id = id, name = name, kind = "electricity", serial = serial, meterType = "digital",
    )

    @Test fun serialMatchingExactAndConfusable() {
        val meters = listOf(m(1, "Casa A", "DEMO852"), m(2, "Casa B", "DEMO853"), m(4, "Solar", "DEMO866"))
        val exact = matchSerialText("MIAL CFE DEMO852 *DEMO852 F623*", meters)
        assertEquals(1L, exact.confidentMeterId)
        assertEquals(SerialMatchKind.EXACT, exact.guesses[0].kind)
        val confusable = matchSerialText("DEMOB53 F623", meters)
        assertEquals(2L, confusable.confidentMeterId)
        assertEquals(SerialMatchKind.CONFUSABLE, confusable.guesses[0].kind)
        val jag = matchSerialText("*DEMOB66*", meters)
        assertEquals(4L, jag.confidentMeterId)
    }

    @Test fun serialMatchingAmbiguousAndMissing() {
        val meters = listOf(m(1, "Casa A", "DEMO852"), m(2, "Casa B", "DEMO853"), m(3, "Casa C", "DEMO854"))
        val short = matchSerialText("DEMO85", meters)
        assertEquals(null, short.confidentMeterId)
        assertTrue(short.ambiguous)
        val two = matchSerialText("DEMO852 y DEMO853", meters)
        assertEquals(null, two.confidentMeterId)
        assertTrue(two.ambiguous)
        val none = matchSerialText("MEDIDOR DE kWh 120V 60Hz", meters)
        assertEquals(null, none.confidentMeterId)
    }

    @Test fun serialMatchingWaterNumbers() {
        val meters = listOf(
            m(5, "Agua A", "12345678").copy(kind = "water"),
            m(6, "Agua B", "25-98765432").copy(kind = "water"),
        )
        assertEquals(6L, matchSerialText("Medidor 25-98765432 m3", meters).confidentMeterId)
        assertEquals(5L, matchSerialText("12345678", meters).confidentMeterId)
    }

    @Test fun serialMatchingIgnoresOptionalCfePrefix() {
        val storedCore = listOf(m(1, "Casa A", "DEMO852"))
        assertEquals(1L, matchSerialText("CM F623 CFE DEMO852 CL 22NU", storedCore).confidentMeterId)
        assertEquals(1L, matchSerialText("CFEDEMO852 F623", storedCore).confidentMeterId)
        assertEquals(1L, matchSerialText("CFE-DEMO852", storedCore).confidentMeterId)
        val storedFull = listOf(m(1, "Casa A", "CFE DEMO852"))
        for (text in listOf("CM F623 CFE DEMO852 CL 22NU", "CFEDEMO852 F623", "CFE-DEMO852", "DEMO852")) {
            assertEquals(1L, matchSerialText(text, storedFull).confidentMeterId)
        }
        val near = matchSerialText("CFE DEMO853", storedCore)
        assertEquals(null, near.confidentMeterId)
        assertTrue(near.guesses.all { it.meterId != 1L || it.score < 96 })
    }

    @Test fun suggestSerialFromTextForNewMeter() {
        assertEquals(
            "CFE ABC123",
            suggestSerialFromText("MIAL MEDIDOR DE kWh - kvarh Q1 CP-20SE-12S CM F623 CFE ABC123 CL 22NU").firstOrNull(),
        )
        assertEquals("CFE ABC852", suggestSerialFromText("JSE-125 VH8B52 F623 20N *ABC852 F623 22NY").firstOrNull())
        assertEquals("CFE ABC987", suggestSerialFromText("CFEABC987 F623 22NU").firstOrNull())
        val water = suggestSerialFromText("ARAD PD NOM 15mm 12345678 Rr 30")
        assertTrue(water.contains("12345678"))
        assertTrue(suggestSerialFromText("KVARH MEDIDOR 120V 60Hz EXAC").isEmpty())
    }

    @Test fun spreadsheetCsvExportsAttachmentLayoutAndImportsBack() {
        val data = AppData()
        val e = Store.addMeter(data, "Casa Electricidad", "electricity", "CFE ABC123", null, "digital", 0, null)
        val w = Store.addMeter(data, "Agua 25-15209999 (ARAD)", "water", "25-15209999", null, "mechanical", 3, null)
        val er = Store.defaultRegister(e)!!
        val wr = Store.defaultRegister(w)!!
        Store.upsertReading(data, er, "2026-12-18", 16191.0, "manual", null, null)
        Store.upsertReading(data, er, "2026-12-19", 16192.0, "manual", null, null)
        Store.upsertReading(data, wr, "2026-12-18", 6262.0, "manual", null, null)
        val csv = csvExport(data)
        assertEquals("Date,ABC123,Agua 25-15209999\n2026-12-18,16191,6262\n2026-12-19,16192,\n", csv)

        val imported = csvImport(data, "Date,ABC123,Agua 25-15209999\n2026-12-20,16195,6271\n2026-12-21,16197,\n")
        assertEquals(3, imported.readings)
        assertEquals(0, imported.metersCreated)
        assertEquals(0, imported.skipped)
        assertEquals(2, data.meters.size)
        assertEquals(16195.0, er.readings.first { it.date == "2026-12-20" }.value, 0.001)
        assertEquals(6271.0, wr.readings.first { it.date == "2026-12-20" }.value, 0.001)
        assertEquals(4, er.readings.size)

        val fresh = AppData()
        val created = csvImport(fresh, csv)
        assertEquals(2, created.metersCreated)
        assertEquals(3, created.readings)
        assertEquals(2, fresh.meters.size)
    }

    @Test fun meterGroupsPreservePresetsAndCustomValues() {
        val data = AppData()
        val firstPreset = METER_GROUPS.first()
        val m1 = Store.addMeter(data, "Medidor A", "electricity", null, null, "digital", 0, null)
        val m2 = Store.addMeter(data, "Medidor B", "water", null, firstPreset, "mechanical", 3, null)
        val m3 = Store.addMeter(data, "Medidor C", "electricity", null, "Grupo propio", "digital", 0, null)
        val opts = meterGroupOptions(data)
        assertEquals(UNGROUPED, opts.first())
        assertTrue(opts.contains(firstPreset))
        assertTrue(opts.contains("Grupo propio"))
        val activeGroups = orderedActiveGroups(data.meters, data.groups)
        assertEquals(listOf(firstPreset, "Grupo propio", UNGROUPED), activeGroups)
        assertEquals(firstPreset, groupName(m2))
        assertEquals(UNGROUPED, groupName(m1))
        assertEquals("Grupo propio", groupName(m3))
    }

    @Test fun deleteMeterUnlinksPhotosAndReadings() {
        val data = AppData()
        val m = Store.addMeter(data, "Medidor temporal", "electricity", "ABC123", "Casa", "digital", 0, null)
        val reg = Store.defaultRegister(m)!!
        Store.upsertReading(data, reg, "2026-12-20", 100.0, "manual", null, null)
        val photo = PhotoAsset(1, "foto.jpg", "x.jpg", "sha", importedAt = nowIso(), byteSize = 1, meterId = m.id, registerId = reg.id, readingDate = "2026-12-20")
        data.photos.add(photo)
        deleteMeter(data, m)
        assertEquals(0, data.meters.size)
        assertEquals(null, photo.meterId)
        assertEquals(null, photo.registerId)
        assertEquals(null, photo.readingDate)
    }

    @Test fun groupCrudRenamesAndUnassignsMeters() {
        val data = AppData(groups = mutableListOf("Casa", "Oficina"))
        val m1 = Store.addMeter(data, "Medidor A", "electricity", null, "Casa", "digital", 0, null)
        val m2 = Store.addMeter(data, "Medidor B", "water", null, "Oficina", "mechanical", 3, null)
        assertEquals("Ya existe un grupo con ese nombre", addGroup(data, "casa"))
        assertNull(addGroup(data, "  Jardín  "))
        assertTrue(data.groups.contains("Jardín"))
        assertNull(renameGroup(data, "Casa", "Casa Nueva"))
        assertEquals("Casa Nueva", m1.location)
        assertTrue(data.groups.contains("Casa Nueva") && !data.groups.contains("Casa"))
        assertEquals("Oficina", m2.location)
        assertEquals("Ya existe un grupo con ese nombre", renameGroup(data, "Oficina", "Casa Nueva"))
        deleteGroup(data, "Casa Nueva")
        assertFalse(data.groups.contains("Casa Nueva"))
        assertNull(m1.location)
        assertEquals("Oficina", m2.location)
    }

    @Test fun buildBundleExcludesAuditPhotos() {
        val data = AppData(groups = mutableListOf("Casa"))
        val e = Store.addMeter(data, "Casa Luz", "electricity", "CFE ABC123", "Casa", "digital", 0, null)
        val er = Store.defaultRegister(e)!!
        Store.upsertReading(data, er, "2026-12-18", 100.0, "photo", null, null)
        data.photos.add(PhotoAsset(9, "foto.jpg", "abc.jpg", "sha", importedAt = nowIso(), byteSize = 10, meterId = e.id, registerId = er.id, readingDate = "2026-12-18"))
        val bundle = Store.buildBundle(data)
        assertFalse(bundle.has("photos"))
        assertEquals(1, bundle.getJSONArray("meters").length())
        assertEquals(1, bundle.getJSONArray("groups").length())
    }
}
