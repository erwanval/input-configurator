/* Mockup v4: actions and events. */
'use strict';
CONFIG_KEYS.push('broken','lastGood');

/* ---------- mapping edits ---------- */
function focusOf(C,id){return C.kind==='slot'?{tab:'devices',slot:C.slot,sel:id,panel:inp(C.type,id)?.panel}:{tab:'presets',type:C.type,pid:C.pid,sel:id}}
const isMain=(type,id)=>type==='naga'?!!inp(type,id)?.main:['lmouse','mmo'].includes(type)&&GMOUSE.some(x=>x.id===id);
const mainGrabbed=slot=>changedIds(ctxSlot(slot)).some(id=>isMain(typeOf(slot),id)&&!isQuick(typeOf(slot),id));
function labelFor(C,id,lab){return typeof lab==='function'?lab():lab||`${inputName(C.type,id)} → ${actLabel(C,id)}`}
function editMapping(mut,lab){
  const C=curCtx(),id=S.sel,r=resolve(C,id);if(r.ro&&r.src!=='global')return;
  if(r.src==='global'){const before=C.kind==='slot'&&TT(C.slot).kind==='mouse'?mainGrabbed(C.slot):true;
    change(labelFor(C,id,()=>`${inputName(C.type,id)} → ${actLabel(C,id)} (Global button)`),focusOf(C,id),()=>{const g=S.dset[C.slot].glob;const e=clone(g[id]);mut(e);g[id]=e});
    afterEdit(C,before,lab,id);return}
  const pr=presetObj(C.type,C.pid);if(!pr||pr.locked)return;
  const users=presetUsers(C.type,pr.id);let variant=null,copyName;
  if(!S.sharedOk[C.type+':'+pr.id]){
    if(C.kind==='slot'&&S.temp[C.slot]===pr.id&&users.length>=1){variant='temp';copyName=uniqueName(Object.values(S.presets[C.type]).map(p=>p.name),pr.name,'copy')}
    else if(C.kind==='slot'&&users.length>1){const allHere=users.every(u=>u.p.id===S.profile);variant=allHere?'twoslots':'devices';
      copyName=uniqueName(Object.values(S.presets[C.type]).map(p=>p.name),pr.name,allHere?slotName(C.slot):prof().name)}
    else if(C.kind==='preset'&&users.length>1){variant='presets';copyName=uniqueName(Object.values(S.presets[C.type]).map(p=>p.name),pr.name,'copy')}}
  if(variant){S.pending={mut,lab,C,id};S.capture=null;S.dlg={type:'shared',variant,ptype:C.type,pid:pr.id,slot:C.slot,input:id,copyName};render();return}
  applyMapping(C,pr.id,id,mut,lab)}
function writeEntry(type,pid,id,mut){const m=S.presets[type][pid].map;const e=clone(m[id]||{a:{t:'default'},b:'normal',iv:iv0()});mut(e);if(!isChanged(e)&&!e.press)delete m[id];else m[id]=e}
function applyMapping(C,pid,id,mut,lab){
  const before=C.kind==='slot'&&TT(C.slot).kind==='mouse'?mainGrabbed(C.slot):true;const C2={...C,pid};
  change(labelFor(C2,id,lab),focusOf(C2,id),()=>writeEntry(C.type,pid,id,mut));afterEdit(C2,before,lab,id)}
function afterEdit(C,before,lab,id){
  if(C.kind==='slot'&&TT(C.slot).kind==='mouse'&&!before&&mainGrabbed(C.slot)&&!S.state[C.slot]?.hint){(S.state[C.slot]||(S.state[C.slot]={})).hint=true;S.hintShow=C.slot}
  const pr=presetObj(C.type,C.pid);const r=resolve(C,id);const n=C.kind==='slot'&&r.src!=='global'?presetUsers(C.type,C.pid).length:0;
  showToast(esc(labelFor(C,id,lab))+` <span class="dim">· ${r.src==='global'?'Global button':'preset “'+esc(pr?.name)+'”'+(n>1?` (${n} uses)`:'')}</span>`,{undo:true,focus:focusOf(C,id)})}
function allowedBeh(C,id,a){if(['dpi','profile','disabled'].includes(a.t)||isWheelInput(C.type,id))return ['normal'];
  if(a.t==='default'&&defNothing(C.type,id))return ['normal'];if(a.t==='macro')return ['normal','turbo','tturbo'];
  if(a.t==='mouse'&&/^Wheel/.test(a.v||''))return ['normal','turbo','tturbo'];return ['normal','toggle','turbo','tturbo']}

/* ---------- small helpers ---------- */
function selRange(list,cur,v,ev){if(ev.ctrlKey||ev.metaKey){const i=list.indexOf(v);if(i>=0)list.splice(i,1);else list.push(v);return true}
  if(ev.shiftKey&&cur!=null){return 'range'}return false}
function orderedKeys(kind){if(kind==='macros')return Object.keys(S.macros);if(kind==='profiles')return profList().map(p=>p.id);
  return knownTypes().flatMap(t=>Object.keys(S.presets[t]||{}).map(p=>t+':'+p))}
/* click: one item · Ctrl+click: add or remove one · Shift+click: the range from the last clicked item · Ctrl+Shift+click: add that range */
function multiClick(kind,v,curKey,ev){const list=S.msel[kind],A=S.pickAnchor||(S.pickAnchor={}),ctrl=ev.ctrlKey||ev.metaKey;
  const ks=orderedKeys(kind);const anchor=ks.includes(A[kind])?A[kind]:curKey;
  if(ev.shiftKey&&anchor){let a=ks.indexOf(anchor),b=ks.indexOf(v);if(a>b)[a,b]=[b,a];const r=ks.slice(a,b+1);
    S.msel[kind]=ctrl?[...new Set([...(list.length?list:[curKey].filter(Boolean)),...r])]:r;return true}
  if(ctrl){if(!list.length&&curKey)list.push(curKey);const i=list.indexOf(v);if(i>=0)list.splice(i,1);else list.push(v);A[kind]=v;return true}
  S.msel[kind]=[];A[kind]=v;return false}
function fbFor(C,id){const r=resolve(C,id);const name=shortName(C.type,id);
  if(r.src==='qr')return {name,text:'starts a quick recording'};const e=entryOrDefault(r);const a=e.a;
  if(a.t==='profile'){const v=a.v;return {name,would:true,text:v.scope==='profile'?(v.mode==='fixed'?'switch to profile '+(S.profiles[v.target]?.name||'?'):v.mode==='cycle'?'cycle profiles':v.mode==='next'?'switch to the next profile':'switch to the previous profile'):'switch this '+DEVWORD[TYPES[C.type].kind]+'’s preset'+(v.mode==='fixed'?' to '+(presetObj(C.type,v.target)?.name||'?'):' (cycle)')}}
  if(a.t==='dpi')return {name,would:true,text:dpiLabel(a.v).toLowerCase().replace('dpi','DPI')};
  let t=actLabel(C,id,e);if(a.t==='macro')t='plays “'+(S.macros[a.v]?.name||'?')+'”';
  if(e.b==='turbo'||e.b==='tturbo'){const iv=e.iv||iv0();t+=', repeating '+(iv.mode==='fixed'?(1000/iv.ms).toFixed(1).replace('.0',''):(2000/(iv.min+iv.max)).toFixed(1))+'/s'}
  if(e.b==='toggle')t+=' (toggle: on)';if(a.t==='default')t=defNothing(C.type,id)?'nothing':t;
  if(isPad(C.slot||'')&&a.t==='pad')t='pad '+a.v+' on its virtual pad';else if(a.t==='pad')t+=' on '+controller1Label();
  return {name,text:t}}
function pressFind(id){const C=ctxSlot(S.slot);if(!inp(C.type,id))return;if(C.type==='naga'&&inp('naga',id).panel)S.nagaView='side';
  S.sel=id;S.restored=null;S.fb={...fbFor(C,id),fresh:true};render();flash(id)}
function flash(id){requestAnimationFrame(()=>{document.querySelectorAll(`[data-flash="${CSS.escape(id)}"]`).forEach(el=>{el.classList.remove('flash');void el.getBoundingClientRect();el.classList.add('flash')})})}
function goTab(t,then){leaveMacros(()=>{if(S.tab==='macros'&&t!=='macros'){S.draft=null;S.ret=null;if(S.recording==='gui')S.recording=null}S.tab=t;S.menu=null;S.capture=null;S.nameErr=null;then&&then();render()})}
function backToButton(){const r=S.ret;S.draft=null;S.ret=null;if(S.recording==='gui')S.recording=null;S.tab=r.tab;if(r.tab==='devices'){S.slot=r.slot;S.view='buttons'}else{S.ptype=r.ptype;S.ppid=r.ppid}S.sel=r.sel}
function newPreset(type,name,map){const id=newId('p');S.presets[type][id]={id,name:uniqueName(Object.values(S.presets[type]).map(p=>p.name),name),map:map?clone(map):{}};return id}
function unbindWhere(pred){forEachMapping(m=>{if(!pred(m))return;if(m.where==='global')delete S.dset[m.slot].glob[m.id];else delete S.presets[m.type][m.pid].map[m.id]})}
function removeFromCycles(scope,id,type){forEachMapping(m=>{const v=m.e.a.t==='profile'&&m.e.a.v;if(v&&v.scope===scope&&v.mode==='cycle'&&(scope==='profile'||m.type===type))v.list=v.list.filter(x=>x!==id)})}
function deletePreset(type,pid){for(const p of Object.values(S.profiles))for(const slot in p.use)if(typeOf(slot)===type&&p.use[slot]===pid){if(hasGlobals(slot))p.use[slot]='nxg';else delete p.use[slot]}
  unbindWhere(m=>m.type===type&&m.e.a.t==='profile'&&m.e.a.v.scope==='device'&&m.e.a.v.mode==='fixed'&&m.e.a.v.target===pid);removeFromCycles('device',pid,type);
  for(const s in S.temp)if(typeOf(s)===type&&S.temp[s]===pid)delete S.temp[s];delete S.presets[type][pid]}
