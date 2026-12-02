// A small path tracer (WebGL2, one fragment shader) for the demo's product pictures: distance-field
// products, real area lights, glass with absorption, rough metal, depth of field, motion blur.
const VS = `#version 300 es
in vec2 a; void main(){ gl_Position = vec4(a,0.,1.); }`;

const COMMON = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
out vec4 O;
uniform vec2 R; uniform int F; uniform sampler2D prev; uniform sampler2D T;
uniform vec3 ro, ta; uniform float fov, foc, apt, roll;
uniform float P[16]; uniform vec3 C[8];
uniform vec3 lc[4], lu[4], lv[4], le[4]; uniform int LN;
uniform vec3 bgA; uniform vec4 flr; // floor: gloss, roughness, wall distance, curve
uvec4 sd;
uvec4 pcg(uvec4 v){v=v*1664525u+1013904223u;v.x+=v.y*v.w;v.y+=v.z*v.x;v.z+=v.x*v.y;v.w+=v.y*v.z;v^=v>>16u;v.x+=v.y*v.w;v.y+=v.z*v.x;v.z+=v.x*v.y;v.w+=v.y*v.z;return v;}
vec4 rnd(){sd=pcg(sd);return vec4(sd)/4294967296.;}
const float PI=3.14159265;
float h21(vec2 p){p=fract(p*vec2(234.34,435.35));p+=dot(p,p+34.23);return fract(p.x*p.y);}
float vn(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);return mix(mix(h21(i),h21(i+vec2(1,0)),f.x),mix(h21(i+vec2(0,1)),h21(i+vec2(1,1)),f.x),f.y);}
float fbm(vec2 p){float a=.5,s=0.;for(int i=0;i<5;i++){s+=a*vn(p);p=mat2(1.6,1.2,-1.2,1.6)*p;a*=.5;}return s;}
mat2 rot(float a){float c=cos(a),s=sin(a);return mat2(c,s,-s,c);}
float box(vec3 p,vec3 b,float r){vec3 q=abs(p)-b+r;return length(max(q,0.))+min(max(q.x,max(q.y,q.z)),0.)-r;}
float cyl(vec3 p,float h,float r,float k){vec2 d=abs(vec2(length(p.xz),p.y))-vec2(r,h)+k;return min(max(d.x,d.y),0.)+length(max(d,0.))-k;}
float seg(vec3 p,vec3 a,vec3 b,float r){vec3 q=p-a,s=b-a;return length(q-s*clamp(dot(q,s)/dot(s,s),0.,1.))-r;}
float smin(float a,float b,float k){float h=max(k-abs(a-b),0.)/k;return min(a,b)-h*h*k*.25;}
vec2 U(vec2 a,vec2 b){return a.x<b.x?a:b;}
// a decal: the canvas texture's alpha is the ink, its colour the ink's colour
vec4 decal(vec2 uv){if(uv.x<=0.||uv.x>=1.||uv.y<=0.||uv.y>=1.)return vec4(0);return textureLod(T,vec2(uv.x,1.-uv.y),0.);}
struct M{vec3 al;float ro;float me;float sp;float gl;float em;float ior;};
M mat(vec3 al,float ro,float sp){return M(al,ro,0.,sp,0.,0.,1.5);}
M met(vec3 al,float ro){return M(al,ro,1.,1.,0.,0.,1.5);}
M gls(float ro){return M(vec3(1),ro,0.,1.,1.,0.,1.5);}
#define FLOOR 1.
float ground(vec3 p){float f=p.y,w=p.z+flr.z;float k=flr.w;float h=max(k-abs(f-w),0.)/k;return min(f,w)-h*h*k*.25;}
`;

const CORE = `
vec2 mapAll(vec3 p){return U(vec2(ground(p),FLOOR),map(p));}
vec3 nrm(vec3 p,float m){vec2 k=vec2(1,-1)*.0006;if(m==FLOOR)return normalize(k.xyy*ground(p+k.xyy)+k.yyx*ground(p+k.yyx)+k.yxy*ground(p+k.yxy)+k.xxx*ground(p+k.xxx));
 return normalize(k.xyy*map(p+k.xyy).x+k.yyx*map(p+k.yyx).x+k.yxy*map(p+k.yxy).x+k.xxx*map(p+k.xxx).x);}
