/* Mockup v4: Devices tab (list, drawings, device settings, Test view) and the button editor. */
'use strict';

/* ---------- device list ---------- */
const VIRTUALS=[
  {name:'Virtual device of Razer Naga Trinity (Input Configurator)',icon:'virt',tip:'The app creates it to send this mouse’s remapped output. It can’t be remapped.'},
  {name:'Virtual device of Logitech G910 (Input Configurator)',icon:'virt',tip:'The app creates it to send this keyboard’s remapped output. It can’t be remapped.'},
  {name:'Virtual pad of Xbox One controller 1 (Input Configurator)',icon:'virt',tip:'What games see instead of the real pad while it is remapped. The app creates it; it can’t be remapped.'},
  {name:'Virtual pad of Guest pad (Input Configurator)',icon:'virt',tip:'Kept while its pad is asleep, so games keep the same controller. The app creates it; it can’t be remapped.'},
  {name:'Macro pointer (Input Configurator)',icon:'virt',tip:'Moves the pointer for macros with relative moves. The app creates it; it can’t be remapped.'},
];
const OTHERS=[
  {name:'Microsoft X-Box 360 pad 0',sub:'Steam Input',icon:'virt',tip:'Another program’s virtual device. Read-only: remapping it would mean two remappers fighting over it.'},
  {name:'Power Button',sub:'not a keyboard, mouse or controller',icon:'plug',tip:'Read-only: not a keyboard, mouse or controller node.'},
  {name:'HDA Intel PCH Headphone',sub:'audio jack',icon:'plug',tip:'Read-only: not a keyboard, mouse or controller node.'},
];
function rDevSide(){
  let h='<div class="side"><div class="h">Devices</div><div class="slist scroll">';
  for(const kind of ['mouse','keyboard','controller']){
    const slots=Object.keys(S.slots).filter(k=>TT(k).kind===kind);if(!slots.length)continue;
    h+=`<div class="h grp">${KIND_LABEL[kind]}</div>`+slots.map(devItem).join('');
  }
  if(S.set.showAll){
    h+=`<div class="h grp">Input Configurator’s own</div>`+VIRTUALS.map(v=>`<div class="dev ro" ${tip(v.tip)}><div class="ic">${ICON[v.icon]}</div><div class="tx"><div class="nm">${esc(v.name)}</div><div class="sub">read-only</div></div></div>`).join('');
    h+=`<div class="h grp">Other</div>`+OTHERS.map(v=>`<div class="dev ro" ${tip(v.tip)}><div class="ic">${ICON[v.icon]}</div><div class="tx"><div class="nm">${esc(v.name)}</div><div class="sub">${esc(v.sub)} · read-only</div></div></div>`).join('');
  }
  return h+`</div><div class="foot">${sw('showall',S.set.showAll,'Show all devices','Also list hidden devices: the app’s own virtual devices, other programs’ virtual devices and nodes such as the power button. They are read-only.')}
    Plug a device in and it shows up here. Devices without a drawing still work: press their buttons.</div></div>`}
function sw(act,on,label,t,cls=''){return `<div class="switch ${cls} ${on?'on':''}" data-act="${act}" ${t?tip(t):''}><div class="track"></div>${label}</div>`}
function devItem(slot){
  const s=S.slots[slot],t=TYPES[s.type],st=status(slot);const named=S.dset[slot]?.name;
  const ttip=(named?slotTech(slot)+'. ':'')+t.conn+' · '+t.ids+(t.generic&&!t.unsupported?'. Over another connection (cable, dongle, Bluetooth) it may count as a separate type with its own presets; Convert to… reuses a preset.':'');
  const pid=effPid(slot);const pn=t.unsupported?'':(S.temp[slot]?presetObj(s.type,S.temp[slot]).name+' (temporary)':presetObj(s.type,pid)?.name||'');
  const dotc={remapped:'var(--mapped)',error:'var(--err)',waiting:'var(--warn)',paused:'var(--accent)'}[st.cls];
  return `<div class="dev ${S.tab==='devices'&&S.slot===slot?'sel':''} ${s.connected?'':'off'}" data-act="device" data-v="${slot}" ${tip(ttip)}>
    <div class="ic">${ICON[t.icon]}${dotc?`<span class="mk" style="background:${dotc}"></span>`:''}</div><div class="tx"><div class="nm">${esc(slotName(slot))}</div>
    <div class="sub"><span class="st ${st.cls}" ${tip(st.tip)}>${esc(st.text)}</span>${pn?' · '+esc(pn):''}</div></div></div>`}

/* ---------- center ---------- */
function rCenter(){
  const slot=S.slot,s=S.slots[slot],t=TYPES[s.type],st=status(slot),C=ctxSlot(slot);
  const e=entryInfo(slot);const pid=C.pid;
  const users=pid==='none'||pid==='nxg'?[]:presetUsers(s.type,S.temp[slot]||pid).filter(u=>!(u.p.id===S.profile&&u.slot===slot));
  let segs=`<div class="seg"><button class="${S.view==='buttons'?'on':''}" data-act="view" data-v="buttons">Buttons</button><button class="${S.view==='settings'?'on':''}" data-act="view" data-v="settings">Device settings</button><button class="${S.view==='test'?'on':''}" data-act="view" data-v="test" ${tip('Raw and emitted events side by side')}>Test</button></div>`;
  if(s.type==='naga'&&S.view==='buttons')segs+=`<div class="seg"><button class="${S.nagaView==='top'?'on':''}" data-act="nagaview" data-v="top">Top</button><button class="${S.nagaView==='side'?'on':''}" data-act="nagaview" data-v="side">Side panel</button></div>`;
  const fix=st.fix?` <button class="link" data-act="fixaccess" style="font-size:11.5px">Fix device access</button>`:'';
  const head=`<div class="chead"><div style="min-width:0"><h2>${esc(slotName(slot))}${S.dset[slot]?.name?`<span class="note2" style="font-weight:400">${esc(slotTech(slot))}</span>`:''}</h2>
     <div class="meta"><span class="st ${st.cls}" ${tip(st.tip)}>${esc(st.text)}</span>${fix}${markers(slot,true).join('')}<span>${esc(t.conn)} · <span class="mono">${t.ids}</span></span>
     ${users.length?`<span class="mkr blue" ${tip('Changes here also apply there. You’ll be asked before the first change.')}>${ICON.link} Shared with ${limitNames(usersLabel(users))}</span>`:''}</div></div>
    <div class="spacer"></div>${t.unsupported?'':`<div class="dd">${S.menu==='preset'?rPresetMenu(slot):''}<button class="preset-btn" data-act="menu" data-v="preset"><span class="lbl">Preset</span><b>${esc(presetObj(s.type,S.temp[slot]||pid)?.name||'No preset')}</b>${S.temp[slot]?'<span class="mkr blue" style="padding:0 5px">temporary</span>':''}<span style="color:var(--faint)">▾</span></button></div>`}</div>`;
  let body='';
  if(S.view==='settings')body=`<div class="chead2">${segs}</div><div class="stagewrap"><div class="stage" style="align-items:flex-start">${rDevSettings(slot)}</div></div>`;
  else if(S.view==='test')body=`<div class="chead2">${segs}</div>${rTest(slot)}`;
  else body=`<div class="chead2">${segs}${ptfIndicator(slot)}</div>${padCallouts(slot)}
    <div class="stagewrap"><div class="stage ${S.drawFocus&&hasKeys(slot)?'focus':''}" data-act="stagefocus" data-stage="1" tabindex="0">${hasKeys(slot)&&s.connected?`<span class="ftag ${S.drawFocus?'':'off'}">${S.drawFocus?'Keys of this device go to press to find'+(s.type==='g910'?' · mockup: press your own keys, click G/M keys':s.type==='naga'?' · mockup: keys 1 … = are the side keys':''):'Click the drawing for press to find'}</span>`:''}${rStage(C)}</div>${s.type==='g910'||s.type==='lkbd'||t.unsupported?'':rChangedCol(C)}</div>
    ${rFeedback()}`;
  return `<div class="center">${head}${body}</div>`}
