/* Mockup v4: Presets tab, Profiles tab, broken-file box. */
'use strict';
function brokenBox(key,what,br,effect,path){
  return `<div class="broken"><span class="bi">${ICON.file}</span><div><b>${esc(what)} ${br.newer?'was made by a newer version of Input Configurator.':'can’t be read.'}</b> ${esc(effect)} It stays read-only here.
    <div style="margin-top:4px"><code>~/.config/input-configurator/${esc(path)}</code> · ${esc(br.err)}</div>
    ${br.newer?'<div class="note2" style="margin-top:4px">It isn’t damaged: update the app, or restore the backup made before the update.</div>':''}
    <div class="acts"><button class="btn sm danger" data-act="reset-broken" data-v="${key}" ${tip('Writes a fresh file with the same id and keeps the broken one as '+path.split('/').pop()+'.broken. You can undo it.')}>Reset</button><button class="btn sm" data-act="showfile" data-v="${esc(path)}">Show the file</button>
    <span class="note2">Or fix it in a text editor: the app reloads it about 200 ms after you save.</span></div></div></div>`}

/* ---------- Presets tab ---------- */
function knownTypes(){return Object.keys(TYPES).filter(t=>!TYPES[t].unsupported&&(knownSlotsOfType(t).length||Object.keys(S.presets[t]||{}).length||Object.values(S.profiles).some(p=>Object.keys(p.use).some(k=>typeOf(k)===t))))}
function rPresetSide(){const q=S.filters.prlist.toLowerCase();const sel=S.msel.presets;
  let h=`<div class="side"><div class="lhead"><div class="h">Presets</div></div><div class="lfilter"><input placeholder="Filter…" data-filter="prlist" value="${esc(S.filters.prlist)}"></div>
    ${sel.length>1?`<div class="bulk">${sel.length} selected<div class="spacer"></div><button class="link" data-act="bulkexp" data-v="presets">Export…</button><button class="link" data-act="bulkdel" data-v="presets">Delete…</button></div>`:''}<div class="slist scroll">`;
  for(const type of knownTypes()){const t=TYPES[type];const conn=knownSlotsOfType(type).some(k=>S.slots[k].connected);
    const withG=knownSlotsOfType(type).some(hasGlobals);
    h+=`<div class="grp2" ${tip(t.ids+(conn?'':' · no device of this type is connected'))}>${ICON[t.icon].replace('width="18" height="18"','width="13" height="13"')}<span class="gn">${esc(t.name)}</span><button class="link" data-act="newpreset2" data-v="${type}" ${tip('New preset for '+t.name)}>+ New</button></div>`;
    const items=[BUILTIN.none,...(withG?[BUILTIN.nxg]:[]),...Object.values(S.presets[type]||{}).sort((a,b)=>a.name.localeCompare(b.name))];
    h+=items.map(p=>{const k=type+':'+p.id;const on=S.ptype===type&&S.ppid===p.id;const br=S.broken['preset:'+k];const u=p.locked?null:presetUsers(type,p.id).length;
      return `<div class="litem ${on?'sel':''} ${sel.includes(k)&&!on?'msel':''}" data-act="pickpreset" data-v="${k}" data-name="${esc(p.name.toLowerCase())}" style="${!q||p.name.toLowerCase().includes(q)?'':'display:none'};padding:5px 10px"><div class="nm">${p.locked?`<span style="color:var(--faint)">${ICON.lock}</span>`:''}${br?`<span class="wmk">${ICON.warn}</span>`:''}<span class="t" style="${p.locked?'color:var(--muted)':''}" ${tip(p.name)}>${esc(p.name)}</span>${p.locked?'':nameMark('preset',p,type)}<span class="spacer"></span><span class="note2">${p.locked?'built-in':br?'can’t be read':u?u+' use'+(u>1?'s':''):'unused'}</span></div></div>`}).join('');
  }
  return h+`</div><div class="foot"><button class="link" data-act="impopen">↓ Import…</button> · Ctrl / Shift / Ctrl+Shift+click to select several</div></div>`}
