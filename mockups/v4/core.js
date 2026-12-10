/* Mockup v4: model helpers, history, shell (title bar, banner, status bar), tray, review panel. */
'use strict';
let S=initialState();
const H={undo:[],redo:[]};
const esc=t=>String(t??'').replace(/&/g,'&amp;').replace(/"/g,'&quot;').replace(/</g,'&lt;');
const clone=o=>JSON.parse(JSON.stringify(o));
const newId=p=>p+Math.random().toString(36).slice(2,7);
const tip=t=>`title="${esc(t)}"`;

/* ---------- slots and types ---------- */
const typeOf=slot=>S.slots[slot]?.type;
const TT=slot=>TYPES[typeOf(slot)];
const knownSlotsOfType=type=>Object.keys(S.slots).filter(k=>S.slots[k].type===type);
function slotName(slot){const s=S.slots[slot];if(!s)return slot;const n=S.dset[slot]?.name;if(n)return n;
  return TYPES[s.type].name+(knownSlotsOfType(s.type).length>=2?' '+s.n:'')}
function slotTech(slot){const s=S.slots[slot];return TYPES[s.type].name+' '+s.n}
const hasGlobals=slot=>Object.keys(S.dset[slot]?.glob||{}).length>0;
const isPad=slot=>TT(slot)?.kind==='controller';
const kindOfType=type=>TYPES[type].kind;

/* ---------- presets and profiles ---------- */
const BUILTIN={none:{id:'none',name:'No preset',map:{},locked:true},nxg:{id:'nxg',name:'No preset (except Global buttons)',map:{},locked:true}};
const prof=()=>S.profiles[S.profile];
function presetObj(type,pid){if(BUILTIN[pid])return BUILTIN[pid];return S.presets[type]?.[pid]||null}
function rawEntry(p,slot){return p.use[slot]}
function entryInfo(slot,p=prof()){
  const raw=rawEntry(p,slot);let pid=raw||'none',missing=false;
  if(raw&&raw!=='nxg'&&!S.presets[typeOf(slot)]?.[raw]){missing=true;pid=hasGlobals(slot)?'nxg':'none'}
  if(pid==='nxg'&&!hasGlobals(slot))pid='none';
  return {pid,missing,raw}
}
function effPid(slot){if(S.temp[slot]&&presetObj(typeOf(slot),S.temp[slot]))return S.temp[slot];return entryInfo(slot).pid}
function presetList(type,slot){
  const l=Object.values(S.presets[type]||{});
  const b=[BUILTIN.none];if(!slot||hasGlobals(slot))b.push(BUILTIN.nxg);
  return [...b,...l.sort((a,c)=>a.name.localeCompare(c.name))]}
function profList(){const l=Object.values(S.profiles);if(S.psort==='alpha'||S.broken.settings)return l.sort((a,b)=>a.name.localeCompare(b.name));
  const o=S.porder.map(id=>S.profiles[id]).filter(Boolean);for(const p of l.sort((a,b)=>a.name.localeCompare(b.name)))if(!o.includes(p))o.push(p);return o}
function presetUsers(type,pid){const r=[];for(const p of profList())for(const slot in p.use)if(p.use[slot]===pid&&typeOf(slot)===type)r.push({p,slot});return r}
function usersLabel(us){return us.map(u=>u.p.name+(presetUsersSameProfile(us,u.p)>1||knownSlotsOfType(typeOf(u.slot)).length>1?' ('+slotName(u.slot)+')':''))}
function presetUsersSameProfile(us,p){return us.filter(u=>u.p===p).length}
function limitNames(names,max=2){if(names.length<=max)return esc(names.join(', '));
  return esc(names.slice(0,max).join(', '))+` <span class="more" ${tip(names.slice(max).join(', '))}>+${names.length-max}</span>`}
function uniqueName(names,base,suffix){const low=names.map(n=>n.toLowerCase());
  const mk=i=>{let s;if(suffix){s=i===1?`${base} (${suffix})`:`${base} (${suffix} ${i})`}else s=i===1?base:`${base} ${i}`;return s};
  for(let i=1;;i++){const n=mk(i);if(!low.includes(n.toLowerCase()))return n}}
function nameTaken(kind,name,exceptId,type){const n=name.trim().toLowerCase();if(!n)return 'A name can’t be empty.';if(name.trim().length>64)return 'At most 64 characters.';
  if(['no preset','no preset (except global buttons)'].includes(n))return '“'+name.trim()+'” is reserved.';
  const pool=kind==='profile'?Object.values(S.profiles):kind==='macro'?Object.values(S.macros):Object.values(S.presets[type]||{});
  const hit=pool.find(x=>x.id!==exceptId&&x.name.toLowerCase()===n);return hit?`“${hit.name}” is already used by another ${kind}${kind==='preset'?' of this type':''}.`:null}

function nameWarn(kind,item,type){const n=item.name.trim();if(!n)return 'Empty name: shown as “Unnamed '+kind+'”. Rename it.';if(n.length>64)return 'Longer than 64 characters. Rename it.';
  const pool=kind==='profile'?Object.values(S.profiles):kind==='macro'?Object.values(S.macros):Object.values(S.presets[type]||{});
  return pool.some(x=>x.id!==item.id&&x.name.trim().toLowerCase()===n.toLowerCase())?'Another '+kind+' has the same name (edited by hand). Rename one of them.':null}
const nameMark=(kind,item,type)=>{const w=nameWarn(kind,item,type);return w?`<span class="unsafe-tag" ${tip(w)}>name</span>`:''};
/* ---------- inputs ---------- */
function inputsOf(type){
  if(type==='naga')return [...NAGA_TOP,...SIDE_KEYS.map((k,i)=>({id:'s'+(i+1),name:'Side '+(i+1),def:'Key '+k,role:'KEY_'+(i+1),panel:12})),
    ...Array.from({length:7},(_,i)=>({id:'p7_'+(i+1),name:'Side '+(i+1),def:'Key '+(i+1),role:'KEY_'+(i+1),panel:7})),{id:'p2_1',name:'Side 1',def:'nothing',panel:2,ro:1},{id:'p2_2',name:'Side 2',def:'nothing',panel:2,ro:1}];
  if(type==='xbox')return XBOX;
  if(type==='ds')return GPAD;
  if(type==='g910')return KEYS.map(kk=>({id:kk.code,name:kk.g?kk.label:'Key '+kk.label,def:kk.g?(kk.nothing?'nothing':'F'+kk.label.slice(1)):(kk.label),role:kk.g?null:EVDEV(kk.code),g:kk.g,nothing:kk.nothing}));
  if(type==='lmouse')return GMOUSE;
  if(type==='mmo')return [...GMOUSE,...MMO_EXTRA];
  if(type==='lkbd')return [...KEYS.filter(kk=>!kk.g).map(kk=>({id:kk.code,name:'Key '+kk.label,def:kk.label,role:EVDEV(kk.code)})),...LKBD_EXTRA];
  return [];
}
const INPUT_CACHE={};
function inp(type,id){const c=INPUT_CACHE[type]||(INPUT_CACHE[type]=Object.fromEntries(inputsOf(type).map(x=>[x.id,x])));return c[id]}
function inputName(type,id){const x=inp(type,id);if(!x)return id;if(type==='naga'&&x.panel)return x.name+(x.panel===7?' (7-button panel)':x.panel===2?' (2-button panel)':'');return x.name}
function shortName(type,id){const x=inp(type,id);return x?x.name:id}
function defOf(type,id){const x=inp(type,id);return x?x.def:id}
const defNothing=(type,id)=>defOf(type,id)==='nothing';
const isWheelInput=(type,id)=>!!inp(type,id)?.wheel;
const isTrigger=(type,id)=>!!inp(type,id)?.trigger;
const isChanged=e=>!!e&&(e.a.t!=='default'||e.b!=='normal');

/* ---------- mapping resolution in a context ---------- */
// C = {kind:'slot', slot, type, pid}  or  {kind:'preset', type, pid}
function ctxSlot(slot){return {kind:'slot',slot,type:typeOf(slot),pid:effPid(slot)}}
function ctxPreset(type,pid){return {kind:'preset',type,pid}}
function curCtx(){return S.tab==='presets'?ctxPreset(S.ptype,S.ppid):ctxSlot(S.slot)}
function isQuick(type,id){const q=S.set.quick;return q&&q.kind==='button'&&q.type===type&&q.input===id}
function resolve(C,id){
  const pr=presetObj(C.type,C.pid);const pe=pr?.map?.[id];
  const ro=!!(pr?.locked||S.broken['preset:'+C.type+':'+C.pid]||inp(C.type,id)?.ro);
  if(isQuick(C.type,id))return {e:null,src:'qr',replaced:C.kind==='slot'&&C.pid!=='none'?(S.dset[C.slot]?.glob?.[id]||pe):pe,ro:true};
  if(C.kind==='slot'){
    const g=S.dset[C.slot]?.glob?.[id];
    if(g&&C.pid!=='none')return {e:g,src:'global',replaced:pe,ro:!!S.broken['dset:'+C.slot]};
    if(g&&C.pid==='none')return {e:null,src:'default',inactiveGlobal:g,ro:true};
  }
  if(C.pid==='none'||C.pid==='nxg')return {e:null,src:'default',ro:true};
  return {e:pe||null,src:pe?'preset':'default',ro};
}
const entryOrDefault=r=>r.e||{a:{t:'default'},b:'normal',iv:iv0(),_def:true};
function markCls(C,id){const r=resolve(C,id);if(r.src==='qr')return 'qr';if(r.src==='global')return 'glob';if(r.e?.a.t==='disabled')return 'dis';if(isChanged(r.e))return 'mapped';return ''}
function changedIds(C){const ids=new Set();const pr=presetObj(C.type,C.pid);
  if(C.pid!=='none'&&C.pid!=='nxg')for(const id in pr?.map||{})if(isChanged(pr.map[id]))ids.add(id);
  if(C.kind==='slot'&&C.pid!=='none')for(const id in S.dset[C.slot]?.glob||{})ids.add(id);
  if(S.set.quick?.kind==='button'&&S.set.quick.type===C.type)ids.add(S.set.quick.input);
  return [...ids]}

/* ---------- labels ---------- */
function stageLabel(slot,v){return v==='own'?'Mouse’s own DPI':'stage '+v}
function profActLabel(type,v){if(!v)return '?';
  const pn=id=>S.profiles[id]?.name||'(missing profile)';const prn=id=>presetObj(type,id)?.name||'(missing preset)';
  if(v.scope==='profile'){if(v.mode==='next')return 'Next profile';if(v.mode==='prev')return 'Previous profile';if(v.mode==='fixed')return 'Profile: '+pn(v.target);return 'Cycle profiles ('+v.list.length+')'}
  if(v.mode==='fixed')return 'Preset: '+prn(v.target);return 'Cycle presets ('+v.list.length+')'}
function dpiLabel(v){if(v==='next')return 'Next DPI stage';if(v==='prev')return 'Previous DPI stage';if(String(v).startsWith('set:'))return 'DPI stage '+v.slice(4);if(String(v).startsWith('hold:'))return 'Hold for DPI stage '+v.slice(5);return v}
function actLabel(C,id,e){
  e=e||entryOrDefault(resolve(C,id));const a=e.a;
  switch(a.t){
    case 'default':return defNothing(C.type,id)?(isPad(C.slot||'')&&C.kind==='slot'?'Nothing on the virtual pad':'Nothing'):defOf(C.type,id);
    case 'key':return a.v||'(no key yet)';
    case 'mouse':return a.v;case 'pad':return 'Pad '+a.v;
    case 'macro':return '▶ '+(S.macros[a.v]?.name||'(missing macro)');
    case 'dpi':return dpiLabel(a.v);case 'profile':return profActLabel(C.type,a.v);
    case 'disabled':return 'Disabled';
  }}
function behBadge(e){if(!e||e.b==='normal')return '';const iv=e.iv||iv0();
  const ivs=iv.mode==='fixed'?iv.ms+' ms':iv.min+'–'+iv.max+' ms';
  return `<span class="badge">${{toggle:'Toggle',turbo:'↻ '+ivs,tturbo:'⟳ '+ivs}[e.b]}</span>`}
function targetMissing(C,e){if(!e)return false;const a=e.a;
  if(a.t==='macro')return !S.macros[a.v]||!!S.broken['macro:'+a.v];
  if(a.t==='profile'){const v=a.v;if(v.mode==='fixed')return v.scope==='profile'?!S.profiles[v.target]:!presetObj(C.type,v.target);}
  return false}

/* ---------- controllers: player positions ---------- */
function virtualPads(){
  if(S.paused)return [];
  const out=[];const pads=Object.keys(S.slots).filter(k=>isPad(k)&&!TYPES[typeOf(k)].unsupported).sort((a,b)=>S.slots[a].n-S.slots[b].n);
  const typeNeeds=t=>pads.some(k=>typeOf(k)===t&&(S.slots[k].connected||S.slots[k].keptPad)&&effPid(k)!=='none'&&!(effPid(k)==='nxg'&&!hasGlobals(k)));
  for(const k of pads){const s=S.slots[k];if(!(s.connected||s.keptPad))continue;if(typeNeeds(typeOf(k))||s.keptPad)out.push(k)}
  if(!out.length&&usesControllerOutput()){const firstReal=pads.find(k=>S.slots[k].connected);if(firstReal)out.push(firstReal);else out.push('__none')}
  return out}
function usesControllerOutput(){for(const slot in S.slots){if(isPad(slot))continue;const C=ctxSlot(slot);for(const id of changedIds(C)){const r=resolve(C,id);if(r.e?.a.t==='pad')return true;
  if(r.e?.a.t==='macro'&&S.macros[r.e.a.v]?.steps.some(st=>['ptap','pd','pu'].includes(st.t)))return true}}return false}
function controller1Label(){const v=virtualPads();
  if(!v.length){const real=Object.keys(S.slots).find(k=>isPad(k)&&S.slots[k].connected&&!TYPES[typeOf(k)].unsupported);return real?`Controller 1 (${slotName(real)})`:'Controller 1 (no controller connected)'}
  if(v[0]==='__none')return 'Controller 1 (no controller connected)';return `Controller 1 (${slotName(v[0])})`}
function controller1Slot(){const v=virtualPads();if(v.length&&v[0]!=='__none')return v[0];return Object.keys(S.slots).find(k=>isPad(k)&&S.slots[k].connected&&!TYPES[typeOf(k)].unsupported)||null}
function playerOf(slot){const v=virtualPads();const i=v.indexOf(slot);return i<0?null:i+1}

/* ---------- device status ---------- */
function grabs(slot){const C=ctxSlot(slot);if(C.pid==='none')return false;if(isPad(slot))return true;
  if(TT(slot).unlockGroup&&C.pid!=='nxg')return true;return changedIds(C).some(id=>!isQuick(C.type,id))}
function status(slot){
  const s=S.slots[slot],t=TYPES[s.type];
  if(t.unsupported)return {cls:'unsup',text:'Not supported yet',tip:'This controller doesn’t send standard gamepad buttons. Support for it comes after v1.'};
  if(!serviceUsable()&&s.connected)return {cls:'native',text:'Native',tip:'The service isn’t running: every device behaves as without the app.'};
  if(!s.connected)return {cls:'off',text:'Not connected',tip:s.keptPad?'Games still see its controller: its virtual pad is kept until you release it, pause remapping or log out.':'This slot keeps its settings and profile entries until the device comes back.'};
  if(S.paused)return {cls:'paused',text:'Paused',tip:'Remapping is paused: every device behaves as without the app.'};
  if(S.svc==='access'&&slot==='g910/1')return {cls:'error',text:'Error',tip:'The service has no access to this device’s nodes. Fix device access installs the access rule (one password prompt).',fix:true};
  if(S.err[slot])return {cls:'error',text:'Error',tip:S.err[slot]};
  if(S.broken['dset:'+slot]&&!S.lastGood['dset:'+slot])return {cls:'error',text:'Error',tip:'Its device settings file can’t be read, so it behaves natively.'};
  if(S.waiting[slot])return {cls:'waiting',text:'Waiting for you to release '+S.waiting[slot],tip:'The new mappings start once '+S.waiting[slot]+' is released, so no key stays stuck.'};
  const virt=isPad(slot)&&virtualPads().includes(slot);
  if(grabs(slot)||virt||(t.dpi&&effPid(slot)!=='none'&&presetObj(s.type,effPid(slot))?.startDpi))return {cls:'remapped',text:'Remapped',tip:isPad(slot)&&effPid(slot)==='none'?'Passed through its virtual pad so player order holds (another pad of this type is remapped, or it is Controller 1).':'The app grabs this device or changes its state.'};
  return {cls:'native',text:'Native',tip:'The app doesn’t interfere with this device (it still reads it for the emergency stop and press to find).'};
}
function markers(slot,full){
  const out=[];const s=S.slots[slot];const t=TYPES[s.type];if(t.unsupported)return out;
  const e=entryInfo(slot);
  if(S.temp[slot]){const tp=presetObj(s.type,S.temp[slot]);out.push(`<span class="mkr blue" ${tip('A button switched this device’s preset for this session. Selecting a profile ends it.')}>Temporary: ${esc(tp.name)}${full?` (the profile uses ${esc(presetObj(s.type,e.pid)?.name||'No preset')})`:''}</span>`)}
  if(e.missing)out.push(`<span class="mkr red" ${tip('The profile names a preset that no longer exists (its file was deleted by hand). The device is on '+(e.pid==='nxg'?'No preset (except Global buttons)':'No preset')+'. Pick a preset in the Preset menu to replace the entry.')}>Preset missing</span>`);
  for(const key in S.lastGood){const [kind,a,b]=key.split(':');
    if(kind==='preset'&&a===s.type&&b===effPid(slot))out.push(`<span class="mkr amber" ${tip(S.lastGood[key])}>Using the last good version of “${esc(presetObj(a,b)?.name)}”</span>`);
    if(kind==='dset'&&a===slot)out.push(`<span class="mkr amber" ${tip(S.lastGood[key])}>Using the last good version of its device settings</span>`)}
  if(isPad(slot)&&s.connected&&virtualPads().includes(slot)&&S.helper!=='ok')out.push(`<span class="mkr amber" ${tip('Without the controller helper, games also see the real controller (a silent “ghost”) next to the remapped one.')}>${ICON.ghost} Ghost pad visible</span>`);
  if(full&&isPad(slot)){const p=playerOf(slot);if(p)out.push(`<span class="mkr" ${tip('Games number controllers in the order their virtual pads were created.')}>Player ${p}</span>`)}
  return out}

/* ---------- usage scans ---------- */
function forEachMapping(fn){
  for(const type in S.presets)for(const pid in S.presets[type]){const p=S.presets[type][pid];for(const id in p.map)fn({type,pid,id,e:p.map[id],where:'preset'})}
  for(const slot in S.dset)for(const id in S.dset[slot].glob||{})fn({type:typeOf(slot),slot,id,e:S.dset[slot].glob[id],where:'global'})}
function macroUsers(mid){const r=[];forEachMapping(m=>{if(m.e.a.t==='macro'&&m.e.a.v===mid)r.push(m)});return r}
function userLabel(u){return u.where==='global'?`${shortName(u.type,u.id)} · ${slotName(u.slot)} (Global button)`:`${shortName(u.type,u.id)} · ${presetObj(u.type,u.pid).name}`}
function presetUsage(type,pid){
  const profiles=presetUsers(type,pid);const buttons=[],cycles=[];
  forEachMapping(m=>{if(m.type!==type||m.e.a.t!=='profile'||m.e.a.v.scope!=='device')return;const v=m.e.a.v;
    if(v.mode==='fixed'&&v.target===pid)buttons.push(m);if(v.mode==='cycle'&&v.list.includes(pid))cycles.push(m)});
  return {profiles,buttons,cycles}}
function profileUsage(id){const buttons=[],cycles=[];forEachMapping(m=>{if(m.e.a.t!=='profile'||m.e.a.v.scope!=='profile')return;const v=m.e.a.v;
  if(v.mode==='fixed'&&v.target===id)buttons.push(m);if(v.mode==='cycle'&&v.list.includes(id))cycles.push(m)});return {buttons,cycles}}

/* ---------- history (kept by the service) ---------- */
const CONFIG_KEYS=['presets','profiles','macros','dset','set','porder','psort','slots'];
const snap=()=>JSON.stringify(Object.fromEntries(CONFIG_KEYS.map(k=>[k,S[k]])));
function change(label,focus,fn){
  const before=snap();const r=fn();if(r===false)return false;
  H.undo.push({label,focus:focus||null,before});if(H.undo.length>100)H.undo.shift();H.redo=[];
  return true}
function restoreSnap(sn){Object.assign(S,JSON.parse(sn))}
function undo(){const h=H.undo.pop();if(!h)return;const now=snap();restoreSnap(h.before);H.redo.push({...h,before:now});
  if(S.tab==='macros')S.draft=null;showToast(`Undone: ${h.label}`,{focus:h.focus,redo:true})}
function redo(){const h=H.redo.pop();if(!h)return;const now=snap();restoreSnap(h.before);H.undo.push({...h,before:now});
  if(S.tab==='macros')S.draft=null;showToast(`Redone: ${h.label}`,{focus:h.focus})}
function goFocus(f){if(!f)return;if(f.tab==='devices'){S.tab='devices';S.slot=f.slot;S.view='buttons';S.sel=f.sel||null;if(f.panel)S.state[f.slot].panel=f.panel}
  else if(f.tab==='presets'){S.tab='presets';S.ptype=f.type;S.ppid=f.pid;S.sel=f.sel||null}
  else if(f.tab==='profiles'){S.tab='profiles';S.pid=f.pid}
  else if(f.tab==='macros'){S.tab='macros';S.draft=null;S.mid=f.mid}
  else if(f.tab==='settings'){S.tab='settings';S.anchor=f.anchor||null}}

/* ---------- toast ---------- */
let toastTimer;
function showToast(msg,opt={}){S.toast={msg,...opt};clearTimeout(toastTimer);toastTimer=setTimeout(()=>{S.toast=null;app.querySelector('.toast')?.remove()},opt.long?7000:4500);render()}
function rToast(){const t=S.toast;if(!t)return '';
  return `<div class="toast"><span class="tmsg ${t.focus?'clk':''}" ${t.focus?'data-act="toastgo" title="Show the changed item"':''}>${t.msg}</span>
    ${t.undo?'<button class="link" data-act="undo">Undo</button>':''}${t.redo?'<button class="link" data-act="redo">Redo</button>':''}</div>`}

/* ---------- theme ---------- */
const mq=window.matchMedia?matchMedia('(prefers-color-scheme: light)'):null;
const effTheme=()=>S.theme==='system'?(mq&&mq.matches?'light':'dark'):S.theme;
if(mq&&mq.addEventListener)mq.addEventListener('change',()=>render());

/* ---------- shell ---------- */
const app=document.getElementById('app');
const HATCH='<svg width="0" height="0" style="position:absolute" aria-hidden="true"><defs><pattern id="hatch" width="7" height="7" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="7" height="7" style="fill:var(--dis-fill)"/><rect width="2" height="7" style="fill:var(--hatch)"/></pattern></defs></svg>';
/* keep scroll positions across re-renders (the real app updates models in place, ADR 0011) */
const SCROLLERS='.scroll,.ed-scroll,.sett,.steps,.xlist,.plist,.slist,.pscroll,.tlog,.mscroll,.kl,.stage';
function saveScroll(){const m={};app.querySelectorAll(SCROLLERS).forEach((el,i)=>{if(el.scrollTop||el.scrollLeft)m[scrollKey(el,i)]=[el.scrollTop,el.scrollLeft]});return m}
function restoreScroll(m){app.querySelectorAll(SCROLLERS).forEach((el,i)=>{const v=m[scrollKey(el,i)];if(v){el.scrollTop=v[0];el.scrollLeft=v[1]}})}
const scrollKey=(el,i)=>S.tab+'|'+el.className+'|'+i;
function serviceUsable(){return S.svc==='ok'||S.svc==='access'}
function render(){
  if(S.tab==='macros'&&!S.draft)openMacro(S.macros[S.mid]?S.mid:Object.keys(S.macros)[0]);
  const th=effTheme();app.dataset.theme=th;document.body.classList.toggle('light',th==='light');
  const blocked=!serviceUsable();
  let mainCls='main',inner='';
  if(S.tab==='devices'){const wide=S.view!=='buttons';mainCls+=wide?' wide':'';inner=rDevSide()+(S.view==='buttons'?rCenter()+rEditor():rCenter())}
  else if(S.tab==='presets'){inner=rPresetSide()+rPresetCenter()+rEditor()}
  else {mainCls+=' full';inner=S.tab==='macros'?rMacroSide()+rMacroPage():S.tab==='profiles'?rProfileSide()+rProfilesPage():rSettingsSide()+rSettings()}
  const keep=saveScroll();
  app.innerHTML=HATCH+rTop()+rBanner()+`<div class="${mainCls} ${blocked?'blocked':''}">${inner}</div>`+rStatus()+rDialog()+rToast();
  restoreScroll(keep);
  document.getElementById('tray').innerHTML=rTray();
  document.getElementById('review').innerHTML=rReview();
  if(S.anchor){const a=S.anchor;S.anchor=null;requestAnimationFrame(()=>document.getElementById('set-'+a)?.scrollIntoView({block:'start'}))}
}
function rTop(){
  const tabs=[['devices','Devices'],['macros','Macros'],['presets','Presets'],['profiles','Profiles'],['settings','Settings']];
  const errTab=k=>(k==='devices'&&Object.keys(S.broken).some(x=>x.startsWith('dset:')))||(k==='presets'&&Object.keys(S.broken).some(x=>x.startsWith('preset:')))||(k==='profiles'&&Object.keys(S.broken).some(x=>x.startsWith('profile:')))||(k==='macros'&&Object.keys(S.broken).some(x=>x.startsWith('macro:')))||(k==='settings'&&S.broken.settings);
  const last=H.undo[H.undo.length-1],nxt=H.redo[H.redo.length-1];
  return `<div class="top">
    <div class="brand">${ICON.logo}<span>Input Configurator</span></div>
    <div class="tabs">${tabs.map(([k,l])=>`<button class="${S.tab===k?'on':''}" data-act="tab" data-v="${k}">${l}${k==='macros'&&dirty()?'<span class="dirty"></span>':errTab(k)?'<span class="errdot" title="A file can’t be read"></span>':''}</button>`).join('')}</div>
    <div class="spacer"></div>
    <div class="dd">${S.menu==='profile'?rProfileMenu():''}<button class="profile-btn" data-act="menu" data-v="profile" ${tip('Active profile. The Devices tab shows and edits it.')}><span class="lbl">Profile</span><b>${esc(prof().name)}</b><span style="color:var(--faint)">▾</span></button></div>
    <div class="switch ${S.paused?'':'on'}" data-act="pause" ${tip(S.paused?'Remapping is paused: every device behaves as without the app. Click to resume.':'Pause remapping: every device goes back to how it is without the app, until you resume.')}><div class="track"></div>${S.paused?'Paused':'Remapping'}</div>
    <div class="dd ugroup">${S.menu==='hist'?rHistMenu():''}<button class="ghost" data-act="undo" ${last?'':'disabled'} ${tip(last?'Undo: '+last.label+' (Ctrl+Z)':'Nothing to undo')}>↶</button><button class="ghost" data-act="redo" ${nxt?'':'disabled'} ${tip(nxt?'Redo: '+nxt.label+' (Ctrl+Shift+Z)':'Nothing to redo')}>↷</button><button class="ghost" data-act="menu" data-v="hist" ${tip('History of changes')}>▾</button></div>
    <div class="theme" ${tip('Theme')}>${[['system','sys','Follow the system'],['light','sun','Light'],['dark','moon','Dark']].map(([k,i,t])=>`<button class="${S.theme===k?'on':''}" data-act="theme" data-v="${k}" ${tip(t)}>${ICON[i]}</button>`).join('')}</div>
  </div>`}
function rHistMenu(){
  const rows=[...H.redo.map(h=>({h,undone:true})),...H.undo.slice().reverse().map(h=>({h,undone:false}))];
  return `<div class="menu" style="width:330px"><div class="mh">History · last 100 changes, kept until the service restarts</div>
    <div class="mscroll">${rows.length?rows.map(({h,undone})=>`<div class="mi" style="${undone?'opacity:.5':''}" data-act="histgo" data-v="${esc(JSON.stringify(h.focus||null))}"><span class="check">${undone?'↷':'•'}</span><span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(h.label)}</span><span class="sub2">${undone?'undone':''}</span></div>`).join(''):'<div class="mnote">No changes yet in this session.</div>'}</div>
    <div class="mnote">Macro drafts keep their own Undo / Redo. Imports and restores are undone with backups (Settings → Backups).</div></div>`}
