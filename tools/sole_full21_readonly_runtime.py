"""Independent full21 READ-ONLY runtime for a sole v2.0.4 release.

No upload, delete, tag or metadata operation. Uses authenticated existing
sole-release observer and canonical API/public downloads. Pure fixture
dependencies are injectable only through collect_evidence, not live runtime.
"""
from pathlib import Path
import os
import stat
import tempfile
import time
import urllib.error
import urllib.request

import combined_release_replacement_model as model
import publish_dual_release as android
import release_asset_roles as roles
import combined_release_replacement_journal as journal
from dataclasses import asdict

VERSION="2.0.4"
TAG="v2.0.4"
RELEASE_ID=507503980
NAMES=frozenset(roles.role_names(VERSION,"combined"))
PRODUCT="1e21958431e3bd626c2f1bf52b9de35fbbb585e7"
need=roles.need


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self,req,fp,code,msg,headers,newurl):
        return None


def verify_absent_public(name,*,sleep_fn=time.sleep,opener=None):
    """Canonical direct GitHub 404/410 only, never a CDN redirect's 404.
    Bounded read-only polling handles stale CDN/API propagation.
    """
    need(name in NAMES,"unexpected absent role")
    url=f"https://github.com/{android.REPO}/releases/download/{TAG}/{name}"
    request=urllib.request.Request(url,headers={
        "Cache-Control":"no-cache, no-store, max-age=0","Pragma":"no-cache",
        "Accept-Encoding":"identity","User-Agent":"cmfa-sole-absence-readback"})
    opener=opener or urllib.request.build_opener(urllib.request.ProxyHandler({}),NoRedirect())
    for delay in (0,5,10,20,40,80):
        if delay:
            sleep_fn(delay)
        try:
            with opener.open(request,timeout=30) as response:
                need(response.geturl()==url and response.status==200,
                     "unexpected public response for absent role")
        except urllib.error.HTTPError as exc:
            need(exc.geturl()==url,"redirected error is not canonical absence")
            if exc.code in (404,410):
                return
            if exc.code in (301,302,303,307,308):
                continue
            raise roles.Refused("canonical public absence not verifiable") from None
        except OSError as exc:
            raise roles.Refused("canonical absence transport uncertain") from exc
    raise roles.Refused("deleted canonical role still publicly visible")


def measure(directory,expected):
    directory=Path(directory)
    entries={p.name:p for p in directory.iterdir()}
    need(set(entries)==set(expected),"wrong readback file inventory")
    result={}
    for name,path in entries.items():
        st=path.lstat()
        need(stat.S_ISREG(st.st_mode) and st.st_nlink==1 and not path.is_symlink()
             and 0<st.st_size<=android.MAX_APK,"unsafe readback file")
        result[name]=(st.st_size,"sha256:"+android.file_sha(path))
    return result


def verify_present_checksums(directory,measured):
    directory=Path(directory)
    for name in measured:
        if not name.endswith(".sha256"):
            continue
        parent=name.removesuffix(".sha256")
        need(parent in measured,"sidecar without its exact parent")
        expected=f"{measured[parent][1].removeprefix('sha256:')}  {parent}\n".encode("ascii")
        need((directory/name).stat().st_size==len(expected)
             and (directory/name).read_bytes()==expected,"present sidecar differs")
    if "SHA256SUMS.txt" in measured:
        covered=roles.role_names(VERSION,"desktop")-{"SHA256SUMS.txt"}
        need(covered<=set(measured),"desktop index without full covered role set")
        payloads=[name for name,role in roles.expected_roles(VERSION).items()
                  if role is roles.Role.DESKTOP]
        expected="".join(f"{measured[name][1].removeprefix('sha256:')}  {name}\n"
                         for name in sorted(payloads)).encode("ascii")
        path=directory/"SHA256SUMS.txt"
        need(path.stat().st_size==len(expected) and path.read_bytes()==expected,
             "present desktop checksum index differs")


def check_readback(value,live):
    expected=model.inventory(live.release)
    rows=journal.strict_json(journal.canonical(model.rows(expected)))
    need(type(value) is dict and set(value)=={"observation","api","public","absent"}
         and value["observation"]==journal.hash_value(asdict(live))
         and set(expected)<=NAMES
         and journal.canonical(value["api"])==journal.canonical(rows)
         and journal.canonical(value["public"])==journal.canonical(rows)
         and value["absent"]==sorted(NAMES-set(expected)),
         "independent readback evidence differs")
    return expected


def make_readback(live,api_bytes,public_bytes,absent):
    value={"observation":journal.hash_value(asdict(live)),
           "api":journal.strict_json(journal.canonical(model.rows(api_bytes))),
           "public":journal.strict_json(journal.canonical(model.rows(public_bytes))),
           "absent":sorted(absent)}
    check_readback(value,live)
    return value


def collect_evidence(live,observer,downloads,absence,root):
    """Pure coordinator over read-only callbacks; returns two measured maps.

    Actual LiveReadOnlyRuntime wires only the existing authenticated source.
    No release operation is available via this class or function.
    """
    need(type(live) is model.SoleObserved and live.release.id==RELEASE_ID
         and live.release.tag==TAG and live.latest_id==RELEASE_ID
         and live.other_release_ids==() and live.other_tag_refs==(),
         "not exact current sole release")
    expected=model.inventory(live.release)
    present=set(expected)
    need(present<=NAMES,"unexpected current role")
    def recheck():
        need(observer()==live,"sole identity changed during readback")
    root=Path(root)
    recheck()
    public=Path(downloads(root,present,recheck))
    need(public==root/"public" and public.resolve()==public
         and (root/"api").resolve()==root/"api",
         "wrong independent readback directories")
    api_bytes=measure(root/"api",present)
    public_bytes=measure(public,present)
    need(api_bytes==public_bytes==expected,"independent API/public bytes differ")
    verify_present_checksums(root/"api",api_bytes)
    verify_present_checksums(public,public_bytes)
    absent=NAMES-present
    for name in sorted(absent):
        recheck()
        absence(name)
        recheck()
    recheck()
    return make_readback(live,api_bytes,public_bytes,absent)


class LiveReadOnlyRuntime:
    """Fixed existing read-only GitHub transport; no write method/token access."""
    def __init__(self,controller,private_root):
        need(android.commit_sha(controller),"invalid read-only controller")
        root=Path(private_root)
        st=root.lstat()
        need(root.is_absolute() and root.resolve()==root and stat.S_ISDIR(st.st_mode)
             and st.st_uid==os.geteuid() and stat.S_IMODE(st.st_mode)==0o700,
             "unsafe private readback root")
        self.controller=controller
        self.root=root
        import sole_combined_release_sign as signing
        self._signing=signing
        self._api=signing.ReadOnlyGitHub()

    def observe(self):
        return self._signing.observe_current(self._api,RELEASE_ID,self.controller)

    def readback(self):
        import combined_release_sign_only as historical
        live=self.observe()
        def downloads(path,present,recheck):
            return historical.exact_readback(self._api,live.release,present,path,recheck)
        # Temporary directories contain only independently fetched readbacks,
        # never source, backups or release candidates. Keep byte evidence hashes.
        with tempfile.TemporaryDirectory(prefix="sole-readback-",dir=self.root) as tmp:
            with android.public_readback_budget(300):
                return collect_evidence(live,self.observe,downloads,verify_absent_public,
                                        Path(tmp)/"readback")
