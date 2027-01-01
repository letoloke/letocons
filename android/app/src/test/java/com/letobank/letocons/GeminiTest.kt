package com.letobank.letocons

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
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

    @Test fun parsesOpenRouterHttpBody() {
        val body = """{"choices":[{"message":{"role":"assistant","content":"```json\n{\"serial\":\"CFE XYZ789\",\"reading\":\"009876\",\"register_code\":\"1\",\"register_role\":\"\",\"meter_kind\":\"electricity\",\"meter_type\":\"bidirectional\",\"confidence\":\"high\",\"explanation\":\"ok\"}\n```"}}]}"""
        val a = parseOpenRouterHttpBody(body)!!
        assertEquals("CFE XYZ789", a.serial)
        assertEquals("009876", a.reading)
        assertEquals("consumption", a.registerRole)
        assertEquals("electricity", a.meterKind)
    }

    @Test fun onlyAllowsOpenRouterFreeModels() {
        assertTrue(isOpenRouterFreeModel("google/gemma-4-31b-it:free"))
        assertTrue(isOpenRouterFreeModel("openrouter/free"))
        assertTrue(!isOpenRouterFreeModel("openai/gpt-4o"))
        assertTrue(!isOpenRouterFreeModel(""))
        assertEquals(OPENROUTER_DEFAULT_MODEL, normalizeOpenRouterModel(""))
        assertNotNull(validateAiSettings("openrouter", "", "", "sk-or-test", "openai/gpt-4o"))
        assertNull(validateAiSettings("openrouter", "", "", "sk-or-test", "google/gemma-4-31b-it:free"))
        assertNull(validateAiSettings("gemini", "g-key", "gemini-3.5-flash-lite", "", OPENROUTER_DEFAULT_MODEL))
    }

}
