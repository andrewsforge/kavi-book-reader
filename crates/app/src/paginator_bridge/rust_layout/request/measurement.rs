//! One retained bidirectional measurement/publication channel per layout request.
//!
//! The page owner replies to Rust commands in order; its presentation requests
//! (`{want}`) and resource packets (`{resource}`) travel on the same channel.

use super::Request;

macro_rules! operation_template {
    () => {
r"window.__kaviMeasureChannel=dioxus;
var channel=dioxus, id='{id}', stopped=false, units=null, owner=null, residualFaces=null;
async function receive(){{
  var command=await channel.recv();
  if(command.op==='cancel')stopped=true;
  return command;
}}
var active=window.__kaviRustRequest;
if(typeof active!=='string' || active.length<id.length || (active.length===id.length && active<id)) window.__kaviRustRequest=id;
var token=await new Promise(function(resolve){{
  var observer=null,done=false;
  function stop(){{
    done=true;if(observer)observer.disconnect();
    window.removeEventListener('kavi:rust-request',check);window.removeEventListener('kavi:layout',check);
  }}
  function check(){{
    if(done)return;
    if(window.__kaviMeasureChannel!==channel || window.__kaviRustRequest!==id){{stop();resolve(null);return;}}
    var value=window.kaviBeginRustLayout && window.kaviBeginRustLayout(id,{px},{two},'{source_id}',{restart});
    if(value){{stop();resolve(value);}}
  }}
  observer=new MutationObserver(check);observer.observe(document.documentElement,{{childList:true,subtree:true}});
  window.addEventListener('kavi:rust-request',check);window.addEventListener('kavi:layout',check);check();
}});
if(!token){{channel.send({{superseded:true}});while(!stopped)await receive();return;}}
var P=window.__kaviPag;
function current(){{return window.__kaviMeasureChannel===channel && window.__kaviRustRequest===id && window.kaviRustLayoutCurrent && window.kaviRustLayoutCurrent(token);}}
function owned(){{return window.__kaviMeasureChannel===channel && window.__kaviRustRequest===id && window.kaviRustLayoutOwned && window.kaviRustLayoutOwned(token);}}
async function available(){{return owned() && await window.kaviAwaitRustLayout(token);}}
function presentationReady(){{
  var pages=document.getElementById('kavi-pages'), header=document.querySelector('.reader-header');
  if(!pages || !header || window.__kaviPag!==P || P.fixed || pages.getAttribute('data-kavi-header-ready')!=='true' ||
     pages.hasAttribute('data-kavi-opening') || !pages.querySelector('.kavi-col') || P.rustWaiting)return false;
  var right=P.two && P.hasPage(P.cur+1) ? String(P.cur+2) : null, total=P.pageCount();
  return header.getAttribute('data-kavi-source')===token.source &&
    header.getAttribute('data-kavi-left')===String(P.cur+1) && header.getAttribute('data-kavi-right')===right &&
    header.getAttribute('data-kavi-total')===(total==null ? null : String(total));
}}
function waitPresentation(){{
  return new Promise(function(resolve){{
    var ended=false,posted=false,afterFrame=null,observer=new MutationObserver(check);
    var events=['kavi:rust-request','kavi:layout','resize','kavi:window-state'];
    function finish(value){{
      if(ended)return;ended=true;observer.disconnect();
      if(afterFrame){{afterFrame.port1.close();afterFrame.port2.close();afterFrame=null;}}
      events.forEach(function(name){{window.removeEventListener(name,check);}});
      document.removeEventListener('visibilitychange',check);resolve(value);
    }}
    function check(){{
      if(ended)return;
      if(!owned()){{finish(false);return;}}
      if(posted)return;
      if(!current())return;
      if(!presentationReady())return;
      // This task runs after the rendering update that applied the header edits.
      posted=true;afterFrame=new MessageChannel();
      afterFrame.port1.onmessage=function(){{
        if(ended)return;
        afterFrame.port1.close();afterFrame.port2.close();afterFrame=null;posted=false;
        if(!owned()){{finish(false);return;}}
        if(!current() || !presentationReady()){{check();return;}}
        finish(true);
      }};
      afterFrame.port2.postMessage(null);
    }}
    observer.observe(document.documentElement,{{childList:true,subtree:true,attributes:true,
      attributeFilter:['data-kavi-header-ready','data-kavi-opening','data-kavi-source','data-kavi-left','data-kavi-right','data-kavi-total']}});
    events.forEach(function(name){{window.addEventListener(name,check);}});
    document.addEventListener('visibilitychange',check);check();
  }});
}}
owner={{token:token,sourceId:token.source,imageExchange:async function(packet){{
  if(!await available())throw new Error('Image operation superseded');
  channel.send({{resource:packet}});
  var reply=await receive();
  if(reply.op==='cancel'||!await available())throw new Error('Image operation superseded');
  return reply;
}}}};
P.rustOwner=owner;
P.nativeWant=function(want){{if(!current())return false;channel.send({{want:want}});return true;}};
var wanted=P.nativeWant;
try{{
  if(!await available()){{channel.send({{stale:true}});return;}}
  function identity(provider){{
    var ratio=window.devicePixelRatio;
    return typeof provider==='string' && provider.length===44 && Number.isFinite(ratio) && ratio>0
      ? JSON.stringify([provider,ratio,navigator.userAgent,navigator.languages,document.documentElement.lang,P.rustTicket.shape])
      : null;
  }}
  var environment=null,residualEnvironment=null;
  try{{environment=identity(window.KaviFonts?.layoutEnvironment?.());}}catch(_){{}}
  try{{residualEnvironment=identity(window.KaviFonts?.residualEnvironment?.());}}catch(_){{}}
  function residualCurrent(){{
    try{{return !!residualEnvironment && residualEnvironment===identity(window.KaviFonts?.residualEnvironment?.());}}
    catch(_){{return false;}}
  }}
  channel.send({{geometry:{{token:token,col_w:token.width,col_h:token.height,environment:environment,
    residual_environment:residualEnvironment,root_size:parseFloat(getComputedStyle(document.documentElement).fontSize),
    opening:token.opening||null,target:token.target||null}}}});
  while(true){{
    var command=await receive();
    if(command.op==='cancel')return;
    var retry=true;
    while(retry){{
    retry=false;
    if(!await available()){{channel.send({{stale:true}});return;}}
    var suspension=P.suspendRevision||0;
    if(command.op==='hosts'){{
      {measurement_begin}
      var hosted=await P.measureHosts(owner,current,command.request);
      {measurement_hosts}
      if(!hosted && owned() && (!current() || suspension!==(P.suspendRevision||0))){{retry=true;continue;}}
      channel.send(hosted ? {{hosted:hosted}} : {{stale:true}});if(!hosted)return;
    }}else if(command.op==='table_units'){{
      {measurement_begin}
      var tableReply=await P.measureHostTableUnits(owner,current,command.batch);
      if((tableReply.stale||tableReply.error) && owned() && (!current() || suspension!==(P.suspendRevision||0))){{retry=true;continue;}}
      channel.send(tableReply);
      {measurement_tables}
      if(tableReply.error||tableReply.stale)return;
    }}else if(command.op==='residual_faces'){{
      if(command.faces){{
        try{{residualFaces=await ({residual_faces})(command.faces);}}catch(_){{residualFaces=null;}}
      }}
      if(!await available()){{channel.send({{stale:true}});return;}}
      channel.send({{bound:!!residualFaces && residualFaces.bound() && residualCurrent()}});
    }}else if(command.op==='measure'){{
      {measurement_begin}
      if(!units)units={unit_factory}(current,token.width);
      var captureFaces=command.capture && residualCurrent() ? residualFaces : null;
      var reply=await units.measure(command.batch,command.struts,captureFaces);
      if(reply.faces && !residualCurrent())reply.faces=null;
      if((reply.stale||reply.error) && owned() && (!current() || suspension!==(P.suspendRevision||0))){{units.close();units=null;retry=true;continue;}}
      channel.send(reply);
      {measurement_text}
      if(reply.error || reply.stale)return;
    }}else if(command.op==='pages'){{
      var accepted=!!(window.kaviApplyNative && window.kaviApplyNative(command,token)),ready=false;
      // A settled publication has no live measurement demand. Lazy snapshot
      // navigation recreates the bounded measurer on its next actual request.
      if(accepted && command.catalogue && command.catalogue.done){{if(units){{units.close();units=null;}}if(owner.closeTables)owner.closeTables();}}
      if(accepted && command.present!=null){{
        {paint}
        ready=await waitPresentation();
        if(!ready){{channel.send({{stale:true}});return;}}
      }}
      var live=await available();
      channel.send({{accepted:accepted && live,stale:!live,ready:ready}});
      if(!accepted || !live)return;
    }}else{{throw new Error('Unknown layout operation');}}
    }}
  }}
}}catch(error){{channel.send({{error:String(error)}});}}
finally{{
  if(units)units.close();
  if(owner.closeTables)owner.closeTables();
  if(P.nativeWant===wanted)P.nativeWant=null;
  if(P.rustOwner===owner)P.rustOwner=null;
  // Keep the query alive until its native owner releases every exit path.
  while(!stopped)await receive();
  if(window.__kaviMeasureChannel===channel)delete window.__kaviMeasureChannel;
}}
"
    };
}

