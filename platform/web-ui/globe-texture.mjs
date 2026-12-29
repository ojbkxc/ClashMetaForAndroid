// Same physical texture mapping and cold cinematic light parameters as
// Android HomeGlobeTextureRenderer + HomeGlobeSphere.Camera. Pure CPU pixels,
// no network or device coordinates. The renderer is only rebuilt on changes.
export const GLOBE_DIAMETER=.926, MAX_RASTER_SIZE=384;
const PI=Math.PI,DEG=PI/180;
const clamp=(v,lo,hi)=>Math.max(lo,Math.min(hi,v));
const byte=v=>clamp(Math.trunc(v),0,255);
const softPeak=v=>v<=195?v:195+60*(1-Math.exp(-(v-195)/75));
export function earthCamera(latitude,longitude){
 if(!Number.isFinite(latitude)||latitude< -90||latitude>90||
    !Number.isFinite(longitude)||longitude< -180||longitude>180)throw new RangeError("Invalid Earth camera");
 const a=latitude*DEG,b=longitude*DEG;
 return Object.freeze({latitude,longitude,nx:Math.cos(a)*Math.cos(b),ny:Math.cos(a)*Math.sin(b),nz:Math.sin(a),
   ex:-Math.sin(b),ey:Math.cos(b),ux:-Math.sin(a)*Math.cos(b),uy:-Math.sin(a)*Math.sin(b),uz:Math.cos(a)});
}
export function earthProject(camera,latitude,longitude){
 if(!Number.isFinite(latitude)||latitude< -90||latitude>90||!Number.isFinite(longitude)||longitude< -180||longitude>180)return null;
 const a=latitude*DEG,b=longitude*DEG,x=Math.cos(a)*Math.cos(b),y=Math.cos(a)*Math.sin(b),z=Math.sin(a);
 return {x:x*camera.ex+y*camera.ey,
   y:-(x*camera.ux+y*camera.uy+z*camera.uz),
   depth:x*camera.nx+y*camera.ny+z*camera.nz};
}
export class EarthTexture{
 #colors;
 constructor(width,height,rgba){
  if((width!==512&&width!==1024)||height!==width/2||!ArrayBuffer.isView(rgba)||rgba.length!==width*height*4)
   throw new RangeError("Invalid Earth texture dimensions");
  this.width=width;this.height=height;this.#colors=new Uint32Array(width*height);
  for(let i=0;i<this.#colors.length;i++)this.#colors[i]=(rgba[i*4]<<16)|(rgba[i*4+1]<<8)|rgba[i*4+2];
  Object.freeze(this);
 }
 sample(latitude,longitude){
  const w=this.width,h=this.height;
  const u=(longitude+PI)/(2*PI)*w-.5,v=clamp((PI/2-latitude)/PI*h-.5,0,h-1);
  const left=Math.floor(u),x0=(left+w)&(w-1),x1=(left+1+w)&(w-1);
  const y0=Math.trunc(v),y1=Math.min(y0+1,h-1),fx=u-left,fy=v-y0;
  const a=this.#colors[y0*w+x0],b=this.#colors[y0*w+x1],c=this.#colors[y1*w+x0],d=this.#colors[y1*w+x1];
  const r=lerpChannel(a,b,c,d,fx,fy,16),g=lerpChannel(a,b,c,d,fx,fy,8),blue=lerpChannel(a,b,c,d,fx,fy,0);
  return (r<<16)|(g<<8)|blue;
 }
}
function lerpChannel(a,b,c,d,fx,fy,shift){
 const l=((a>>>shift&255)*(1-fx)+(b>>>shift&255)*fx);
 const r=((c>>>shift&255)*(1-fx)+(d>>>shift&255)*fx);
 return byte(l*(1-fy)+r*fy+.5);
}
/** Render one actual cached static sphere, never once per animation frame.
 * Surface texture is historical NASA artwork, not live map/weather/location. */
export function renderEarth(size,texture,camera,running){
 if(!Number.isInteger(size)||size<1||size>MAX_RASTER_SIZE)throw new RangeError("Earth raster bound");
 if(!(texture instanceof EarthTexture))throw new TypeError("Invalid Earth texture");
 const out=new Uint8ClampedArray(size*size*4),center=size*.5,radius=size*GLOBE_DIAMETER*.5;
 let pos=0;
 for(let iy=0;iy<size;iy++){
  const y=(center-(iy+.5))/radius;
  for(let ix=0;ix<size;ix++,pos+=4){
   const x=((ix+.5)-center)/radius,rho=Math.sqrt(x*x+y*y),alpha=clamp((1-rho)*radius+.5,0,1);
   if(alpha<=0)continue;
   const scale=rho>1?1/rho:1,sx=x*scale,sy=y*scale,z=Math.sqrt(Math.max(0,1-sx*sx-sy*sy));
   const vx=sx*camera.ex+sy*camera.ux+z*camera.nx,vy=sx*camera.ey+sy*camera.uy+z*camera.ny,vz=sy*camera.uz+z*camera.nz;
   const rgb=texture.sample(Math.asin(clamp(vz,-1,1)),Math.atan2(vy,vx));
   const r=rgb>>>16&255,g=rgb>>>8&255,b=rgb&255,l=.2126*r+.7152*g+.0722*b;
   const diffuse=clamp(-.46*sx+.44*sy+.77*z,0,1);
   const illum=(running ? .58+.65*diffuse**.82 : .38+.83*diffuse**.82)*(1-.18*(1-z)*(1-z));
   const limb=clamp(-sx*.42+sy*.72+.19,0,1),haze=Math.exp(-(((rho-.977)/(running?.046:.028))**2))*(.16+.84*limb);
   const bright=Math.exp(-((sx+.40)*(sx+.40)/.52+(sy-.44)*(sy-.44)/.22))*z;
   let rr,gg,bb;
   if(!running){
    rr=(l*.64+11)*illum+haze*8;gg=(l*.68+15)*illum+haze*11;bb=(l*.74+21)*illum+haze*18;
   }else{
    // Match the final Android cold-blue movie grade: brighter shadows,
    // blue atmosphere and a soft shoulder rather than clipped ice.
    const highlight=clamp((l-155)/100,0,1),shoulder=1-.18*highlight**1.2,shadow=1-diffuse;
    rr=softPeak((r*.75+l*.21+5)*illum*shoulder+haze*22+bright*2+shadow*5);
    gg=softPeak((g*.84+l*.16+13)*illum*shoulder+haze*62+bright*8+shadow*15);
    bb=softPeak((b*.98+l*.16+36)*illum*shoulder+haze*104+bright*15+shadow*32);
   }
   out[pos]=byte(rr);out[pos+1]=byte(gg);out[pos+2]=byte(bb);out[pos+3]=byte(alpha*255+.5);
  }
 }
 return out;
}
