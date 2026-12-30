#!/usr/bin/env python3
"""Independent same-build raw/compressed Geo unsigned pure Android artifact comparison."""
import argparse
from contextlib import redirect_stdout
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile, BadZipFile

from geo_seed_experiment import compare_geo, need

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("pure_gate_geo", ROOT / ".github/scripts/verify-pure-rust-apk.py")
GATE = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = GATE
SPEC.loader.exec_module(GATE)


def compare(a, b, aapt2, code, version):
    need(0 < code <= 2147483647, "invalid version code")
    with redirect_stdout(sys.stderr):
        GATE.verify(a, aapt2, code, version, geo_decoder=True)
        GATE.verify(b, aapt2, code, version, geo_experiment=True, geo_decoder=True)
    with ZipFile(a) as baseline, ZipFile(b) as candidate:
        result = compare_geo(baseline, candidate)
    for key, file in (("baseline", a), ("candidate", b)):
        result[key] = {"apk_bytes": Path(file).stat().st_size,
                       "apk_sha256": hashlib.sha256(Path(file).read_bytes()).hexdigest()}
    result["apk_delta_bytes"] = result["candidate"]["apk_bytes"] - result["baseline"]["apk_bytes"]
    result["measurement_only"] = True
    result["device_verified"] = False
    result["release_eligible"] = False
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True)
    parser.add_argument("--candidate", required=True)
    parser.add_argument("--aapt2", required=True)
    parser.add_argument("--version-code", required=True, type=int)
    parser.add_argument("--version-name", default="2.0.3")
    args = parser.parse_args()
    try:
        print(json.dumps(compare(args.baseline,args.candidate,args.aapt2,args.version_code,args.version_name),
                         sort_keys=True, indent=2))
    except (OSError, ValueError, KeyError, TypeError, BadZipFile, subprocess.CalledProcessError) as e:
        parser.exit(1, f"Geo experiment gate failed: {e}\n")
