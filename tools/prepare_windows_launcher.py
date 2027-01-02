"""Prepare the v2.0.4 single-click Windows hotfix from pinned release inputs."""
import argparse
import json
from pathlib import Path
import shutil
from zipfile import ZipFile

from package_rust_desktop import verify_binary, verify_packaged_manifest, sha256_file

BASE = "6ede88b049e518669a9aa5be3ecde3e4c7c0a69e"
ZIP_SHA = {
    "amd64": "46e3a2d73acf250ea7b2a483e1e4c9a6a1a6a4e605d54cb462c3f1a6ddb80222",
    "arm64": "96559a8213c02e378bbbfbb8bd91e4ceaf34a39de96083fe6034e3b66e9cba08",
}


def prepare(archive, arch, desktop, source, folder):
    if sha256_file(archive) != ZIP_SHA[arch]:
        raise ValueError("unexpected Windows source ZIP")
    folder.mkdir()
    with ZipFile(archive) as bundle:
        for item in bundle.infolist():
            name = Path(item.filename).name
            if item.filename != f"{archive.stem}/{name}" or name in ("", ".", ".."):
                raise ValueError("unexpected Windows entry")
            with (folder / name).open("xb") as out, bundle.open(item) as src:
                shutil.copyfileobj(src, out)
    # Original distribution gate also checks the separately supplied core.
    manifest = verify_packaged_manifest(archive, "2.0.4", BASE)
    if not manifest["desktop_gui"] or manifest["arch"] != arch:
        raise ValueError("incorrect desktop flavor")
    receipt = verify_binary(desktop, manifest["target"])
    name = "lxseek-desktop.exe"
    shutil.copyfile(desktop, folder / name)
    manifest["desktop_binary"] = dict(receipt, packaged_name=name)
    manifest["payloads"][name] = {k: receipt[k] for k in ("bytes", "sha256")}
    manifest["desktop_hotfix_source"] = source
    manifest["native_smoke_executed"] = False
    (folder / "BUILD-MANIFEST.json").write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("arch", choices=ZIP_SHA)
    parser.add_argument("desktop", type=Path)
    parser.add_argument("source")
    parser.add_argument("folder", type=Path)
    prepare(**vars(parser.parse_args()))
