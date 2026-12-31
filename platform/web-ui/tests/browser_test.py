#!/usr/bin/env python3
"""Real Chromium DOM/visual checks against a temporary loopback static test server.

No proxy/core, root helper or real host adapter is started. Fixture pages are
not part of the candidate deployable file allowlist.
"""
from __future__ import annotations
import argparse
import os
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from time import monotonic
from urllib.parse import urlsplit
from playwright.sync_api import sync_playwright

ROOT=Path(__file__).resolve().parents[1]
FILES={"/","/index.html","/main.mjs","/model.mjs","/ui.mjs","/styles.css","/globe-model.mjs","/globe-view.mjs","/globe-atlas.mjs","/globe-texture.mjs","/globe-earth-texture.jpg","/brand-logo.png",
       "/tests/fixtures.mjs","/tests/preview.html","/tests/preview.mjs",
       "/tests/preview-large.html","/tests/preview-large.mjs",
       "/tests/preview-global.html","/tests/preview-global.mjs","/tests/globe-preview.html","/tests/globe-preview.mjs"}
class Handler(SimpleHTTPRequestHandler):
    def do_GET(self):
        if urlsplit(self.path).path not in FILES:
            self.send_error(404)
            return
        super().do_GET()
    def log_message(self,*args): pass

def run(output: Path|None):
    server=ThreadingHTTPServer(("127.0.0.1",0),partial(Handler,directory=str(ROOT)))
    thread=Thread(target=server.serve_forever, daemon=True);thread.start()
    url=f"http://127.0.0.1:{server.server_port}"
    passed=0
    try:
        with sync_playwright() as p:
            browser=p.chromium.launch(executable_path=os.environ.get("WEBUI_CHROMIUM") or None,headless=True)
            context=browser.new_context()
            external=[];errors=[];writes=[]
            def requests(route):
                if not route.request.url.startswith(url+"/"):
                    external.append(route.request.url);route.abort()
                elif route.request.method!="GET":
                    writes.append(route.request.method);route.abort()
                else:route.continue_()
            context.route("**/*",requests)
            page=context.new_page()
            page.on("pageerror",lambda error:errors.append(str(error)))
            def click(name):
                page.get_by_role("button", name=name, exact=True).click()
            def geometry():
                result=page.evaluate("""() => {
                    let main=document.querySelector('main.main'), nav=document.querySelector('nav.nav'), toolbar=document.querySelector('.toolbar');
                    const noOverflow=main.scrollWidth<=main.clientWidth+1 &&
                        document.documentElement.scrollWidth<=innerWidth+1 &&
                        nav.scrollWidth<=nav.clientWidth+1 && toolbar.scrollWidth<=toolbar.clientWidth+1;
                    const hit=[...document.querySelectorAll('button')].filter(el=>el.getClientRects().length)
                        .every(el=>el.getBoundingClientRect().height>=47.9);
                    return {noOverflow,hit,area:main.getBoundingClientRect().height,
                      navVisible:nav.getBoundingClientRect().top>=0&&nav.getBoundingClientRect().bottom<=innerHeight+.5,
                      font:getComputedStyle(document.documentElement).fontSize};
                }""")
                assert result["noOverflow"], result
                assert result["hit"], result
                assert result["area"]>=70,result
                assert result["navVisible"],result
                return result
            # Production URL query cannot enable a fixture or display live state.
            page.set_viewport_size({"width":360,"height":800})
            page.goto(url+"/?fixture=1&connected=true");page.wait_for_selector(".status-head")
            assert page.locator(".status-head").inner_text()=="无法确认状态"
            page.wait_for_function("document.querySelector('.sidebar-brand-mark')?.complete && document.querySelector('.sidebar-brand-mark').naturalWidth === 128")
            assert page.locator("link[rel=icon]").get_attribute("href")=="./brand-logo.png"
            assert page.locator(".sidebar-brand-mark").get_attribute("alt")==""
            assert page.locator("nav button").count()==1
            assert page.locator(".fixture").count()==0
            page.wait_for_selector('.home-globe[data-texture="ready"]')
            assert page.locator(".home-globe").get_attribute("data-regions")=="0"
            assert page.locator(".home-globe").get_attribute("data-current")=="no"
            assert page.locator(".home-globe").get_attribute("data-moving")=="false"
            assert page.locator("button.home-globe").count()==0
            assert page.locator(".traffic-rank").count()==0
            assert not page.get_by_role("button",name="分流",exact=True).count()
            assert page.get_by_text("当前不能启动、停止或修改配置。",exact=False).count()==1
            click("界面设置");click("深色");assert page.locator("html").get_attribute("data-theme")=="dark"
            click("返回");assert page.locator(".status-head").inner_text()=="无法确认状态"
            geometry();passed+=1
            page.wait_for_selector('.home-globe[data-texture="ready"]')
            if output: page.screenshot(path=str(output/"production-offline.png"))

            for width,height in [(320,720),(360,800),(393,852),(412,915),
                                 (600,820),(844,390),(899,680),(900,700),(1280,800)]:
                for font in (1,1.3,1.5):
                    for scheme in ("light","dark"):
                        page.emulate_media(color_scheme=scheme,reduced_motion="reduce")
                        page.set_viewport_size({"width":width,"height":height})
                        page.goto(url+"/tests/preview.html");page.wait_for_selector(".fixture")
                        page.evaluate("(f)=>document.documentElement.style.fontSize=(f*100)+'%'",font)
                        result=geometry();assert abs(float(result["font"].removesuffix("px"))-16*font)<.3,result
                        assert page.locator(".fixture").inner_text().startswith("合成设计预览")
                        assert page.locator(".status-head").inner_text()=="核心与接入已验证"
                        page.wait_for_selector('.home-globe[data-texture="ready"]')
                        assert page.locator(".home-globe").get_attribute("data-regions")=="4"
                        assert page.locator(".home-globe").get_attribute("data-current")=="yes"
                        assert page.locator(".home-globe").get_attribute("data-moving")=="false"
                        # Active ranking is below the profile, with only positive values.
                        rank=page.locator(".traffic-rank")
                        assert rank.count()==1 and rank.locator(".rank-row").count()==3
                        assert rank.get_by_text("活跃连接快照 · 非累计流量").count()==1
                        assert rank.get_by_text("仅显示部分已观测数据").count()==1
                        assert rank.locator("progress").first.get_attribute("value")=="1000"
                        assert rank.get_by_text("未知或未公开",exact=True).count()==1
                        # Theme, navigation and card layout are the real document.
                        click("代理");geometry()
                        if width>=600:assert page.locator(".node-grid").evaluate("e=>getComputedStyle(e).gridTemplateColumns.split(' ').length")==3
                        else:assert page.locator(".node-grid").evaluate("e=>getComputedStyle(e).gridTemplateColumns.split(' ').length")==2
                        assert page.locator(".node-card").count()==20
                        assert page.locator(".node-card.selected").count()==1
                        assert page.locator(".node-card:first-child .latency").count()==0
                        assert page.locator(".latency").count()==16
                        page.get_by_role("button",name="香港 5",exact=True).click()
                        assert page.locator(".node-card").count()==5
                        page.get_by_role("searchbox",name="搜索节点或协议").fill("日本")
                        assert page.get_by_text("没有匹配的节点",exact=True).count()==1
                        click("清空筛选");assert page.locator(".node-card").count()==20
                        click("分流");geometry()
                        assert page.get_by_text("已载入",exact=True).count()==1
                        click("应用");assert page.get_by_text("示意应用 B",exact=True).count()==1
                        click("返回");click("订阅");geometry()
                        assert page.locator("progress").count()==1
                        assert page.locator("progress").get_attribute("value")=="24"
                        click("工具");geometry()
                        assert page.get_by_text("系统代理",exact=True).count()==1
                        click("界面设置");geometry()
                        # No background motion or remote requests, even during fixture browsing.
                        assert page.evaluate("document.getAnimations().length")==0
                        passed+=1
                        if output and font==1 and (width,scheme) in ((320,"light"),(393,"dark"),(1280,"light"),(844,"dark")):
                            click("返回");click("概览");geometry();page.wait_for_selector('.home-globe[data-texture="ready"]');page.screenshot(path=str(output/f"home-{width}-{scheme}.png"))
                            click("代理");geometry();page.screenshot(path=str(output/f"proxies-{width}-{scheme}.png"))
            # Actual rank tabs, local expansion, long names and empty category.
            for width,height,scheme in [(320,720,"light"),(393,852,"dark"),(1280,800,"light")]:
                page.set_viewport_size({"width":width,"height":height})
                page.emulate_media(color_scheme=scheme,reduced_motion="reduce")
                page.goto(url+"/tests/preview.html");page.wait_for_selector(".traffic-rank")
                rank=page.locator(".traffic-rank");geometry()
                rank.get_by_role("button",name="查看更多",exact=True).click()
                assert rank.locator(".rank-row").count()==5
                long_label=rank.locator(".rank-heading h3").last
                assert long_label.get_attribute("title")==long_label.inner_text()
                assert long_label.evaluate("e=>e.getBoundingClientRect().height<=2*parseFloat(getComputedStyle(e).lineHeight)+1")
                geometry()
                if output:rank.screenshot(path=str(output/f"ranking-{width}-{scheme}.png"))
                rank.get_by_role("button",name="收起",exact=True).click()
                assert rank.locator(".rank-row").count()==3
                rank.get_by_role("button",name="网站",exact=True).click()
                assert rank.locator(".rank-row").count()==1
                assert rank.get_by_text("合成网站 A",exact=True).count()==1
                rank.get_by_role("button",name="节点",exact=True).click()
                assert rank.locator(".rank-row").count()==0
                assert rank.get_by_text("该类别暂无可验证流量",exact=True).count()==1
                assert rank.get_by_role("button",name="查看更多",exact=True).count()==0
                geometry()
                click("代理");assert page.locator(".traffic-rank").count()==0
                click("概览");assert page.locator(".rank-row").count()==3
                passed+=1
            # Physical keyboard interaction / focus, zoomed short viewport.
            page.set_viewport_size({"width":360,"height":300})
            page.goto(url+"/tests/preview.html");page.wait_for_selector(".fixture");click("代理")
            search=page.get_by_role("searchbox")
            search.focus();search.press("a");assert search.input_value()=="a"
            search.press("Tab");assert page.evaluate("document.activeElement.tagName")== "BUTTON"
            geometry();passed+=1
            # Global mode cannot navigate to a route page; platform menus differ.
            page.set_viewport_size({"width":412,"height":820})
            page.goto(url+"/tests/preview-global.html");page.wait_for_selector(".fixture")
            assert page.locator(".traffic-rank").count()==0
            click("代理")
            assert page.get_by_text("当前模式：全局",exact=True).count()==1
            assert page.get_by_role("button",name="分流",exact=True).count()==0
            click("工具");assert page.get_by_text("系统代理",exact=True).count()==0
            passed+=1
            # Real 4096-node browser page with bounded DOM, exact search and paging.
            page.set_viewport_size({"width":1280,"height":800})
            page.goto(url+"/tests/preview-large.html");page.wait_for_selector(".fixture");click("代理")
            assert page.locator(".node-card").count()==60
            assert page.get_by_text("共 4096 项 · 只读",exact=True).count()==1
            click("下一页");assert page.get_by_text("2 / 69",exact=True).count()==1
            search=page.get_by_role("searchbox");search.fill("4096")
            assert page.locator(".node-card").count()==1
            assert page.locator(".node-card h3").inner_text().endswith("4096")
            geometry();passed+=1
            # Actual local texture and bounded canvas activity, using a
            # separately watermarked synthetic owner/session projection.
            page.set_viewport_size({"width":360,"height":720})
            page.emulate_media(color_scheme="light",reduced_motion="no-preference")
            page.goto(url+"/tests/globe-preview.html")
            page.wait_for_selector('.home-globe[data-texture="ready"]')
            info=lambda:page.evaluate("syntheticGlobe.inspect()")
            def wait_globe(predicate):
                # Poll data through direct Playwright evaluation, without
                # wait_for_function's internal JavaScript eval under CSP.
                deadline=monotonic()+4
                while not predicate(info()):
                    if monotonic()>=deadline: raise AssertionError(info())
                    page.wait_for_timeout(20)
            wait_globe(lambda s:s["intersecting"])
            assert info()["frames"]==0 and info()["rasterBuilds"]==1
            assert info()["arcCount"]==2 and info()["regionCount"]==7
            pixels=page.locator(".globe-map").evaluate("""e=>{
              const c=e.getContext("2d"),w=e.width,h=e.height;
              const corner=c.getImageData(0,0,1,1).data;
              const middle=c.getImageData(Math.floor(w/2),Math.floor(h/2),1,1).data;
              return {corner:corner[3],center:Array.from(middle),w,h};
            }""")
            assert pixels["corner"]==0 and pixels["center"]==[8,118,91,255] and pixels["w"]<=264
            page.evaluate("syntheticGlobe.sample(0,0)");page.wait_for_timeout(60)
            page.evaluate("syntheticGlobe.sample(0,0)");page.wait_for_timeout(100)
            assert info()["frames"]==0 and not info()["moving"] and info()["rasterBuilds"]==1
            if output:page.locator(".home-globe").screenshot(path=str(output/"synthetic-light-gray-texture.png"))
            page.evaluate("syntheticGlobe.sample(5,1)")
            wait_globe(lambda s:s["moving"])
            page.wait_for_timeout(1150);count=info()["frames"]
            assert 1<=count<=25 and not info()["moving"] and info()["rasterBuilds"]==1,info()
            page.wait_for_timeout(150);assert info()["frames"]==count
            passed+=1
            # Reduced motion stops a running event and suppresses new events.
            page.evaluate("syntheticGlobe.sample(1,0)")
            wait_globe(lambda s:s["moving"])
            page.emulate_media(reduced_motion="reduce")
            wait_globe(lambda s:not s["moving"])
            count=info()["frames"]
            page.evaluate("syntheticGlobe.sample(10,0)");page.wait_for_timeout(100)
            page.evaluate("syntheticGlobe.sample(10,0)");page.wait_for_timeout(120)
            assert info()["frames"]==count and not info()["moving"]
            passed+=1
            # Actual viewport visibility cancels motion and does not auto-resume.
            page.emulate_media(reduced_motion="no-preference")
            page.evaluate("syntheticGlobe.sample(0,0)");page.wait_for_timeout(60)
            page.evaluate("syntheticGlobe.sample(0,2)")
            wait_globe(lambda s:s["moving"])
            page.evaluate("window.scrollTo(0,document.body.scrollHeight)")
            wait_globe(lambda s:not s["intersecting"] and not s["moving"])
            count=info()["frames"];page.wait_for_timeout(150);assert info()["frames"]==count
            page.evaluate("window.scrollTo(0,0)")
            wait_globe(lambda s:s["intersecting"])
            page.wait_for_timeout(100);assert info()["frames"]==count
            # Single-region actual delta may pulse its own current center,
            # never fabricate a second location/line/particle.
            page.evaluate("syntheticGlobe.single()")
            assert info()["arcCount"]==0 and info()["regionCount"]==1
            page.evaluate("syntheticGlobe.sample(0,0)");page.wait_for_timeout(60)
            page.evaluate("syntheticGlobe.sample(2,0)")
            wait_globe(lambda s:s["moving"])
            assert info()["frames"]>count
            # Offline clears selected geography and cancels future activity.
            page.evaluate("syntheticGlobe.offline()")
            page.wait_for_selector('.home-globe[data-state="neutral"][data-regions="0"]')
            assert not info()["moving"] and info()["markerCount"]==0 and info()["arcCount"]==0
            page.evaluate("syntheticGlobe.dispose()")
            assert info()["disposed"] and not info()["moving"]
            passed+=1
            assert not external, external
            assert not writes, writes
            assert not errors, errors
            browser.close()
    finally:
        server.shutdown();server.server_close();thread.join(timeout=3)
    print(f"{passed} real Chromium scenarios passed; zero external requests, write methods or script errors.")

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--screenshots",type=Path)
    args=parser.parse_args()
    if args.screenshots:args.screenshots.mkdir(parents=True,exist_ok=True)
    run(args.screenshots)
