/* Mockup v4: review panel (scenarios that aren't reachable by clicking), URL-hash states, first render. */
'use strict';
const SCEN={
  stopped:{l:'Service stopped',on:()=>S.svc='stopped',off:()=>S.svc='ok',grp:'svc'},
  crashed:{l:'Service crashed',on:()=>S.svc='crashed',off:()=>S.svc='ok',grp:'svc'},
  version:{l:'Other service version',on:()=>S.svc='version',off:()=>S.svc='ok',grp:'svc'},
  access:{l:'No device access',on:()=>S.svc='access',off:()=>S.svc='ok',grp:'svc'},
  broken:{l:'Hand-broken files (5) and a duplicate name',on:()=>{S.broken['preset:naga:n3']={err:'line 4: unknown key “behavor”'};S.broken['profile:pr9']={err:'line 2: expected “=”'};
      S.macros.m6={id:'m6',name:'Old combo',delay:'step',same:{a:50},unsafe:false,steps:[]};S.broken['macro:m6']={err:'file format version 3; this app reads up to version 2',newer:true};S.profiles.pr15={id:'pr15',name:'hades',use:{}};
      S.broken['dset:xbox/2']={err:'line 3: “glob” is not a table'};S.broken.settings={err:'line 1: invalid TOML'};S.paused=true},
    off:()=>{['preset:naga:n3','profile:pr9','macro:m6','dset:xbox/2','settings'].forEach(k=>delete S.broken[k]);delete S.macros.m6;delete S.profiles.pr15;S.paused=false}},
  lastgood:{l:'File broke during the session',on:()=>{S.broken['preset:g910:k2']={err:'line 7: value of “interval” must be a number'};S.lastGood['preset:g910:k2']='The file changed on disk and can’t be read: the last good version stays in use. Fix the file, or Reset it in the Presets tab.'},off:()=>{delete S.broken['preset:g910:k2'];delete S.lastGood['preset:g910:k2']}},
  waiting:{l:'G910: waiting for a key release',on:()=>S.waiting['g910/1']='Ctrl',off:()=>delete S.waiting['g910/1']},
  othergrab:{l:'Another program grabs the mouse',on:()=>S.err['lmouse/1']='Another program is using this device (input-remapper). Running alongside other remappers isn’t supported. The app retries when you replug it, resume or switch preset.',off:()=>delete S.err['lmouse/1']},
  missing:{l:'Preset file deleted by hand',on:()=>S.profiles.pr2.use['lmouse/1']='g-deleted',off:()=>S.profiles.pr2.use['lmouse/1']='g1'},
  temp:{l:'Temporary preset (Naga)',on:()=>S.temp['naga/1']='n1',off:()=>delete S.temp['naga/1']},
  helper:{l:'Controller helper declined',on:()=>S.helper='missing',off:()=>S.helper='ok'},
  inputplumber:{l:'InputPlumber running',on:()=>S.inputplumber=true,off:()=>S.inputplumber=false},
  onlyds:{l:'Only the DualSense connected',on:()=>{S.slots['xbox/1'].connected=false;if(S.slots['xbox/2'])S.slots['xbox/2'].keptPad=false},off:()=>{S.slots['xbox/1'].connected=true;if(S.slots['xbox/2'])S.slots['xbox/2'].keptPad=true},grp:'pad'},
  nopad:{l:'No controller at all',on:()=>{S.slots['xbox/1'].connected=false;S.slots['ds/1'].connected=false;if(S.slots['xbox/2'])S.slots['xbox/2'].keptPad=false},off:()=>{S.slots['xbox/1'].connected=true;S.slots['ds/1'].connected=true;if(S.slots['xbox/2'])S.slots['xbox/2'].keptPad=true},grp:'pad'},
  gnome:{l:'Outside KDE (GNOME)',on:()=>S.kde=false,off:()=>S.kde=true},
  screens:{l:'Screens changed (1 screen)',on:()=>S.layoutNow='1920x1080',off:()=>S.layoutNow='3840x1080'},
  update:{l:'Update available',on:()=>S.update='0.5.0',off:()=>S.update=null},
  draft:{l:'Unsaved draft at start',on:()=>S.dlg={type:'draft',variant:'plain'},off:()=>{if(S.dlg?.type==='draft')S.dlg=null}},
  draftchg:{l:'… whose macro changed',on:()=>S.dlg={type:'draft',variant:'changed'},off:()=>{if(S.dlg?.type==='draft')S.dlg=null}},
  draftdel:{l:'… whose macro was deleted',on:()=>S.dlg={type:'draft',variant:'deleted'},off:()=>{if(S.dlg?.type==='draft')S.dlg=null}},
};
function toggleScen(k){const sc=SCEN[k];const on=!S.scen[k];
  if(on&&sc.grp)for(const o in SCEN)if(o!==k&&SCEN[o].grp===sc.grp&&S.scen[o]){SCEN[o].off();S.scen[o]=false}
  S.scen[k]=on;(on?sc.on:sc.off)();render()}
