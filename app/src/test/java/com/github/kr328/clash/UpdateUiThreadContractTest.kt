package com.github.kr328.clash

import java.io.File
import org.junit.Assert.*
import org.junit.Test

class UpdateUiThreadContractTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("app/src/main/java").isDirectory }
    private fun source(name: String) =
        repo.resolve("app/src/main/java/com/github/kr328/clash/$name.kt").readText()

    @Test fun startupUpdateBelongsToActivityMainScopeNotUnconfinedDesign() {
        val main = source("MainActivity")
        val schedule = main.substringAfter("private fun MainDesign.scheduleUpdateCheck(")
            .substringBefore("// Read identity")
        assertTrue(schedule.contains("updateCheckJob = this@MainActivity.launch(Dispatchers.Main.immediate)"))
        assertTrue(schedule.contains("UpdateChecker.showUpdateDialog("))
    }

    @Test fun everyDialogFactoryAndPromptOwnershipAreConfinedToMain() {
        val updater = source("UpdateChecker")
        val helper = updater.substringAfter("private suspend fun showWhileVisible(")
            .substringBefore("suspend fun showUpdateDialog(")
        assertTrue(helper.contains("builder: () -> MaterialAlertDialogBuilder"))
        assertTrue(helper.indexOf("withContext(Dispatchers.Main.immediate)") < helper.indexOf("builder().show()"))
        assertFalse(updater.contains("showWhileVisible(activity, MaterialAlertDialogBuilder"))
        val wrapper = updater.substringAfter("suspend fun showUpdateDialog(")
            .substringBefore("private suspend fun showUpdateDialogOnMain(")
        assertTrue(wrapper.indexOf("withContext(Dispatchers.Main.immediate)") < wrapper.indexOf("showUpdateDialogOnMain("))
        assertTrue(updater.contains("activity.lifecycleScope.launch(Dispatchers.Main.immediate)"))
        assertTrue(updater.contains("UPDATE_DIALOG_SHOWN"))
        assertTrue(updater.contains("UPDATE_INSTALL_FAILED"))
    }

    @Test fun reissuedBuildsKeepMonotonicUpgradeOrderAcrossTags() {
        val v203 = ReleasePolicy.Release("v2.0.3", 200031, "apk", "https://example.invalid")
        val v204 = ReleasePolicy.Release("v2.0.4", 200032, "apk", "https://example.invalid")
        assertTrue(v203.isNewerThan("2.0.3", 200029))
        assertTrue(v204.isNewerThan("2.0.3", 200031))
        assertTrue(v204.isNewerThan("2.0.4", 200030))
        assertFalse(v203.isNewerThan("2.0.4", 200030))
    }
}
