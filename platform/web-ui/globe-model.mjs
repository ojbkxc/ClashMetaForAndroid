// Geometry matches the Android offline HomeGlobeGeometry scene contract;
// decorative ISO label points and schematics, never locations or route proof.
// This isolated candidate is not imported by the production WebUI.
import {REGION_CODES,REGION_PAIR_COUNT,LAND_PAIR_COUNT,PACKED_LE_I16} from "./globe-atlas.mjs";
export const MAX_MARKERS=36, MAX_ARCS=8, MAX_PARTICLES=24, MIN_SEPARATION=.15;
export const MAX_SAMPLE_GAP_MS=2500, PULSE_MS=1000, FRAME_MS=40;
const DEG=Math.PI/180, FRONT=.76, REAR=.93, STEPS=12, PER_ARC=3;
const U64_MAX=18446744073709551615n;
const codes=Object.freeze(REGION_CODES.match(/../g));
const index=new Map(codes.map((c,i)=>[c,i]));
const byteString=atob(PACKED_LE_I16);
const binary=new Uint8Array(byteString.length);
for(let i=0;i<binary.length;i++)binary[i]=byteString.charCodeAt(i);
if(binary.length!==(REGION_PAIR_COUNT+LAND_PAIR_COUNT)*4||codes.length!==REGION_PAIR_COUNT)
  throw new Error("Invalid generated globe atlas");
