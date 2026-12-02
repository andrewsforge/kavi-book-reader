//! Session-local library scroll positions, owned by the mounted view.

use dioxus::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// Allocate one mount owner and release its listeners on unmount.
pub(super) fn use_owner() -> u64 {
    let owner = use_hook(|| NEXT_OWNER.fetch_add(1, Ordering::Relaxed));
    use_drop(move || {
        document::eval(&format!("window.__kaviLibraryPosition?.detach({owner});"));
    });
    owner
}

/// Restore the current root/mode/folder after the actual library node is mounted.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn mount(owner: u64) {
    document::eval(&format!(
        "{SCRIPT}\nwindow.__kaviLibraryPosition.attach({owner});"
    ));
}

const SCRIPT: &str = r"
(function(){
  if(window.__kaviLibraryPosition)return;
  const positions=new Map(),selectors='.lib-shelves,.lib-authors,.lib-folders,.lib-letters,.lib-browse';
  let active=null;
  function detach(owner){
    if(!active||active.owner!==owner)return;
    active.stop();active=null;
  }
  window.__kaviLibraryPosition={detach,attach(owner){
    const root=document.querySelector('.library');
    if(!root||root.dataset.libraryOwner!==String(owner))return;
    if(active)detach(active.owner);
    let key=null,restoring=false;
    const browser=root.querySelector('.calibre-browser');
    const nodes=()=>browser?[browser]:Array.from(root.querySelectorAll(selectors));
    function save(){
      if(restoring||!key||!root.isConnected)return;
      positions.set(key,nodes().map(n=>[n.scrollLeft,n.scrollTop]));
    }
    function restore(){
      if(!root.isConnected)return;
      const next=root.dataset.libraryPosition;
      if(next!==key){
        const typing=browser&&key&&document.activeElement?.id==='calibre-metadata-search'&&
          next.slice(0,next.lastIndexOf(':'))===key.slice(0,key.lastIndexOf(':'));
        key=next;restoring=!typing;
        if(typing)save();
      }
      if(!restoring)return;
      if(root.querySelector('.lib-loading'))return;
      if(browser&&root.querySelector('[aria-busy=true],[data-library-unavailable=true],[data-read-access=pending],[data-read-access=error]'))return;
      const saved=positions.get(key)||[];let pending=false;
      nodes().forEach((node,index)=>{
        const xy=saved[index]||[0,0],maxX=node.scrollWidth-node.clientWidth,maxY=node.scrollHeight-node.clientHeight;
        if(root.dataset.libraryScanning==='true'&&(xy[0]>maxX||xy[1]>maxY)){pending=true;return;}
        node.scrollTo({left:xy[0],top:xy[1],behavior:'instant'});
      });
      restoring=pending;
    }
    function interact(event){
      if(browser&&restoring&&event?.target?.closest('[data-read-access=error] button,[data-library-unavailable=true] button'))return;
      restoring=false;save();
    }
    root.addEventListener('scroll',save,true);
    root.addEventListener('pointerdown',interact,true);root.addEventListener('click',save,true);
    const changes=new MutationObserver(restore);
    changes.observe(root,{childList:true,subtree:true,attributes:true,attributeFilter:['data-library-position','data-library-scanning','aria-busy','data-library-unavailable','data-read-access']});
    const resize=new ResizeObserver(restore);resize.observe(root);
    active={owner,stop(){changes.disconnect();resize.disconnect();root.removeEventListener('scroll',save,true);root.removeEventListener('pointerdown',interact,true);root.removeEventListener('click',save,true);}};
    restore();
  }};
})();
";