function deleteProfile(id){unbindWhere(m=>m.e.a.t==='profile'&&m.e.a.v.scope==='profile'&&m.e.a.v.mode==='fixed'&&m.e.a.v.target===id);removeFromCycles('profile',id);
  if(S.profile===id){S.profile=nextProfile(id);S.temp={}}delete S.profiles[id];S.porder=S.porder.filter(x=>x!==id);if(S.pid===id)S.pid=S.profile}
function deleteMacro(mid){unbindWhere(m=>m.e.a.t==='macro'&&m.e.a.v===mid);delete S.macros[mid]}
function selectProfile(id){if(S.broken['profile:'+id]){showToast('“'+esc(S.profiles[id].name)+'” can’t be read: fix or reset it first');return}
  S.profile=id;S.temp={};S.menu=null;showToast(`Profile: ${esc(S.profiles[id].name)}${S.paused?' <span class="dim">· applies when you resume</span>':''}`)}

/* ---------- clicks ---------- */
function paintFocus(){const st=app.querySelector('[data-stage]');if(!st)return;st.classList.toggle('focus',S.drawFocus&&hasKeys(S.slot));const t=st.querySelector('.ftag');if(t){t.classList.toggle('off',!S.drawFocus);if(!S.drawFocus)t.textContent='Click the drawing for press to find'}
  const p=app.querySelector('.ptf');if(p&&!S.drawFocus&&hasKeys(S.slot)&&!S.capture){p.classList.add('offp');p.dataset.act='stagefocus';p.innerHTML='<span class="dot"></span>Press to find is off for keys: click the drawing'}}
