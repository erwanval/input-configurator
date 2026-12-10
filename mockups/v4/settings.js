/* Mockup v4: Settings tab. */
'use strict';
const SET_NAV=[['general','General'],['quick','Quick record'],['notif','Notifications'],['estop','Emergency stop'],['keys','Shortcuts'],['backup','Backup & sharing'],['updates','Updates'],['about','About'],['uninstall','Uninstall']];
function rSettingsSide(){return `<div class="side"><div class="h">Settings</div>${SET_NAV.map(([k,l])=>`<div class="litem" data-act="setnav" data-v="${k}"><div class="nm">${l}</div></div>`).join('')}</div>`}
function scb(act,on,label,t,dis){return cb2(act,on,label,t,dis)}
const CTRL_KEYS=[['Ctrl+Z','Undo (in the macro editor: undo in the draft)'],['Ctrl+Shift+Z','Redo'],['Ctrl+A','Select all (lists, macro steps)'],['Ctrl+C / Ctrl+X / Ctrl+V','Copy, cut, paste macro steps'],['Alt+↑ / Alt+↓','Move the selected macro steps (or drag them by their grip)'],['Ctrl+click','Add or remove one item (macro steps, lists)'],['Shift+click','Select the range from the last clicked item'],['Ctrl+Shift+click','Add that range to the selection'],['Ctrl+S','Save the macro draft'],['Ctrl+F','Find: the filter of the current list, or the key list'],['Ctrl+W','Close the window']];
/* device buttons offered: every known keyboard or mouse type (controllers can't be the shortcut); ordinary keys are offered as a key combination instead */
function quickOptions(){const out=[];
  for(const type of knownTypes()){const t=TYPES[type];if(t.kind==='controller')continue;const ug=t.unlockGroup;
    for(const x of inputsOf(type)){if(x.panel&&x.panel!==12)continue;if(t.kind==='keyboard'&&!(ug&&(ug.locked.includes(x.id)||ug.onlyUnlocked.includes(x.id))))continue;
      const locked=ug?.locked.includes(x.id);out.push({type,id:x.id,label:t.name+' · '+x.name,dis:locked?ug.name+' exist only while a preset unlocks them':''})}}
  return out}
function quickSuggestion(){for(const type of knownTypes()){const t=TYPES[type];if(t.quickSuggest)return {type,id:t.quickSuggest,t}}return null}
function unlockNote(type,id){const ug=TYPES[type]?.unlockGroup;if(!ug||!ug.onlyUnlocked.includes(id))return '';
  return `${ug.onlyUnlocked.join(', ')} report only while a ${TYPES[type].name} preset (or a Global button) unlocks the ${ug.name}: as the shortcut they work only then. Being the shortcut doesn’t unlock them.`}
