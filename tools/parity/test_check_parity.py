import json
import shutil
import tempfile
import unittest
from pathlib import Path

import check_parity


class CheckParityTests(unittest.TestCase):
    def _copy_parity_tree(self) -> tuple[Path, Path]:
        tmp = Path(tempfile.mkdtemp(prefix="cmfa_parity_test_"))
        self.addCleanup(shutil.rmtree, tmp, True)
        dst_parity = tmp / "parity"
        shutil.copytree(check_parity.PARITY_DIR, dst_parity)
        dst_doc = tmp / "GO-PIPELINE-REFERENCE.md"
        shutil.copy2(check_parity.DOC_PATH, dst_doc)
        return dst_parity, dst_doc

    def test_live_repo_parity_tree_is_valid(self) -> None:
        errors, stats = check_parity.validate_parity()
        self.assertEqual(errors, [])
        self.assertEqual(stats["corpus_cases"], 12)
        self.assertEqual(stats["corpus_aligned"], 6)
        self.assertEqual(stats["corpus_gaps"], 6)
        self.assertGreaterEqual(stats["runtime_gaps"], 10)

    def test_rejects_negative_fixture_exemption(self) -> None:
        parity_dir, doc_path = self._copy_parity_tree()
        ledger_path = parity_dir / "gap-ledger.json"
        ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
        ledger["gaps"].append(
            {
                "id": "bad-negative-exempt",
                "stage": "S2",
                "severity": "high",
                "baseline_mandatory": True,
                "owner_layer": "rust-profile-import",
                "corpus_case": "11_invalid_missing_credentials",
                "mismatch_fields": ["accepted"],
                "rust_error_code": "credentials",
                "go_contract": "Both engines must reject missing credentials.",
                "rust_current": "Synthetic invalid test entry.",
                "target_alignment": "Must never be allowed.",
            }
        )
        ledger_path.write_text(json.dumps(ledger), encoding="utf-8")
        errors, _ = check_parity.validate_parity(parity_dir, doc_path)
        self.assertTrue(any("negative fixture" in err for err in errors), errors)

    def test_rejects_non_mandatory_s1_to_s5_gap(self) -> None:
        parity_dir, doc_path = self._copy_parity_tree()
        ledger_path = parity_dir / "gap-ledger.json"
        ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
        ledger["gaps"][0]["baseline_mandatory"] = False
        ledger_path.write_text(json.dumps(ledger), encoding="utf-8")
        errors, _ = check_parity.validate_parity(parity_dir, doc_path)
        self.assertTrue(any("baseline_mandatory=true" in err for err in errors), errors)

    def test_rejects_corpus_hash_tampering(self) -> None:
        parity_dir, doc_path = self._copy_parity_tree()
        fixture = parity_dir / "corpus" / "01_basic_static_clash.yaml"
        fixture.write_text(fixture.read_text(encoding="utf-8") + "\n# tamper\n", encoding="utf-8")
        errors, _ = check_parity.validate_parity(parity_dir, doc_path)
        self.assertTrue(any("sha256 mismatch" in err for err in errors), errors)

    def test_rejects_unindexed_corpus_file(self) -> None:
        parity_dir, doc_path = self._copy_parity_tree()
        (parity_dir / "corpus" / "99_orphan.yaml").write_text("mode: rule\n", encoding="utf-8")
        errors, _ = check_parity.validate_parity(parity_dir, doc_path)
        self.assertTrue(any("unindexed file" in err for err in errors), errors)


if __name__ == "__main__":
    unittest.main()
