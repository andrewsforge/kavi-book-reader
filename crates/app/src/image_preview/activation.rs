//! A single cancellable hold owns illustration activation in both reading modes.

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

macro_rules! script {
    () => {
        concat!(r"
  var hold=null, listeners=[];
  function listen(target,name,callback,options){
    target.addEventListener(name,callback,options);
    listeners.push([target,name,callback,options]);
  }
  function blocked(){
    return !!window.__kaviActiveModal?.blocked || !!document.querySelector('.kavi-flip-stage,.kavi-slide-overlay,.menu-shade,.settings-sheet,.library,.picker-shade,.toc-sheet,.lib-form,.lib-menu');
  }
  function stopHold(c){
    if(c.timer!==null){clearTimeout(c.timer);c.timer=null;}
    if(c.observer){c.observer.disconnect();c.observer=null;}
    if(c.resize){c.resize.disconnect();c.resize=null;}
  }
", observation!(r"
  function observeHold(c,outcome){
    if(c.observed)return;c.observed=true;
    window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'image_hold',phase:outcome,
      distance:c.distance,duration_us:(performance.now()-c.time)*1000}}));
  }
"), r"
  function cancelHold(reason){
    var c=hold;if(!c||c.accepted)return;
    if(reason!=='moved')c.invalidated=true;
    if(reason!=='moved' && window.__kaviCancelReaderGesture)window.__kaviCancelReaderGesture();
    if(c.cancelled)return;
    c.cancelled=true;stopHold(c);suppressClick=true;
", observation!("    observeHold(c,reason);\n"), r"
  }
  function currentHold(c){
    var img=c.image,p=window.__kaviPag,r=img.getBoundingClientRect();
    return hold===c && !c.cancelled && !active && bodyImage(img)===img &&
      !blocked() && c.modalEpoch===(window.__kaviActiveModal?.epoch||0) && document.visibilityState==='visible' && scrollX===c.scrollX && scrollY===c.scrollY &&
      (img.currentSrc||img.src)===c.url && img.getAttribute('src')===c.src &&
      img.getAttribute('srcset')===c.srcset && img.getAttribute('sizes')===c.sizes &&
      resourceIdentity(c.root,c.url)===c.resource && c.root.firstChild===c.head &&
      (!c.paged || (p===c.pag && p.rustEpoch===c.epoch && !p.rustWaiting && !p.layoutSettling)) &&
      ['left','top','width','height'].every(function(key){return Math.abs(r[key]-c.rect[key])<.5;});
  }
  function beginHold(e){
    if(hold){cancelHold('cancelled');stopHold(hold);hold=null;}
    suppressClick=false;
    var img=bodyImage(e.target);
    if(!img||e.defaultPrevented||blocked()||img.closest('a,button,[role=button],input,select,textarea'))return;
    var paged=!!img.closest('#kavi-pages'),root=paged?document.getElementById('kavi-pages'):img.closest('.page');
    var url=img.currentSrc||img.src,resource=resourceIdentity(root,url),p=window.__kaviPag;
    if(!resource)return;
    var c=hold={id:e.pointerId,image:img,root:root,head:root.firstChild,resource:resource,paged:paged,modalEpoch:window.__kaviActiveModal?.epoch||0,
      pag:p,epoch:p&&p.rustEpoch,url:url,src:img.getAttribute('src'),srcset:img.getAttribute('srcset'),
      sizes:img.getAttribute('sizes'),rect:img.getBoundingClientRect(),x:e.clientX,y:e.clientY,
      scrollX:scrollX,scrollY:scrollY,distance:0,tapTravel:0,cancelled:false,invalidated:false,accepted:false,timer:null,observer:null,resize:null};
", observation!("    c.time=performance.now();c.observed=false;\n"), r"
    if(!currentHold(c)){cancelHold('source');return;}
    // Only retained for this contact; checks one captured node, never traverses book content.
    c.observer=new MutationObserver(function(){if(!currentHold(c))cancelHold('source');});
    c.observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,
      attributeFilter:['src','srcset','sizes','class','style','data-kavi-source','data-kavi-opening']});
    c.resize=new ResizeObserver(function(){if(!currentHold(c))cancelHold('resize');});c.resize.observe(img);
    c.timer=setTimeout(function(){
      if(!currentHold(c)){cancelHold('source');return;}
      stopHold(c);
      if(open(img)){
        c.accepted=true;suppressClick=true;
        if(window.__kaviCancelReaderGesture)window.__kaviCancelReaderGesture();
", observation!("        observeHold(c,'opened');\n"), r"
      }else cancelHold('source');
    },600);
  }
  function moveHold(e){
    var c=hold;if(!c||c.id!==e.pointerId)return;
    c.distance=Math.max(c.distance,Math.hypot(e.clientX-c.x,e.clientY-c.y));
    c.tapTravel=Math.max(c.tapTravel,Math.abs(e.clientX-c.x),Math.abs(e.clientY-c.y));
    if(c.distance>6)cancelHold('moved');
  }
  function endHold(e,cancelled){
    var c=hold;if(!c||c.id!==e.pointerId)return false;
    moveHold(e);
    if(cancelled)cancelHold('cancelled');
    stopHold(c);hold=null;
", observation!("    observeHold(c,'released');\n"), r"
    if(c.accepted){suppressClick=true;consume(e);return true;}
    if(c.cancelled){
      // Native scroll-mode clicks retain browser tap slop after a small wiggle,
      // but never after scrolling, multitouch or a stale source transition.
      suppressClick=c.paged || c.invalidated || c.tapTravel>12 || scrollX!==c.scrollX || scrollY!==c.scrollY;
    }
    return false;
  }
  listen(document,'scroll',function(){cancelHold('scroll');},true);
  listen(window,'resize',function(){cancelHold('resize');});
  listen(document,'visibilitychange',function(){if(document.visibilityState!=='visible')cancelHold('cancelled');});
  ['kavi:layout','kavi:web-context','kavi:rust-request'].forEach(function(name){
    listen(window,name,function(){cancelHold('source');});
  });
  listen(document,'contextmenu',function(e){if(hold&&bodyImage(e.target)===hold.image)consume(e);},true);
  listen(document,'dragstart',function(e){if(hold&&bodyImage(e.target)===hold.image){cancelHold('cancelled');consume(e);}},true);
  function dispose(){
    cancelHold('cancelled');if(hold)stopHold(hold);hold=null;
    if(active)finish(active);
    listeners.forEach(function(row){row[0].removeEventListener(row[1],row[2],row[3]);});listeners=[];
    sheet.remove();delete window.__kaviImagePreview;
  }
" )
    };
}

pub(super) use observation;
pub(super) use script;
