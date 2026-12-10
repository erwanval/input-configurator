/* Mockup v4: data and starting state. Nothing here is real. */
'use strict';
const ICON = {
  mouse:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="6" y="3" width="12" height="18" rx="6"/><path d="M12 7v4"/></svg>',
  kbd:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2" y="6" width="20" height="12" rx="2"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/></svg>',
  pad:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M7 7h10a5 5 0 0 1 4.8 6.4l-1 3.4a2.5 2.5 0 0 1-4.3.9L14.5 15h-5l-2 2.7a2.5 2.5 0 0 1-4.3-.9l-1-3.4A5 5 0 0 1 7 7z"/><path d="M8 10v3M6.5 11.5h3"/><circle cx="16" cy="11" r=".6" fill="currentColor"/></svg>',
  wheel:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/><path d="M3.5 10h6M14.5 10h6M12 14.5V21"/></svg>',
  virt:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-dasharray="3 2"><rect x="3" y="5" width="18" height="14" rx="3"/></svg>',
  plug:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4"/></svg>',
  logo:'<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="3" width="8" height="8" rx="2"/><rect x="13" y="13" width="8" height="8" rx="2"/><path d="M15 7h4m0 0-2-2m2 2-2 2M9 17H5m0 0 2-2m-2 2 2 2"/></svg>',
  t_default:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M4 12a8 8 0 1 0 3-6.2"/><path d="M4 4v4h4"/></svg>',
  t_key:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="4" y="5" width="16" height="14" rx="3"/><path d="M9 10h6M9 14h4"/></svg>',
  t_mouse:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="6" y="3" width="12" height="18" rx="6"/><path d="M12 3v7M6 10h12"/></svg>',
  t_pad:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><circle cx="12" cy="7" r="2.2"/><circle cx="12" cy="17" r="2.2"/><circle cx="7" cy="12" r="2.2"/><circle cx="17" cy="12" r="2.2"/></svg>',
  t_macro:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M4 6h10M4 12h7M4 18h10"/><path d="m16 10 5 3-5 3z"/></svg>',
  t_dpi:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M4 18h3M10 18V9M14 18V5M18 18v-6"/></svg>',
  t_profile:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M4 8h13l-3-3M20 16H7l3 3"/></svg>',
  t_disabled:'<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><circle cx="12" cy="12" r="8"/><path d="m6.5 6.5 11 11"/></svg>',
  target:'<svg width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.3"><circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3"/><path d="M12 1v4M12 19v4M1 12h4M19 12h4"/></svg>',
  kbsm:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="6" width="20" height="12" rx="2"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/></svg>',
  list:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="10" cy="10" r="6"/><path d="m15 15 6 6"/></svg>',
  sys:'<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/></svg>',
  sun:'<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></svg>',
  moon:'<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/></svg>',
  warn:'<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><path d="M12 3 2 21h20L12 3z"/><path d="M12 10v5M12 18h.01"/></svg>',
  warnL:'<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 3 2 21h20L12 3z"/><path d="M12 10v5M12 18h.01"/></svg>',
  info:'<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5h.01"/></svg>',
  file:'<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M14 3H6v18h12V7z"/><path d="M14 3v4h4"/><path d="m9.5 12.5 5 5M14.5 12.5l-5 5"/></svg>',
  link:'<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="vertical-align:-1px"><path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/></svg>',
  lock:'<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="vertical-align:-1px"><rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg>',
  ghost:'<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M5 20V10a7 7 0 0 1 14 0v10l-2.5-2-2.3 2-2.2-2-2.2 2-2.3-2z"/><circle cx="9.5" cy="10" r=".8" fill="currentColor"/><circle cx="14.5" cy="10" r=".8" fill="currentColor"/></svg>',
  mouseS:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="6" y="3" width="12" height="18" rx="6"/><path d="M12 7v4"/></svg>',
  keyS:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 14h10"/></svg>',
  padS:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="7" r="2"/><circle cx="12" cy="17" r="2"/><circle cx="7" cy="12" r="2"/><circle cx="17" cy="12" r="2"/></svg>',
  posS:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="7"/><path d="M12 2v5M12 17v5M2 12h5M17 12h5"/></svg>',
  clockS:'<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="8"/><path d="M12 8v4l3 2"/></svg>',
};

