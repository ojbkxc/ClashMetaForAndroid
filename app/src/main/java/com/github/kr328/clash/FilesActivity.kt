@file:Suppress("BlockingMethodInNonBlockingContext")

package com.github.kr328.clash

import android.content.Intent
import android.net.Uri
import androidx.activity.result.contract.ActivityResultContracts
import com.github.kr328.clash.common.util.grantPermissions
import com.github.kr328.clash.common.util.ticker
import com.github.kr328.clash.common.util.uuid
import com.github.kr328.clash.design.FilesDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.R as DesignR
import kotlinx.coroutines.CancellationException
import com.github.kr328.clash.remote.FilesClient
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.util.fileName
import com.github.kr328.clash.util.withProfile
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import java.util.*
import java.util.concurrent.TimeUnit

class FilesActivity : BaseActivity<FilesDesign>() {
    override suspend fun main() {
        val uuid = intent.uuid ?: return finish()
        val profile = withProfile { queryByUUID(uuid) } ?: return finish()
        val root = uuid.toString()

        val design = FilesDesign(this)
        val client = FilesClient(this)
        val stack = Stack<String>()

        design.configurationEditable = profile.type != Profile.Type.Url
        setContentDesign(design)

        design.fetch(client, stack, root)

        val ticker = ticker(TimeUnit.MINUTES.toMillis(1))

        onBackPressedDispatcher.addCallback(this, object : androidx.activity.OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                design.requests.trySend(FilesDesign.Request.PopStack)
            }
        })

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart -> {
                            design.fetch(client, stack, root)
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    // Stale taps/confirmations must never act on a different directory.
                    val current = when (it) {
                        is FilesDesign.Request.OpenFile -> design.containsCurrentFile(it.file)
                        is FilesDesign.Request.OpenDirectory -> design.containsCurrentFile(it.file)
                        is FilesDesign.Request.DeleteFile -> design.containsCurrentFile(it.file)
                        is FilesDesign.Request.RenameFile -> design.containsCurrentFile(it.file)
                        is FilesDesign.Request.ImportFile -> it.file?.let(design::containsCurrentFile) ?: design.canImportNew()
                        is FilesDesign.Request.ExportFile -> design.containsCurrentFile(it.file)
                        FilesDesign.Request.Refresh, FilesDesign.Request.PopStack -> true
                    }
                    if (!current) {
                        design.showToast(DesignR.string.pr_file_changed, ToastDuration.Short)
                        return@onReceive
                    }
                    if (it == FilesDesign.Request.Refresh) {
                        design.fetch(client, stack, root)
                        return@onReceive
                    }
                    try {
                        when (it) {
                            FilesDesign.Request.PopStack -> {
                                if (stack.empty()) {
                                    finish()
                                    return@onReceive
                                } else {
                                    stack.pop()
                                }
                            }
                            FilesDesign.Request.Refresh -> Unit
                            is FilesDesign.Request.OpenDirectory -> {
                                stack.push(it.file.id)
                            }
                            is FilesDesign.Request.OpenFile -> {
                                startActivityForResult(
                                    ActivityResultContracts.StartActivityForResult(),
                                    Intent(Intent.ACTION_VIEW).setDataAndType(
                                        client.buildDocumentUri(it.file.id),
                                        "text/plain"
                                    ).grantPermissions()
                                )
                            }
                            is FilesDesign.Request.DeleteFile -> {
                                client.deleteDocument(it.file.id)
                            }
                            is FilesDesign.Request.RenameFile -> {
                                val newName = design.requestFileName(it.file.name)

                                if (newName != null && newName != it.file.name) {
                                    client.renameDocument(it.file.id, newName)
                                }
                            }
                            is FilesDesign.Request.ImportFile -> {
                                val uri: Uri? = startActivityForResult(
                                    ActivityResultContracts.GetContent(),
                                    "*/*"
                                )

                                if (uri != null) {
                                    if (it.file == null) {
                                        val name = design.requestFileName(uri.fileName ?: "File")

                                        if (name != null) client.importDocument(stack.last(), uri, name)
                                    } else {
                                        client.copyDocument(it.file!!.id, uri)
                                    }
                                }
                            }
                            is FilesDesign.Request.ExportFile -> {
                                val uri: Uri? = startActivityForResult(
                                    ActivityResultContracts.CreateDocument("text/plain"),
                                    it.file.name
                                )

                                if (uri != null) {
                                    client.copyDocument(uri, it.file.id)
                                }
                            }
                        }
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        design.showToast(DesignR.string.pr_file_action_failed, ToastDuration.Long)
                    }

                    design.fetch(client, stack, root)
                }
                if (activityStarted) {
                    ticker.onReceive {
                        design.updateElapsed()
                    }
                }
            }
        }
    }

    private suspend fun FilesDesign.fetch(client: FilesClient, stack: Stack<String>, root: String) {
        setDirectoryUnavailable(loading = true)
        try {
            val documentId = stack.lastOrNull() ?: root
            val files = if (stack.empty()) {
                val list = client.list(documentId)
                val config = list.firstOrNull { it.id.endsWith("config.yaml") }

                if (config == null || config.size > 0) list else listOf(config)
            } else {
                client.list(documentId)
            }
            swapFiles(files, stack.empty())
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            setDirectoryUnavailable(loading = false)
        }
    }
}