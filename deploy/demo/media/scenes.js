// The demo's products and every picture of them. A "look" is what one version shows; Version 2
// looks differ from Version 1 only in what the comments ask for.
const WOOD = `vec3 wood(vec3 p,vec3 a,vec3 b){float g=fbm(vec2(p.x*1.6+fbm(p.zx*2.)*.6,(p.z+p.y)*13.));float r=.5+.5*sin((p.z+p.y)*26.+fbm(p.xz*2.5)*9.);return mix(a,b,.55*g+.35*r);}`;

// ---- Juniper: a glass perfume bottle. P0 print size, P1 cap roughness; C0 juice absorption, C1 cap, C2 print
const BOTTLE = `const vec3 BC=vec3(0,1.15,0);const float BR=1.36;
#define H vec3(.64,.84,.3)
bool isGlass(float m){return m==2.;}
vec3 tint(vec3 a,vec3 b){vec3 c=vec3(0,.90,0),h=vec3(.555,.70,.215);vec3 d=b-a;float L=length(d)+1e-6;d/=L;vec3 q=a-c,i=1./(d+vec3(1e-6)),k=abs(i)*h,n=-i*q;float t0=max(max(max(n.x-k.x,n.y-k.y),n.z-k.z),0.),t1=min(min(min(n.x+k.x,n.y+k.y),n.z+k.z),L);float l=max(t1-t0,0.);
 return exp(-C[0]*l-vec3(.10,.05,.07)*(L-l));}
vec2 map(vec3 p){vec2 d=vec2(box(p-vec3(0,.86,0),H,.085),2.);
 d=U(d,vec2(cyl(p-vec3(0,1.752,0),.05,.205,.012),3.));
 d=U(d,vec2(cyl(p-vec3(0,1.725,0),.018,.26,.01),3.));
 return U(d,vec2(cyl(p-vec3(0,2.085,0),.275,.285,.035),4.));}
M shade(vec3 p,vec3 n,float m){
 if(m==2.){if(n.z>.9){vec4 t=decal((vec2(p.x,p.y-.86)/P[0])+.5);if(t.a>.5)return mat(C[2],.35,.5);}return gls(0.);}
 if(m==3.)return met(vec3(.93,.80,.60),.16);
 if(P[1]>.9)return met(C[1],.22+.05*vn(vec2(p.y*240.,atan(p.x,p.z)*3.)));
 return mat(C[1],P[1],1.);}`;

// ---- Fig candle. P0 print size, P1 lid (0 on, 1 beside), P2 flame, P3 wax level, P4 figs
const CANDLE = WOOD + `const vec3 BC=vec3(0,.7,.1);const float BR=2.5;
bool isGlass(float m){return m==2.;}
vec3 tint(vec3 a,vec3 b){return exp(-vec3(.45,1.2,2.2)*length(b-a));}
float fig(vec3 p){float b=length(p-vec3(0,.3,0))-.3;return smin(b,seg(p,vec3(0,.5,0),vec3(.05,.78,.02),.045-.02*smoothstep(.6,.8,p.y)),.28)+.004*sin(atan(p.x,p.z)*11.);}
vec3 fp1(vec3 p){p-=vec3(-1.12,0,.62);p.xy*=rot(.22);return p;}
vec3 fp2(vec3 p){p-=vec3(-1.62,.02,.12);p.zy*=rot(-.5);p.xy*=rot(-.4);return p;}
vec3 lidp(vec3 p){if(P[1]<.5)return p-vec3(0,1.385,0);p-=vec3(1.12,.555,-.18);p.xy*=rot(-1.15);p.zy*=rot(.12);return p;}
vec2 map(vec3 p){float o=cyl(p-vec3(0,.66,0),.65,.7,.07),i=cyl(p-vec3(0,.86,0),.72,.625,.08);vec2 d=vec2(max(o,-i),2.);
 d=U(d,vec2(cyl(p-vec3(0,(.11+P[3])*.5,0),(P[3]-.11)*.5,.632,.01),3.));
 vec3 l=lidp(p);d=U(d,vec2(min(cyl(l,.055,.72,.02),cyl(l+vec3(0,.09,0),.05,.6,.01)),5.));
 if(P[1]>.5)d=U(d,vec2(seg(p,vec3(0,P[3],0),vec3(.012,P[3]+.11,0),.011),6.));
 if(P[2]>0.){vec3 f=p-vec3(.012,P[3]+.24,0);f.y*=.42;float w=length(f.xz)/(1.-.55*smoothstep(-.03,.1,f.y));d=U(d,vec2((length(vec2(w,f.y))-.062)*.6,7.));}
 if(P[4]>.5){d=U(d,vec2(fig(fp1(p))*.85,8.));d=U(d,vec2(fig(fp2(p))*.85,8.));}
 return d;}
M shade(vec3 p,vec3 n,float m){
 if(m==2.){if(p.z>0.&&length(p.xz)>.66){vec2 uv=vec2(atan(p.x,p.z)*.7,p.y-.66)/P[0]+.5;vec4 t=decal(uv);if(t.a>.5)return mat(t.rgb,.55,.3);}return gls(0.);}
 if(m==3.){M w=mat(vec3(.93,.87,.75),.45,.4);if(P[2]>0.){float g=exp(-length(p-vec3(0,P[3],0))*2.6);w.al=min(w.al+vec3(.07,.03,.0)*g,vec3(.97));}return w;}
 if(m==5.)return mat(wood(lidp(p),C[0],C[0]*.55),.5,.4);
 if(m==6.)return mat(vec3(.04),.9,.1);
 if(m==7.){M f=mat(mix(vec3(1.,.42,.1),vec3(1.,.78,.42),smoothstep(0.,.2,p.y-P[3]-.12)),1.,0.);f.em=P[2];return f;}
 vec3 q=p.x<-1.42?fp2(p):fp1(p);float s=smoothstep(.1,.75,q.y+.12*fbm(vec2(atan(q.x,q.z)*3.,q.y*2.)));return mat(mix(vec3(.10,.035,.085),vec3(.21,.16,.07),s*s),.42,.7);}`;

