package com.github.kr328.clash.design

import android.content.Context
import android.net.Uri
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.preference.clickable
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

class HelpDesign(
    context: Context,
    openProfiles: () -> Unit,
    openSync: () -> Unit,
    openLogs: () -> Unit,
    openLink: (Uri) -> Unit,
) : Design<Unit>(context) {
    private val binding = DesignSettingsCommonBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    init {
        binding.surface = surface

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)

        val screen = groupedSettingsPage(context, R.string.ph_help_intro) {
            section(R.string.ph_quick_help)
            clickable(title = R.string.ph_profiles, summary = R.string.ph_profiles_hint) { clicked(openProfiles) }
            clickable(title = R.string.ph_sync, summary = R.string.ph_sync_hint) { clicked(openSync) }
            clickable(title = R.string.ph_logs, summary = R.string.ph_logs_hint) { clicked(openLogs) }

            section(R.string.document)

            clickable(
                title = R.string.clash_wiki,
                summary = R.string.pg_help_docs_summary
            ) {
                clicked {
                    openLink(Uri.parse(context.getString(R.string.clash_wiki_url)))
                }
            }

            clickable(
                title = R.string.clash_meta_wiki,
                summary = R.string.pg_help_docs_summary
            ) {
                clicked {
                    openLink(Uri.parse(context.getString(R.string.clash_meta_wiki_url)))
                }
            }

            section(R.string.sources)

            clickable(
                title = R.string.clash_meta_core,
                summary = R.string.pg_help_source_summary
            ) {
                clicked {
                    openLink(Uri.parse(context.getString(R.string.clash_meta_core_url)))
                }
            }

            clickable(
                title = R.string.clash_meta_for_android,
                summary = R.string.pg_help_source_summary
            ) {
                clicked {
                    openLink(Uri.parse(context.getString(R.string.meta_github_url)))
                }
            }
        }

        binding.content.addView(screen.root)
    }
}