const view=new DataView(binary.buffer);
function coordinateAt(i){
 return [view.getInt16(i*4,true)/100,view.getInt16(i*4+2,true)/100];
}
function sphere(lat,lon){const a=lat*DEG,b=lon*DEG;
 return [Math.cos(a)*Math.cos(b),Math.cos(a)*Math.sin(b),Math.sin(a)];
}
const regionCoordinates=codes.map((_,i)=>coordinateAt(i));
const regionSphere=regionCoordinates.map(c=>sphere(...c));
const landSphere=Array.from({length:LAND_PAIR_COUNT},(_,i)=>sphere(...coordinateAt(REGION_PAIR_COUNT+i)));
const known=id=>typeof id==="string"&&index.has(id);
const dot=(a,b)=>a[0]*b[0]+a[1]*b[1]+a[2]*b[2];
const vector=id=>regionSphere[index.get(id)];
const dist2=(a,b)=>(a.x-b.x)**2+(a.y-b.y)**2;
const distanceSquared=m=>m.x*m.x+m.y*m.y;
export function atlasCodes(){return codes;}
export function atlasCoordinate(id){return known(id)?[...regionCoordinates[index.get(id)]]:null;}
function projector(center){
 const lat=center[0]*DEG,lon=center[1]*DEG,normal=sphere(...center);
 const east=[-Math.sin(lon),Math.cos(lon),0];
 const north=[-Math.sin(lat)*Math.cos(lon),-Math.sin(lat)*Math.sin(lon),Math.cos(lat)];
 return v=>({x:dot(v,east),y:-dot(v,north),depth:dot(v,normal)});
}
function neutralCenter(ids){
 if(!ids.length)return [20,0];
 let x=0,y=0,z=0;
 for(const c of ids){const v=vector(c);x+=v[0];y+=v[1];z+=v[2];}
 if(Math.hypot(x,y,z)<1e-6)return [20,0];
 return [Math.atan2(z,Math.hypot(x,y))/DEG,Math.atan2(y,x)/DEG];
}
function markersFor(ids,current,project,showAll){
 const markers=[];if(current)markers.push({x:0,y:0,isCurrent:true,isRear:false,regionIds:[current]});
 let frontCount=markers.length,rearCount=0;
 const sep2=MIN_SEPARATION**2-1e-6;
 const free=(x,y)=>markers.every(m=>(m.x-x)**2+(m.y-y)**2>=sep2);
 for(const id of ids){
  if(id===current)continue;
  const p=project(vector(id)),rear=p.depth<0;
  if(rear&&!showAll)continue;
  const angle=Math.abs(p.x)+Math.abs(p.y)<1e-6?
    ((id.charCodeAt(0)*31+id.charCodeAt(1))%360)*DEG:Math.atan2(p.y,p.x);
  const x=rear?Math.cos(angle)*REAR:p.x*FRONT,y=rear?Math.sin(angle)*REAR:p.y*FRONT;
  let chosenX=x,chosenY=y,found=free(x,y);
  if(!found&&rear){
   for(let step=1;step<=4&&!found;step++)for(const sign of [1,-1]){
    const a=angle+sign*step*.17,qx=Math.cos(a)*REAR,qy=Math.sin(a)*REAR;
    if(free(qx,qy)){chosenX=qx;chosenY=qy;found=true;break;}
   }
  }else if(!found){
   for(let ring=1;ring<=2&&!found;ring++)for(let step=0;step<12;step++){
    const a=angle+step*Math.PI/6,d=MIN_SEPARATION*ring;
    const qx=x+Math.cos(a)*d,qy=y+Math.sin(a)*d;
    if(qx*qx+qy*qy<=FRONT*FRONT&&free(qx,qy)){chosenX=qx;chosenY=qy;found=true;break;}
   }
  }
  if(found&&(rear?rearCount<12:frontCount<24)){
   markers.push({x:chosenX,y:chosenY,isCurrent:false,isRear:rear,regionIds:[id]});
   if(rear)rearCount++;else frontCount++;
  }else{
   const point={x,y};let nearest=null,nearestDist=Infinity;
   for(const m of markers){
    if(m.isRear!==rear||m.isCurrent)continue;
    const d=dist2(m,point);if(d<nearestDist){nearest=m;nearestDist=d;}
   }
   // Same-hemisphere aggregation preserves all known IDs, never a fabricated
   // front position. The center stays a distinct marker when possible.
   (nearest??markers.find(m=>m.isRear===rear))?.regionIds.push(id);
  }
 }
 return markers.map(m=>Object.freeze({...m,regionIds:Object.freeze(m.regionIds)}));
}
function landFor(project){
 const values=[];for(const v of landSphere){const p=project(v);if(p.depth>=.025)values.push(p.x*.96,p.y*.96);}
 return new Float32Array(values);
}
function gridFor(project){
 const values=[];
 const line=(a,b)=>{if(a.depth>.025&&b.depth>.025)values.push(a.x*.96,a.y*.96,b.x*.96,b.y*.96);};
 for(let lat=-60;lat<=60;lat+=30){let a=project(sphere(lat,-180));
  for(let lon=-175;lon<=180;lon+=5){const b=project(sphere(lat,lon));line(a,b);a=b;}
 }
 for(let lon=-180;lon<=150;lon+=30){let a=project(sphere(-90,lon));
  for(let lat=-85;lat<=90;lat+=5){const b=project(sphere(lat,lon));line(a,b);a=b;}
 }
 return new Float32Array(values);
}
function arcsFor(current,markers){
 if(!current)return {points:new Float32Array(0),segments:new Float32Array(0),count:0};
 const visible=markers.filter(m=>!m.isCurrent).sort((a,b)=>distanceSquared(b)-distanceSquared(a)||
   (a.regionIds[0]<b.regionIds[0]?-1:a.regionIds[0]>b.regionIds[0]?1:0)).slice(0,MAX_ARCS);
 const points=[],segments=[];
 for(const [i,m] of visible.entries()){
  const bend=i%2===0?.23:-.23,cx=m.x*.5-m.y*bend,cy=m.y*.5+m.x*bend;
  for(let step=0;step<=STEPS;step++){
   const t=step/STEPS,u=1-t,x=2*u*t*cx+t*t*m.x,y=2*u*t*cy+t*t*m.y;
   if(step>0)segments.push(points.at(-2),points.at(-1),x,y);
   points.push(x,y);
  }
 }
 return {points:new Float32Array(points),segments:new Float32Array(segments),count:visible.length};
}
/** Scene arrays are reused and read-only by convention, as on Android. */
export function buildGlobeScene(current,regionIds,showAll=true){
 const unique=new Set();
 for(const id of regionIds){
  if(known(id))unique.add(id);
  if(unique.size===codes.length)break;
 }
 const ids=[...unique].sort();
 // Deliberately stricter than low-level Android geometry: a current
 // highlight must already belong to the supplied known catalog.
 current=known(current)&&ids.includes(current)?current:null;
 const center=current?atlasCoordinate(current):neutralCenter(ids);
 const project=projector(center),markers=markersFor(ids,current,project,showAll);
 const arc=arcsFor(current,markers);
 return Object.freeze({centerRegion:current,center:Object.freeze(center),regionIds:Object.freeze(ids),
   markers:Object.freeze(markers),landPoints:landFor(project),gridSegments:gridFor(project),
   arcSegments:arc.segments,arcPoints:arc.points,arcCount:arc.count,particleCount:arc.count*PER_ARC});
}
export function writeParticlePositions(scene,phase,out){
 if(out.length<scene.particleCount*2)throw new RangeError("particle buffer too small");
 const t=Number.isFinite(phase)?phase-Math.floor(phase):0;
 let write=0;
 for(let path=0;path<scene.arcCount;path++){
  const base=path*(STEPS+1)*2;
  for(let particle=0;particle<PER_ARC;particle++){
   const q=t+particle/PER_ARC,progress=(q-Math.floor(q))*STEPS;
   const sample=Math.min(STEPS-1,Math.max(0,Math.floor(progress))),f=progress-sample,i=base+sample*2;
   out[write++]=scene.arcPoints[i]+(scene.arcPoints[i+2]-scene.arcPoints[i])*f;
   out[write++]=scene.arcPoints[i+1]+(scene.arcPoints[i+3]-scene.arcPoints[i+1])*f;
  }
 }
 return scene.particleCount;
}
/** Consume only an admitted, normalized WebUI projection. No name parsing,
 * GeoIP, standalone country list, or guess from protocol, captions or groups. */