impl Request {
    /// Wait for the mounted page host once and reply with its canonical geometry,
    /// root style and the position to present, measuring no book content; then
    /// serve only Rust-requested supplied hosts, table cell metrics, paragraph
    /// struts with complete units, and page publications. The channel stays
    /// pinned until cancellation, including across page paints.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(in crate::paginator_bridge::rust_layout) fn operation_script(
        &self,
        restart: bool,
    ) -> String {
        format!(
            operation_template!(),
            unit_factory = crate::font_metrics::units::FACTORY,
            residual_faces = crate::font_metrics::units::RESIDUAL_FACES,
            measurement_begin = crate::paginator::measurement_perf!(begin),
            measurement_hosts = crate::paginator::measurement_perf!("hosts", "!!hosted"),
            measurement_tables = crate::paginator::measurement_perf!(
                "table_units",
                "!tableReply.error&&!tableReply.stale"
            ),
            measurement_text =
                crate::paginator::measurement_perf!("text", "!reply.error&&!reply.stale"),
            paint = "await new Promise(function(resolve){requestAnimationFrame(function(){requestAnimationFrame(resolve);});});",
            restart = restart,
            id = self.generation,
            source_id = self.source_id,
            px = self.settings.size_body,
            two = self.settings.two_col
        )
    }
}
