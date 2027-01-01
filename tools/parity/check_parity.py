#!/usr/bin/env python3
"""Validate Go-vs-Rust parity corpus integrity, golden completeness, and gap ledger invariants."""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PARITY_DIR = ROOT / "tools" / "parity"
CORPUS_DIR = PARITY_DIR / "corpus"
MANIFEST_PATH = CORPUS_DIR / "manifest.json"
GOLDEN_PATH = PARITY_DIR / "go-reference-golden.json"
LEDGER_PATH = PARITY_DIR / "gap-ledger.json"
SCHEMA_PATH = PARITY_DIR / "schema.json"
DOC_PATH = ROOT / "docs" / "GO-PIPELINE-REFERENCE.md"

VALID_STAGES = {"S1", "S2", "S3", "S4", "S5", "S6"}
VALID_SEVERITIES = {"critical", "high", "medium"}
VALID_OWNERS = {"rust-profile-import", "core-rust-android", "service-kotlin", "meow-upstream"}
SUMMARY_FIELDS = {
    "accepted",
    "source_bytes_unchanged",
    "proxy_count",
    "proxy_types",
    "group_count",
    "materialized_group_members",
    "rule_count",
    "dns_effective_enabled",
    "dns_has_system_entry",
    "dns_proxy_nameserver_count",
    "sniffer_enabled",
    "has_providers",
}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def validate_summary(case_id: str, summary: dict, errors: list[str]) -> None:
    if not isinstance(summary, dict):
        errors.append(f"golden.{case_id}: summary must be an object")
        return
    keys = set(summary.keys())
    if keys != SUMMARY_FIELDS:
        missing = sorted(SUMMARY_FIELDS - keys)
        extra = sorted(keys - SUMMARY_FIELDS)
        errors.append(f"golden.{case_id}: field mismatch missing={missing} extra={extra}")
        return
    for field in (
        "accepted",
        "source_bytes_unchanged",
        "dns_effective_enabled",
        "dns_has_system_entry",
        "sniffer_enabled",
        "has_providers",
    ):
        if not isinstance(summary[field], bool):
            errors.append(f"golden.{case_id}.{field}: expected bool")
    for field in (
        "proxy_count",
        "group_count",
        "materialized_group_members",
        "rule_count",
        "dns_proxy_nameserver_count",
    ):
        val = summary[field]
        if isinstance(val, bool) or not isinstance(val, int) or val < 0:
            errors.append(f"golden.{case_id}.{field}: expected non-negative int")
    ptypes = summary["proxy_types"]
    if not isinstance(ptypes, list) or any(not isinstance(x, str) or not x for x in ptypes):
        errors.append(f"golden.{case_id}.proxy_types: expected list of non-empty strings")
    elif ptypes != sorted(set(ptypes)):
        errors.append(f"golden.{case_id}.proxy_types: must be sorted and unique")