// ---- Orrin watch. P1 hour angle, P2 minute angle, P3 strap leather 1 / fabric 0, P4 bezel roughness, P5 seconds
const WATCHLIB = `
vec2 watch(vec3 p){ // the dial's centre is the origin, facing +z
 float r=length(p.xy);vec3 q=p.xzy;
 float cs=cyl(q,.145,.74,.05);cs=max(cs,-cyl(q-vec3(0,.12,0),.07,.635,.01));
 vec2 d=vec2(cs,20.);
 d=U(d,vec2(cyl(q-vec3(0,.03,0),.02,.64,.002),21.));
 d=U(d,vec2(max(abs(r-.675)-.04,abs(p.z-.145)-.028)-.012,22.));
 vec3 s=vec3(abs(p.x)-.35,abs(p.y)-.74,p.z+.045);s.yz*=rot(-.5);d=U(d,vec2(box(s,vec3(.062,.17,.07),.03),20.));
 vec3 w=p-vec3(.82,0,0);float a=atan(w.y,w.z);d=U(d,vec2(cyl(w.yxz,.075,.085+.004*cos(a*26.),.012),22.));
 float ia=atan(p.x,p.y),k=PI/6.,ib=mod(ia+k*.5,k)-k*.5;vec2 ip=r*vec2(sin(ib),cos(ib));bool dbl=abs(ia)<.2;
 d=U(d,vec2(box(vec3(dbl?abs(ip.x)-.026:ip.x,ip.y-.505,p.z-.062),vec3(dbl?.014:.016,.07,.012),.004),23.));
 vec3 hh=p-vec3(0,0,.078);hh.xy*=rot(P[1]);d=U(d,vec2(box(hh-vec3(0,.15,0),vec3(.026-.03*max(hh.y-.2,0.),.2,.006),.003),23.));
 vec3 mm=p-vec3(0,0,.096);mm.xy*=rot(P[2]);d=U(d,vec2(box(mm-vec3(0,.225,0),vec3(.018-.016*max(mm.y-.3,0.),.29,.005),.003),23.));
 vec3 se=p-vec3(0,0,.11);se.xy*=rot(P[5]);d=U(d,vec2(box(se-vec3(0,.18,0),vec3(.005,.36,.003),.001),24.));
 d=U(d,vec2(cyl(q-vec3(0,.095,0),.026,.03,.006),23.));
 // the strap: an oval band behind the case
 vec2 b=vec2(p.y,p.z+.93);float e=length(b/vec2(1.10,.93));float bd=(e-1.)*.93;float wd=.335-.07*smoothstep(-.1,-1.2,p.z);
 float st=max(abs(bd)-.048,abs(p.x)-wd);st=max(st,-cyl(q,.30,.755,.01))-.012;d=U(d,vec2(st*.9,25.));
 return d;}
M watchM(vec3 p,vec3 n,float m){
 if(m==20.)return met(C[2],abs(n.z)>.8?.28:.11);
 if(m==22.)return met(C[2],P[4]);
 if(m==21.){vec4 t=decal(p.xy/1.3+.5);M d=mat(C[0]*(.85+.15*pow(abs(sin(atan(p.y,p.x)*90.)),8.)),.32,.9);if(t.a>.45)d=mat(t.rgb,.4,.5);return d;}
 if(m==23.)return met(C[3],.12);
 if(m==24.)return mat(C[4],.3,.8);
 float a=atan(p.y/1.1,(p.z+.93)/.93);vec3 c=C[1];bool stitch=abs(abs(p.x)-.255)<.011&&fract(a*13.)>.35;
 if(stitch&&P[3]>.5)return mat(C[5],.8,.2);
 float g=fbm(vec2(a*16.,p.x*16.));if(P[3]>.5)return mat(c*(.72+.55*g),.48+.2*g,.75);return mat(c*(.7+.5*step(.5,fract(a*60.))*step(.5,fract(p.x*60.))),.9,.2);}
`;
const WATCH = WATCHLIB + `const vec3 BC=vec3(0,1.1,-.75);const float BR=1.55;
bool isGlass(float m){return false;}vec3 tint(vec3 a,vec3 b){return vec3(1);}
vec3 W(vec3 p){return p-vec3(0,1.115,0);}
vec2 map(vec3 p){vec3 q=W(p);vec2 d=watch(q);vec3 c=q+vec3(0,0,.95);float r=length(c.yz/vec2(1.,.82));vec2 e=vec2(r-.86,abs(c.x)-.5);return U(d,vec2((length(max(e,0.))-.10+min(max(e.x,e.y),0.))*.8,30.));}
M shade(vec3 p,vec3 n,float m){if(m==30.){float g=fbm(p.xy*30.);return mat(C[6]*(.8+.4*g),.95,.15);}return watchM(W(p),n,m);}`;