/* ---- device types (a shipped definition or a generic type) ---- */
const TYPES = {
  naga:  {name:'Razer Naga Trinity', kind:'mouse', icon:'mouse', ids:'1532:0067', conn:'USB', shipped:true, dpi:{min:100,max:16000,step:50}, drawing:'naga'},
  g910:  {name:'Logitech G910', kind:'keyboard', icon:'kbd', ids:'046d:c335', conn:'USB', shipped:true, drawing:'g910',
          /* from the shipped definition (its G-key module), not from code: a G915 definition could say the same */
          quickSuggest:'MR', unlockGroup:{name:'G-keys', locked:['G1','G2','G3','G4','G5','G6','G7','G8','G9'], onlyUnlocked:['M1','M2','M3','MR']}},
  xbox:  {name:'Xbox One controller', kind:'controller', icon:'pad', ids:'045e:02ea', conn:'Xbox Wireless Adapter', shipped:true, xboxType:true, drawing:'xbox'},
  ds:    {name:'DualSense Wireless Controller', kind:'controller', icon:'pad', ids:'054c:0ce6', conn:'Bluetooth', generic:true, xboxType:false, drawing:'gpad'},
  lmouse:{name:'Logitech Wireless Mouse', kind:'mouse', icon:'mouse', ids:'046d:4091', conn:'USB receiver', generic:true, drawing:'gmouse'},
  lkbd:  {name:'Logitech Wireless Keyboard', kind:'keyboard', icon:'kbd', ids:'046d:4023', conn:'USB receiver', generic:true, drawing:'gkbd'},
  mmo:   {name:'Redragon M908 Impact', kind:'mouse', icon:'mouse', ids:'04d9:fc4d', conn:'USB', generic:true, drawing:'gmouse'},
  wheel: {name:'Thrustmaster T150 Racing Wheel', kind:'controller', icon:'wheel', ids:'044f:b677', conn:'USB', generic:true, unsupported:true},
};
const KIND_LABEL={mouse:'Mice',keyboard:'Keyboards',controller:'Controllers'};
const DEVWORD={mouse:'mouse',keyboard:'keyboard',controller:'controller'};