def validate_parity(parity_dir: Path = PARITY_DIR, doc_path: Path = DOC_PATH) -> tuple[list[str], dict]:
    errors: list[str] = []
    corpus_dir = parity_dir / "corpus"
    manifest_path = corpus_dir / "manifest.json"
    golden_path = parity_dir / "go-reference-golden.json"
    ledger_path = parity_dir / "gap-ledger.json"
    schema_path = parity_dir / "schema.json"

    for path in (manifest_path, golden_path, ledger_path, schema_path, doc_path):
        if not path.is_file():
            errors.append(f"missing required parity file: {path}")
    if errors:
        return errors, {}

    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    golden = json.loads(golden_path.read_text(encoding="utf-8"))
    ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
    json.loads(schema_path.read_text(encoding="utf-8"))

    doc_text = doc_path.read_text(encoding="utf-8")
    for stage in sorted(VALID_STAGES):
        if f"### {stage}：" not in doc_text and f"### {stage}:" not in doc_text:
            errors.append(f"{doc_path.name}: missing stage heading for {stage}")

    cases = manifest.get("cases")
    if not isinstance(cases, list) or not cases:
        errors.append("manifest.json: cases must be a non-empty list")
        return errors, {}

    case_by_id: dict[str, dict] = {}
    referenced_files: set[str] = set()
    for entry in cases:
        cid = entry.get("id")
        fname = entry.get("file")
        stage = entry.get("stage")
        expect_accept = entry.get("expect_go_accept")
        if not isinstance(cid, str) or not cid:
            errors.append("manifest.json: empty case id")
            continue
        if cid in case_by_id:
            errors.append(f"manifest.json: duplicate case id {cid}")
        case_by_id[cid] = entry
        if stage not in VALID_STAGES:
            errors.append(f"manifest.json: invalid stage {stage!r} for {cid}")
        if not isinstance(expect_accept, bool):
            errors.append(f"manifest.json: expect_go_accept must be bool for {cid}")
        if not isinstance(fname, str) or not fname:
            errors.append(f"manifest.json: missing file for {cid}")
            continue
        referenced_files.add(fname)
        fpath = corpus_dir / fname
        if not fpath.is_file():
            errors.append(f"manifest.json: missing corpus file {fname}")
            continue
        actual_bytes = fpath.stat().st_size
        actual_sha = sha256_file(fpath)
        if entry.get("bytes") != actual_bytes:
            errors.append(f"manifest.json: {cid} bytes={entry.get('bytes')} actual={actual_bytes}")
        if entry.get("sha256") != actual_sha:
            errors.append(f"manifest.json: {cid} sha256 mismatch actual={actual_sha}")

    # Ensure no unindexed orphan files exist in corpus/
    for disk_file in sorted(corpus_dir.iterdir()):
        if disk_file.name == "manifest.json" or not disk_file.is_file():
            continue
        if disk_file.name not in referenced_files:
            errors.append(f"corpus/: unindexed file {disk_file.name}")

    golden_cases = golden.get("cases")
    if not isinstance(golden_cases, dict):
        errors.append("go-reference-golden.json: cases must be an object")
        return errors, {}

    if set(golden_cases.keys()) != set(case_by_id.keys()):
        missing = sorted(set(case_by_id.keys()) - set(golden_cases.keys()))
        extra = sorted(set(golden_cases.keys()) - set(case_by_id.keys()))
        errors.append(f"go-reference-golden.json: case mismatch missing={missing} extra={extra}")

    for cid, summary in golden_cases.items():
        validate_summary(cid, summary, errors)
        if cid in case_by_id and isinstance(summary, dict):
            if summary.get("accepted") != case_by_id[cid].get("expect_go_accept"):
                errors.append(
                    f"golden.{cid}.accepted={summary.get('accepted')} != manifest.expect_go_accept={case_by_id[cid].get('expect_go_accept')}"
                )

    gaps = ledger.get("gaps")
    if not isinstance(gaps, list):
        errors.append("gap-ledger.json: gaps must be a list")
        return errors, {}

    seen_gap_ids: set[str] = set()
    seen_corpus_gaps: set[str] = set()
    stage_counts = {s: 0 for s in sorted(VALID_STAGES)}

    for gap in gaps:
        if not isinstance(gap, dict):
            errors.append("gap-ledger.json: each gap must be an object")
            continue
        gid = gap.get("id")
        stage = gap.get("stage")
        sev = gap.get("severity")
        mandatory = gap.get("baseline_mandatory")
        owner = gap.get("owner_layer")
        corpus_case = gap.get("corpus_case")
        mismatch_fields = gap.get("mismatch_fields")
        rust_error_code = gap.get("rust_error_code")

        if not isinstance(gid, str) or len(gid) < 3:
            errors.append(f"gap-ledger.json: invalid gap id {gid!r}")
            continue
        if gid in seen_gap_ids:
            errors.append(f"gap-ledger.json: duplicate gap id {gid}")
        seen_gap_ids.add(gid)

        if stage not in VALID_STAGES:
            errors.append(f"gap.{gid}: invalid stage {stage!r}")
        else:
            stage_counts[stage] += 1
        if sev not in VALID_SEVERITIES:
            errors.append(f"gap.{gid}: invalid severity {sev!r}")
        if not isinstance(mandatory, bool):
            errors.append(f"gap.{gid}: baseline_mandatory must be bool")
        elif stage in {"S1", "S2", "S3", "S4", "S5"} and not mandatory:
            errors.append(f"gap.{gid}: S1-S5 baseline gap must have baseline_mandatory=true")
        if owner not in VALID_OWNERS:
            errors.append(f"gap.{gid}: invalid owner_layer {owner!r}")

        for text_field in ("go_contract", "rust_current", "target_alignment"):
            val = gap.get(text_field)
            if not isinstance(val, str) or len(val.strip()) < 8:
                errors.append(f"gap.{gid}.{text_field}: must be a descriptive string")

        if corpus_case is None:
            if mismatch_fields != []:
                errors.append(f"gap.{gid}: runtime gap (corpus_case=null) must have empty mismatch_fields")
            if rust_error_code is not None:
                errors.append(f"gap.{gid}: runtime gap (corpus_case=null) must have rust_error_code=null")
        else:
            if corpus_case not in case_by_id:
                errors.append(f"gap.{gid}: unknown corpus_case {corpus_case!r}")
                continue
            if not case_by_id[corpus_case]["expect_go_accept"]:
                errors.append(f"gap.{gid}: negative fixture {corpus_case} cannot be exempted in gap-ledger")
            if corpus_case in seen_corpus_gaps:
                errors.append(f"gap.{gid}: duplicate ledger entry for corpus_case {corpus_case}")
            seen_corpus_gaps.add(corpus_case)
            if not isinstance(mismatch_fields, list) or not mismatch_fields:
                errors.append(f"gap.{gid}: corpus gap must list non-empty mismatch_fields")
            elif any(f not in SUMMARY_FIELDS for f in mismatch_fields):
                errors.append(f"gap.{gid}: invalid field in mismatch_fields={mismatch_fields}")
            elif mismatch_fields != sorted(set(mismatch_fields)):
                errors.append(f"gap.{gid}: mismatch_fields must be sorted and unique")
            if mismatch_fields == ["accepted"]:
                if not isinstance(rust_error_code, str) or not rust_error_code:
                    errors.append(f"gap.{gid}: accepted mismatch requires non-empty rust_error_code")
            elif "accepted" in (mismatch_fields or []):
                errors.append(f"gap.{gid}: accepted mismatch must not mix downstream fields")
            elif rust_error_code is not None:
                errors.append(f"gap.{gid}: non-acceptance mismatch must have rust_error_code=null")

    stats = {
        "corpus_cases": len(case_by_id),
        "corpus_aligned": len(case_by_id) - len(seen_corpus_gaps),
        "corpus_gaps": len(seen_corpus_gaps),
        "runtime_gaps": len(gaps) - len(seen_corpus_gaps),
        "total_gaps": len(gaps),
        "gaps_by_stage": stage_counts,
    }
    return errors, stats


def main() -> int:
    errors, stats = validate_parity()
    if errors:
        for err in errors:
            print(f"PARITY-ERROR: {err}", file=sys.stderr)
        return 1
    print(
        "PARITY-OK: "
        f"corpus={stats['corpus_aligned']}/{stats['corpus_cases']} aligned "
        f"(corpus_gaps={stats['corpus_gaps']}, runtime_gaps={stats['runtime_gaps']}, "
        f"by_stage={stats['gaps_by_stage']})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
