//! Page-host ownership of the native layout, the published page catalogue and
//! prepared window, the turn/query contract and the page report.
//!
//! Rust selects every page; this owner applies Rust-composed ready pages to
//! `#kavi-pages` and keeps at most the previous, current and next spreads in
//! memory. It reads no hidden source for layout, fonts, images or tables.

macro_rules! script {
    (bootstrap) => {
        r#"  // Reuse the existing state across repeated eval of the SAME reflow book. But if
  // the leftover is a fixed-layout (PDF) contract -- it set fixed:true, which the
  // reflow paginator never does -- discard it wholesale: otherwise its fixed flag,
  // anim:'Instant' and PDF turn hooks leak into a reflow book opened after a PDF.
  // A fresh object == exactly the first-open state, so the reflow path is intact.
  var P = window.__kaviPag;
  if(!P || P.fixed){ P = window.__kaviPag = {cur:0, two:false, done:false, native:null}; }
  if(P.rustEpoch == null){ P.rustEpoch=0; }
"#
    };
    (owner) => {
        r#"  var pagesEl;   // the mounted page host, obtained in kaviRelayout
  function hostSource(pg){ return pg ? pg.getAttribute('data-kavi-source') : null; }
  // The mounted reflow page host; the fixed (PDF) host carries no source and is not ours.
  function readerHost(){ var pg=document.getElementById('kavi-pages'); return hostSource(pg) ? pg : null; }
  function rustLayoutShape(pg,px,two){
    var ps=getComputedStyle(pg);
    var values=[pg.clientWidth,pg.clientHeight,px,two,ps.fontFamily,ps.fontSize,ps.lineHeight,
      ps.paddingTop,ps.paddingBottom,ps.paddingLeft,ps.paddingRight,ps.columnGap||ps.gap,
      getComputedStyle(document.documentElement).fontSize];
    ['--font-heading','--font-note','--font-verse','--scale-heading','--scale-note',
      '--scale-verse','--line-height','--header-scale','--note-line-height'].forEach(function(name){ values.push(ps.getPropertyValue(name)); });
    return JSON.stringify(values);
  }
  // The page host's source identity, geometry and opening intent own one layout.
  window.kaviBeginRustLayout=function(id,px,two,sourceId,restart){
    var pg=document.getElementById('kavi-pages');
    if(window.__kaviPag!==P || P.fixed || window.__kaviRustRequest!==id || !pg){ return null; }
    if(P.layoutSettling || !visibleLayout(pg) || pagesEl!==pg || P.px!==px || P.two!==two || hostSource(pg)!==sourceId){ return null; }
    var sz=size(), token={kind:'rust',request:id,source:sourceId,epoch:P.rustEpoch,width:sz.w,height:sz.h};
    var intent=openingIntent(pg,sourceId);
    if(intent){ token.opening=intent; }
    else if(P.origin && P.origin.source===sourceId){ token.target=P.origin.address; }
    if(restart){
      P.rustWaiting=true; P.shown=null; pg.replaceChildren(); showWarmOverlay();
    }
    P.rustTicket={token:token,pages:pg,shape:rustLayoutShape(pg,px,two)};
    P.native={token:token,pages:new Map(),starts:[],notes:[],count:0,done:false,total:null,sig:null,tocDelta:Object.create(null),tocReset:true};
    P.done=false; P.layoutSig=null;
    if(restart)presentationChanged();
    return token;
  };
  window.kaviRustLayoutOwned=function(token){
    var ticket=P.rustTicket;
    if(!token || token.kind!=='rust' || !ticket || ticket.token!==token || window.__kaviPag!==P || P.fixed){ return false; }
    if(window.__kaviRustRequest!==token.request || P.rustEpoch!==token.epoch){ return false; }
    if(ticket.pages!==document.getElementById('kavi-pages') || hostSource(ticket.pages)!==token.source){ return false; }
    return true;
  };
  window.kaviRustLayoutCurrent=function(token){
    if(!window.kaviRustLayoutOwned(token))return false;
    var ticket=P.rustTicket;
    return !P.layoutSettling && visibleLayout(ticket.pages) && ticket.shape===rustLayoutShape(ticket.pages,P.px,P.two);
  };
  window.kaviAwaitRustLayout=function(token){
    if(window.kaviRustLayoutCurrent(token))return Promise.resolve(true);
    if(!window.kaviRustLayoutOwned(token))return Promise.resolve(false);
    return new Promise(function(resolve){
      var ended=false,observer=new MutationObserver(check);
      var events=['kavi:rust-request','kavi:layout','resize','kavi:window-state'];
      function finish(value){
        if(ended)return;ended=true;observer.disconnect();
        events.forEach(function(event){window.removeEventListener(event,check);});
        document.removeEventListener('visibilitychange',check);resolve(value);
      }
      function check(){
        if(!window.kaviRustLayoutOwned(token)){finish(false);return;}
        if(!layoutForeground || P.layoutSettling || !visibleLayout(P.rustTicket.pages))return;
        finish(window.kaviRustLayoutCurrent(token));
      }
      observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,
        attributeFilter:['data-kavi-source']});
      events.forEach(function(event){window.addEventListener(event,check);});
      document.addEventListener('visibilitychange',check);check();
    });
  };