function rProfileMenu(){const q=S.filters.pmenu.toLowerCase();
  return `<div class="menu" style="width:280px"><input class="mfilter" placeholder="Find a profile…" data-filter="pmenu" value="${esc(S.filters.pmenu)}">
    <div class="mscroll">${profList().map(p=>`<div class="mi" data-act="profile" data-v="${p.id}" data-name="${esc(p.name.toLowerCase())}" style="${p.name.toLowerCase().includes(q)?'':'display:none'}"><span class="check">${p.id===S.profile?'✓':''}</span>${esc(p.name)}${S.broken['profile:'+p.id]?`<span class="sub2 wmk">${ICON.warn}</span>`:''}</div>`).join('')}</div>
    ${S.paused?'<div class="mnote">Remapping is paused: the profile you pick applies when you resume.</div>':''}
    <div class="sep"></div><div class="mi" data-act="tab" data-v="profiles"><span class="check">⚙</span>Manage profiles…</div></div>`}
function rBanner(){
  const b={
    stopped:['The remapping service isn’t running.','Your devices behave as without the app, and nothing you change here applies until it runs.',`<button class="btn pri" data-act="svcstart">Start</button><button class="btn" data-act="dlg" data-v="details">Show details</button>`],
    crashed:['The remapping service stopped after an error and couldn’t restart.','It was restarted 3 times in 5 minutes. Your devices behave as without the app.',`<button class="btn pri" data-act="svcstart">Start</button><button class="btn" data-act="dlg" data-v="details">Show details</button>`],
    version:['The service runs another version (0.3.1); this window is 0.4.0.','An update didn’t finish. Nothing here applies until both run the same version.',`<button class="btn pri" data-act="svcstart">Finish update</button><button class="btn" data-act="dlg" data-v="details">Show details</button>`],
    access:['The app can’t access some devices: Logitech G910.','Device access needs a system rule, installed once with your password.',`<button class="btn pri" data-act="fixaccess">Fix device access</button><button class="btn" data-act="dlg" data-v="details">Show details</button>`],
  }[S.svc];
  if(!b)return '<div></div>';
  return `<div class="banner ${S.svc==='access'?'warn':''}"><span class="bi">${ICON.warnL}</span><div class="bt"><b>${b[0]}</b><span>${b[1]}</span></div><div class="spacer"></div>${b[2]}</div>`}
