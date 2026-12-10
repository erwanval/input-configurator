/* Mockup v4: Macros tab. */
'use strict';
const STEP_STYLE={kd:['↓','#2a3a5a','Press'],ku:['↑','#2a3a5a','Release'],tap:[ICON.keyS,'#2a3a5a','Tap'],click:[ICON.mouseS,'#3a2a4a','Click'],mbd:[ICON.mouseS,'#3a2a4a','Press'],mbu:[ICON.mouseS,'#3a2a4a','Release'],
  wheel:['⇕','#3a2a4a','Wheel'],rel:['↗','#23413a','Move mouse by'],abs:[ICON.posS,'#23413a','Move cursor to'],ptap:[ICON.padS,'#2f4a2a','Press'],pd:[ICON.padS,'#2f4a2a','Hold'],pu:[ICON.padS,'#2f4a2a','Release'],delay:[ICON.clockS,'#3a3a3a','Wait']};
const STEP_TYPES=[['Keyboard',[['tap','Tap key'],['kd','Press key (hold)'],['ku','Release key']]],
  ['Mouse',[['click','Click button'],['mbd','Press button (hold)'],['mbu','Release button'],['wheel','Scroll wheel'],['rel','Move mouse by'],['abs','Move cursor to position']]],
  ['Controller',[['ptap','Press controller button'],['pd','Hold controller button'],['pu','Release controller button']]],['Other',[['delay','Wait']]]];
const MBTN=['Left button','Right button','Middle button','Back button','Forward button'];
const PAIRS={kd:'ku',mbd:'mbu',pd:'pu'};
const LANE=8;const GUT=pairs=>Math.max(22,8+LANE*(pairs.reduce((m,p)=>Math.max(m,p.lane+1),0))+6);
const GRIP='<svg width="10" height="14" viewBox="0 0 10 14" aria-hidden="true"><g fill="currentColor"><circle cx="2.5" cy="2.5" r="1.4"/><circle cx="7.5" cy="2.5" r="1.4"/><circle cx="2.5" cy="7" r="1.4"/><circle cx="7.5" cy="7" r="1.4"/><circle cx="2.5" cy="11.5" r="1.4"/><circle cx="7.5" cy="11.5" r="1.4"/></g></svg>';
const stepCat=s=>['click','mbd','mbu','wheel','rel','abs'].includes(s.t)?'mouse':['ptap','pd','pu'].includes(s.t)?'pad':'key';
const CAT_COL={key:'#4cc3c7',mouse:'#c08cff',pad:'#63c77a'};
const sgn=n=>(n>=0?'+':'−')+Math.abs(n);
const wtxt=w=>w.b!=null?`${w.a}–${w.b}`:`${w.a}`;
function stepShort(s){const st=STEP_STYLE[s.t];
  if(['kd','ku','tap'].includes(s.t))return st[2]+' '+s.v;if(['click','mbd','mbu'].includes(s.t))return st[2]+' '+s.v.replace(' button','').toLowerCase();
  if(['ptap','pd','pu'].includes(s.t))return st[2]+' pad '+s.v;if(s.t==='wheel')return 'Wheel '+s.dir.toLowerCase()+' ×'+s.n;
  if(s.t==='rel')return 'Move '+sgn(s.x)+','+sgn(s.y);if(s.t==='delay')return 'Wait '+s.ms+' ms';return 'Cursor → '+s.x+','+s.y}

/* ---- draft ---- */
function openMacro(id,ret){S.tab='macros';S.mid=id;if(S.pickAnchor)S.pickAnchor.steps=null;S.draft=clone(S.macros[id]);S.mh=[];S.mr=[];S.msel2=[];S.ret=ret||null;S.capture=null}
const dirty=()=>!!S.draft&&!!S.macros[S.mid]&&JSON.stringify(S.draft)!==JSON.stringify(S.macros[S.mid]);
function pushDraft(){S.mh.push(JSON.stringify(S.draft));S.mr=[];if(S.mh.length>100)S.mh.shift()}
function leaveMacros(then){if(S.tab!=='macros'||!dirty()){then();return}S.dlg={type:'leave',then};render()}

