package com.github.kr328.clash.core.rust

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.Callable
import java.util.concurrent.Executors

class RustModeOverrideStoreTest {
    @get:Rule val folder = TemporaryFolder()

    private fun file(): File = folder.root.resolve("clash/override.json")
    private fun legacy(raw: String): File = file().apply {
        parentFile!!.mkdirs()
        writeText(raw)
    }

    @Test fun existingGoModeFileAndProcessLocalSessionPrecedenceRemainEquivalent() {
        val old = "{ \"mode\" : \"global\" }\n"
        val path = legacy(old)
        val store = RustModeOverrideStore(path)
        assertEquals(old,store.read(true))
        assertEquals("{}",store.read(false))
        assertEquals("global",store.effectiveMode())
        val changes = mutableListOf<String>()
        store.patch(false,"""{"mode":"rule"}"""){ changes += it }
        assertEquals(listOf("rule"),changes)
        assertEquals("rule",store.effectiveMode())
        assertEquals(old,path.readText()) // session never writes disk
        val restarted = RustModeOverrideStore(path)
        assertEquals("global",restarted.effectiveMode())
        assertEquals("{}",restarted.read(false))
        store.clear(false)
        assertEquals("global",store.effectiveMode())
        store.patch(true,"""{"mode":"rule"}"""){ fail("persisted preference dispatched live") }
        assertEquals("""{"mode":"rule"}""",path.readText())
        assertEquals("rule",restarted.effectiveMode())
        store.clear(true)
        assertFalse(path.exists())
        assertEquals("",store.effectiveMode())
    }

    @Test fun rejectedOrUnverifiedActualModeNeverCommitsNewSession() {
        val path = legacy("""{"mode":"global"}""")
        val store = RustModeOverrideStore(path)
        store.patch(false,"""{"mode":"rule"}"""){}
        val attempts = mutableListOf<String>()
        assertThrows(IllegalStateException::class.java) {
            store.patch(false,"""{"mode":"global"}"""){
                attempts += it
                error("synthetic unverified mode readback")
            }
        }
        assertEquals(listOf("global"),attempts)
        assertEquals("""{"mode":"rule"}""",store.read(false))
        assertEquals("rule",store.effectiveMode())
        assertEquals("""{"mode":"global"}""",path.readText())
        store.patch(false,"{}"){fail("empty override dispatched mode")}
        assertEquals("global",store.effectiveMode())
    }

    @Test fun unsupportedLegacySettingsRemainByteForByteAndAreNotReplaced() {
        val original = """{"mode":"rule","dns":{"enable":true},"secret":"synthetic"}"""
        val path = legacy(original)
        val store = RustModeOverrideStore(path)
        // Existing editor read semantics may display this object, but it
        // cannot authorize an effective Rust mode or overwrite its fields.
        assertEquals(original,store.read(true))
        assertThrows(IllegalArgumentException::class.java){store.effectiveMode()}
        for(persist in listOf(true,false)) {
            assertThrows(IllegalArgumentException::class.java) {
                store.patch(persist,"""{"mode":"global"}"""){fail("unsupported legacy setting dispatched")}
            }
        }
        assertThrows(IllegalArgumentException::class.java){store.clear(true)}
        store.clear(false) // safe teardown of a process-local session
        assertEquals(original,path.readText())
    }

    @Test fun missingAndMalformedFilesAreDistinctAndCorruptBytesAreNotOverwritten() {
        val path = file()
        val store = RustModeOverrideStore(path)
        assertEquals("",store.effectiveMode())
        store.patch(true,"""{"mode":"global"}"""){fail("unexpected controller")}
        assertEquals("global",store.effectiveMode())
        for (bad in listOf(
            byteArrayOf(-1, 0, 1), "{} trailing".toByteArray(), "null".toByteArray(),
            " ".repeat(65537).toByteArray()
        )) {
            path.writeBytes(bad)
            assertThrows(IllegalStateException::class.java){store.effectiveMode()}
            assertThrows(IllegalStateException::class.java){store.patch(true,"{}"){fail("unexpected controller")}}
            assertThrows(IllegalStateException::class.java){store.clear(true)}
            assertArrayEquals(bad,path.readBytes())
        }
    }

    @Test fun failedAtomicReplacementOrMissingReadbackPreservesOldFileAndNoTempOrLeak() {
        val path = legacy("""{"mode":"rule"}""")
        for (behavior in listOf<(File,File)->Boolean>(
            { _, _ -> false },
            { _, _ -> throw IOException("synthetic private path or credential") },
            { _, _ -> true }, // "success" without actual replacement
        )) {
            val store = RustModeOverrideStore(path,behavior)
            val error = assertThrows(IllegalStateException::class.java) {
                store.patch(true,"""{"mode":"global"}"""){fail("persisted preference dispatched")}
            }
            assertFalse(error.message.orEmpty().contains("synthetic"))
            assertEquals("""{"mode":"rule"}""",path.readText())
            assertEquals(listOf("override.json"),path.parentFile!!.list()!!.toList())
        }
    }