// ---- Tea jar. P0 label size, P1 cup; C0 glaze, C1 lid wood, C2 cup
const JAR = WOOD + `const vec3 BC=vec3(.35,.95,.2);const float BR=2.15;
bool isGlass(float m){return false;}vec3 tint(vec3 a,vec3 b){return vec3(1);}
vec3 cu(vec3 p){return p-vec3(1.28,0,.62);}
vec2 map(vec3 p){vec2 d=vec2(cyl(p-vec3(0,.82,0),.82,.68,.17),2.);d.x+=.0022*sin(p.y*60.)*smoothstep(.2,.4,p.y)*smoothstep(1.5,1.3,p.y);
 d=U(d,vec2(cyl(p-vec3(0,1.64,0),.07,.52,.02),2.));
 d=U(d,vec2(cyl(p-vec3(0,1.80,0),.10,.585,.03),3.));d=U(d,vec2(smin(cyl(p-vec3(0,1.94,0),.06,.10,.03),length((p-vec3(0,2.06,0))*vec3(1,1.15,1))-.15,.08),3.));
 if(P[1]>.5){vec3 q=cu(p);float r=length(q.xz);float o=cyl(q-vec3(0,.34,0),.30,.40+.06*(q.y-.3),.10);float i=cyl(q-vec3(0,.44,0),.32,.36+.06*(q.y-.3),.09);d=U(d,vec2(max(o,-i)*.9,4.));
  d=U(d,vec2(cyl(q-vec3(0,.33,0),.2,.372,.01),5.));d=U(d,vec2(cyl(q-vec3(0,.03,0),.03,.62,.025),3.));}
 return d;}
M shade(vec3 p,vec3 n,float m){
 if(m==2.){if(p.z>0.&&length(p.xz)>.6){vec4 t=decal(vec2(atan(p.x,p.z)*.68,p.y-.86)/P[0]+.5);if(t.a>.5)return mat(t.rgb,.6,.25);}
  float s=smoothstep(.72,.80,vn(vec2(atan(p.x,p.z)*26.,p.y*38.)));float u=smoothstep(.17,.13,p.y+.03*fbm(p.xy*3.));vec3 c=C[0]*(.93+.14*fbm(vec2(atan(p.x,p.z)*2.,p.y*3.)));c=mix(c,C[0]*.35,s*.7);if(u<.5)return mat(c,.16,1.);return mat(vec3(.52,.40,.30),.85,.1);}
 if(m==3.)return mat(wood(p*1.1,C[1],C[1]*.5),.38,.6);
 if(m==4.)return mat(C[2]*(.95+.1*fbm(p.xy*7.)),.18,1.);
 return mat(vec3(.30,.115,.018),.03,1.);}`;