/* ---- pairs ---- */
function pairInfo(steps){const pairs=[],open={},unpaired=new Set();
  steps.forEach((s,i)=>{if(PAIRS[s.t]){const k=s.t+'|'+s.v;(open[k]||(open[k]=[])).push(i)}
    else{const dn=Object.keys(PAIRS).find(d=>PAIRS[d]===s.t);if(dn){const k=dn+'|'+s.v;const q=open[k];if(q&&q.length)pairs.push([q.shift(),i]);else unpaired.add(i)}}});
  for(const k in open)open[k].forEach(i=>unpaired.add(i));
  const lanes=[];pairs.sort((a,b)=>a[0]-b[0]).forEach(p=>{let l=0;while(lanes.some(q=>q.lane===l&&!(q.p[1]<p[0]||q.p[0]>p[1])))l++;lanes.push({p,lane:l})});
  const partner={};pairs.forEach(([a,b])=>{partner[a]=b;partner[b]=a});
  return {pairs:lanes,unpaired,partner}}
function withPartners(sel,m){if(m.unsafe)return [...sel].sort((a,b)=>a-b);const {partner}=pairInfo(m.steps);const s=new Set(sel);sel.forEach(i=>{if(partner[i]!=null)s.add(partner[i])});return [...s].sort((a,b)=>a-b)}

/* ---- layout ---- */
const LAYOUTS={'3840x1080':{w:3840,h:1080,screens:[{w:1920,h:1080,scale:100},{w:1920,h:1080,scale:100}]},'1920x1080':{w:1920,h:1080,screens:[{w:1920,h:1080,scale:100}]}};
const layoutText=l=>`${l.w}×${l.h}: ${l.screens.length} screen${l.screens.length>1?'s':''} of ${l.screens[0].w}×${l.screens[0].h} at ${l.screens[0].scale} %`;
const miniLayout=l=>`<span class="mini">${l.screens.map(s=>`<i style="width:${s.w/160}px;height:${s.h/160}px"></i>`).join('')}</span>`;
function offscreen(s){const l=LAYOUTS[S.layoutNow];return s.t==='abs'&&(s.x>=l.w||s.y>=l.h)}

/* ---- controller step targets ---- */
function padTarget(mid){const us=macroUsers(mid);if(!us.length)return {txt:'',tip:'Goes where a Controller action on the same button would go: a controller’s own virtual pad, or Controller 1 from a keyboard or mouse.'};
  const tg=u=>TYPES[u.type].kind==='controller'?'its own controller’s virtual pad':controller1Label();const set=[...new Set(us.map(tg))];
  return {txt:set.length===1?'→ '+set[0]:'→ depends on the button ('+set.length+')',tip:us.map(u=>userLabel(u)+': '+tg(u)).join('\n')}}

/* ---- list ---- */
function rMacroSide(){const sel=S.msel.macros;
  return `<div class="side"><div class="lhead"><div class="h">Macros · ${Object.keys(S.macros).length}</div><button class="sbtn" data-act="newmacro">+ New</button></div>
    ${sel.length>1?`<div class="bulk">${sel.length} selected<div class="spacer"></div><button class="link" data-act="bulkexp" data-v="macros">Export…</button><button class="link" data-act="bulkdel" data-v="macros">Delete…</button></div>`:''}
    <div class="slist scroll">${Object.values(S.macros).map(m=>{const u=macroUsers(m.id).length;const isCur=m.id===S.mid;const br=S.broken['macro:'+m.id];
      return `<div class="litem ${isCur?'sel':''} ${sel.includes(m.id)&&!isCur?'msel':''}" data-act="pickmacro" data-v="${m.id}"><div class="nm">${br?`<span class="wmk" ${tip('This file can’t be read')}>${ICON.warn}</span>`:''}<span class="t">${esc(isCur&&S.draft?S.draft.name:m.name)}</span>${nameMark('macro',m)}${(isCur?S.draft?.unsafe:m.unsafe)?`<span class="unsafe-tag" ${tip('Allow unsafe macro is on: it may hold a key until it ends')}>unsafe</span>`:''}${isCur&&dirty()?'<span class="drt" title="Unsaved changes"></span>':''}</div>
        <div class="sub">${br?(br.newer?'made by a newer version':'can’t be read'):`${m.steps.length} step${m.steps.length===1?'':'s'} · ${u?'used by '+u+' button'+(u>1?'s':''):'not used'}`}</div></div>`}).join('')}</div>
    <div class="foot"><button class="link" data-act="impopen">↓ Import…</button> · Ctrl / Shift / Ctrl+Shift+click to select several</div></div>`}

