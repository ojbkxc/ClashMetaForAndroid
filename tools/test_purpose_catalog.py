"""Cross-layer purpose catalog contracts; these tests do not start a VPN or make network calls."""

import hashlib
import json
import re
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
NATIVE = ROOT / "core/src/main/golang/native/config/purpose_routes.go"
MODEL = ROOT / "design/src/main/java/com/github/kr328/clash/design/model/LocalPurposeRoutes.kt"
BROWSE = MODEL.with_name("LocalPurposeBrowse.kt")
RECOVERY = MODEL.with_name("LocalPurposeRecovery.kt")
POLICY = ROOT / "service/src/main/java/com/github/kr328/clash/service/route/LocalPurposePolicy.kt"
SERVICE = POLICY.with_name("LocalPurposeRoutes.kt")
SHEET = ROOT / "design/src/main/java/com/github/kr328/clash/design/component/LocalPurposeRouteSheet.kt"
CHOICE = SHEET.with_name("ProxyChoiceSheet.kt")
ICONS = SHEET.with_name("PurposeServiceIcon.kt")
MAIN = ROOT / "app/src/main/java/com/github/kr328/clash/MainActivity.kt"
RES = ROOT / "design/src/main/res"

# These two legacy wire IDs remain persisted defaults. Their new leaves must
# exactly partition the original scopes, not introduce broader destinations.
PARENTS = {
    "ai": ("openai", "claude", "gemini"),
    "streaming": ("youtube", "netflix", "disneyplus"),
}
SPLIT_DOMAINS = {
    "openai": (("openai.com", "true"), ("chatgpt.com", "true"),
               ("oaistatic.com", "true"), ("oaiusercontent.com", "true")),
    "claude": (("anthropic.com", "true"), ("claude.ai", "true")),
    "gemini": (("gemini.google.com", "false"), ("aistudio.google.com", "false"),
               ("generativelanguage.googleapis.com", "false")),
    "youtube": (("youtube.com", "true"), ("youtu.be", "true"),
                ("youtube-nocookie.com", "true"), ("googlevideo.com", "true"), ("ytimg.com", "true")),
    "netflix": (("netflix.com", "true"), ("nflxvideo.net", "true"), ("nflximg.net", "true"),
                ("nflxext.com", "true"), ("nflxso.net", "true")),
    "disneyplus": (("disneyplus.com", "true"),),
}
# 92666b1: 86 original IDs and 156 (host, exact-or-suffix) entries.
# SHA-256 over the canonical JSON {id: sorted([(host, "true"|"false"), ...])},
# with sorted keys and compact separators. This fixture is independent of Git
# history or any network access on CI. Restore each old category as the union
# of its new leaves before comparison.
LEGACY_SCOPE_SHA256 = "5e61636b28598fdb5d1d9d6edc413ddc8e33846e6e8fae28968844e5e75ef81f"

LOCALES = ("values", "values-zh", "values-zh-rHK", "values-zh-rTW")


def balanced_body(source, declaration):
    """Extract a literal Go collection or simple Kotlin when block by braces."""
    start = source.index(declaration) + len(declaration)
    depth = 1
    for end in range(start, len(source)):
        if source[end] == "{":
            depth += 1
        elif source[end] == "}":
            depth -= 1
            if depth == 0:
                return source[start:end]
    raise AssertionError(f"Unclosed declaration: {declaration}")


def read_strings(folder):
    resources = {}
    for file in sorted(folder.glob("*.xml")):
        for entry in ET.parse(file).getroot().findall("string"):
            key = entry.attrib["name"]
            if key in resources:
                raise AssertionError(f"{folder.name}: duplicate string {key}")
            resources[key] = "".join(entry.itertext()).strip()
    return resources


class PurposeCatalogTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        native = NATIVE.read_text()
        cls.order = re.findall(r'"([a-z0-9_]+)"', balanced_body(native, "var purposeOrder = []string{"))
        source = balanced_body(native, "var purposeDomains = map[string][]purposeDomain{")
        cls.parents = {
            name: tuple(re.findall(r'"([a-z0-9_]+)"', values))
            for name, values in re.findall(r'"([a-z0-9_]+)":\s*\{([^}]+)\}',
                                           balanced_body(native, "var purposeChildren = map[string][]string{"))
        }
        starts = list(re.finditer(r'(?m)^\s*"([a-z0-9_]+)"\s*:', source))
        cls.domains = {}
        domain_literal = re.compile(r'\{\s*"([a-z0-9.-]+)"\s*,\s*(true|false)\s*\}')
        for i, key in enumerate(starts):
            end = starts[i + 1].start() if i + 1 < len(starts) else len(source)
            if key[1] in cls.domains:
                raise AssertionError(f"Duplicate native service ID: {key[1]}")
            body = source[key.end():end]
            cls.domains[key[1]] = domain_literal.findall(body)
            # Do not silently ignore malformed/unreviewed domains, interpolated
            # values or new matcher types when deriving the legacy fingerprint.
            residue = domain_literal.sub("", body)
            if re.search(r"[^\s{},]", residue):
                raise AssertionError(f"Unrecognized native domain literal in {key[1]}")
        cls.model_source = MODEL.read_text()
        cls.model = dict(re.findall(r'(\w+)\("([a-z0-9_]+)", LocalPurposeSection\.', cls.model_source))
        cls.policy_values = re.findall(r'"([a-z0-9_]+)"', POLICY.read_text().split("val purposes = setOf(")[1].split(")")[0])
        cls.strings = {locale: read_strings(RES / locale) for locale in LOCALES}

    def test_ids_match_across_layers(self):
        self.assertEqual(len(self.order), 92)
        self.assertEqual(len(self.order), len(set(self.order)))
        self.assertEqual(set(self.order), set(self.domains) | set(self.parents))
        self.assertEqual(set(self.order), set(self.model.values()))
        self.assertEqual(set(self.order), set(self.policy_values))
        self.assertEqual(len(self.model), len(self.order))
        self.assertEqual(len(self.policy_values), len(self.order))
        self.assertEqual(set(self.domains), set(self.order) - set(self.parents))

    def test_parent_defaults_match_exactly_across_native_and_kotlin(self):
        self.assertEqual(self.parents, PARENTS)
        self.assertEqual(set(PARENTS), {"ai", "streaming"})
        # Match Kotlin defaultPurpose child -> parent using stable wire IDs,
        # rather than assuming enum ordinal is an on-disk ID.
        start = self.model_source.index("val defaultPurpose:")
        block = balanced_body(self.model_source[start:], "when (this) {")
        parents = {}
        for children, parent in re.findall(r'(?m)^\s*([\w, ]+)\s*->\s*(\w+)\s*$', block):
            if children.strip() == "else":
                self.assertEqual(parent, "null")
                continue
            parents.setdefault(self.model[parent], [])
            parents[self.model[parent]].extend(self.model[item.strip()] for item in children.split(","))
        self.assertEqual({k: tuple(v) for k, v in parents.items()}, PARENTS)
        all_children = [child for children in PARENTS.values() for child in children]
        self.assertEqual(len(all_children), len(set(all_children)))
        self.assertEqual(set(all_children), set(SPLIT_DOMAINS))

    def test_new_leaves_are_exact_provider_partitions(self):
        for child, expected in SPLIT_DOMAINS.items():
            self.assertCountEqual(self.domains[child], expected, child)
        for parents, children in self.parents.items():
            self.assertTrue(set(children) <= set(self.domains), parents)

    def test_legacy_domain_scope_is_unchanged_not_broadened(self):
        # Remove the six newly persisted leaf IDs, put their scopes back under
        # their original IDs, and compare every other service unchanged.
        old = {key: domains for key, domains in self.domains.items() if key not in SPLIT_DOMAINS}
        for parent, children in PARENTS.items():
            old[parent] = [domain for child in children for domain in self.domains[child]]
        self.assertEqual(len(old), 86)
        self.assertEqual(sum(map(len, old.values())), 156)
        canonical = json.dumps({k: sorted(v) for k, v in old.items()}, sort_keys=True,
                               separators=(",", ":"))
        self.assertEqual(hashlib.sha256(canonical.encode()).hexdigest(), LEGACY_SCOPE_SHA256,
                         "A previously authorized domain/host matching mode changed; review scope explicitly.")

    def test_domains_do_not_overlap_across_leaf_services(self):
        for key, domains in self.domains.items():
            self.assertTrue(domains, key)
            self.assertEqual(len(domains), len(set(domains)), key)
            for host, suffix in domains:
                self.assertRegex(host, r"^[a-z0-9-]+(?:\.[a-z0-9-]+)+$")
                for other, others in self.domains.items():
                    if key == other:
                        continue
                    for second, second_suffix in others:
                        overlap = (host == second or
                                   (suffix == "true" and second.endswith("." + host)) or
                                   (second_suffix == "true" and host.endswith("." + second)))
                        self.assertFalse(overlap, (key, host, other, second))

    def test_picker_labels_match_catalog(self):
        labels = dict(re.findall(r'LocalPurposeKind\.(\w+) -> R\.string\.(\w+)', SHEET.read_text()))
        self.assertEqual(set(labels), set(self.model))
        for lang, strings in self.strings.items():
            for enum, wire_id in self.model.items():
                expected = "route_google" if wire_id == "google" else "local_purpose_service_" + wire_id
                self.assertEqual(labels[enum], expected)
                self.assertTrue(strings[labels[enum]], (lang, wire_id))
            # Each new independent provider is visibly distinct from its legacy category.
            for parent, children in PARENTS.items():
                entries = [strings["local_purpose_service_" + wire_id]
                           for wire_id in (parent, *children)]
                self.assertEqual(len(entries), len(set(entries)), (lang, parent))

    def test_localized_explanation_and_receipts_are_not_traffic_proof(self):
        for lang, strings in self.strings.items():
            with self.subTest(lang=lang):
                explanation = strings["local_purpose_explanation"].lower()
                loaded = strings["local_purpose_status_applied"].lower()
                recovery = strings["local_purpose_recovery_explanation"].lower()
                for key in (
                    "local_purpose_status_pending", "local_purpose_status_inactive",
                    "local_purpose_status_invalid", "local_purpose_status_conflict", "local_purpose_status_failed",
                    "local_purpose_search_all", "local_purpose_configured_empty",
                ):
                    self.assertTrue(strings[key], key)
                rows = [strings["local_purpose_row_" + name] for name in
                        ("loaded", "pending", "inactive", "reselect", "unverified")]
                self.assertEqual(len(rows), len(set(rows)))
                self.assertTrue(all(label.count("%1$s") == 1 for label in rows))
                self.assertEqual(strings["local_purpose_inherited"].count("%1$s"), 1)
                # Keep the three independent constraints in user-facing text:
                # inherited settings, rule-only precedence, and region restrictions.
                if lang == "values":
                    for phrase in ("inherit", "rule mode", "subscription", "precedence", "region restrictions"):
                        self.assertIn(phrase, explanation)
                    self.assertIn("supplement loaded", loaded)
                    self.assertIn("precedence", loaded)
                    self.assertIn("without starting the vpn", recovery)
                    self.assertIn("manually", recovery)
                elif lang == "values-zh":
                    for phrase in ("继承", "规则模式", "订阅", "优先", "地区限制"):
                        self.assertIn(phrase, explanation)
                    self.assertIn("补充规则已载入", loaded)
                    self.assertIn("优先", loaded)
                    self.assertIn("无需启动", recovery)
                    self.assertIn("手动", recovery)
                else:
                    for phrase in ("繼承", "規則模式", "訂閱", "優先", "地區限制"):
                        self.assertIn(phrase, explanation)
                    self.assertIn("補充規則已載入", loaded)
                    self.assertIn("優先", loaded)
                    self.assertIn("無需啟動", recovery)
                    self.assertIn("手動", recovery)

    def test_common_first_library_and_local_target_search(self):
        sheet = SHEET.read_text()
        choice = CHOICE.read_text()
        self.assertIn("private var catalogOpen = fullPage", sheet)
        self.assertRegex(sheet, r"scopeFilters\s*=\s*listOf\(LocalPurposeFilter.Configured,\s*LocalPurposeFilter.Common,\s*LocalPurposeFilter.All\)")
        # Standalone page defaults to Common; successful saves still reveal the configured row.
        self.assertIn("if (fullPage && (previous == null || changedProfile)) {\n            filter = LocalPurposeFilter.Common", sheet)
        self.assertIn("if (fullPage && savedPurpose != null)", sheet)
        self.assertIn("filter = if (exists || highlightedPurpose == null) LocalPurposeFilter.Configured else LocalPurposeFilter.All", sheet)
        self.assertIn("LocalPurposeFilter.Common && onSwitchCategory != null", sheet)
        self.assertIn("onSwitchCategory.invoke()", sheet)
        self.assertIn("val savedOnly = !catalogOpen || restoreOnly", sheet)
        self.assertIn("LocalPurposeWebsites.visible(snapshot, scope, query, savedOnly)", sheet)
        self.assertIn("LocalPurposeBrowse.visibleCustom(snapshot, scope, query, savedOnly)", sheet)
        self.assertIn("!hasConfigured(snapshot))", sheet)
        self.assertIn("confirmResetAll()", sheet)
        self.assertIn("local_purpose_restore_default_label", sheet)
        self.assertIn("snapshot.customRoutes", sheet)
        self.assertIn("showWebsiteForm()", sheet)
        self.assertIn("CustomWebsiteRoute.normalizePastedId", sheet)
        self.assertIn("FLAG_SECURE", sheet)
        self.assertIn("input.text?.clear()", sheet)
        self.assertIn("local_purpose_save_apply", sheet)
        target_model = MODEL.with_name("LocalPurposeTargets.kt").read_text()
        self.assertIn("snapshot.selectableGroups", target_model)
        self.assertIn("LocalPurposeTargets(snapshot, restoreOnly)", sheet)
        self.assertIn("targets?.choices(id)", sheet)
        self.assertIn("showProxyChoiceSheet", sheet)
        # Search results carry stable original choice indices, rather than
        # using filtered list positions as target identities.
        self.assertIn("visible.getOrNull(position)", choice)
        self.assertIn("index in options.disabled", choice)
        self.assertIn("onChoose(index)", choice)
        self.assertIn("ProxyChoiceSearchIndex", choice)
        self.assertIn("searchIndex.match(query)", choice)
        self.assertIn("IME_FLAG_NO_PERSONALIZED_LEARNING", sheet)
        self.assertIn("IMPORTANT_FOR_AUTOFILL_NO", sheet)
        self.assertIn("IME_FLAG_NO_PERSONALIZED_LEARNING", choice)
        self.assertIn("IMPORTANT_FOR_AUTOFILL_NO", choice)
        for lang, strings in self.strings.items():
            for key in ("local_purpose_add", "local_purpose_catalog_title",
                        "local_purpose_back_configured", "local_purpose_add_website",
                        "local_purpose_website_explanation", "local_purpose_website_invalid",
                        "local_purpose_website_no_target", "local_purpose_website_limit",
                        "local_purpose_save_apply", "local_purpose_target_search",
                        "local_purpose_target_saved_unavailable"):
                self.assertTrue(strings[key], (lang, key))
        self.assertNotRegex(sheet + choice, r'\b(?:startVpn|startClash|startService|startForegroundService|selectProxy|OkHttpClient|HttpURLConnection|WebView)\b')

    def test_standalone_page_keeps_quick_add_reset_and_receipt_focus_separate(self):
        sheet = SHEET.read_text()
        design = SHEET.parent.parent / "LocalPurposeDesign.kt"
        self.assertIn("scopeTabs()", sheet)
        self.assertIn("requestResetAll()", sheet)
        self.assertIn("pageMore", design.read_text())
        self.assertIn("panel.requestResetAll()", design.read_text())
        # Receipt-driven focus is distinct from ordinary refresh. It switches to
        # Configured for saved custom IDs, and a restored built-in remains locatable.
        update = sheet.split("fun update(snapshot: LocalPurposeRoutes", 1)[1].split("fun showFailure()", 1)[0]
        self.assertIn("savedPurpose != null", update)
        self.assertIn("snapshot.group(savedPurpose).isNotEmpty()", update)
        self.assertIn("LocalPurposeFilter.Configured", update)
        self.assertIn("list.setSelectionFromTop", update)
        self.assertIn("highlightedPurpose", update)
        self.assertIn("override fun hasStableIds() = true", sheet)
        self.assertIn("local_purpose_no_target_available", sheet)

    def test_website_policy_is_distinct_from_builtin_catalog(self):
        service = POLICY.read_text()
        self.assertIn('WEBSITE_PREFIX = "website:"', service)
        self.assertIn("MAX_CUSTOM_WEBSITES = 32", service)
        reserved = {"local", "localhost", "internal", "lan", "home", "test", "invalid"}
        self.assertEqual(set(re.findall(r'"([a-z]+)"', service.split(
            "forbiddenWebsiteSuffixes = setOf(", 1)[1].split(")", 1)[0])), reserved)
        self.assertIn("WEBSITE_PREFIX.length + 253", service)
        self.assertIn("label.length !in 1..63", service)
        self.assertIn("require(capacityAllowed(next))", service)
        self.assertIn("require(capacityAllowed(routes)", service)
        self.assertIn("routes.count", service)
        self.assertIn("LocalPurposePolicy.acceptsPurpose(purpose)", SERVICE.read_text())
        self.assertFalse(any(i.startswith("website:") for i in self.order))
        model = self.model_source.split("object CustomWebsiteRoute", 1)[1].split(
            "enum class LocalPurposeSection", 1)[0]
        native = NATIVE.read_text()
        self.assertIn('PREFIX = "website:"', model)
        self.assertIn("MAX_ROUTES = 32", model)
        self.assertIn("trimmed.length !in 1..253", model)
        self.assertIn("[a-z0-9-]{0,61}", model)
        self.assertIn("normalizeId(it) == id", model)
        self.assertEqual(set(re.findall(r'"([a-z]+)"', model.split(
            "reserved = setOf(", 1)[1].split(")", 1)[0])), reserved)
        self.assertIn('websitePurposePrefix = "website:"', native)
        self.assertIn("maxPurposeWebsites = 32", native)
        validator = balanced_body(native, "func customWebsiteHost(id string) (string, bool) {")
        self.assertIn("len(host) > 253", validator)
        self.assertIn("len(label) > 63", validator)
        self.assertEqual(set(re.findall(r'"([a-z]+)"', validator.split(
            "switch last", 1)[1].split(":", 1)[0])), reserved)
        self.assertIn("len(custom) >= maxPurposeWebsites", native)
        overlay = balanced_body(native, "func buildPurposeOverlay(cfg *config.Config, policy PurposeRoutePolicy, fingerprints map[string]string) ([]C.Rule, error) {")
        self.assertLess(overlay.index("for _, id := range custom"), overlay.index("for _, name := range purposeOrder"))
        custom_rules = overlay.split("for _, id := range custom", 1)[1].split("for parent, children", 1)[0]
        self.assertIn("R.NewDomain(host, targets[id])", custom_rules)
        self.assertNotIn("NewDomainSuffix", custom_rules)
        self.assertLess(overlay.index("cfg.Rules[:firstMatch]"), overlay.index("merged, additions..."))
        self.assertLess(overlay.index("merged, additions..."), overlay.index("cfg.Rules[firstMatch:]"))


    def test_icons_are_local_only_and_do_not_resolve_hostnames(self):
        self.assertTrue(ICONS.is_file())
        source = ICONS.read_text() + MODEL.with_name("PurposeIconCatalog.kt").read_text()
        sheet = SHEET.read_text()
        self.assertIn("class PurposeServiceIcon(", source)
        self.assertIn("CustomWebsiteRoute.host(routeId)", source)
        self.assertIn("PurposeServiceIcon(context)", sheet)
        self.assertIn("icon.bind(row.purpose, row.id)", sheet)
        self.assertNotRegex(source, r'(?i)(https?://|okhttp|httpurlconnection|webview|inetaddress|\b(?:glide|coil|picasso)\b)')

    def test_catalog_uses_distinct_packaged_service_and_site_artwork(self):
        source = MODEL.with_name("PurposeIconCatalog.kt").read_text()
        rows = re.findall(r'LocalPurposeKind\.(\w+) -> (mono|tile|logo)\(R\.drawable\.(\w+)\)', source)
        self.assertEqual(len(rows), len(self.model))
        self.assertEqual({kind for kind, _, _ in rows}, set(self.model))
        categories = {"AI": "ic_purpose_ai", "Streaming": "ic_purpose_video"}
        for kind, style, resource in rows:
            self.assertEqual(kind in categories, style == "mono")
            self.assertEqual(categories.get(kind, "ic_purpose_" + self.model[kind]), resource)
        products = re.findall(r'put\("([^"]+)", (?:tile|logo)\(R\.drawable\.(\w+)\)\)', source)
        domains = (ROOT / "service/src/main/java/com/github/kr328/clash/service/model/PurposeDomainCatalog.kt").read_text()
        self.assertEqual(len(products), 12)
        for pattern, _ in products:
            self.assertIn('"' + pattern + '"', domains)
        packaged = {p.stem: p for p in (RES / "drawable-nodpi").glob("ic_purpose_*.webp")}
        expected = [asset for _, style, asset in rows if style != "mono"] + [asset for _, asset in products]
        self.assertCountEqual(expected, packaged.keys())
        seen = set()
        credits = (RES.parent / "assets/licenses/purpose-service-icons.txt").read_text()
        for name, path in packaged.items():
            data = path.read_bytes()
            self.assertEqual(data[:4], b"RIFF", name)
            self.assertEqual(data[8:16], b"WEBPVP8L", name)
            self.assertEqual(data[20], 0x2f, name)
            size = int.from_bytes(data[21:25], "little")
            width, height = (size & 0x3fff) + 1, ((size >> 14) & 0x3fff) + 1
            self.assertEqual(width, height, name)
            self.assertIn(width, (96, 128), name)
            self.assertFalse(data in seen, name)
            seen.add(data)
            self.assertIn(name + ".webp  https://", credits)

    def test_regional_sites_have_offline_icons_credits_and_localized_names(self):
        directory = MODEL.with_name("LocalPurposeWebsites.kt").read_text()
        rows = re.findall(
            r'(bank|site)\((Domestic|HongKong|Overseas), "([^"]+)", R.string.(regional_name_\w+), R.drawable.(ic_regional_\w+),',
            directory)
        self.assertEqual(len(rows), len({r[2] for r in rows}))
        for section in ("Domestic", "HongKong", "Overseas"):
            for category in ("bank", "site"):
                self.assertGreaterEqual(sum(r[:2] == (category, section) for r in rows), 8)
        credits = (RES.parent / "assets/licenses/purpose-service-icons.txt").read_text()
        assets = {p.stem: p for p in (RES / "drawable-nodpi").glob("ic_regional_*.webp")}
        self.assertCountEqual(assets.keys(), [r[4] for r in rows])
        for _, _, host, label, asset in rows:
            self.assertRegex(host, r'^[a-z0-9.-]+\.[a-z]+$')
            self.assertEqual(label.removeprefix("regional_name_"), asset.removeprefix("ic_regional_"))
            self.assertEqual(assets[asset].read_bytes()[8:16], b"WEBPVP8L")
            self.assertIn(asset + ".webp  https://", credits)
        for locale in LOCALES:
            values = ET.parse(RES / locale / "regional_websites.xml").getroot()
            strings = {item.attrib["name"] for item in values if item.text and item.text.strip()}
            self.assertTrue({r[3] for r in rows}.issubset(strings))
            self.assertIn("local_purpose_section_hong_kong", strings)
        self.assertNotRegex(directory, r'(?i)(https?://|okhttp|httpurlconnection|webview|inetaddress)')
        self.assertIn('CustomWebsiteRoute.normalizeId(host)', directory)

    def test_policy_receipts_and_native_payload_do_not_serialize_subscription_source(self):
        source = SERVICE.read_text()
        native_payload = source.split("val payload = buildJsonObject", 1)[1].split("}.toString()", 1)[0]
        snapshot = source.split("private fun snapshot(", 1)[1].split("private fun receiptStatus(", 1)[0]
        def keys(section):
            return set(re.findall(r'\bput(?:JsonArray)?\("([A-Za-z]+)"', section))
        self.assertEqual(keys(native_payload), {"profileId", "revision", "routes", "purpose", "group", "fingerprint", "appPolicy"})
        self.assertIn('put("appPolicy", it.payload())', native_payload)
        # The app overlay has a separate, bounded native-only envelope. Rule
        # match identity is checked by Android; signer and source digests stay
        # in host persistence, and the UI receipt has no UID or fingerprint.
        app_source = SERVICE.with_name("LocalAppRoutes.kt").read_text()
        app_native = app_source.split("fun payload(): JsonObject = buildJsonObject", 1)[1].split(
            "@Volatile private var loaded", 1)[0]
        app_snapshot = app_source.split("private fun snapshot(", 1)[1].split("suspend fun query(", 1)[0]
        self.assertEqual(keys(app_native), {"revision", "routes", "packageName", "uid", "group", "fingerprint"})
        self.assertEqual(keys(app_snapshot), {"profileId", "revision", "generation", "status", "canEdit",
                                             "canRestore", "routes", "packageName", "group", "selectableGroups", "reason"})
        self.assertNotRegex(app_native + app_snapshot,
                            r'\bput(?:JsonArray)?\([^\n]+(?:signingSha256|profile\.source|config\.yaml|token|password|credential)')
        self.assertEqual(keys(snapshot), {"profileId", "revision", "generation", "status", "routes", "purpose",
                                          "group", "selectableGroups", "failure", "reason"})
        for fixed in ("local-route-policies/$id.json", "rust-local-route-policies/$id.json"):
            self.assertIn('"' + fixed + '"', source)
        for fixed in ("local-app-route-policies/$id.json", "rust-local-app-route-policies/$id.json"):
            self.assertIn('"' + fixed + '"', app_source)
        for section in (app_snapshot, snapshot):
            self.assertNotRegex(section, r'\bput(?:JsonArray)?\("(?:sourceDigest|fingerprint|uid)"')
            reasons = re.findall(r'\bput\("reason",\s*([^)]*)\)', section)
            self.assertEqual(reasons, ['"needs_reselect"'])
        rust_source = SERVICE.with_name("RustLocalPolicyService.kt").read_text()
        rust_request = rust_source.split("fun request(", 1)[1].split("}.toString()", 1)[0]
        self.assertEqual(keys(rust_request), {"profileId", "revision", "sourceDigest", "websites",
                                              "purpose", "group", "fingerprint", "apps", "packageName",
                                              "uid", "target"})
        self.assertNotRegex(rust_request,
                            r'\bput(?:JsonArray)?\([^\n]+(?:signingSha256|profile\.source|config\.yaml|token|password|credential)')
        # Raw source and config are used to derive identity digests, not to
        # expand the on-device wire schema or disclose a subscription link.
        self.assertRegex(source, r'MessageDigest\.getInstance\("SHA-256"\)\.digest\(\s*"\$\{profile\.type\.name\}\\u0000\$\{profile\.source\}"[^\n]+\s*\)\.hex\(\)')
        self.assertNotRegex(native_payload + snapshot, r'\bput(?:JsonArray)?\([^\n]+(?:profile\.source|config\.yaml|token|password|credential)')
        self.assertNotRegex(source, r'\b(?:Log|SyncLog)\.(?:d|i|w|e|add)\(')

    def test_restore_and_ui_save_remain_confirmed_and_do_not_start_vpn(self):
        source = SERVICE.read_text().split("suspend fun patch(", 1)[1]
        for identity in ("current.policy.profileId != profileId", "current.policy.revision != revision",
                         "current.generation != generation"):
            self.assertIn(identity, source)
        self.assertIn('"conflict"', source)
        self.assertNotRegex(source, r'\b(?:startVpn|startClash|startService|startForegroundService|selectProxy)\s*\(')
        recovery = MAIN.read_text().split("MainDesign.Request.SavePurposeRecovery ->", 1)[1].split(
            "MainDesign.Request.OpenProfiles ->", 1)[0]
        self.assertIn('offline = !clashRunning', recovery)
        self.assertRegex(recovery, r'outgoing\.purpose,\s*""')
        self.assertNotRegex(recovery, r'\b(?:startVpn|startClash|startService|startForegroundService|selectProxy)\s*\(')
        self.assertIn("after.routes != expectedRoutes || after.customRoutes != expectedCustom", RECOVERY.read_text())
        self.assertIn("before.customRoutes - purposeId", RECOVERY.read_text())
        readback = MAIN.with_name("util") / "LocalPurposeRouteReadback.kt"
        readback_source = readback.read_text()
        self.assertIn("CustomWebsiteRoute.host(id) != null", readback_source)
        self.assertIn("id !in custom", readback_source)
        self.assertIn("custom.size < CustomWebsiteRoute.MAX_ROUTES", readback_source)
        self.assertIn("routes.isEmpty() && customRoutes.isEmpty()", readback_source)
        sheet = SHEET.read_text()
        # A click/confirmation is the only path to saving. Filter/search/loading
        # must not mutate a persisted policy.
        self.assertEqual(len(re.findall(r"\bsave\(latest, id, group\)", sheet)), 1)
        confirm = sheet.split("fun confirm(group: String)", 1)[1].split("val saved = snapshot.group(id)", 1)[0]
        self.assertIn(".setPositiveButton(", confirm)
        self.assertIn("current?.sameRevision(snapshot) != true", confirm)
        self.assertIn("restoreOnly && group.isNotEmpty()", confirm)
        self.assertIn("submit(snapshot, id, group)", confirm)
        submit = sheet.split("private fun submit(", 1)[1].split("private fun choose(", 1)[0]
        self.assertIn("latest.sameRevision(before)", submit)
        self.assertIn("latest.canChange(id, group)", submit)
        self.assertIn("save(latest, id, group)", submit)
        reset = sheet.split("private fun confirmResetAll()", 1)[1].split("private fun submit(", 1)[0]
        self.assertIn(".setPositiveButton(", reset)
        self.assertIn("submit(before, LocalPurposeRoutes.RESET_ALL, \"\")", reset)
        self.assertNotRegex(BROWSE.read_text(), r'\b(?:save|write|patchLocalPurposeRoute|startVpn|selectProxy)\s*\(')


if __name__ == "__main__":
    unittest.main()
