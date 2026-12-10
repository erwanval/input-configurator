/* Mockup v4: dialogs. */
'use strict';
const dlgShell=(cls,title,body,foot,sub='')=>`<div class="mback"><div class="modal ${cls}"><div class="mhead"><b>${title}</b>${sub}<div class="spacer"></div><button class="ghost" data-act="dlgclose">✕</button></div>${body}<div class="mfoot">${foot}</div></div></div>`;
function rDialog(){const d=S.dlg;if(!d)return '';
  const f={shared:dShared,leave:dLeave,export:dExport,import:dImport,convert:dConvert,delpreset:dDelPreset,delprofile:dDelProfile,delmacro:dDelMacro,bulkdel:dBulkDel,
    forget:dForget,release:dRelease,update:dUpdate,uninstall:dUninstall,restore:dRestore,draft:dDraft,details:dDetails,helperwhy:dHelperWhy,rename:dRename,importdone:dImportDone,newer:dNewer}[d.type];
  return f?f(d):''}

/* ---- shared preset ---- */
function dShared(d){const pr=presetObj(d.ptype,d.pid);const users=presetUsers(d.ptype,d.pid);const n=users.length;
  const names=usersLabel(users.filter(u=>!(d.variant!=='presets'&&u.p.id===S.profile&&u.slot===d.slot)));let copy,copyD,title=`“${esc(pr.name)}” is used in ${n} place${n>1?'s':''}`;
  if(d.variant==='presets'){copy='Make a copy';copyD=`Creates “${esc(d.copyName)}” with your change, assigned nowhere. Every profile keeps the original.`}
  else if(d.variant==='temp'){title=`“${esc(pr.name)}” is a temporary preset used elsewhere`;copy='Make a copy';copyD=`Creates “${esc(d.copyName)}” with your change and makes it the temporary preset. The profile isn’t changed.`}
  else if(d.variant==='twoslots'){copy=`Make a copy for ${esc(slotName(d.slot))} only`;copyD=`Creates “${esc(d.copyName)}” with your change, used only by ${esc(slotName(d.slot))} in “${esc(prof().name)}”. The other uses keep the original.`}
  else {copy=`Make a copy for “${esc(prof().name)}” only`;copyD=`Creates “${esc(d.copyName)}” with your change, used only by ${esc(slotName(d.slot))} in this profile. The other uses keep the original.`}
  return dlgShell('sdlg',ICON.link+' '+title,`<div class="sbody"><div class="summary">Your change to <b>${esc(inputName(d.ptype,d.input))}</b> would also apply to: ${limitNames(names,4)}.</div>
     <div class="schoice" data-act="sharecopy"><div class="t">${copy}<span class="rec">safest</span></div><div class="d">${copyD}</div></div>
     <div class="schoice" data-act="shareall"><div class="t">Apply everywhere it’s used (${n})</div><div class="d">Edits “${esc(pr.name)}” itself. You won’t be asked again for this preset until you close the window.</div></div></div>`,
    `<span class="note2">Cancel discards the change.</span><div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button>`)}
function dLeave(){return dlgShell('sdlg','Unsaved changes',`<div class="sbody"><div class="summary">“${esc(S.draft.name)}” has unsaved changes. Save them before leaving?</div></div>`,
  `<button class="btn" data-act="leavediscard">Discard</button><div class="spacer"></div><button class="btn" data-act="dlgclose">Keep editing</button><button class="btn pri" data-act="leavesave">Save</button>`)}
function dRename(d){const err=nameTaken(d.kind,d.value,d.id,d.ptype);
  return dlgShell('sdlg','Rename '+d.kind,`<div class="sbody"><input class="txt-in" style="width:100%" value="${esc(d.value)}" data-chg="renameval" data-live="1" autofocus>${err&&d.value!==d.orig?`<div style="color:var(--err);font-size:12px">${esc(err)}</div>`:'<div class="note2">Names are unique (ignoring case), at most 64 characters.</div>'}${d.kind==='preset'?'<div class="note2">Renaming a shared preset never asks: it renames it everywhere.</div>':''}</div>`,
    `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn pri" data-act="dorename" ${err?'disabled':''}>Rename</button>`)}