// distance to the product's bounding sphere, so far rays do not crawl through the detailed map
float hitB(vec3 o,vec3 d){vec3 q=o-BC;float b=dot(q,d),c=dot(q,q)-BR*BR;if(c<0.)return 0.;float h=b*b-c;return h<0.||b>0.?1e5:-b-sqrt(h);}
vec2 march(vec3 o,vec3 d,float s,float tm){float t=0.;float tb=hitB(o,d);
  for(int i=0;i<200;i++){vec3 p=o+d*t;vec2 h=vec2(ground(p),FLOOR);
    if(t>=tb-.02){vec2 q=map(p);q.x*=s;if(s<0.)h=q;else if(q.x<h.x)h=q;}else h.x=min(h.x,max(tb-t,.01));
    if(h.x<.0003){if(t>=tb-.02||h.y==FLOOR&&ground(p)<.0003)return vec2(t,h.y);}
    t+=max(h.x*STEP,.0002);if(t>tm)break;}
  return vec2(-1.);}
// light through the scene: opaque things block, glass tints
vec3 shadow(vec3 o,vec3 d,float tm){float t=.004;float tb=hitB(o,d);vec3 c=vec3(1),ga=vec3(0);bool g=false;
  if(tb>1e4)return c;t=max(t,tb);
  for(int i=0;i<110;i++){if(t>tm)break;vec3 p=o+d*t;vec2 h=map(p);
    if(isGlass(h.y)){if(h.x<0.&&!g){g=true;ga=p;}t+=max(abs(h.x),.012);}
    else{if(g){c*=tint(ga,p);g=false;}if(h.x<.0006)return vec3(0);t+=max(h.x*STEP,.003);}
    if(length(p-BC)>BR+.05&&dot(p-BC,d)>0.)break;}
  if(g)c*=tint(ga,o+d*min(t,tm));return c;}
