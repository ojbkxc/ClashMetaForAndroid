"""Offline stable v2.0.3 lease preflight; no actual GitHub or git invocation."""
import copy
import json
import os
from pathlib import Path
import subprocess
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "tools/consolidate_release.sh"
OLD = "7f2071f944ff9f7664e4dd1ee2037c2e88d0e675"
TARGET = "b" * 40  # synthetic future successor; git ancestry is mocked
OLD_ID = 504132213
APK = "cmfa-v2.0.3-alpha-arm64-v8a.apk"
RELEASE = {
    "id": OLD_ID, "tag_name": "v2.0.3", "target_commitish": OLD,
    "draft": False, "prerelease": False, "body": "<!-- android-version-code: 200047 -->",
    "assets": [
        {"id": 10, "name": APK, "size": 26089179, "state": "uploaded",
         "digest": "sha256:2856248dc44059fa761c7225fdfe68cb989bf17a125bc05f8142901d83fe8f1f"},
        {"id": 11, "name": APK+".sha256", "size": 98, "state": "uploaded",
         "digest": "sha256:52e481fe7825b615f08519c8ad91364ed1b724414b53d4a4671cbb38f35ae26f"},
    ],
}

# Export mock functions to the child Bash. The only accepted commands are the
# intended read-only preflight calls; no PATH/network/auth or temp files needed.
WRAPPER = r'''
git() {
    case "$1 $2" in
        'rev-parse HEAD') printf '%s\n' "$FIX_HEAD" ;;
        'ls-remote origin')
            case "$3" in
                refs/tags/v2.0.3) printf '%s\t%s\n' "$FIX_REF" "$3" ;;
                refs/tags/v2.0.4)
                    if [[ "$FIX_V204" == true ]]; then printf '%s\t%s\n' "$FIX_HEAD" "$3"; fi ;;
                *) return 91 ;;
            esac ;;
        'merge-base --is-ancestor')
            [[ "$3" == "$FIX_REF" && "$4" == "$FIX_HEAD" && "$FIX_ANCESTOR" == true ]] ;;
        *) return 92 ;;
    esac
}
gh() {
    [[ "$1" == api ]] || return 93
    case "$2" in
        repos/ojbkxc/ClashMetaForAndroid/commits/main) printf '%s\n' "$FIX_MAIN" ;;
        repos/ojbkxc/ClashMetaForAndroid/releases/latest) printf '%s\n' "$FIX_LATEST" ;;
        repos/ojbkxc/ClashMetaForAndroid/releases/504132213) printf '%s\n' "$FIX_RELEASE" ;;
        --paginate)
            [[ "$3" == --slurp && "$4" == 'repos/ojbkxc/ClashMetaForAndroid/releases?per_page=100' ]] || return 94
            printf '%s\n' "$FIX_RELEASES"
            ;;
        *) return 95 ;;
    esac
}
export -f git gh
bash -s -- preflight
'''

def preflight(source, release=RELEASE, releases=None, **override):
    env = dict(os.environ, GITHUB_REPOSITORY="ojbkxc/ClashMetaForAndroid",
               TAG="v2.0.3", CODE="200048", GITHUB_SHA=TARGET,
               FIX_HEAD=TARGET, FIX_MAIN=TARGET, FIX_REF=OLD, FIX_LATEST=str(OLD_ID),
               FIX_V204="false", FIX_ANCESTOR="true",
               FIX_RELEASE=json.dumps(release),
               FIX_RELEASES=json.dumps([releases if releases is not None else [release]]))
    env.update(override)
    return subprocess.run(["bash", "-c", WRAPPER], input=source, env=env,
                          text=True, capture_output=True, timeout=10)

class StableReleasePreflightTest(unittest.TestCase):
    def setUp(self):
        self.source = SCRIPT.read_text()

    def test_exact_verified_lease_only(self):
        result=preflight(self.source)
        self.assertEqual(result.returncode,0,result.stderr)

    def test_stale_code_wrong_tag_main_or_ancestry_fails(self):
        for changes in (
            {"CODE":"200047"},{"CODE":"200049"},{"TAG":"v2.0.4"},
            {"GITHUB_REPOSITORY":"another/repo"},{"FIX_MAIN":OLD},
            {"FIX_HEAD":OLD},{"FIX_REF":"f"*40},{"FIX_LATEST":"1"},
            {"FIX_V204":"true"},{"FIX_ANCESTOR":"false"},
        ):
            with self.subTest(changes=changes):
                self.assertNotEqual(preflight(self.source,**changes).returncode,0)

    def test_missing_changed_or_extra_release_fails(self):
        for releases in ([],[dict(RELEASE,id=OLD_ID+1)],[RELEASE,dict(RELEASE,id=OLD_ID+1,draft=True)]):
            with self.subTest(releases=len(releases)):
                self.assertNotEqual(preflight(self.source,releases=releases).returncode,0)
        for changed in (
            dict(RELEASE,target_commitish="f"*40),dict(RELEASE,draft=True),
            dict(RELEASE,prerelease=True),dict(RELEASE,body="<!-- android-version-code: 200046 -->"),
            dict(RELEASE,tag_name="v2.0.4"),
        ):
            with self.subTest(changed=changed):
                self.assertNotEqual(preflight(self.source,release=changed).returncode,0)

    def test_asset_lease_rejects_digest_size_name_state_and_extra(self):
        for index,key,value in ((0,"digest","sha256:"+"a"*64),(1,"digest","sha256:"+"b"*64),
                                (0,"size",26089178),(1,"size",97),(0,"name","unapproved.apk"),
                                (1,"state","new")):
            changed=copy.deepcopy(RELEASE)
            changed["assets"][index][key]=value
            with self.subTest(index=index,key=key):
                self.assertNotEqual(preflight(self.source,release=changed).returncode,0)
        changed=copy.deepcopy(RELEASE)
        changed["assets"].append(dict(changed["assets"][0],id=12))
        self.assertNotEqual(preflight(self.source,release=changed).returncode,0)

if __name__ == "__main__":
    unittest.main()