/* ---- export ---- */
function expGroups(){
  const g=[{sec:'Profiles',prefix:'p:',items:profList().map(p=>({key:'p:'+p.id,name:p.name}))}];
  const pres=[];for(const type of knownTypes())for(const p of Object.values(S.presets[type]||{}))pres.push({key:`d:${type}:${p.id}`,name:p.name,sub:TYPES[type].name});
  g.push({sec:'Presets',prefix:'d:',items:pres,bySub:true});
  g.push({sec:'Macros',prefix:'m:',items:Object.values(S.macros).map(m=>({key:'m:'+m.id,name:m.name}))});
  g.push({sec:'Device settings',prefix:'s:',items:Object.keys(S.dset).map(slot=>({key:'s:'+slot,name:slotName(slot),note:dsetSummary(slot)})),hint:'Name, Global buttons and DPI stages. The Naga’s panel in use isn’t exported: it describes your mouse.'});
  return g}
function dsetSummary(slot){const d=S.dset[slot];const p=[];if(d.name)p.push('name');const g=Object.keys(d.glob||{}).length;if(g)p.push(g+' Global button'+(g>1?'s':''));if(d.dpi?.custom)p.push(d.dpi.stages.length+' DPI stages');return p.join(', ')}
function expDeps(sel){const req=new Map();const add=(k,by)=>{if(!sel.has(k)&&!req.has(k))req.set(k,by)};
  const mapsDeps=(maps,type,by)=>{for(const id in maps){const e=maps[id];if(e.a.t==='macro')add('m:'+e.a.v,by);if(e.a.t==='profile'&&e.a.v.scope==='device'){const v=e.a.v;(v.mode==='fixed'?[v.target]:v.list).filter(x=>S.presets[type]?.[x]).forEach(x=>add(`d:${type}:${x}`,by))}}};
  for(const k of sel){if(k.startsWith('p:')){const p=S.profiles[k.slice(2)];if(!p)continue;for(const slot in p.use){const pid=p.use[slot];if(S.presets[typeOf(slot)]?.[pid])add(`d:${typeOf(slot)}:${pid}`,p.name)}}
    if(k.startsWith('s:')){const slot=k.slice(2);mapsDeps(S.dset[slot]?.glob||{},typeOf(slot),slotName(slot))}}
  for(let pass=0;pass<2;pass++)for(const dk of [...sel,...req.keys()].filter(k=>k.startsWith('d:'))){const [,type,pid]=dk.split(':');const pr=S.presets[type]?.[pid];if(pr)mapsDeps(pr.map,type,pr.name)}
  return req}
function openExport(pre){let sel=new Set(),file='export.icx';
  if(pre==='all'){sel=new Set(expGroups().flatMap(g=>g.items.map(i=>i.key)));file='input-configurator-backup-2026-12-03.icx'}
  else if(Array.isArray(pre)){sel=new Set(pre);file='selection.icx'}
  else if(pre?.startsWith('p:')){sel.add(pre);file=slug(S.profiles[pre.slice(2)].name)+'.icx'}
  else if(pre?.startsWith('d:')){sel.add(pre);const [,type,pid]=pre.split(':');file=slug(S.presets[type][pid].name)+'-'+slug(TYPES[type].name)+'.icx'}
  else if(pre?.startsWith('m:')){sel.add(pre);file=slug(S.macros[pre.slice(2)].name)+'.icx'}
  else if(pre?.startsWith('s:')){sel.add(pre);file=slug(slotName(pre.slice(2)))+'-settings.icx'}
  S.dlg={type:'export',sel,folder:'~/Documents',file};S.menu=null}
