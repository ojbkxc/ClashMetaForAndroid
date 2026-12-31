package com.github.kr328.clash.design

import android.app.Dialog
import android.content.Context
import android.view.View
import com.github.kr328.clash.design.adapter.FileAdapter
import com.github.kr328.clash.design.databinding.DesignFilesBinding
import com.github.kr328.clash.design.databinding.DialogFilesMenuBinding
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import androidx.appcompat.app.AlertDialog
import androidx.core.widget.doOnTextChanged
import com.github.kr328.clash.design.databinding.DialogTextFieldBinding
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import com.github.kr328.clash.design.model.File
import com.github.kr328.clash.design.util.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class FilesDesign(context: Context) : Design<FilesDesign.Request>(context) {
    sealed class Request {
        data class OpenFile(val file: File) : Request()
        data class OpenDirectory(val file: File) : Request()
        data class RenameFile(val file: File) : Request()
        data class DeleteFile(val file: File) : Request()
        data class ImportFile(val file: File?) : Request()
        data class ExportFile(val file: File) : Request()

        object PopStack : Request()
        object Refresh : Request()
    }

    private val binding = DesignFilesBinding
        .inflate(context.layoutInflater, context.root, false)
    private val adapter: FileAdapter = FileAdapter(context, this::requestOpen, this::requestMore)

    override val root: View
        get() = binding.root

    var configurationEditable: Boolean
        get() = binding.configurationEditable
        set(value) {
            binding.configurationEditable = value
        }

    suspend fun swapFiles(files: List<File>, currentInBaseDir: Boolean) {
        withContext(Dispatchers.Main) {
            adapter.swapDataSet(adapter::files, files)
            binding.currentInBaseDir = currentInBaseDir
            binding.directoryReady = true
            binding.retryFiles.visibility = View.GONE
            binding.emptyMessage.setText(if (currentInBaseDir) R.string.ph_empty_root else R.string.ph_empty_files)
            binding.emptyMessage.visibility = if (files.isEmpty()) View.VISIBLE else View.GONE
        }
    }

    suspend fun setDirectoryUnavailable(loading: Boolean) {
        withContext(Dispatchers.Main) {
            binding.directoryReady = false
            adapter.swapDataSet(adapter::files, emptyList())
            binding.emptyMessage.setText(if (loading) R.string.pr_files_loading else R.string.pr_files_unavailable)
            binding.emptyMessage.visibility = View.VISIBLE
            binding.retryFiles.visibility = if (loading) View.GONE else View.VISIBLE
        }
    }

    fun containsCurrentFile(file: File): Boolean =
        binding.directoryReady && adapter.files.any { it.id == file.id }

    fun canImportNew(): Boolean = binding.directoryReady && !binding.currentInBaseDir

    fun updateElapsed() {
        adapter.updateElapsed()
    }

    suspend fun requestFileName(name: String): String? = withContext(Dispatchers.Main) {
        // The generic helper returns the initial name on dismissal. File import/rename
        // require explicit confirmation, so dismissal must return null instead.
        suspendCancellableCoroutine { continuation ->
            val validName: (String) -> Boolean = {
                ValidatorFileName(it) && it != "." && it != ".." && it.none { c -> c.isISOControl() }
            }
            val input = DialogTextFieldBinding.inflate(context.layoutInflater, context.root, false)
            val dialog = MaterialAlertDialogBuilder(context)
                .setTitle(R.string.file_name)
                .setView(input.root)
                .setPositiveButton(R.string.ok) { _, _ ->
                    val text = input.textField.text?.toString().orEmpty()
                    if (continuation.isActive) continuation.resume(text.takeIf(validName))
                }
                .setNegativeButton(R.string.cancel, null)
                .setOnDismissListener {
                    if (continuation.isActive) continuation.resume(null)
                }
                .create()
            continuation.invokeOnCancellation { dialog.dismiss() }
            dialog.setOnShowListener {
                fun updateValidation(text: String) {
                    val valid = validName(text)
                    input.textLayout.error = if (valid) null else context.getString(R.string.invalid_file_name)
                    dialog.getButton(AlertDialog.BUTTON_POSITIVE).isEnabled = valid
                }
                input.textLayout.hint = context.getString(R.string.file_name)
                input.textField.doOnTextChanged { text, _, _, _ -> updateValidation(text?.toString().orEmpty()) }
                input.textField.setText(name)
                input.textField.setSelection(name.length)
                updateValidation(name)
            }
            if (continuation.isActive) dialog.show()
        }
    }

    init {
        binding.self = this
        binding.retryFiles.setOnClickListener { requests.trySend(Request.Refresh) }

        binding.activityBarLayout.applyFrom(context)
        binding.filesEmptyBody.limitReadableWidth()

        binding.mainList.recyclerList.also {
            it.limitReadableWidth()
            it.applyLinearAdapter(context, adapter)
            it.usePeripheralDividers()
            it.bindAppBarElevation(binding.activityBarLayout)
        }
    }

    private fun requestOpen(file: File) {
        if (!containsCurrentFile(file)) return
        if (file.isDirectory) {
            requests.trySend(Request.OpenDirectory(file))
        } else {
            requests.trySend(Request.OpenFile(file))
        }
    }

    fun requestRename(dialog: Dialog, file: File) {
        requests.trySend(Request.RenameFile(file))

        dialog.dismiss()
    }

    fun requestImport(dialog: Dialog, file: File) {
        requests.trySend(Request.ImportFile(file))

        dialog.dismiss()
    }

    fun requestExport(dialog: Dialog, file: File) {
        requests.trySend(Request.ExportFile(file))

        dialog.dismiss()
    }

    fun requestDelete(dialog: Dialog, file: File) {
        dialog.dismiss()
        com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
            .setMessage(context.getString(R.string.ph_file_delete, file.name))
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.delete) { _, _ -> requests.trySend(Request.DeleteFile(file)) }
            .show()
    }

    fun requestNew() {
        if (canImportNew()) requests.trySend(Request.ImportFile(null))
    }

    private fun requestMore(file: File) {
        if (!containsCurrentFile(file)) return
        val dialog = AppBottomSheetDialog(context)

        val binding = DialogFilesMenuBinding.inflate(context.layoutInflater)

        binding.master = this
        binding.self = dialog
        binding.file = file
        binding.currentInBase = this.binding.currentInBaseDir
        binding.configurationEditable = this.binding.configurationEditable
        binding.filesMenuBody.limitReadableWidth()

        dialog.setContentView(binding.root)
        dialog.show()
    }
}