/* ---- page ---- */
function rMacroPage(){
  const m=S.draft,d=dirty(),ret=S.ret;const br=S.broken['macro:'+S.mid];
  if(br)return `<div class="pagewrap">${brokenBox('macro:'+S.mid,'Macro “'+S.macros[S.mid].name+'”',br,'Buttons that use it act as Default until it’s fixed or reset.','macros/'+S.mid+'.toml')}</div>`;
  const {pairs,unpaired,partner}=pairInfo(m.steps);const sel=S.msel2;const hl=new Set(withPartners(sel,m).filter(i=>!sel.includes(i)));
  const total=m.steps.reduce((a,s)=>a+stepDur(m,s),0)||1;let x=0,blocks='';
  m.steps.forEach((s,i)=>{const w=stepDur(m,s);blocks+=`<div class="blk ${sel.includes(i)?'sel':''}" data-blk="${i}" style="left:${x/total*92}%;width:${Math.max(.8,w/total*92)}%;background:${STEP_STYLE[s.t][1]}" title="${i+1}. ${esc(stepShort(s))}"></div>`;x+=w});
  const hasAbs=m.steps.some(s=>s.t==='abs'||s.pos);const lay=m.layout||(hasAbs?LAYOUTS[S.layoutNow]:null);
  const off=m.steps.map((s,i)=>offscreen(s)?i:-1).filter(i=>i>=0);
  const ub=macroUsers(S.mid);
  const recDis=S.paused?'Remapping is paused':S.recording==='quick'?'A quick recording is running (tray or shortcut)':'';
  const rows=m.steps.map((s,i)=>stepRow(m,s,i,pairs,unpaired,hl)).join('');
  const nameErr=S.nameErr?`<span class="namewarn">${esc(S.nameErr)}</span>`:'';
  const pt=m.steps.some(s=>['ptap','pd','pu'].includes(s.t))?padTarget(S.mid):null;
  return `<div class="pagewrap mpage">
    ${ret?`<div class="retbar">↩ Editing the macro for <b>${esc(shortName(typeOf(ret.slot),ret.sel))}</b> (${esc(slotName(ret.slot))}). <span style="opacity:.8">Save takes you back there${ret.isNew?' and assigns it':''}.</span><div class="spacer"></div><button class="link" data-act="cancelmacro">Cancel and go back</button></div>`:''}
    <div class="phead">${ICON.t_macro}<input class="title" value="${esc(m.name)}" data-chg="mname">${nameErr}
      ${d?'<span class="unsaved">Unsaved changes</span>':''}<div class="spacer"></div>
      <button class="btn" data-act="mundo" ${S.mh.length?'':'disabled'} ${tip('Undo in this draft (Ctrl+Z)')}>↶ Undo</button>
      <button class="btn" data-act="mredo" ${S.mr.length?'':'disabled'} ${tip('Redo in this draft (Ctrl+Shift+Z)')}>↷ Redo</button>
      <button class="btn" data-act="mdiscard" ${d?'':'disabled'}>Discard</button>
      <button class="btn pri" data-act="msave" ${d||ret?.isNew?'':'disabled'}>${ret?'Save & go back':'Save'}</button>
      <div class="dd">${S.menu==='mmore'?`<div class="menu" style="width:220px"><div class="mi" data-act="dupmacro"><span class="check">⧉</span>Duplicate</div><div class="mi" data-act="expopen" data-v="m:${S.mid}"><span class="check">↑</span>Export…</div><div class="sep"></div><div class="mi" data-act="delmacro" data-v="${S.mid}"><span class="check">🗑</span>Delete…</div></div>`:''}<button class="btn" data-act="menu" data-v="mmore">⋯</button></div></div>
    <div class="usedby">Used by: ${ub.length?ub.slice(0,3).map(u=>`<span class="uchip" data-act="gotouser" data-v="${esc(JSON.stringify(u))}">${esc(userLabel(u))}</span>`).join('')+(ub.length>3?`<span class="uchip" ${tip(ub.slice(3).map(userLabel).join('\n'))}>+${ub.length-3}</span>`:''):'<span>no button yet</span>'}
      <div class="spacer"></div>${cb2('munsafe',m.unsafe,'Allow unsafe macro','Lets a key up come before its key down, or stay unpaired. A key can then stay held until the macro ends (the app always releases everything at the end).')}</div>
    <div class="mtool">
      <button class="btn rec ${S.recording==='gui'?'on':''}" data-act="rec" ${recDis?'disabled '+tip(recDis):''}>${S.recording==='gui'?'■ Stop':'● Record'}</button>
      ${cb2('ignorefocus',S.set.ignoreFocus,'Ignore input while this window has focus','So you can press Record, switch to the game, come back and press Stop without recording that.')}
      ${cb2('recmove',S.set.recMove,'Mouse movement')}
      ${cb2('recpos',S.set.recPos&&S.kde,'Cursor position on clicks <span class="kde">KDE</span>',S.kde?'Each recorded click stores where the cursor was.':'Needs KDE Plasma: the app can’t read the cursor position on this desktop.',!S.kde)}
      <div class="dgroup"><span style="color:var(--muted)">Delays</span><div class="seg"><button class="${m.delay==='step'?'on':''}" data-act="mdelay" data-v="step">Per step</button><button class="${m.delay==='same'?'on':''}" data-act="mdelay" data-v="same">Same for all</button></div>
      ${m.delay==='same'?delayIn(m.same,'same'):''}</div></div>
    ${S.recording==='gui'?`<div class="recpad"><b>● Recording</b><span>${S.set.ignoreFocus?'Switch to your game and play, then come back and press Stop. Input while this window has focus is ignored.':'Everything you type or click is recorded, here too.'} New steps go ${sel.length===1?'after step '+(sel[0]+1):'at the end'}. Stops by itself after 10 minutes.</span><div class="spacer"></div><button class="btn sm" data-act="simgame">mockup: simulate game input</button></div>`:''}
    ${lay?layoutBar(m,lay,off):''}
    ${sel.length>1?multiBar(m,sel):''}
    <div class="timeline" data-timeline="1" ${tip('Click a block to select its step; drag across to select several')}>${blocks}${S.box?`<div class="box" style="left:${S.box.l}px;width:${S.box.w}px"></div>`:''}<span class="lab">${(total/1000).toFixed(2)} s</span></div>
    <div class="steps scroll" style="--gut:${GUT(pairs)}px">${rows||'<div class="empty-steps">No steps yet. Press <b>Record</b>, or add steps below.</div>'}</div>
    <div class="addbar"><span class="t">+ Add${sel.length===1?' after '+(sel[0]+1):''}</span>
      ${[['tap','Key'],['click','Mouse button'],['ptap','Controller button'],['wheel','Wheel'],['rel','Move by'],['abs','Move to position'],['delay','Wait']].map(([v,l])=>`<button class="btn" data-act="add" data-v="${v}" ${v==='abs'&&!S.kde?'disabled '+tip('Needs KDE Plasma'):''}>${l}</button>`).join('')}
      <div class="spacer"></div>${S.mclip?`<button class="btn" data-act="mpaste" ${tip('Paste '+S.mclip.length+' step(s) (Ctrl+V)')}>Paste ${S.mclip.length}</button>`:''}
      <button class="btn" data-act="testplay" ${tip('Walks through the steps on screen. It sends nothing: to test for real, assign the macro to a button.')}>▶ Preview</button></div>
    ${pt?`<div class="note2" style="margin:0 18px 8px" ${tip(pt.tip)}>Controller steps ${esc(pt.txt||'go where a Controller action on the same button would go')}.</div>`:''}
  </div>`}