const hasKeys=slot=>['g910','lkbd','naga','mmo'].includes(typeOf(slot));
function ptfIndicator(slot){
  const s=S.slots[slot];
  if(TT(slot).unsupported)return '';
  if(S.capture)return `<div class="ptf capturing"><span class="dot"></span>Key capture on: device buttons aren’t being selected</div>`;
  if(!s.connected)return `<div class="ptf offp" ${tip('Click a button on the drawing to edit it. Changes apply when the device is back.')}><span class="dot"></span>Not connected: click a button to edit it</div>`;
  if(hasKeys(slot)&&!S.drawFocus)return `<div class="ptf offp" data-act="stagefocus"><span class="dot"></span>Press to find is off for keys: click the drawing</div>`;
  const extra=TT(slot).kind==='mouse'?' Wheel and middle click count only over the drawing.':'';
  return `<div class="ptf" ${tip('Pressing a button of this device selects it. Its action still fires, except profile, preset and DPI actions, which only say what they would do. Keys pressed with Ctrl are app shortcuts.'+extra)}><span class="dot"></span>Press a button on the device to select it</div>`}
function padCallouts(slot){
  if(!isPad(slot)||TT(slot).unsupported)return '';let h='';
  if(S.helper!=='ok'&&virtualPads().includes(slot))h+=`<div class="callout amber" style="margin:0 18px 8px">${'<span class="ci">'+ICON.ghost+'</span>'}<div><b>Games also see the real controller</b>, silent, next to the remapped one (a “ghost pad”). Most games ignore it; some give it a player number. The controller helper hides it while the pad is remapped.
    <div class="acts"><button class="link" data-act="helperinstall">Install the controller helper…</button><button class="link" data-act="dlg" data-v="helperwhy">What does it do?</button></div></div></div>`;
  if(S.inputplumber)h+=`<div class="callout red" style="margin:0 18px 8px"><span class="ci">${ICON.warn}</span><div><b>InputPlumber is running</b> and may already manage this controller. The app never fights it for the device: disable InputPlumber (<span class="mono">systemctl disable --now inputplumber</span>) or leave this controller on No preset.</div></div>`;
  return h}
function rStage(C){
  const s=S.slots[S.slot]||{},t=TYPES[C.type];
  if(t.unsupported)return `<div class="generic"><div class="big">${ICON.wheel}<b>Not supported yet</b>This controller doesn’t send standard gamepad buttons, so a virtual Xbox pad would drop its axes and buttons. It stays as it is. Support for wheels, flight sticks and arcade sticks comes after v1.</div></div>`;
  if(C.type==='naga')return S.nagaView==='top'?drawing(C,NAGA_TOP,nagaBody()):sidePanel(C);
  if(C.type==='xbox')return drawing(C,XBOX,`<path class="body" d="${XBOX_BODY}"/>`);
  if(C.type==='ds')return drawing(C,GPAD,`<path class="body" d="${XBOX_BODY}"/>`,'Generic gamepad drawing');
  if(C.type==='g910'||C.type==='lkbd')return keyboard(C);
  return generic(C);
}
function nagaBody(){return `<path class="body" d="M320 40 C 392 40 412 110 414 180 C 418 280 402 402 320 412 C 238 402 222 280 226 180 C 228 110 248 40 320 40 Z"/><rect x="306" y="66" width="28" height="84" rx="12" style="fill:var(--bg)"/>`}
function shapeSVG(h,cls){const a=`class="hs ${cls}" data-act="sel" data-v="${h.id}" data-flash="${h.id}"`;
  if(h.shape==='path')return `<path ${a} d="${h.d}"/>`;if(h.shape==='circle')return `<circle ${a} cx="${h.cx}" cy="${h.cy}" r="${h.r}"/>`;
  return `<rect ${a} x="${h.x}" y="${h.y}" width="${h.w}" height="${h.h}" rx="${h.rx||5}"/>`}
function coText(C,id,noBadge){const r=resolve(C,id);if(r.src==='qr')return '<span class="qmark">REC</span>Quick record';
  const e=entryOrDefault(r);return (r.src==='global'?'<span class="gmark">G</span>':'')+esc(actLabel(C,id,e))+(noBadge?'':behBadge(r.e))+(targetMissing(C,r.e)?' '+ICON.warn:'')}
function drawing(C,list,bodySvg,label){let lines='',shapes='',cos='';
  for(const h of list){const m=markCls(C,h.id),s=S.sel===h.id,cls=m+(s?' sel':'');shapes+=shapeSVG(h,cls);
    const lx=h.l[0]+(h.s==='l'?2:h.s==='r'?-2:0),ly=h.s==='c'?h.l[1]+12:h.l[1];
    lines+=`<polyline class="lead ${cls}" points="${lx},${ly} ${h.a[0]},${h.a[1]}"/><circle class="adot" cx="${h.a[0]}" cy="${h.a[1]}" r="2"/>`;
    cos+=`<div class="co ${h.s==='r'?'r':h.s==='c'?'c':''} ${cls}" data-act="sel" data-v="${h.id}" style="left:${h.l[0]/6.4}%;top:${h.l[1]/4.4}%"><div class="k">${esc(h.name)}</div><div class="v">${coText(C,h.id)}</div></div>`}
  return `<div class="draw" data-wheelzone="1"><svg viewBox="0 0 640 440">${bodySvg}${lines}${shapes}</svg>${cos}</div>${legend(C,label)}`}
function legend(C,label){const g=C.kind==='slot'&&hasGlobals(C.slot);const q=S.set.quick?.kind==='button'&&S.set.quick.type===C.type;
  return `<div class="legend"><span><span class="sw" style="background:var(--mapped-fill);border:1px solid var(--mapped)"></span>Changed</span><span><span class="sw" style="background:repeating-linear-gradient(135deg,var(--dis-fill) 0 3px,var(--dis-line) 3px 4px);border:1px solid var(--dis-line)"></span>Disabled</span>${g?'<span><span class="sw" style="background:var(--global-fill);border:1px dashed var(--global)"></span>Global button</span>':''}${q?'<span><span class="sw" style="background:var(--rec-soft);border:1px dashed var(--rec)"></span>Quick record (Settings)</span>':''}${label?`<span>${label}</span>`:''}</div>`}