"#
    };
    (contract) => {
        r#"  function posLE(x,y){ return x.b<y.b || (x.b===y.b && x.a<=y.a); } // x not later than y (block, then atom)
  function nativeCount(){ return P.native ? P.native.count : 0; }
  function beyondEnd(index){ return !!P.native && P.native.done && index>=P.native.count; }
  // A spread is available when each of its pages is prepared or past verified EOF.
  function spreadAvailable(start){
    var n=P.native, cols=P.columnCount();
    if(!n || start<0 || !n.pages.has(start)){ return false; }
    for(var c=1;c<cols;c++){ if(!n.pages.has(start+c) && !beyondEnd(start+c)){ return false; } }
    return true;
  }
  P.columnCount=function(){ return P.two?2:1; };
  P.currentIndex=function(){ return P.cur || 0; };
  P.spreadStart=function(){
    var cols=P.columnCount();
    return Math.floor((P.cur || 0) / cols) * cols;
  };
  P.targetIndex=function(dir){
    var start=P.spreadStart(), cols=P.columnCount();
    return dir === 'next' ? start + cols : start - cols;
  };
  P.isReady=function(){ return !!P.native && P.native.token.request===window.__kaviRustRequest && !P.rustWaiting && !P.layoutSettling && !!pagesEl && pagesEl===readerHost() && pagesEl.children.length>0 && !openingPending(); };
  P.hasPage=function(pageIdx){ return pageIdx>=0 && pageIdx<nativeCount(); };
  P.canTurn=function(dir){
    if(!P.isReady()){ return false; }
    var target=P.targetIndex(dir);
    if(target<0 || beyondEnd(target)){ return false; }
    if(spreadAvailable(target)){ return true; }
    // A missing target is prepared by the native owner; this turn stays refused.
    requestPresentation({page:target,applied:false,prepare:true});
    return false;
  };
  P.prepareTurn=function(dir){
    if(!P.isReady()){ return false; }
    var target=P.targetIndex(dir);
    if(target<0 || beyondEnd(target)){ return false; }
    if(spreadAvailable(target)){ return true; }
    return whenAvailable(target);
  };
  P.canStartDrag=function(dir){ return P.canTurn(dir); };
  P.fillPage=function(target){
    var page=target && target.host && P.native && P.native.pages.get(target.pageIdx);
    if(!page){ return false; }
    // Animation surfaces are copies; the prepared column stays for the page host.
    var col=columnOf(page,size());
    if(col===page.col){ col=col.cloneNode(true); col.kaviPage=page; }
    target.host.appendChild(col);
    return true;
  };
  P.renderVisible=renderVisible;
  P.size=size;
  P.pageCount=function(){ return P.native && P.native.done ? P.native.total : null; };
"#
    };
    (report) => {
        r#"  P.currentPages=function(){
    var cols=P.columnCount(), pg=document.getElementById('kavi-pages'), sid=hostSource(pg);
    var right=(cols===2 && P.hasPage(P.cur+1)) ? (P.cur+2) : null;
    var fit=window.__sliceFit||{}, page=P.native && P.native.pages.get(P.cur);
    var shown=!!page && !!pagesEl && pagesEl.children.length>0 && P.shown===P.cur;
    return { source: sid ? 'kavi-source:'+sid : null, left: P.cur+1, right: right, total: P.pageCount(), over: fit.over, slack: fit.slack,
      anchor: page ? page.anchor : '', sig: P.layoutSig || null, layout_waiting: !!P.rustWaiting || openingPending() || !shown };
  };
"#
    };
    (publish) => {
        r#"  // Rust publication: catalogue suffix, prepared pages, the kept window and an
  // optional spread to present. Returns whether this owner accepted it.
  window.kaviApplyNative=function(packet,token){
    var n=P.native;
    if(!window.kaviRustLayoutCurrent(token) || !n || n.token!==token){ return false; }
    var catalogue=packet.catalogue;
    if(catalogue){
      if(catalogue.offset!==n.count){ return false; }
      if(catalogue.ids){ n.ids=catalogue.ids; }
      if(catalogue.toc_reset){ n.tocReset=true; n.tocDelta=Object.create(null); }
      Object.keys(catalogue.toc||{}).forEach(function(href){ n.tocDelta[href]=catalogue.toc[href]+1; });
      catalogue.pages.forEach(function(entry){ n.starts.push(entry[0]); n.notes.push(entry[1]); });
      n.count=n.starts.length;
      if(catalogue.done){ n.done=true; n.total=catalogue.total; if(catalogue.sig!=null)n.sig=catalogue.sig; }
    }
    (packet.window || []).forEach(function(page){ n.pages.set(page.index,page); });
    // Neighbours are parsed on arrival, off the next turn's path.
    if(packet.present==null && pagesEl){
      var sz=size();
      (packet.window || []).forEach(function(page){ if(!page.col){ page.col=readyColumn(page,sz); } });
    }
    if(packet.keep){
      Array.from(n.pages.keys()).forEach(function(index){
        if(index<packet.keep[0] || index>=packet.keep[1]){ n.pages.delete(index); }
      });
    }
    P.done=n.done; P.layoutSig=n.sig;
    if(packet.rejected){
      presentationWaiters=presentationWaiters.filter(function(waiter){
        if(waiter.seq===packet.rejected){ waiter.resolve(false);return false; }return true;
      });
    }
    if(packet.present!=null){
      if(!spreadAvailable(packet.present)){ return false; }
      P.cur=packet.present;
      P.rustWaiting=false;
      if(!renderVisible(packet.seq===0)){ return false; }
      finishOpening();
      signalReady();
      // Only the request this spread was presented for is acknowledged by it.
      presentationWaiters.forEach(function(waiter){
        if(waiter.spread==null && waiter.available==null && waiter.seq===packet.seq){ waiter.spread=packet.present; waiter.applied=true; }
      });
    }
    presentationChanged();
    window.dispatchEvent(new Event('kavi:pages'));
    return true;
  };
"#
    };
}

pub(super) use script;