// ---- Cedar soap on a ribbed stone dish. C0 soap, C1 dish, C2 wood
const SOAP = WOOD + `const vec3 BC=vec3(0,.6,0);const float BR=1.95;
bool isGlass(float m){return false;}vec3 tint(vec3 a,vec3 b){return vec3(1);}
vec3 b2(vec3 p){p-=vec3(.12,.965,-.02);p.xz*=rot(.34);return p;}
float bar(vec3 p){return box(p,vec3(.86,.2,.54),.15);}
vec2 map(vec3 p){vec2 d=vec2(box(p-vec3(0,.10,0),vec3(1.5,.10,.95),.03),2.);
 vec3 q=p-vec3(0,.28,0);d=U(d,vec2(max(box(q,vec3(1.12,.09,.7),.05),-(length(vec2(fract(q.x*5.+.5)-.5,(q.y-.1)*5.))/5.-.052))*.8,3.));
 vec3 a=p-vec3(-.03,.56,0);d=U(d,vec2(bar(a),4.));
 vec3 b=b2(p);float e=bar(b);if(e<.05&&b.y>.1){vec4 t=decal(b.xz*vec2(1,-1)/P[0]+.5);e+=.03*t.a;}return U(d,vec2(e*.8,4.));}
M shade(vec3 p,vec3 n,float m){
 if(m==2.)return mat(wood(p,C[2],C[2]*.45),.5,.4);
 if(m==3.)return mat(C[1]*(.8+.35*fbm(p.xz*9.+p.y*5.)),.75,.25);
 vec3 q=p.y>.765?b2(p)+7.:p;float f=fbm(q.xz*4.+q.y*3.);float s=smoothstep(.70,.78,vn(q.xz*42.+q.y*20.));vec4 t=q.y>7.1?decal((q.xz-7.)*vec2(1,-1)/P[0]+.5):vec4(0);return mat(mix(C[0]*(.9+.2*f),vec3(.30,.16,.08),max(s*.45,t.a*.35)),.38,.6);}`;

// ---- Soundbar
const BAR = WOOD + `const vec3 BC=vec3(0,.55,0);const float BR=3.1;
bool isGlass(float m){return false;}vec3 tint(vec3 a,vec3 b){return vec3(1);}
vec2 map(vec3 p){vec2 d=vec2(box(p-vec3(0,.17,0),vec3(2.75,.17,.75),.02),2.);vec3 q=p-vec3(0,.62,0);
 float b=box(q,vec3(2.3,.23,.32),.15);d=U(d,vec2(max(b,abs(q.x)-2.12),3.));d=U(d,vec2(max(b-.006,2.135-abs(q.x)),4.));
 d=U(d,vec2(box(p-vec3(0,.365,0),vec3(1.9,.03,.2),.01),6.));return U(d,vec2(length(q-vec3(1.95,-.02,.315))-.014,5.));}
M shade(vec3 p,vec3 n,float m){if(m==2.)return mat(wood(p,C[2],C[2]*.5),.4,.5);if(m==4.)return met(C[1],.2);if(m==6.)return mat(vec3(.02),.6,.4);if(m==5.){M l=mat(vec3(.5,.8,1.),1.,0.);l.em=14.;return l;}
 vec2 w=vec2(p.x*64.,(p.y+p.z)*64.);vec4 t=decal(vec2(p.x+1.5,p.y-.62)/.9+.5);if(n.z>.8&&t.a>.5)return met(vec3(.85),.25);float k=.5+.5*sin(w.x*3.14159+3.14159*floor(w.y))*sin(w.y*3.14159);return mat(C[0]*(.35+.9*k),.9,.2);}`;

// ---- Winter travel set: a leather watch roll and the watch. P6 band width, P7 print size; C6 roll, C7 bands
const TRAVEL = WATCHLIB + `const vec3 BC=vec3(.2,.95,0);const float BR=2.5;
bool isGlass(float m){return false;}vec3 tint(vec3 a,vec3 b){return vec3(1);}
vec3 W(vec3 p){p-=vec3(1.22,.955,.75);p.xz*=rot(.42);return p/.86;}
vec3 G(vec3 p){p-=vec3(-.72,.6,-.28);p.xz*=rot(-.22);return p;}
vec2 map(vec3 p){vec2 d=watch(W(p));d.x*=.86;vec3 q=G(p);float r=length(q.yz);
 float b=cyl(q.yxz,1.08,.59,.09)+.003*fbm(vec2(q.x*20.,atan(q.y,q.z)*12.));d=U(d,vec2(b*.95,40.));
 d=U(d,vec2(max(abs(r-.615)-.016,abs(abs(q.x)-.52)-P[6])-.008,41.));
 vec3 k=q;k.x=abs(q.x)-.52;k.yz*=rot(-.35);k-=vec3(0,0,.66);float bk=max(box(k,vec3(.145,.12,.02),.015),-box(k,vec3(.095,.075,.1),.01));return U(d,vec2(min(bk,seg(k,vec3(0,-.10,.005),vec3(0,.10,.005),.012)),42.));}
M shade(vec3 p,vec3 n,float m){if(m>=40.){vec3 q=G(p);if(m==42.)return met(C[2],.14);float g=fbm(vec2(q.x*13.,atan(q.y,q.z)*8.));if(m==41.)return mat(C[7]*(.75+.5*g),.5,.7);
  if(abs(q.x)>1.0){float r=length(q.yz);return mat(C[6]*(.6+.5*step(.5,fract(r*9.+atan(q.y,q.z)/6.2832))),.6,.5);}
  vec4 t=decal(vec2(q.x,(atan(q.y,q.z)-.62)*.59)/P[7]+.5);if(t.a>.5&&t.r>.95&&q.z>0.)return met(vec3(.83,.66,.42),.3);
  return mat(C[6]*(.7+.6*g),.46+.15*g,.8);}return watchM(W(p),n,m);}`;