function sidePanel(C){
  const slot=S.slot,inUse=C.kind==='slot'?S.state[slot]?.panel||12:S.pview||12;let inner='';
  const tile=(id,num,style='')=>{const m=markCls(C,id),s=S.sel===id,ro=inp('naga',id)?.ro;const r=resolve(C,id);
    return `<div class="tile ${m} ${s?'sel':''} ${ro?'ro':''}" data-act="sel" data-v="${id}" data-flash="${id}" style="${style}"><div class="num">${num}</div><div class="val">${ro?'not supported yet':coText(C,id,true)}</div>${r.e&&r.e.b!=='normal'?`<div>${behBadge(r.e)}</div>`:''}</div>`};
  if(inUse===12)inner=`<div class="grid12">${SIDE_KEYS.map((_,i)=>tile('s'+(i+1),i+1)).join('')}</div>`;
  else if(inUse===7){const order=[1,2,3,7,6,5,4];inner=order.map((n,i)=>{const ang=Math.PI+i*(2*Math.PI/7);const x=128+Math.cos(ang)*112,y=160+Math.sin(ang)*112;return tile('p7_'+n,n,`position:absolute;left:${x}px;top:${y}px;width:82px;height:68px`)}).join('')}
  else inner=[0,1].map(i=>tile('p2_'+(i+1),i+1,`position:absolute;left:80px;top:${90+i*120}px;width:180px;height:100px`)).join('');
  const chips=C.kind==='slot'?[12,7,2].map(n=>`<button class="chip ${inUse===n?'on':''} ${n===2?'dis':''}" data-act="${n===2?'':'panel'}" data-v="${n}" ${n===2?tip('The 2-button panel’s buttons need the Razer protocol: after v1.'):tip('Pick the panel attached to your mouse. Swapping the panel selects it automatically.')}>${n} buttons${n===2?'<small>not supported yet</small>':inUse===n?'<small class="inuse">● In use</small>':'<small>&nbsp;</small>'}</button>`).join('')
    :[12,7,2].map(n=>`<button class="chip ${inUse===n?'on':''} ${n===2?'dis':''}" data-act="${n===2?'':'pview'}" data-v="${n}">${n} buttons${n===2?'<small>not supported yet</small>':'<small>&nbsp;</small>'}</button>`).join('');
  return `<div class="sp-wrap"><div class="sp-opts"><div class="t">Side panel</div>${chips}<div class="note">Each panel keeps its own mappings.${C.kind==='slot'?' The panel in use is the one the app remaps.':''}</div></div>
    <div class="panel" style="${inUse===12?'':'display:block'}">${inner}</div></div>${legend(C)}`}
function keyboard(C){let svg='';const g910=C.type==='g910';
  for(const kk of KEYS){if(!g910&&kk.g)continue;const m=markCls(C,kk.code),s=S.sel===kk.code;
    const cls=`key ${kk.g?'g':''} ${m} ${s?'sel':''}`;const x=kk.x*U+2,y=kk.y*U+2,w=kk.w*U-4,h=kk.h*U-4;let shape;
    if(kk.enter){const x0=kk.x*U+2,x1=(kk.x+1.5)*U-2,xm=(kk.x+.25)*U+2,y0=3.4*U+2,ym=4.4*U+2,y1=5.4*U-2;shape=`<polygon points="${x0},${y0} ${x1},${y0} ${x1},${y1} ${xm},${y1} ${xm},${ym} ${x0},${ym}"/>`}
    else shape=`<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="5"/>`;
    let txt=`<text x="${x+6}" y="${y+14}">${esc(kk.label)}</text>`;
    if(m){const r=resolve(C,kk.code);let l=r.src==='qr'?'REC':(r.src==='global'?'G·':'')+actLabel(C,kk.code,entryOrDefault(r));const max=Math.floor(w/5.6);if(l.length>max)l=l.slice(0,max-1)+'…';txt+=`<text class="m" x="${x+5}" y="${y+h-6}">${esc(l)}</text>`}
    svg+=`<g class="${cls}" data-act="sel" data-v="${kk.code}" data-flash="${kk.code}">${shape}${txt}</g>`}
  const minX=g910?-4:MX*U-4;
  return `<div class="kbd"><svg viewBox="${minX} -4 ${(PX+4)*U+8-(g910?0:MX*U)} ${7.4*U+8}">${svg}</svg>
    <div class="kbd-legend">${g910?'<span><span class="sw" style="background:var(--gkey);border:1px solid var(--gkey-line)"></span>G / M keys (unlocked by the app while a preset is active)</span>':'<span>Generic keyboard drawing: keys not drawn (e.g. Calculator) are reached with press to find</span>'}<span><span class="sw" style="background:var(--mapped-fill);border:1px solid var(--mapped)"></span>Changed</span><span><span class="sw" style="background:repeating-linear-gradient(135deg,var(--dis-fill) 0 3px,var(--dis-line) 3px 4px);border:1px solid var(--dis-line)"></span>Disabled</span>${C.kind==='slot'&&hasGlobals(C.slot)?'<span><span class="sw" style="background:var(--global-fill);border:1px dashed var(--global)"></span>Global button</span>':''}${S.set.quick?.type===C.type?'<span><span class="sw" style="background:var(--rec-soft);border:1px dashed var(--rec)"></span>Quick record</span>':''}<span>Labels follow your layout (fr)</span></div>
    ${changedRow(C)}</div>`}
function changedRow(C){const ids=changedIds(C);if(!ids.length)return '<div class="changedrow note2">Changed buttons show here.</div>';
  return `<div class="changedrow">${ids.map(id=>chip(C,id)).join('')}</div>`}
function chip(C,id){const r=resolve(C,id);const cls=r.src==='global'?'glob':r.e?.a.t==='disabled'?'dis':'';
  return `<div class="cchip ${cls} ${S.sel===id?'sel':''}" data-act="selgo" data-v="${id}"><b>${r.src==='global'?'<span class="gmark">G</span>':r.src==='qr'?'<span class="qmark">REC</span>':''}${esc(inputName(C.type,id))}</b><span>→ ${r.src==='qr'?'Quick record':esc(actLabel(C,id,entryOrDefault(r)))}</span>${behBadge(r.e)}</div>`}
function rChangedCol(C){const ids=changedIds(C);
  return `<div class="chlist"><div class="t">Changed buttons · ${ids.length}</div><div class="items scroll">${ids.length?ids.map(id=>chip(C,id)).join(''):`<div class="empty2">${C.pid==='none'?'No preset: nothing is changed.':'Nothing changed yet. Click a button, or press it on the device.'}</div>`}</div>
    ${TYPES[C.type].generic?'<div class="note">Inputs that aren’t drawn are reached with press to find; this list brings you back to them.</div>':''}</div>`}
function generic(C){const list=inputsOf(C.type);
  return `<div class="generic"><div class="big">${ICON.target}<b>No drawing for this device yet</b>Press any button on it, or pick one below.</div>
    <div class="glist">${list.map(g=>{const m=markCls(C,g.id),s=S.sel===g.id;return `<div class="gitem ${m} ${s?'sel':''}" data-act="sel" data-v="${g.id}" data-flash="${g.id}"><div class="k">${esc(g.name)}</div><div class="v">${coText(C,g.id)}</div></div>`}).join('')}</div></div>`}
