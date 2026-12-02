//! One owned preview, its image rectangles and animation completion.

macro_rules! script {
    () => {
        concat!(r#"  var active=null, sequence=0, suppressClick=false;
  var sheet=document.createElement('style'); sheet.textContent=labels.css; document.head.appendChild(sheet);
  function viewport(){
    var v=window.visualViewport;
    return {left:v?v.offsetLeft:0,top:v?v.offsetTop:0,width:v?v.width:innerWidth,height:v?v.height:innerHeight};
  }
  function bodyImage(target){
    var img=target && target.closest && target.closest('img');
    if(!img || !img.isConnected || img.closest('.notes,.kavi-foot')) return null;
    var scroll=document.querySelector('.reader.scroll .viewport > .page');
    if(scroll && img.closest('.page')===scroll) return img;
    var pages=document.getElementById('kavi-pages'), col=img.closest('.kavi-col'), content=img.closest('.kavi-content');
    return pages && pages.getAttribute('data-kavi-content')!=='fixed' && col && col.parentElement===pages &&
      content && content.parentElement===col ? img : null;
  }
  function paintedRect(img){
    var r=img.getBoundingClientRect(), cs=getComputedStyle(img);
    var left=r.left+(parseFloat(cs.borderLeftWidth)||0)+(parseFloat(cs.paddingLeft)||0);
    var top=r.top+(parseFloat(cs.borderTopWidth)||0)+(parseFloat(cs.paddingTop)||0);
    var width=r.width-(left-r.left)-(parseFloat(cs.borderRightWidth)||0)-(parseFloat(cs.paddingRight)||0);
    var height=r.height-(top-r.top)-(parseFloat(cs.borderBottomWidth)||0)-(parseFloat(cs.paddingBottom)||0);
    if(!(width>0 && height>0 && img.naturalWidth>0 && img.naturalHeight>0)) return null;
    var scale=Math.min(width/img.naturalWidth,height/img.naturalHeight);
    if(cs.objectFit==='scale-down') scale=Math.min(1,scale);
    var w=img.naturalWidth*scale,h=img.naturalHeight*scale;
    var position=cs.objectPosition.split(' ');
    function offset(value,space){ var n=parseFloat(value); return Number.isFinite(n) ? (value.includes('%') ? space*n/100 : n) : space/2; }
    return {left:left+offset(position[0],width-w),top:top+offset(position[1]||position[0],height-h),width:w,height:h};
  }
  function visibleRect(img,r,whole){
    if(!r) return false;
    var v=viewport(),left=Math.max(r.left,v.left),top=Math.max(r.top,v.top);
    var right=Math.min(r.left+r.width,v.left+v.width),bottom=Math.min(r.top+r.height,v.top+v.height);
    for(var n=img.parentElement;n && n!==document.body;n=n.parentElement){
      var cs=getComputedStyle(n),box=n.getBoundingClientRect();
      if(['hidden','clip','auto','scroll'].includes(cs.overflowX)){ left=Math.max(left,box.left); right=Math.min(right,box.right); }
      if(['hidden','clip','auto','scroll'].includes(cs.overflowY)){ top=Math.max(top,box.top); bottom=Math.min(bottom,box.bottom); }
    }
    return right>left && bottom>top && (!whole || (right-left>=r.width-.5 && bottom-top>=r.height-.5));
  }
  function resourceIdentity(root,url){
    var value=root&&root.id==='kavi-pages'?'kavi-source:'+root.getAttribute('data-kavi-source'):root&&root.firstChild&&root.firstChild.nodeValue;
    var source=/^kavi-source:([1-9][0-9]*)$/.exec(value||'');
    if(!source) return null;
    try{
      var resolved=new URL(url,document.baseURI), match=/^\/kavi-image\/([1-9][0-9]*)\/(0|[1-9][0-9]*)$/.exec(resolved.pathname);
      return resolved.origin===location.origin && resolved.protocol===location.protocol && resolved.host===location.host && !resolved.search && !resolved.hash && match && match[1]===source[1] ? match[1]+'/'+match[2] : null;
    }catch(error){ return null; }
  }
  function current(s){
    var root=s.paged ? document.getElementById('kavi-pages') : document.querySelector('.reader.scroll .viewport > .page');
    var p=window.__kaviPag;
    return active===s && bodyImage(s.node)===s.node && root===s.root && (s.paged || root.firstChild===s.head) &&
      resourceIdentity(root,s.node.currentSrc||s.node.src)===s.resource &&
      (s.node.currentSrc||s.node.src)===s.url && s.node.getAttribute('src')===s.src &&
      s.node.getAttribute('srcset')===s.srcset && s.node.getAttribute('sizes')===s.sizes &&
      (!s.paged || (p===s.pag && p.rustEpoch===s.epoch && !p.rustWaiting && !p.layoutSettling));
  }
  function place(node,r){
    node.style.left=r.left+'px'; node.style.top=r.top+'px';
    node.style.width=r.width+'px'; node.style.height=r.height+'px';
  }
  function destination(s){
    var r=s.stage.getBoundingClientRect(), width=s.picture.naturalWidth,height=s.picture.naturalHeight;
    var scale=Math.min(1,r.width/width,r.height/height);
    return {left:r.left+(r.width-width*scale)/2,top:r.top+(r.height-height*scale)/2,
      width:width*scale,height:height*scale};
  }
  function finish(s){
    if(active!==s) return;
    active=null;
    if(contact || s.pointers.size) suppressClick=true;
    contact=null;clearPointers(s);
    s.observer.disconnect(); s.resize.disconnect();
    s.node.removeEventListener('load',s.changed);s.node.removeEventListener('error',s.changed);
    document.removeEventListener('scroll',s.changed,true);
    if(s.animation){ var animation=s.animation; s.animation=null; animation.cancel(); }
    s.panel.remove(); s.picture.removeAttribute('src'); s.resource=null; s.url=null;
    if(s.focus && s.focus.isConnected) s.focus.focus({preventScroll:true});
"#, trace!("finished"), r#"  }
  function animate(s,from,to,closing){
    if(s.animation){ var previous=s.animation; s.animation=null; previous.cancel(); }
    s.picture.style.transform=to;
    s.phase=closing?'closing':'opening'; s.panel.dataset.phase=s.phase;
    if(matchMedia('(prefers-reduced-motion: reduce)').matches){
      if(closing) finish(s); else {s.phase='open';s.panel.dataset.phase='open';rebasePointers(s);s.button.focus({preventScroll:true});}
      return;
    }
    var animation=s.picture.animate([{transform:from},{transform:to}],{duration:220,easing:'cubic-bezier(.2,.7,.2,1)',fill:'both'});
    s.animation=animation;
    animation.finished.then(function(){
      if(active!==s || s.animation!==animation) return;
      s.animation=null; animation.cancel();
      if(closing) finish(s); else {s.phase='open';s.panel.dataset.phase='open';rebasePointers(s);s.button.focus({preventScroll:true});}
    },function(){});
  }
  function close(){
    var s=active; if(!s) return;
    if(s.phase==='closing'){ finish(s); return; }
    var to=current(s) ? paintedRect(s.node) : null;
    if(!s.ready || !visibleRect(s.node,to,true)){ finish(s); return; }
    s.returnRect=to;
    animate(s,getComputedStyle(s.picture).transform,rectTransform(to,s.base),true);
  }
  function update(s){
    if(!current(s) || document.visibilityState!=='visible'){ finish(s); return; }
    if(s.phase==='closing'){
      var to=paintedRect(s.node),target=s.returnRect;
      if(!visibleRect(s.node,to,true) || ['left','top','width','height'].some(function(k){return to[k]!==target[k];})){
        finish(s);return;
      }
    }
    var v=viewport(),key=JSON.stringify(v);
    if(!(v.width>0 && v.height>0)){ finish(s); return; }
    bookBackdrop(s);
    var stage=s.stage.getBoundingClientRect(),stageKey=JSON.stringify([stage.left,stage.top,stage.width,stage.height]);
    if(s.viewport!==key || s.stageBox!==stageKey){
      var previousViewport=JSON.parse(s.viewport);
      if(s.viewport!==key) place(s.panel,v);
      s.viewport=key;stage=s.stage.getBoundingClientRect();
      s.stageBox=JSON.stringify([stage.left,stage.top,stage.width,stage.height]);
      if(s.ready){
        if(s.phase==='closing'){ finish(s); return; }
        var to=destination(s);
        if(!(to.width>0 && to.height>0)){finish(s);return;}
        var from=visualInBase(s,to),opening=s.phase==='opening';
        setViewBase(s,to,previousViewport,v);
        if(opening) animate(s,from,viewTransform(s),false);
        else rebasePointers(s);
      }
    }
  }
  function open(img){
    if(!img || active || bodyImage(img)!==img ||
      blocked()) return false;
    var warm=document.getElementById('kavi-warm');
    if(warm && warm.style.display==='flex') return false;
    var paged=!!img.closest('#kavi-pages'), pag=window.__kaviPag;
    if(document.visibilityState!=='visible' || (paged && (!pag || pag.rustWaiting || pag.layoutSettling))) return false;
    var from=paintedRect(img), box=img.getBoundingClientRect();
    if(!visibleRect(img,from||box,false)) return false;
    var root=paged ? document.getElementById('kavi-pages') : img.closest('.page');
    var resource=resourceIdentity(root,img.currentSrc||img.src);
    if(!resource) return false;
    var s={resource:resource,id:++sequence,node:img,root:root,head:root.firstChild,paged:paged,pag:pag,
      kind:paged?'paged':'scroll',view:{zoom:1,angle:0,x:0,y:0},base:null,pointers:new Map(),gesture:null,sequence:null,
      epoch:pag && pag.rustEpoch,url:img.currentSrc||img.src,src:img.getAttribute('src'),
      srcset:img.getAttribute('srcset'),sizes:img.getAttribute('sizes'),focus:document.activeElement,phase:'loading',ready:false};
    s.panel=document.createElement('div');s.panel.className='image-preview';s.panel.dataset.phase=s.phase;
    s.panel.setAttribute('role','dialog');s.panel.setAttribute('aria-modal','true');s.panel.setAttribute('aria-label',labels.title);
    var toolbar=document.createElement('div');toolbar.className='image-preview-toolbar';s.toolbar=toolbar;
    s.button=document.createElement('button');s.button.className='image-preview-close';s.button.type='button';
    s.button.textContent=String.fromCharCode(215);s.button.title=labels.close;s.button.setAttribute('aria-label',labels.close);
    s.button.onclick=function(event){event.stopPropagation();if(active===s)close()};
    toolbar.appendChild(s.button);s.panel.appendChild(toolbar);
    s.stage=document.createElement('div');s.stage.className='image-preview-stage';s.panel.appendChild(s.stage);
    s.picture=document.createElement('img');s.picture.className='image-preview-picture';s.picture.alt='';s.picture.style.visibility='hidden';
    s.stage.appendChild(s.picture);
    bookBackdrop(s);createBackdrops(s);
    s.observer=new MutationObserver(function(records){
      if(records.some(function(record){return !s.panel.contains(record.target)})) update(s);
    });
    s.resize=new ResizeObserver(function(){update(s)});
    s.changed=function(){update(s)};
    s.node.addEventListener('load',s.changed);s.node.addEventListener('error',s.changed);
    document.addEventListener('scroll',s.changed,true);
    active=s;suppressClick=true;
    place(s.panel,viewport());s.viewport=JSON.stringify(viewport());document.body.appendChild(s.panel);
    s.button.focus({preventScroll:true});
    s.observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['src','srcset','sizes','class','style']});
    s.resize.observe(s.node);s.resize.observe(document.documentElement);s.resize.observe(s.stage);
    s.picture.src=s.url;
"#, trace!("opened"), r#"    s.picture.decode().then(function(){
      if(!current(s)){if(active===s)finish(s);return;}
      var stage=s.stage.getBoundingClientRect();s.stageBox=JSON.stringify([stage.left,stage.top,stage.width,stage.height]);
      var to=destination(s);
      if(!(to.width>0 && to.height>0)){finish(s);return;}
      analyzeBackdrop(s);
      s.ready=true;s.picture.style.visibility='visible';
      setViewBase(s,to,viewport(),viewport());
      animate(s,rectTransform(from||to,to),viewTransform(s),false);
    },function(){
      if(!current(s)){if(active===s)finish(s);return;}
      s.phase='error';s.panel.dataset.phase='error';
      var message=document.createElement('p');message.className='image-preview-error';message.textContent=labels.error;
      message.setAttribute('role','status');s.stage.appendChild(message);s.button.focus({preventScroll:true});
    });
    return true;
  }
  function updateLabels(next){
    Object.assign(labels,next);
    if(!active) return;
    active.panel.setAttribute('aria-label',labels.title);
    active.button.title=labels.close; active.button.setAttribute('aria-label',labels.close);
    backdropLabels(active);
    var message=active.panel.querySelector('.image-preview-error');
    if(message) message.textContent=labels.error;
  }
  window.__kaviImagePreview={open:open,imageAt:bodyImage,isOpen:function(){return !!active;},suppressClick:function(){suppressClick=true;},cancelPending:cancelHold,dispose:dispose,updateLabels:updateLabels};
  listen(window,'resize',function(){if(active)update(active)});
  if(window.visualViewport){
    listen(window.visualViewport,'resize',function(){cancelHold('resize');if(active)update(active)});
    listen(window.visualViewport,'scroll',function(){cancelHold('scroll');if(active)update(active)});
  }
  listen(document,'visibilitychange',function(){if(active && document.visibilityState!=='visible')finish(active)});
"#)
    };
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! trace {
    (channel) => { "var previewChannel=dioxus;\n" };
    ($event:literal) => {
        concat!("try{previewChannel.send(JSON.stringify({event:'",$event,"',owner:s.id,kind:s.kind,phase:s.phase,view:s.view,backdrop:s.backdropMode,automatic:s.autoBackdrop,sample:s.sample,page:window.__kaviPag&&window.__kaviPag.cur}));}catch(_){}\n")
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