const slug=t=>t.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-|-$/g,'');
function dExport(d){const req=expDeps(d.sel),eff=new Set([...d.sel,...req.keys()]);const cnt=p=>[...eff].filter(x=>x.startsWith(p)).length;
  const rows=expGroups().filter(g=>g.items.length).map(g=>{let last='';return `<div class="xsec">${g.sec}<div class="spacer"></div><button class="link" data-act="xsec" data-v="${g.prefix}|all">All</button><button class="link" data-act="xsec" data-v="${g.prefix}|none">None</button></div>
    ${g.hint?`<div class="xsub">${g.hint}</div>`:''}${g.items.map(it=>{const on=d.sel.has(it.key),r=!on&&req.get(it.key);let sub='';if(g.bySub&&it.sub!==last){last=it.sub;sub=`<div class="xsub">${esc(it.sub)}</div>`}
      return sub+`<div class="xrow ${r?'req':''}" ${r?'':`data-act="xchk" data-v="${it.key}"`} style="cursor:${r?'default':'pointer'}"><span class="ck ${on?'on':r?'lockd':''}">${on||r?'✓':''}</span><span class="nm">${esc(it.name)}${it.note?` <span class="note2">· ${esc(it.note)}</span>`:''}</span>${r?`<span class="note2">needed by “${esc(r)}”</span>`:''}</div>`}).join('')}`}).join('');
  return dlgShell('dlg tall','Export',`<div class="dbody"><div class="dbar"><button class="btn" data-act="xall">☑ Check all</button><button class="btn" data-act="xnone">☐ Uncheck all</button><div class="spacer"></div><span class="note2">What a checked item needs is included automatically. Device types travel with their presets.</span></div>
   <div class="xlist scroll">${rows}</div>
   <div class="dest"><span class="summary">Folder</span><input value="${esc(d.folder)}" data-chg="xfolder"><button class="btn" data-act="browse">📁 Browse…</button><span class="summary">File name</span><input value="${esc(d.file)}" data-chg="xfile"><span></span></div>
   <div class="note2">The file has no serial numbers or USB ports: profiles and device settings refer to slots like “Xbox One controller 2”.</div></div>`,
   `<span class="summary">${cnt('p:')} profiles · ${cnt('d:')} presets · ${cnt('m:')} macros · ${cnt('s:')} device settings</span><div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn pri" data-act="doexport" ${eff.size?'':'disabled'}>Export</button>`,
   '<span class="note2" style="margin-left:6px">choose what goes in the file</span>')}

/* ---- import ---- */
const IMPORT_SAMPLE=[
  {kind:'profile',name:'Hades',conf:'same',note:'from an earlier import'},
  {kind:'profile',name:'Celeste',conf:null},
  {kind:'profile',name:'Ember Knights',conf:'name'},
  {kind:'preset',type:'naga',name:'Action games',conf:'name'},
  {kind:'preset',type:'naga',name:'Souls-like 2',conf:null,needs:['Roll spam']},
  {kind:'preset',type:'g910',name:'Hades',conf:'same',local:'Everyday',keepName:'Hades is taken'},
  {kind:'preset',type:'g910',name:'Celeste',conf:null},
  {kind:'preset',type:'xbox',name:'Turbo A+RB',conf:'same',local:'Turbo A / RB'},
  {kind:'preset',type:'basilisk',typeName:'Razer Basilisk V3',name:'Basilisk FPS',conf:null,newType:true},
  {kind:'macro',name:'Interact + dodge',conf:'name'},
  {kind:'macro',name:'Roll spam',conf:null,neededBy:'Souls-like 2'},
  {kind:'dset',name:'Xbox One controller 2',note:'name “Couch pad”, 2 Global buttons',conf:'dset'},
];
function openImport(backupIdx){const b=backupIdx!=null&&backupIdx!==''?S.backups[+backupIdx]:null;
  S.dlg={type:'import',file:b?'~/.config/input-configurator/backups/'+b.file:'~/Downloads/friends-setup.icx',only:false,backup:true,layout:'physical',
    items:IMPORT_SAMPLE.map((it,i)=>({...it,i,checked:true,res:it.conf==='dset'?'skip':'keep'}))};S.menu=null}
