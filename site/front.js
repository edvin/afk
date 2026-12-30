const $=(s)=>document.querySelector(s),all=(s)=>[...document.querySelectorAll(s)],box=$("dialog"),tabs=all("nav a");
for(const b of all(".shot"))b.onclick=()=>{const i=b.querySelector("img"),n=new Image;n.src=i.currentSrc;n.alt=i.alt;n.width=i.naturalWidth/2;$("dialog div").replaceChildren(n);box.showModal();box.scrollTo(Math.max(0,(box.scrollWidth-innerWidth)/2),0)};
box.onclick=()=>box.close();
const sp=$("#split"),r=sp.querySelector("input"),set=()=>{sp.style.setProperty("--x",r.value+"%");const i=sp.querySelector("img");if(i.clientWidth)sp.style.setProperty("--k",sp.clientWidth/i.clientWidth)};r.oninput=set;addEventListener("resize",set);addEventListener("load",set);set();
const go=(n)=>$("#s"+n).scrollIntoView();
let at=-1;const see=()=>{let n=0;for(let i=0;i<10;i++)if($("#s"+i).getBoundingClientRect().top<innerHeight*.45)n=i;if(innerHeight+scrollY>document.body.scrollHeight-40)n=9;if(n===at)return;at=n;tabs.forEach((a,i)=>i===n?a.setAttribute("aria-current","true"):a.removeAttribute("aria-current"));const d=$("nav div"),a=tabs[n];d.scrollLeft=a.offsetLeft-(d.clientWidth-a.offsetWidth)/2};
addEventListener("scroll",see,{passive:true});see();
addEventListener("keydown",(e)=>{if(e.metaKey||e.ctrlKey||e.altKey||box.open)return;if(/^[0-9]$/.test(e.key))go(e.key);else if(e.key==="n")go(Math.min(9,at+1));else if(e.key==="p")go(Math.max(0,at-1))});
document.addEventListener("visibilitychange",()=>{document.title=document.hidden?"afk · still running":"afk"});
