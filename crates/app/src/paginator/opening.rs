//! Opening intent carried by the page host until its spread is applied.

macro_rules! script {
    () => {
        concat!(
            r#"  function openingPending(){ return !!document.querySelector('#kavi-pages[data-kavi-opening]'); }
  // The saved position of a source that has not been revealed yet, captured once
  // per selected source; a fresh book requests page 1. A mode round trip or a
  // relayout of an opened source never replays it.
  function openingIntent(pg,sourceId){
    if(P.openedSource===sourceId){
      pg.removeAttribute('data-kavi-opening');
      return null;
    }
    var raw=pg.getAttribute('data-kavi-restore'), intent=null;
    if(raw){
      try{ intent=JSON.parse(raw); }catch(_){ intent=null; }
    }
    if(!intent || intent.source!==sourceId || !Number.isSafeInteger(intent.page) || intent.page<1){
      intent={page:1};
    }
    P.opening={id:sourceId,request:intent};
    P.target=null; P.origin=null;
"#,
            trace!("opening_queued"),
            r#"    return {page:intent.page,anchor:intent.anchor||null,sig:intent.sig||null};
  }
  function finishOpening(){
    var opening=P.opening, pg=document.getElementById('kavi-pages');
    if(!opening || !pg || hostSource(pg)!==opening.id) return false;
    P.openedSource=opening.id;
    P.opening=null;
    pg.removeAttribute('data-kavi-opening');
"#,
            trace!("opening_revealed"),
            r#"    return true;
  }
"#
        )
    };
}

pub(super) use script;