function dImport(d){
  const conf=d.items.filter(i=>i.conf),sel=d.items.filter(i=>i.checked);
  const row=it=>{const tgt=it.conf&&it.conf!=='dset'&&it.checked&&it.res==='keep'?uniqueName([it.name,it.local||''],it.name,'copy'):null;
    const mk=it.conf==='same'?`<span class="warn" ${tip('Same id as one of yours, even if renamed on either side')}>${ICON.warn} Same item (from an earlier import)</span>`:it.conf==='name'?`<span class="warn" ${tip('Another item with the same name')}>${ICON.warn} Different item with the same name</span>`:it.conf==='dset'?`<span class="warn">${ICON.warn} This slot already has settings</span>`:'';
    const needed=it.neededBy&&d.items.find(x=>x.name===it.neededBy&&x.checked);
    const opts=it.conf==='dset'?[['overwrite','Overwrite'],['skip','Skip']]:[['overwrite','Overwrite'],['keep','Keep both'],['skip','Skip']];
    return `<div class="xrow ${it.conf?'conf':''} ${it.checked?'':'skip'} ${needed&&!it.conf?'req':''}" style="${d.only&&!it.conf?'display:none':''}">
      <span class="ck ${it.checked?'on':''} ${needed?'lockd':''}" data-act="${needed?'':'ichk'}" data-v="${it.i}" ${needed?tip('Needed by “'+it.neededBy+'”: it can be unchecked only if you already have it'):''}>${it.checked?'✓':''}</span>
      <span class="nm">${esc(it.name)}${it.note?` <span class="note2">· ${esc(it.note)}</span>`:''}${it.local&&it.local!==it.name?` <span class="note2">· yours is “${esc(it.local)}”</span>`:''}
        ${tgt?` <span class="note2">→ imported as “${esc(tgt)}”</span>`:''}${it.conf&&it.checked&&it.res==='overwrite'?` <span class="note2" style="color:var(--err)">replaces yours${it.keepName?', keeps the name “'+esc(it.local)+'”: '+esc(it.keepName):it.local&&it.local!==it.name?', renamed to “'+esc(it.name)+'”':''}</span>`:''}
        ${needed?` <span class="note2">needed by “${esc(it.neededBy)}”</span>`:''}${it.newType?` <span class="note2" style="color:var(--accent)">new device type: shows in the Presets tab, and can be converted</span>`:''}</span>
      ${it.type?`<span class="devtag">${esc(it.typeName||TYPES[it.type].name)}</span>`:''}
      ${it.conf?`${mk}<div class="seg res">${opts.map(([k,l])=>`<button class="${(k==='skip'?!it.checked:it.checked&&it.res===k)?'on':''} ${k==='overwrite'?'ow':''}" data-act="ires" data-v="${it.i}|${k}">${l}</button>`).join('')}</div>`:'<span class="newtag">new</span>'}</div>`};
  const sec=(kind,label)=>{const its=d.items.filter(i=>i.kind===kind);const c=its.filter(i=>i.conf).length;return `<div class="xsec">${label} · ${its.length}${c?`<span class="warn" style="text-transform:none;letter-spacing:0">${ICON.warn} ${c} conflict${c>1?'s':''}</span>`:''}</div>${its.map(row).join('')}`};
  const ow=sel.filter(i=>i.conf&&i.res==='overwrite').length,cp=sel.filter(i=>i.conf&&i.res==='keep').length,nw=sel.filter(i=>!i.conf).length;
  return dlgShell('dlg tall','Import',`<div class="dbody"><div class="dbar"><button class="btn" data-act="iall">☑ Check all</button><button class="btn" data-act="inone">☐ Uncheck all</button><div class="spacer"></div>${cb2('ionly',d.only,'Only show conflicts')}</div>
   <div class="layoutq"><div><b>${ICON.warn} This file was made with a QWERTY (us) keyboard layout; yours is AZERTY (fr).</b> It contains key actions. Which should stay the same?</div>
     <div class="opts"><div class="schoice ${d.layout==='physical'?'on':''}" data-act="ilayout" data-v="physical"><div class="t">Keep the same physical keys</div><div class="d">Best for games: WASD stays where it is. A QWERTY Ctrl+Z becomes Ctrl+W here.</div></div>
     <div class="schoice ${d.layout==='chars'?'on':''}" data-act="ilayout" data-v="chars"><div class="t">Keep the same characters</div><div class="d">Best for shortcuts: Ctrl+Z stays Ctrl+Z, but key positions move.</div></div></div>
     <div class="note2">Applies to key actions and macro key steps, never to the keys being remapped.</div></div>
   ${conf.length?`<div class="confbar"><span class="warn">${ICON.warn} ${conf.length} conflicts</span><div class="spacer"></div><span class="note2">For all conflicts:</span><button class="btn" data-act="ibulk" data-v="overwrite">Overwrite all</button><button class="btn" data-act="ibulk" data-v="keep" ${tip('Device settings are skipped')}>Keep both for all</button><button class="btn" data-act="ibulk" data-v="skip">Skip all conflicts</button></div>`:''}
   <div class="xlist scroll">${sec('profile','Profiles')}${sec('preset','Presets')}${sec('macro','Macros')}${sec('dset','Device settings')}</div>
   ${cb2('ibackup',d.backup,'Export a backup before import','A full backup is saved to the backups folder first, so you can go back with Restore.')}</div>`,
   `<span class="summary">${sel.length} to import: ${nw} new · ${cp} kept as copies · ${ow} overwrite${d.items.length-sel.length?` · ${d.items.length-sel.length} skipped`:''}</span><div class="spacer"></div><button class="btn" data-act="iabort">Abort</button><button class="btn pri" data-act="doimport" ${sel.length?'':'disabled'}>Import ${sel.length}</button>`,
   `<span class="note2 mono" style="margin-left:8px">${esc(d.file)}</span><button class="link" style="margin-left:8px" data-act="ifile">Choose another file…</button>`)}