app.addEventListener('click',ev=>{
  const el=ev.target.closest('[data-act]');const act=el?.dataset.act,v=el?.dataset.v;
  if(S.menu&&!ev.target.closest('.menu')&&act!=='menu'){S.menu=null;if(!el||!act){render();return}}
  if(S.capture&&act!=='capture'&&!ev.target.closest('.keylist')){S.capture=null;S.capMods='';if(!el){render();return}}
  if(S.tab==='devices'&&S.view==='buttons'&&!ev.target.closest('.stage')&&S.drawFocus&&!ev.target.closest('.menu')){S.drawFocus=false;if(!el||!el.dataset.act){paintFocus();return}}
  if(!el||!act)return;
  if(act!=='atype')S.restored=null;
  const handled=onAct(act,v,el,ev);if(handled!==false)render();
});
function onAct(act,v,el,ev){
  const C=()=>curCtx();
  switch(act){
  /* shell */
  case 'tab':if(v===S.tab)return false;goTab(v,()=>{if(v==='profiles')S.pid=S.profile;if(v==='presets'&&!S.ppid){S.ptype='naga';S.ppid='n2'}if(v==='devices')S.drawFocus=true;S.sel=null});return false;
  case 'menu':S.menu=S.menu===v?null:v;break;
  case 'profile':selectProfile(v);return false;
  case 'pause':S.paused=!S.paused;if(S.paused&&S.recording){const r=S.recording;S.recording=null;showToast(r==='quick'?'Paused: the quick recording ended and was saved as “Quick recording 2”':'Paused: the recording ended; its steps stay in the draft');return false}
    showToast(S.paused?'Remapping paused: every device is back to how it is without the app':'Remapping resumed');return false;
  case 'undo':if(S.tab==='macros'&&S.draft&&S.mh.length&&ev.target.closest?.('.mpage')){onAct('mundo');return}undo();return false;
  case 'redo':redo();return false;
  case 'histgo':{const f=JSON.parse(v);S.menu=null;if(f)goFocus(f);break}
  case 'toastgo':goFocus(S.toast.focus);S.toast=null;break;
  case 'theme':S.theme=v;break;
  case 'svcstart':S.svc='ok';showToast('Service started');return false;
  case 'fixaccess':S.svc=S.svc==='access'?'ok':S.svc;showToast('Mockup: one password prompt (pkexec) installs the access rule. G910 is accessible again.');return false;
  case 'dlg':{if(v.startsWith('restore:'))S.dlg={type:'restore',i:+v.split(':')[1]};else if(v==='uninstall')S.dlg={type:'uninstall',sys:true,cfg:false};else S.dlg={type:v};S.menu=null;break}
  case 'dlgclose':S.dlg=null;S.pending=null;break;
  case 'noop':break;
  /* devices */
  case 'showall':change(S.set.showAll?'Hide hidden devices':'Show all devices',{tab:'settings',anchor:'notif'},()=>{S.set.showAll=!S.set.showAll});break;
  case 'device':S.slot=v;S.sel=null;S.fb=null;S.drawFocus=true;S.hintShow=null;S.keylist=false;if(TT(v).unsupported)S.view='buttons';break;
  case 'view':S.view=v;break;
  case 'nagaview':S.nagaView=v;break;
  case 'stagefocus':S.drawFocus=true;break;
  case 'sel':if(TYPES[C().type].unsupported)return false;S.sel=v;S.keylist=false;if(S.tab==='devices')S.drawFocus=!!ev.target.closest('.stage');break;
  case 'selgo':S.sel=v;S.view='buttons';{const x=inp(C().type,v);if(x?.panel&&C().kind==='slot'){S.state[S.slot].panel=x.panel;S.nagaView='side'}else if(x?.main)S.nagaView='top'}break;
  case 'panel':S.state[S.slot].panel=+v;S.sel=null;showToast(`${v}-button panel in use: the app now remaps that panel`);return false;
  case 'pview':S.pview=+v;S.sel=null;break;
  case 'usepreset':{const slot=S.slot,type=typeOf(slot);
    if(multiClick('presets',type+':'+v,type+':'+effPid(slot),ev))break;
    if(S.broken['preset:'+type+':'+v]&&!S.lastGood['preset:'+type+':'+v]){showToast('This preset’s file can’t be read. Reset it from the Presets tab.');return false}
    const p=presetObj(type,v);S.menu=null;
    change(`${slotName(slot)} → preset “${p.name}” in “${prof().name}”`,{tab:'devices',slot},()=>{if(v==='none')delete prof().use[slot];else prof().use[slot]=v;delete S.temp[slot]});
    showToast(`${esc(slotName(slot))} now uses “${esc(p.name)}” in profile “${esc(prof().name)}”`,{undo:true});return false}
  case 'newpreset':{const slot=S.slot,type=typeOf(slot);S.menu=null;let nm;
    change('New preset for '+slotName(slot),{tab:'devices',slot},()=>{const id=newPreset(type,'New preset');nm=S.presets[type][id].name;prof().use[slot]=id;delete S.temp[slot]});
    showToast(`Created “${esc(nm)}” from the device’s defaults, active in “${esc(prof().name)}”`,{undo:true});return false}
  case 'duppreset':{const slot=S.slot,type=typeOf(slot),src=presetObj(type,S.temp[slot]||effPid(slot));S.menu=null;let nm;
    change('Duplicate preset “'+src.name+'”',{tab:'devices',slot},()=>{const id=newPreset(type,src.name+' (copy)',src.map);nm=S.presets[type][id].name;S.presets[type][id].startDpi=src.startDpi;prof().use[slot]=id;delete S.temp[slot]});
    showToast(`Created “${esc(nm)}”. Try your changes; pick “${esc(src.name)}” in the Preset menu to go back`,{undo:true});return false}
  case 'renpreset':{const type=typeOf(S.slot),p=presetObj(type,S.temp[S.slot]||effPid(S.slot));S.menu=null;S.dlg={type:'rename',kind:'preset',ptype:type,id:p.id,value:p.name,orig:p.name};break}
  case 'convert':{const [t,pid]=v.split(':');S.menu=null;goTab('presets',()=>{S.ptype=t;S.ppid=pid;S.dlg={type:'convert',ptype:t,pid}});return false}
  case 'delpreset':{const [t,pid]=v.split(':');S.menu=null;S.dlg={type:'delpreset',ptype:t,pid};break}
  case 'expopen':{const ks=v&&v.startsWith('d:')&&S.msel.presets.length>1?null:null;openExport(ks||v);break}
  case 'impopen':openImport(v);break;
  case 'bulkdel':{const kind=v;const items=S.msel[kind].slice();if(!items.length)return false;S.menu=null;S.dlg={type:'bulkdel',kind,items};break}
  case 'bulkexp':{const kind=v;const pre=S.msel[kind].map(k=>kind==='macros'?'m:'+k:kind==='profiles'?'p:'+k:'d:'+k);S.menu=null;openExport(pre);break}
  case 'identify':showToast(`Rumbling ${esc(slotName(S.slot))} twice…`);return false;
  case 'dpinow':S.state[S.slot].dpiNow=+v;showToast(`${v} DPI applied now (until the next DPI action or preset change)`);return false;
  case 'dpiadd':change('Add a DPI stage',{tab:'devices',slot:S.slot},()=>{const d=S.dset[S.slot]||(S.dset[S.slot]={glob:{}});const own=S.state[S.slot].ownDpi||1800;if(!d.dpi?.custom)d.dpi={stages:[own],custom:true};const l=d.dpi.stages[d.dpi.stages.length-1];d.dpi.stages.push(Math.min(16000,l+800))});break;
  case 'dpidel':change('Delete DPI stage '+(+v+1),{tab:'devices',slot:S.slot},()=>{S.dset[S.slot].dpi.stages.splice(+v,1)});break;
  case 'dpiown':change('Use the mouse’s own DPI',{tab:'devices',slot:S.slot},()=>{S.dset[S.slot].dpi={stages:[],custom:false}});S.state[S.slot].dpiNow=S.state[S.slot].ownDpi;showToast('Back to the mouse’s own DPI (one automatic stage)',{undo:true});return false;
  case 'testdev':S.testDev=v;break;case 'testpause':S.testPaused=!S.testPaused;break;case 'testclear':S.testLog=[];TEST_SAMPLE.raw.length=0;TEST_SAMPLE.out.length=0;break;
  case 'simpress':pressFind(S.sel);return false;
  case 'gosettings':goTab('settings',()=>{S.anchor=v});return false;
  case 'helperinstall':S.helper='ok';S.dlg=null;showToast('Mockup: one password prompt installs the helper. The real pad is now hidden from games.');return false;
  case 'hintok':S.hintShow=null;break;
  case 'global':{const c=C(),id=S.sel,r=resolve(c,id),slot=c.slot;const on=r.src==='global';
    change(`${inputName(c.type,id)}: Global button ${on?'off':'on'}`,focusOf(c,id),()=>{const d=S.dset[slot]||(S.dset[slot]={glob:{}});d.glob=d.glob||{};if(on)delete d.glob[id];else d.glob[id]=clone(presetObj(c.type,c.pid)?.map?.[id]||{a:{t:'default'},b:'normal',iv:iv0()})});
    showToast(on?`${esc(inputName(c.type,id))} is a preset button again`:`${esc(inputName(c.type,id))} is now a Global button: same in every preset, except No preset`,{undo:true,focus:focusOf(c,id)});return false}
  case 'reset':editMapping(e=>{e.a={t:'default'};e.b='normal';e.iv=iv0();delete e.press},()=>`${inputName(C().type,S.sel)} reset to Default`);return false;
  case 'atype':{const c=C(),r=resolve(c,S.sel),e=entryOrDefault(r);if(e.a.t===v)return false;
    const key=c.type+'/'+(c.kind==='slot'?c.slot:c.pid)+'/'+S.sel;const mem=S.mem[key]||(S.mem[key]={});
    if(e.a.t!=='default'&&e.a.v!=null&&e.a.v!=='')mem[e.a.t]=clone(e.a.v);mem['b:'+e.a.t]=e.b;
    const dv={key:'',mouse:'Left click',pad:'A',macro:Object.keys(S.macros)[0],dpi:'next',profile:PSW('profile','next')}[v];const had=v in mem;
    S.keylist=false;
    editMapping(x=>{x.a={t:v,v:had?clone(mem[v]):dv};const ok=allowedBeh(c,S.sel,x.a);const want=mem['b:'+v]||x.b;x.b=ok.includes(want)?want:(v==='macro'&&want==='toggle'?'tturbo':'normal');if(!ok.includes(x.b))x.b='normal'});
    const after=()=>{S.restored=had?v:null;if(v==='key'&&!had){S.capture='btn';S.capMods='';armCapture()}};
    if(S.dlg?.type==='shared'){S.pending.after=after;render();return false}
    after();render();return false}
  case 'capture':S.capture=S.capture===v?null:v;S.capMods='';if(S.capture)armCapture();break;
  case 'keylist':S.keylist=!S.keylist;S.keyq='';S.keymods=[];break;
  case 'keymod':{const i=S.keymods.indexOf(v);if(i>=0)S.keymods.splice(i,1);else S.keymods.push(v);break}
  case 'pickkey':{const combo=[...S.keymods,v].join('+');S.keylist=false;finishCapture(combo,'btn');return false}
  case 'beh':editMapping(e=>{e.b=v;if(!e.iv)e.iv=iv0()},()=>`${inputName(C().type,S.sel)} → ${(entryOrDefault(resolve(C(),S.sel)).a.t==='macro'?BEH_MACRO:BEH)[v]?.n||v}`);return false;
  case 'ivmode':if(ev.target.tagName==='INPUT')return false;editMapping(e=>{e.iv=e.iv||iv0();e.iv.mode=v},'Repeat timing');return false;
  case 'pscope':editMapping(e=>{e.a.v=v==='profile'?PSW('profile','next'):PSW('device','fixed',presetList(C().type,C().slot)[2]?.id||'none')},'Profile action scope');return false;
  case 'cycup':case 'cycdn':case 'cycdel':editMapping(e=>{const l=e.a.v.list,i=+v;if(act==='cycdel')l.splice(i,1);else{const j=act==='cycup'?i-1:i+1;[l[i],l[j]]=[l[j],l[i]]}},'Cycle list');return false;
  case 'editmacro':{const c=C();openMacro(entryOrDefault(resolve(c,S.sel)).a.v,{tab:S.tab,slot:S.slot,ptype:S.ptype,ppid:S.ppid,sel:S.sel});break}
  case 'newmacro':{leaveMacros(()=>{let id;change('New macro',{tab:'macros'},()=>{id=newId('m');S.macros[id]={id,name:uniqueName(Object.values(S.macros).map(m=>m.name),'New macro'),delay:'step',same:{a:50},unsafe:false,steps:[]}});
      const ret=v==='assign'?{tab:S.tab,slot:S.slot,ptype:S.ptype,ppid:S.ppid,sel:S.sel,isNew:true}:null;openMacro(id,ret);if(ret&&!S.paused&&!S.recording){S.recording='gui';recT=performance.now()}render()});return false}
  /* macros */
  case 'pickmacro':if(multiClick('macros',v,S.mid,ev))break;if(v===S.mid)return false;leaveMacros(()=>{openMacro(v);render()});return false;
  case 'msave':{const m=S.draft;const err=nameTaken('macro',m.name,S.mid);if(err){S.nameErr=err;showToast('Can’t save: '+esc(err));return false}
    const ret=S.ret;change(`Save macro “${m.name}”`,{tab:'macros',mid:S.mid},()=>{S.macros[S.mid]=clone(m);
      if(ret?.isNew){const c=ret.tab==='devices'?ctxSlot(ret.slot):ctxPreset(ret.ptype,ret.ppid);const r=resolve(c,ret.sel);
        if(r.src==='global')S.dset[c.slot].glob[ret.sel]={...clone(r.e),a:{t:'macro',v:S.mid}};else writeEntry(c.type,c.pid,ret.sel,e=>{e.a={t:'macro',v:S.mid}})}});
    S.mh=[];S.mr=[];S.nameErr=null;if(S.recording==='gui')S.recording=null;
    if(ret){backToButton();showToast(ret.isNew?`Saved “${esc(m.name)}” and assigned it`:`Saved “${esc(m.name)}”`,{undo:true});return false}
    showToast(`Saved “${esc(m.name)}”`,{undo:true});return false}
  case 'mdiscard':S.draft=clone(S.macros[S.mid]);S.mh=[];S.mr=[];S.msel2=[];S.nameErr=null;break;
  case 'cancelmacro':{const r=S.ret;const go=()=>{if(r.isNew)delete S.macros[S.mid];backToButton();render()};if(dirty()&&!r.isNew){S.dlg={type:'leave',then:go};break}go();return false}
  case 'mundo':if(!S.mh.length)return false;S.mr.push(JSON.stringify(S.draft));S.draft=JSON.parse(S.mh.pop());S.msel2=[];break;
  case 'mredo':if(!S.mr.length)return false;S.mh.push(JSON.stringify(S.draft));S.draft=JSON.parse(S.mr.pop());S.msel2=[];break;
  case 'dupmacro':{S.menu=null;const src=S.macros[S.mid];let id;change(`Duplicate macro “${src.name}”`,{tab:'macros'},()=>{id=newId('m');S.macros[id]={...clone(src),id,name:uniqueName(Object.values(S.macros).map(m=>m.name),src.name+' (copy)')}});leaveMacros(()=>{openMacro(id);render()});return false}
  case 'delmacro':S.menu=null;S.dlg={type:'delmacro',mid:v};break;
  case 'gotouser':{const u=JSON.parse(v);leaveMacros(()=>{S.draft=null;S.ret=null;if(u.where==='global'){S.tab='devices';S.slot=u.slot;S.view='buttons'}else{const pr=presetUsers(u.type,u.pid).find(x=>x.p.id===S.profile);
      if(pr){S.tab='devices';S.slot=pr.slot;S.view='buttons'}else{S.tab='presets';S.ptype=u.type;S.ppid=u.pid}}S.sel=u.id;render()});return false}
  case 'munsafe':pushDraft();S.draft.unsafe=!S.draft.unsafe;break;
  case 'ignorefocus':change('Recorder option',null,()=>{S.set.ignoreFocus=!S.set.ignoreFocus});break;
  case 'recmove':change('Recorder option',null,()=>{S.set.recMove=!S.set.recMove});break;
  case 'recpos':change('Recorder option',null,()=>{S.set.recPos=!S.set.recPos});break;
  case 'rec':if(S.recording==='gui'){S.recording=null;showToast('Recording stopped. New steps are in the draft: Save to keep them.')}else{S.recording='gui';recT=performance.now();pushDraft()}break;
  case 'simgame':{pushDraft();const m=S.draft;const at=S.msel2.length===1?S.msel2[0]+1:m.steps.length;
    m.steps.splice(at,0,{t:'tap',v:'W',hold:120,w:{a:180}},{t:'tap',v:'Space',hold:70,w:{a:240}},{t:'click',v:'Left button',hold:60,...(S.set.recPos&&S.kde?{pos:'1612, 448'}:{}),w:{a:0}});break}
  case 'mdelay':pushDraft();S.draft.delay=v;break;
  case 'rangetoggle':{pushDraft();const m=S.draft;const tgt=v==='same'?[m.same]:v==='multi'?S.msel2.map(i=>m.steps[i].w):[m.steps[+v.slice(1)].w];tgt.forEach(w=>{if(w.b!=null)delete w.b;else w.b=w.a+50});break}
  case 'pickstep':{if(ev.target.closest('.sedit,input,.acts,.rangewrap'))return false;const i=+v;
    const A=S.pickAnchor||(S.pickAnchor={}),ctrl=ev.ctrlKey||ev.metaKey;const anc=A.steps!=null&&A.steps<S.draft.steps.length?A.steps:S.msel2[S.msel2.length-1];
    if(ev.shiftKey&&anc!=null){const r=[];for(let x=Math.min(anc,i);x<=Math.max(anc,i);x++)r.push(x);S.msel2=ctrl?[...new Set([...S.msel2,...r])]:r}
    else if(ctrl){const j=S.msel2.indexOf(i);if(j>=0)S.msel2.splice(j,1);else S.msel2.push(i);A.steps=i}
    else{S.msel2=S.msel2.length===1&&S.msel2[0]===i?[]:[i];A.steps=i}break}
  case 'stepup':case 'stepdown':moveSteps([+v],act==='stepup'?-1:1);break;
  case 'stepdup':S.msel2=[+v];dupSteps();break;
  case 'stepdel':S.msel2=[+v];delSteps();break;
  case 'mdup':dupSteps();break;case 'mdel':delSteps();break;
  case 'mcopy':S.mclip=withPartners(S.msel2,S.draft).map(i=>clone(S.draft.steps[i]));showToast(`Copied ${S.mclip.length} step(s)`);return false;
  case 'mcut':S.mclip=withPartners(S.msel2,S.draft).map(i=>clone(S.draft.steps[i]));delSteps();break;
  case 'mpaste':{pushDraft();const at=S.msel2.length?Math.max(...S.msel2)+1:S.draft.steps.length;S.draft.steps.splice(at,0,...clone(S.mclip));S.msel2=S.mclip.map((_,k)=>at+k);break}
  case 'add':{pushDraft();const m=S.draft;const w={a:m.delay==='same'?m.same.a:50};
    const st={tap:{t:'tap',v:'A',hold:30},click:{t:'click',v:'Left button',hold:30},ptap:{t:'ptap',v:'A',hold:30},wheel:{t:'wheel',dir:'Down',n:1},rel:{t:'rel',x:50,y:0},abs:{t:'abs',x:960,y:540},delay:{t:'delay',ms:100}}[v];st.w=w;
    const at=S.msel2.length===1?S.msel2[0]+1:m.steps.length;m.steps.splice(at,0,st);S.msel2=[at];if(v==='tap'){S.capture='step';S.capMods='';armCapture()}
    if(v==='abs'&&!m.layout)m.layout=clone(LAYOUTS[S.layoutNow]);break}
  case 'pick':showToast('Mockup: a full-screen overlay appears; click where the cursor should go (KDE)');return false;
  case 'testplay':testPlay();return false;
  /* presets tab */
  case 'pickpreset':{if(multiClick('presets',v,S.ptype+':'+S.ppid,ev))break;const [t,pid]=v.split(':');S.ptype=t;S.ppid=pid;S.sel=null;S.nameErr=null;S.pview=12;break}
  case 'newpreset2':{let id;change('New preset for '+TYPES[v].name,{tab:'presets',type:v},()=>{id=newPreset(v,'New preset')});S.ptype=v;S.ppid=id;S.sel=null;showToast(`Created “${esc(S.presets[v][id].name)}”, assigned nowhere`,{undo:true});return false}
  case 'duppreset2':{const src=presetObj(S.ptype,S.ppid);let id;change('Duplicate preset “'+src.name+'”',{tab:'presets',type:S.ptype},()=>{id=newPreset(S.ptype,src.name+' (copy)',src.map)});S.ppid=id;showToast(`Created “${esc(S.presets[S.ptype][id].name)}”, assigned nowhere`,{undo:true});return false}
  case 'editpreset':{const [t,pid]=v.split(':');const here=S.pid===S.profile&&Object.keys(prof().use).find(s=>typeOf(s)===t&&prof().use[s]===pid);
    goTab(here?'devices':'presets',()=>{if(here){S.slot=here;S.view='buttons'}else{S.ptype=t;S.ppid=pid}});return false}
  case 'reset-broken':{const key=v;const [kind,a,b]=key.split(':');
    change('Reset a broken file',null,()=>{delete S.broken[key];delete S.lastGood[key];
      if(kind==='preset')S.presets[a][b]={id:b,name:uniqueName(Object.values(S.presets[a]).filter(p=>p.id!==b).map(p=>p.name),'Recovered preset'),map:{}};
      if(kind==='profile'){const u={};for(const s in S.slots)if(hasGlobals(s))u[s]='nxg';S.profiles[a]={id:a,name:uniqueName(Object.values(S.profiles).filter(p=>p.id!==a).map(p=>p.name),'Recovered profile'),use:u}}
      if(kind==='macro')S.macros[a]={id:a,name:uniqueName(Object.values(S.macros).filter(m=>m.id!==a).map(m=>m.name),'Recovered macro'),delay:'step',same:{a:50},unsafe:false,steps:[]};
      if(kind==='dset')delete S.dset[a];
      if(kind==='settings')S.paused=S.paused});
    if(kind==='macro'&&S.tab==='macros')openMacro(a);
    showToast('Reset. The broken file is kept next to it as <span class="mono">.broken</span>',{undo:true});return false}
  case 'showfile':showToast('Mockup: opens '+esc(v)+' in your text editor');return false;
  /* profiles tab */
  case 'pickprofile':if(multiClick('profiles',v,S.pid,ev))break;S.pid=v;S.nameErr=null;break;
  case 'activate':selectProfile(v);return false;
  case 'newprofile':{let id;change('New profile',{tab:'profiles'},()=>{id=newId('pr');const use={};for(const s in S.slots)if(hasGlobals(s))use[s]='nxg';S.profiles[id]={id,name:uniqueName(Object.values(S.profiles).map(p=>p.name),'New profile'),use};S.porder.push(id)});
    S.pid=id;const g=Object.keys(S.slots).filter(hasGlobals).map(slotName);
    showToast(`Created “${esc(S.profiles[id].name)}”: every device starts on No preset${g.length?', except '+esc(g.join(' and '))+', which keep their Global buttons':''}`,{undo:true,long:true});return false}
  case 'dupprofile':{const src=S.profiles[S.pid];let id;change(`Duplicate profile “${src.name}”`,{tab:'profiles'},()=>{id=newId('pr');S.profiles[id]={id,name:uniqueName(Object.values(S.profiles).map(p=>p.name),src.name+' (copy)'),use:clone(src.use)};const o=profList().map(p=>p.id).filter(x=>x!==id);o.splice(o.indexOf(src.id)+1,0,id);S.porder=S.psort==='custom'?o:(()=>{const c=S.porder.filter(x=>x!==id);c.splice(c.indexOf(src.id)+1,0,id);return c})()});S.pid=id;showToast(`Duplicated “${esc(src.name)}”`,{undo:true});return false}
  case 'delprofile':S.dlg={type:'delprofile',pid:S.pid};break;
  case 'psort':change('Profile order: '+(v==='alpha'?'A–Z':'custom'),{tab:'profiles'},()=>{S.psort=v});break;
  /* settings */
  case 'setnav':S.anchor=v;break;
  case 't-login':change('Start remapping when I log in',{tab:'settings',anchor:'general'},()=>{S.set.login=!S.set.login});break;
  case 't-tray':change('Show the tray icon',{tab:'settings',anchor:'general'},()=>{S.set.tray=!S.set.tray});break;
  case 't-close':change('Closing the window keeps remapping running',{tab:'settings',anchor:'general'},()=>{S.set.closeKeeps=!S.set.closeKeeps});break;
  case 't-recnotify':change('Recording notifications',{tab:'settings',anchor:'quick'},()=>{S.set.recNotify=!S.set.recNotify});break;
  case 't-nprof':change('Notify on profile switch',{tab:'settings',anchor:'notif'},()=>{S.set.notifyProfile=!S.set.notifyProfile});break;
  case 't-ndpi':change('Notify on DPI change',{tab:'settings',anchor:'notif'},()=>{S.set.notifyDpi=!S.set.notifyDpi});break;
  case 't-checkupd':change('Check for updates at start',{tab:'settings',anchor:'updates'},()=>{S.set.checkUpdates=!S.set.checkUpdates});break;
  case 'qkind':S.quickErr=null;change('Quick-record shortcut',{tab:'settings',anchor:'quick'},()=>{S.set.quick=v==='button'?(quickSuggestion()?{kind:'button',type:quickSuggestion().type,input:quickSuggestion().id}:{kind:'button',type:quickOptions()[0].type,input:quickOptions()[0].id}):null});break;
  case 'qclear':change('Clear the quick-record shortcut',{tab:'settings',anchor:'quick'},()=>{S.set.quick=null});break;
  case 'qmr':{const sg=quickSuggestion();change('Quick record: '+sg.id,{tab:'settings',anchor:'quick'},()=>{S.set.quick={kind:'button',type:sg.type,input:sg.id}});break}
  case 'checkupd':S.update='0.5.0';break;
  /* dialogs */
  case 'sharecopy':{const d=S.dlg,pd=S.pending;S.dlg=null;S.pending=null;let id;
    change(`${inputName(d.ptype,d.input)} → change applied in a copy`,focusOf(pd.C,pd.id),()=>{id=newPreset(d.ptype,d.copyName,presetObj(d.ptype,d.pid).map);
      if(d.variant==='devices'||d.variant==='twoslots')prof().use[d.slot]=id;if(d.variant==='temp')S.temp[d.slot]=id;writeEntry(d.ptype,id,d.input,pd.mut)});
    if(d.variant==='presets'){S.ppid=id}pd.after&&pd.after();
    showToast(`Change applied in the new preset “${esc(S.presets[d.ptype][id].name)}”${d.variant==='presets'?', assigned nowhere':d.variant==='temp'?', now the temporary preset':''}`,{undo:true,long:true});return false}
  case 'shareall':{const d=S.dlg,pd=S.pending;S.sharedOk[d.ptype+':'+d.pid]=true;S.dlg=null;S.pending=null;applyMapping(pd.C,d.pid,d.input,pd.mut,pd.lab);pd.after&&pd.after();render();return false}
  case 'leavediscard':{const t=S.dlg.then;S.dlg=null;S.draft=clone(S.macros[S.mid]||S.draft);S.mh=[];t();return false}
  case 'leavesave':{const t=S.dlg.then;S.dlg=null;onAct('msave',null,el,ev);if(!dirty())t();return false}
  case 'dorename':{const d=S.dlg;S.dlg=null;change(`Rename ${d.kind} “${d.orig}” → “${d.value.trim()}”`,null,()=>{if(d.kind==='preset')S.presets[d.ptype][d.id].name=d.value.trim()});break}
  case 'xsec':{const [pre,mode]=v.split('|');expGroups().flatMap(g=>g.items).map(i=>i.key).filter(k=>k.startsWith(pre)).forEach(k=>mode==='all'?S.dlg.sel.add(k):S.dlg.sel.delete(k));break}
  case 'xchk':if(S.dlg.sel.has(v))S.dlg.sel.delete(v);else S.dlg.sel.add(v);break;
  case 'xall':S.dlg.sel=new Set(expGroups().flatMap(g=>g.items.map(i=>i.key)));break;
  case 'xnone':S.dlg.sel=new Set();break;
  case 'browse':showToast('Mockup: the system folder picker opens here');return false;
  case 'doexport':{const d=S.dlg,eff=new Set([...d.sel,...expDeps(d.sel).keys()]);S.dlg=null;showToast(`Exported ${eff.size} items to ${esc(d.folder)}/${esc(d.file)}`);return false}
  case 'ifile':S.dlg={type:'newer'};break;
  case 'ichk':{const it=S.dlg.items[+v];it.checked=!it.checked;if(it.checked&&it.res==='skip')it.res=it.conf==='dset'?'overwrite':'keep';break}
  case 'ires':{const [i,k]=v.split('|');const it=S.dlg.items[+i];if(k==='skip')it.checked=false;else{it.checked=true;it.res=k}break}
  case 'ibulk':S.dlg.items.filter(i=>i.conf).forEach(i=>{if(v==='skip'||(v==='keep'&&i.conf==='dset'))i.checked=false;else{i.checked=true;i.res=v}});break;
  case 'iall':S.dlg.items.forEach(i=>{i.checked=true;if(i.res==='skip')i.res=i.conf==='dset'?'overwrite':'keep'});break;
  case 'inone':S.dlg.items.forEach(i=>{const nb=i.neededBy&&S.dlg.items.find(x=>x.name===i.neededBy);if(!nb)i.checked=false});S.dlg.items.forEach(i=>{if(i.neededBy&&!S.dlg.items.find(x=>x.name===i.neededBy).checked)i.checked=false});break;
  case 'ionly':S.dlg.only=!S.dlg.only;break;
  case 'ilayout':S.dlg.layout=v;break;
  case 'ibackup':S.dlg.backup=!S.dlg.backup;break;
  case 'iabort':S.dlg=null;showToast('Import aborted. Nothing was changed.');return false;
  case 'doimport':{const d=S.dlg;const n=d.items.filter(i=>i.checked).length;
    for(const it of d.items.filter(i=>i.checked&&!i.conf)){if(it.kind==='profile'){const id=newId('pr');S.profiles[id]={id,name:it.name,use:{}};S.porder.push(id)}
      else if(it.kind==='preset'&&TYPES[it.type]){const id=newId('p');S.presets[it.type][id]={id,name:it.name,map:{}}}
      else if(it.kind==='preset'&&it.newType){TYPES.basilisk={name:'Razer Basilisk V3',kind:'mouse',icon:'mouse',ids:'1532:0099',conn:'USB',generic:true,drawing:'gmouse'};S.presets.basilisk={b1:{id:'b1',name:it.name,map:{}}}}
      else if(it.kind==='macro'){const id=newId('m');S.macros[id]={id,name:it.name,delay:'step',same:{a:50},unsafe:false,steps:[{t:'tap',v:'Space',hold:30,w:{a:80}}]}}}
    if(d.backup)S.backups.unshift({date:'2026-12-03 22:15',kind:'before import',what:'before importing friends-setup.icx',ver:S.version,file:'before-import-2026-12-03-221501.icx'});
    S.dlg={type:'importdone',n,skipped:d.items.length-n,backup:d.backup};break}
  case 'doconvert':{const d=S.dlg,src=presetObj(d.ptype,d.pid),tgt=v;let id;
    const name=uniqueName(Object.values(S.presets[tgt]||{}).map(p=>p.name),src.name,TYPES[tgt].name.split(' ').slice(-2).join(' '));
    change(`Convert “${src.name}” to ${TYPES[tgt].name}`,{tab:'presets',type:tgt},()=>{const map={};const tIn=inputsOf(tgt);
      for(const id0 in src.map){const x=inp(d.ptype,id0),e=src.map[id0];if(!x?.role||(d.ptype==='naga'&&x.panel===7))continue;if((e.a.t==='dpi'&&!TYPES[tgt].dpi)||(e.a.t==='profile'&&e.a.v.scope==='device'))continue;
        const ts=tgt==='naga'?['s'+x.role.slice(4),'p7_'+x.role.slice(4)].filter(i=>inp('naga',i)):tIn.filter(y=>y.role===x.role).map(y=>y.id);ts.forEach(t=>map[t]=clone(e))}
      id=newId('p');S.presets[tgt]=S.presets[tgt]||{};S.presets[tgt][id]={id,name,map,...(TYPES[tgt].dpi&&src.startDpi?{startDpi:src.startDpi}:{})}});
    S.dlg=null;S.ptype=tgt;S.ppid=id;S.sel=null;showToast(`Created “${esc(name)}” for ${esc(TYPES[tgt].name)}. The original is unchanged.`,{undo:true});return false}
  case 'dodelpreset':{const d=S.dlg;const p=presetObj(d.ptype,d.pid);S.dlg=null;change(`Delete preset “${p.name}”`,{tab:'presets',type:d.ptype},()=>deletePreset(d.ptype,d.pid));
    if(S.ptype===d.ptype&&S.ppid===d.pid)S.ppid='none';showToast(`Deleted “${esc(p.name)}”`,{undo:true});return false}
  case 'dodelprofile':{const d=S.dlg;const p=S.profiles[d.pid];S.dlg=null;change(`Delete profile “${p.name}”`,{tab:'profiles'},()=>deleteProfile(d.pid));showToast(`Deleted “${esc(p.name)}”. Active: ${esc(prof().name)}`,{undo:true});return false}
  case 'dodelmacro':{const d=S.dlg;const m=S.macros[d.mid];S.dlg=null;change(`Delete macro “${m.name}”`,{tab:'macros'},()=>deleteMacro(d.mid));S.draft=null;S.mid=Object.keys(S.macros)[0];showToast(`Deleted “${esc(m.name)}”`,{undo:true});return false}
  case 'dobulkdel':{const d=S.dlg;S.dlg=null;const unusedOnly=v==='unused';
    change(`Delete ${d.items.length} ${d.kind}`,null,()=>{for(const k of d.items){
      if(d.kind==='macros'){if(unusedOnly&&macroUsers(k).length)continue;deleteMacro(k)}
      else if(d.kind==='profiles'){if(Object.keys(S.profiles).length<2)break;if(unusedOnly&&profileUsage(k).buttons.length)continue;deleteProfile(k)}
      else{const [t,pid]=k.split(':');const u=presetUsage(t,pid);if(unusedOnly&&(u.profiles.length||u.buttons.length||u.cycles.length))continue;deletePreset(t,pid)}}});
    S.msel[d.kind]=[];S.draft=null;if(!S.macros[S.mid])S.mid=Object.keys(S.macros)[0];if(!S.profiles[S.pid])S.pid=S.profile;if(!presetObj(S.ptype,S.ppid))S.ppid='none';
    showToast('Deleted',{undo:true});return false}
  case 'doforget':{const slot=S.slot;S.dlg=null;const kept=S.slots[slot].keptPad;S.slots[slot].keptPad=false;
    change(`Forget ${slotName(slot)}`,{tab:'devices',slot},()=>{delete S.dset[slot];delete S.state[slot];for(const p of Object.values(S.profiles))delete p.use[slot];delete S.slots[slot]});
    S.slot='naga/1';S.sel=null;showToast(`Forgot the slot${kept?'. Games lost that controller.':''}`,{undo:true});return false}
  case 'dorelease':S.slots[S.slot].keptPad=false;S.dlg=null;showToast(`Released ${esc(slotName(S.slot))}: games lost that controller`);return false;
  case 'doupdate':S.dlg=null;showToast('Mockup: downloads, checks the signature, saves a backup, asks for your password, restarts the service, reopens the window',{long:true});S.update=null;S.version='0.5.0';return false;
  case 'un-sys':S.dlg.sys=!S.dlg.sys;break;case 'un-cfg':S.dlg.cfg=!S.dlg.cfg;break;
  case 'douninstall':S.dlg=null;S.svc='stopped';showToast('Mockup: the service quits, devices are restored, then the app is removed',{long:true});return false;
  case 'dorestore':{const b=S.backups[S.dlg.i];S.dlg=null;S.backups.unshift({date:'2026-12-03 22:20',kind:'before restore',what:'before restoring a backup from '+b.date,ver:S.version,file:'before-restore-2026-12-03-222004.icx'});showToast('Restored. Your previous configuration was saved as a backup first.');return false}
  case 'draftdiscard':S.dlg=null;S.scen.draft=null;showToast('Draft discarded');return false;
  case 'draftrestore':{const variant=S.dlg.variant;S.dlg=null;S.scen.draft=null;
    if(variant==='deleted'||v==='both'){let id;change('Recover a macro draft',{tab:'macros'},()=>{id=newId('m');S.macros[id]={...clone(S.macros.m2),id,name:uniqueName(Object.values(S.macros).map(m=>m.name),'Build order (recovered)')}});goTab('macros',()=>openMacro(id))}
    else goTab('macros',()=>{openMacro('m2');pushDraft();S.draft.steps.push({t:'tap',v:'R',hold:30,w:{a:60}})});return false}
  }
}
let recT=0;
/* move a block of steps so it is inserted before original index `to` (0..n) */
function moveBlock(idx,to){const m=S.draft,a=m.steps;idx=[...new Set(idx)].sort((x,y)=>x-y);
  const moving=idx.map(i=>a[i]),rest=a.filter((_,i)=>!idx.includes(i));const at=Math.max(0,Math.min(rest.length,to-idx.filter(i=>i<to).length));
  const b=[...rest.slice(0,at),...moving,...rest.slice(at)];if(b.every((x,i)=>x===a[i]))return false;
  if(!m.unsafe&&pairInfo(b).unpaired.size>pairInfo(a).unpaired.size){showToast('Blocked: a key up can’t come before its key down. Turn on “Allow unsafe macro” to allow it.');return false}
  pushDraft();m.steps=b;S.msel2=moving.map((_,k)=>at+k);return true}