function rFeedback(){const f=S.fb;
  if(!f)return `<div class="feedback"><span class="fl">Live</span><span>Press a button on the device: what it does shows here.</span></div>`;
  return `<div class="feedback ${f.fresh?'flash':''}"><span class="fl">Live</span><b>${esc(f.name)}</b><span class="arrow">→</span>${f.would?`<span class="would">would ${esc(f.text)}</span><span class="note2">(not done while you inspect the button)</span>`:`<span class="out">${esc(f.text)}</span>`}</div>`}

/* ---------- Preset menu (Devices tab) ---------- */
function rPresetMenu(slot){
  const type=typeOf(slot),cur=effPid(slot),ms=S.msel.presets.filter(x=>x.startsWith(type+':'));
  const items=presetList(type,slot).map(p=>{const u=presetUsers(type,p.id).length;const br=S.broken['preset:'+type+':'+p.id];const on=ms.includes(type+':'+p.id);
    return `<div class="mi ${on?'msel':''}" data-act="usepreset" data-v="${p.id}" ${br?tip('This file can’t be read: '+br.err):''}><span class="check">${p.id===cur?'✓':''}</span>${p.locked?ICON.lock+'&nbsp;':''}${br?`<span class="wmk">${ICON.warn}</span>`:''}${esc(p.name)}<span class="sub2">${p.locked?'read-only':br?'can’t be read':u?u+' use'+(u>1?'s':''):'unused'}</span></div>`}).join('');
  const curP=presetObj(type,S.temp[slot]||cur);const lk=curP.locked;
  return `<div class="menu" style="width:330px"><div class="mh">${esc(slotName(slot))} presets</div>
    <div class="mscroll">${items}</div>${ms.length>1?`<div class="mnote">${ms.length} selected: <button class="link" data-act="bulkdel" data-v="presets">Delete…</button> · <button class="link" data-act="bulkexp" data-v="presets">Export…</button></div>`:'<div class="mnote">Ctrl+click, Shift+click or Ctrl+Shift+click to select several.</div>'}
    ${S.temp[slot]?`<div class="mnote">“${esc(curP.name)}” is temporary (set by a button). Picking a preset here changes the profile and ends it.</div>`:''}
    <div class="sep"></div>
    <div class="mi ${lk?'disabled':''}" data-act="${lk?'':'duppreset'}"><span class="check">⧉</span>Duplicate preset “${esc(curP.name)}”</div>
    <div class="mi" data-act="newpreset"><span class="check">+</span>New preset</div>
    <div class="mi ${lk?'disabled':''}" data-act="${lk?'':'renpreset'}"><span class="check">✎</span>Rename…</div>
    <div class="mi ${lk?'disabled':''}" data-act="${lk?'':'convert'}" data-v="${type}:${curP.id}"><span class="check">⇄</span>Convert to…<span class="sub2">opens the Presets tab</span></div>
    <div class="mi ${lk?'disabled':''}" data-act="${lk?'':'delpreset'}" data-v="${type}:${curP.id}"><span class="check">🗑</span>Delete…</div>
    <div class="sep"></div>
    <div class="mi ${lk?'disabled':''}" data-act="${lk?'':'expopen'}" data-v="d:${type}:${curP.id}"><span class="check">↑</span>Export this preset…</div>
    <div class="mi" data-act="impopen"><span class="check">↓</span>Import…</div></div>`}

/* ---------- device settings ---------- */
function rDevSettings(slot){
  const s=S.slots[slot],t=TYPES[s.type],ds=S.dset[slot]||{};const br=S.broken['dset:'+slot];
  if(t.unsupported)return `<div class="dset"><div class="card"><h4>Not supported yet</h4><div class="d">This controller has no settings in v1.</div></div></div>`;
  let h='<div class="dset scroll">';
  if(br)h+=brokenBox('dset:'+slot,'Device settings of '+slotName(slot),br,'Its name, Global buttons and DPI stages can’t be used. '+(S.lastGood['dset:'+slot]?'The last good version stays in use until you fix or reset the file.':'The device behaves natively.'),'devices/'+s.type+'/'+s.n+'.toml');
  const ro=!!br;
  h+=`<div class="card"><h4>Name</h4><div class="d">Shown instead of “${esc(slotTech(slot).replace(/ 1$/,knownSlotsOfType(s.type).length>1?' 1':''))}” everywhere in the app.</div>
    <div class="row3"><input class="txt-in" style="width:280px" placeholder="${esc(TYPES[s.type].name+(knownSlotsOfType(s.type).length>1?' '+s.n:''))}" value="${esc(ds.name||'')}" data-chg="slotname" ${ro?'disabled':''}>${isPad(slot)&&s.connected?`<button class="btn" data-act="identify" ${tip('Rumbles this controller twice, so you know which one it is.')}>Identify</button>`:''}</div></div>`;
  if(t.dpi)h+=rDpiCard(slot,ro);
  const globs=Object.keys(ds.glob||{});const inactive=profList().filter(p=>entryInfo(slot,p).pid==='none').map(p=>p.name+' (No preset)');
  h+=`<div class="card"><h4><span class="gmark">G</span>Global buttons · ${globs.length}</h4><div class="d">Same in every preset of this ${DEVWORD[t.kind]}, except No preset. Turn on “Global button” in a button’s editor to add one.</div>
    ${globs.length?globs.map(id=>`<div class="cchip glob" style="display:inline-block;margin:0 6px 6px 0" data-act="selgo" data-v="${id}"><b style="display:inline">${esc(inputName(s.type,id))}</b> <span>→ ${esc(actLabel(ctxSlot(slot),id,ds.glob[id]))}</span></div>`).join(''):'<div class="note2">None yet.</div>'}
    ${globs.length&&inactive.length?`<div class="note">Not active in: ${limitNames(inactive,3)}</div>`:''}</div>`;
  const known=s.connected?'':s.keptPad?'Known through its kept virtual pad: games still see its controller.':'Known through its device settings or profile entries.';
  h+=`<div class="card"><h4>Slot</h4><div class="d">${esc(slotTech(slot))}: slot ${s.n} of its type. Identical devices are told apart by connection order: the first one connected fills slot 1.${isPad(slot)?' For controllers this is normally player order.':''} ${known}</div>
    <div class="row3">${s.connected?'<span class="note2">Connected. Forget this slot is offered while it isn’t connected.</span>':`<button class="btn" data-act="dlg" data-v="forget">Forget this slot…</button>`}
    ${!s.connected&&s.keptPad?`<button class="btn" data-act="dlg" data-v="release" ${tip('Destroys only its virtual pad. The slot keeps its settings.')}>Release this controller…</button>`:''}
    <button class="btn" data-act="expopen" data-v="s:${slot}">↑ Export device settings…</button></div></div>`;
  return h+'</div>'}
