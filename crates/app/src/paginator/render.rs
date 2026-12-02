//! Ready-page columns, the mounted current spread, fit telemetry and the warming overlay.

macro_rules! script {
    (content) => {
        r#"  function size(){
    // clientHeight includes the container's vertical padding — subtract it,
    // otherwise the column is taller than the available area and the footnote bottom is clipped by the edge.
    var cs=getComputedStyle(pagesEl), pt=parseFloat(cs.paddingTop)||0, pb=parseFloat(cs.paddingBottom)||0;
    var pl=parseFloat(cs.paddingLeft)||0, pr=parseFloat(cs.paddingRight)||0, gap=parseFloat(cs.columnGap||cs.gap)||0;
    var cols = P.two?2:1;
    var availW = pagesEl.clientWidth - pl - pr - (cols-1)*gap; // width for the columns, accounting for padding and gutter
    return { w: Math.floor(availW/cols), h: pagesEl.clientHeight - pt - pb };
  }
  // A Rust-composed ready page: the WebView applies the supplied body and
  // footer fragments; it selects no boundary and clones no source.
  function readyColumn(page, sz){
    var col=document.createElement('div'); col.className='kavi-col';
    col.style.width=sz.w+'px'; col.style.height=sz.h+'px';
    var content=document.createElement('div'); content.className='kavi-content page'; content.innerHTML=page.content;
    var foot=document.createElement('div'); foot.className='kavi-foot'; foot.innerHTML=page.foot;
    col.appendChild(content); col.appendChild(foot);
    col.kaviPage=page;
    return col;
  }
  // A mounted selected table part must not render taller than Rust charged it.
  function verifyReadyTables(col){
    col.querySelectorAll('table[data-kavi-table-height]').forEach(function(table){
      var expected=Number(table.getAttribute('data-kavi-table-height'));
      if(!(table.getBoundingClientRect().height<=expected+0.0625)) throw new Error('Native table fragment height is smaller than its rendered content');
    });
  }
  // A prepared page keeps one parsed column; a mounted one is copied.
  function columnOf(page, sz){
    if(!page.col){ page.col=readyColumn(page,sz); }
    if(!page.col.isConnected){ return page.col; }
    var copy=page.col.cloneNode(true); copy.kaviPage=page;
    return copy;
  }
  P.readyColumn=readyColumn; P.verifyReadyTables=verifyReadyTables;
"#
    };
    (spread) => {
        r#"  // Mount the current spread from the prepared window: one or two direct
  // .kavi-col children, the missing right page of the last spread as an empty column.
  function renderVisible(retainRelayoutOrigin){
    var n=P.native;
    if(!n || !pagesEl || P.rustWaiting){ return false; }
    var cols=P.columnCount(), sz=size(), columns=[];
    for(var c=0;c<cols;c++){
      var page=n.pages.get(P.cur+c);
      if(page){ columns.push(columnOf(page,sz)); continue; }
      if(c===0 || !beyondEnd(P.cur+c)){ return false; }
      var empty=document.createElement('div'); empty.className='kavi-col'; empty.style.width=sz.w+'px'; empty.style.height=sz.h+'px';
      columns.push(empty);
    }
    pagesEl.replaceChildren.apply(pagesEl,columns);
    columns.forEach(verifyReadyTables);
    P.shown=P.cur;
    var start=null;
    for(var i=P.cur;i>=0 && start==null;i--){ start=n.starts[i] || null; }
    // Initial relayout preserves the requested address, not the newly rounded
    // spread start: repeated viewport changes must not walk backwards. Explicit
    // navigation uses its new start (renderVisible without this flag / seq > 0).
    var origin=retainRelayoutOrigin && n.token.target ? n.token.target : start;
    P.origin=origin ? {source:n.token.source,address:origin} : null;
    measureSliceFit();
    return true;
  }
"#
    };
    (fit) => {
        r#"  // Slice-quality telemetry: how far the actual column layout diverged
  // from the Rust boundaries. over>0 — content taller than the column (lines clipped by overflow,
  // the reader LOSES them), slack>0 — underfill (empty space at the bottom of the page). Values in px,
  // max across the columns of the spread; sent to the header channel → trace log of the debug build.
  function measureSliceFit(){
    var over=0, slack=0;
    for(var k=0;k<pagesEl.children.length;k++){
      var col=pagesEl.children[k]; if(!col.children.length) continue; // empty placeholder column
      var content=col.children[0], foot=col.children[1];
      var avail=col.clientHeight - (foot && foot.children.length ? foot.offsetHeight : 0);
      var d=content.scrollHeight - avail;
      if(d>over) over=d;
      // Underfill only on full pages: a short last page is legitimate.
      if(!beyondEnd(P.cur+k+1) && -d>slack) slack=-d;
    }
    window.__sliceFit={over:Math.round(over), slack:Math.round(slack)};
  }
"#
    };
    (warming) => {
        concat!(r#"  // Opening/relayout spinner in the webview's own DOM: shown by the same JS that
  // owns the page host and hidden only by an actual outcome: the intended spread
  // is applied (signalReady), the host is left (kaviLeaveReader/recover) or the
  // owner reports failure (kaviLayoutFailed shows the error/Retry surface).
  function showWarmOverlay(){
"#, lifecycle_observe!("cover_on"), r#"
    var o=document.getElementById('kavi-warm');
    if(!o)return;
    if(!o.querySelector('.kavi-warm-spin')){ o.innerHTML='<div class="kavi-warm-spin"></div>'; }
    o.dataset.visible='true';
    window.dispatchEvent(new Event('kavi:cover'));
  }
  function hideWarmOverlay(){
"#, lifecycle_observe!("cover_off"), r#"
    var o=document.getElementById('kavi-warm'); if(o){ delete o.dataset.visible; }
    window.dispatchEvent(new Event('kavi:cover'));
  }
  // The reader has settled on the intended page -> drop the warming overlay.
  function signalReady(){
    if(openingPending()) return;
    P.cold=false; hideWarmOverlay();
  }
"#)
    };
}

pub(super) use script;
