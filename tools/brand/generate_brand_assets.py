#!/usr/bin/env python3
"""Derive icon sizes from the exact owner-approved RGBA artwork. No redraw."""
import argparse
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
from PIL import Image

ROOT=Path(__file__).resolve().parents[2]
SOURCE=ROOT/"brand/blueplanet-official.png"
SOURCE_SHA="c0c02710183b85295179068f5cf6f899fa4de22b56caf410c8d466087dd330af"
DENSITIES={"mdpi":48,"hdpi":72,"xhdpi":96,"xxhdpi":144,"xxxhdpi":192}

def resize(source,size):
    # Pillow resamples RGBA in premultiplied-alpha form before unpremultiplying.
    # No background, thresholding, edge cleanup, cropping or artistic change.
    return source.resize((size,size),Image.Resampling.LANCZOS)

def fit(source,width,height,size):
    out=Image.new("RGBA",(width,height),(0,0,0,0))
    # paste without a mask preserves the resized pixel alpha, not alpha squared.
    out.paste(resize(source,size),((width-size)//2,(height-size)//2))
    return out

def encoded(im,path):
    result=BytesIO()
    if path.suffix==".webp":
        im.save(result,"WEBP",lossless=True,quality=100,method=6,exact=True)
    else:
        im.save(result,"PNG",optimize=True)
    return result.getvalue()

def outputs(source):
    result={}
    for density,size in DENSITIES.items():
        # Four dp total padding (2dp per edge at mdpi). Whole source retained.
        result[f"app/src/main/res/mipmap-{density}/ic_launcher.png"]=fit(
            source,size,size,round(size*44/48))
    # 108dp adaptive foreground at xxxhdpi, entire source scaled to 64dp.
    # The important egg stays inside the 66dp safe circle; only vanishing
    # low-alpha tips can be clipped by OEM masks. Background is a separate
    # transparent XML color, never raster-baked.
    result["app/src/main/res/drawable-xxxhdpi/ic_launcher_foreground.webp"]=fit(source,432,432,256)
    result["design/src/main/res/drawable-nodpi/ic_brand_mark.webp"]=resize(source,256)
    for n in ("ic_launcher-playstore.png","ic_launcher-web.png"):
        result["app/src/main/"+n]=resize(source,512)
    result["app/src/main/res/mipmap-xhdpi/ic_banner.png"]=fit(source,320,180,160)
    result["platform/web-ui/brand-logo.png"]=resize(source,128)
    return result

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--check",action="store_true")
    a=p.parse_args()
    assert sha256(SOURCE.read_bytes()).hexdigest()==SOURCE_SHA,"owner source digest mismatch"
    source=Image.open(SOURCE)
    assert source.mode=="RGBA" and source.size==(1254,1254),"unexpected original format"
    records={}
    for rel,im in outputs(source).items():
        path=ROOT/rel
        data=encoded(im,path)
        hist=im.getchannel("A").histogram()
        assert hist[0]>0 and sum(hist[1:255])>0,rel+" loses real alpha"
        if a.check:
            # Compare exact decoded pixels for cross-version encoder tolerance;
            # independently check committed encoded hash below.
            with Image.open(path) as actual:
                assert actual.mode=="RGBA" and actual.size==im.size and actual.tobytes()==im.tobytes(),rel+" differs"
            data=path.read_bytes()
        else:
            path.parent.mkdir(parents=True,exist_ok=True)
            path.write_bytes(data)
        records[rel]={"width":im.width,"height":im.height,"sha256":sha256(data).hexdigest(),
                      "bytes":len(data),"transparent":hist[0],"translucent":sum(hist[1:255])}
    manifest={"source":"brand/blueplanet-official.png","sourceSha256":SOURCE_SHA,"assets":records}
    path=ROOT/"brand/asset-manifest.json"
    if a.check:
        assert json.loads(path.read_text())==manifest,"asset manifest differs"
    else:
        path.write_text(json.dumps(manifest,indent=2,sort_keys=True)+"\n")
    print("Verified exact owner source and",len(records),"alpha-preserving variants")

if __name__=="__main__":main()