let sDrag=null;
app.addEventListener('mousedown',ev=>{const g=ev.target.closest('[data-sgrip]');if(!g)return;const row=g.closest('[data-sdrag]');row.draggable=true});
app.addEventListener('dragstart',ev=>{const row=ev.target.closest&&ev.target.closest('[data-sdrag]');if(!row||!row.draggable)return;const i=+row.dataset.sdrag;
  sDrag=S.msel2.includes(i)?S.msel2.slice():[i];ev.dataTransfer.effectAllowed='move';try{ev.dataTransfer.setData('text/plain','steps')}catch(e){}
  sDrag.forEach(k=>app.querySelector(`[data-sdrag="${k}"]`)?.classList.add('dragging'))});
app.addEventListener('dragover',ev=>{if(!sDrag)return;const row=ev.target.closest&&ev.target.closest('[data-sdrag]');if(!row)return;ev.preventDefault();
  app.querySelectorAll('.step').forEach(x=>x.classList.remove('dropb','dropa'));const r=row.getBoundingClientRect();row.classList.add(ev.clientY<r.top+Math.min(r.height,34)/2?'dropb':'dropa')});
app.addEventListener('drop',ev=>{if(!sDrag)return;const row=ev.target.closest&&ev.target.closest('[data-sdrag]');ev.preventDefault();
  if(row){const r=row.getBoundingClientRect();const i=+row.dataset.sdrag;moveBlock(sDrag,ev.clientY<r.top+Math.min(r.height,34)/2?i:i+1)}sDrag=null;render()});
