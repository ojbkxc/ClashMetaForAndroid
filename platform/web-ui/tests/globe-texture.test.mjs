import test from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {createHash} from "node:crypto";
import {EarthTexture,earthCamera,earthProject,renderEarth,GLOBE_DIAMETER,MAX_RASTER_SIZE} from "../globe-texture.mjs";
import {atlasCodes,atlasCoordinate,buildTexturedGlobeScene,writeTexturedParticles} from "../globe-model.mjs";
const hash=b=>createHash("sha256").update(b).digest("hex");

test("reviewed static 512 Blue Marble JPEG exactly matches shared Android asset digest",()=>{
 const data=readFileSync(new URL("../globe-earth-texture.jpg",import.meta.url));
 assert.equal(data.length,33753);
 assert.equal(hash(data),"5703db162a3da480e75d184bd28dbb2c6d46dd4bb0893f40e4e85cfc881f18c2");
});
function syntheticTexture(){
 const pixels=new Uint8Array(512*256*4);
 // synthetic color pattern only, not actual geographic data.
 for(let y=0;y<256;y++)for(let x=0;x<512;x++){
  const i=(y*512+x)*4;pixels[i]=x%256;pixels[i+1]=y;pixels[i+2]=(x+y)%256;pixels[i+3]=255;
 }
 return new EarthTexture(512,256,pixels);
}
test("cell centers, dateline wrap, polar clamp, defensive copy",()=>{
 const pix=new Uint8Array(512*256*4);pix[0]=255;pix[511*4+2]=255;
 const t=new EarthTexture(512,256,pix);
 assert.equal(t.sample(Math.PI/2,-Math.PI+Math.PI/512),0xff0000);
 assert.equal(t.sample(Math.PI/2,Math.PI-Math.PI/512),0x0000ff);
 assert.equal(t.sample(Math.PI/2,-Math.PI),0x800080);
 assert.equal(t.sample(.3,-Math.PI),t.sample(.3,Math.PI));
 pix.fill(0);assert.equal(t.sample(Math.PI/2,-Math.PI+Math.PI/512),0xff0000);
 assert.throws(()=>new EarthTexture(513,256,new Uint8Array(1)));
});
test("sphere Camera projection is the same winner's label point and shared physical radius",()=>{
 assert.equal(GLOBE_DIAMETER,.926);
 for(const id of atlasCodes()){
  const c=atlasCoordinate(id),camera=earthCamera(...c),point=earthProject(camera,...c);
  assert(Math.abs(point.x)<1e-12&&Math.abs(point.y)<1e-12&&Math.abs(point.depth-1)<1e-12);
 }
 assert.throws(()=>earthCamera(NaN,0));
 assert.equal(earthProject(earthCamera(10,20),100,0),null);
});
test("bounded physical raster has transparent corners, antialiased edge and opaque center",()=>{
 const tex=syntheticTexture(),camera=earthCamera(21,128);
 for(const size of [132,264,384]){
  const active=renderEarth(size,tex,camera,true),neutral=renderEarth(size,tex,camera,false);
  assert.equal(active.length,size*size*4);assert.equal(active[3],0);assert.equal(active.at(-1),0);
  const mid=(Math.floor(size/2)*size+Math.floor(size/2))*4;
  assert.equal(active[mid+3],255);assert.equal(neutral[mid+3],255);
  assert.notDeepEqual(active.slice(mid,mid+3),neutral.slice(mid,mid+3));
  assert(active.some((v,i)=>i%4===3&&v>0&&v<255));
 }
 assert.throws(()=>renderEarth(MAX_RASTER_SIZE+1,tex,camera,true));
 assert.deepEqual(renderEarth(132,tex,camera,true),renderEarth(132,tex,camera,true));
});
test("all 249 regional centers preserve every catalog cluster with at most two front arcs/particles",()=>{
 const all=atlasCodes();
 for(const current of all){
   const scene=buildTexturedGlobeScene(current,all);
   assert.deepEqual(scene.markers.flatMap(m=>m.regionIds).sort(),[...all]);
   assert(scene.arcCount<=2&&scene.particleCount<=2);
   for(let i=0;i<scene.arcCount;i++){
     const last=i*13*2+24;
     const endpoint=scene.markers.find(m=>Math.abs(scene.arcPoints[last]-m.x)<1e-6&&
       Math.abs(scene.arcPoints[last+1]-m.y)<1e-6);
     assert(endpoint&&!endpoint.isRear&&!endpoint.isCurrent);
   }
   const out=new Float32Array(4);
   assert.equal(writeTexturedParticles(scene,.75,out),scene.particleCount);
   assert(out.every(Number.isFinite));
 }
 const offline=buildTexturedGlobeScene(null,[]);
 assert.equal(offline.markers.length,0);assert.equal(offline.arcCount,0);
 const neutral=buildTexturedGlobeScene(null,["JP","HK","US"]);
 assert.equal(neutral.arcCount,0);assert.equal(neutral.particleCount,0);
});

test("light gray surface matches Android across coasts, shadows, ice and offline gray",()=>{
 const solid=(r,g,b)=>{
  const pixels=new Uint8Array(512*256*4);
  for(let i=0;i<pixels.length;i+=4)pixels.set([r,g,b,255],i);
  return new EarthTexture(512,256,pixels);
 };
 const camera=earthCamera(21,128),size=132;
 const black=solid(0,0,0),white=solid(255,255,255),ocean=solid(10,36,95),forest=solid(24,38,12);
 const pixel=(data,x,y)=>Array.from(data.slice((y*size+x)*4,(y*size+x)*4+4));
 assert.equal(hash(renderEarth(size,black,camera,false)),"c8a11d031ef8614adcc501aebc8eaffb8898b197bb7a2fd174d222675bef6b8d");
 assert.equal(hash(renderEarth(size,white,camera,false)),"b9963fb259825ef22d8bc5c93eab21934311aee5880d8a894391dbfca2df2cb5");
 assert.deepEqual(pixel(renderEarth(size,ocean,camera,false),68,66),[212,212,212,255]);
 assert.deepEqual(pixel(renderEarth(size,black,camera,true),110,100),[128,134,138,255]);
 assert.deepEqual(pixel(renderEarth(size,white,camera,true),68,66),[237,243,247,255]);
 assert.deepEqual(pixel(renderEarth(size,forest,camera,true),68,66),[212,214,216,255]);
 const sea=renderEarth(size,ocean,camera,true);
 assert.deepEqual(pixel(sea,110,100),[132,141,147,255]);
 assert.deepEqual(pixel(sea,68,66),[182,191,197,255]);
});
