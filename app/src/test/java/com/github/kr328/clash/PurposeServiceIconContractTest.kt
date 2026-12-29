package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalPurposeKind
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import kotlin.math.pow

/** Static resource contract; a successful test is not an Android rendering test. */
class PurposeServiceIconContractTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val res = repo.resolve("design/src/main/res")
    private val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/component/PurposeServiceIcon.kt")
        .readText()
    private val androidNamespace = "http://schemas.android.com/apk/res/android"

    @Test fun everyServiceAndDefaultHasOneStableOfflineIcon() {
        val mappings = Regex("""LocalPurposeKind\.(\w+)\s*->\s*(badge|glyph)\(([^)]+)\)""")
            .findAll(source).map { it.groupValues.drop(1) }.toList()
        val kinds = LocalPurposeKind.values().map { it.name }.toSet()
        assertEquals(92, kinds.size)
        assertEquals(kinds, mappings.map { it[0] }.toSet())
        assertEquals(kinds.size, mappings.size)
        val badges = mappings.filter { it[1] == "badge" }.map { it[2].trim('"') }
        assertEquals(badges.size, badges.toSet().size)
        assertTrue(badges.all { it.matches(Regex("[A-Z0-9+]{1,3}")) })
        val glyphs = mappings.filter { it[1] == "glyph" }.associate { it[0] to it[2] }
        val expected = mapOf("AI" to "R.drawable.ic_purpose_ai",
            "Streaming" to "R.drawable.ic_purpose_video", "GitHub" to "R.drawable.ic_github") +
            brands.associateWith { "R.drawable.ic_purpose_brand_${it.lowercase(java.util.Locale.ROOT)}" }
        assertEquals(expected, glyphs)
        assertTrue(source.contains("null -> glyph(R.drawable.ic_purpose_website)"))
        assertTrue(source.contains("View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS"))
        assertTrue(source.contains("isClickable = false"))
        assertTrue(source.contains("isFocusable = false"))
        val imports = source.lineSequence().filter { it.startsWith("import ") }.toList()
        assertFalse(imports.any { it.contains("java.net.") || it.contains("okhttp") ||
            it.contains("android.content.pm.") || it.contains("android.webkit.") })
    }

    private val brands = listOf("Baidu", "Claude", "DeepSeek", "Gemini", "Grok", "OpenAI", "Qwen", "Zhipu")

    @Test fun brandIconsArePackagedVectorsWithAttributionNotPretendMonograms() {
        val parser = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        for (brand in brands) {
            val name = "ic_purpose_brand_${brand.lowercase(java.util.Locale.ROOT)}"
            val asset = res.resolve("drawable/$name.xml")
            assertTrue("Missing local brand vector: $name", asset.isFile)
            val vector = parser.newDocumentBuilder().parse(asset).documentElement
            assertEquals("vector", vector.tagName)
            assertTrue(vector.getElementsByTagName("path").length > 0)
        }
        val attribution = repo.resolve("design/src/main/assets/licenses/purpose-service-icons.txt").readText()
        assertTrue(attribution.contains("MIT License"))
        assertTrue(attribution.contains("LobeHub"))
    }

    /**
     * SVG permits adjacent arc flags (e.g. 0 01.476), but Android's
     * path parser can consume them as one number and receive six instead of
     * seven arc arguments. Brand vectors use explicit whitespace-separated
     * commands and every individual numeric argument to avoid this ambiguity.
     */
    @Test fun everyBrandPathUsesUnambiguousAndroidCommandArity() {
        val arity = mapOf('M' to 2, 'L' to 2, 'H' to 1, 'V' to 1, 'C' to 6,
            'S' to 4, 'Q' to 4, 'T' to 2, 'A' to 7, 'Z' to 0)
        val parser = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        for (brand in brands) {
            val name = "ic_purpose_brand_${brand.lowercase(java.util.Locale.ROOT)}"
            val paths = parser.newDocumentBuilder().parse(res.resolve("drawable/$name.xml"))
                .getElementsByTagName("path")
            for (i in 0 until paths.length) {
                val data = (paths.item(i) as org.w3c.dom.Element).getAttributeNS(androidNamespace, "pathData")
                var command: Char? = null
                val args = mutableListOf<String>()
                fun checkSegment() {
                    val cmd = command ?: return
                    val count = arity.getValue(cmd)
                    val valid = if (count == 0) args.isEmpty() else args.isNotEmpty() && args.size % count == 0
                    assertTrue("$name command $cmd has ${args.size} arguments", valid)
                    if (cmd == 'A') {
                        args.chunked(7).forEach { arc ->
                            assertTrue("$name ambiguous arc flags", arc[3] in setOf("0", "1") &&
                                arc[4] in setOf("0", "1"))
                        }
                    }
                }
                val tokens = data.trim().split(Regex("""\s+"""))
                assertTrue("$name must begin with a move", tokens.first().uppercase() == "M")
                for (token in tokens) {
                    val cmd = token.singleOrNull()?.uppercaseChar()?.takeIf { it in arity }
                    if (cmd != null) {
                        checkSegment()
                        args.clear()
                        command = cmd
                    } else {
                        assertTrue("$name invalid numeric token $token", command != null &&
                            token.toDoubleOrNull()?.isFinite() == true)
                        args += token
                    }
                }
                checkSegment()
            }
        }
    }

    @Test fun linePictogramsAreLocalVectorsAndGithubUsesTheExistingAsset() {
        val parser = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val names = listOf("ic_purpose_ai", "ic_purpose_video", "ic_purpose_website", "ic_github")
        for (name in names) {
            val file = res.resolve("drawable/$name.xml")
            assertTrue(file.isFile)
            val vector = parser.newDocumentBuilder().parse(file).documentElement
            assertEquals("vector", vector.tagName)
            val paths = vector.getElementsByTagName("path")
            assertTrue(paths.length > 0)
            if (name.startsWith("ic_purpose_")) {
                assertEquals("24", vector.getAttributeNS(androidNamespace, "viewportWidth"))
                assertEquals("24", vector.getAttributeNS(androidNamespace, "viewportHeight"))
                for (i in 0 until paths.length) {
                    val path = paths.item(i) as org.w3c.dom.Element
                    assertTrue(path.getAttributeNS(androidNamespace, "pathData").isNotBlank())
                    assertEquals("1.7", path.getAttributeNS(androidNamespace, "strokeWidth"))
                    assertEquals("@android:color/transparent", path.getAttributeNS(androidNamespace, "fillColor"))
                }
            }
        }
    }

    @Test fun decorativeTileUsesReadableThemeContrastInBothModes() {
        val palette = DocumentBuilderFactory.newInstance().newDocumentBuilder()
            .parse(res.resolve("values/colors.xml")).getElementsByTagName("color")
        val colors = (0 until palette.length).associate { i ->
            val element = palette.item(i) as org.w3c.dom.Element
            element.getAttribute("name") to element.textContent.trim()
        }
        fun luminance(hex: String): Double {
            val rgb = hex.removePrefix("#")
            fun linear(i: Int): Double {
                val channel = rgb.substring(i, i + 2).toInt(16) / 255.0
                return if (channel <= 0.04045) channel / 12.92 else ((channel + 0.055) / 1.055).pow(2.4)
            }
            return .2126 * linear(0) + .7152 * linear(2) + .0722 * linear(4)
        }
        for (mode in listOf("light", "dark")) {
            val text = luminance(colors.getValue("color_${mode}_text_primary"))
            val surface = luminance(colors.getValue("color_${mode}_subtle_pill"))
            assertTrue((maxOf(text, surface) + .05) / (minOf(text, surface) + .05) >= 4.5)
        }
        assertTrue(source.contains("com.google.android.material.R.attr.colorOnSurface"))
        assertTrue(source.contains("R.attr.colorSubtlePill"))
        assertTrue(source.contains("setTextSize(TypedValue.COMPLEX_UNIT_DIP"))
    }
}
