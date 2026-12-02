//! Image resource readiness and invalidation under the current layout owner.

mod fit;
mod fitting;
mod measure;
mod resources;
mod scroll;

pub(super) use fit::script as fit_script;
pub(super) use fitting::script as fitting_script;
pub(super) use measure::script as measure_script;
pub(super) use resources::script as resource_script;
pub(super) use scroll::script as scroll_script;

macro_rules! script {
    () => {
        r#"  function layoutImages(root){ return Array.from(root.querySelectorAll('img')); }
  function imageSourceStyle(node,root){
    var context=[];
    for(var n=node;n && n!==root;n=n.parentElement){
      context.push(n.getAttribute('class'),n.getAttribute('style'),n.getAttribute('width'),n.getAttribute('height'));
    }
    return JSON.stringify(context);
  }
  function imageContext(node){
    var cs=getComputedStyle(node);
    return JSON.stringify([cs.fontFamily,cs.fontSize,cs.lineHeight,cs.width,cs.height,cs.maxWidth,cs.maxHeight,cs.verticalAlign]);
  }
  function scopedImages(root,roots){
    if(!roots) return layoutImages(root);
    return Array.from(new Set(roots.flatMap(function(node){
      return (node.matches('img') ? [node] : []).concat(layoutImages(node));
    })));
  }
  function imageSources(root,roots){
    return {root:root,roots:roots,items:scopedImages(root,roots).map(function(n){
      return {node:n,src:n.getAttribute('src'),set:n.getAttribute('srcset'),sizes:n.getAttribute('sizes'),style:imageSourceStyle(n,root)};
    })};
  }
  function imageSourcesCurrent(snapshot){
    if(!snapshot) return true;
    if(snapshot.roots && !snapshot.roots.every(function(node){return node.isConnected && snapshot.root.contains(node);})) return false;
    var nodes=scopedImages(snapshot.root,snapshot.roots);
    return nodes.length===snapshot.items.length && snapshot.items.every(function(s,i){
      var n=nodes[i];
      return n===s.node && n.getAttribute('src')===s.src && n.getAttribute('srcset')===s.set &&
        n.getAttribute('sizes')===s.sizes && imageSourceStyle(n,snapshot.root)===s.style;
    });
  }
  function imageSnapshot(root,roots){
    var snapshot=imageSources(root,roots);
    snapshot.items.forEach(function(s){
      var n=s.node; s.width=n.naturalWidth; s.height=n.naturalHeight; s.complete=n.complete; s.context=imageContext(n);
    });
    return snapshot;
  }
  function imagesCurrent(snapshot){
    return !snapshot || (imageSourcesCurrent(snapshot) && snapshot.items.every(function(s){
      var n=s.node;
      return n.complete===s.complete && n.naturalWidth===s.width && n.naturalHeight===s.height && imageContext(n)===s.context;
    }));
  }
  function waitImages(nodes,current,owner,fontsReady){
    return new Promise(function(resolve,reject){
      var done=false, observer=null, fontsDone=!fontsReady;
      var events=['kavi:layout','kavi:rust-request','kavi:web-context','resize'];
      function finish(ok,error){
        if(done) return; done=true;
        if(owner.cancelImages===cancel){ delete owner.cancelImages; }
        nodes.forEach(function(n){ n.removeEventListener('load',check); n.removeEventListener('error',check); });
        events.forEach(function(e){ window.removeEventListener(e,check); });
        document.removeEventListener('visibilitychange',check);
        if(observer) observer.disconnect();
        if(error) reject(error); else resolve(ok);
      }
      function cancel(){ finish(false); }
      function check(){
        if(done) return;
        if(!current()){ finish(false); return; }
        if(fontsDone && nodes.every(function(n){ return n.complete; })){ finish(true); }
      }
      if(owner.cancelImages) owner.cancelImages();
      owner.cancelImages=cancel;
      nodes.forEach(function(n){ n.addEventListener('load',check); n.addEventListener('error',check); });
      events.forEach(function(e){ window.addEventListener(e,check); });
      document.addEventListener('visibilitychange',check);
      observer=new MutationObserver(check);
      observer.observe(document.documentElement,{childList:true,subtree:true,characterData:true,attributes:true});
      if(fontsReady) fontsReady.then(function(){fontsDone=true;check();},function(error){finish(false,error);});
      check();
    });
  }
  // Paged images are measured in supplied hosts by the native owner; only the
  // visible scroll document refits its images on resource changes.
  function imageResourceChanged(){
    if(document.querySelector('.reader.scroll .viewport .page')){ refreshScrollImages(); }
  }
  function imageLoad(e){
    if(imageSource && e.target && imageSource.contains(e.target) && e.target.matches && e.target.matches('img')) imageResourceChanged();
  }
  var imageSource=null, imageChanges=new MutationObserver(imageResourceChanged);
  function observeImages(src){
    if(src===imageSource) return;
    imageChanges.disconnect(); imageSource=src;
    if(src) imageChanges.observe(src,{childList:true,subtree:true,characterData:true,attributes:true,attributeFilter:['src','srcset','sizes','class','style','width','height','colspan','rowspan','align']});
  }
  document.addEventListener('load',imageLoad,true);
  document.addEventListener('error',imageLoad,true);
  function stopImageResources(){
    stopScrollImages();
    P.imageResources=null;
    imageChanges.disconnect(); imageSource=null;
    document.removeEventListener('load',imageLoad,true);
    document.removeEventListener('error',imageLoad,true);
  }
"#
    };
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! trace {
    (listen) => {
        "var kaviImageTrace=function(e){ dioxus.send('image_trace '+JSON.stringify(e.detail)); }; window.addEventListener('kavi:image-trace',kaviImageTrace);\n"
    };
    (stop) => {
        "window.removeEventListener('kavi:image-trace',kaviImageTrace);\n"
    };
    (image_begin) => { "owner.imageTimings={start:performance.now(),exchanges:[]};" };
    (image_ready) => { "owner.imageTimings.ready=performance.now();" };
    (image_fitted) => { "owner.imageTimings.fitted=performance.now();" };
    (exchange_begin) => { "var imageExchangeStarted=performance.now();" };
    (exchange_end) => { "owner.imageTimings.exchanges.push({phase:input.kind==='fit'?input.request.phase:input.kind,start:imageExchangeStarted,end:performance.now()});" };
    (intrinsic_begin) => { "var nativeCount=0,browserCount=0,brokenCount=0;" };
    (intrinsic_item) => { "if(record.header&&record.header[0]===actual[0]&&record.header[1]===actual[1])nativeCount++;else browserCount++;if(!(actual[0]>0&&actual[1]>0))brokenCount++;" };
    (intrinsic_end) => { "window.dispatchEvent(new CustomEvent('kavi:image-trace',{detail:{event:'intrinsic',source:sourceId,occurrences:nodes.length,native:nativeCount,browser:browserCount,broken:brokenCount}}));" };
    (measured) => {
        "window.dispatchEvent(new CustomEvent('kavi:image-trace',{detail:{event:'measured',epoch:P.rustEpoch,column:sz,rows:rows,timings:owner.imageTimings,complete:performance.now(),signature_bytes:signature.length}}));\n"
    };
    (failed) => {
        "window.dispatchEvent(new CustomEvent('kavi:image-trace',{detail:{event:'failed',epoch:P.rustEpoch,message:String(error)}}));\n"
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

#[cfg(feature = "perf_metrics")]
macro_rules! perf {
    (begin) => { "var fitStarted=performance.now();" };
    (end) => { "window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'scroll_images',source:imageSourceId(root),duration_us:(performance.now()-fitStarted)*1000,entries:layoutImages(root).length,accepted:!!owner.done}}));" };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! perf {
    ($part:ident) => {
        ""
    };
}
pub(super) use perf;