function rPresetCenter(){
  const type=S.ptype,p=presetObj(type,S.ppid),t=TYPES[type];if(!p)return `<div class="center"><div class="empty">Pick a preset.</div></div>`;
  const C=ctxPreset(type,p.id);const br=S.broken['preset:'+type+':'+p.id];
  const use=p.locked?null:presetUsage(type,p.id);const conn=knownSlotsOfType(type).some(k=>S.slots[k].connected);
  const nameErr=S.nameErr?`<span class="namewarn">${esc(S.nameErr)}</span>`:'';
  let h=`<div class="center"><div class="phead">${ICON[t.icon]}<input class="title" style="width:220px" value="${esc(p.name)}" data-chg="prname" ${p.locked||br?'disabled':''}>${nameErr}<span class="devtag">${esc(t.name)} · ${t.kind}</span>
    <div class="spacer"></div>${p.locked?'<span class="note2">Built-in, read-only</span>':`<button class="btn sm" data-act="duppreset2" ${br?'disabled':''}>⧉ Duplicate</button><button class="btn sm" data-act="convert" data-v="${type}:${p.id}" ${br?'disabled':''}>⇄ Convert to…</button><button class="btn sm" data-act="expopen" data-v="d:${type}:${p.id}" ${br?'disabled':''}>↑ Export…</button><button class="btn sm" data-act="delpreset" data-v="${type}:${p.id}">Delete…</button>`}</div>`;
  if(br)h+=brokenBox('preset:'+type+':'+p.id,'Preset “'+p.name+'”',br,S.lastGood['preset:'+type+':'+p.id]?'The last good version stays in use until you fix or reset the file.':'Profiles that use it put the device on No preset until it’s fixed or reset.','presets/'+type+'/'+p.id+'.toml');
  if(use){const prof=use.profiles.map(u=>u.p.name+(presetUsersSameProfile(use.profiles,u.p)>1?' ('+slotName(u.slot)+')':''));
    h+=`<div class="usedby">Used by: ${prof.length?limitNames(prof,3):'no profile'}${use.buttons.length?` · switched to by ${use.buttons.length} button${use.buttons.length>1?'s':''}`:''}${use.cycles.length?` · in ${use.cycles.length} cycle list${use.cycles.length>1?'s':''}`:''}
      ${t.dpi?`<div class="spacer"></div><span>Starting DPI stage</span><select class="sel-in" style="width:190px;padding:4px 8px" data-chg="startdpi" data-v="${type}:${p.id}">${startOpts(p.startDpi,S.dset['naga/1']?.dpi?.stages?.length||1)}</select>`:''}</div>`}
  if(!conn&&!p.locked)h+=`<div class="usedby"><span>No ${esc(t.name)} is connected: edit it here, on its drawing.</span></div>`;
  if(br&&!S.lastGood['preset:'+type+':'+p.id])return h+'</div>';
  if(p.locked)h+=`<div class="explain"><b>${esc(p.name)}</b> ${p.id==='none'?'is the device’s own behaviour: nothing grabbed, no device state changed, Global buttons off. It can’t be edited, renamed or exported. Picking it in a profile removes the device’s entry.':'keeps the device’s defaults but lets its Global buttons work. Offered for devices that have Global buttons.'}</div>`;
  else h+=(type==='naga'?`<div class="chead2" style="padding-top:8px"><div class="seg"><button class="${S.nagaView==='top'?'on':''}" data-act="nagaview" data-v="top">Top</button><button class="${S.nagaView==='side'?'on':''}" data-act="nagaview" data-v="side">Side panel</button></div></div>`:'')+`<div class="stagewrap" style="padding-top:8px"><div class="stage">${rStage(C)}</div>${type==='g910'||type==='lkbd'?'':rChangedCol(C)}</div><div style="height:12px"></div>`;
  return h+'</div>'}

/* ---------- Profiles tab ---------- */
function rProfileSide(){const q=S.filters.plist.toLowerCase(),custom=S.psort==='custom'&&!S.broken.settings;const sel=S.msel.profiles;
  return `<div class="side"><div class="lhead"><div class="h">Profiles · ${Object.keys(S.profiles).length}</div><button class="sbtn" data-act="newprofile">+ New</button></div>
    <div class="lfilter"><input placeholder="Filter…" data-filter="plist" value="${esc(S.filters.plist)}"></div>
    <div class="sortbar">Order <div class="seg sm"><button class="${S.psort==='alpha'||S.broken.settings?'on':''}" data-act="psort" data-v="alpha" ${S.broken.settings?'disabled':''}>A–Z</button><button class="${custom?'on':''}" data-act="psort" data-v="custom" ${S.broken.settings?'disabled '+tip('settings.toml can’t be read: the list is A–Z until it’s fixed'):tip('Drag the grip to reorder. Also the order of the title-bar menu and the tray.')}>Custom</button></div></div>
    ${sel.length>1?`<div class="bulk">${sel.length} selected<div class="spacer"></div><button class="link" data-act="bulkexp" data-v="profiles">Export…</button><button class="link" data-act="bulkdel" data-v="profiles">Delete…</button></div>`:''}
    <div class="plist scroll">${profList().map(p=>`<div class="pitem ${p.id===S.pid?'sel':''} ${sel.includes(p.id)&&p.id!==S.pid?'msel':''}" data-act="pickprofile" data-v="${p.id}" data-name="${esc(p.name.toLowerCase())}" ${custom?`draggable="true" data-drag="${p.id}"`:''} style="${p.name.toLowerCase().includes(q)?'':'display:none'}">${custom?'<span class="grip" title="Drag to reorder">'+GRIP+'</span>':''}<span class="nm">${esc(p.name||'Unnamed profile')}</span>${nameMark('profile',p)}${S.broken['profile:'+p.id]?`<span class="wm" ${tip('This file can’t be read')}>${ICON.warn}</span>`:''}${p.id===S.profile?'<span class="act-dot" title="Active profile"></span>':''}</div>`).join('')}</div>
    <div class="foot"><button class="link" data-act="impopen">↓ Import…</button> · Ctrl / Shift / Ctrl+Shift+click to select several</div></div>`}
