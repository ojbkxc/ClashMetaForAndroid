import {buildTexturedGlobeScene,globePresentation,AggregateTrafficPulse,
  writeTexturedParticles,FRAME_MS,PULSE_MS} from "./globe-model.mjs";
import {EarthTexture,earthCamera,renderEarth,GLOBE_DIAMETER,MAX_RASTER_SIZE} from "./globe-texture.mjs";

const SIZE=132,TAU=2*Math.PI,CURRENT_COLOR="#08765b";
let texturePromise;
/** Static same-origin reviewed asset only, no external map tile or host API. */
function localTexture(){
 if(texturePromise)return texturePromise;
 texturePromise=new Promise((resolve,reject)=>{
  const image=new Image();image.decoding="async";
  image.onload=()=>{
   try{
    if(image.naturalWidth!==512||image.naturalHeight!==256)throw new Error("Earth texture dimensions");
    const canvas=document.createElement("canvas");canvas.width=512;canvas.height=256;
    const ctx=canvas.getContext("2d",{willReadFrequently:true});
    if(!ctx)throw new Error("Earth texture decoder unavailable");
    ctx.drawImage(image,0,0);
    resolve(new EarthTexture(512,256,ctx.getImageData(0,0,512,256).data));
   }catch{reject(new Error("Offline Earth artwork unavailable"));}
  };
  image.onerror=()=>reject(new Error("Offline Earth artwork unavailable"));
  image.src=new URL("./globe-earth-texture.jpg",import.meta.url).href;
 });
 return texturePromise;
}
function circle(ctx,x,y,r,stroke=false){
 ctx.beginPath();ctx.arc(x,y,r,0,TAU);if(stroke)ctx.stroke();else ctx.fill();
}
function drawLines(ctx,array,color,width){
 if(!array.length)return;
 ctx.beginPath();ctx.strokeStyle=color;ctx.lineWidth=width;ctx.lineCap="round";
 for(let i=0;i<array.length;i+=4){ctx.moveTo(array[i],array[i+1]);ctx.lineTo(array[i+2],array[i+3]);}
 ctx.stroke();
}
function drawMarkers(ctx,canvas,scene,running){
 const c=canvas.width*.5,r=canvas.width*GLOBE_DIAMETER*.5,active=scene.centerRegion!==null;
 ctx.save();ctx.translate(c,c);ctx.scale(r,r);
 if(active)drawLines(ctx,scene.arcSegments,"#28424873",.010);
 // Render the actual directory markers as low-light points, not a land-dot
 // map or graticule. Hollow rear rings indicate rear-hemisphere aggregates.
 for(const marker of scene.markers){
  if(marker.isCurrent&&active){
   ctx.fillStyle="#24343930";circle(ctx,marker.x,marker.y,.090);
   ctx.fillStyle="#ffffff";circle(ctx,marker.x,marker.y,.056);
   ctx.fillStyle=CURRENT_COLOR;circle(ctx,marker.x,marker.y,.037);
  }else{
   const clustered=marker.regionIds.length>1,radius=clustered?.033:.022;
   const color=!running?"#40454980":marker.isRear?"#273a4070":"#273a40b3";
   if(marker.isRear||clustered){
    ctx.strokeStyle=color;ctx.lineWidth=.010;circle(ctx,marker.x,marker.y,radius,true);
   }else{
    ctx.fillStyle=color;circle(ctx,marker.x,marker.y,radius);
   }
  }
 }
 // No power glyph, no border simulating a control, no external map labels.
 ctx.restore();
}
function clearOverlay(ctx,canvas){ctx.setTransform(1,0,0,1,0,0);ctx.clearRect(0,0,canvas.width,canvas.height);}

/** Local decorative globe lifecycle. Production has no host adapter; update
 * accepts only a normalized/admitted model passed by a future trusted owner.
 * No global bridge, no state mutation, no external request, no timer at idle. */
