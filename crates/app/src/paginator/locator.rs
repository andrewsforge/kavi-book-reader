//! Native source navigation through read-only lookup and the existing
//! presentation/turn acknowledgement owner.
//!
//! A turn applies the next spread from the prepared window at once and resolves
//! only when that spread and its matching header are presented; a missing target
//! is requested from the native owner, never built here. Numeric, address and
//! restore targets share that owner.

macro_rules! script {
    (presentation) => {
        concat!(r#"  // Pending presentation acknowledgements: each resolves once, with true when its
  // spread and matching header are presented by the same layout, false when that
  // layout or source is replaced, the spread changes or a newer request supersedes it.
  var presentationWaiters=[];
  function headerMatches(){
    var header=document.querySelector('.reader-header'), pg=document.getElementById('kavi-pages');
    if(!header || !pg || pg.getAttribute('data-kavi-header-ready')!=='true' || openingPending()){ return false; }
    var right=P.two && P.hasPage(P.cur+1) ? String(P.cur+2) : null, total=P.pageCount();
    return header.getAttribute('data-kavi-source')===hostSource(pg) &&
      header.getAttribute('data-kavi-left')===String(P.cur+1) && header.getAttribute('data-kavi-right')===right &&
      header.getAttribute('data-kavi-total')===(total==null ? null : String(total));
  }
  var headerObserver=null;
  function stopPresentationObservation(){
    if(headerObserver){ headerObserver.disconnect(); headerObserver=null; }
    window.removeEventListener('kavi:rust-request',presentationChanged);
  }
  function presentationChanged(){
    if(!presentationWaiters.length){ stopPresentationObservation(); return; }
    window.addEventListener('kavi:rust-request',presentationChanged);
    presentationWaiters=presentationWaiters.filter(function(waiter){
      var n=P.native;
      if(!n || n.token!==waiter.token || n.token.request!==window.__kaviRustRequest || window.__kaviPag!==P || document.getElementById('kavi-pages')!==pagesEl){ waiter.resolve(false); return false; }
      if(waiter.available!=null){
        if(beyondEnd(waiter.available) || (n.done && waiter.available<0)){ waiter.resolve(false); return false; }
        if(spreadAvailable(waiter.available)){ waiter.resolve(true); return false; }
        return true;
      }
      if(waiter.spread==null){ return true; } // its request is not presented yet
      if(P.shown===waiter.spread && P.cur===waiter.spread && headerMatches()){ waiter.resolve(true); return false; }
      if(P.cur!==waiter.spread && waiter.applied){ waiter.resolve(false); return false; }
      return true;
    });
    if(!presentationWaiters.length){ stopPresentationObservation(); return; }
    if(!headerObserver){
      headerObserver=new MutationObserver(presentationChanged);
      headerObserver.observe(document.documentElement,{childList:true,subtree:true,attributes:true,
        attributeFilter:['data-kavi-header-ready','data-kavi-opening','data-kavi-left','data-kavi-right','data-kavi-total','data-kavi-source']});
    }
  }
  function whenPresented(spread,applied){
    var n=P.native;
    if(!n){ return Promise.resolve(false); }
    return new Promise(function(resolve){
      presentationWaiters.push({token:n.token,spread:spread,applied:applied,resolve:resolve});
      presentationChanged();
    });
  }
  // The spread the native owner presents for request `seq`.
  function whenRequested(seq){
    var n=P.native;
    if(!n || !seq){ return Promise.resolve(false); }
    return new Promise(function(resolve){
      presentationWaiters.push({token:n.token,seq:seq,spread:null,applied:false,resolve:resolve});
      presentationChanged();
    });
  }
  function whenAvailable(spread){
    var n=P.native, seq=requestPresentation({page:spread,applied:false,prepare:true});
    if(!n || !seq){ return Promise.resolve(false); }
    return new Promise(function(resolve){
      presentationWaiters.push({token:n.token,seq:seq,available:spread,resolve:resolve});
      presentationChanged();
    });
  }
  var presentationSeq=0;
  // Forward one owned presentation request to the native owner and return its
  // number, 0 when it cannot be sent. The native owner keeps only the newest
  // request, so every earlier pending request is settled as superseded.
  function requestPresentation(want){
    var n=P.native;
    if(!n || !P.nativeWant){
"#, $crate::paginator::locator::want_trace!(refused), r#"      return 0;
    }
    // Preparing only moves the window: the current spread stays presented.
    if(want.prepare && n.prepared===want.page && n.preparedSeq){ return n.preparedSeq; }
    want.seq=++presentationSeq;
    presentationWaiters=presentationWaiters.filter(function(waiter){
      if(waiter.seq!=null && waiter.seq<want.seq && (waiter.spread==null || waiter.available!=null)){ waiter.resolve(false); return false; }
      return true;
    });
    if(want.prepare){ n.prepared=want.page; n.preparedSeq=want.seq; want.applied=true; }
    else { n.prepared=null; n.preparedSeq=0; }
    delete want.prepare;
    var sent=P.nativeWant(want);
"#, $crate::paginator::locator::want_trace!(), r#"    if(!sent){ n.prepared=null; n.preparedSeq=0; }
    return sent ? want.seq : 0;
  }
  // Apply a prepared spread now; the native owner then moves the window.
  function applySpread(spread){
    var previous=P.cur;
    P.cur=spread;
"#, $crate::paginator::locator::want_trace!(apply_begin), r#"    if(!renderVisible()){ P.cur=previous; renderVisible(); return false; }
"#, $crate::paginator::locator::want_trace!(apply_end), r#"
    // The page report goes first; the window then moves behind the applied spread.
    window.dispatchEvent(new Event('kavi:pages'));
    requestPresentation({page:spread,applied:true});
    return true;
  }
  // Present `page` (zero-based) through the native owner: at once from the
  // prepared window, otherwise by native continuation. Resolves on the terminal
  // acknowledgement of the applied spread and header.
  function presentPage(page){
    var cols=P.columnCount(), spread=Math.max(0,Math.floor(page/cols)*cols);
    if(!P.native){ return Promise.resolve(false); }
    if(spread===P.cur && P.shown===P.cur){ return whenPresented(spread,true); }
    if(spreadAvailable(spread) && P.isReady()){
      if(!applySpread(spread)){ return Promise.resolve(false); }
      return whenPresented(spread,true);
    }
    // The native owner presents the spread it resolves, clamped after EOF.
    return whenRequested(requestPresentation({page:page,applied:false}));
  }
"#)
    };
    (navigation) => {
        concat!(r#"  P.commit=function(dir){
    if(!P.isReady()){ return Promise.resolve(false); }
    var target=P.targetIndex(dir);
    if(target<0 || beyondEnd(target)){ return Promise.resolve(false); }
    var outcome=presentPage(target);
"#, $crate::paginator::locator::want_trace!(turn), r#"    return outcome;
  };
  P.gotoPage=function(n){ return presentPage(Math.max(0,(Number(n)||1)-1)); };
  P.goto=function(href){
    var root=document.querySelector('.reader.scroll .viewport .page');
    // Paged link intents enter the same latest-request owner immediately;
    // native ID resolution cannot let an older lookup overtake a newer intent.
    if(!root){ return P.native && P.native.token.request===window.__kaviRustRequest && hostSource(readerHost())===P.native.token.source ? whenRequested(requestPresentation({href:String(href||''),applied:false})) : Promise.resolve(false); }
    var lookup=window.kaviSourceLookup;
    if(!lookup)return Promise.resolve(false);
    var head=root.firstChild, intent=++presentationSeq;
    return lookup({kind:'target',href:String(href||'')}).then(function(target){
      if(!target || window.__kaviPag!==P || intent!==presentationSeq || !root.isConnected || root.firstChild!==head)return false;
      var node=root.querySelector('[data-kavi-node="'+target.node+'"]');
      if(!node)return false;node.scrollIntoView({block:'start'});return true;
    });
  };
  // A saved position of the current source through the same native owner.
  window.kaviRestore=function(page, anchor, sig){
    return whenRequested(requestPresentation({restore:{page:Math.max(1,Number(page)||1),anchor:anchor||null,sig:sig||null},applied:false}));
  };
"#)
    };
    (entry_points) => {
        r#"  window.kaviGotoPage=function(n){ return P.gotoPage(n); };
  window.kaviNext=function(){ return P.commit('next'); };
  window.kaviPrev=function(){ return P.commit('prev'); };
  window.kaviGoto=function(href){ return P.goto(href); };
"#
    };
}

pub(super) use script;

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! anchor_trace {
    (listen) => {
        "var kaviAnchorSend = function(event) { dioxus.send('anchor_restore ' + JSON.stringify(event.detail)); };\n\
         window.addEventListener('kavi:anchor-restore', kaviAnchorSend);\n"
    };
    (stop) => {
        "window.removeEventListener('kavi:anchor-restore', kaviAnchorSend);\n"
    };
}

#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
macro_rules! anchor_trace {
    ($part:ident) => {
        ""
    };
}

pub(super) use anchor_trace;

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! want_trace {
    () => {
        "    window.dispatchEvent(new CustomEvent('kavi:lifecycle-trace',{detail:{event:'want',want:want,sent:sent,page:P.cur+1,pages:P.native?P.native.count:0,window:P.native?Array.from(P.native.pages.keys()):[]}}));\n"
    };
    (refused) => {
        "      window.dispatchEvent(new CustomEvent('kavi:lifecycle-trace',{detail:{event:'want-refused',want:want,native:!!P.native,channel:!!P.nativeWant}}));\n"
    };
    (turn) => {
        "    outcome.then(function(ok){var h=document.querySelector('.reader-header');window.dispatchEvent(new CustomEvent('kavi:lifecycle-trace',{detail:{event:'turn',dir:dir,target:target,ok:ok,page:P.cur+1,header:h?[h.getAttribute('data-kavi-left'),h.getAttribute('data-kavi-right'),h.getAttribute('data-kavi-total')]:null}}));});\n"
    };
    (apply_begin) => {
        "    var applyStarted=performance.now();\n"
    };
    (apply_end) => {
        "    window.dispatchEvent(new CustomEvent('kavi:lifecycle-trace',{detail:{event:'apply',spread:spread,ms:performance.now()-applyStarted,bytes:P.native.pages.get(spread).content.length+P.native.pages.get(spread).foot.length}}));\n"
    };
}

#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
macro_rules! want_trace {
    ($($part:ident)?) => {
        ""
    };
}

pub(super) use want_trace;