function rProfilesPage(){
  const p=S.profiles[S.pid];if(!p)return '<div class="pagewrap"></div>';const active=p.id===S.profile;const br=S.broken['profile:'+p.id];
  const nameErr=S.nameErr?`<span class="namewarn">${esc(S.nameErr)}</span>`:'';
  let h=`<div class="pagewrap"><div class="phead"><input class="title" value="${esc(p.name)}" data-chg="pname" ${br?'disabled':''}>${nameErr}
     ${active?`<span class="pill ok">Active${S.paused?' (applies when you resume)':''}</span>`:`<button class="btn pri" data-act="activate" data-v="${p.id}" ${br?'disabled':''}>Activate</button>`}
     <div class="spacer"></div><button class="btn" data-act="dupprofile" ${br?'disabled':''}>⧉ Duplicate</button>
     <button class="btn" data-act="expopen" data-v="p:${p.id}" ${br?'disabled':''}>↑ Export…</button>
     <button class="btn" data-act="delprofile" ${Object.keys(S.profiles).length<2?'disabled '+tip('The last profile can’t be deleted'):''}>Delete…</button></div><div class="pscroll scroll">`;
  if(br)h+=brokenBox('profile:'+p.id,'Profile “'+p.name+'”',br,active?'The service uses the first readable profile instead.':'It can’t be activated until it’s fixed or reset.','profiles/'+p.id+'.toml');
  if(br&&!S.lastGood['profile:'+p.id])return h+'</div></div>';
  h+=`<div class="explain">A <b>profile</b> picks one <b>preset</b> for each device. Switch profiles for a whole setup (one per game), or switch one device’s preset on its own. A preset can be <b>shared</b> by several profiles, or by two identical devices. A device with no entry is on <b>No preset</b> (its own behaviour).</div>
    <div class="ptable"><div class="prow h"><div>Device</div><div>Preset</div><div>Also used by</div><div></div></div>`;
  for(const slot of Object.keys(S.slots).filter(k=>!TT(k).unsupported)){
    const type=typeOf(slot),info=entryInfo(slot,p),s=S.slots[slot];const pid=info.raw&&!info.missing?info.raw:info.pid;
    const others=pid==='none'||pid==='nxg'?[]:presetUsers(type,pid).filter(u=>!(u.p.id===p.id&&u.slot===slot));
    const g=Object.keys(S.dset[slot]?.glob||{}).length;
    h+=`<div class="prow ${s.connected?'':'off'}"><div class="dn"><div class="ic">${ICON[TYPES[type].icon]}</div><div class="t"><div>${esc(slotName(slot))}</div><small>${s.connected?'':'not connected'}${g?`${s.connected?'':' · '}<span style="color:var(--global)">${g} Global button${g>1?'s':''}</span>`:''}</small></div></div>
      <div><select class="sel-in" data-puse="${slot}" ${br?'disabled':''}>${presetList(type,slot).map(x=>`<option value="${x.id}" ${x.id===pid?'selected':''}>${esc(x.name)}</option>`).join('')}${info.missing?'<option selected>⚠ Preset missing</option>':''}<option value="__new">+ New preset…</option></select></div>
      <div class="also">${pid==='none'?'<span class="note2">the device’s own behaviour</span>':pid==='nxg'?'<span class="note2">only its Global buttons</span>':others.length?ICON.link+' '+limitNames(usersLabel(others)):'—'}</div>
      ${pid!=='none'&&pid!=='nxg'&&!info.missing?`<button class="link" data-act="editpreset" data-v="${type}:${pid}">Edit ↗</button>`:'<span></span>'}</div>`}
  h+=`</div><div class="explain">Switching: the title bar, the tray icon, or any button set to <b>Profile</b> (e.g. G910 M1–M3). Automatic switching per game comes later.</div></div></div>`;
  return h}