export function globePresentation(model){
 const empty={current:null,regionIds:[],scope:null,stateVersion:null,counters:null};
 if(model?.connected!==true||model.status?.state!=="ready"||
    !model.capabilities?.includes("proxy_catalog")||!model.proxies)return empty;
 try {
  const allowed=new Set(model.proxies.regions.map(r=>r.id));
  const exactRegion=row=>row.kind==="leaf"&&row.regionIds.length===1&&
    allowed.has(row.regionIds[0])&&known(row.regionIds[0])?row.regionIds[0]:null;
  const regionIds=[...new Set(model.proxies.rows.map(exactRegion).filter(Boolean))].sort();
  const selected=model.proxies.rows.find(r=>r.id===model.proxies.selected);
  const current=selected&&model.access==="verified"&&!model.status.writePending&&
    (model.status.mode==="rule"||model.status.mode==="global")?exactRegion(selected):null;
  if(!current)return {...empty,regionIds};
  const t=model.status.token;
  // Scope includes current visible catalog/target; any change clears baseline.
  const scope=JSON.stringify([model.host,t.owner,t.profile.profile,t.profile.revision,t.generation,
    model.status.mode,selected.id,current,regionIds]);
  const counters=model.capabilities.includes("traffic_totals")&&model.traffic?
    [BigInt(model.traffic.upload),BigInt(model.traffic.download)]:null;
  return {current,regionIds,scope,stateVersion:BigInt(t.state_version),counters};
 } catch { return empty; }
}
/** Bounded decorative activity from positive adjacent aggregate samples only.
 * Caller must supply authorized admitted observations, never cached fake
 * counters or simulated data in production. No clock, animation or I/O here. */
export class AggregateTrafficPulse{
 #scope=null;#version=null;#time=null;#last=null;
 clear(){this.#scope=null;this.#version=null;this.#time=null;this.#last=null;}
 observe(state,now){
  if(!state?.scope||!Number.isFinite(now)||now<0||
     typeof state.stateVersion!=="bigint"||state.stateVersion<=0n||state.stateVersion>U64_MAX){
   this.clear();return false;
  }
  if(this.#scope!==state.scope){
   this.clear();this.#scope=state.scope;
  }
  // Reject/clear interpolation on replays, retaining the current scope's
  // high-water version/time until a newer sample, not a false fresh baseline.
  if(this.#version!==null&&state.stateVersion<=this.#version){this.#last=null;return false;}
  this.#version=state.stateVersion;
  if(this.#time!==null&&now<=this.#time){this.#last=null;return false;}
  this.#time=now;
  if(!Array.isArray(state.counters)||state.counters.length!==2||
     state.counters.some(c=>typeof c!=="bigint"||c<0n||c>U64_MAX)){
   this.#last=null;return false;
  }
  const prior=this.#last;
  this.#last={now,counters:[...state.counters]};
  return Boolean(prior&&now-prior.now<=MAX_SAMPLE_GAP_MS&&
   state.counters[0]>=prior.counters[0]&&state.counters[1]>=prior.counters[1]&&
   (state.counters[0]>prior.counters[0]||state.counters[1]>prior.counters[1]));
 }
}

/** The approved textured globe preserves every directory region marker via
 * the established front/rear clusters, but only draws at most two schematic
 * arcs on the front. Never draw paths to a rear-rim approximation. */
export function buildTexturedGlobeScene(current,regionIds){
 const base=buildGlobeScene(current,regionIds,true);
 const points=[],segments=[];
 const visible=base.centerRegion?base.markers.filter(m=>!m.isCurrent&&!m.isRear)
   .sort((a,b)=>distanceSquared(b)-distanceSquared(a)||
      (a.regionIds[0]<b.regionIds[0]?-1:a.regionIds[0]>b.regionIds[0]?1:0)).slice(0,2):[];
 for(const [i,m] of visible.entries()){
  const bend=i%2===0?.16:-.16,cx=m.x*.5-m.y*bend,cy=m.y*.5+m.x*bend;
  for(let step=0;step<=STEPS;step++){
   const t=step/STEPS,u=1-t,x=2*u*t*cx+t*t*m.x,y=2*u*t*cy+t*t*m.y;
   if(step>0)segments.push(points.at(-2),points.at(-1),x,y);
   points.push(x,y);
  }
 }
 return Object.freeze({center:base.center,centerRegion:base.centerRegion,regionIds:base.regionIds,
   markers:base.markers,arcPoints:new Float32Array(points),arcSegments:new Float32Array(segments),
   arcCount:visible.length,particleCount:visible.length});
}
/** At most one schematic particle per front arc. Reuse caller buffer. */
export function writeTexturedParticles(scene,phase,out){
 if(out.length<scene.particleCount*2)throw new RangeError("particle buffer too small");
 const p=Number.isFinite(phase)?phase-Math.floor(phase):0;
 let write=0;
 for(let i=0;i<scene.arcCount;i++){
  const t=(p+i*.23)%1,u=1-t,end=i*(STEPS+1)*2+STEPS*2;
  const x=scene.arcPoints[end],y=scene.arcPoints[end+1],bend=i%2===0?.16:-.16;
  const cx=x*.5-y*bend,cy=y*.5+x*bend;
  out[write++]=2*u*t*cx+t*t*x;
  out[write++]=2*u*t*cy+t*t*y;
 }
 return scene.particleCount;
}
