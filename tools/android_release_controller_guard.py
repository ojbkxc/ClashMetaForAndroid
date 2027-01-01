"""Exact release-only controller delta guard, no network writes."""
import hashlib, os
import publish_dual_release as android
import release_asset_roles as roles
need=roles.need

ALLOWED_DELTA = {
    ".github/workflows/android-partial-one-operation.yaml",
    ".github/workflows/android-partial-review-only.yaml",
    "tools/android_release_controller_guard.py","tools/combined_release_sign_only.py",
    "tools/android_partial_review_workflow.py","tools/test_android_partial_review_workflow.py",
    "tools/combined_release_replacement_model.py", "tools/combined_release_replacement_journal.py",
    "tools/android_partial_release_model.py", "tools/test_android_partial_release_model.py",
    "tools/test_android_partial_delivery_contract.py", "tools/android_partial_admin_preflight.py",
    "tools/test_android_partial_admin_preflight.py", "tools/android_partial_one_operation.py",
    "tools/test_android_partial_one_operation.py", "tools/android_partial_workflow_materialize.py",
    "tools/test_android_partial_workflow.py",
    "docs/ANDROID-PRIORITY-PARTIAL-RELEASE-MODEL.md","docs/ANDROID-PARTIAL-DELIVERY-CONTRACT.md",
    "docs/ANDROID-PARTIAL-ADMIN-PREFLIGHT.md","docs/ANDROID-PARTIAL-ONE-OPERATION.md",
    "tools/combined_release_review_preflight.py","tools/test_combined_release_review_preflight.py",
    "docs/COMBINED-RELEASE-REVIEW-PACKET.md",
}


def verify_controller(product, controller, delta_sha, workflow):
    need(android.commit_sha(product) and android.commit_sha(controller)
         and android.sha_hex(delta_sha) and product != controller, "invalid controller/source pin")
    need(android.require_ci_main() == controller and os.environ.get("GITHUB_WORKFLOW_SHA") == controller
         and os.environ.get("GITHUB_WORKFLOW_REF") ==
             f"{android.REPO}/.github/workflows/{workflow}@refs/heads/main",
         "unexpected release-only controller identity")
    android.run("git","merge-base","--is-ancestor",product,controller)
    raw=android.out("git","diff","--name-only","-z","--no-renames",product,controller)
    paths=raw.decode("utf-8").split("\0")
    need(paths[-1] == "" and len(paths)>1 and len(paths[:-1]) == len(set(paths[:-1]))
         and set(paths[:-1]) <= ALLOWED_DELTA, "controller contains non-release delta")
    diff=android.out("git","diff","--binary","--full-index","--no-ext-diff","--no-renames",product,controller)
    need(hashlib.sha256(diff).hexdigest()==delta_sha, "controller delta proof differs")