function dNewer(){return dlgShell('sdlg','Can’t import this file',`<div class="sbody"><div class="callout red" style="margin:0"><span class="ci">${ICON.warn}</span><div>This file was made with a newer version of Input Configurator. Update the app first.</div></div></div>`,`<div class="spacer"></div><button class="btn" data-act="impopen">Choose another file…</button><button class="btn pri" data-act="dlgclose">OK</button>`)}
function dImportDone(d){return dlgShell('sdlg','Import finished',`<div class="sbody"><div class="summary">Imported ${d.n} items${d.skipped?`, skipped ${d.skipped}`:''}.${d.backup?' A backup was saved first: <span class="mono">before-import-2026-12-03-221501.icx</span>.':''}</div>
   <div class="callout amber" style="margin:0"><span class="ci">${ICON.warn}</span><div><b>2 buttons were reset to Default</b>: their target is neither in the file nor here.<ul style="margin:4px 0 0;padding-left:18px"><li>Celeste (G910): M2 → Profile “Celeste B-sides”</li><li>Souls-like 2 (Naga): Side 5 → Preset “Souls-like 3”</li></ul></div></div>
   <div class="note2">Undo an import by restoring the backup made before it (Settings → Backups).</div></div>`,`<div class="spacer"></div><button class="btn pri" data-act="dlgclose">OK</button>`)}

/* ---- convert ---- */
function convertTargets(type){return knownTypes().filter(t=>t!==type&&kindOfType(t)===kindOfType(type))}
function convertPreview(type,pid,target){
  const src=presetObj(type,pid),tIn=inputsOf(target),sIn=inputsOf(type);const tRoles={};tIn.forEach(x=>{if(x.role)(tRoles[x.role]||(tRoles[x.role]=[])).push(x)});
  const sRoles=new Set(sIn.map(x=>x.role).filter(Boolean));const conv=[],drop=[],reset=[];
  for(const id in src.map){const e=src.map[id];if(!isChanged(e))continue;const x=inp(type,id);const lab=`<b>${esc(inputName(type,id))}</b>${esc(actLabel(ctxPreset(type,pid),id,e))}`;
    if(type==='naga'&&x?.panel===7){drop.push(lab);continue}
    let tg=x?.role&&tRoles[x.role];
    if(target==='naga'&&tg){const n=+x.role.slice(4);tg=[inp('naga','s'+n),...(n<=7?[inp('naga','p7_'+n)]:[])].filter(Boolean)}
    if(!tg){drop.push(lab);continue}
    const bad=(e.a.t==='dpi'&&!TYPES[target].dpi)||(e.a.t==='profile'&&e.a.v.scope==='device');
    const where=target==='naga'&&tg.length>1?' <span class="note2">(both panels)</span>':'';
    (bad?reset:conv).push(lab+where+(bad?` <span class="note2">→ Default (${e.a.t==='dpi'?'no DPI support':'that preset belongs to the old type'})</span>`:''))}
  const nw=tIn.filter(x=>x.role&&!sRoles.has(x.role)&&!(target==='naga'&&x.panel)).map(x=>`<b>${esc(x.name)}</b>Default`);
  return {conv,drop,nw,reset}}
function dConvert(d){const src=presetObj(d.ptype,d.pid);const targets=convertTargets(d.ptype);const tgt=d.target||targets[0];
  if(!targets.length)return dlgShell('sdlg','Convert “'+esc(src.name)+'”',`<div class="sbody"><div class="summary">No other known ${TYPES[d.ptype].kind} type to convert to. A type is known once it is connected, or has a preset, a slot setting or a profile entry (imported ones too).</div></div>`,`<div class="spacer"></div><button class="btn pri" data-act="dlgclose">OK</button>`);
  const pv=convertPreview(d.ptype,d.pid,tgt);const name=uniqueName(Object.values(S.presets[tgt]||{}).map(p=>p.name),src.name,TYPES[tgt].name.split(' ').slice(-2).join(' '));
  const grp=(cls,t,list,empty)=>`<div class="cg ${cls}"><div class="ch">${t}<span>${list.length}</span></div>${list.length?list.slice(0,8).map(r=>`<div class="cr">${r}</div>`).join('')+(list.length>8?`<div class="cr note2">+${list.length-8} more</div>`:''):`<div class="cr note2">${empty}</div>`}</div>`;
  return dlgShell('mdlg',`Convert “${esc(src.name)}”`,`<div class="sbody"><div class="row3" style="margin:0"><span class="summary">From <b>${esc(TYPES[d.ptype].name)}</b> to</span><select class="sel-in" style="width:280px" data-chg="convtarget">${targets.map(t=>`<option value="${t}" ${t===tgt?'selected':''}>${esc(TYPES[t].name)}${knownSlotsOfType(t).some(k=>S.slots[k].connected)?'':' (not connected)'}</option>`).join('')}</select></div>
    <div class="summary">Creates a <b>new</b> preset, “${esc(name)}”. The original isn’t changed. Inputs are matched by their standard role; mappings, behaviours, intervals and trigger press points carry over.${src.startDpi?(TYPES[tgt].dpi?' The starting DPI stage carries over.':' The starting DPI stage is dropped (no DPI support).'):''}</div>
    <div class="cgroups">${grp('ok','Converted',pv.conv,'Nothing')}${grp('drop','Not on the new device',pv.drop,'Nothing is dropped')}${grp('new','New on this device',pv.nw,'None: every input exists on both')}${grp('reset','Reset to Default',pv.reset,'Nothing')}</div></div>`,
    `<span class="note2">Mappings not on the new device are dropped from the copy only.</span><div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn pri" data-act="doconvert" data-v="${tgt}">Create “${esc(name)}”</button>`)}