app.addEventListener('dragend',()=>{if(!sDrag&&!app.querySelector('.step.dragging'))return;sDrag=null;app.querySelectorAll('[data-sdrag]').forEach(x=>{x.draggable=false;x.classList.remove('dragging','dropb','dropa')})});
function moveSteps(idx,dir){const m=S.draft,a=m.steps;const i=idx[0],j=i+dir;if(j<0||j>=a.length)return;
  const b=clone(a);[b[i],b[j]]=[b[j],b[i]];if(!m.unsafe&&pairInfo(b).unpaired.size>pairInfo(a).unpaired.size){showToast('Blocked: a key up can’t come before its key down. Turn on “Allow unsafe macro” to allow it.');return}
  pushDraft();m.steps=b;S.msel2=[j]}
function dupSteps(){const m=S.draft;const sel=withPartners(S.msel2,m);if(!sel.length)return;pushDraft();const copies=sel.map(i=>clone(m.steps[i]));const at=sel[sel.length-1]+1;m.steps.splice(at,0,...copies);S.msel2=copies.map((_,k)=>at+k)}
function delSteps(){const m=S.draft;const sel=withPartners(S.msel2,m);if(!sel.length)return;pushDraft();m.steps=m.steps.filter((_,i)=>!sel.includes(i));S.msel2=[]}

