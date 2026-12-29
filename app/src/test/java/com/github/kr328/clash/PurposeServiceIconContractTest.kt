package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.PurposeIconCatalog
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

    private fun service(kind: LocalPurposeKind) = PurposeIconCatalog.resolve(kind, kind.wireName)
    private fun site(host: String) = PurposeIconCatalog.resolve(null, "website:$host")

    @Test fun everyServiceAndDefaultHasOneStableOfflineIcon() {
        val kinds = LocalPurposeKind.values()
        val icons = kinds.map(::service)
        assertEquals(92, icons.size)
        assertEquals(92, icons.toSet().size)
        for (kind in kinds) {
            val icon = service(kind)
            assertSame(icon, PurposeIconCatalog.resolve(kind, "website:unrelated.org"))
            assertEquals(kind in listOf(LocalPurposeKind.AI, LocalPurposeKind.Streaming),
                icon.style == PurposeIconCatalog.Style.Mono)
        }
        assertTrue(source.contains("View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS"))
        assertTrue(source.contains("isClickable = false"))
        assertTrue(source.contains("isFocusable = false"))
        val imports = source.lineSequence().filter { it.startsWith("import ") }.toList()
        assertFalse(imports.any { it.contains("java.net.") || it.contains("okhttp") ||
            it.contains("android.content.pm.") || it.contains("android.webkit.") })
    }

    @Test fun websiteIconsUseOnlyCanonicalHostsAndDeclaredSuffixes() {
        assertSame(service(LocalPurposeKind.Google), site("google.com"))
        assertSame(service(LocalPurposeKind.Gemini), site("gemini.google.com"))
        assertSame(service(LocalPurposeKind.OpenAI), site("chatgpt.com"))
        assertSame(service(LocalPurposeKind.OpenAI), site("api.openai.com"))
        assertSame(service(LocalPurposeKind.DeepSeek), site("chat.deepseek.com"))
        assertSame(service(LocalPurposeKind.TencentVideo), site("v.qq.com"))
        assertSame(service(LocalPurposeKind.QQMusic), site("y.qq.com"))
        assertSame(service(LocalPurposeKind.TencentSocial), site("mp.weixin.qq.com"))
        val unknown = site("example.org")
        for (host in listOf("qq.com", "mail.qq.com", "163.com", "notopenai.com",
            "google.com.example.org", "test.gemini.google.com", "unknown.google.com",
            "github.com.", "x.com/path", "GITHUB.COM", "evil@github.com")) {
            assertSame(host, unknown, site(host))
        }
        assertSame(unknown, PurposeIconCatalog.resolve(null, "github.com"))
        assertSame(unknown, PurposeIconCatalog.resolve(null, ""))
        assertEquals(PurposeIconCatalog.Style.Mono, unknown.style)
    }

    @Test fun productSitesKeepTheirOwnArtworkWhenRowsAreReused() {
        val products = listOf("mail.google.com", "maps.google.com", "drive.google.com",
            "play.google.com", "outlook.com", "icloud.com", "im.qq.com", "qzone.qq.com",
            "taobao.com", "tmall.com", "1688.com", "dianping.com")
        val icons = products.map(::site)
        assertEquals(products.size, icons.toSet().size)
        assertTrue(icons.none { it in LocalPurposeKind.values().map(::service) })
        assertSame(site("tmall.com"), site("shop.tmall.com"))
        assertSame(site("im.qq.com"), site("download.im.qq.com"))
        assertNotSame(site("mail.google.com"), site("other.mail.google.com"))
        assertNotSame(site("example.org"), site("qqmusic.y.qq.com"))
        assertTrue(source.contains("imageTintList = if (artwork.style == Style.Mono) ink else null"))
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
        assertTrue(source.contains("R.color.color_light_subtle_pill"))
        for (kind in listOf(LocalPurposeKind.Migu, LocalPurposeKind.MangoTV, LocalPurposeKind.Huawei)) {
            assertEquals(PurposeIconCatalog.Style.Logo, service(kind).style)
        }
    }
}
