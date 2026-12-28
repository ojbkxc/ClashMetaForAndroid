package com.github.kr328.clash.service

import com.github.kr328.clash.core.model.ConfigurationOverride
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.*
import org.junit.Test

class NodeDnsOverrideSerializationTest {
    private val codec = Json {
        ignoreUnknownKeys = true
        encodeDefaults = false
    }
    private val key = "proxy-server-nameserver"

    private fun decode(text: String) = codec.decodeFromString(ConfigurationOverride.serializer(), text)
    private fun encode(value: ConfigurationOverride) =
        codec.parseToJsonElement(codec.encodeToString(ConfigurationOverride.serializer(), value)).jsonObject

    @Test fun automaticIsOmittedEvenWhenOtherDnsSettingsChange() {
        val configuration = decode("""{"dns":{"ipv6":true}}""")
        assertEquals(ConfigurationOverride.Dns.AutomaticNodeResolvers, configuration.dns.proxyServerNameserver)
        assertFalse(encode(configuration)["dns"]!!.jsonObject.containsKey(key))
        assertFalse(encode(ConfigurationOverride()).containsKey("dns"))
    }

    @Test fun forcedEncryptedAndProfileOptOutRemainDistinct() {
        val configuration = ConfigurationOverride()
        configuration.dns.proxyServerNameserver = ConfigurationOverride.Dns.EncryptedNodeResolvers
        val encrypted = encode(configuration)["dns"]!!.jsonObject
        assertTrue(encrypted.containsKey(key))
        assertEquals(ConfigurationOverride.Dns.EncryptedNodeResolvers,
            decode(encode(configuration).toString()).dns.proxyServerNameserver)
        configuration.dns.proxyServerNameserver = null
        assertEquals(JsonNull, encode(configuration)["dns"]!!.jsonObject[key])
        assertNull(decode(encode(configuration).toString()).dns.proxyServerNameserver)
    }

    @Test fun existingNullEmptyAndCustomValuesRoundTrip() {
        for (input in listOf("null", "[]", """["tls://192.0.2.1:853"]""")) {
            val original = decode("""{"dns":{"proxy-server-nameserver":$input}}""")
            val roundTrip = decode(encode(original).toString())
            assertEquals(original.dns.proxyServerNameserver, roundTrip.dns.proxyServerNameserver)
            assertTrue(encode(roundTrip)["dns"]!!.jsonObject.containsKey(key))
        }
    }
}