/* ---------- changes in fields ---------- */
app.addEventListener('change',ev=>{const t=ev.target,ds=t.dataset;
  if(ds.chg==='aval'||ds.chg==='macrosel'){editMapping(e=>{e.a.v=t.value});return}
  if(ds.chg==='pmode'){editMapping(e=>{const v=e.a.v;v.mode=t.value;if(t.value==='fixed'&&!v.target)v.target=(v.scope==='profile'?profList()[0].id:'none');if(t.value==='cycle'&&!v.list.length&&v.scope==='device')v.list=[effPid(S.slot)].filter(x=>x)},'Profile action');return}
  if(ds.chg==='ptarget'){editMapping(e=>{e.a.v.target=t.value});return}
  if(ds.chg==='cycadd'){if(!t.value)return;editMapping(e=>{e.a.v.list.push(t.value)},'Cycle list');return}
  if(ds.chg==='press'){editMapping(e=>{e.press=+t.value},()=>`${inputName(curCtx().type,S.sel)}: press point ${t.value} %`);return}
  if(ds.iv){const k=ds.iv;editMapping(e=>{const lim=ivLimits(e);e.iv=e.iv||iv0();e.iv[k]=Math.min(lim.max,Math.max(lim.min,+t.value||0));e.iv.mode=k==='ms'?'fixed':'random';if(e.iv.min>e.iv.max)[e.iv.min,e.iv.max]=[e.iv.max,e.iv.min]},'Repeat timing');return}
  if(ds.dpi){const i=+ds.dpi,val=+t.value;change(`DPI stage ${i+1}: ${val}`,{tab:'devices',slot:S.slot},()=>{const st=S.dset[S.slot].dpi.stages;const old=st[i];st[i]=val;if(S.state[S.slot].dpiNow===old)S.state[S.slot].dpiNow=val});render();return}
  if(ds.chg==='startdpi'){const [ty,pid]=ds.v.split(':');change('Starting DPI stage',{tab:'presets',type:ty,pid},()=>{const p=S.presets[ty][pid];if(t.value)p.startDpi=+t.value;else delete p.startDpi});render();return}
  if(ds.chg==='slotname'){const nm=t.value.trim();if(nm&&Object.keys(S.slots).some(k=>k!==S.slot&&slotName(k).toLowerCase()===nm.toLowerCase())){showToast('Another device already has this name');render();return}
    change(`Rename ${slotTech(S.slot)} to “${nm||'(default)'}”`,{tab:'devices',slot:S.slot},()=>{const d=S.dset[S.slot]||(S.dset[S.slot]={glob:{}});d.name=nm});render();return}
  if(ds.puse){const slot=ds.puse,type=typeOf(slot);change(`${slotName(slot)} in “${S.profiles[S.pid].name}”`,{tab:'profiles',pid:S.pid},()=>{const p=S.profiles[S.pid];
      if(t.value==='__new')p.use[slot]=newPreset(type,'New preset');else if(t.value==='none')delete p.use[slot];else p.use[slot]=t.value;if(S.pid===S.profile)delete S.temp[slot]});render();return}
  if(ds.chg==='pname'||ds.chg==='prname'){const kind=ds.chg==='pname'?'profile':'preset';const obj=kind==='profile'?S.profiles[S.pid]:S.presets[S.ptype][S.ppid];
    const err=nameTaken(kind,t.value,obj.id,S.ptype);if(err){S.nameErr=err;render();return}S.nameErr=null;change(`Rename ${kind} “${obj.name}” → “${t.value.trim()}”`,kind==='profile'?{tab:'profiles',pid:obj.id}:{tab:'presets',type:S.ptype,pid:obj.id},()=>{obj.name=t.value.trim()});render();return}
  if(ds.chg==='renameval'){S.dlg.value=t.value;render();return}
  if(ds.chg==='xfolder'){S.dlg.folder=t.value;return}if(ds.chg==='xfile'){S.dlg.file=t.value;return}
  if(ds.chg==='convtarget'){S.dlg.target=t.value;render();return}
  if(ds.chg==='qbutton'){const [ty,id]=t.value.split('|');change('Quick-record shortcut',{tab:'settings',anchor:'quick'},()=>{S.set.quick={kind:'button',type:ty,input:id}});render();return}
  const m=S.draft;if(!m)return;
  if(ds.chg==='mname'){pushDraft();m.name=t.value;S.nameErr=nameTaken('macro',t.value,S.mid);render();return}
  if(ds.delay){pushDraft();const key=ds.delay,k=ds.k;const tg=key==='same'?[m.same]:key==='multi'?S.msel2.map(i=>m.steps[i].w):[m.steps[+key.slice(1)].w];
    tg.forEach(w=>{w[k]=Math.min(60000,Math.max(0,+t.value||0));if(w.b!=null&&w.a>w.b)[w.a,w.b]=[w.b,w.a]});render();return}
  if(ds.multihold){pushDraft();S.msel2.forEach(i=>m.steps[i].hold=Math.min(10000,Math.max(1,+t.value||30)));render();return}
  if(ds.stepType){pushDraft();const i=+ds.stepType,s=m.steps[i],nt=t.value;const key=['kd','ku','tap'],mouse=['click','mbd','mbu'],pad=['ptap','pd','pu'];const ns={t:nt,w:s.w};
    if(key.includes(nt))ns.v=key.includes(s.t)?s.v:'A';else if(mouse.includes(nt))ns.v=mouse.includes(s.t)?s.v:'Left button';else if(pad.includes(nt))ns.v=pad.includes(s.t)?s.v:'A';
    else if(nt==='wheel'){ns.dir='Down';ns.n=1}else if(nt==='rel'){ns.x=50;ns.y=0}else if(nt==='abs'){ns.x=960;ns.y=540}else if(nt==='delay')ns.ms=100;
    if(['tap','click','ptap'].includes(nt))ns.hold=s.hold||30;m.steps[i]=ns;render();return}
  if(ds.stepF&&S.msel2.length===1){pushDraft();const s=m.steps[S.msel2[0]],f=ds.stepF;s[f]=['x','y','n','hold','ms'].includes(f)?(+t.value||0):t.value;if(f==='hold')s.hold=Math.min(10000,Math.max(1,s.hold));render();return}
});
app.addEventListener('input',ev=>{const t=ev.target;
  if(t.dataset.dpi){const lab=t.parentElement.querySelector('.mono');if(lab)lab.textContent=t.value+' DPI'}
  if(t.dataset.chg==='press'){const lab=t.parentElement.querySelector('.mono');if(lab)lab.textContent=t.value+' %'}
  if(t.dataset.live){S.dlg.value=t.value;const pos=t.selectionStart;render();const n=app.querySelector('[data-live]');if(n){n.focus();n.setSelectionRange(pos,pos)}}
  if(t.dataset.filter){S.filters[t.dataset.filter]=t.value;if(t.dataset.filter==='keyq'){S.keyq=t.value;const pos=t.selectionStart;render();const n=app.querySelector('[data-filter="keyq"]');if(n){n.focus();n.setSelectionRange(pos,pos)}return}
    const q=t.value.toLowerCase();t.closest('.side,.menu').querySelectorAll('[data-name]').forEach(x=>x.style.display=x.dataset.name.includes(q)?'':'none')}});

