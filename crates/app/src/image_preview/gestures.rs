//! Pointer and keyboard input for previews of book illustrations.

macro_rules! script {
    () => {
        concat!(r#"  var contact=null;
  function modalBlocked(){return !!window.__kaviActiveModal?.blocked;}
  listen(window,'kavi:modal-state',function(){
    cancelHold('modal');if(hold)stopHold(hold);hold=null;contact=null;suppressClick=false;
    if(active){
      var state=active,ids=Array.from(state.pointers.keys());
      state.pointers.clear();state.sequence=null;state.gesture=null;
      ids.forEach(function(id){try{if(state.stage.hasPointerCapture(id))state.stage.releasePointerCapture(id);}catch(_){}});
    }
  });
  function consume(e){ e.preventDefault();e.stopPropagation(); }
  function previewDown(s,e){
    if(!s.pointers.size){
      s.sequence={time:e.timeStamp,moved:false,multi:!!contact||!!hold,cancelled:false};
"#,trace!("gesture-started"),r#"    }
    s.pointers.set(e.pointerId,{x:e.clientX,y:e.clientY,startX:e.clientX,startY:e.clientY});
    if(s.pointers.size>1) s.sequence.multi=true;
    if(contact && contact.owner===s){contact.cancelled=true;s.sequence.multi=true;}
    try{s.stage.setPointerCapture(e.pointerId)}catch(_){}
    rebasePointers(s);
  }
  function previewMove(s,e){
    var point=s.pointers.get(e.pointerId);if(!point) return;
    point.x=e.clientX;point.y=e.clientY;
    if(Math.hypot(point.x-point.startX,point.y-point.startY)>6) s.sequence.moved=true;
    moveView(s);
  }
  function previewUp(s,e,cancelled){
    if(!s.pointers.has(e.pointerId)) return;
    if(cancelled) s.sequence.cancelled=true; else previewMove(s,e);
    s.pointers.delete(e.pointerId);suppressClick=true;
    try{if(s.stage.hasPointerCapture(e.pointerId))s.stage.releasePointerCapture(e.pointerId)}catch(_){}
    if(s.pointers.size){rebasePointers(s);return;}
    var sequence=s.sequence;s.sequence=null;s.gesture=null;
"#,trace!("gesture-finished"),r#"    if(!sequence.cancelled && !sequence.multi && !sequence.moved && e.timeStamp-sequence.time<=450) close();
  }
  function toolbarTarget(target){return active && active.toolbar.contains(target);}
  listen(document,'pointerdown',function(e){
    if(modalBlocked())return;
    if(e.pointerType==='mouse' && e.button!==0) return;
    if(e.isPrimary) suppressClick=false;
    if(!e.isPrimary)cancelHold('multitouch');
    if(active){
      if(active.stage.contains(e.target)) previewDown(active,e);
      else {
        contact={id:e.pointerId,x:e.clientX,y:e.clientY,time:e.timeStamp,owner:active,moved:false,
          toolbar:toolbarTarget(e.target),cancelled:active.pointers.size>0 || !e.isPrimary};
        if(active.sequence) active.sequence.multi=true;
      }
      if(!toolbarTarget(e.target)) consume(e);
      return;
    }
    if(!e.isPrimary)return;
    beginHold(e);
  },true);
  listen(document,'pointermove',function(e){
    if(modalBlocked())return;
    moveHold(e);
    if(active && active.pointers.has(e.pointerId)) previewMove(active,e);
    if(contact && contact.id===e.pointerId && Math.hypot(e.clientX-contact.x,e.clientY-contact.y)>6) contact.moved=true;
    if(active) consume(e);
  },true);
  listen(document,'pointercancel',function(e){
    if(modalBlocked())return;
    if(endHold(e,true))return;
    if(active && active.pointers.has(e.pointerId)) previewUp(active,e,true);
    if(contact && contact.id===e.pointerId){contact=null;suppressClick=true;}
    if(active) consume(e);
  },true);
  listen(document,'lostpointercapture',function(e){
    if(modalBlocked())return;
    if(hold&&hold.id===e.pointerId)cancelHold('cancelled');
    if(active && active.pointers.has(e.pointerId)) previewUp(active,e,true);
  },true);
  listen(document,'pointerup',function(e){
    if(modalBlocked())return;
    if(endHold(e,false))return;
    if(active && active.pointers.has(e.pointerId)){previewUp(active,e,false);consume(e);return;}
    var c=contact;
    if(c && c.id===e.pointerId){
      contact=null;suppressClick=true;
      var tap=!c.cancelled && !c.moved && Math.hypot(e.clientX-c.x,e.clientY-c.y)<=6 && e.timeStamp-c.time<=450;
      if(c.owner){
        if(active===c.owner && c.toolbar && !c.cancelled && toolbarTarget(e.target)){suppressClick=false;return;}
        if(active===c.owner && tap)close();consume(e);
      }
    } else if(active) consume(e);
  },true);
  listen(document,'click',function(e){
    if(modalBlocked())return;
    // The page gesture bridge deliberately dispatches this one menu action.
    // Leave suppression armed for the following browser click on the illustration.
    if(!active && e.target.closest && e.target.closest('.tap-center'))return;
    if(suppressClick){suppressClick=false;consume(e);return;}
    if(e.defaultPrevented) return;
    if(active){if(toolbarTarget(e.target))return;close();consume(e);return;}
  },true);
  listen(document,'wheel',function(e){if(modalBlocked())return;cancelHold('scroll');if(active)consume(e)}, {capture:true,passive:false});
  listen(document,'touchmove',function(e){if(modalBlocked())return;if(active)consume(e)}, {capture:true,passive:false});
  listen(document,'keydown',function(e){
    if(modalBlocked())return;
    if(!active){
      if((e.key==='Enter' || e.key===' ') && e.target.closest && e.target.closest('button,[role=button]')) suppressClick=false;
      return;
    }
    if(e.key==='Tab'){
      var buttons=Array.from(active.toolbar.querySelectorAll('button:not(:disabled)'));
      var index=buttons.indexOf(document.activeElement),step=e.shiftKey?-1:1;
      if(index<0)index=e.shiftKey?0:-1;
      buttons[(index+step+buttons.length)%buttons.length].focus({preventScroll:true});
    } else if((e.key==='Enter' || e.key===' ') && toolbarTarget(e.target)){
      suppressClick=false;return;
    } else if(e.key==='Escape' || e.key==='Enter' || e.key===' ')close();
    consume(e);
  },true);
"#)
    };
}

pub(super) use script;