function rDpiCard(slot,ro){
  const ds=S.dset[slot]||{},st=S.state[slot]||{},t=TT(slot);const custom=ds.dpi?.custom;const stages=custom?ds.dpi.stages:[st.ownDpi||1800];
  const now=st.dpiNow;const pidE=effPid(slot);const pr=presetObj(typeOf(slot),pidE);
  const rows=stages.map((v,i)=>`<div class="dpirow ${now===v?'act':''}"><div class="radio ${now===v?'on':''}" data-act="dpinow" data-v="${v}" ${tip('Apply this stage now (until the next DPI action or preset change)')}><span class="o"></span>Stage ${i+1}</div>
      <input type="range" min="${t.dpi.min}" max="${t.dpi.max}" step="${t.dpi.step}" value="${v}" data-dpi="${i}" ${ro?'disabled':''}><div class="mono" style="text-align:right">${v} DPI</div>
      <button class="ib" data-act="dpidel" data-v="${i}" ${stages.length<2||!custom||ro?'disabled':''} ${tip('Delete this stage')}>✕</button></div>`).join('');
  return `<div class="card"><h4>DPI stages</h4><div class="d">DPI actions on this mouse’s buttons switch between these stages, in every preset. No button changes DPI until you give it a DPI action. ${t.dpi.min}–${t.dpi.max.toLocaleString('en')} DPI in steps of ${t.dpi.step}.</div>
    ${custom?'':`<div class="callout blue" style="margin:0 0 8px"><span class="ci">${ICON.info}</span><div>One automatic stage: <b>${st.ownDpi||1800} DPI</b>, read from the mouse when it connected. It isn’t saved until you edit the stages.</div></div>`}
    ${rows}<div class="row3"><button class="btn sm" data-act="dpiadd" ${stages.length>=10||ro?'disabled':''}>+ Add stage</button>${custom?`<button class="btn sm" data-act="dpiown" ${ro?'disabled':''} ${tip('Removes the stages and goes back to the DPI the mouse had when it connected')}>Use the mouse’s own DPI</button>`:''}<span class="note2">${stages.length} of 10 stages · in use now: ${now||st.ownDpi||1800} DPI</span></div>
    ${pidE!=='none'&&pidE!=='nxg'?`<div class="field" style="margin-top:12px"><label>Starting stage for preset “${esc(pr.name)}”</label><select class="sel-in" style="width:260px" data-chg="startdpi" data-v="${typeOf(slot)}:${pidE}">${startOpts(pr.startDpi,stages.length)}</select><div class="hint">Applied when this preset becomes active. Each preset has its own; the stages are shared.</div></div>`:''}</div>`}
function startOpts(v,n){return `<option value="" ${!v?'selected':''}>Mouse’s own DPI</option>`+Array.from({length:Math.max(n,v||0)},(_,i)=>`<option value="${i+1}" ${v===i+1?'selected':''}>Stage ${i+1}${i+1>n?' (missing: uses the last stage)':''}</option>`).join('')}

/* ---------- Test view ---------- */
function rTest(slot){
  const raw=[...TEST_SAMPLE.raw,...S.testLog.filter(x=>x.col==='raw').map(x=>x.r)],out=[...TEST_SAMPLE.out,...S.testLog.filter(x=>x.col==='out').map(x=>x.r)];
  const row=r=>`<div><span class="ts">${r[0]}</span><span><span class="hl">${esc(r[1])}</span>${r[2]?' '+esc(r[2]):''}${r[3]&&!r[3].startsWith('side')&&r[3]!=='main'?` <span class="ts">(${esc(r[3])})</span>`:r[3]?` <span class="ts">${esc(r[3])}</span>`:''}</span></div>`;
  return `<div class="testv"><div class="testbar"><div class="seg sm"><button class="${S.testDev==='this'?'on':''}" data-act="testdev" data-v="this">${esc(slotName(slot))}</button><button class="${S.testDev==='all'?'on':''}" data-act="testdev" data-v="all">All devices</button></div>
      <button class="btn sm" data-act="testpause">${S.testPaused?'▶ Resume':'❚❚ Pause'}</button><button class="btn sm" data-act="testclear">Clear</button>
      <div class="spacer"></div><span class="note2">${ICON.lock} Shown only while this window is open, never written to a log (it contains keystrokes).</span></div>
    <div class="tcols"><div class="tcol"><div class="th">Raw events <span>what the device sends</span></div><div class="tlog scroll">${raw.map(row).join('')}</div></div>
      <div class="tcol"><div class="th">Emitted events <span>what the app sends, by virtual device</span></div><div class="tlog scroll">${out.map(row).join('')}</div></div></div>
    <div class="note2">Type on the selected device to see events (mockup: your own keyboard when the G910 is selected).</div></div>`}

/* ---------- button editor ---------- */
function rEditor(){
  const C=curCtx();const t=TYPES[C.type];
  if(S.tab==='presets'&&!presetObj(C.type,C.pid))return `<div class="ed"><div class="ed-scroll"><div class="empty">Pick a preset.</div></div></div>`;
  if(S.tab==='presets'&&presetObj(C.type,C.pid).locked)return `<div class="ed"><div class="ed-scroll"><div class="empty">${ICON.lock.replace(/width="11" height="11"/,'width="28" height="28"')}<br><b style="color:var(--text)">Built-in preset</b><br>It can’t be edited. Create a preset to remap this device.</div></div></div>`;
  const foot=C.kind==='slot'?`Changes apply instantly · preset “${esc(presetObj(C.type,C.pid)?.name)}”`:`Changes apply instantly to every slot using “${esc(presetObj(C.type,C.pid)?.name)}”`;
  if(t.unsupported)return `<div class="ed"><div class="ed-scroll"><div class="empty">${ICON.wheel}<br><b>Not supported yet</b><br>This controller is listed so you know the app sees it.</div></div></div>`;
  if(!S.sel)return `<div class="ed"><div class="ed-scroll"><div class="empty">${ICON.target}<br><b style="color:var(--text)">Pick a button</b><br>Click it on the drawing${C.kind==='slot'&&S.slots[S.slot].connected?',<br>or just press it on the device':''}.</div>
    ${C.kind==='slot'&&C.pid==='none'?noPresetBox(C,null):''}</div><div class="ed-foot">${foot}</div></div>`;
  const id=S.sel,r=resolve(C,id),e=entryOrDefault(r);
  const head=`<div style="display:flex;align-items:flex-start;gap:8px"><div style="flex:1;min-width:0"><h3>${esc(inputName(C.type,id))}</h3>${inp(C.type,id)?.note?`<div class="note2" style="margin-top:3px">${esc(inp(C.type,id).note)}</div>`:''}<div class="meta">Default: ${esc(defNothing(C.type,id)?(isPad(C.slot||'')?'nothing on the virtual pad':'nothing'):defOf(C.type,id))}${C.type==='g910'&&inp('g910',id)?.g&&!inp('g910',id).nothing?' (what it types without the app)':''}</div></div>
    ${!r.ro&&isChanged(r.e)&&r.src!=='global'?'<button class="link" data-act="reset">Reset</button>':''}</div>`;
  let body='';
  if(inp(C.type,id)?.ro)body=`<div class="lockbox">${ICON.lock}<div><b>Not supported yet.</b> The 2-button panel’s buttons emit nothing until the app speaks the Razer protocol (after v1).</div></div>`;
  else if(r.src==='qr')body=`<div class="callout" style="border-color:var(--rec-line);background:var(--rec-soft)"><span class="ci" style="color:var(--rec)">●</span><div><b>Quick record (set in Settings).</b> Pressing it starts and stops a macro recording, anywhere. It never makes the app grab this ${DEVWORD[t.kind]} by itself.${unlockNote(C.type,id)?' '+esc(unlockNote(C.type,id)):''}
      <div class="acts"><button class="link" data-act="gosettings" data-v="quick">Change in Settings</button></div></div></div>
      ${r.replaced?`<div class="replaced">Its mapping here, <span>${esc(actLabel(C,id,r.replaced))}</span>, is kept: “replaced by Quick record”.</div>`:''}`;
  else if(C.kind==='slot'&&C.pid==='none')body=noPresetBox(C,id,r);
  else if(r.ro&&S.broken['preset:'+C.type+':'+C.pid])body=`<div class="lockbox">${ICON.file}<div><b>This preset’s file can’t be read</b>, so it is read-only. Reset it from the Presets tab.</div></div>`;
  else if(C.kind==='slot'&&C.pid==='nxg'&&r.src!=='global')body=`<div class="lockbox">${ICON.lock}<div><b>No preset (except Global buttons)</b>: only Global buttons work; every other button keeps the device’s default and can’t be remapped. Make this one a Global button to change it here.</div></div>${globalRow(C,id,r)}
      <button class="btn pri" data-act="newpreset" style="margin-top:12px;width:100%">+ Create a preset</button>`;
  else if(r.ro&&C.kind==='slot'&&r.src==='global')body=`<div class="lockbox">${ICON.file}<div><b>This device’s settings file can’t be read</b>, so its Global buttons are read-only. Reset it in Device settings.</div></div>`;
  else body=(C.kind==='slot'?globalRow(C,id,r):'')+actionSection(C,id,e,r)+behaviourSection(C,id,e)+extraCallouts(C,id,e,r);
  const ftxt=r.src==='global'?`<span class="gmark">G</span>Global button · device settings of ${esc(slotName(C.slot))}`:foot;
  return `<div class="ed"><div class="ed-scroll scroll">${head}${body}</div><div class="ed-foot">${ftxt}<div class="spacer"></div>${C.kind==='slot'&&S.slots[S.slot].connected&&!r.ro?`<button class="link" data-act="simpress" style="font-size:11px" ${tip('Mockup only: what pressing it on the device would show')}>mockup: press</button>`:''}</div></div>`}
