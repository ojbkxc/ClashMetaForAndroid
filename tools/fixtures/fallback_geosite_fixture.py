"""Generate deterministic synthetic DNS/GeoSite fixtures (no external data)."""
import hashlib
from pathlib import Path
import sys


def field(num, data):
    assert 0 < len(data) < 128
    return bytes((num * 8 + 2, len(data))) + data


def domain(kind, value):
    return field(2, bytes((8, kind)) + field(2, value.encode("ascii")))


def site(name, entries):
    return field(1, field(1, name.encode("ascii")) + b"".join(entries))


def generate(home):
    home.mkdir(mode=0o700)
    (home / "meow").mkdir(mode=0o700)
    geo = (site("CN", [domain(3, "verify.invalid")])
           + site("FIXTURE", [domain(2, "geo.invalid"), domain(3, "exact.invalid")]))
    yaml = b"""dns:
  enable: true
  enhanced-mode: redir-host
  nameserver: ['rcode://success']
  default-nameserver: [192.0.2.53]
  fallback: ['rcode://name_error']
  fallback-filter:
    geoip: false
    domain: [literal.invalid]
    geosite: [FIXTURE]
rules: ['GEOSITE,FIXTURE,REJECT', 'MATCH,DIRECT']
"""
    fixtures = (
        (home / "meow/geosite.dat", geo, 73, "5857a1788359e00c20684cf372472947d6e1c7e48c3d8e97132d1c59ce389a15"),
        (home / "config.yaml", yaml, 291, "c7ed941abc4890d9c6e6966748a5baeeedbb0420b61c33f329dcc18a8c4980cc"),
    )
    for path, raw, size, digest in fixtures:
        if len(raw) != size or hashlib.sha256(raw).hexdigest() != digest:
            raise RuntimeError("synthetic fixture bytes changed")
        with path.open("xb") as stream:
            stream.write(raw)
        if path.read_bytes() != raw:
            raise RuntimeError("synthetic fixture staging mismatch")
        print(f"{path.name} bytes={size} sha256={digest}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: fallback_geosite_fixture.py NEW_PRIVATE_DIR")
    generate(Path(sys.argv[1]))