/* ---- inputs ---- */
const NAGA_TOP = [
  {id:'left', name:'Left button', def:'Left click', role:'BTN_LEFT', shape:'path', d:'M316 44 C 262 48 238 108 234 196 L 302 196 L 302 44 Z', a:[262,128], l:[196,110], s:'l', main:1},
  {id:'right',name:'Right button',def:'Right click', role:'BTN_RIGHT', shape:'path', d:'M324 44 C 378 48 402 108 406 196 L 338 196 L 338 44 Z', a:[380,150], l:[448,206], s:'r', main:1},
  {id:'wup',  name:'Wheel up', def:'Wheel up', role:'REL_WHEEL+', wheel:1, note:'Tilting the wheel sends these same steps, so the tilt follows this mapping.', shape:'rect', x:306,y:66,w:28,h:24, a:[334,78], l:[448,64], s:'r', main:1},
  {id:'wclick',name:'Wheel click',def:'Middle click', role:'BTN_MIDDLE', shape:'rect', x:306,y:92,w:28,h:32, a:[334,108], l:[448,110], s:'r', main:1},
  {id:'wdown',name:'Wheel down', def:'Wheel down', role:'REL_WHEEL-', wheel:1, note:'Tilting the wheel sends these same steps, so the tilt follows this mapping.', shape:'rect', x:306,y:126,w:28,h:24, a:[334,138], l:[448,156], s:'r', main:1},
  {id:'bfront',name:'Button behind wheel (front)',def:'Mouse button 4 (Back)', role:'BTN_SIDE', shape:'rect', x:309,y:160,w:22,h:14, a:[309,167], l:[196,166], s:'l', main:1},
  {id:'bback',name:'Button behind wheel (back)',def:'Mouse button 5 (Forward)', role:'BTN_EXTRA', shape:'rect', x:309,y:180,w:22,h:14, a:[309,187], l:[196,212], s:'l', main:1},
];
const SIDE_KEYS=['1','2','3','4','5','6','7','8','9','0','-','='];
const SIDE_CODES=['Digit1','Digit2','Digit3','Digit4','Digit5','Digit6','Digit7','Digit8','Digit9','Digit0','Minus','Equal'];
const XBOX = [
  {id:'LT',name:'Left trigger',def:'LT',role:'ABS_Z',trigger:1,shape:'rect',x:165,y:56,w:64,h:26,rx:10,a:[197,69],l:[150,46],s:'l'},
  {id:'RT',name:'Right trigger',def:'RT',role:'ABS_RZ',trigger:1,shape:'rect',x:411,y:56,w:64,h:26,rx:10,a:[443,69],l:[490,46],s:'r'},
  {id:'LB',name:'LB',def:'LB',role:'BTN_TL',shape:'path',d:'M150 118 C 165 98 205 86 250 88 L 252 104 C 210 102 178 110 162 124 Z',a:[200,98],l:[150,84],s:'l'},
  {id:'RB',name:'RB',def:'RB',role:'BTN_TR',shape:'path',d:'M490 118 C 475 98 435 86 390 88 L 388 104 C 430 102 462 110 478 124 Z',a:[440,98],l:[490,84],s:'r'},
  {id:'VIEW',name:'View',def:'View',role:'BTN_SELECT',shape:'circle',cx:282,cy:182,r:10,a:[275,176],l:[150,124],s:'l'},
  {id:'MENU',name:'Menu',def:'Menu',role:'BTN_START',shape:'circle',cx:358,cy:182,r:10,a:[365,176],l:[490,122],s:'r'},
  {id:'XBOX',name:'Xbox',def:'Xbox',role:'BTN_MODE',shape:'circle',cx:320,cy:140,r:17,a:[320,123],l:[320,18],s:'c'},
  {id:'LS',name:'L3',def:'L3',role:'BTN_THUMBL',shape:'circle',cx:205,cy:185,r:30,a:[175,185],l:[150,172],s:'l'},
  {id:'RS',name:'R3',def:'R3',role:'BTN_THUMBR',shape:'circle',cx:385,cy:265,r:30,a:[415,265],l:[490,292],s:'r'},
  {id:'Y',name:'Y',def:'Y',role:'BTN_WEST',shape:'circle',cx:450,cy:155,r:15,a:[465,155],l:[490,154],s:'r'},
  {id:'B',name:'B',def:'B',role:'BTN_EAST',shape:'circle',cx:480,cy:185,r:15,a:[495,185],l:[514,188],s:'r'},
  {id:'A',name:'A',def:'A',role:'BTN_SOUTH',shape:'circle',cx:450,cy:215,r:15,a:[465,215],l:[490,224],s:'r'},
  {id:'X',name:'X',def:'X',role:'BTN_NORTH',shape:'circle',cx:420,cy:185,r:15,a:[420,200],l:[490,258],s:'r'},
  {id:'DU',name:'D-pad up',def:'D-pad up',role:'ABS_HAT0Y-',shape:'rect',x:251,y:238,w:18,h:20,a:[251,246],l:[150,222],s:'l'},
  {id:'DL',name:'D-pad left',def:'D-pad left',role:'ABS_HAT0X-',shape:'rect',x:233,y:256,w:20,h:18,a:[233,265],l:[150,256],s:'l'},
  {id:'DR',name:'D-pad right',def:'D-pad right',role:'ABS_HAT0X+',shape:'rect',x:269,y:256,w:20,h:18,a:[285,272],l:[150,290],s:'l'},
  {id:'DD',name:'D-pad down',def:'D-pad down',role:'ABS_HAT0Y+',shape:'rect',x:251,y:274,w:18,h:20,a:[258,292],l:[150,324],s:'l'},
];
const XBOX_BODY='M200 110 C 240 95 400 95 440 110 C 500 120 540 150 560 230 C 580 310 590 380 540 395 C 500 405 470 360 440 320 C 420 300 220 300 200 320 C 170 360 140 405 100 395 C 50 380 60 310 80 230 C 100 150 140 120 200 110 Z';
/* generic gamepad: same shapes, inputs named by their standard role */
const GPAD_NAMES={A:'South (A)',B:'East (B)',X:'North (X)',Y:'West (Y)',LB:'Left shoulder',RB:'Right shoulder',VIEW:'Select',MENU:'Start',XBOX:'Mode',LS:'Left stick click',RS:'Right stick click'};
const GPAD=XBOX.map(h=>({...h,name:GPAD_NAMES[h.id]||h.name,def:GPAD_NAMES[h.id]||h.def}));
const GMOUSE=[
  {id:'b1',name:'Left button',def:'Left click',role:'BTN_LEFT'},{id:'b2',name:'Right button',def:'Right click',role:'BTN_RIGHT'},
  {id:'b3',name:'Wheel click',def:'Middle click',role:'BTN_MIDDLE'},{id:'b4',name:'Side button (back)',def:'Mouse button 4 (Back)',role:'BTN_SIDE'},
  {id:'b5',name:'Side button (forward)',def:'Mouse button 5 (Forward)',role:'BTN_EXTRA'},
  {id:'wu',name:'Wheel up',def:'Wheel up',role:'REL_WHEEL+',wheel:1},{id:'wd',name:'Wheel down',def:'Wheel down',role:'REL_WHEEL-',wheel:1}];