/* ---- delete ---- */
function dDelPreset(d){const p=presetObj(d.ptype,d.pid);const u=presetUsage(d.ptype,d.pid);const tempOnly=Object.entries(S.temp).filter(([s,v])=>typeOf(s)===d.ptype&&v===d.pid).map(([s])=>s);
  const inUse=u.profiles.length||u.buttons.length||u.cycles.length;
  const list=[...u.profiles.map(x=>`Profile “${esc(x.p.name)}” (${esc(slotName(x.slot))}) → ${hasGlobals(x.slot)?'No preset (except Global buttons)':'No preset'}`),...u.buttons.map(m=>`${esc(userLabel(m))} switches to it → unbound`),...u.cycles.map(m=>`${esc(userLabel(m))} cycles through it → removed from the list`)];
  const btn=u.profiles.length?'Switch them to No preset and delete':inUse?'Unbind from all buttons and delete':'Delete';
  return dlgShell('sdlg',`Delete preset “${esc(p.name)}”?`,`<div class="sbody">${inUse?`<div class="summary">It is in use:</div><ul style="margin:0;padding-left:18px;color:var(--muted)">${list.slice(0,6).map(l=>`<li>${l}</li>`).join('')}${list.length>6?`<li>+${list.length-6} more</li>`:''}</ul>`:'<div class="summary">It isn’t used anywhere.</div>'}
    ${tempOnly.length?`<div class="note2">It is the temporary preset of ${tempOnly.map(slotName).join(', ')}: deleting it ends that, and the device goes back to the profile’s preset.</div>`:''}
    <div class="note2">A list left empty is flagged by the “no way back” warning. You can undo this.</div></div>`,
    `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn danger" data-act="dodelpreset">${btn}</button>`)}
function dDelProfile(d){const p=S.profiles[d.pid];const u=profileUsage(d.pid);const next=nextProfile(d.pid);
  return dlgShell('sdlg',`Delete profile “${esc(p.name)}”?`,`<div class="sbody"><div class="summary">Its presets are kept.${d.pid===S.profile?` It is the active profile: the app switches to the next one in the list, <b>${esc(S.profiles[next].name)}</b>.`:''}</div>
    ${u.buttons.length||u.cycles.length?`<div class="summary">Buttons point at it:</div><ul style="margin:0;padding-left:18px;color:var(--muted)">${u.buttons.map(m=>`<li>${esc(userLabel(m))} → unbound</li>`).join('')}${u.cycles.map(m=>`<li>${esc(userLabel(m))} → removed from its cycle list</li>`).join('')}</ul>`:''}</div>`,
    `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn danger" data-act="dodelprofile">${u.buttons.length?'Unbind from all buttons and delete':'Delete'}</button>`)}
function nextProfile(id){const l=profList().map(p=>p.id);const i=l.indexOf(id);return l[(i+1)%l.length]===id?l[0]:l[(i+1)%l.length]}
function dDelMacro(d){const m=S.macros[d.mid];const u=macroUsers(d.mid);
  return dlgShell('sdlg',`Delete macro “${esc(m.name)}”?`,`<div class="sbody">${u.length?`<div class="summary">Used by:</div><ul style="margin:0;padding-left:18px;color:var(--muted)">${u.map(x=>`<li>${esc(userLabel(x))}</li>`).join('')}</ul><div class="note2">Unbinding resets those buttons to Default; a Global button is turned off instead.</div>`:'<div class="summary">No button uses it.</div>'}</div>`,
    `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn danger" data-act="dodelmacro">${u.length?'Unbind from all buttons and delete':'Delete'}</button>`)}