function cb2(act,on,label,t,dis){return `<div class="cb ${on?'on':''} ${dis?'dis':''}" data-act="${dis?'':act}" ${t?tip(t):''}><span class="b">${on?'✓':''}</span>${label}</div>`}
function stepDur(m,s){const w=m.delay==='same'?m.same:s.w;const base=w.b!=null?(w.a+w.b)/2:w.a;return base+(s.hold||0)+(s.t==='delay'?s.ms:0)+(s.pos?5:0)}
function delayIn(w,key){const r=w.b!=null;
  return `<span class="rangewrap"><input class="num-in" type="number" min="0" max="60000" value="${w.a}" data-delay="${key}" data-k="a">${r?`–<input class="num-in" type="number" min="0" max="60000" value="${w.b}" data-delay="${key}" data-k="b">`:''} ms<button class="ib" data-act="rangetoggle" data-v="${key}" ${tip(r?'Use an exact value':'Use a random range (drawn on every run)')}>${r?'=':'↔'}</button></span>`}
function layoutBar(m,lay,off){const now=LAYOUTS[S.layoutNow];const same=JSON.stringify(lay)===JSON.stringify(now);
  return `<div style="display:flex;gap:8px;align-items:center;margin:0 18px;flex-wrap:wrap">
    <span class="layoutchip ${off.length?'bad':!same?'diff':''}" ${tip('Positions are in KDE’s logical pixels, across all screens. This is the screen layout the macro was recorded or created on.')}>${miniLayout(lay)} Positions for ${layoutText(lay)}</span>
    ${!same?`<span class="layoutchip">${miniLayout(now)} Your screens now: ${layoutText(now)}</span>`:''}
    ${off.length?`<span class="warn red">${ICON.warn} Step ${off.map(i=>i+1).join(', ')} ${off.length>1?'are':'is'} outside your current screens: the macro won’t run</span>`:!same?'<span class="note2">Positions still fit, but may point at something else now.</span>':''}
    ${!S.kde?`<span class="warn red">${ICON.warn} Outside KDE this macro can’t run: the app can’t place the cursor.</span>`:''}</div>`}
