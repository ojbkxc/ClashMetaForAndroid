package com.github.kr328.clash.common.region

import java.io.File
import org.junit.Assert.*
import org.junit.Test

/** Exact existing Android-common/JVM oracle, not a second Kotlin parser. */
class PortableRegionModelTest {
    @Test fun generatedTableMatchesActualRegionAuthority() {
        val path = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
            .map { File(it, "platform/rust-shared/region-model-v1.tsv") }
            .firstOrNull { it.isFile } ?: error("portable region model missing")
        val country = linkedMapOf<String, MutableList<String>>()
        val presets = linkedMapOf<String, MutableList<String>>()
        val fold = mutableMapOf<Int, Int>()
        var fixtures = 0
        path.forEachLine(Charsets.UTF_8) { line ->
            if (line.startsWith("#")) return@forEachLine
            val parts = line.split('\t')
            when (parts[0]) {
                "C" -> country.getOrPut(parts[1]) { mutableListOf() }.add(parts[2])
                "P" -> presets.getOrPut(parts[1]) { mutableListOf() }.add(parts[2])
                "F" -> assertNull(fold.put(parts[1].toInt(), parts[2].toInt()))
                "O" -> {
                    assertEquals("broad " + parts[1], parts[2],
                        RouteRegionPreset.matchingRegionIds(parts[1]).joinToString(","))
                    assertEquals("automatic " + parts[1], parts[3],
                        RouteRegionPreset.classifyAutomatic(parts[1]).orEmpty())
                    fixtures++
                }
                else -> error("unexpected model row")
            }
        }
        assertEquals(RouteRegionPreset.regionIdsInOrder(), country.keys.toList())
        for ((id, terms) in country) {
            assertEquals("country terms $id", RouteRegionPreset.explicitCountryTerms(id), terms)
            val pattern = RouteRegionPreset.patternForRegionId(id)!!
            val expected = if (RouteRegionPreset.values().any {
                it != RouteRegionPreset.All && it.pattern == pattern
            }) pattern.split('|') else emptyList()
            assertEquals("preset terms $id", expected, presets[id].orEmpty())
        }
        for (n in 0..65535) {
            val c = n.toChar()
            assertEquals("fold $n", c.uppercaseChar().lowercaseChar().code, fold[n] ?: n)
        }
        assertTrue(fixtures >= 30)
    }
}