export function createHomeGlobe(initial){
 const element=document.createElement("div");element.className="home-globe";element.setAttribute("aria-hidden","true");
 const background=document.createElement("canvas"),overlay=document.createElement("canvas");
 background.className="globe-map";overlay.className="globe-overlay";element.append(background,overlay);
 background.width=overlay.width=SIZE;background.height=overlay.height=SIZE;
 const staticCtx=background.getContext("2d"),overlayCtx=overlay.getContext("2d");
 if(!staticCtx||!overlayCtx){
  element.hidden=true;return {element,update(){},dispose(){},inspect(){return{available:false,frames:0,moving:false};}};
 }
 const media=window.matchMedia("(prefers-reduced-motion: reduce)"),pulse=new AggregateTrafficPulse();
 let scene=null,sceneKey=null,running=false,texture=null,raster=null,rasterKey=null,particles=new Float32Array(0);
 let disposed=false,intersecting=false,timer=null,deadline=0,moving=false,frames=0,staticDraws=0,rasterBuilds=0;
 element.dataset.texture="loading";element.dataset.moving="false";
 const canAnimate=()=>!disposed&&Boolean(texture&&scene?.centerRegion&&element.isConnected&&intersecting)&&
   document.visibilityState==="visible"&&document.hasFocus()&&!media.matches;
 function stop(resetBaseline=false){
  if(timer!==null){clearTimeout(timer);timer=null;}
  if(moving){clearOverlay(overlayCtx,overlay);moving=false;element.dataset.moving="false";}
  deadline=0;if(resetBaseline)pulse.clear();
 }
 function drawStatic(){
  if(disposed||!texture||!scene)return;
  const key=JSON.stringify([background.width,scene.center,running]);
  if(key!==rasterKey){
   const pixels=renderEarth(background.width,texture,earthCamera(...scene.center),running);
   raster=new ImageData(pixels,background.width,background.height);rasterKey=key;rasterBuilds++;
  }
  staticCtx.setTransform(1,0,0,1,0,0);staticCtx.putImageData(raster,0,0);
  drawMarkers(staticCtx,background,scene,running);staticDraws++;
  element.dataset.texture="ready";
 }
 function resize(){
  if(disposed)return;
  // At 132 CSS px even 2x backing is detailed; preserve the same hard
  // Android cache ceiling but bound the browser's synchronous raster
  // to 264px. It is rebuilt only on real camera/state/size changes.
  const pixels=Math.min(MAX_RASTER_SIZE,SIZE*2,Math.max(SIZE,Math.round(SIZE*(window.devicePixelRatio||1))));
  if(background.width!==pixels||background.height!==pixels){
   stop(true);background.width=background.height=pixels;overlay.width=overlay.height=pixels;rasterKey=null;
   drawStatic();
  }
 }
 function displayFrame(now){
  clearOverlay(overlayCtx,overlay);const c=overlay.width*.5,r=overlay.width*GLOBE_DIAMETER*.5;
  overlayCtx.save();overlayCtx.translate(c,c);overlayCtx.scale(r,r);
  const count=writeTexturedParticles(scene,(now%1800)/1800,particles);
  overlayCtx.fillStyle=CURRENT_COLOR;
  for(let i=0;i<count;i++)circle(overlayCtx,particles[i*2],particles[i*2+1],.017);
  if(!count&&scene.centerRegion){
   const t=(now%1000)/1000;
   overlayCtx.strokeStyle=CURRENT_COLOR;overlayCtx.globalAlpha=140*(1-t)/255;overlayCtx.lineWidth=.010;
   circle(overlayCtx,0,0,.075+.055*t,true);
  }
  overlayCtx.restore();frames++;
 }
 function tick(){
  timer=null;const now=performance.now();
  if(!canAnimate()){stop(true);return;}
  if(now>=deadline){stop();return;}
  displayFrame(now);timer=setTimeout(tick,FRAME_MS);
 }
 function activity(){
  if(!canAnimate()){stop(true);return;}
  const now=performance.now();deadline=now+PULSE_MS;
  if(!moving){
   moving=true;element.dataset.moving="true";
   displayFrame(now);timer=setTimeout(tick,FRAME_MS);
  }
 }
 // If IntersectionObserver is unavailable, omit motion, never poll.
 const observer=typeof IntersectionObserver==="function"?new IntersectionObserver(entries=>{
  for(const e of entries)if(e.target===element){
   intersecting=e.isIntersecting&&e.intersectionRatio>0;if(!intersecting)stop(true);
  }
 },{threshold:[0,.01]}):null;
 observer?.observe(element);
 const visibility=()=>{if(document.visibilityState!=="visible")stop(true);};
 const blur=()=>stop(true);
 const reduced=()=>{if(media.matches)stop(true);};
 document.addEventListener("visibilitychange",visibility);
 window.addEventListener("blur",blur);window.addEventListener("resize",resize);
 media.addEventListener?.("change",reduced);
 function update(model){
  if(disposed)return;
  const p=globePresentation(model);
  // The higher-contrast surface reflects host state. It does not imply a
  // selected geography; unknown or pending current remains unhighlighted.
  const active=model?.connected===true&&model.status?.state==="ready"&&model.access==="verified";
  const key=JSON.stringify([active,p.current,p.regionIds]);
  if(key!==sceneKey){
   stop(true);sceneKey=key;running=active;scene=buildTexturedGlobeScene(p.current,p.regionIds);
   particles=new Float32Array(scene.particleCount*2);drawStatic();
   element.dataset.state=running?"verified":"neutral";element.dataset.current=scene.centerRegion?"yes":"no";
   element.dataset.regions=String(scene.regionIds.length);element.dataset.markerCount=String(scene.markers.length);
  }
  if(!canAnimate()){stop(true);return;}
  if(pulse.observe(p,performance.now()))activity();else stop();
 }
 function dispose(){
  if(disposed)return;stop(true);disposed=true;observer?.disconnect();
  document.removeEventListener("visibilitychange",visibility);window.removeEventListener("blur",blur);
  window.removeEventListener("resize",resize);media.removeEventListener?.("change",reduced);
  scene=null;particles=new Float32Array(0);raster=null;
 }
 resize();update(initial);
 localTexture().then(t=>{
  if(disposed)return;texture=t;stop(true);drawStatic();
 }).catch(()=>{if(!disposed){stop(true);element.dataset.texture="unavailable";element.hidden=true;}});
 return {element,update,dispose,inspect:()=>({available:element.dataset.texture==="ready",frames,staticDraws,
   rasterBuilds,moving,disposed,intersecting,canvasSize:background.width,markerCount:scene?.markers.length??0,
   regionCount:scene?.regionIds.length??0,arcCount:scene?.arcCount??0})};
}