function noPresetBox(C,id,r){
  const slot=C.slot,t=TT(slot);let h='';
  const coop=isPad(slot)&&virtualPads().includes(slot);
  h+=`<div class="lockbox">${ICON.lock}<div><b>No preset</b> is this ${DEVWORD[t.kind]}’s own behaviour and can’t be changed.${coop?` It is still passed through its own virtual pad, so it shows <b>Remapped</b>: ${virtualPads().some(k=>k!==slot&&typeOf(k)===typeOf(slot))?`another ${esc(t.name)} is remapped, and all pads of a type are virtualised together so player order holds`:'it is <b>Controller 1</b>, which receives the controller output of keyboard or mouse buttons'}. Its buttons do what they do natively.`:' Nothing is grabbed and nothing is changed.'} Create a preset to start remapping; it starts from these defaults.</div></div>`;
  if(r?.inactiveGlobal)h+=`<div class="callout purple"><span class="ci"><span class="gmark">G</span></span><div>This is a Global button (${esc(actLabel(C,id,r.inactiveGlobal))}), inactive here: No preset turns Global buttons off. Pick <b>No preset (except Global buttons)</b> to keep only them.</div></div>`;
  if(isPad(slot)&&t.xboxType===false)h+=`<div class="callout amber"><span class="ci">${ICON.warn}</span><div>This controller will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features.</div></div>`;
  h+=`<button class="btn pri" data-act="newpreset" style="margin-top:12px;width:100%">+ Create a preset</button><div class="note" style="text-align:center">or pick an existing one from the Preset menu</div>`;
  return h}
function globalRow(C,id,r){const on=r.src==='global';const slot=C.slot;
  const inactive=profList().filter(p=>entryInfo(slot,p).pid==='none').map(p=>p.name+' (No preset)');
  return `<div class="globrow ${on?'on':''}"><div class="gt"><div style="font-weight:500">Global button</div><div class="d">Same in every preset, except No preset</div></div>${sw('global',on,'','Make this button’s mapping belong to the device instead of the preset','global')}</div>
    ${on&&inactive.length?`<div class="note">Not active in: ${limitNames(inactive,2)}</div>`:''}
    ${on&&r.replaced&&isChanged(r.replaced)?`<div class="replaced">This preset’s own mapping, <span>${esc(actLabel(C,id,r.replaced))}</span>, is “replaced by the Global button” and comes back when you turn it off.</div>`:''}`}
function actionSection(C,id,e,r){
  const t=e.a.t,dpiOk=TYPES[C.type].dpi;
  const tiles=ACTIONS.filter(([k])=>k!=='dpi'||dpiOk||t==='dpi').map(([k,l])=>`<div class="atile ${t===k?'on':''}" data-act="atype" data-v="${k}" ${k==='macro'?tip(ONLINE_TIP):k==='pad'?tip(isPad(C.slot||'')?'Sends a button of this controller’s virtual pad':'Sends a controller button to '+controller1Label()):''}>${ICON['t_'+k]}${l}</div>`).join('');
  const restored=S.restored===t?`<div class="restored">↺ Restored your previous ${t==='key'?'key':t} setting</div>`:'';
  let d='';
  if(t==='default')d=`<div class="note">Does what it does out of the box: <b>${esc(defNothing(C.type,id)?'nothing':defOf(C.type,id))}</b>.${isTrigger(C.type,id)&&e.b==='normal'?' Its analog value passes through.':''}</div>`;
  if(t==='key')d=`<div class="field"><label>Key or shortcut</label><div class="kf-row">${keyField('btn',e.a.v)}<button class="btn ${S.keylist?'pri':''}" data-act="keylist" ${tip('Pick from every key the app can send, including keys your keyboard doesn’t have')}>${ICON.list} List</button></div>${S.keylist?keyList():''}${restored}</div>`;
  if(t==='mouse')d=selField('Mouse button or wheel',MOUSE_OUT,e.a.v)+restored;
  if(t==='pad'){const c1=controller1Label();const own=isPad(C.slot||'');const lbl=C.kind==='preset'&&TYPES[C.type].kind==='controller'?'Sent on the controller’s own virtual pad':own?'Sent on this controller’s virtual pad':'Sent to '+c1;
    d=selField(lbl,PAD_OUT,e.a.v)+restored;
    const c1s=controller1Slot();if(!own&&c1s&&TYPES[typeOf(c1s)].xboxType===false)d+=`<div class="callout amber"><span class="ci">${ICON.warn}</span><div>${esc(slotName(c1s))} becomes Controller 1 and will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features.</div></div>`;
    if(!own&&c1==='Controller 1 (no controller connected)')d+=`<div class="note">No controller is connected: the app creates a virtual pad for this output. The first controller you connect takes it over and becomes player 1.</div>`}
  if(t==='dpi'){const n=C.kind==='slot'?(S.dset[C.slot]?.dpi?.custom?S.dset[C.slot].dpi.stages.length:1):4;const wheel=isWheelInput(C.type,id);
    const opts=[['next','Next DPI stage'],['prev','Previous DPI stage'],...Array.from({length:n},(_,i)=>['set:'+(i+1),'Set DPI stage '+(i+1)]),...(wheel?[]:Array.from({length:n},(_,i)=>['hold:'+(i+1),'Hold for DPI stage '+(i+1)+' (sniper)']))];
    d=`<div class="field"><label>DPI action</label><select class="sel-in" data-chg="aval">${opts.map(([v,l])=>`<option value="${v}" ${v===e.a.v?'selected':''}>${l}</option>`).join('')}</select>
      <div class="hint">${String(e.a.v).startsWith('hold:')?'Stage '+e.a.v.slice(5)+' while held; back to the previous DPI on release.':'Stages are set in Device settings.'}${wheel?' A wheel step can’t be held, so “Hold for DPI stage” isn’t offered.':''}</div></div>${restored}`}
  if(t==='profile')d=profileDetail(C,id,e)+restored;
  if(t==='disabled')d=`<div class="note">This button won’t do anything. The emergency stop still works on physical keys whatever you disable.</div>`;
  if(t==='macro'){const mm=S.macros[e.a.v];
    const opts=Object.values(S.macros).map(m=>`<option value="${m.id}" ${m.id===e.a.v?'selected':''}>${esc(m.name)}${m.unsafe?' (unsafe)':''}</option>`).join('')+(mm?'':`<option selected>(missing macro)</option>`);
    d=`<div class="field"><label>Macro</label><div class="row2"><select class="sel-in" data-chg="macrosel">${opts}</select><button class="btn" data-act="editmacro" ${mm?'':'disabled'}>Edit ↗</button></div>
      <div class="note">${mm?`${mm.steps.length} steps · ${mm.steps.slice(0,4).map(stepShort).join(' · ')}${mm.steps.length>4?' …':''}`:''}</div>
      <button class="link" style="margin-top:8px" data-act="newmacro" data-v="assign">+ Record a new macro for this button ↗</button></div>${restored}`}
  return `<div class="sec"><div class="t">What it does</div><div class="tiles">${tiles}</div>${d}</div>`}