float rect(vec3 o,vec3 d,int i){vec3 n=cross(lu[i],lv[i]);float dn=dot(d,n);if(dn<1e-6)return -1.;float t=dot(lc[i]-o,n)/dn;if(t<.001)return -1.;vec3 q=o+d*t-lc[i];float a=dot(q,lu[i])/dot(lu[i],lu[i]),b=dot(q,lv[i])/dot(lv[i],lv[i]);return abs(a)<1.&&abs(b)<1.?t:-1.;}
vec3 onb(vec3 n,vec2 u){float a=2.*PI*u.x,z=2.*u.y-1.;return normalize(n+.9999*vec3(sqrt(max(1.-z*z,0.))*vec2(cos(a),sin(a)),z));}
vec3 ggx(vec3 n,float r,vec2 u){float a=r*r;float c=sqrt((1.-u.y)/(1.+(a*a-1.)*u.y)),s=sqrt(max(1.-c*c,0.));vec3 t=normalize(abs(n.y)<.99?cross(n,vec3(0,1,0)):cross(n,vec3(1,0,0)));return normalize(t*s*cos(2.*PI*u.x)+cross(n,t)*s*sin(2.*PI*u.x)+n*c);}
vec3 trace(vec3 o,vec3 d){vec3 c=vec3(0),th=vec3(1);bool spec=true,ins=false,cam=true;
  for(int b=0;b<BOUNCES;b++){
    vec2 h=march(o,d,ins?-1.:1.,60.);float tl=1e9;int li=-1;
    if(!ins&&!cam)for(int i=0;i<LN;i++){float t=rect(o,d,i);if(t>0.&&t<tl){tl=t;li=i;}}
    cam=false;
    if(li>=0&&(h.x<0.||tl<h.x)){if(spec){vec3 q=o+d*tl-lc[li];float a=abs(dot(q,lu[li])/dot(lu[li],lu[li])),e=abs(dot(q,lv[li])/dot(lv[li],lv[li]));c+=th*le[li]*smoothstep(1.,.72,a)*smoothstep(1.,.72,e);}break;}
    if(h.x<0.){c+=th*bgA*.6;break;}
    vec3 p=o+d*h.x;if(ins)th*=tint(o,p);
    vec3 n=nrm(p,h.y);M m;
    if(h.y==FLOOR){m=mat(bgA*(.97+.06*fbm(p.xz*3.)),flr.y,flr.x*smoothstep(.9,.999,n.y));}else m=shade(p,n,h.y);
    if(m.em>0.){c+=th*m.al*m.em;break;}
    vec4 u=rnd();
    if(m.gl>0.){vec3 N=dot(n,d)>0.?-n:n;float eta=ins?m.ior:1./m.ior;float ci=min(dot(-d,N),1.);float k=1.-eta*eta*(1.-ci*ci);
      float r0=pow((1.-m.ior)/(1.+m.ior),2.);float ct=ins?sqrt(max(k,0.)):ci;float fr=k<0.?1.:r0+(1.-r0)*pow(1.-ct,5.);
      if(u.x<fr){d=reflect(d,N);o=p+N*.002;}else{d=normalize(eta*d+(eta*ci-sqrt(k))*N);ins=!ins;o=p-N*.002;}
      spec=true;continue;}
    ins=false;if(dot(n,d)>0.)n=-n;
    float f0=m.sp*.04;float fr=m.me>.5?1.:f0+(m.sp*(1.-m.ro*.8)-f0)*pow(1.-max(dot(-d,n),0.),5.);
    if(u.x<fr){vec3 hN=ggx(n,max(m.ro,.02),u.zw);d=reflect(d,hN);if(dot(d,n)<=0.)break;if(m.me>.5)th*=m.al+(1.-m.al)*pow(1.-max(dot(d,hN),0.),5.);o=p+n*.0015;spec=true;}
    else{th*=m.al;o=p+n*.002;
      // direct light: one panel, one point on it
      float w=u.y*float(LN);int i=min(int(w),LN-1);vec4 v=rnd();vec2 q=v.xy*2.-1.;vec3 lp=lc[i]+lu[i]*q.x+lv[i]*q.y,l=lp-o;float d2=dot(l,l);l/=sqrt(d2);vec3 ln=cross(lu[i],lv[i]);float ar=4.*length(ln);float co=dot(normalize(ln),l),cn=dot(n,l);
      if(cn>0.&&co>0.){float fe=smoothstep(1.,.72,abs(q.x))*smoothstep(1.,.72,abs(q.y));c+=th*le[i]*fe*shadow(o,l,sqrt(d2))*min(cn*co*ar/(PI*d2),3.)*float(LN);}
      d=onb(n,v.zw);spec=false;}
    if(b>2){float q=clamp(max(th.x,max(th.y,th.z)),.05,.98);if(rnd().x>q)break;th/=q;}}
  return min(c,vec3(9.));}
