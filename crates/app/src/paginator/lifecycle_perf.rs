//! Event-driven release observations; declarations and calls compile out together.

#[cfg(feature = "perf_metrics")]
macro_rules! observe {
    (install) => { r"
  var lifecycleVisibleAt=0;
  function observeLifecycle(phase){
    var pg=readerHost(),before=P.rustIdentity&&P.rustIdentity.shape,old=[],now=[],changed=[];
    try{old=before?JSON.parse(before):[];now=pg?JSON.parse(rustLayoutShape(pg,P.px,P.two)):[];}catch(error){}
    for(var i=0;i<Math.max(old.length,now.length);i++)if(old[i]!==now[i])changed.push(i);
    if(phase==='visible')lifecycleVisibleAt=performance.now();
    var duration=(phase==='kept'||phase==='cover_off')&&lifecycleVisibleAt?(performance.now()-lifecycleVisibleAt)*1000:0;
    if(duration)lifecycleVisibleAt=0;
    window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{kind:'reader_lifecycle',phase:phase,duration_us:duration,
      document:performance.timeOrigin,source:hostSource(pg),epoch:P.rustEpoch,generation:window.__kaviRustRequest||null,
      visible:document.visibilityState==='visible',focused:document.hasFocus(),foreground:!!layoutForeground,cold:!!P.cold,waiting:!!P.rustWaiting,
      settling:!!P.layoutSettling,has_native:!!P.native,has_ticket:!!P.rustTicket,shown:P.shown==null?null:P.shown,
      reader_page:P.cur||0,viewport:[innerWidth,innerHeight],host:pg?[pg.clientWidth,pg.clientHeight]:[0,0],
      previous_host:old.length>1?[old[0],old[1]]:[0,0],changed:changed}}));
  }
" };
    ($phase:literal) => { concat!("observeLifecycle('", $phase, "');\n") };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! observe {
    ($($phase:tt)*) => {
        ""
    };
}
pub(super) use observe;