function selField(label,opts,v){return `<div class="field"><label>${esc(label)}</label><select class="sel-in" data-chg="aval">${opts.map(o=>`<option ${o===v?'selected':''}>${esc(o)}</option>`).join('')}</select></div>`}
function profileDetail(C,id,e){
  const v=e.a.v,type=C.type,slot=C.slot;const word=DEVWORD[TYPES[type].kind];
  const scopeSeg=`<div class="seg" style="width:100%"><button style="flex:1" class="${v.scope==='profile'?'on':''}" data-act="pscope" data-v="profile">Whole profile</button><button style="flex:1" class="${v.scope==='device'?'on':''}" data-act="pscope" data-v="device">Only this ${word}’s preset</button></div>`;
  const modes=v.scope==='profile'?[['next','Next profile'],['prev','Previous profile'],['fixed','A profile'],['cycle','Cycle through a list']]:[['fixed','A preset'],['cycle','Cycle through a list']];
  let h=`<div class="field">${scopeSeg}</div><div class="field"><label>Switch to</label><select class="sel-in" data-chg="pmode">${modes.map(([k,l])=>`<option value="${k}" ${v.mode===k?'selected':''}>${l}</option>`).join('')}</select></div>`;
  const pool=v.scope==='profile'?profList().map(p=>({id:p.id,name:p.name})):presetList(type,slot).map(p=>({id:p.id,name:p.name}));
  if(v.mode==='fixed')h+=`<div class="field"><select class="sel-in" data-chg="ptarget">${pool.map(p=>`<option value="${p.id}" ${p.id===v.target?'selected':''}>${esc(p.name)}</option>`).join('')}${v.target&&!pool.find(p=>p.id===v.target)?'<option selected>(missing)</option>':''}</select></div>`;
  if(v.mode==='cycle'){const nm=x=>pool.find(p=>p.id===x)?.name||'(missing)';
    h+=`<div class="field"><div class="lbl" style="color:var(--muted);font-size:12px">Each press goes to the next one, wrapping around${v.scope==='device'?'':''}:</div><div class="cyc">${v.list.length?v.list.map((x,i)=>`<div class="ci"><span class="i">${i+1}</span><span class="n">${esc(nm(x))}</span><button class="ib" data-act="cycup" data-v="${i}" ${i===0?'disabled':''}>▲</button><button class="ib" data-act="cycdn" data-v="${i}" ${i===v.list.length-1?'disabled':''}>▼</button><button class="ib" data-act="cycdel" data-v="${i}">✕</button></div>`).join(''):'<div class="ci note2">Empty list: add at least two.</div>'}</div>
      <div class="row2" style="margin-top:6px"><select class="sel-in" data-chg="cycadd"><option value="">+ Add…</option>${pool.filter(p=>!v.list.includes(p.id)).map(p=>`<option value="${p.id}">${esc(p.name)}</option>`).join('')}</select></div></div>`}
  if(v.scope==='device')h+=`<div class="note">A preset switch from a button is <b>temporary</b>: the profile isn’t changed, and selecting a profile ends it.</div>`;
  return h}
function behaviourSection(C,id,e){
  const t=e.a.t;let defs=BEH;
  if(t==='macro')defs=BEH_MACRO;else if(t==='mouse'&&/^Wheel/.test(e.a.v))defs=BEH_WHEEL;
  const only=['dpi','profile','disabled'].includes(t)||isWheelInput(C.type,id)||(t==='default'&&defNothing(C.type,id));
  if(only)return '';
  const cur=t==='macro'&&e.b==='toggle'?'tturbo':e.b;
  const cards=Object.entries(defs).map(([k,v])=>`<div class="bcard ${cur===k?'on':''}" data-act="beh" data-v="${k}"><div><div class="n">${v.n}${k==='turbo'||k==='tturbo'?` <i class="info" ${tip(ONLINE_TIP)}>i</i>`:''}</div><div class="d">${v.d}</div></div>${timeline(k)}</div>`).join('');
  const rep=e.b==='turbo'||e.b==='tturbo';let iv='';
  if(rep){const lim=ivLimits(e);const x=e.iv||iv0();const bad=v=>v<lim.min||v>lim.max?'bad':'';
    iv=`<div class="interval"><div style="color:var(--muted);font-size:12px;margin-bottom:4px">${t==='macro'?'Pause between loops':'Repeat every'}</div>
     <div class="radio ${x.mode==='fixed'?'on':''}" data-act="ivmode" data-v="fixed"><span class="o"></span><input class="num-in ${bad(x.ms)}" type="number" min="${lim.min}" max="${lim.max}" step="10" value="${x.ms}" data-iv="ms"> ms</div>
     <div class="radio ${x.mode==='random'?'on':''}" data-act="ivmode" data-v="random"><span class="o"></span>Random between <input class="num-in ${bad(x.min)}" type="number" value="${x.min}" data-iv="min"> and <input class="num-in ${bad(x.max)}" type="number" value="${x.max}" data-iv="max"> ms</div>
     <div class="hint">${x.mode==='fixed'&&x.ms>0&&t!=='macro'?'≈ '+(1000/x.ms).toFixed(1).replace('.0','')+' times per second. ':x.mode==='random'?'A new random value is drawn for every repeat. ':''}${lim.why}</div></div>`}
  let trig='';
  if(isTrigger(C.type,id)&&!(t==='default'&&e.b==='normal')){const pp=e.press||50;trig=`<div class="sec"><div class="t">Trigger press point</div><div class="slider"><input type="range" min="10" max="90" step="1" value="${pp}" data-chg="press"><span class="mono" style="width:40px">${pp} %</span></div><div class="hint">Counts as pressed past ${pp} % of its travel, released below ${pp-5} %. ${t==='default'?'Sent as a button: fully pressed or released.':'Its analog value isn’t sent; it only fires this action.'}</div></div>`}
  return `<div class="sec"><div class="t">How it triggers</div><div class="beh">${cards}</div>${iv}</div>${trig}`}