function rReview(){
  const b=k=>`<button class="${S.scen[k]?'on':''}" data-scen="${k}">${SCEN[k].l}</button>`;
  return `<div class="review"><h4>Review panel: states you can’t reach by clicking (not part of the app)</h4>
    <div><b>Service and remapping</b></div><div class="sc">${['stopped','crashed','version','access'].map(b).join('')}<button class="${S.paused?'on':''}" data-scen2="pause">Remapping paused</button><button class="${S.recording==='quick'?'on':''}" data-scen2="quick">Quick recording running</button>${b('update')}</div>
    <div><b>Files</b></div><div class="sc">${['broken','lastgood','missing'].map(b).join('')}</div>
    <div><b>Devices</b></div><div class="sc">${['waiting','othergrab','temp','helper','inputplumber','onlyds','nopad'].map(b).join('')}</div>
    <div><b>Macros</b></div><div class="sc">${['gnome','screens','draft','draftchg','draftdel'].map(b).join('')}</div>
    <details><summary>What changed since v3, and where to see it</summary><ul>
      <li><b>Devices:</b> grouped list with slots (two Xbox pads: one named “Guest pad”, asleep with its virtual pad kept), statuses and markers, a generic DualSense, a racing wheel “not supported yet”, <i>Show all devices</i> at the bottom. <i>Device settings</i> (name, DPI stages with <i>Use the mouse’s own DPI</i>, Global buttons, <i>Forget this slot</i> / <i>Release this controller</i>), and the <i>Test</i> view, are segments next to <i>Buttons</i>.</li>
      <li><b>Drawing:</b> <i>Changed buttons</i> column, the live strip under the drawing (press 1–= with the Naga selected, or your keys with the G910; G910 M1 shows “would switch”), a focus frame for press to find, the wheel over the Naga drawing selects Wheel up/down. Naga side panel: chips with “In use”.</li>
      <li><b>Button editor:</b> <i>Global button</i> switch (Naga Side 12, G910 M1–M3), “replaced by…” lines (G910 M1, MR), DPI actions, profile and preset cycle lists, the “no way back” warning (G910 M1 → Desktop), key list next to the capture field, the online-games “i”, “Controller 1 (…)” labels (Naga Side 9), trigger press point (Xbox RT), the pointer speed hint (map the Naga’s wheel click).</li>
      <li><b>Presets tab:</b> every preset by type, built-ins, editing a type that isn’t connected (Redragon, Logitech Wireless Keyboard), <i>Convert to…</i> with its four groups (Naga “Action games” → Redragon shows the panel rule), delete rules.</li>
      <li><b>Shared-preset dialog:</b> Devices tab with the Naga (shared by profiles), Xbox pad 1 (shared with Guest pad in the same profile), the temporary preset scenario, and the Presets tab.</li>
      <li><b>Macros:</b> linked down/up pairs (gutter on the left), multi-select (Ctrl/Shift+click, box on the timeline, Ctrl+A), complete pairs, “Allow unsafe macro” (macro “Hold crouch”), random ranges (↔), units, the screen layout chip (“Build order”), controller steps (“Pad combo”).</li>
      <li><b>Files:</b> with “Hand-broken files”, a preset (Souls-like), a profile (Diablo IV), a macro made by a newer version (Old combo), Guest pad’s device settings and settings.toml each show the marker, stay read-only and offer <i>Reset</i> (then Undo). A hand-edited duplicate name (“hades”) gets a “name” marker.</li>
      <li><b>Colours (v4.1):</b> green = changed, purple dashed = Global button, grey hatched and struck through = Disabled, red dashed = Quick record; amber only for warnings (waiting for a key, last good version, conflicts, unsafe), red for errors. A selected button keeps its colour with a thicker outline and a halo; blue only when unchanged.</li>
      <li><b>Settings:</b> quick record (empty by default; this mockup has MR set so its marker shows: <i>Clear</i> shows the MR suggestion) (combination or device button, MR note), notifications, Ctrl shortcuts, Backups with Restore, updates, About with the Slint credit, Uninstall. Theme switch in the title bar.</li>
      <li><b>Whole app:</b> Undo / Redo / history in the title bar, toasts that say what was undone (click them), multi-select in lists, the banner when the service isn’t usable, the tray below.</li></ul></details>
    <details><summary>Design proposals to decide in this review</summary><ul>
      <li>Test view as a third segment of the Devices tab (per device, or all devices).</li>
      <li>Device settings as a segment of the Devices tab, not a separate tab.</li>
      <li>Down/up pairs: a coloured line in a gutter, partners highlighted when one is selected; unsafe = amber bar and ⚠.</li>
      <li>Screen layout: a chip above the timeline, amber when your screens differ, red when a step is off-screen.</li>
      <li>Status markers next to the status pill: blue (temporary), red (preset missing), amber (last good version, ghost pad).</li>
      <li>Undo / Redo with a history list in the title bar; theme switch at the right of the title bar.</li>
      <li>The <i>About Slint</i> card in Settings → About (SPEC §6.4 [OPEN]: keep it, or a badge on the public releases page).</li>
      <li>“Release this controller” keeps the spec’s wording.</li></ul></details></div>`}
