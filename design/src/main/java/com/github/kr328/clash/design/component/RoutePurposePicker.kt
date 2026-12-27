package com.github.kr328.clash.design.component

import android.content.Context
import android.graphics.Typeface
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.TextView
import android.widget.LinearLayout
import android.widget.ListView
import android.content.res.ColorStateList
import androidx.core.widget.TextViewCompat
import com.github.kr328.clash.design.dialog.AppBottomSheetDialog
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.RoutePurpose
import com.github.kr328.clash.design.util.resolveThemedColor
import kotlin.math.roundToInt

/** Group navigation only: no edits to rules, filters, the tunnel or a group's selection. */
internal fun showRoutePurposePicker(
    context: Context, groups: List<String>, selectable: Set<String>, currentGroup: Int, openGroup: (Int) -> Unit,
) {
    data class Row(val label: String, val groupIndex: Int? = null, val heading: Boolean = false)
    val directory = RoutePurpose.directory(groups, selectable)
    val titles = mapOf(
        RoutePurpose.Google to R.string.route_google,
        RoutePurpose.AI to R.string.route_ai,
        RoutePurpose.Streaming to R.string.route_streaming,
        RoutePurpose.Social to R.string.route_social,
        RoutePurpose.Domestic to R.string.route_domestic,
        RoutePurpose.Other to R.string.route_other,
    )
    val rows = buildList {
        add(Row(context.getString(R.string.route_purpose_explanation)))
        if (directory.missingFeatured.isNotEmpty()) {
            val missing = directory.missingFeatured.joinToString(" · ") { context.getString(titles.getValue(it)) }
            add(Row(context.getString(R.string.route_purpose_missing_featured, missing)))
        }
        if (directory.sections.isEmpty()) add(Row(context.getString(R.string.route_purpose_no_groups)))
        for ((purpose, indices) in directory.sections) {
            add(Row(context.getString(titles.getValue(purpose)), heading = true))
            for (index in indices) {
                val name = groups[index]
                add(Row(if (name in selectable) name else context.getString(R.string.route_group_view_only, name), index))
            }
        }
    }
    val density = context.resources.displayMetrics.density
    val primary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    val secondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    fun dp(n: Int) = (n * density).roundToInt()
    val rowAdapter = object : BaseAdapter() {
        override fun getCount() = rows.size
        override fun getItem(position: Int) = rows[position]
        override fun getItemId(position: Int) = position.toLong()
        override fun areAllItemsEnabled() = false
        override fun isEnabled(position: Int) = getItem(position).groupIndex != null

        override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
            val row = getItem(position)
            return ((convertView as? TextView) ?: TextView(context)).apply {
                text = row.label
                gravity = android.view.Gravity.CENTER_VERTICAL
                minimumHeight = dp(if (row.groupIndex == null) 32 else 48)
                setPaddingRelative(dp(if (row.groupIndex == null) 20 else 28), dp(6), dp(20), dp(6))
                val active = row.groupIndex == currentGroup
                isSelected = active
                setBackgroundResource(if (active) R.drawable.bg_proxy_soft_pill else android.R.color.transparent)
                setCompoundDrawablesRelativeWithIntrinsicBounds(0, 0, if (active) R.drawable.ic_proxy_chosen else 0, 0)
                TextViewCompat.setCompoundDrawableTintList(this, ColorStateList.valueOf(primary))
                compoundDrawablePadding = dp(10)
                setTextColor(if (row.groupIndex != null) primary else secondary)
                textSize = if (row.groupIndex != null) 16f else 14f
                setTypeface(Typeface.DEFAULT, if (row.heading || active) Typeface.BOLD else Typeface.NORMAL)
                ViewCompat.setAccessibilityHeading(this, row.heading)
            }
        }
    }
    val dialog = AppBottomSheetDialog(context)
    val body = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        setPaddingRelative(dp(16), dp(4), dp(16), dp(12))
        addView(TextView(context).apply {
            setText(R.string.route_choose_by_purpose)
            textSize = 22f
            setTextColor(primary)
            setTypeface(Typeface.DEFAULT, Typeface.BOLD)
            setPaddingRelative(dp(4), dp(8), dp(4), dp(8))
            ViewCompat.setAccessibilityHeading(this, true)
        })
        addView(object : ListView(context) {
            override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                val cap = (resources.displayMetrics.heightPixels * .57f).roundToInt()
                val available = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) cap
                    else View.MeasureSpec.getSize(heightMeasureSpec).coerceAtMost(cap)
                super.onMeasure(widthMeasureSpec, View.MeasureSpec.makeMeasureSpec(available, View.MeasureSpec.AT_MOST))
            }
        }.apply {
            this.adapter = rowAdapter
            divider = null
            clipToPadding = false
            setOnItemClickListener { _, _, position, _ ->
                rows[position].groupIndex?.let {
                    dialog.dismiss()
                    openGroup(it)
                }
            }
        }, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        ))
    }
    dialog.setContentView(body)
    dialog.show()
}