/* ---------- drag to reorder profiles ---------- */
let dragId=null;
app.addEventListener('dragstart',ev=>{const it=ev.target.closest&&ev.target.closest('[data-drag]');if(!it)return;dragId=it.dataset.drag;ev.dataTransfer.effectAllowed='move';try{ev.dataTransfer.setData('text/plain',dragId)}catch(e){}it.classList.add('dragging')});
app.addEventListener('dragover',ev=>{const it=ev.target.closest&&ev.target.closest('[data-drag]');if(!it||!dragId)return;ev.preventDefault();document.querySelectorAll('.pitem').forEach(x=>x.classList.remove('dropb','dropa'));const r=it.getBoundingClientRect();it.classList.add(ev.clientY<r.top+r.height/2?'dropb':'dropa')});
app.addEventListener('drop',ev=>{const it=ev.target.closest&&ev.target.closest('[data-drag]');if(!it||!dragId)return;ev.preventDefault();const tgt=it.dataset.drag;
  if(tgt!==dragId){const r=it.getBoundingClientRect();const before=ev.clientY<r.top+r.height/2;const o=profList().map(p=>p.id).filter(x=>x!==dragId);let i=o.indexOf(tgt);if(!before)i++;o.splice(i,0,dragId);change('Reorder profiles',{tab:'profiles'},()=>{S.porder=o})}
  dragId=null;render()});
app.addEventListener('dragend',()=>{dragId=null;document.querySelectorAll('.pitem').forEach(x=>x.classList.remove('dropb','dropa','dragging'))});

/* ---------- timeline box selection ---------- */
let boxStart=null;
app.addEventListener('mousedown',ev=>{const tl=ev.target.closest('[data-timeline]');if(!tl||ev.button!==0)return;const r=tl.getBoundingClientRect();boxStart={x:ev.clientX-r.left,r,blk:ev.target.closest('.blk')?.dataset.blk,ctrl:ev.ctrlKey||ev.shiftKey}});
window.addEventListener('mousemove',ev=>{if(!boxStart)return;const x=ev.clientX-boxStart.r.left;if(Math.abs(x-boxStart.x)<4&&!S.box)return;S.box={l:Math.min(x,boxStart.x),w:Math.abs(x-boxStart.x)};const b=app.querySelector('.timeline .box');
  if(b){b.style.left=S.box.l+'px';b.style.width=S.box.w+'px'}else render()});
window.addEventListener('mouseup',ev=>{if(!boxStart)return;const bs=boxStart;boxStart=null;
  if(S.box){const l=S.box.l+bs.r.left,rgt=l+S.box.w;const sel=[];app.querySelectorAll('.timeline .blk').forEach(b=>{const r=b.getBoundingClientRect();if(r.right>=l&&r.left<=rgt)sel.push(+b.dataset.blk)});S.box=null;S.msel2=bs.ctrl?[...new Set([...S.msel2,...sel])]:sel;render();return}
  if(bs.blk!=null){const i=+bs.blk;if(ev.ctrlKey){const j=S.msel2.indexOf(i);if(j>=0)S.msel2.splice(j,1);else S.msel2.push(i)}else S.msel2=[i];render()}});