void main(){sd=uvec4(gl_FragCoord.xy,uint(F),uint(F)*7919u+13u);rnd();vec4 j=rnd(),k=rnd();
  // a tent filter for clean edges
  vec2 w=vec2(j.x<.5?sqrt(2.*j.x)-1.:1.-sqrt(2.-2.*j.x),j.y<.5?sqrt(2.*j.y)-1.:1.-sqrt(2.-2.*j.y));
  vec2 u=(2.*(gl_FragCoord.xy+w*.9)-R)/min(R.x,R.y);u*=rot(roll);
  vec3 f=normalize(ta-ro),r=normalize(cross(f,vec3(0,1,0))),up=cross(r,f);vec3 rd=normalize(f+(u.x*r+u.y*up)*fov);
  vec3 fp=ro+rd*(foc/dot(rd,f));float a=2.*PI*j.z;vec2 ap=apt*sqrt(j.w)*vec2(cos(a),sin(a));vec3 o=ro+r*ap.x+up*ap.y;
  vec3 c=trace(o,normalize(fp-o));if(any(isnan(c))||any(isinf(c)))c=vec3(0);
  O=texelFetch(prev,ivec2(gl_FragCoord.xy),0)+vec4(c,1.);}`;

const POST = `#version 300 es
precision highp float;out vec4 O;uniform sampler2D prev;uniform vec2 R;uniform float expo;
// AgX, a little more contrast and colour
vec3 tone(vec3 x){x*=expo;x=mat3(.842479062253094,.0423282422610123,.0423756549057051,.0784335999999992,.878468636469772,.0784336,.0792237451477643,.0791661274605434,.879142973793104)*x;
 x=clamp((log2(max(x,1e-6))+12.47393)/16.5,0.,1.);vec3 y=x*x,z=y*y;x=15.5*z*y-40.14*z*x+31.96*z-6.868*y*x+.4298*y+.1191*x-.00232;
 float l=dot(x,vec3(.2126,.7152,.0722));x=max(l+(x-l)*1.28,0.);x=pow(x,vec3(1.42))*1.06;
 x=mat3(1.19687900512017,-.0528968517574562,-.0529716355144438,-.0980208811401368,1.15190312990417,-.0980434501171241,-.0990297440797205,-.0989611768448433,1.15107367264116)*x;return clamp(x,0.,1.);}