function rStatus(){
  const q=S.set.quick;const qs=!q?'<span>Quick record: not set</span>':q.kind==='button'?`<span>Quick record: <span class="kc">${q.input}</span> on ${TYPES[q.type].name}</span>`:`<span>Quick record: ${keycaps(q.v)}</span>`;
  const svc=S.svc==='ok'||S.svc==='access'?(S.paused?'<span class="pz">❚❚ Paused</span>':'<span class="ok">●</span> Service running'):'<span class="bad">●</span> Service not usable';
  return `<div class="status"><span>${svc}</span><span>Profile: ${esc(prof().name)}</span>${S.recording?`<span style="color:var(--rec)">● Recording a macro${S.recording==='quick'?' (quick record)':''}</span>`:''}<div class="spacer"></div>
    ${qs}<span>Emergency stop: hold <span class="kc">Ctrl</span>+<span class="kc">Alt</span>+<span class="kc">⌫</span> 2 s</span></div>`}
function keycaps(v){if(!v)return '';return String(v).split('+').map(p=>`<span class="kc">${esc(p)}</span>`).join('<span class="plus"> + </span>')}

/* ---------- tray (drawn by the service, shown below the window) ---------- */
function trayState(){if(Object.keys(S.broken).length||S.svc==='access')return 'error';if(S.recording)return 'recording';if(S.paused)return 'paused';return 'normal'}
function trayIcon(st){const base='<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#cfd6e4" stroke-width="1.8"><rect x="3" y="3" width="8" height="8" rx="2"/><rect x="13" y="13" width="8" height="8" rx="2"/><path d="M15 7h4M9 17H5"/></svg>';
  const badge={normal:'',paused:'<span style="position:absolute;right:2px;bottom:2px;width:12px;height:12px;border-radius:3px;background:#5b9dff;color:#fff;font-size:8px;display:grid;place-items:center">❚❚</span>',
    recording:'<span style="position:absolute;right:3px;bottom:3px;width:10px;height:10px;border-radius:50%;background:#ff5d5d;animation:blink 1s infinite"></span>',
    error:'<span style="position:absolute;right:1px;bottom:1px;color:#f2b04a">'+ICON.warn+'</span>'}[st];return base+badge}
