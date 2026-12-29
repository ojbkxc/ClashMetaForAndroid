// Isolated synthetic browser test control. Never imported by production.
import {createHomeGlobe} from "../globe-view.mjs";
import {ProjectionSessionFence} from "../model.mjs";
import {projection} from "./fixtures.mjs";
const raw=projection();
// Include actual synthetic front-hemisphere leaves, not fabricated rear arcs.
for(const [i,code,caption] of [[0,"CA","合成加拿大"],[1,"MX","合成墨西哥"],[3,"GB","合成英国"]]){
 raw.proxies.regions.push({id:code,label:caption});
 raw.proxies.rows[i].region_ids=[code];
 raw.proxies.rows[i].name=caption+" · 测试";
}
const fence=new ProjectionSessionFence(raw.status.token.owner,raw.host);
const g=createHomeGlobe(fence.project(raw));
document.getElementById("globe-fixture").append(g.element);
document.getElementById("spacer").style.height="1600px";
globalThis.syntheticGlobe={
 inspect:()=>g.inspect(),
 sample:(up=0,down=0)=>{
  raw.status.token.state_version=(BigInt(raw.status.token.state_version)+1n).toString();
  raw.traffic.upload=(BigInt(raw.traffic.upload)+BigInt(up)).toString();
  raw.traffic.download=(BigInt(raw.traffic.download)+BigInt(down)).toString();
  const model=fence.project(raw);if(model?.connected)g.update(model);
 },
 single:()=>{
  raw.status.token.state_version=(BigInt(raw.status.token.state_version)+1n).toString();
  raw.proxies.rows=raw.proxies.rows.filter(r=>r.id===raw.proxies.selected_id);
  raw.proxies.regions=raw.proxies.regions.filter(r=>r.id==="US");
  g.update(fence.project(raw));
 },
 offline:()=>g.update(fence.project(null)),
 dispose:()=>g.dispose(),
};
