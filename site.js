const c=document.getElementById("cmp"),r=c.querySelector("input");
(()=>{
const L=window.SITE,$=(s,e=document)=>e.querySelector(s),$$=(s,e=document)=>[...e.querySelectorAll(s)],calm=matchMedia("(prefers-reduced-motion:reduce)").matches;
const clamp=(v,a,b)=>Math.min(b,Math.max(a,v));

// Every before/after slider
$$(".cp").forEach(e=>{const i=$("input",e);i.addEventListener("input",()=>e.style.setProperty("--x",i.value+"%"))});

const head=$("header"),onHead=()=>head.classList.toggle("on",scrollY>innerHeight*.5);

// Swap a pair of pictures only when both are ready, so nothing flashes
const pair=(box,before,after,alt)=>{const t=box.t=(box.t||0)+1,load=u=>{const i=new Image();i.src=u;return i.decode().catch(()=>{}).then(()=>u)};box.setAttribute("aria-busy","true");return Promise.all([load(before),load(after)]).then(([b,a])=>{if(t!==box.t)return;const i=$$("img",box);i[0].src=b;i[1].src=a;i[1].alt=alt||"";box.removeAttribute("aria-busy");return true})};
const tabs=(list,pick)=>{const b=$$("button",list),go=n=>{b.forEach((x,i)=>{x.setAttribute("aria-selected",i===n);x.tabIndex=i===n?0:-1});pick(b[n].dataset.k)};b.forEach((x,i)=>{x.onclick=()=>go(i);x.onkeydown=e=>{const d={ArrowRight:1,ArrowLeft:-1}[e.key];if(d){e.preventDefault();const n=(i+d+b.length)%b.length;go(n);b[n].focus()}}})};

// Photo / comic / video tabs. The video holds the source above the result,
// so both halves always show the same frame.
const box=$("#try .cp"),cv=$("canvas",box),cap=$("#try .note"),g=cv.getContext("2d");let vid=null,cur="coffee",seen=false;
const paint=()=>{if(cur!=="video"||!vid)return;if(vid.readyState>1){const x=Math.round(cv.width*$("input",box).value/100);g.drawImage(vid,0,720,1280,720,0,0,1280,720);if(x>0)g.drawImage(vid,0,0,x,720,0,0,x,720)}if(seen)requestAnimationFrame(paint)};
const play=()=>{if(cur!=="video"||!vid)return;if(!calm)vid.play().catch(()=>{});requestAnimationFrame(paint)};
tabs($("#try .tabs"),k=>{cur=k;const show=()=>{cap.textContent=L.cap[k];box.setAttribute("aria-label",L.cap[k]);cv.hidden=k!=="video"};if(k==="video"){box.t=(box.t||0)+1;box.removeAttribute("aria-busy");show();if(!vid){vid=document.createElement("video");vid.muted=vid.loop=vid.playsInline=true;vid.src=L.m+"c/lake.mp4"}play()}else{vid&&vid.pause();const f=k==="comic"?"comic-"+L.l:k;pair(box,`${L.m}c/${f}-b.webp`,`${L.m}c/${f}-a.webp`,L.cap[k]).then(ok=>ok&&show())}});
new IntersectionObserver(e=>{const was=seen;seen=e[0].isIntersecting;if(seen&&!was)play();else if(!seen&&vid)vid.pause()}).observe(box);

// Model comparison
const lab=$("#lab .cp"),say=$(".say");let img="cat";const ahead={}; // the other models, loaded early so switching is instant

const model=()=>{const m=$(".models :checked").value,s=img==="comic"?"comic"+L.l:img;say.textContent=L.say[m]+(img==="comic"&&L.tone[m]?" "+L.tone[m]:"");return pair(lab,`${L.m}m/${s}-src.webp`,`${L.m}m/${s}-${m}.webp`,L.name[m]).then(ok=>{if(!ok)return;$(".tag.a",lab).textContent=L.name[m];if(!ahead[s])ahead[s]=$$(".models input").map(i=>{const p=new Image();p.src=`${L.m}m/${s}-${i.value}.webp`;return p})})};
tabs($("#lab .tabs"),k=>{img=k;model()});$$(".models input").forEach(i=>i.addEventListener("change",model));
new IntersectionObserver((e,o)=>{if(e[0].isIntersecting){o.disconnect();model()}},{rootMargin:"400px"}).observe(lab);

// Scroll into the eye. Focus point and end scale match the 16x crop.
const zoom=$(".zoom"),stage=$(".stage"),num=$(".num"),px=$(".px"),S=3.5,FX=.41,FY=.375;let last=-1;
const size=()=>{const W=stage.clientWidth,H=stage.clientHeight,w=Math.max(W,H*1.5);stage.style.setProperty("--w",w+"px");stage.style.setProperty("--h",w/1.5+"px");last=-1;tick()};
const tick=()=>{onHead();const q=zoom.getBoundingClientRect(),p=calm?1:clamp(-q.top/(q.height-innerHeight)*1.12,0,1);if(p===last||q.bottom<-200||q.top>innerHeight+200)return;last=p;const s=S**p,k=(1-1/s)/(1-1/S),n=16**p,st=stage.style;st.setProperty("--s",s);st.setProperty("--fx",.5+(FX-.5)*k);st.setProperty("--fy",.5+(FY-.5)*k);st.setProperty("--e",clamp((p-.45)/.3,0,1));num.textContent=(n<9.95?n.toFixed(1):Math.round(n))+(L.l==="ja"?"倍":"x");px.textContent=`451 × 300 → ${Math.round(451*n)} × ${Math.round(300*n)} px`};
let q=0;const ask=()=>{if(!q)q=requestAnimationFrame(()=>{q=0;tick()})};addEventListener("scroll",ask,{passive:true});addEventListener("resize",size);size();

// PC check. Runs only on click and stays in the page.
const out=(e,cls,t,p,code)=>{e.hidden=false;e.className="res "+cls;e.replaceChildren();const b=document.createElement("b");b.textContent=t;e.append(b);if(p){const x=document.createElement("p");x.textContent=p;e.append(x)}if(code){const x=document.createElement("code");x.textContent=code;e.append(x)}};
window.judge=(gpu,plat,mobile,arch)=>{const G=gpu.replace(/^ANGLE \((.*)\)$/,"$1").replace(/\((R|TM)\)/gi,"");
if(mobile||!/win/i.test(plat))return["warn","os"];if(/arm/i.test(arch)||/adreno|snapdragon/i.test(G))return["warn","arm"];
if(/geforce|\brtx\b|\bgtx\b|quadro|nvidia|radeon (rx|pro)\b|\barc\b.*\b[ab]\d{3}/i.test(G))return["ok","yes"];
if(/intel|radeon|\bamd\b|vega|iris|uhd/i.test(G))return["warn","igpu"];return["","unknown"]};
$("#check").onclick=async()=>{const e=$("#pc");let gpu="";try{const x=document.createElement("canvas").getContext("webgl",{powerPreference:"high-performance"}),d=x.getExtension("WEBGL_debug_renderer_info");gpu=String(x.getParameter(d?d.UNMASKED_RENDERER_WEBGL:x.RENDERER));x.getExtension("WEBGL_lose_context")?.loseContext()}catch{}
const u=navigator.userAgentData;let arch="";try{arch=(await u.getHighEntropyValues(["architecture"])).architecture||""}catch{}
const[k,w]=judge(gpu,u?u.platform:navigator.platform,u?u.mobile:/mobi/i.test(navigator.userAgent),arch),m=gpu.replace(/^ANGLE \([^,]*, /,"").replace(/ Direct3D.*| \(0x.*|\)$/g,"").replace(/\((R|TM)\)/gi,"");out(e,k,L.pc[w][0],L.pc[w][1],w==="os"?"":m)};

// Checksum. The file is hashed here; only the public release list is fetched.
const pick=$("#file"),drop=$(".drop"),res=$("#sum");let job=0;
window.verify=async f=>{const j=++job;if(!f)return;out(res,"",L.sum.wait,f.name);let h;try{const d=await crypto.subtle.digest("SHA-256",await f.arrayBuffer());h=[...new Uint8Array(d)].map(x=>x.toString(16).padStart(2,"0")).join("")}catch{if(j===job)out(res,"warn",L.sum.read);return}
let hit,list;try{const a=await fetch("https://api.github.com/repos/yu7783/Upscayl-Next/releases?per_page=100");if(!a.ok)throw 0;list=await a.json();for(const v of list)for(const s of v.assets)if(s.digest==="sha256:"+h&&!hit)hit=[v.tag_name,s.name]}catch{list=null}
if(j!==job)return;if(hit)out(res,"ok",L.sum.ok,hit[1]+(L.l==="ja"?"（":" (")+hit[0]+(L.l==="ja"?"）":")"),h);else if(list)out(res,"warn",L.sum.no,L.sum.no2,h);else out(res,"",L.sum.net,L.sum.net2,h)};
pick.onchange=()=>{verify(pick.files[0]);pick.value=""};["dragover","dragenter"].forEach(n=>drop.addEventListener(n,e=>{e.preventDefault();drop.classList.add("over")}));["dragleave","drop"].forEach(n=>drop.addEventListener(n,()=>drop.classList.remove("over")));drop.addEventListener("drop",e=>{e.preventDefault();verify(e.dataTransfer.files[0])});
})();
