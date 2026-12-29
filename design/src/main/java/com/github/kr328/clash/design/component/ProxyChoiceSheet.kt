package com.github.kr328.clash.design.component

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.os.Build
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.BaseAdapter
import android.widget.EditText
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.widget.NestedScrollView
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.ProxyChoiceSearchIndex
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.limitReadableWidth
import kotlin.math.roundToInt

/** Optional metadata from the caller's verified snapshot. Indexes always refer to the
 * original list, never to the filtered position or display text. */
internal data class ProxyChoiceSheetOptions(
    val explanation: String? = null,
    val searchHint: Int? = null,
    val noMatches: Int = R.string.local_purpose_target_search_empty,
    val subtitles: Map<Int, String> = emptyMap(),
    val disabled: Set<Int> = emptySet(),
    val scrollToSelected: Boolean = true,
    val onDismiss: (() -> Unit)? = null,
)

/** Single-tap choices; only the caller's existing saved index gets a check.
 * Search changes visibility only. It never changes target identity or selection. */
internal fun showProxyChoiceSheet(
    context: Context, title: Int, labels: List<String>, selected: Int,
    options: ProxyChoiceSheetOptions = ProxyChoiceSheetOptions(),
    onChoose: (Int) -> Unit,
) = showProxyChoiceSheet(context, context.getString(title), labels, selected, options, onChoose)

