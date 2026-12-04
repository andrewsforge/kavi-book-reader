//! Search-session ownership and composition of the `WebView` implementation.

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! trace_event {
    ($event:literal, $data:literal) => {
        concat!("trace(s,", $event, ",", $data, ");")
    };
}
#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
macro_rules! trace_event {
    ($event:literal, $data:literal) => {
        ""
    };
}

#[cfg(feature = "perf_metrics")]
macro_rules! perf_event {
    (start) => { "const started=performance.now();" };
    (end) => { "window.dispatchEvent(new CustomEvent('kavi:performance',{detail:{source:s.nativeSource||s.model.lookup?.source,kind:'search',duration_us:(performance.now()-started)*1000,entries:s.hits.length,accepted:current(s)&&s.phase==='results'}}));" };
}
#[cfg(not(feature = "perf_metrics"))]
macro_rules! perf_event {
    ($part:ident) => {
        ""
    };
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
const DEBUG: &str = r"
function trace(s,event,data){
  const message=JSON.stringify(Object.assign({event,source:s.source,revision:s.revision},data));
  console.debug('[Book search]',message);
  if(s.channel)try{s.channel.send(message);}catch(error){console.debug('[Book search] trace channel closed',String(error));}
}
api.inspect=()=>active?{source:active.source,phase:active.phase,query:active.query,whole:active.whole,
  count:active.hits.length,status:active.status,origin:active.origin,selected:active.selected?.id,
  current:active.selected?{key:hitKey(active,active.selected),start:active.selected.start,end:active.selected.end}:null,
  sample:active.hits.slice(0,24).map(h=>({id:h.id,key:hitKey(active,h)}))}:null;
";
#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
const DEBUG: &str = "";

const SESSION: &str = concat!(
    r"
let active=null;
const api={open,close,sequence:0};window.__kaviBookSearch=api;
function sourceRoot(){return document.querySelector('.reader.paged #kavi-pages[data-kavi-source]')||document.querySelector('.reader.scroll .viewport .page');}
function sourceKey(root){return root?.id==='kavi-pages'?'kavi-source:'+root.getAttribute('data-kavi-source'):root?.firstChild?.nodeValue;}
function current(s){return active===s&&!s.closed&&s.root===sourceRoot()&&sourceKey(s.root)===s.source&&(s.model.paged||s.root.firstChild===s.head)&&(!s.nativeControl||window.kaviSearchControl===s.nativeControl)&&s.reader.isConnected&&!s.reader.classList.contains('welcome-screen');}
function modelNow(s){return current(s)&&window.kaviBookSearchLayout?window.kaviBookSearchLayout(s.root,s.model):null;}
function yieldWork(s){return new Promise(resolve=>{
  if(!current(s)){resolve(false);return;}
  const frame=requestAnimationFrame(()=>{s.frames.delete(frame);resolve(current(s));});s.frames.set(frame,resolve);
});}
function waitFor(s,predicate,immediate=true){return new Promise(resolve=>{
  function check(){if(!current(s)){s.waiters.delete(check);resolve(false);}else if(predicate()){s.waiters.delete(check);resolve(true);}}
  s.waiters.add(check);if(immediate)check();
});}
function open(labels,channel){
  close('replaced');
  const root=sourceRoot(),reader=root?.closest('.reader'),model=root&&window.kaviBookSearchLayout?.(root);
  if(!root||!reader||reader.classList.contains('welcome-screen')||!model?.ready){if(channel)channel.send('');return;}
  const s={root,reader,head:root.firstChild,source:sourceKey(root),labels,channel,model,
    phase:'entry',revision:0,query:'',whole:false,hits:[],nativeSource:model.lookup?.source,nativeControl:window.kaviSearchControl,searchSession:String(++api.sequence),
    frames:new Map(),waiters:new Set(),rects:[],selected:null,busy:false,closed:false};
  active=s;
  try{
    panel(s);installInput(s);
    s.onEvent=()=>{
      if(!current(s)){close('source');return;}
      for(const waiter of Array.from(s.waiters))waiter();
      if(!s.moving)requestRefresh(s);
    };
    s.observer=new MutationObserver(records=>{
      if(!current(s)){close('source');return;}
      for(const waiter of Array.from(s.waiters))waiter();
      if(!s.model.paged&&records.some(r=>s.root.contains(r.target))){
        if(records.some(r=>r.type==='childList'&&s.root.contains(r.target)))s.domChanged=true;
        requestRefresh(s);
      }
    });
    s.observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['class','style']});
    for(const event of ['kavi:pages','kavi:layout','kavi:lookup','resize'])window.addEventListener(event,s.onEvent);
    window.visualViewport?.addEventListener('resize',s.onEvent);
    s.onScroll=()=>{
      if(!current(s)||s.model.paged||s.phase!=='results')return;
      if(s.busy||s.painting){s.pendingPaint=true;return;}
      if(s.paintFrame)return;
      s.paintFrame=requestAnimationFrame(async()=>{
        s.paintFrame=null;if(!current(s))return;if(s.busy){s.pendingPaint=true;return;}
        s.painting=true;try{await paint(s);}catch(error){failure(s,error);}
        finally{s.painting=false;if(current(s)&&s.pendingRefresh){s.pendingRefresh=false;requestRefresh(s);}else if(current(s)&&s.pendingPaint){s.pendingPaint=false;s.onScroll();}}
      });
    };
    window.addEventListener('scroll',s.onScroll,{passive:true});
    s.onVisibility=()=>{if(document.hidden)close('hidden');};document.addEventListener('visibilitychange',s.onVisibility);
    s.origin=captureOrigin(s);
    if(!window.Highlight||!CSS.highlights||!s.nativeSource)throw new Error('Native search or browser highlighting unavailable');
    s.ui.input.focus({preventScroll:true});
",
    trace_event!("'open'", "{origin:s.origin}"),
    r"
  }catch(error){failure(s,error);}
}
function close(reason='closed'){
  const s=active;if(!s)return;
",
    trace_event!("'close'", "{reason,phase:s.phase,selected:s.selected?.id}"),
    r"
  s.closed=true;active=null;
  if(window.kaviSearchControl?.source===s.nativeSource)window.kaviSearchControl({cancel:Number(s.searchSession)});
  if(window.kaviSourceLookup?.source===s.nativeSource)window.kaviSourceLookup({kind:'cancel_search',session:s.searchSession});
  s.stopInput?.();s.observer?.disconnect();
  for(const event of ['kavi:pages','kavi:layout','kavi:lookup','resize'])window.removeEventListener(event,s.onEvent);
  window.visualViewport?.removeEventListener('resize',s.onEvent);
  window.removeEventListener('scroll',s.onScroll);
  if(s.paintFrame)cancelAnimationFrame(s.paintFrame);
  document.removeEventListener('visibilitychange',s.onVisibility);
  if(s.refreshFrame)cancelAnimationFrame(s.refreshFrame);
  for(const [frame,resolve] of s.frames){cancelAnimationFrame(frame);resolve(false);}s.frames.clear();
  for(const waiter of Array.from(s.waiters))waiter();
  s.measure?.remove();CSS.highlights?.delete('kavi-book-search');
  hideKeyboard(s);s.ui?.root.remove();
  if(s.channel){s.channel.send('');s.channel=null;}
}
function failure(s,error){
  if(!current(s))return;
",
    trace_event!("'error'", "{message:String(error)}"),
    r"
  s.busy=false;s.phase='failed';CSS.highlights?.delete('kavi-book-search');status(s,'failed');
}
async function submit(s){
  const epoch=modalEpoch();
  if(!current(s)||s.phase!=='entry'||!navigationAllowed(epoch))return;
  s.navigationEpoch=epoch;
",
    perf_event!(start),
    r"
  s.query=s.ui.input.value;if(!s.query.trim())return;
  s.searchSession=String(++api.sequence);
  if(window.kaviSearchControl?.source!==s.nativeSource){failure(s,new Error('Search cancellation owner unavailable'));return;}
  s.revision++;s.phase='scanning';s.busy=true;hideKeyboard(s);status(s,'searching');
",
    trace_event!("'query'", "{length:s.query.length,whole:s.whole}"),
    r"
  try{
    const registered=await window.kaviSearchControl({start:Number(s.searchSession)});
    if(!current(s))return;
    if(!registered)throw new Error('Native search registration cancelled');
    if(!await findMatches(s)||!await placeMatches(s))return;
",
    trace_event!(
        "'projection'",
        "{count:s.hits.length,unplaced:s.unplacedHits}"
    ),
    r"
    s.phase='results';s.busy=false;
    await step(s,1,true,epoch);
",
    perf_event!(end),
    r"
  }catch(error){failure(s,error);}
}
async function step(s,direction,initial=false,epoch=modalEpoch()){
  if(!current(s)||s.phase!=='results'||s.busy||(!initial&&!navigationAllowed(epoch)))return;
  s.navigationEpoch=epoch;
  const previousStatus=initial?(s.hits.length?'':'none'):s.status;
  s.busy=true;status(s,'searching');const previous=s.selected;
  try{
    if(!await placeMatches(s))return;
    if(!navigationAllowed(epoch)){await paint(s);return;}
    const hit=choose(s,direction>0,initial);
    if(hit){
      if(!await reveal(s,hit,epoch))return;
      s.selected=hit;await paint(s);s.busy=false;status(s,'');
",
    trace_event!(
        "'match'",
        "{id:hit.id,key:hitKey(s,hit),count:s.hits.length}"
    ),
    r"
    }else{
      if(!s.selected){if(!await reveal(s,originHit(s),epoch))return;}
      await paint(s);s.busy=false;status(s,s.hits.length?(direction>0?'end':'beginning'):'none');
",
    trace_event!(
        "'boundary'",
        "{direction,count:s.hits.length,selected:s.selected?.id}"
    ),
    r"
    }
  }catch(error){
    s.selected=previous;
    if(current(s))try{await reveal(s,previous||originHit(s),epoch);}catch(restoreError){
",
    trace_event!("'restore-error'", "{message:String(restoreError)}"),
    r"
    }
    failure(s,error);
  }finally{
    if(current(s)&&s.busy){s.busy=false;status(s,previousStatus);}
    if(current(s)&&s.pendingRefresh){s.pendingRefresh=false;requestRefresh(s);}
    else if(current(s)&&s.pendingPaint){s.pendingPaint=false;s.onScroll();}
  }
}
function requestRefresh(s){
  if(!current(s))return;
  if(s.busy){s.pendingRefresh=true;return;}
  if(s.refreshFrame)return;
  s.refreshFrame=requestAnimationFrame(async()=>{
    s.refreshFrame=null;if(!current(s))return;
    positionPanel(s);
    if(s.phase!=='results')return;
    if(s.busy){s.pendingRefresh=true;return;}
    const previousStatus=s.status,old=s.orderSignature,epoch=s.navigationEpoch;
    s.busy=true;status(s,'searching');
    try{
      if(!await placeMatches(s))return;
      if(navigationAllowed(epoch)&&!await reveal(s,s.selected||originHit(s),epoch)&&navigationAllowed(epoch))return;
      await paint(s);s.busy=false;status(s,old!==s.orderSignature?(s.hits.length?'':'none'):previousStatus);
    }catch(error){failure(s,error);}
    finally{if(current(s)&&s.busy){s.busy=false;status(s,previousStatus);}if(current(s)&&s.pendingRefresh){s.pendingRefresh=false;requestRefresh(s);}else if(current(s)&&s.pendingPaint){s.pendingPaint=false;s.onScroll();}}
  });
}
"
);

pub(super) fn script() -> String {
    [
        SESSION,
        super::corpus::SCRIPT,
        super::matches::SCRIPT,
        super::navigation::SCRIPT,
        super::highlight::SCRIPT,
        super::panel::SCRIPT,
        super::input::SCRIPT,
        DEBUG,
        "open(labels,channel);",
    ]
    .concat()
}