const MMO_EXTRA=[...SIDE_KEYS.map((k,i)=>({id:'k'+(i+1),name:'Side '+(i+1),def:'Key '+k,role:'KEY_'+(i+1)})),{id:'b6',name:'Fire button',def:'Mouse button 6',role:'BTN_FORWARD'}];
const LKBD_EXTRA=[{id:'calc',name:'Calculator key',def:'Calculator',role:'KEY_CALC'},{id:'mute',name:'Mute key',def:'Mute',role:'KEY_MUTE'}];

/* ---- G910 (schematic, AZERTY fr) ---- */
const U=40, MX=1.4, KEYS=[];
function k(code,label,x,y,w=1,h=1,extra={}){KEYS.push({code,label,x,y,w,h,...extra})}
function rowKeys(y,x0,list){let x=x0;for(const it of list){if(it[0]===null){x+=it[1];continue}const [c,l,w=1]=it;k(c,l,x,y,w);x+=w}}
['M1','M2','M3','MR'].forEach((m,i)=>k(m,m,MX+i*1.05,0,1,.85,{g:true,nothing:true}));
['G6','G7','G8','G9'].forEach((m,i)=>k(m,m,MX+5+i*1.05,0,1,.85,{g:true}));
['G1','G2','G3','G4','G5'].forEach((m,i)=>k(m,m,0,2.4+i,1,1,{g:true}));
rowKeys(1.2,MX,[['Escape','Échap'],[null,1],['F1','F1'],['F2','F2'],['F3','F3'],['F4','F4'],[null,.5],['F5','F5'],['F6','F6'],['F7','F7'],['F8','F8'],[null,.5],['F9','F9'],['F10','F10'],['F11','F11'],['F12','F12']]);
rowKeys(2.4,MX,[['Backquote','²'],['Digit1','&'],['Digit2','é'],['Digit3','"'],['Digit4',"'"],['Digit5','('],['Digit6','-'],['Digit7','è'],['Digit8','_'],['Digit9','ç'],['Digit0','à'],['Minus',')'],['Equal','='],['Backspace','⌫',2]]);
rowKeys(3.4,MX,[['Tab','Tab',1.5],['KeyQ','A'],['KeyW','Z'],['KeyE','E'],['KeyR','R'],['KeyT','T'],['KeyY','Y'],['KeyU','U'],['KeyI','I'],['KeyO','O'],['KeyP','P'],['BracketLeft','^'],['BracketRight','$']]);
rowKeys(4.4,MX,[['CapsLock','Verr. Maj',1.75],['KeyA','Q'],['KeyS','S'],['KeyD','D'],['KeyF','F'],['KeyG','G'],['KeyH','H'],['KeyJ','J'],['KeyK','K'],['KeyL','L'],['Semicolon','M'],['Quote','ù'],['Backslash','*']]);
rowKeys(5.4,MX,[['ShiftLeft','Maj',1.25],['IntlBackslash','<'],['KeyZ','W'],['KeyX','X'],['KeyC','C'],['KeyV','V'],['KeyB','B'],['KeyN','N'],['KeyM',','],['Comma',';'],['Period',':'],['Slash','!'],['ShiftRight','Maj',2.75]]);
rowKeys(6.4,MX,[['ControlLeft','Ctrl',1.25],['MetaLeft','Super',1.25],['AltLeft','Alt',1.25],['Space','Espace',6.25],['AltRight','Alt Gr',1.25],['MetaRight','Super',1.25],['ContextMenu','Menu',1.25],['ControlRight','Ctrl',1.25]]);
KEYS.push({code:'Enter',label:'Entrée',enter:true,x:MX+13.5,y:3.4,w:1.5,h:2});
const NX=MX+15.4, PX=NX+3.4;
rowKeys(1.2,NX,[['PrintScreen','Impr'],['ScrollLock','Arrêt'],['Pause','Pause']]);
rowKeys(2.4,NX,[['Insert','Inser'],['Home','↖'],['PageUp','Pg↑']]);
rowKeys(3.4,NX,[['Delete','Suppr'],['End','Fin'],['PageDown','Pg↓']]);
k('ArrowUp','↑',NX+1,5.4);
rowKeys(6.4,NX,[['ArrowLeft','←'],['ArrowDown','↓'],['ArrowRight','→']]);
rowKeys(2.4,PX,[['NumLock','Verr Num'],['NumpadDivide','/'],['NumpadMultiply','*'],['NumpadSubtract','-']]);
rowKeys(3.4,PX,[['Numpad7','7'],['Numpad8','8'],['Numpad9','9']]); k('NumpadAdd','+',PX+3,3.4,1,2);
rowKeys(4.4,PX,[['Numpad4','4'],['Numpad5','5'],['Numpad6','6']]);
rowKeys(5.4,PX,[['Numpad1','1'],['Numpad2','2'],['Numpad3','3']]); k('NumpadEnter','Entrée',PX+3,5.4,1,2);
k('Numpad0','0',PX,6.4,2); k('NumpadDecimal','.',PX+2,6.4);
const KEYMAP=Object.fromEntries(KEYS.map(x=>[x.code,x]));
const EVDEV=c=>{if(/^Key[A-Z]$/.test(c))return 'KEY_'+c.slice(3);if(/^Digit\d$/.test(c))return 'KEY_'+c.slice(5);if(/^F\d+$/.test(c))return 'KEY_'+c;
  const m={Escape:'KEY_ESC',Backquote:'KEY_GRAVE',Minus:'KEY_MINUS',Equal:'KEY_EQUAL',Backspace:'KEY_BACKSPACE',Tab:'KEY_TAB',BracketLeft:'KEY_LEFTBRACE',BracketRight:'KEY_RIGHTBRACE',CapsLock:'KEY_CAPSLOCK',Semicolon:'KEY_SEMICOLON',Quote:'KEY_APOSTROPHE',Backslash:'KEY_BACKSLASH',ShiftLeft:'KEY_LEFTSHIFT',ShiftRight:'KEY_RIGHTSHIFT',IntlBackslash:'KEY_102ND',Comma:'KEY_COMMA',Period:'KEY_DOT',Slash:'KEY_SLASH',ControlLeft:'KEY_LEFTCTRL',ControlRight:'KEY_RIGHTCTRL',MetaLeft:'KEY_LEFTMETA',MetaRight:'KEY_RIGHTMETA',AltLeft:'KEY_LEFTALT',AltRight:'KEY_RIGHTALT',Space:'KEY_SPACE',ContextMenu:'KEY_COMPOSE',Enter:'KEY_ENTER',PrintScreen:'KEY_SYSRQ',ScrollLock:'KEY_SCROLLLOCK',Pause:'KEY_PAUSE',Insert:'KEY_INSERT',Home:'KEY_HOME',PageUp:'KEY_PAGEUP',Delete:'KEY_DELETE',End:'KEY_END',PageDown:'KEY_PAGEDOWN',ArrowUp:'KEY_UP',ArrowDown:'KEY_DOWN',ArrowLeft:'KEY_LEFT',ArrowRight:'KEY_RIGHT',NumLock:'KEY_NUMLOCK',NumpadDivide:'KEY_KPSLASH',NumpadMultiply:'KEY_KPASTERISK',NumpadSubtract:'KEY_KPMINUS',NumpadAdd:'KEY_KPPLUS',NumpadEnter:'KEY_KPENTER',NumpadDecimal:'KEY_KPDOT'};
  if(m[c])return m[c];if(/^Numpad\d$/.test(c))return 'KEY_KP'+c.slice(6);return 'hidpp/'+c};

