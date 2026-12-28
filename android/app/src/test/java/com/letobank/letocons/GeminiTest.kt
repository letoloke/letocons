package com.letobank.letocons

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GeminiTest {
    @Test fun normalizesReadings() {
        assertEquals("012345", normalizeAiReading("01 2345 kWh"))
        assertEquals("1234.5", normalizeAiReading("1.234,5"))
        assertEquals("1234.5", normalizeAiReading("1,234.5"))
        assertEquals("12.5", normalizeAiReading("12,5"))
        assertNull(normalizeAiReading(""))
        assertNull(normalizeAiReading("sin lectura"))
        assertNull(normalizeAiReading("1234567890123"))
    }

    @Test fun parsesFencedAnalysisAndDerivesRegisterRole() {
        val txt = """```json
        {"serial":"CFE ABC123","reading":"012345","register_code":"23","register_role":"","meter_kind":"electricity","meter_type":"bidirectional","confidence":"high","explanation":"LCD claro"}
        ```"""
        val a = parseGeminiAnalysisText(txt)!!
        assertEquals("CFE ABC123", a.serial)
        assertEquals("012345", a.reading)
        assertEquals("23", a.registerCode)
        assertEquals("export", a.registerRole)
        assertEquals("electricity", a.meterKind)
        assertEquals("high", a.confidence)
        assertTrue(a.explanation.contains("LCD"))
    }

    @Test fun parsesGeminiHttpBody() {
        val body = """{"candidates":[{"content":{"parts":[{"text":"{\"serial\":\"12345678\",\"reading\":\"12.5\",\"register_code\":\"\",\"register_role\":\"\",\"meter_kind\":\"water\",\"meter_type\":\"mechanical\",\"confidence\":\"medium\",\"explanation\":\"ok\"}"}]}}]}"""
        val a = parseGeminiHttpBody(body)!!
        assertEquals("12345678", a.serial)
        assertEquals("12.5", a.reading)
        assertEquals("water", a.meterKind)
        assertEquals("mechanical", a.meterType)
    }
    @Test fun migratesLegacyModelToCurrentDefault() {
        assertEquals("gemini-3.5-flash-lite", normalizeGeminiModel("gemini-2.5-flash"))
        assertEquals("gemini-3.5-flash-lite", normalizeGeminiModel("models/gemini-2.5-flash"))
        assertEquals("gemini-3.5-flash-lite", normalizeGeminiModel("  "))
        assertEquals("gemini-custom", normalizeGeminiModel("models/gemini-custom"))
    }

}