export const GLSL = { BOTTLE, CANDLE, WATCH, JAR, SOAP, BAR, TRAVEL };
export const STEP = { CANDLE: .9, WATCH: .85, JAR: .9, SOAP: .85, TRAVEL: .85 };

// ---- Light. A panel: centre, where it looks, half width, half height, colour (linear)
const sub = (a, b) => a.map((v, i) => v - b[i]), nz = (v) => { const l = Math.hypot(...v); return v.map((x) => x / l); }, cr = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
export const panel = (c, at, w, h, e) => { const n = nz(sub(at, c)), r = nz(cr(n, Math.abs(n[1]) > .95 ? [0, 0, 1] : [0, 1, 0])), u = cr(r, n); return { c, u: r.map((v) => v * w), v: u.map((v) => v * h), e }; };
const k = (a, s) => a.map((v) => v * s);
const DAY = [1, 1, 1.03], WARM = [1.18, .97, .72], COOL = [.86, .96, 1.15];
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
const lights = (tone, o = {}) => [
  panel(o.key ?? [-4.2, 3.6, 2.6], [0, .9, 0], 1.3, 2.0, k(tone, o.keyE ?? 9)),
  panel(o.rim ?? [3.6, 2.6, -2.4], [0, 1, 0], .55, 2.0, k(tone, o.rimE ?? 9)),
  panel([.3, 5.4, .6], [0, 0, 0], 2.2, 1.6, k(tone, o.topE ?? 3.2)),
  panel([4.6, 2.2, 3.4], [0, .8, 0], 1.0, 1.8, k(tone, o.fillE ?? 1.3)),
];

// ---- Labels
const cnv = (w = 1024, h = 1024) => { const c = document.createElement('canvas'); c.width = w; c.height = h; return [c, c.getContext('2d')]; };
const line = (x, t, cx, y, size, gap, weight = 400, font = 'Georgia, "Times New Roman", serif') => { x.font = `${weight} ${size}px ${font}`; x.textAlign = 'left'; const ws = [...t].map((ch) => x.measureText(ch).width + gap); let X = cx - (ws.reduce((a, b) => a + b, 0) - gap) / 2;[...t].forEach((ch, i) => { x.fillText(ch, X, y); X += ws[i]; }); };
const SANS = '"Segoe UI", Arial, sans-serif';
export const LABELS = {
  juniper() { const [c, x] = cnv(); x.fillStyle = '#fff'; line(x, 'JUNIPER', 512, 520, 128, 24); x.fillRect(472, 574, 80, 5); line(x, 'KESTREL', 512, 660, 44, 18); line(x, 'EAU DE PARFUM   50 ML', 512, 880, 22, 7, 400, SANS); return c; },
  candle() { const [c, x] = cnv(); x.fillStyle = '#f1eadc'; x.fillRect(212, 192, 600, 640); x.strokeStyle = '#4a3324'; x.lineWidth = 4; x.strokeRect(236, 216, 552, 592); x.fillStyle = '#3a261a'; line(x, 'KESTREL', 512, 440, 88, 16); x.fillRect(472, 490, 80, 4); line(x, 'FIG', 512, 590, 62, 22); line(x, 'SCENTED CANDLE  220 G', 512, 740, 22, 5, 400, SANS); return c; },
  dial(scale = 1) { const [c, x] = cnv(); x.fillStyle = '#e9e6dd'; x.translate(512, 512); for (let i = 0; i < 60; i++) { x.save(); x.rotate(i * Math.PI / 30); x.fillRect(-2, -468, 4, i % 5 ? 14 : 24); x.restore(); } line(x, 'ORRIN', 0, -150, 64 * scale, 16 * scale, 600, SANS); line(x, 'ONE', 0, -150 + 44 * scale, 26 * scale, 10, 400, SANS); line(x, 'AUTOMATIC', 0, 190, 22, 6, 400, SANS); return c; },
  tove() { const [c, x] = cnv(); x.fillStyle = '#f4efe2'; x.beginPath(); x.roundRect(170, 250, 684, 524, 18); x.fill(); x.fillStyle = '#26382d'; line(x, 'TOVE', 512, 530, 170, 34, 600); line(x, 'LOOSE LEAF TEA', 512, 620, 40, 11, 400, SANS); x.fillRect(472, 664, 80, 4); line(x, 'NO. 4  SENCHA', 512, 716, 28, 7, 400, SANS); return c; },
  spring() { const [c, x] = cnv(); x.fillStyle = '#fbf8ee'; x.beginPath(); x.arc(512, 512, 330, 0, 7); x.fill(); x.fillStyle = '#8a4a52'; line(x, 'TOVE', 512, 520, 130, 28, 600); line(x, 'SPRING PILOT', 512, 600, 36, 10, 400, SANS); return c; },
  soap() { const [c, x] = cnv(); x.filter = 'blur(2.5px)'; x.fillStyle = '#fff'; line(x, 'CEDAR', 512, 520, 190, 34, 600); line(x, 'KESTREL', 512, 640, 72, 26, 600); return c; },
  halden() { const [c, x] = cnv(); x.fillStyle = '#fff'; line(x, 'HALDEN', 512, 540, 130, 40, 600, SANS); return c; },
  // the travel set: dial print in ivory, the roll's stamp in pure white (the shader tells them apart)
  travel() { const c = this.dial(1.2); return c; },
};

