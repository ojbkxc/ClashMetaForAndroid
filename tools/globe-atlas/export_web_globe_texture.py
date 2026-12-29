#!/usr/bin/env python3
"""Copy the exact shared Android Blue Marble derivative to the Web static bundle.

No fetching, no second resizer, no independent artwork. The source is the
approved 512x256 JPEG generated from NASA's July 2004 Blue Marble Next
Generation WGS84 Plate Carrée source by the Android artwork lane.
"""
from __future__ import annotations
import argparse
import hashlib
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
SOURCE=ROOT/"design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg"
TARGET=ROOT/"platform/web-ui/globe-earth-texture.jpg"
APPROVED_SHA256="5703db162a3da480e75d184bd28dbb2c6d46dd4bb0893f40e4e85cfc881f18c2"


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--android",type=Path,default=SOURCE)
    parser.add_argument("--output",type=Path,default=TARGET)
    parser.add_argument("--check",action="store_true")
    a=parser.parse_args()
    data=a.android.read_bytes()
    digest=hashlib.sha256(data).hexdigest()
    if len(data)!=33753 or digest!=APPROVED_SHA256:
        raise SystemExit("Not the approved exact Android 512x256 Blue Marble derivative; review asset change")
    if a.check:
        if not a.output.is_file() or a.output.read_bytes()!=data:
            raise SystemExit("Web globe texture differs from the approved source")
    else:
        a.output.write_bytes(data)
    print(f"Exact shared offline texture: {len(data)} bytes, SHA256 {digest}")


if __name__=="__main__":
    main()