function multiBar(m,sel){const steps=sel.map(i=>m.steps[i]);const allHold=steps.every(s=>s.hold!=null);
  const full=withPartners(sel,m);const added=full.length-sel.length;
  return `<div class="multi-ed"><b>${sel.length} steps selected</b>${added?`<span class="note2">+${added} paired step${added>1?'s':''} included for delete, duplicate, copy and cut</span>`:''}
    ${m.delay==='step'?`<span>then wait ${delayIn(steps[0].w,'multi')}</span>`:''}${allHold?`<span>hold <input class="num-in" type="number" min="1" max="10000" value="${steps[0].hold}" data-multihold="1"> ms</span>`:''}
    <div class="spacer"></div><button class="btn sm" data-act="mdup">Duplicate</button><button class="btn sm" data-act="mcopy">Copy</button><button class="btn sm" data-act="mcut">Cut</button><button class="btn sm" data-act="mdel">Delete</button></div>`}
function stepRow(m,s,i,pairs,unpaired,hl){
  const st=STEP_STYLE[s.t],n=m.steps.length,sel=S.msel2.includes(i);const w=m.delay==='same'?m.same:s.w;
  const anyOn=pairs.some(({p})=>S.msel2.includes(p[0])||S.msel2.includes(p[1]));
  let gut='';for(const {p,lane} of pairs){const [a,b]=p;const x=lane*LANE;const col=CAT_COL[stepCat(m.steps[a])];const on=S.msel2.includes(a)||S.msel2.includes(b);
    const lc=on?'ln on':anyOn?'ln dim':'ln',nc=on?'nd on':'nd',glow=on?`;box-shadow:0 0 7px ${col}`:'';
    if(i===a)gut+=`<span class="${lc}" style="left:${8+x}px;top:17px;bottom:-1px;background:${col}${glow}"></span><span class="${nc}" style="left:${4+x}px;border-color:${col};background:${col}${glow}" ${tip('Down: paired with step '+(b+1))}></span>`;
    else if(i===b)gut+=`<span class="${lc}" style="left:${8+x}px;top:-1px;height:18px;background:${col}${glow}"></span><span class="${nc}" style="left:${4+x}px;border-color:${col}${glow}" ${tip('Up: paired with step '+(a+1))}></span>`;
    else if(i>a&&i<b)gut+=`<span class="${lc}" style="left:${8+x}px;top:-1px;bottom:-1px;background:${col}${glow}"></span>`}
  const un=unpaired.has(i);if(un)gut+=`<span class="wn" ${tip(m.unsafe?'Incomplete pair: this key stays held until its release or the end of the macro.':'Incomplete pair')}>${ICON.warn}</span>`;
  const off=offscreen(s);
  const isAbs=s.t==='abs';
  const waitCell=s.t==='delay'&&i===n-1?'':`<div class="wait">${i<n-1||m.delay==='step'?`then wait ${m.delay==='same'?`<input class="num-in" disabled value="${wtxt(w)}">`:delayIn(w,'s'+i)}`:'<span>end</span>'}</div>`;
  return `<div data-sdrag="${i}" class="step c-${stepCat(s)} ${sel?'sel':''} ${hl.has(i)?'pairhl':''} ${un&&m.unsafe?'unsafe':''} ${off?'offscreen':''}" data-act="pickstep" data-v="${i}" data-step="${i}" ${isAbs?tip('A game that captures the pointer ignores this move: the click still happens wherever the game’s cursor is.'):off?tip('Outside your current screens'):''}>
    <div class="i"><span class="sgrip" data-sgrip="${i}" ${tip('Drag to move'+(sel&&S.msel2.length>1?' the selected steps':'')+'. Keyboard: Alt+↑ / Alt+↓ move the selected steps.')}>${GRIP}</span>${i+1}</div><div></div><div class="pl">${gut}</div><div class="ico" style="background:${st[1]}">${st[0]}</div><div class="stx">${stepText(s)}</div>${waitCell}
    <div class="acts"><button class="ib" data-act="stepdup" data-v="${i}" title="Duplicate">⧉</button><button class="ib" data-act="stepdel" data-v="${i}" title="Delete">✕</button></div>
    ${sel&&S.msel2.length===1?stepEditor(s,i):''}</div>`}