document.getElementById('review').addEventListener('click',ev=>{const el=ev.target.closest('[data-scen],[data-scen2]');if(!el)return;
  if(el.dataset.scen)toggleScen(el.dataset.scen);
  else if(el.dataset.scen2==='pause'){S.paused=!S.paused;render()}
  else if(el.dataset.scen2==='quick'){S.recording=S.recording==='quick'?null:'quick';render()}});

/* URL-hash states, e.g. #tab=macros&macro=m2 · #slot=g910/1&sel=M1 · #dlg=convert · #scen=broken,helper · #theme=light */
try{const p=new URLSearchParams(location.hash.slice(1));
  if(p.get('theme'))S.theme=p.get('theme');
  if(p.get('scen'))p.get('scen').split(',').forEach(k=>SCEN[k]&&toggleScen(k));
  if(p.get('slot'))S.slot=p.get('slot');if(p.get('view'))S.view=p.get('view');if(p.get('naga'))S.nagaView=p.get('naga');if(p.get('sel'))S.sel=p.get('sel');
  if(p.get('cap'))S.capture='btn';if(p.get('keylist'))S.keylist=true;
  const tab=p.get('tab');
  if(tab==='macros'){openMacro(p.get('macro')||'m1');if(p.get('steps'))S.msel2=p.get('steps').split('-').map(Number)}
  else if(tab)S.tab=tab;
  if(p.get('ptype'))S.ptype=p.get('ptype');if(p.get('ppid'))S.ppid=p.get('ppid');if(p.get('pid'))S.pid=p.get('pid');if(p.get('anchor'))S.anchor=p.get('anchor');
  if(p.get('menu'))S.menu=p.get('menu');
  const d=p.get('dlg');
  if(d==='export')openExport('p:pr2');if(d==='import')openImport();if(d==='convert'){S.tab='presets';S.ptype='naga';S.ppid='n2';S.dlg={type:'convert',ptype:'naga',pid:'n2',target:p.get('target')||undefined}}
  if(d==='shared'){S.slot='xbox/1';S.sel='A';editMapping(e=>{e.b='tturbo'})}
  if(['forget','release','update','uninstall','details','helperwhy'].includes(d)){if(d==='forget'||d==='release')S.slot='xbox/2';S.dlg=d==='uninstall'?{type:d,sys:true,cfg:false}:{type:d}}
  if(d==='restore')S.dlg={type:'restore',i:0};if(d==='delpreset')S.dlg={type:'delpreset',ptype:'naga',pid:'n2'};
}catch(e){console.error(e)}
render();
