import copy
import datetime as dt
from pathlib import Path
import unittest

import verify_previous_rank_host as prior
import plugin_host_bundle as bundle


class PreviousRankHostTests(unittest.TestCase):
    def setUp(self):
        self.now = dt.datetime(2026, 12, 31, tzinfo=dt.timezone.utc)
        self.run = {"id": prior.RUN, "workflow_id": prior.WORKFLOW, "name": prior.NAME,
                    "status": "completed", "conclusion": "success"}
        ident, size, outer, _ = prior.PINS["amd64"]
        self.artifact = {
            "id": ident, "name": f"lxseek-plugin-bundles-linux-amd64-{prior.SOURCE}-candidate",
            "size_in_bytes": size, "digest": f"sha256:{outer}", "expired": False,
            "expires_at": "2027-01-06T22:09:59Z",
            "workflow_run": {"id": prior.RUN, "repository_id": prior.REPOSITORY,
                             "head_repository_id": prior.REPOSITORY, "head_branch": "main",
                             "head_sha": prior.SOURCE},
        }

    def test_fixed_run_and_artifact_metadata(self):
        prior.metadata("amd64", self.run, self.artifact, self.now)
        for field, value in (("expired", True), ("id", 1), ("name", "different"), ("digest", "sha256:" + "0"*64),
                             ("size_in_bytes", 3)):
            artifact = dict(self.artifact, **{field: value})
            with self.subTest(field=field), self.assertRaises(bundle.BundleError):
                prior.metadata("amd64", self.run, artifact, self.now)

    def test_reject_other_repo_branch_run_source_or_failed_run(self):
        for field, value in (("id", 3), ("repository_id", 3), ("head_repository_id", 3),
                             ("head_branch", "other"), ("head_sha", "0"*40)):
            artifact = copy.deepcopy(self.artifact)
            artifact["workflow_run"][field] = value
            with self.subTest(field=field), self.assertRaises(bundle.BundleError):
                prior.metadata("amd64", self.run, artifact, self.now)
        with self.assertRaises(bundle.BundleError):
            prior.metadata("amd64", dict(self.run, conclusion="failure"), self.artifact, self.now)
        with self.assertRaises(bundle.BundleError):
            prior.metadata("arm64", self.run, self.artifact, self.now)

    def test_expired_or_wrong_digest_fail_closed(self):
        with self.assertRaises(bundle.BundleError):
            prior.metadata("amd64", self.run, self.artifact, dt.datetime(2027, 1, 7, tzinfo=dt.timezone.utc))
        with self.assertRaises(bundle.BundleError):
            prior.nested_archive("amd64", b"not the pinned ZIP")
        with self.assertRaises(bundle.BundleError):
            prior.nested_archive("amd64", bytes(prior.PINS["amd64"][1]))

    def test_same_or_incorrect_current_commit_not_accepted(self):
        with self.assertRaises(bundle.BundleError):
            prior.previous_ancestor(Path.cwd(), prior.SOURCE)
        with self.assertRaises(bundle.BundleError):
            prior.previous_ancestor(Path.cwd(), "0"*40)


if __name__ == "__main__":
    unittest.main()