function stepText(s){const st=STEP_STYLE[s.t];
  if(['kd','ku'].includes(s.t))return `${st[2]} ${keycaps(s.v)}`;
  if(s.t==='tap')return `Tap ${keycaps(s.v)} <span class="tgt">held ${s.hold} ms</span>`;
  if(s.t==='click')return `Click ${s.v.toLowerCase()} <span class="tgt">held ${s.hold} ms${s.pos?' · at '+s.pos:''}</span>`;
  if(['mbd','mbu'].includes(s.t))return `${st[2]} ${s.v.toLowerCase()}`;
  if(['ptap','pd','pu'].includes(s.t)){const pt=padTarget(S.mid);return `${st[2]} controller <span class="kc">${s.v}</span>${s.hold!=null?` <span class="tgt">held ${s.hold} ms</span>`:''} <span class="tgt" ${tip(pt.tip)}>${esc(pt.txt)}</span>`}
  if(s.t==='abs')return `${st[2]} <span class="mono">${s.x}, ${s.y}</span>`;
  if(s.t==='rel')return `${st[2]} <span class="mono">${sgn(s.x)}, ${sgn(s.y)}</span> units`;
  if(s.t==='delay')return `Wait <span class="mono">${s.ms}</span> ms`;
  return `Wheel ${s.dir.toLowerCase()} ×${s.n}`}