internal fun showProxyChoiceSheet(
    context: Context, title: String, labels: List<String>, selected: Int,
    options: ProxyChoiceSheetOptions = ProxyChoiceSheetOptions(),
    onChoose: (Int) -> Unit,
): AppBottomSheetDialog {
    val dialog = AppBottomSheetDialog(context)
    options.onDismiss?.let { callback -> dialog.setOnDismissListener { callback() } }
    val density = context.resources.displayMetrics.density
    fun dp(value: Int) = (value * density).roundToInt()
    val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    val body = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        isFocusableInTouchMode = true
        setPaddingRelative(dp(16), dp(4), dp(16), dp(16))
        addView(TextView(context).apply {
            text = title
            textSize = 20f
            setTextColor(primary)
            setTypeface(Typeface.DEFAULT, Typeface.BOLD)
            setPaddingRelative(dp(6), dp(8), dp(6), dp(8))
            ViewCompat.setAccessibilityHeading(this, true)
        })
        options.explanation?.takeIf(String::isNotBlank)?.let { explanation ->
            addView(TextView(context).apply {
                text = explanation
                textSize = 13f
                setTextColor(secondary)
                setPaddingRelative(dp(6), 0, dp(6), dp(8))
            })
        }
    }

    val searchIndex = ProxyChoiceSearchIndex(labels, options.subtitles)
    var visible = searchIndex.match("")
    var submitted = false
    fun hideKeyboard(view: View) {
        (context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager)
            ?.hideSoftInputFromWindow(view.windowToken, 0)
    }

    // Row text can wrap instead of eliding long actual route names. Reserve the same
    // trailing space for every row so the check never causes selected-name reflow.
    class ChoiceRow : LinearLayout(context) {
        private val nameView = TextView(context).apply {
            textSize = 16f
            setTextColor(primary)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        private val detailView = TextView(context).apply {
            textSize = 13f
            setTextColor(secondary)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            setPaddingRelative(0, dp(3), 0, 0)
        }
        private val check = ImageView(context).apply {
            setImageResource(R.drawable.ic_proxy_chosen)
            imageTintList = ColorStateList.valueOf(primary)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            scaleType = ImageView.ScaleType.CENTER_INSIDE
        }
        init {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(48)
            setPaddingRelative(dp(12), dp(8), dp(12), dp(8))
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(nameView, LayoutParams(-1, -2))
                addView(detailView, LayoutParams(-1, -2))
            }, LayoutParams(0, -2, 1f))
            addView(check, LayoutParams(dp(20), dp(20)).apply { marginStart = dp(10) })
        }

        fun bind(index: Int) {
            val chosen = selected == index
            val enabled = index !in options.disabled
            val detail = options.subtitles[index]
            nameView.text = labels[index]
            nameView.setTypeface(Typeface.DEFAULT, if (chosen) Typeface.BOLD else Typeface.NORMAL)
            detailView.text = detail
            detailView.visibility = if (detail.isNullOrBlank()) View.GONE else View.VISIBLE
            check.visibility = if (chosen) View.VISIBLE else View.INVISIBLE
            if (chosen) setBackgroundResource(R.drawable.bg_proxy_soft_row) else background = null
            contentDescription = listOfNotNull(labels[index], detail).joinToString("\n")
            ViewCompat.setStateDescription(this, context.getString(
                if (chosen) R.string.local_purpose_choice_selected else R.string.not_selected
            ))
            isEnabled = enabled
            alpha = if (enabled) 1f else .65f
        }
    }

    val choiceAdapter = object : BaseAdapter() {
        override fun getCount() = visible.size
        override fun getItem(position: Int) = visible[position]
        override fun getItemId(position: Int) = getItem(position).toLong()
        override fun hasStableIds() = true
        override fun areAllItemsEnabled() = options.disabled.isEmpty()
        override fun isEnabled(position: Int) = getItem(position) !in options.disabled
        override fun getView(position: Int, convertView: View?, parent: ViewGroup): View =
            ((convertView as? ChoiceRow) ?: ChoiceRow()).apply { bind(getItem(position)) }
    }
    val list = object : ListView(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val cap = dp((resources.configuration.screenHeightDp * .56f).roundToInt().coerceAtLeast(120))
            val available = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) cap
                else View.MeasureSpec.getSize(heightMeasureSpec).coerceAtMost(cap)
            super.onMeasure(widthMeasureSpec, View.MeasureSpec.makeMeasureSpec(available, View.MeasureSpec.AT_MOST))
        }
    }.apply {
        this.adapter = choiceAdapter
        divider = null
        setDrawSelectorOnTop(true)
        isNestedScrollingEnabled = true
        setOnItemClickListener { _, view, position, id ->
            val index = visible.getOrNull(position) ?: return@setOnItemClickListener
            if (submitted || index.toLong() != id || index in options.disabled) return@setOnItemClickListener
            submitted = true
            hideKeyboard(view)
            dialog.dismiss()
            onChoose(index)
        }
    }
    val empty = TextView(context).apply {
        setText(options.noMatches)
        textSize = 14f
        setTextColor(secondary)
        setPaddingRelative(dp(12), dp(18), dp(12), dp(18))
        gravity = Gravity.CENTER
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        visibility = if (visible.isEmpty()) View.VISIBLE else View.GONE
    }

    options.searchHint?.let { hint ->
        lateinit var input: EditText
        val clear = ImageButton(context).apply {
            setImageResource(R.drawable.ic_baseline_close)
            imageTintList = ColorStateList.valueOf(secondary)
            contentDescription = context.getString(R.string.clear)
            minimumHeight = dp(48)
            minimumWidth = dp(48)
            setPadding(dp(12), dp(12), dp(12), dp(12))
            scaleType = ImageView.ScaleType.CENTER_INSIDE
            val ripple = TypedValue()
            if (context.theme.resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true))
                setBackgroundResource(ripple.resourceId)
            visibility = View.INVISIBLE
            setOnClickListener { input.setText("") }
        }
        input = EditText(context).apply {
            setHint(hint)
            setTextColor(primary)
            setHintTextColor(secondary)
            textSize = 14f
            setSingleLine(true)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            if (Build.VERSION.SDK_INT >= 26) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            isSaveEnabled = false
            setFreezesText(false)
            background = null
            minimumHeight = dp(48)
            setPaddingRelative(dp(14), dp(8), 0, dp(8))
            setOnEditorActionListener { view, action, _ ->
                if (action != EditorInfo.IME_ACTION_SEARCH) false else {
                    hideKeyboard(view)
                    true
                }
            }
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
                override fun afterTextChanged(s: Editable?) {
                    val query = s?.toString().orEmpty().trim()
                    clear.visibility = if (s.isNullOrEmpty()) View.INVISIBLE else View.VISIBLE
                    val matching = searchIndex.match(query)
                    // Keep the current scroll/row identity when a text change
                    // did not affect the visible result. Never rebind the
                    // full list merely because a search has more characters.
                    if (matching == visible) return
                    visible = matching
                    choiceAdapter.notifyDataSetChanged()
                    list.visibility = if (visible.isEmpty()) View.GONE else View.VISIBLE
                    empty.visibility = if (visible.isEmpty()) View.VISIBLE else View.GONE
                    if (visible.isNotEmpty()) list.setSelection(0)
                }
            })
        }
        body.addView(LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundResource(R.drawable.bg_proxy_soft_row)
            addView(input, LinearLayout.LayoutParams(0, -2, 1f))
            addView(clear, LinearLayout.LayoutParams(dp(48), dp(48)))
        }, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(8) })
    }
    body.addView(empty)
    list.visibility = if (visible.isEmpty()) View.GONE else View.VISIBLE
    body.addView(list, LinearLayout.LayoutParams(-1, -2))
    body.limitReadableWidth()
    dialog.setContentView(NestedScrollView(context).apply { addView(body) })
    dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
        WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
    dialog.show()
    body.requestFocus()
    // Existing saved selection is discoverable even in very long catalogs.
    if (options.scrollToSelected && selected in visible) list.setSelection(visible.indexOf(selected))
    return dialog
}