function dBulkDel(d){const rows=d.items.map(k=>{let name,use;
    if(d.kind==='macros'){name=S.macros[k].name;const u=macroUsers(k);use=u.length?'used by '+u.length+' button'+(u.length>1?'s':''):''}
    else if(d.kind==='profiles'){name=S.profiles[k].name;const u=profileUsage(k);use=u.buttons.length?'buttons switch to it':''}
    else{const [t,pid]=k.split(':');name=presetObj(t,pid).name+' ('+TYPES[t].name+')';const u=presetUsage(t,pid);use=u.profiles.length?'used by '+u.profiles.length+' profile entr'+(u.profiles.length>1?'ies':'y'):u.buttons.length+u.cycles.length?'buttons switch to it':''}
    return {name,use}});
  const used=rows.filter(r=>r.use).length;
  return dlgShell('sdlg',`Delete ${rows.length} ${d.kind}?`,`<div class="sbody"><ul style="margin:0;padding-left:18px;color:var(--muted)">${rows.map(r=>`<li><b style="color:var(--text)">${esc(r.name)}</b>${r.use?` · <span style="color:var(--mapped)">${r.use}</span>`:''}</li>`).join('')}</ul>
    ${used?`<div class="note2">Items in use follow their own rule (${d.kind==='presets'?'switch the profiles to No preset, unbind buttons':'unbind buttons'}). You can undo this as one step.</div>`:''}</div>`,
    `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button>${used&&used<rows.length?`<button class="btn" data-act="dobulkdel" data-v="unused">Delete only the ${rows.length-used} unused</button>`:''}<button class="btn danger" data-act="dobulkdel" data-v="all">${used?(d.kind==='presets'?'Switch to No preset, unbind and delete all':'Unbind and delete all'):'Delete'}</button>`)}

/* ---- slots ---- */
function dForget(){const slot=S.slot,s=S.slots[slot];const entries=Object.values(S.profiles).filter(p=>p.use[slot]).length;
  const above=knownSlotsOfType(s.type).filter(k=>S.slots[k].n>s.n);const aboveConn=above.some(k=>S.slots[k].connected);
  return dlgShell('sdlg',`Forget ${esc(slotName(slot))}?`,`<div class="sbody"><div class="summary">Deletes this slot’s name, Global buttons and DPI stages, its saved state, and its entries in ${entries} profile${entries===1?'':'s'}. Presets are kept: they belong to the device type.</div>
    ${s.keptPad?`<div class="callout amber" style="margin:0"><span class="ci">${ICON.warn}</span><div><b>Its virtual pad is destroyed: games lose that controller.</b></div></div>`:''}
    ${above.length?`<div class="note2">${aboveConn?'A slot above it is connected, so nothing moves.':'The slots above it move down one place, with their settings.'}</div>`:''}
    <div class="note2">You can undo this (a destroyed virtual pad isn’t recreated).</div></div>`,`<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn danger" data-act="doforget">Forget this slot</button>`)}
function dRelease(){return dlgShell('sdlg',`Release ${esc(slotName(S.slot))}?`,`<div class="sbody"><div class="summary">Destroys the virtual pad kept for it while it is away. The slot keeps its settings and profile entries.</div>
  <div class="callout amber" style="margin:0"><span class="ci">${ICON.warn}</span><div><b>Games lose that controller.</b> When the pad comes back, it gets a new virtual pad, maybe with another player number.</div></div></div>`,
  `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn danger" data-act="dorelease">Release this controller</button>`)}

/* ---- app ---- */
function dUpdate(){return dlgShell('mdlg',`Update to ${S.update}`,`<div class="sbody"><div class="details" style="white-space:normal;font-family:inherit;font-size:12.5px">• Naga Trinity: DPI is restored after resume.<br>• New device: 8BitDo Ultimate 2 (back paddles in D-input mode).<br>• Macro preview shows wheel steps.</div>
  <div class="callout amber" style="margin:0"><span class="ci">${ICON.warn}</span><div><b>Remapping stops for a moment</b> while the service restarts, and controllers reconnect (games may renumber them). Best done outside a game.</div></div>
  <div class="note2">A backup of your configuration is saved first. ${dirty()||S.scen.draft?'Your unsaved macro draft is kept and offered when the app reopens. ':''}This update changes the device access rule: you’ll be asked for your password once; declining cancels the whole update. The signature is checked before anything is replaced.</div></div>`,
  `<div class="spacer"></div><button class="btn" data-act="dlgclose">Later</button><button class="btn pri" data-act="doupdate">Update</button>`)}
