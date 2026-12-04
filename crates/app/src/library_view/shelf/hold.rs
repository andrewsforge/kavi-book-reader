//! One mounted library's delegated hold timer and two-node badge selection.

use dioxus::prelude::*;

/// Bind pointer/keyboard actions to the actual mounted library owner.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn mount(owner: u64) {
    document::eval(&format!(
        "{SCRIPT}\nwindow.__kaviLibraryActions.attach({owner});"
    ));
}

/// Release the single timer/listeners and the selected badge on unmount.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn detach(owner: u64) {
    document::eval(&format!("window.__kaviLibraryActions?.detach({owner});"));
}

#[cfg(feature = "perf_metrics")]
macro_rules! observation {
    ($body:literal) => {
        $body
    };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! observation {
    ($body:literal) => {
        ""
    };
}

const SCRIPT: &str = concat!(
    r"
(function(){
if(window.__kaviLibraryActions)window.__kaviLibraryActions.detach();
let active=null;
window.__kaviLibraryActions={detach(owner){if(active&&(owner===undefined||active.owner===owner)){active.stop();active=null;}},
attach(owner){
  this.detach(active&&active.owner);
  const root=document.querySelector('.library');
  if(!root||root.dataset.libraryOwner!==String(owner))return;
  let selected=null,contact=null,timer=null,suppressed=null,cancelledContact=false,modalContact=null;
  const blocked=()=>!!window.__kaviActiveModal?.blocked;
  const modalEpoch=()=>window.__kaviActiveModal?.epoch||0;
",
    observation!(
        r"
  function observe(c,outcome){
    try{window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'library_gesture',phase:outcome,distance:c.distance,duration_us:(performance.now()-c.time)*1000}}));}
    catch(error){root.dataset.kaviObservationError='gesture';}
  }
"
    ),
    r"
  function clear(){if(selected){delete selected.dataset.kaviActions;selected=null;}}
  function reveal(card){if(selected!==card)clear();selected=card;card.dataset.kaviActions='true';}
  function end(outcome){
    if(timer!==null){clearTimeout(timer);timer=null;}
",
    observation!(
        r"
    const c=contact;
    if(c&&!c.observed){c.observed=true;observe(c,outcome);}
"
    ),
    r"
    contact=null;
  }
  function cancel(){if(contact){suppressed=contact.card;cancelledContact=true;}end('cancelled');}
  function modalChanged(){
    const previous=contact;
    if(previous)modalContact={id:previous.id,card:previous.card};
    end('cancelled');suppressed=null;cancelledContact=false;
    if(previous){try{if(previous.target.hasPointerCapture(previous.id))previous.target.releasePointerCapture(previous.id);}catch(_){}}
  }
  function down(e){
    if(blocked())return;
    if(e.pointerType==='mouse'&&e.button!==0)return;
    if(!e.isPrimary){cancel();return;}
    modalContact=null;
    end('released');suppressed=null;cancelledContact=false;
    const card=e.target.closest&&e.target.closest('.lib-book');
    if(!card||!root.contains(card)){clear();return;}
    if(selected&&selected!==card)clear();
    if(card.dataset.deletable!=='true')return;
    if(e.target.closest('.lib-delete-hit'))return;
    if(e.isTrusted&&e.target.setPointerCapture)e.target.setPointerCapture(e.pointerId);
    const c=contact={id:e.pointerId,target:e.target,card:card,x:e.clientX,y:e.clientY,distance:0,epoch:modalEpoch()};
",
    observation!("c.time=performance.now();c.observed=false;"),
    r"
    timer=setTimeout(function(){
      timer=null;
      if(blocked()||c.epoch!==modalEpoch()||contact!==c||!card.isConnected||document.visibilityState!=='visible')return;
      reveal(card);suppressed=card;
",
    observation!("c.observed=true;observe(c,'accepted');"),
    r"
    },600);
  }
  function move(e){
    if(blocked()||(contact&&contact.epoch!==modalEpoch())){modalChanged();return;}
    const c=contact;if(!c||e.pointerId!==c.id)return;
    c.distance=Math.max(c.distance,Math.hypot(e.clientX-c.x,e.clientY-c.y));
    if(c.distance>10)cancel();
  }
  function up(e){if(contact&&e.pointerId===contact.id){move(e);end('released');}}
  function click(e){
    if(blocked())return;
    if(modalContact&&e.detail!==0&&modalContact.card.contains(e.target)
      &&(!(e.pointerId>0)||e.pointerId===modalContact.id)){
      modalContact=null;e.preventDefault();e.stopImmediatePropagation();return;
    }
    if(suppressed&&suppressed.contains(e.target)){
      suppressed=null;e.preventDefault();e.stopImmediatePropagation();
    }
  }
  function context(e){
    if(blocked())return;
    const card=e.target.closest&&e.target.closest('.lib-book');if(!card||!root.contains(card))return;
    if(card.dataset.deletable!=='true'){clear();return;}
    e.preventDefault();e.stopPropagation();
    if(!contact&&(!cancelledContact||e.button===2)&&e.pointerType!=='touch'){
      reveal(card);suppressed=card;
    }
  }
  function key(e){
    if(blocked())return;
    if(e.key==='Enter'||e.key===' '){modalContact=null;suppressed=null;}
    const card=e.target.closest&&e.target.closest('.lib-book');if(!card||!root.contains(card))return;
    if(card.dataset.deletable!=='true')return;
    if(e.key==='Escape'){e.preventDefault();clear();suppressed=null;card.querySelector('.lib-open-hit')?.focus();return;}
    if(e.target!==card.querySelector('.lib-open-hit')){if(e.target.closest('.lib-delete-hit')&&(e.key==='Enter'||e.key===' '))suppressed=null;return;}
    if(e.key==='ContextMenu'||(e.key==='F10'&&e.shiftKey)){
      e.preventDefault();end('cancelled');cancelledContact=false;reveal(card);card.querySelector('.lib-delete-hit')?.focus();
    }
  }
  document.addEventListener('pointerdown',down,true);
  document.addEventListener('pointermove',move,true);
  document.addEventListener('pointerup',up,true);
  document.addEventListener('pointercancel',cancel,true);
  document.addEventListener('lostpointercapture',cancel,true);
  document.addEventListener('visibilitychange',cancel,true);
  document.addEventListener('scroll',cancel,true);
  window.addEventListener('blur',cancel);
  window.addEventListener('kavi:modal-state',modalChanged);
  root.addEventListener('click',click,true);
  root.addEventListener('contextmenu',context,true);
  root.addEventListener('keydown',key,true);
  active={owner:owner,stop(){
    end('cancelled');clear();
    document.removeEventListener('pointerdown',down,true);document.removeEventListener('pointermove',move,true);
    document.removeEventListener('pointerup',up,true);document.removeEventListener('pointercancel',cancel,true);
    document.removeEventListener('lostpointercapture',cancel,true);document.removeEventListener('scroll',cancel,true);
    document.removeEventListener('visibilitychange',cancel,true);
    window.removeEventListener('blur',cancel);
    window.removeEventListener('kavi:modal-state',modalChanged);
    root.removeEventListener('click',click,true);root.removeEventListener('contextmenu',context,true);
    root.removeEventListener('keydown',key,true);
  }};
}};})();
"
);