function rTray(){
  if(S.svc!=='ok'&&S.svc!=='access')return `<div class="mi h">The tray icon is gone: the service isn’t running.</div>`;
  if(!S.set.tray)return `<div class="mi h">Tray icon hidden (Settings). Remapping ${S.set.closeKeeps?'keeps running when the window closes, with nothing visible.':'stops when the window closes.'}</div>`;
  const st=trayState();const all=profList();let shown=all.slice(0,7);if(!shown.includes(prof()))shown=[...shown.slice(0,6),prof()];
  const recItem=S.recording==='gui'?`<div class="mi dis" ${tip('The app is recording a macro')}><span class="check">■</span>Stop recording</div>`
    :S.recording==='quick'?`<div class="mi" data-tray="rec"><span class="check" style="color:#ff5d5d">■</span>Stop recording</div>`
    :S.paused?`<div class="mi dis" ${tip('Remapping is paused')}><span class="check">●</span>Record macro</div>`
    :`<div class="mi" data-tray="rec"><span class="check" style="color:#ff5d5d">●</span>Record macro<span class="sc">${S.set.quick?(S.set.quick.kind==='button'?S.set.quick.input:S.set.quick.v):''}</span></div>`;
  const tt={normal:`Input Configurator · ${prof().name}`,paused:`Paused · ${prof().name}`,recording:`Recording a macro · ${prof().name}`,error:`A file can’t be read · ${prof().name}`}[st];
  return `<div style="display:flex;gap:10px;align-items:center;margin-bottom:8px"><div class="ticon on"><div class="tb">${trayIcon(st)}</div></div><div class="ttip" style="margin:0">${esc(tt)}</div></div>
   <div class="tray">${shown.map(p=>`<div class="mi" data-tray="p:${p.id}"><span class="check">${p.id===S.profile?'●':''}</span>${esc(p.name)}</div>`).join('')}
   ${all.length>shown.length?`<div class="mi" data-tray="more"><span class="check"></span>More profiles…</div>`:''}
   <div class="sep"></div><div class="mi" data-tray="pause"><span class="check">${S.paused?'▶':'❚❚'}</span>${S.paused?'Resume remapping':'Pause remapping'}</div>
   ${recItem}<div class="sep"></div><div class="mi" data-tray="open"><span class="check"></span>Open Input Configurator</div><div class="mi" data-tray="quit"><span class="check"></span>Quit</div></div>
   <div class="trayicons">${['normal','paused','recording','error'].map(k=>`<div class="ticon ${k===st?'on':''}"><div class="tb">${trayIcon(k)}</div>${k}</div>`).join('')}</div>`}