// ---- Looks
const E3 = (x) => x * x * (3 - 2 * x);
const H = (h, m) => (h % 12 + m / 60) * Math.PI / 6, MI = (m) => m * Math.PI / 30;
const bottle = (v) => ({ glsl: 'BOTTLE', label: ['juniper'], params: [v.logo, v.capR], colors: [v.juice ?? [3.1, 1.0, 1.9], v.cap, [.95, .92, .84]], bg: v.bg ?? [.50, .56, .50], floor: [v.refl, .10, 5, 3], lights: lights(v.tone, { keyE: 11, rimE: 11 }), cam: { yaw: .42, pitch: .09, dist: 7.2, ta: [0, 1.17, 0], fov: .20, apt: .05, foc: 6.9 }, expo: 1.15 });
export const J1 = bottle({ logo: .78, cap: [.028, .030, .032], capR: .35, refl: 1.0, tone: COOL });
// "Make the logo bigger", "the cap feels heavy, try a lighter one", "warmer light", "calmer reflection"
export const J2 = bottle({ logo: 1.12, cap: [.80, .74, .64], capR: .95, refl: .25, tone: WARM, bg: [.62, .57, .47] });

const candle = (v) => ({ glsl: 'CANDLE', label: ['candle'], params: [v.logo, v.lid, v.flame, v.wax, v.figs], colors: [v.lidC], bg: v.bg, floor: [.5, .35, 5.5, 3], lights: lights(v.tone, { keyE: v.keyE ?? 8, topE: v.topE ?? 2.6 }), cam: { yaw: .16, pitch: .2, dist: 8.2, ta: [-.1, .72, 0], fov: .175, apt: .06, foc: 7.5 }, expo: v.expo ?? 1 });
export const F1 = candle({ logo: 1.05, lid: 0, flame: 0, wax: .78, figs: 0, lidC: [.62, .42, .24], bg: [.55, .48, .43], tone: COOL });
// label bigger, lid beside, flame lit, wax higher, figs, darker warmer set, darker lid
export const F2 = candle({ logo: 1.36, lid: 1, flame: 16, wax: .98, figs: 1, lidC: [.36, .21, .11], bg: [.34, .23, .17], tone: WARM, keyE: 5.2, topE: 1.5, expo: 1.15 });

const watchLook = (v) => ({ glsl: 'WATCH', label: ['dial', v.logo], params: [1, H(...v.time), MI(v.time[1]), v.leather, v.bezel, MI(v.sec ?? 34)], colors: [v.dial, v.strap, v.steel, v.hands, [.75, .16, .08], v.stitch, [.10, .10, .11]], bg: v.bg, floor: [.8, .16, 5, 3], lights: lights(v.tone, { keyE: 9, rimE: 13, topE: 4 }), cam: { yaw: .46, pitch: .14, dist: 7.4, ta: [0, 1.12, -.25], fov: .205, apt: .055, foc: 7.2 }, expo: v.expo ?? 1.1 });
export const O1 = watchLook({ logo: .8, time: [8, 20], leather: 1, bezel: .05, dial: [.045, .05, .06], strap: [.20, .085, .035], stitch: [.75, .62, .45], steel: [.72, .73, .75], hands: [.85, .86, .88], bg: [.42, .45, .50], tone: DAY });
export const O2 = watchLook({ logo: 1.35, time: [10, 9], leather: 1, bezel: .30, dial: [.012, .045, .085], strap: [.028, .028, .032], stitch: [.16, .16, .17], steel: [.72, .73, .75], hands: [.95, .80, .56], bg: [.17, .19, .23], tone: WARM, expo: 1.25 });