    @Test fun symlinkCannotBecomePreferenceReadOrWrite() {
        val secret = folder.newFile("unrelated-private.txt").apply { writeText("""{"mode":"rule"}""") }
        val path = file()
        path.parentFile!!.mkdirs()
        Files.createSymbolicLink(path.toPath(),secret.toPath())
        val store = RustModeOverrideStore(path)
        assertThrows(IllegalStateException::class.java){store.read(true)}
        assertThrows(IllegalStateException::class.java){store.patch(true,"{}"){}}
        assertThrows(IllegalStateException::class.java){store.clear(true)}
        assertEquals("""{"mode":"rule"}""",secret.readText())
        assertTrue(Files.isSymbolicLink(path.toPath()))
    }

    @Test fun redirectedPrivateDirectoryNeverReceivesModeOperations() {
        val other = folder.newFolder("other")
        val foreign = other.resolve("override.json").apply { writeText("""{"mode":"global"}""") }
        val path = file()
        Files.createSymbolicLink(path.parentFile!!.toPath(), other.toPath())
        val store = RustModeOverrideStore(path)
        assertThrows(IllegalStateException::class.java) { store.effectiveMode() }
        assertThrows(IllegalStateException::class.java) { store.patch(true, "{}") {} }
        assertThrows(IllegalStateException::class.java) { store.clear(true) }
        assertEquals("""{"mode":"global"}""", foreign.readText())
        assertTrue(foreign.delete())
        assertThrows(IllegalStateException::class.java) { store.patch(true, "{}") {} }
        assertTrue(other.list()!!.isEmpty())
    }

    @Test fun trustedFilesRootCanBeAnAndroidPathAlias() {
        val actual = folder.newFolder("files")
        val alias = folder.root.resolve("alias")
        Files.createSymbolicLink(alias.toPath(), actual.toPath())
        val store = RustModeOverrideStore(alias.resolve("clash/override.json"))
        store.patch(true, """{"mode":"rule"}""") {}
        assertEquals("rule", store.effectiveMode())
        assertTrue(actual.resolve("clash/override.json").isFile)
    }

    @Test fun rejectsAmbiguousOrUnsupportedModeWithoutAcceptingNewDefaults() {
        for(raw in listOf(
            """{"mode":"rule","mode":"global"}""",
            """{"mode":null}""","""{"mode":"direct"}""","""{"mode":"script"}""",
            """{"mode":"rule","port":443}""","""{"mode":1}""","[]","{}{}"
        )) assertThrows(IllegalArgumentException::class.java){RustModeOverrideStore.checkedMode(raw)}
        assertEquals("rule",RustModeOverrideStore.checkedMode("{ \"mo\\u0064e\": \"rule\" }"))
        assertEquals("",RustModeOverrideStore.checkedMode(" { } "))
    }

    @Test fun synchronizedReadersNeverSeePartialPersistedWrites() {
        val path = legacy("""{"mode":"rule"}""")
        val store = RustModeOverrideStore(path)
        val pool = Executors.newFixedThreadPool(4)
        try {
            val tasks = (0 until 4).map { i ->
                pool.submit(Callable {
                    repeat(30) {
                        val mode = if ((it+i)%2 == 0) "rule" else "global"
                        store.patch(true,"""{"mode":"$mode"}"""){}
                        assertTrue(store.effectiveMode() in setOf("rule","global"))
                    }
                    true
                })
            }
            assertTrue(tasks.all { it.get() })
        } finally { pool.shutdownNow() }
        assertEquals(listOf("override.json"),path.parentFile!!.list()!!.toList())
    }

    @Test fun adapterUsesLocalStoreForRustAndPreservesExplicitGoBridgeBranch() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("core/src/main/java/com/github/kr328/clash/core/Clash.kt").isFile }
        val core = repo.resolve("core/src/main/java/com/github/kr328/clash/core")
        val clash = core.resolve("Clash.kt").readText()
        val read = clash.substringAfter("fun queryOverride(").substringBefore("fun patchOverride(")
        assertTrue(read.contains("if (isRust) RustModeOverrides.store.read"))
        assertTrue(read.contains("else Bridge.nativeReadOverride"))
        val patch = clash.substringAfter("fun patchOverride(").substringBefore("fun clearOverride(")
        assertTrue(patch.indexOf("return RustModeOverrides.store.patch") < patch.indexOf("Bridge.nativeWriteOverride"))
        assertTrue(patch.contains("RustEngineRuntime.setModeIfRunning"))
        val clear = clash.substringAfter("fun clearOverride(").substringBefore("fun queryConfiguration(")
        assertTrue(clear.indexOf("if (isRust) return RustModeOverrides.store.clear") < clear.indexOf("Bridge.nativeClearOverride"))
        val profile = core.resolve("RustProfile.kt").readText()
        assertTrue(profile.contains("fun mode(): String = RustModeOverrides.store.effectiveMode()"))
        assertFalse(profile.contains("Bridge.nativeReadOverride"))
        val adapter = core.resolve("rust/RustModeOverrides.kt").readText()
        assertTrue(adapter.contains("by lazy"))
        assertTrue(adapter.contains("clash/override.json"))
        assertTrue(adapter.contains("Os.rename(staged.path, target.path)"))
        assertFalse(adapter.contains("Bridge"))
    }
}