/* searchable key list: label in the user's layout (fr), aliases, evdev code */
const KEYLIST=[
  ['Letters',[...'AZERTYUIOPQSDFGHJKLMWXCVBN'].map(l=>{const kk=KEYS.find(x=>x.label===l);return [l,'',kk?EVDEV(kk.code):'']})],
  ['Digits and symbols',[['&','1'],['é','2'],['"','3'],["'",'4'],['(','5'],['-','6'],['è','7'],['_','8'],['ç','9'],['à','0'],[')',''],['=',''],['²',''],['^',''],['$',''],['ù',''],['*',''],['<',''],[',',''],[';',''],[':',''],['!','']].map(([l,a])=>{const kk=KEYS.find(x=>x.label===l&&!x.code.startsWith('Numpad'));return [l,a,kk?EVDEV(kk.code):'']})],
  ['Editing',[['Space','',"KEY_SPACE"],['Entrée','Enter, Return','KEY_ENTER'],['Échap','Esc, Escape','KEY_ESC'],['Tab','','KEY_TAB'],['⌫','Backspace','KEY_BACKSPACE'],['Suppr','Delete, Del','KEY_DELETE'],['Inser','Insert, Ins','KEY_INSERT'],['Verr. Maj','Caps Lock','KEY_CAPSLOCK']]],
  ['Navigation',[['↑','Up arrow','KEY_UP'],['↓','Down arrow','KEY_DOWN'],['←','Left arrow','KEY_LEFT'],['→','Right arrow','KEY_RIGHT'],['↖','Home','KEY_HOME'],['Fin','End','KEY_END'],['Pg↑','Page up','KEY_PAGEUP'],['Pg↓','Page down','KEY_PAGEDOWN']]],
  ['Function keys',Array.from({length:24},(_,i)=>['F'+(i+1),i>=12?'not on your keyboard':'','KEY_F'+(i+1)])],
  ['Media',[['Volume up','','KEY_VOLUMEUP'],['Volume down','','KEY_VOLUMEDOWN'],['Mute','','KEY_MUTE'],['Play / pause','','KEY_PLAYPAUSE'],['Next track','','KEY_NEXTSONG'],['Previous track','','KEY_PREVIOUSSONG'],['Stop','','KEY_STOPCD'],['Calculator','','KEY_CALC']]],
  ['Modifiers',[['Ctrl','Control','KEY_LEFTCTRL'],['Maj','Shift','KEY_LEFTSHIFT'],['Alt','','KEY_LEFTALT'],['Alt Gr','','KEY_RIGHTALT'],['Super','Meta, Windows','KEY_LEFTMETA']]],
  ['Other',[['Impr','Print Screen','KEY_SYSRQ'],['Arrêt','Scroll Lock','KEY_SCROLLLOCK'],['Pause','Break','KEY_PAUSE'],['Menu','Context menu','KEY_COMPOSE']]],
  ['Keypad',[...'0123456789'].map(d=>['Keypad '+d,'Numpad','KEY_KP'+d]).concat([['Keypad +','','KEY_KPPLUS'],['Keypad −','','KEY_KPMINUS'],['Keypad Entrée','Keypad Enter','KEY_KPENTER']])],
];

