//! Capture-phase ownership of search interactions and the exit sequence.

pub(super) const SCRIPT: &str = r"
function installInput(s){
  const pointers=new Map();let sequence=null,blockClick=false;
  const blocked=()=>!!window.__kaviActiveModal?.blocked;
  const epoch=()=>window.__kaviActiveModal?.epoch||0;
  const control=e=>s.ui?.root.contains(e.target);
  const consume=e=>{if(e.cancelable)e.preventDefault();e.stopImmediatePropagation();};
  function cancelContact(){
    pointers.clear();sequence=null;blockClick=false;
    if(api.stopSuppression)api.stopSuppression();
  }
  function modalChanged(){
    cancelContact();
    if(current(s)&&s.phase==='results')requestRefresh(s);
  }
  function down(e){
    if(blocked()||!current(s))return;
    if(control(e)){blockClick=true;return;}
    if(e.pointerType==='mouse'&&e.button!==0){consume(e);return;}
    blockClick=false;
    if(!pointers.size)sequence={x:e.clientX,y:e.clientY,time:e.timeStamp,moved:false,multi:false,cancelled:false,epoch:epoch()};
    pointers.set(e.pointerId,true);if(pointers.size>1)sequence.multi=true;consume(e);
  }
  function move(e){
    if(blocked()||(sequence&&sequence.epoch!==epoch())){cancelContact();return;}
    if(!pointers.has(e.pointerId))return;
    if(Math.hypot(e.clientX-sequence.x,e.clientY-sequence.y)>6)sequence.moved=true;consume(e);
  }
  function up(e){
    if(blocked()||(sequence&&sequence.epoch!==epoch())){cancelContact();return;}
    if(!pointers.has(e.pointerId))return;
    if(Math.hypot(e.clientX-sequence.x,e.clientY-sequence.y)>6)sequence.moved=true;
    if(e.type!=='pointerup')sequence.cancelled=true;
    pointers.delete(e.pointerId);consume(e);
    if(pointers.size)return;
    const tap=!sequence.moved&&!sequence.multi&&!sequence.cancelled&&e.timeStamp-sequence.time<=450;
    sequence=null;
    blockClick=true;if(tap){suppressExitClick();close('tap');}
  }
  function click(e){
    if(blocked()||!current(s))return;
    if(control(e)){if(!e.target.closest('button,input'))consume(e);return;}
    consume(e);if(blockClick){blockClick=false;return;}close('click');
  }
  function wheel(e){
    if(!blocked()&&current(s)&&!(e.type==='touchmove'&&control(e)&&e.target.closest('input')))consume(e);
  }
  function key(e){
    if(blocked()||!current(s)||(control(e)&&e.target.closest('input')))return;
    if(e.key===' '&&control(e)&&e.target.closest('button'))return;
    if(['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','PageUp','PageDown','Home','End',' '].includes(e.key))consume(e);
  }
  const handlers=[['pointerdown',down],['pointermove',move],['pointerup',up],['pointercancel',up],['lostpointercapture',up],['click',click],['wheel',wheel],['touchmove',wheel],['keydown',key]];
  for(const [event,fn] of handlers)window.addEventListener(event,fn,{capture:true,passive:false});
  window.addEventListener('kavi:modal-state',modalChanged);
  s.stopInput=()=>{
    for(const [event,fn] of handlers)window.removeEventListener(event,fn,true);
    window.removeEventListener('kavi:modal-state',modalChanged);pointers.clear();sequence=null;
  };
}
function suppressExitClick(){
  if(api.stopSuppression)api.stopSuppression();
  const epoch=window.__kaviActiveModal?.epoch||0;
  function stop(){
    window.removeEventListener('click',click,true);window.removeEventListener('pointerdown',stop,true);
    window.removeEventListener('kavi:modal-state',stop);api.stopSuppression=null;
  }
  function click(e){
    if(window.__kaviActiveModal?.blocked||(window.__kaviActiveModal?.epoch||0)!==epoch){stop();return;}
    if(e.cancelable)e.preventDefault();e.stopImmediatePropagation();stop();
  }
  api.stopSuppression=stop;window.addEventListener('click',click,true);window.addEventListener('pointerdown',stop,true);
  window.addEventListener('kavi:modal-state',stop);
}
";
