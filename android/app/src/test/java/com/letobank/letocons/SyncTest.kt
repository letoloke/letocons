package com.letobank.letocons

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SyncTest {
    @Test fun normalizesServerUrl() {
        assertEquals("http://192.168.1.5:8788", normalizeSyncUrl("192.168.1.5:8788/"))
        assertEquals("http://192.168.1.5:8788", normalizeSyncUrl(" http://192.168.1.5:8788/// "))
        assertEquals("https://example.test", normalizeSyncUrl("https://example.test/"))
        assertEquals("", normalizeSyncUrl("   "))
    }

    @Test fun parsesPairingLink() {
        val pair = parseSyncPairingLink("letocons://connect?url=http%3A%2F%2F192.168.1.5%3A8788&token=abc%20123")
        assertEquals("http://192.168.1.5:8788" to "abc 123", pair)
        val raw = parseSyncPairingLink("letocons://connect?url=192.168.1.5:8788&token=secret-token")
        assertEquals("http://192.168.1.5:8788" to "secret-token", raw)
        assertNull(parseSyncPairingLink("https://example.test/connect?url=x&token=y"))
        assertNull(parseSyncPairingLink("letocons://connect?url=&token="))
        assertNull(parseSyncPairingLink("letocons://connect"))
    }
}