const jar = (v) => ({ glsl: 'JAR', label: [v.label ?? 'tove'], params: [v.logo, v.cup], colors: [v.glaze, v.lid, v.cupC ?? [.80, .77, .70]], bg: v.bg, floor: [.35, .45, 5, 3.2], lights: lights(v.tone, { keyE: v.keyE ?? 8 }), cam: { yaw: v.yaw ?? -.22, pitch: .17, dist: 8.2, ta: v.ta ?? [.32, .98, 0], fov: .19, apt: .06, foc: 7.6 }, expo: 1.15 });
export const T1 = jar({ logo: 1.05, cup: 0, glaze: [.36, .46, .38], lid: [.66, .47, .28], bg: [.58, .60, .55], tone: COOL, ta: [0, 1.0, 0] });
export const T2 = jar({ logo: 1.38, cup: 0, glaze: [.22, .36, .27], lid: [.36, .20, .10], bg: [.66, .62, .52], tone: DAY, ta: [0, 1.0, 0] });
export const T3 = jar({ logo: 1.38, cup: 1, glaze: [.15, .30, .21], lid: [.36, .20, .10], bg: [.70, .62, .48], tone: WARM });
const spring = (v) => jar({ label: 'spring', logo: v.logo, cup: v.cup, glaze: v.glaze, lid: [.80, .66, .46], cupC: [.86, .70, .68], bg: v.bg, tone: v.tone, yaw: .2 });
export const S1 = spring({ logo: .95, cup: 0, glaze: [.72, .52, .52], bg: [.70, .66, .62], tone: COOL });
export const S2 = spring({ logo: 1.2, cup: 1, glaze: [.80, .50, .50], bg: [.78, .70, .64], tone: WARM });

export const C1 = { glsl: 'SOAP', label: ['soap'], params: [1.15], colors: [[.72, .58, .40], [.46, .45, .42], [.50, .27, .14]], bg: [.40, .42, .36], floor: [.4, .4, 5, 3], lights: lights(WARM, { keyE: 8, key: [-4.4, 2.5, 1.6] }), cam: { yaw: .34, pitch: .34, dist: 8, ta: [0, .55, 0], fov: .165, apt: .06, foc: 7.5 }, expo: 1.1 };
export const B1 = { glsl: 'BAR', label: ['halden'], params: [], colors: [[.075, .08, .09], [.60, .56, .50], [.42, .25, .13]], bg: [.40, .41, .43], floor: [.3, .5, 4.5, 3], lights: lights(DAY, { keyE: 8 }), cam: { yaw: -.46, pitch: .17, dist: 11, ta: [0, .5, 0], fov: .20, apt: .07, foc: 10.6 }, expo: 1.05 };

const travel = (v) => ({ glsl: 'TRAVEL', label: ['travel'], params: [1, H(10, 9), MI(9), 1, .10, MI(34), v.band, .75], colors: [v.dial ?? [.03, .035, .045], v.strap, [.78, .70, .56], [.9, .85, .75], [.7, .16, .08], [.72, .6, .45], v.roll, v.bandC], bg: v.bg, floor: [.5, .3, 5, 3.2], lights: lights(v.tone, { keyE: 8.5 }), cam: { yaw: .12, pitch: .22, dist: 9.4, ta: [.15, .82, 0], fov: .18, apt: .06, foc: 8.6 }, expo: 1.05 });
export const W1 = travel({ band: .075, roll: [.16, .07, .035], strap: [.16, .07, .035], bandC: [.16, .07, .035], bg: [.48, .50, .54], tone: COOL });
export const W2 = travel({ band: .115, roll: [.045, .075, .060], strap: [.045, .075, .060], bandC: [.30, .15, .07], bg: [.50, .49, .46], tone: DAY });

