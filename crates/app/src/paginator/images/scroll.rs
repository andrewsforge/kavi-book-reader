//! Event-owned image fitting for the visible scroll document.

macro_rules! script {
    () => {
        concat!(r#"  var scrollFontRevision=0;
  function scrollImageShape(root){
    if(!root || !root.isConnected || !root.getClientRects().length || !layoutForeground || document.visibilityState!=='visible') return null;
    var cs=getComputedStyle(root), viewport=window.visualViewport;
    var size={w:contentWidth(root),h:(viewport ? viewport.height : window.innerHeight)-imagePixels(cs,['paddingTop','paddingBottom'])};
    if(!(size.w>0 && size.h>0)) return null;
    var shape=[size,cs.fontFamily,cs.fontSize,cs.lineHeight,scrollFontRevision];
    ['--font-heading','--font-note','--font-verse','--scale-heading','--scale-note','--scale-verse','--note-line-height'].forEach(function(name){ shape.push(cs.getPropertyValue(name)); });
    return {size:size,key:JSON.stringify(shape)};
  }
  P.awaitScrollImages=async function(root,current){
    while(current()){
      if(!scrollImageShape(root)){
        await new Promise(function(resolve){
          var events=['resize','pageshow','kavi:layout','kavi:web-context','kavi:rust-request','kavi:window-state','kavi:scroll-restore'];
          var observer=new MutationObserver(check);
          function check(){
            if(current() && !scrollImageShape(root)) return;
            observer.disconnect();
            events.forEach(function(event){ window.removeEventListener(event,check); });
            document.removeEventListener('visibilitychange',check);
            resolve();
          }
          observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true});
          events.forEach(function(event){ window.addEventListener(event,check); });
          document.addEventListener('visibilitychange',check);
          check();
        });
        continue;
      }
      if(await window.__kaviPag.fitScrollImages(root)) return current();
    }
    return false;
  };
  P.fitScrollImages=function(root){
    var shape=scrollImageShape(root), old=P.scrollImageJob;
    if(!shape) return Promise.resolve(false);
    if(old && !old.cancelled && old.scrollRoot===root && old.head===root.firstChild && old.shape===shape.key && (old.images ? imagesCurrent(old.images) : imageSourcesCurrent(old.imageSources))) return old.promise;
    if(old){ old.cancelled=true; if(old.cancelImages) old.cancelImages(); }
    var same=old && old.scrollRoot===root && old.head===root.firstChild;
    var styles=same ? old.imageStyles : new WeakMap();
    layoutImages(root).forEach(function(node){
      if(!styles.has(node) || (old && old.appliedStyles && old.appliedStyles.has(node) && old.appliedStyles.get(node)!==node.getAttribute('style'))){
        styles.set(node,node.getAttribute('style'));
      }
    });
    var owner={scrollRoot:root,head:root.firstChild,scrollSize:shape.size,shape:shape.key,imageStyles:styles,appliedStyles:new WeakMap()};
    P.scrollImageJob=owner;
    function current(){
      var live=document.querySelector('.reader.scroll .viewport .page'), now=scrollImageShape(root);
      return window.__kaviPag===P && !P.fixed && P.scrollImageJob===owner && !owner.cancelled && live===root &&
        root.firstChild===owner.head && now && now.key===owner.shape && (owner.images ? imagesCurrent(owner.images) : imageSourcesCurrent(owner.imageSources));
    }
    owner.promise=(async function(){
"#, $crate::paginator::images::perf!(begin), r#"
      try {
        if(document.fonts && document.fonts.ready) await document.fonts.ready;
        if(!current() || await measureImages(owner,current)===null){ owner.cancelled=true; return false; }
        if(!current()){ owner.cancelled=true; return false; }
        layoutImages(root).forEach(function(node){
          var fit=owner.imageFits.get(node);
          if(fit) imageSize(node,fit.width,fit.height);
          owner.appliedStyles.set(node,node.getAttribute('style'));
        });
        owner.imageSources=imageSources(root);
        owner.images=imageSnapshot(root);
        owner.done=true;
        window.__kaviScrollProgress?.();
"#, $crate::paginator::images::perf!(end), r#"
        return true;
      } catch(error){
        if(!current()){ owner.cancelled=true; return false; }
        owner.images=imageSnapshot(root); owner.done=false; owner.error=String(error);
        throw error;
      }
    })();
    return owner.promise;
  };
  function refreshScrollImages(){
    var root=document.querySelector('.reader.scroll .viewport .page');
    if(!root){
      if(P.scrollImageJob){ P.scrollImageJob.cancelled=true; if(P.scrollImageJob.cancelImages) P.scrollImageJob.cancelImages(); }
      P.scrollImageJob=null;
      return;
    }
    observeImages(root);
    P.fitScrollImages(root).catch(function(){ /* The explicit restore caller observes the stored failure. */ });
  }
  function imageFontsChanged(){ scrollFontRevision++; refreshScrollImages(); }
  if(document.fonts) document.fonts.addEventListener('loadingdone',imageFontsChanged);
  if(window.visualViewport) window.visualViewport.addEventListener('resize',refreshScrollImages);
  function stopScrollImages(){
    if(document.fonts) document.fonts.removeEventListener('loadingdone',imageFontsChanged);
    if(window.visualViewport) window.visualViewport.removeEventListener('resize',refreshScrollImages);
    if(P.scrollImageJob){ P.scrollImageJob.cancelled=true; if(P.scrollImageJob.cancelImages) P.scrollImageJob.cancelImages(); }
  }
"#)
    };
}

pub(in crate::paginator) use script;