const MOUSE_OUT=['Left click','Right click','Middle click','Back','Forward','Wheel up','Wheel down'];
const PAD_OUT=['A','B','X','Y','LB','RB','LT','RT','View','Menu','Xbox','L3','R3','D-pad up','D-pad down','D-pad left','D-pad right'];
const ACTIONS=[['default','Default'],['key','Key'],['mouse','Mouse'],['pad','Controller'],['macro','Macro'],['dpi','DPI'],['profile','Profile'],['disabled','Disable']];
const BEH={normal:{n:'Normal',d:'Works like a normal button.'},toggle:{n:'Toggle',d:'Press once to hold it down, press again to release.'},
  turbo:{n:'Repeat while held',d:'Repeats as long as you hold the button.'},tturbo:{n:'Toggle repeat',d:'Press once to start repeating, press again to stop.'}};
const BEH_MACRO={normal:{n:'Play once',d:'Plays the macro one time.'},turbo:{n:'Loop while held',d:'Replays the macro as long as you hold the button.'},tturbo:{n:'Loop until pressed again',d:'Press once to start looping, press again to stop.'}};
const BEH_WHEEL={normal:{n:'Normal',d:'One notch per press.'},turbo:{n:'Repeat while held',d:'Scrolls at the interval while you hold the button.'},tturbo:{n:'Toggle repeat',d:'Scrolls until you press again.'}};
const ONLINE_TIP='Turbo and macros may break the rules of online competitive games, and some games detect them from input timing.';

/* ---- mappings ---- */
const iv0=()=>({mode:'fixed',ms:100,min:90,max:110});
const E=(t,v,b='normal',iv)=>({a:{t,v},b,iv:iv||iv0()});
const PSW=(scope,mode,target,list)=>({scope,mode,target:target||null,list:list||[]});