function dUninstall(d){return dlgShell('sdlg','Uninstall Input Configurator',`<div class="sbody"><div class="summary">Stops remapping and restores every device (G910 hardware mode, mouse DPI, controllers visible again), then removes the app, its menu entry and its service.</div>
  ${cb2('un-sys',d.sys,'Also remove the system parts (controller helper, device access rule)','Needs your password once. Uncheck it if another account on this computer uses the app.')}
  ${cb2('un-cfg',d.cfg,'Also delete my configuration (presets, profiles, macros, settings and backups)')}
  <div class="note2">${d.cfg?'Your configuration will be deleted for good.':'Your configuration stays in <span class="mono">~/.config/input-configurator/</span>, ready if you install again.'}</div></div>`,
  `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn danger" data-act="douninstall">Uninstall</button>`)}
function dRestore(d){const b=S.backups[d.i];return dlgShell('sdlg','Restore this backup?',`<div class="sbody"><div class="summary">From <b>${b.date}</b>, ${esc(b.what)} (app ${b.ver}).</div>
  <div class="summary">It replaces your <b>entire</b> configuration: profiles, presets, macros and device settings, and removes what was added since. The active profile and the profile order come back too.${b.kind==='before update'?' This backup also restores the app settings.':' App settings (tray, quick record…) stay as they are.'}</div>
  <div class="note2">Your current configuration is saved first as a backup, so you can go back. To get back a single item instead, use Import on this backup.</div></div>`,
  `<div class="spacer"></div><button class="btn" data-act="dlgclose">Cancel</button><button class="btn pri" data-act="dorestore">Restore</button>`)}
function dDraft(d){const v=d.variant;
  return dlgShell('sdlg','Restore your unsaved macro?',`<div class="sbody"><div class="summary">The app closed while <b>“Build order”</b> had unsaved changes (9 steps, changed today at 21:40).</div>
    ${v==='changed'?'<div class="note2">The macro was changed since (e.g. by an import). Replace it with your draft, or keep both?</div>':v==='deleted'?'<div class="note2">The macro was deleted since: your draft comes back as a new macro, “Build order (recovered)”.</div>':''}</div>`,
    `<button class="btn" data-act="draftdiscard">Discard</button><div class="spacer"></div>${v==='changed'?'<button class="btn" data-act="draftrestore" data-v="both">Keep both</button><button class="btn pri" data-act="draftrestore" data-v="replace">Replace</button>':'<button class="btn pri" data-act="draftrestore">Restore</button>'}`)}
function dDetails(){return dlgShell('mdlg','Service details',`<div class="sbody"><div class="details">input-configurator.service (user) · ${S.svc==='ok'||S.svc==='access'?'active (running)':'failed'}
version 0.4.0 · IPC 1 · started 21:02:11
Restarts in the last 5 minutes: ${S.svc==='crashed'?3:0}

21:39:58 service: device access denied: /dev/input/event7 (Logitech G910)
21:40:02 service: watchdog: engine made no progress for 2 s
21:40:02 systemd: input-configurator.service: Watchdog timeout, killing
21:40:03 service: previous run ended abnormally (3 in 5 min): starting paused</div>
  <div class="note2">Logs never contain keystrokes. Full log: <span class="mono">journalctl --user -u input-configurator</span></div></div>`,`<button class="btn" data-act="noop">Copy</button><div class="spacer"></div><button class="btn pri" data-act="dlgclose">Close</button>`)}
function dHelperWhy(){return dlgShell('sdlg','The controller helper',`<div class="sbody"><div class="summary">A small program that runs as root, installed once with your password. It only:</div>
  <ul style="margin:0;padding-left:18px;color:var(--muted);line-height:1.6"><li>hides a remapped controller from games, so they see only its virtual pad;</li><li>gives the app that controller’s input, then forgets it;</li><li>shows the controller again when remapping stops, the app quits or crashes.</li></ul>
  <div class="note2">It never reads what you press, never touches keyboards or mice, never uses the network, and stores nothing outside <span class="mono">/run</span>.</div></div>`,
  `<div class="spacer"></div><button class="btn" data-act="dlgclose">Close</button><button class="btn pri" data-act="helperinstall">Install…</button>`)}
