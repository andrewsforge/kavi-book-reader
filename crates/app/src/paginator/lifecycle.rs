//! Settled reflow invalidation, visibility recovery, and mounted geometry observation.

macro_rules! script {
    () => {
        concat!(r#"  var layoutForeground=false;
  function readForeground(){
    return document.visibilityState==='visible' && (!window.KaviUiRotation || !window.KaviUiRotation.isActive || window.KaviUiRotation.isActive());
  }
  layoutForeground=readForeground();
  function refreshForeground(){
    var next=readForeground();
    if(next!==layoutForeground)P.suspendRevision=(P.suspendRevision||0)+1;
    layoutForeground=next;
  }
  function visibleLayout(pg){
    if(!layoutForeground || document.visibilityState!=='visible' || !pg || !pg.isConnected){ return false; }
    if(!pg.getClientRects().length){ return false; }
    var cs=getComputedStyle(pg), two=P.layoutRequest ? P.layoutRequest.two : P.two;
    var gap=two ? (parseFloat(cs.columnGap||cs.gap)||0) : 0;
    return pg.clientWidth-(parseFloat(cs.paddingLeft)||0)-(parseFloat(cs.paddingRight)||0)-gap >= (two ? 2 : 1) &&
      pg.clientHeight>(parseFloat(cs.paddingTop)||0)+(parseFloat(cs.paddingBottom)||0);
  }
  function requestRustLayout(generation){
"#, lifecycle_observe!("request"), r#"
    P.rustNeed={request:generation,epoch:P.rustEpoch};
    window.dispatchEvent(new Event('kavi:rust-layout'));
"#, trace!("settled"), r#"  }
  // Invalidate the current native layout; its position is kept by source address.
  function invalidateRustLayout(px,two,cold){
"#, lifecycle_observe!("invalidate"), r#"
    P.rustEpoch++; P.rustTicket=null; P.rustNeed=null; P.native=null; P.shown=null;
    P.px=px; P.two=two;
    P.done=false; P.layoutSig=null; window.__kaviPages=null;
    P.rustWaiting=true; P.cold=!!cold;
    presentationChanged();
    pagesEl.replaceChildren(); showWarmOverlay();
    window.__sliceFit={over:0,slack:0};
    window.dispatchEvent(new Event('kavi:pages'));
"#, trace!("invalidated"), r#"  }
  function commitRelayout(px,two,cold,generation){
    pagesEl=readerHost();
    if(!visibleLayout(pagesEl)){ return false; }
    var shape=rustLayoutShape(pagesEl,px,two), identity=P.rustIdentity, sid=hostSource(pagesEl);
    var same=identity && identity.pages===pagesEl && identity.source===sid && identity.shape===shape;
    var inFlight=P.rustTicket && P.rustTicket.token.request===window.__kaviRustRequest;
    if(same && !cold && (P.native || inFlight)){
"#, lifecycle_observe!("kept"), r#"
      P.layoutSettling=false; if(P.native && P.shown!=null){ hideWarmOverlay(); }
      window.dispatchEvent(new Event('kavi:layout'));
      return true;
    }
    if(!P.rustWaiting){ invalidateRustLayout(px,two,cold); }
    P.px=px; P.two=two;
    P.rustIdentity={pages:pagesEl,source:sid,shape:shape};
    P.layoutSettling=false;
    requestRustLayout(generation);
    window.dispatchEvent(new Event('kavi:layout'));
    return true;
  }
  window.kaviLayoutFailed=function(generation,labels){
    if(window.__kaviRustRequest!==generation || !readerHost()) return;
    showLayoutFailure(labels,function(){
      if(window.__kaviRustRequest!==generation) return;
      P.rustEpoch++; P.rustTicket=null; P.layoutRequest=null; P.rustIdentity=null; P.rustWaiting=false;
      showWarmOverlay(); window.kaviRelayout(P.px,P.two,false);
    });
  };
  function showLayoutFailure(labels,onRetry){
    var overlay=document.getElementById('kavi-warm');
    if(!overlay) return;
    overlay.replaceChildren();
    var content=document.createElement('div'), label=document.createElement('p'), retry=document.createElement('button');
    content.style.cssText='max-width:32rem;margin:1.5rem;padding:1.5rem;text-align:center;color:var(--content-fg,#111);font:1.1rem/1.5 sans-serif;';
    retry.style.cssText='min-height:44px;padding:10px 24px;border:1px solid currentColor;border-radius:8px;color:var(--ui-fg,#111);background:var(--sheet-bg,#fff);font:inherit;';
    label.textContent=labels.failed;
    retry.textContent=labels.retry;
    retry.onclick=onRetry;
    content.appendChild(label); content.appendChild(retry); overlay.appendChild(content); overlay.dataset.visible='true';
    window.dispatchEvent(new Event('kavi:cover'));
  }
  window.kaviCurrentPages=function(){ return P.currentPages(); };
  window.kaviLeaveReader=function(){
    hideWarmOverlay();
    if(window.__kaviPag!==P) return;
    P.dismissedSource=hostSource(readerHost());
    stopImageResources();
    if(P.opening){ P.opening=null; }
    P.rustEpoch++;P.rustTicket=null;P.layoutRequest=null;P.rustWaiting=false;P.layoutSettling=false;P.native=null;P.shown=null;
    presentationChanged();
    if(window.__kaviWatchMount) window.__kaviWatchMount();
  };
  window.kaviRelayout=function(px,two,cold){
    var pg=readerHost(), sid=hostSource(pg);
    if(sid && sid===P.dismissedSource){hideWarmOverlay();return;}
    if(sid) P.dismissedSource=null;
    pagesEl=pg;
    if(pg && pg.hasAttribute('data-kavi-opening') && P.openedSource!==pg.getAttribute('data-kavi-opening')){
      var openingSize=Number(pg.getAttribute('data-kavi-size'));
      if(openingSize>0){ px=openingSize; two=pg.getAttribute('data-kavi-two')==='true'; }
    }
    if(P.scrollImageJob) refreshScrollImages();
    observeImages(document.querySelector('.reader.scroll .viewport .page'));
    var previous=P.layoutRequest;
    P.layoutRequest={px:px,two:two,cold:!!cold || !!(previous && previous.cold),
      generation:previous ? previous.generation : window.__kaviRustRequest};
    if(!pg){
      P.layoutSettling=true;
      if(window.__kaviWatchMount){ window.__kaviWatchMount(); }
      return;
    }
    if(!layoutForeground || document.visibilityState!=='visible'){ P.layoutSettling=true;
"#, lifecycle_observe!("defer"), r#"      return; }
    pg.style.fontSize=px+'px';
    var identity=P.rustIdentity;
    if(identity && identity.source!==sid){
      // Another source: its position starts from its own opening intent.
      P.rustIdentity=null; P.rustTicket=null; P.native=null; P.shown=null; P.origin=null;
      P.cur=0; P.target=null;
      P.done=false; P.layoutSig=null; P.rustWaiting=false;
      presentationChanged();
      pg.replaceChildren(); showWarmOverlay();
    }
    if(!visibleLayout(pg)){ P.layoutSettling=true; return; }
    if(commitRelayout(px,two,P.layoutRequest.cold,P.layoutRequest.generation)){ P.layoutRequest=null; }
    else { P.layoutSettling=true; }
  };
  if(window.__kaviLifecycleStop){ window.__kaviLifecycleStop(); }
  function recover(){
    refreshForeground();
"#, lifecycle_observe!("recover"), r#"
    if(window.__kaviPag!==P || P.fixed){ stopImageResources(); return; }
    var request=P.layoutRequest, pg=readerHost();
    if(pg && hostSource(pg)===P.dismissedSource){hideWarmOverlay();return;}
    if(!pg){
      window.__kaviScrollProgress?.();
      observeImages(document.querySelector('.reader.scroll .viewport .page'));
      hideWarmOverlay(); refreshScrollImages();
      if(request && window.__kaviWatchMount) window.__kaviWatchMount();
      return;
    }
    if(request){ window.kaviRelayout(request.px,request.two,request.cold); }
    else if(P.px!=null){ window.kaviRelayout(P.px,P.two,!!P.cold); }
  }
  function visibility(){
    refreshForeground();
"#, trace!("visibility"), r#"    if(document.visibilityState!=='visible'){
"#, lifecycle_observe!("hidden"), r#"
      if(P.scrollImageJob && !P.scrollImageJob.done){ P.scrollImageJob.cancelled=true; if(P.scrollImageJob.cancelImages) P.scrollImageJob.cancelImages(); }
      return;
    }
"#, lifecycle_observe!("visible"), r#"    recover();
  }
  var observed=null;
  var geometry=new ResizeObserver(recover);
  function mount(){
    var pg=document.getElementById('kavi-pages') || document.querySelector('.reader.scroll .viewport .page');
    if(pg===observed){ return; }
    geometry.disconnect(); observed=pg;
    if(pg){ mounting.disconnect(); geometry.observe(pg); recover(); }
  }
  var mounting=new MutationObserver(mount);
  window.__kaviWatchMount=function(){ mounting.observe(document.documentElement,{childList:true,subtree:true}); };
  window.__kaviWatchMount();
  window.addEventListener('resize',recover);
  window.addEventListener('kavi:window-state',recover);
  document.addEventListener('visibilitychange',visibility);
  window.addEventListener('pageshow',recover);
  window.__kaviLifecycleStop=function(){
    window.removeEventListener('resize',recover);
    window.removeEventListener('kavi:window-state',recover);
    document.removeEventListener('visibilitychange',visibility);
    window.removeEventListener('pageshow',recover);
    geometry.disconnect(); mounting.disconnect();
    stopImageResources();
  };
  mount();
"#)
    };
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! trace {
    (listen) => { "var kaviLifecycleTrace=function(e){ dioxus.send((e.detail.event==='inspect-text-units'?'unit_inspection ':'layout_trace ')+JSON.stringify(e.detail)); }; window.addEventListener('kavi:lifecycle-trace',kaviLifecycleTrace); var kaviInspectTextUnits=function(start,count,lines){if(!Number.isSafeInteger(start)||start<0||!Number.isSafeInteger(count)||count<1||count>64)throw new Error('Invalid text inspection range');var pg=document.getElementById('kavi-pages'),mark=pg&&pg.getAttribute('data-kavi-source');if(!mark)throw new Error('Missing text inspection source');window.dispatchEvent(new CustomEvent('kavi:lifecycle-trace',{detail:{event:'inspect-text-units',source:mark,start:start,count:count,lines:!!lines}}));}; window.kaviInspectTextUnits=kaviInspectTextUnits; var kaviInspectTextLines=function(start,count){kaviInspectTextUnits(start,count,true);}; window.kaviInspectTextLines=kaviInspectTextLines;\n" };
    (stop) => { "window.removeEventListener('kavi:lifecycle-trace',kaviLifecycleTrace); if(window.kaviInspectTextUnits===kaviInspectTextUnits)delete window.kaviInspectTextUnits; if(window.kaviInspectTextLines===kaviInspectTextLines)delete window.kaviInspectTextLines;\n" };
    ($event:literal) => {
        concat!("window.dispatchEvent(new CustomEvent('kavi:lifecycle-trace',{detail:{event:'", $event,
            "',request:window.__kaviRustRequest,epoch:P.rustEpoch,source:P.opening?P.opening.id:P.openedSource,page:P.cur+1,requestedPage:P.opening?P.opening.request.page:null,visible:document.visibilityState,viewport:[innerWidth,innerHeight],done:P.done,pages:P.native?P.native.count:0,columns:pagesEl?pagesEl.children.length:0}}));\n")
    };
}

#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
macro_rules! trace {
    ($event:tt) => {
        ""
    };
}

pub(super) use script;
pub(super) use trace;