void main(){vec4 v=texelFetch(prev,ivec2(gl_FragCoord.xy),0);vec3 c=tone(v.rgb/v.a);vec2 q=gl_FragCoord.xy/R-.5;c*=1.-.5*dot(q,q);
 // a breath of grain against banding in soft backdrops
 float g=fract(sin(dot(gl_FragCoord.xy,vec2(12.9898,78.233)))*43758.5453);O=vec4(c+(g-.5)/255.,1.);}`;

let gl, cv, post, fbo, w = 0, h = 0;
const progs = new Map(), tex = new Map();
function program(fs) {
  const mk = (t, s) => { const o = gl.createShader(t); gl.shaderSource(o, s); gl.compileShader(o); if (!gl.getShaderParameter(o, gl.COMPILE_STATUS)) throw new Error('shader: ' + gl.getShaderInfoLog(o)); return o; };
  const p = gl.createProgram(); gl.attachShader(p, mk(gl.VERTEX_SHADER, VS)); gl.attachShader(p, mk(gl.FRAGMENT_SHADER, fs)); gl.bindAttribLocation(p, 0, 'a'); gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error('link: ' + gl.getProgramInfoLog(p));
  const un = {}; return { p, u: (n) => (un[n] ??= gl.getUniformLocation(p, n)) };
}
function init() {
  cv = document.createElement('canvas'); gl = cv.getContext('webgl2', { preserveDrawingBuffer: true, antialias: false, powerPreference: 'high-performance' });
  const dbg = gl.getExtension('WEBGL_debug_renderer_info'); console.info('GPU: ' + gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL));
  if (!gl.getExtension('EXT_color_buffer_float')) throw new Error('no float targets');
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW); gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  post = program(POST);
}
function size(W, H) {
  if (w === W && h === H) return; w = W; h = H; cv.width = W; cv.height = H;
  if (fbo) for (const f of fbo) { gl.deleteTexture(f.t); gl.deleteFramebuffer(f.f); }
  fbo = [0, 1].map(() => { const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32F, W, H); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST); const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0); return { t, f }; });
}
function texture(key, canvas) {
  if (tex.has(key)) return tex.get(key);
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, canvas);
  for (const [a, b] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, a, b);
  tex.set(key, t); return t;
}
/** scene: {glsl, bounces, step}; shot(k) with k in 0..1 of the exposure gives {params, colors, cam, lights, bg, floor, expo}; label: [key, canvas] */
async function render(W, H, spp, scene, shot, label) {
  if (!gl) init(); size(W, H);
  let pr = progs.get(scene.glsl); if (!pr) { pr = program(COMMON + `#define BOUNCES ${scene.bounces}\n#define STEP ${scene.step.toFixed(2)}\n` + scene.glsl + CORE); progs.set(scene.glsl, pr); }
  gl.disable(gl.SCISSOR_TEST);
  for (const f of fbo) { gl.bindFramebuffer(gl.FRAMEBUFFER, f.f); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT); }
  const lt = texture(...label);
  gl.viewport(0, 0, W, H);
  // big pictures are drawn in strips so that no single draw call runs into the driver's time limit
  const strips = W * H > 3e6 ? 4 : 1;
  let cur = 0, last;
  for (let i = 0; i < spp; i++) {
    const s = last = shot((i + .5) / spp); const c = s.cam, u = pr.u; gl.useProgram(pr.p);
    gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, fbo[cur].t); gl.uniform1i(u('prev'), 0); gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, lt); gl.uniform1i(u('T'), 1);
    gl.uniform2f(u('R'), W, H); gl.uniform1i(u('F'), i + 1);
    const cp = Math.cos(c.pitch), tg = c.ta, ro = [tg[0] + c.dist * Math.sin(c.yaw) * cp, Math.max(.05, tg[1] + c.dist * Math.sin(c.pitch)), tg[2] + c.dist * Math.cos(c.yaw) * cp];
    gl.uniform3fv(u('ro'), ro); gl.uniform3fv(u('ta'), tg); gl.uniform1f(u('fov'), c.fov); gl.uniform1f(u('foc'), c.foc); gl.uniform1f(u('apt'), c.apt); gl.uniform1f(u('roll'), c.roll ?? 0);
    const pa = new Float32Array(16); pa.set(s.params); gl.uniform1fv(u('P'), pa); const co = new Float32Array(24); co.set(s.colors.flat()); gl.uniform3fv(u('C'), co);
    const L = s.lights, v = (k) => { const a = new Float32Array(12); a.set(L.flatMap((l) => l[k])); return a; };
    gl.uniform3fv(u('lc'), v('c')); gl.uniform3fv(u('lu'), v('u')); gl.uniform3fv(u('lv'), v('v')); gl.uniform3fv(u('le'), v('e')); gl.uniform1i(u('LN'), L.length);
    gl.uniform3fv(u('bgA'), s.bg); gl.uniform4fv(u('flr'), s.floor);
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo[1 - cur].f);
    if (strips > 1) { gl.enable(gl.SCISSOR_TEST); for (let k = 0; k < strips; k++) { const y0 = Math.floor(H * k / strips), y1 = Math.floor(H * (k + 1) / strips); gl.scissor(0, y0, W, y1 - y0); gl.drawArrays(gl.TRIANGLES, 0, 3); gl.flush(); } gl.disable(gl.SCISSOR_TEST); } else gl.drawArrays(gl.TRIANGLES, 0, 3);
    cur = 1 - cur;
    if (i === 0) { const e = gl.getError(); if (e) console.error('gl error ' + e); }
    if (i % 8 === 7) { gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.FLOAT, new Float32Array(4)); await new Promise((r) => setTimeout(r)); }
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.useProgram(post.p); gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, fbo[cur].t); gl.uniform1i(post.u('prev'), 0); gl.uniform2f(post.u('R'), W, H); gl.uniform1f(post.u('expo'), last.expo); gl.drawArrays(gl.TRIANGLES, 0, 3);
  return cv;
}
window.Tracer = { render };
