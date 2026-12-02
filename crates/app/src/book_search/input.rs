//! Capture-phase ownership of search interactions and the exit sequence.

pub(super) const SCRIPT: &str = r"
function installInput(s){
  const pointers=new Map();let sequence=null,blockClick=false;
  const control=e=>s.ui?.root.contains(e.target);
  const consume=e=>{if(e.cancelable)e.preventDefault();e.stopImmediatePropagation();};
  function down(e){
    if(!current(s))return;
    if(control(e)){blockClick=true;return;}
    if(e.pointerType==='mouse'&&e.button!==0){consume(e);return;}
    blockClick=false;
    if(!pointers.size)sequence={x:e.clientX,y:e.clientY,time:e.timeStamp,moved:false,multi:false,cancelled:false};
    pointers.set(e.pointerId,true);if(pointers.size>1)sequence.multi=true;consume(e);
  }
  function move(e){
    if(!pointers.has(e.pointerId))return;
    if(Math.hypot(e.clientX-sequence.x,e.clientY-sequence.y)>6)sequence.moved=true;consume(e);
  }
  function up(e){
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
    if(!current(s))return;
    if(control(e)){if(!e.target.closest('button,input'))consume(e);return;}
    consume(e);if(blockClick){blockClick=false;return;}close('click');
  }
  function wheel(e){
    if(current(s)&&!(e.type==='touchmove'&&control(e)&&e.target.closest('input')))consume(e);
  }
  function key(e){
    if(!current(s)||(control(e)&&e.target.closest('input')))return;
    if(e.key===' '&&control(e)&&e.target.closest('button'))return;
    if(['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','PageUp','PageDown','Home','End',' '].includes(e.key))consume(e);
  }
  const handlers=[['pointerdown',down],['pointermove',move],['pointerup',up],['pointercancel',up],['lostpointercapture',up],['click',click],['wheel',wheel],['touchmove',wheel],['keydown',key]];
  for(const [event,fn] of handlers)window.addEventListener(event,fn,{capture:true,passive:false});
  s.stopInput=()=>{for(const [event,fn] of handlers)window.removeEventListener(event,fn,true);pointers.clear();};
}
function suppressExitClick(){
  if(api.stopSuppression)api.stopSuppression();
  function stop(){window.removeEventListener('click',click,true);window.removeEventListener('pointerdown',stop,true);api.stopSuppression=null;}
  function click(e){if(e.cancelable)e.preventDefault();e.stopImmediatePropagation();stop();}
  api.stopSuppression=stop;window.addEventListener('click',click,true);window.addEventListener('pointerdown',stop,true);
}
";