/* ---------- wheel and middle click: press to find over the drawing ---------- */
app.addEventListener('wheel',ev=>{if(S.tab!=='devices'||S.view!=='buttons'||S.dlg)return;const st=ev.target.closest('[data-stage]');if(!st)return;const type=typeOf(S.slot);if(TYPES[type].kind!=='mouse'||!S.slots[S.slot].connected)return;
  ev.preventDefault();const up=ev.deltaY<0;const id=type==='naga'?(up?'wup':'wdown'):(up?'wu':'wd');if(type==='naga')S.nagaView='top';pressFind(id)},{passive:false});
app.addEventListener('auxclick',ev=>{if(ev.button!==1||S.tab!=='devices'||S.view!=='buttons')return;const st=ev.target.closest('[data-stage]');if(!st)return;const type=typeOf(S.slot);if(TYPES[type].kind!=='mouse')return;ev.preventDefault();if(type==='naga')S.nagaView='top';pressFind(type==='naga'?'wclick':'b3')});
app.addEventListener('mousedown',ev=>{if(ev.button===1&&ev.target.closest('[data-stage]'))ev.preventDefault()});

/* ---------- keyboard: capture, shortcuts, press to find, recording, test view ---------- */
const MODS={ControlLeft:'Ctrl',ControlRight:'Ctrl',ShiftLeft:'Shift',ShiftRight:'Shift',AltLeft:'Alt',AltRight:'AltGr',MetaLeft:'Super',MetaRight:'Super'};
function keyName(ev){const kk=KEYMAP[ev.code];if(MODS[ev.code])return MODS[ev.code];if(kk&&kk.label)return kk.label.length===1?kk.label.toUpperCase():kk.label;return ev.key.length===1?ev.key.toUpperCase():ev.key}
function modsOf(ev){const p=[];if(ev.ctrlKey)p.push('Ctrl');if(ev.shiftKey)p.push('Shift');if(ev.altKey)p.push('Alt');if(ev.metaKey)p.push('Super');return p}
let capTimer;
function armCapture(){clearTimeout(capTimer);capTimer=setTimeout(()=>{if(S.capture){S.capture=null;S.capMods='';showToast('No key captured: listening stopped after 10 s')}},10000)}
function finishCapture(combo,tgt){tgt=tgt||S.capture;S.capture=null;S.capMods='';clearTimeout(capTimer);
  if(tgt==='btn'){editMapping(e=>{e.a={t:'key',v:combo};const lim=ivLimits(e);if(e.iv&&e.iv.ms<lim.min)e.iv.ms=lim.min});return}
  if(tgt==='step'&&S.draft&&S.msel2.length===1){pushDraft();S.draft.steps[S.msel2[0]].v=combo;render();return}
  if(tgt==='set-rec'){const bad=/^Ctrl\+Alt\+(⌫|Backspace)$/i.test(combo)?'Ctrl+Alt+Backspace is the emergency stop.':/^Ctrl\+Alt\+F[1-7]$/.test(combo)?combo+' switches to a text console.':null;
    if(bad){S.quickErr=bad+' Pick another combination.';render();return}S.quickErr=null;change('Quick-record shortcut: '+combo,{tab:'settings',anchor:'quick'},()=>{S.set.quick={kind:'combo',v:combo}});showToast(`Quick-record shortcut set to ${esc(combo)}`,{undo:true});return}
  render()}
window.addEventListener('keydown',ev=>{
  const inField=['INPUT','SELECT','TEXTAREA'].includes(ev.target.tagName);
  if(S.capture){ev.preventDefault();if(MODS[ev.code]){S.capMods=modsOf(ev).join('+');render();return}finishCapture([...modsOf(ev),keyName(ev)].join('+'));return}
  if(ev.ctrlKey&&!inField){const k=ev.key.toLowerCase();
    if(k==='z'){ev.preventDefault();if(S.tab==='macros'&&S.draft&&!S.dlg)onAct(ev.shiftKey?'mredo':'mundo',null,null,ev);else (ev.shiftKey?redo:undo)();render();return}
    if(S.tab==='macros'&&S.draft&&!S.dlg){if(k==='a'){ev.preventDefault();S.msel2=S.draft.steps.map((_,i)=>i);render();return}
      if(k==='c'||k==='x'){ev.preventDefault();onAct(k==='c'?'mcopy':'mcut',null,null,ev);render();return}if(k==='v'&&S.mclip){ev.preventDefault();onAct('mpaste',null,null,ev);render();return}
      if(k==='s'){ev.preventDefault();onAct('msave',null,null,ev);render();return}}
    if(k==='f'){const f=app.querySelector('.lfilter input,[data-filter="keyq"]');if(f){ev.preventDefault();f.focus()}return}
    return}
  if(inField||S.dlg)return;
  if(ev.key==='Escape'&&S.menu){S.menu=null;render();return}
  if(S.tab==='macros'&&S.recording==='gui'&&!S.set.ignoreFocus&&S.draft){ev.preventDefault();if(ev.repeat)return;recPush({t:'kd',v:keyName(ev),code:ev.code});return}
  if(S.tab==='macros'&&ev.altKey&&(ev.key==='ArrowUp'||ev.key==='ArrowDown')&&S.msel2.length&&S.draft){ev.preventDefault();const lo=Math.min(...S.msel2),hi=Math.max(...S.msel2);
    if(moveBlock(S.msel2,ev.key==='ArrowUp'?lo-1:hi+2))render();return}
  if(S.tab==='macros'&&(ev.key==='Delete')&&S.msel2.length){onAct('mdel',null,null,ev);render();return}
  if(S.tab!=='devices'||!S.drawFocus||!S.slots[S.slot]?.connected)return;
  const type=typeOf(S.slot);
  if(S.view==='test'&&!S.testPaused&&(type==='g910')&&KEYMAP[ev.code]){ev.preventDefault();if(ev.repeat)return;const C=ctxSlot(S.slot);const id=ev.code;const ts=new Date().toTimeString().slice(0,8)+'.'+String(Date.now()%1000).padStart(3,'0');
    S.testLog.push({col:'raw',r:[ts,inputName(type,id),EVDEV(id)+' ↓','keys']});const r=resolve(C,id);
    S.testLog.push({col:'out',r:[ts,isChanged(r.e)?'Logitech G910 (Input Configurator)':'(not grabbed: the desktop gets it)',isChanged(r.e)?actLabel(C,id)+' ↓':'','']});render();return}
  if(S.view!=='buttons')return;
  if((type==='g910'||type==='lkbd')&&KEYMAP[ev.code]&&!KEYMAP[ev.code].g){ev.preventDefault();pressFind(ev.code);return}
  if(type==='naga'){const i=SIDE_CODES.indexOf(ev.code);if(i>=0){ev.preventDefault();const p=S.state[S.slot].panel||12;if(p===7&&i>=7){S.state[S.slot].panel=12;showToast('A key above 7: the 12-button panel is now in use')}pressFind((S.state[S.slot].panel===7?'p7_':'s')+(i+1))}}
});
window.addEventListener('keyup',ev=>{
  if(S.capture&&MODS[ev.code]){const now=modsOf(ev).join('+');if(!now&&S.capMods&&!S.capMods.includes('+')){finishCapture(S.capMods);return}S.capMods=now;render();return}
  if(S.tab==='macros'&&S.recording==='gui'&&!S.set.ignoreFocus&&S.draft){recPush({t:'ku',v:keyName(ev),code:ev.code})}});
function recPush(step){const m=S.draft;const now=performance.now();let at=S.msel2.length===1?S.msel2[0]+1:m.steps.length;
  const prev=m.steps[at-1];
  if(step.t==='ku'&&prev&&prev.t==='kd'&&prev.v===step.v){prev.t='tap';prev.hold=Math.round(now-recT);recT=now;render();return}
  if(prev)prev.w={a:Math.round(now-recT)};recT=now;delete step.code;step.w={a:0};m.steps.splice(at,0,step);if(S.msel2.length===1)S.msel2=[at];render()}

/* ---------- tray (the service's) ---------- */
document.getElementById('tray').addEventListener('click',ev=>{const el=ev.target.closest('[data-tray]');if(!el)return;const v=el.dataset.tray;
  if(v.startsWith('p:'))selectProfile(v.slice(2));
  else if(v==='pause')onAct('pause',null,null,ev);
  else if(v==='more')goTab('profiles',()=>{S.pid=S.profile});
  else if(v==='rec'){if(S.recording==='quick'){S.recording=null;let nm;change('Quick recording',{tab:'macros'},()=>{const id=newId('m');nm=uniqueName(Object.values(S.macros).map(m=>m.name),'Quick recording 2');S.macros[id]={id,name:nm,delay:'step',same:{a:50},unsafe:false,steps:[{t:'tap',v:'E',hold:70,w:{a:0}}]}});showToast(`Saved “${esc(nm)}” under Macros`)}else{S.recording='quick';showToast('Quick recording started'+(S.set.recNotify?' (desktop notification shown)':''))}}
  else if(v==='open')showToast('Mockup: the window is already open; Open brings it to the front');
  else if(v==='quit'){S.svc='stopped';showToast('Mockup: Quit stops the service and closes this window. Reopening the app starts the service again.',{long:true})}
  render()});