function initialState(){
  const S={
    tab:'devices', slot:'naga/1', view:'buttons', nagaView:'side', sel:null, ctx:null,
    paused:false, svc:'ok', recording:null, kde:true, layoutNow:'3840x1080',
    theme:'system', menu:null, capture:null, capMods:'', keylist:false, keyq:'', keymods:[], toast:null, dlg:null,
    drawFocus:true, fb:null, testDev:'this', testPaused:false, testLog:[],
    helper:'ok', inputplumber:false, waiting:{}, err:{}, scen:{},
    profile:'pr2',
    slots:{
      'naga/1':{type:'naga',n:1,connected:true},
      'g910/1':{type:'g910',n:1,connected:true},
      'xbox/1':{type:'xbox',n:1,connected:true},
      'xbox/2':{type:'xbox',n:2,connected:false,keptPad:true},
      'ds/1':{type:'ds',n:1,connected:true},
      'lmouse/1':{type:'lmouse',n:1,connected:true},
      'lkbd/1':{type:'lkbd',n:1,connected:false},
      'wheel/1':{type:'wheel',n:1,connected:true},
    },
    dset:{
      'naga/1':{name:'',glob:{s12:E('dpi','hold:1')},dpi:{stages:[800,1600,3200,6400],custom:true}},
      'g910/1':{name:'',glob:{M1:E('profile',PSW('profile','fixed','pr4')),M2:E('profile',PSW('profile','prev')),M3:E('profile',PSW('profile','next'))}},
      'xbox/2':{name:'Guest pad',glob:{}},
    },
    state:{'naga/1':{panel:12,dpiNow:1600,ownDpi:1800,hint:false},'lmouse/1':{hint:true}},
    temp:{},
    profiles:{
      pr1:{id:'pr1',name:'Default profile',use:{'naga/1':'n1','g910/1':'k1','lmouse/1':'g1'}},
      pr2:{id:'pr2',name:'Ember Knights',use:{'naga/1':'n2','g910/1':'k2','xbox/1':'x2','xbox/2':'x2','lmouse/1':'g1'}},
      pr3:{id:'pr3',name:'Hades',use:{'naga/1':'n2','g910/1':'k3','xbox/1':'x1'}},
      pr4:{id:'pr4',name:'Desktop',use:{'g910/1':'nxg','lkbd/1':'w1'}},
    },
    presets:{
      naga:{
        n1:{id:'n1',name:'Everyday',map:{s1:E('key','Ctrl+C'),s2:E('key','Ctrl+V'),s3:E('key','Ctrl+Z')}},
        n2:{id:'n2',name:'Action games',startDpi:2,map:{s1:E('key','Q'),s2:E('key','E'),s4:E('macro','m1','tturbo'),s7:E('key','F5','toggle'),
          s10:E('dpi','next'),s11:E('profile',PSW('device','cycle',null,['n1','n2'])),s9:E('pad','A','turbo'),p7_1:E('key','Q'),p7_2:E('key','E'),p7_5:E('key','R')}},
        n3:{id:'n3',name:'Souls-like',map:{}},
      },
      g910:{
        k1:{id:'k1',name:'Everyday',map:{G2:E('key','Ctrl+Shift+T')}},
        k2:{id:'k2',name:'Ember Knights',map:{G1:E('macro','m2'),CapsLock:E('disabled'),M1:E('key','F1'),MR:E('macro','m3')}},
        k3:{id:'k3',name:'Hades',map:{G1:E('key','Space'),CapsLock:E('disabled')}},
      },
      xbox:{
        x1:{id:'x1',name:'Standard',map:{}},
        x2:{id:'x2',name:'Turbo A / RB',map:{A:E('pad','A','turbo'),RB:E('pad','RB','tturbo',{mode:'random',ms:100,min:90,max:110}),RT:{...E('default',null,'turbo'),press:60}}},
      },
      ds:{}, wheel:{},
      lmouse:{g1:{id:'g1',name:'Everyday',map:{b4:E('key','Alt+←'),b5:E('key','Alt+→')}}},
      lkbd:{w1:{id:'w1',name:'Office',map:{calc:E('key','Ctrl+Shift+Échap')}}},
      mmo:{r1:{id:'r1',name:'Raid (from a friend)',map:{k1:E('key','1'),k2:E('key','2'),b6:E('key','F')}}},
    },
    macros:{
      m1:{id:'m1',name:'Interact + dodge',delay:'step',same:{a:50},unsafe:false,steps:[
        {t:'tap',v:'E',hold:80,w:{a:32}},{t:'kd',v:'Shift',w:{a:20}},{t:'tap',v:'Space',hold:60,w:{a:40,b:70}},{t:'ku',v:'Shift',w:{a:48}},{t:'click',v:'Left button',hold:45,w:{a:0}}]},
      m2:{id:'m2',name:'Build order',delay:'same',same:{a:60},unsafe:false,layout:{w:3840,h:1080,screens:[{w:1920,h:1080,scale:100},{w:1920,h:1080,scale:100}]},steps:[
        {t:'tap',v:'B',hold:30,w:{a:60}},{t:'tap',v:'E',hold:30,w:{a:60}},{t:'abs',x:1240,y:610,w:{a:60}},{t:'click',v:'Left button',hold:30,pos:'1240, 610',w:{a:60}},
        {t:'rel',x:120,y:-40,w:{a:60}},{t:'wheel',dir:'Down',n:3,w:{a:60}},{t:'abs',x:3100,y:540,w:{a:60}},{t:'tap',v:'Échap',hold:30,w:{a:0}}]},
      m3:{id:'m3',name:'Quick recording 1',delay:'step',same:{a:50},unsafe:false,steps:[{t:'kd',v:'Ctrl',w:{a:20}},{t:'tap',v:'S',hold:15,w:{a:15}},{t:'ku',v:'Ctrl',w:{a:0}}]},
      m4:{id:'m4',name:'Hold crouch (unsafe)',delay:'step',same:{a:50},unsafe:true,steps:[{t:'kd',v:'Ctrl',w:{a:100}},{t:'tap',v:'W',hold:400,w:{a:0}}]},
      m5:{id:'m5',name:'Pad combo',delay:'same',same:{a:40,b:60},unsafe:false,steps:[{t:'ptap',v:'A',hold:30,w:{a:40}},{t:'ptap',v:'X',hold:30,w:{a:40}},{t:'pd',v:'RB',w:{a:120}},{t:'pu',v:'RB',w:{a:0}}]},
    },
    porder:['pr1','pr4','pr2','pr3','pr5','pr9','pr10','pr11','pr12','pr14','pr6','pr7','pr13','pr8'], psort:'custom',
    filters:{plist:'',pmenu:'',prlist:''}, msel:{macros:[],profiles:[],presets:[]},
    sharedOk:{}, pending:null, mem:{}, restored:null,
    // macros page
    mid:'m1', draft:null, mh:[], mr:[], msel2:[], mclip:null, ret:null, box:null,
    // profiles / presets pages
    pid:'pr2', ptype:'naga', ppid:'n2', psel:null,
    // settings
    set:{quick:{kind:'button',type:'g910',input:'MR'},recNotify:true,tray:true,closeKeeps:true,login:true,ignoreFocus:true,recMove:false,recPos:false,
      showAll:false,checkUpdates:true,notifyProfile:true,notifyDpi:false},
    version:'0.4.0', update:null, anchor:null,
    broken:{}, lastGood:{},
    backups:[
      {date:'2026-12-02 21:14',kind:'before import',what:'before importing friends-setup.icx',ver:'0.4.0',file:'before-import-2026-12-02-211402.icx'},
      {date:'2026-11-28 18:03',kind:'before update',what:'before updating 0.3.1 → 0.4.0',ver:'0.3.1',file:'before-update-0.3.1-0.4.0-2026-11-28-180311.icx'},
      {date:'2026-11-25 09:40',kind:'before restore',what:'before restoring a backup from 2026-11-20',ver:'0.3.1',file:'before-restore-2026-11-25-094012.icx'},
    ],
  };
  [['pr5','Elden Ring','n2','k1','x2'],['pr6',"Baldur's Gate 3",'n1','k1','x1'],['pr7','Factorio','n1','k1',null],['pr8','Stardew Valley','n1','k1','x1'],['pr9','Diablo IV','n2','k1','x1'],['pr10','Path of Exile 2','n2','k1','x1'],['pr11','Helldivers 2','n2','k1','x2'],['pr12','Hollow Knight','n2','k3','x2'],['pr13','Satisfactory','n1','k1',null],['pr14','Deep Rock Galactic','n2','k1','x1']]
    .forEach(([id,name,n,kk,x])=>{const use={'naga/1':n,'g910/1':kk};if(x)use['xbox/1']=x;S.profiles[id]={id,name,use}});
  S.state['naga/1'].panel=12;
  return S;
}

/* Test view sample lines (mockup) */
const TEST_SAMPLE={
  raw:[['21:14:02.118','Side 4','KEY_4 ↓','side12'],['21:14:02.201','Side 4','KEY_4 ↑','side12'],['21:14:03.540','Side 1','KEY_1 ↓','side12'],['21:14:03.611','Side 1','KEY_1 ↑','side12'],['21:14:05.002','Left button','BTN_LEFT ↓','main'],['21:14:05.090','Left button','BTN_LEFT ↑','main']],
  out:[['21:14:02.118','macro “Interact + dodge” starts','',''],['21:14:02.118','Razer Naga Trinity (Input Configurator)','KEY_E ↓',''],['21:14:02.198','Razer Naga Trinity (Input Configurator)','KEY_E ↑',''],['21:14:02.230','Razer Naga Trinity (Input Configurator)','KEY_LEFTSHIFT ↓',''],['21:14:03.540','Razer Naga Trinity (Input Configurator)','KEY_A ↓','Side 1 → A'],['21:14:03.611','Razer Naga Trinity (Input Configurator)','KEY_A ↑',''],['21:14:05.002','(not grabbed: the desktop gets it)','','']],
};