function stepEditor(s,i){
  const typeSel=`<label class="f"><span>Step type</span><select class="sel-in" data-step-type="${i}">${STEP_TYPES.map(([g,l])=>`<optgroup label="${g}">${l.map(([v,n])=>`<option value="${v}" ${v===s.t?'selected':''} ${v==='abs'&&!S.kde?'disabled':''}>${n}</option>`).join('')}</optgroup>`).join('')}</select></label>`;
  let v='';
  if(['kd','ku','tap'].includes(s.t))v=`<div class="f"><span>Key</span>${keyField('step',s.v,{noHint:true})}</div>`;
  if(['click','mbd','mbu'].includes(s.t))v=`<label class="f"><span>Button</span><select class="sel-in" data-step-f="v">${MBTN.map(b=>`<option ${b===s.v?'selected':''}>${b}</option>`).join('')}</select></label>`;
  if(['ptap','pd','pu'].includes(s.t))v=`<label class="f"><span>Controller button</span><select class="sel-in" data-step-f="v">${PAD_OUT.map(b=>`<option ${b===s.v?'selected':''}>${b}</option>`).join('')}</select></label>`;
  if(s.hold!=null)v+=`<label class="f"><span>Hold (ms)</span><input class="num-in" type="number" min="1" max="10000" value="${s.hold}" data-step-f="hold"></label>`;
  if(s.t==='click'&&s.pos)v+=`<label class="f"><span>At position</span><input class="num-in" style="width:100px" value="${s.pos}" data-step-f="pos"></label>`;
  if(s.t==='wheel')v=`<label class="f"><span>Direction</span><select class="sel-in" data-step-f="dir">${['Up','Down'].map(d=>`<option ${d===s.dir?'selected':''}>${d}</option>`).join('')}</select></label><label class="f"><span>Notches</span><input class="num-in" type="number" min="1" value="${s.n}" data-step-f="n"></label>`;
  if(s.t==='rel')v=`<label class="f"><span>Right (units)</span><input class="num-in" type="number" value="${s.x}" data-step-f="x"></label><label class="f"><span>Down (units)</span><input class="num-in" type="number" value="${s.y}" data-step-f="y"></label><span class="note2" style="max-width:280px">Units aren’t pixels: the desktop applies pointer acceleration. For an exact spot, use “Move cursor to position”.</span>`;
  if(s.t==='abs')v=`<label class="f"><span>X</span><input class="num-in" type="number" value="${s.x}" data-step-f="x"></label><label class="f"><span>Y</span><input class="num-in" type="number" value="${s.y}" data-step-f="y"></label><button class="btn" data-act="pick" style="padding:5px 9px">${ICON.posS} Pick on screen <span class="kde">KDE</span></button><span class="note2" style="max-width:260px">For the desktop and games that use its cursor. A game that captures the pointer ignores it.</span>`;
  if(s.t==='delay')v=`<label class="f"><span>Wait (ms)</span><input class="num-in" type="number" min="0" max="60000" value="${s.ms}" data-step-f="ms"></label>`;
  return `<div class="sedit">${typeSel}${v}</div>`}

/* ---- preview ---- */
function testPlay(){const m=S.draft;let i=0;
  const step=()=>{document.querySelectorAll('.step').forEach(r=>r.classList.toggle('play',+r.dataset.step===i));document.querySelectorAll('.blk').forEach(r=>r.classList.toggle('play',+r.dataset.blk===i));
    if(i>=m.steps.length){document.querySelectorAll('.step,.blk').forEach(r=>r.classList.remove('play'));return}
    const w=stepDur(m,m.steps[i]);i++;setTimeout(step,Math.max(160,w*3))};step()}
