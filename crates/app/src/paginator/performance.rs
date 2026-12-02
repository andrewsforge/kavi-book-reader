//! Feature-gated browser timing at the actual navigation/contents boundaries.

#[cfg(feature = "perf_metrics")]
macro_rules! script {
    (navigation) => {
        r#"if(P.stopPerformance)P.stopPerformance();
  var pointerProbe=null,pointerObserver=null;
  function pointerOutcome(){
    var sample=pointerProbe,n=P.native,pg=readerHost();
    if(!sample)return;
    if(window.__kaviPag!==P||!n||n.token!==sample.token||pg!==sample.root){clearPointerProbe();return;}
    if(P.cur===sample.page||!headerMatches())return;
    pointerProbe=null;if(pointerObserver){pointerObserver.disconnect();pointerObserver=null;}
    window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'pointer_turn',source:sample.source,duration_us:(performance.now()-sample.started)*1000,accepted:true}}));
  }
  function clearPointerProbe(){pointerProbe=null;if(pointerObserver){pointerObserver.disconnect();pointerObserver=null;}}
  function pointerInput(event){
    clearPointerProbe();
    var pg=readerHost(),n=P.native,preview=window.__kaviImagePreview;
    if(!pg||P.fixed||!n||!P.isReady()||!event.isPrimary||!pg.contains(event.target)||event.target.closest('a')||preview?.imageAt(event.target))return;
    var edge=event.clientX/innerWidth;if(edge>.2&&edge<.8)return;
    pointerProbe={source:n.token.source,token:n.token,root:pg,page:P.cur,started:performance.now()};
    pointerObserver=new MutationObserver(pointerOutcome);
    pointerObserver.observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['data-kavi-header-ready','data-kavi-left','data-kavi-right','data-kavi-total','data-kavi-source']});
  }
  document.addEventListener('pointerdown',pointerInput,true);
  document.addEventListener('pointercancel',clearPointerProbe,true);
  window.addEventListener('kavi:pages',pointerOutcome);
  window.addEventListener('kavi:rust-request',pointerOutcome);
  P.stopPerformance=function(){clearPointerProbe();document.removeEventListener('pointerdown',pointerInput,true);document.removeEventListener('pointercancel',clearPointerProbe,true);window.removeEventListener('kavi:pages',pointerOutcome);window.removeEventListener('kavi:rust-request',pointerOutcome);};
  window.kaviRecordReaderDom=function(){
    var pg=readerHost(),n=P.native;
    var row={kind:'reader_dom',source:pg?hostSource(pg):null,duration_us:0,columns:pg?pg.children.length:0,prepared:n?n.pages.size:0,hosts:document.querySelectorAll('div[style*="-20000px"]').length,full_source:!!document.getElementById('kavi-source')};
    window.dispatchEvent(new CustomEvent('kavi:performance',{detail:row}));return row;
  };
  window.kaviRecordMeasurement=function(source,phase,command,started,accepted){
    try{
      var inputs=(command.batch&&command.batch.inputs)||(command.request&&command.request.hosts)||[];
      var duration=(performance.now()-started)*1000,bytes=new TextEncoder().encode(JSON.stringify(command)).length;
      window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'measurement',source:source,phase:phase,entries:inputs.length,bytes:bytes,duration_us:duration,accepted:accepted}}));
    }catch(error){
      try{window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'diagnostic_error',duration_us:0}}));}catch(ignored){}
    }
  };
  var navigate=window.kaviGoto;
  window.kaviGoto=function(href){
    var pg=readerHost(), root=document.querySelector('.reader.scroll .viewport .page');
    var source=pg ? hostSource(pg) : (root && root.firstChild ? root.firstChild.nodeValue.replace('kavi-source:','') : null);
    var started=performance.now();
    return Promise.resolve(navigate(href)).then(function(ok){
      window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{source:source,kind:'navigation',duration_us:(performance.now()-started)*1000,accepted:!!ok}}));
      return ok;
    });
  };
"#
    };
}

#[cfg(not(feature = "perf_metrics"))]
macro_rules! script {
    ($part:ident) => {
        ""
    };
}

pub(super) use script;

#[cfg(feature = "perf_metrics")]
macro_rules! measurement {
    (begin) => {
        "var measurementStarted=performance.now();"
    };
    ($phase:literal, $accepted:literal) => {
        concat!(
            "window.kaviRecordMeasurement(token.source,'",
            $phase,
            "',command,measurementStarted,",
            $accepted,
            ");"
        )
    };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! measurement {
    ($($part:tt)*) => {
        ""
    };
}
pub(crate) use measurement;