function ivLimits(e){if(e.a.t==='macro')return {min:0,max:60000,why:'0 ms to 60 s. One loop lasts at least 40 ms.'};
  const mods=e.a.t==='key'?String(e.a.v||'').split('+').length-1:0;const min=40+10*mods;
  return {min,max:10000,why:mods?`Minimum ${min} ms for a shortcut with ${mods} modifier${mods>1?'s':''} (its keys are sent 5 ms apart); maximum 10 s.`:'Minimum 40 ms (25 per second), so games don’t miss presses; maximum 10 s.'}}
function timeline(k){
  const pulses=(xs,y)=>{let d=`M4 ${y}`;for(const [a,b] of xs){d+=` L${a} ${y} L${a} ${y-6} L${b} ${y-6} L${b} ${y}`}return d+` L108 ${y}`};
  const rep=(a,b)=>{const r=[];for(let x=a;x<b-4;x+=9)r.push([x,x+4]);return r};let inp2,out;
  if(k==='normal'){inp2=[[24,80]];out=[[24,80]]}if(k==='toggle'){inp2=[[16,26],[74,84]];out=[[16,74]]}
  if(k==='turbo'){inp2=[[24,80]];out=rep(24,84)}if(k==='tturbo'){inp2=[[16,26],[74,84]];out=rep(16,78)}
  return `<svg class="tl" width="112" height="34" viewBox="0 0 112 34"><path class="in" d="${pulses(inp2,13)}"/><path class="out" d="${pulses(out,30)}"/></svg>`}
function extraCallouts(C,id,e,r){let h='';
  if(targetMissing(C,e))h+=`<div class="callout red"><span class="ci">${ICON.warn}</span><div>Its target is missing or can’t be read, so this button acts as <b>Default</b> for now. The file isn’t changed: it works again if the target comes back. Pick another target to fix it.</div></div>`;
  const nw=noWayBack(C,id,e);if(nw)h+=`<div class="callout amber"><span class="ci">${ICON.warn}</span><div><b>No way back:</b> ${esc(nw)}</div></div>`;
  if(C.kind==='slot'&&S.hintShow===C.slot)h+=`<div class="callout blue"><span class="ci">${ICON.info}</span><div><b>Pointer speed now comes from “${esc(TYPES[C.type].name)} (Input Configurator)”</b> in KDE’s mouse settings: the app now sends this mouse’s pointer through its virtual device. Set its speed and acceleration there once; KDE remembers them.<div class="acts"><button class="link" data-act="hintok">Got it</button></div></div></div>`;
  return h}
function profSwitchesIn(pr){for(const slot in S.slots){const info=entryInfo(slot,pr);const pid=info.pid;const maps=[];
    if(pid!=='none'){Object.values(S.dset[slot]?.glob||{}).forEach(x=>maps.push(x));if(pid!=='nxg')Object.values(presetObj(typeOf(slot),pid)?.map||{}).forEach(x=>maps.push(x))}
    if(maps.some(m=>m.a.t==='profile'&&m.a.v.scope==='profile'))return true}return false}
function noWayBack(C,id,e){
  if(e.a.t!=='profile'||C.kind!=='slot')return null;const v=e.a.v;
  if(v.mode==='cycle'&&!v.list.length)return 'the list is empty, so this button does nothing.';
  if(v.scope==='profile'){const targets=v.mode==='fixed'?[v.target]:v.mode==='cycle'?v.list:profList().map(p=>p.id);
    for(const t of targets){const pr=S.profiles[t];if(pr&&!profSwitchesIn(pr))return `In “${pr.name}”, no button switches profile; use the tray to come back.`}return null}
  const slot=C.slot,word=DEVWORD[TT(slot).kind];const targets=v.mode==='fixed'?[v.target]:v.list;
  for(const pid of targets){const maps=[];if(pid!=='none'){Object.values(S.dset[slot]?.glob||{}).forEach(x=>maps.push(x));if(pid!=='nxg')Object.values(presetObj(typeOf(slot),pid)?.map||{}).forEach(x=>maps.push(x))}
    if(!maps.some(m=>m.a.t==='profile'))return `On “${presetObj(typeOf(slot),pid)?.name||'?'}”, no button of this ${word} switches back; use the Preset menu or select a profile from the tray.`}
  return null}

/* key field and searchable key list */
function keyField(target,value,opts={}){const on=S.capture===target;
  const inner=on?`<span class="live" title="Listening"></span>${S.capMods?keycaps(S.capMods)+'<span class="plus"> + …</span>':'<span class="ph">Press a key…</span>'}`:(value?keycaps(value):'<span class="ph">Not set</span>');
  return `<div class="kf ${on?'on':''}"><button class="keycap" data-act="capture" data-v="${target}"><span class="kc-body">${inner}</span><span class="kf-act">${on?'✕ Cancel':ICON.kbsm+' Change'}</span></button>
    ${on&&!opts.noHint?`<div class="kf-hint">Every key you press is captured, even Meta, Alt+Tab or Print, and none reaches the desktop. Hold modifiers first for a shortcut. Stops after 10 s without a key.</div>`:''}</div>`}
function keyList(){const q=S.keyq.toLowerCase();
  const groups=KEYLIST.map(([g,items])=>[g,items.filter(([l,a])=>!q||l.toLowerCase().includes(q)||a.toLowerCase().includes(q))]).filter(([,it])=>it.length);
  return `<div class="keylist"><input placeholder="Search: “A”, “Esc”, “Volume up”, “F13”…" data-filter="keyq" value="${esc(S.keyq)}">
    <div class="kl scroll">${groups.map(([g,it])=>`<div class="kg">${g}</div>`+it.map(([l,a,c])=>`<div class="ki" data-act="pickkey" data-v="${esc(l)}" ${c?tip(c):''}><span class="kc">${esc(l)}</span><span class="al">${esc(a)}</span></div>`).join('')).join('')||'<div class="kg">No key matches</div>'}</div>
    <div class="mods">With: ${['Ctrl','Shift','Alt','Super'].map(m=>`<span class="modt ${S.keymods.includes(m)?'on':''}" data-act="keymod" data-v="${m}">${m}</span>`).join('')}<span style="margin-left:auto">Hover a key to see its code</span></div></div>`}
