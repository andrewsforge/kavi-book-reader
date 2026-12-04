//! Search display surfaces; source matching and placement belong to Rust.
macro_rules! script {
    () => {
        r"
  function searchColumns(){
    var pg=document.getElementById('kavi-pages');if(!pg)return [];
    return Array.from(pg.children).map(function(col,index){return {col:col,page:P.cur+index,ready:col.kaviPage||null};}).filter(function(item){return !!item.ready;});
  }
  window.kaviBookSearchLayout=function(root){
    var paged=root===document.getElementById('kavi-pages'),n=P.native,lookup=window.kaviSourceLookup;
    if(!root||(paged&&(window.__kaviPag!==P||P.fixed)))return null;
    return {paged:paged,ready:!paged||(P.isReady()&&!!n),mapped:!!lookup&&(!paged||(P.isReady()&&!!n&&n.done&&lookup.source===n.token.source)),
      signature:paged?(n&&n.done?(n.sig||'native')+':'+n.token.request+':'+n.token.epoch:null):'scroll',
      lookup:lookup,cur:P.cur,two:P.two,columns:searchColumns,
      go:function(page,epoch){if(window.__kaviActiveModal?.blocked||(window.__kaviActiveModal?.epoch||0)!==epoch||window.__kaviPag!==P||!P.native)return Promise.resolve(false);return presentPage(page);}};
  };
"
    };
}
pub(super) use script;