function rSettings(){
  const st=S.set,q=st.quick;const br=S.broken.settings;
  const quickField=q?.kind==='combo'||!q?keyField('set-rec',q?.v||'',{}):'';
  const sugg=quickSuggestion();
  let h=`<div class="sett scroll">`;
  if(br)h+=`<div style="margin:-12px -18px 0">${brokenBox('settings','Your settings (settings.toml)',br,'The service started paused, with default settings. The profile list is A–Z until it’s fixed.','settings.toml')}</div>`;
  h+=`<div class="card anchor" id="set-general"><h4>General</h4>
      ${scb('t-login',st.login,'Start remapping when I log in','Enables the app’s systemd user unit. Turned off, remapping starts when you open the app.')}
      ${scb('t-tray',st.tray,'Show the tray icon')}
      ${scb('t-close',st.closeKeeps,'Closing the window keeps remapping running in the tray','Unchecked, closing the window also stops remapping, like Quit in the tray.')}
      ${!st.tray&&st.closeKeeps?'<div class="note">With the tray icon hidden, remapping keeps running after you close the window, with nothing visible. Open the app to pause or quit.</div>':''}
      <div class="row3" style="margin-top:12px"><span class="note2" style="width:60px">Theme</span><div class="seg sm">${[['system','System'],['light','Light'],['dark','Dark']].map(([k,l])=>`<button class="${S.theme===k?'on':''}" data-act="theme" data-v="${k}">${l}</button>`).join('')}</div><span class="note2">also in the title bar</span></div></div>
    <div class="card anchor" id="set-quick"><h4>Quick record</h4><div class="d">Press this shortcut anywhere, even in a game, to start recording a new macro; press it again to stop. The recording is saved under <b>Macros</b> as “Quick recording N”, assigned to no button. It works whatever the active preset, but not while remapping is paused.</div>
      <div class="seg sm" style="margin-bottom:8px"><button class="${!q||q.kind==='combo'?'on':''}" data-act="qkind" data-v="combo">Key combination</button><button class="${q?.kind==='button'?'on':''}" data-act="qkind" data-v="button">Device button</button></div>
      ${!q||q.kind==='combo'?quickField+`<div class="note">Detected on the physical keys, either side of each modifier, exactly these modifiers. On a remapped keyboard its last key is swallowed; on others the game sees it too. Ctrl+Alt+Backspace and Ctrl+Alt+F1–F7 can’t be used.${S.quickErr?`<br><span style="color:var(--err)">${esc(S.quickErr)}</span>`:''}</div>`
        :`<div class="row3"><select class="sel-in" style="width:360px" data-chg="qbutton">${quickOptions().map(o=>`<option value="${o.type}|${o.id}" ${q.type===o.type&&q.input===o.id?'selected':''} ${o.dis?'disabled':''}>${esc(o.label)}${o.dis?' (not possible)':''}</option>`).join('')}</select><button class="btn sm" data-act="qclear">Clear</button></div>
         <div class="note">It works on every ${esc(TYPES[q.type].name)}, and its drawing marks it “Quick record”. It never causes a grab: on a device that isn’t remapped it also does what it does natively. Controller buttons can’t be used.${TYPES[q.type].unlockGroup?' '+TYPES[q.type].unlockGroup.locked[0]+'–'+TYPES[q.type].unlockGroup.locked.slice(-1)[0]+' can’t either: they exist only while a preset unlocks them.':''}${unlockNote(q.type,q.input)?'<br><b>'+esc(unlockNote(q.type,q.input))+'</b>':''}</div>`}
      ${!q&&sugg?`<div class="callout blue"><span class="ci">${ICON.info}</span><div>Suggestion: the ${esc(sugg.t.name)}’s <b>${sugg.id}</b> key${unlockNote(sugg.type,sugg.id)?' (it works only while a '+esc(sugg.t.name)+' preset unlocks the '+sugg.t.unlockGroup.name+')':''}. <button class="link" data-act="qmr">Use ${sugg.id}</button></div></div>`:''}
      ${scb('t-recnotify',st.recNotify,'Show a desktop notification when recording starts and stops','The tray icon can’t be seen during a fullscreen game, and a recording captures keystrokes.')}
      <div class="note">Quick record uses the recorder’s options from the Macros tab: ${st.recMove?'mouse movement on':'mouse movement off'}, ${st.recPos&&S.kde?'cursor position on clicks on':'cursor position on clicks off'}.</div></div>
    <div class="card anchor" id="set-notif"><h4>Notifications</h4><div class="d">For changes made from a device button, when the window may be hidden. Fullscreen games or Do Not Disturb may hide them; the tray icon’s tooltip always shows the active profile.</div>
      ${scb('t-nprof',st.notifyProfile,'Notify on profile switch (e.g. “Profile: Ember Knights”)')}
      ${scb('t-ndpi',st.notifyDpi,'Notify on DPI change (e.g. “DPI 1600, stage 2”)','Not for “Hold for DPI stage”, which would notify on every press.')}
      ${scb('showall',st.showAll,'Show all devices in the Devices tab (hidden ones are read-only)')}</div>
    <div class="card anchor" id="set-estop"><h4>Emergency stop</h4><div class="d">Releases every device, stops all macros and repeats, and pauses remapping, whatever the configuration. Works on any keyboard, on the physical keys. Resume from the tray or the title bar. <b>Pause</b> does the same release, without the notification.</div>
      <div class="fixed">Hold <span class="kc">Ctrl</span>+<span class="kc">Alt</span>+<span class="kc">⌫</span> for 2 seconds<span class="lock">${ICON.lock} fixed, can’t be remapped</span></div></div>
    <div class="card anchor" id="set-keys"><h4>Keyboard shortcuts</h4><div class="d">Keys pressed together with Ctrl don’t trigger press to find.</div>
      <div class="sctable">${CTRL_KEYS.map(([k,d])=>`<div>${k.split(' / ').map(keycaps).join(' / ')}</div><div class="d2">${d}</div>`).join('')}</div></div>
    <div class="card anchor" id="set-backup"><h4>Backup & sharing</h4><div class="d">Export or import profiles, presets, macros and device settings. Choose exactly what to include. Handy for a new computer, or to share a setup with friends.</div>
      <div class="row3"><button class="btn" data-act="expopen" data-v="all">↑ Export…</button><button class="btn" data-act="impopen">↓ Import…</button></div>
      <div style="margin-top:14px;font-weight:600">Backups</div><div class="note2">Saved automatically before an import, a restore and an update, in <span class="mono">~/.config/input-configurator/backups/</span>. Each kind keeps its last 10.</div>
      <div class="btable"><div class="brow h"><div>Date</div><div>Made</div><div>App version</div><div></div></div>
      ${S.backups.map((b,i)=>`<div class="brow"><div>${b.date}</div><div class="k2" ${tip(b.file)}>${esc(b.what)}</div><div class="k2">${b.ver}</div><div style="display:flex;gap:10px;justify-content:flex-end"><button class="link" data-act="dlg" data-v="restore:${i}">Restore…</button><button class="link" data-act="impopen" data-v="${i}">Import…</button></div></div>`).join('')}</div></div>
    <div class="card anchor" id="set-updates"><h4>Updates</h4><div class="d">Input Configurator ${S.version}. Updates come from the project’s releases page, signed. Updating is never automatic.</div>
      ${S.update?`<div class="callout blue" style="margin:0 0 8px"><span class="ci">${ICON.info}</span><div><b>Version ${S.update} is available.</b> Fixes the Naga’s DPI after resume, adds the 8BitDo Ultimate 2.<div class="acts"><button class="link" data-act="dlg" data-v="update">Update…</button></div></div></div>`:''}
      <div class="row3"><button class="btn" data-act="checkupd">Check now</button><span class="note2">${S.update?'':S.checked?'You have the latest version.':''}</span></div>
      ${scb('t-checkupd',st.checkUpdates,'Check for updates when the app starts')}</div>
    <div class="card anchor" id="set-about"><h4>About</h4><div class="d">Input Configurator ${S.version} · MIT licence · remaps keyboards, mice and controllers on Linux.</div>
      <div class="slintcard"><div class="slintlogo">Made with Slint</div><div><b>About Slint</b><div class="note2" style="margin-top:2px">The user interface is built with Slint (royalty-free licence 2.0). This credit is the licence’s condition for shipping it.</div><button class="link" style="margin-top:4px;font-size:12px" data-act="noop">slint.dev</button></div></div></div>
    <div class="card anchor" id="set-uninstall"><h4>Uninstall</h4><div class="d">Stops remapping, restores every device and removes the app. You choose whether the system parts and your configuration go too.</div>
      <button class="btn danger" data-act="dlg" data-v="uninstall">Uninstall…</button></div>
  </div>`;
  return h}
