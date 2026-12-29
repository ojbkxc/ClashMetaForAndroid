#!/usr/bin/env python3
"""Offline pinned NASA Blue Marble texture derivative; no network access."""
import argparse
import hashlib
from pathlib import Path
from PIL import Image

SOURCE_SHA = "4f4240673a3a1b173d61b92ca4b07bac5fd17059ea5f725ba6da5a9c5386b7ba"

def main():
    p=argparse.ArgumentParser()
    p.add_argument("source",type=Path)
    p.add_argument("output",type=Path)
    p.add_argument("--width",type=int,choices=(512,1024),default=512)
    a=p.parse_args()
    if hashlib.sha256(a.source.read_bytes()).hexdigest()!=SOURCE_SHA:
        raise ValueError("The verified NASA July 2004 source image is required")
    with Image.open(a.source) as source:
        if source.size!=(5400,2700) or source.mode!="RGB":
            raise ValueError("Unexpected source geometry")
        source.resize((a.width,a.width//2),Image.Resampling.LANCZOS).save(
            a.output,format="JPEG",quality=88,subsampling=2,optimize=True)
    print(hashlib.sha256(a.output.read_bytes()).hexdigest())

if __name__=="__main__":
    main()