// Another angle of a look
const cam = (l, c) => ({ ...l, cam: { ...l.cam, ...c } });
const TOP = { yaw: -.35, pitch: .58, dist: 8 }, DIAL = { yaw: .12, pitch: .05, dist: 6.2, foc: 6.0 }, CLOSE = { yaw: .5, pitch: .12, dist: 5.6, ta: [.95, .95, .5], foc: 5.0 };
export const STILLS = {
  'juniper-hero-v1': J1, 'juniper-hero-v2': J2, 'juniper-angle-v1': cam(J1, { yaw: -.55, pitch: .24, dist: 6.6, foc: 6.3 }),
  'fig-front-v1': F1, 'fig-front-v2': F2, 'fig-top-v1': cam(F1, TOP), 'fig-top-v2': cam(F2, TOP),
  'tove-jar-v1': T1, 'tove-jar-v2': T2, 'tove-jar-v3': T3,
  'spring-jar-v1': S1, 'spring-jar-v2': S2,
  'orrin-dial-v1': cam(O1, DIAL), 'orrin-dial-v2': cam(O2, DIAL),
  'cedar-soap-final': C1, 'halden-reference': B1,
  'travel-layout-v1': cam(W1, { yaw: -.5, pitch: .4 }), 'travel-set-v1': W1, 'travel-set-v2': W2, 'travel-close-v1': cam(W1, CLOSE), 'travel-close-v2': cam(W2, CLOSE),
};

// ---- Films: eased camera moves with cuts, 24 fps
const ease = (a, b, t) => { const e = E3(Math.min(1, Math.max(0, t))), o = {}; for (const key of Object.keys(b)) o[key] = Array.isArray(b[key]) ? mix(a[key], b[key], e) : a[key] + (b[key] - a[key]) * e; return o; };
const film = (look, shots, more) => (t) => { let i = 0; while (i < shots.length - 1 && t >= shots[i].till) i++; const s = shots[i], from = i ? shots[i - 1].till : 0; const c = ease(s.a, s.b, (t - from) / (s.till - from) * (s.over ?? 1)); return { ...look, ...(more ? more(t, look) : {}), cam: { ...look.cam, ...c } }; };
const bottleFilm = (l) => film(l, [
  { till: 2.5, a: { yaw: -1.0, pitch: .03, dist: 3.4, ta: [0, 1.75, 0], foc: 3.1 }, b: { yaw: -.45, pitch: .07, dist: 3.5, ta: [0, 1.45, 0], foc: 3.2 } },
  { till: 5.5, a: { yaw: .95, pitch: .42, dist: 6.4, ta: [0, 1.1, 0], foc: 6.1 }, b: { yaw: .1, pitch: .22, dist: 6.0, ta: [0, 1.1, 0], foc: 5.7 } },
  { till: 8, over: 1.25, a: { yaw: .62, pitch: .06, dist: 5.6, ta: [0, 1.17, 0], foc: 5.3 }, b: { yaw: .0, pitch: .07, dist: 7.2, ta: [0, 1.17, 0], foc: 6.9 } }]);
const tick = (t, l) => { const p = [...l.params]; p[5] = MI(30 + Math.floor(t * 6) / 6); return { params: p }; };
const watchFilm = (l) => film(l, [
  { till: 2.5, a: { yaw: -.8, pitch: .02, dist: 3.0, ta: [-.2, 1.5, 0], foc: 2.9 }, b: { yaw: -.35, pitch: .10, dist: 2.9, ta: [.1, 1.2, 0], foc: 2.85 } },
  { till: 5, a: { yaw: 1.15, pitch: .16, dist: 4.4, ta: [.3, 1.1, -.2], foc: 4.0 }, b: { yaw: .65, pitch: .12, dist: 4.2, ta: [.2, 1.1, -.1], foc: 3.9 } },
  { till: 8, over: 1.2, a: { yaw: .35, pitch: .05, dist: 4.3, ta: [0, 1.12, 0], foc: 4.2 }, b: { yaw: 0, pitch: .04, dist: 6.6, ta: [0, 1.12, -.1], foc: 6.5 } }], tick);
const soapFilm = (l) => film(l, [
  { till: 3, a: { yaw: -.7, pitch: .16, dist: 5, ta: [0, .7, 0], foc: 4.5 }, b: { yaw: -.15, pitch: .26, dist: 4.8, ta: [0, .75, 0], foc: 4.2 } },
  { till: 7, over: 1.2, a: { yaw: .9, pitch: .55, dist: 7.4, ta: [0, .55, 0], foc: 6.8 }, b: { yaw: .25, pitch: .36, dist: 8, ta: [0, .55, 0], foc: 7.5 } }]);
export const FILMS = {
  'juniper-film-v1': { secs: 8, shot: bottleFilm(J1) }, 'juniper-film-v2': { secs: 8, shot: bottleFilm(J2) },
  'orrin-film-v1': { secs: 8, shot: watchFilm(O1) }, 'orrin-film-v2': { secs: 8, shot: watchFilm(O2) },
  'cedar-film-final': { secs: 7, shot: soapFilm(C1) },
  'spring-film-v1': { secs: 6, shot: film(S2, [{ till: 6, a: { yaw: -.6, pitch: .12, dist: 7.2, foc: 6.6 }, b: { yaw: .25, pitch: .2, dist: 8.4, foc: 7.8 } }]) },
};
