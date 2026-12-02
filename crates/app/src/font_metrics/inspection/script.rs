//! Browser half of the manual text-unit inspection channel.

#[tracing::instrument]
pub(super) fn operation(source: u64, start: usize, count: usize, lines: bool) -> String {
    SCRIPT
        .replace("__SOURCE__", &source.to_string())
        .replace("__START__", &start.to_string())
        .replace("__COUNT__", &count.to_string())
        .replace("__FACTORY__", crate::font_metrics::units::FACTORY)
        .replace("__LINES__", if lines { "true" } else { "false" })
        .replace("__LINE_SCRIPT__", super::lines_script::SCRIPT)
}

const SCRIPT: &str = r#"
var sourceId='__SOURCE__',channel=dioxus,busy=false,snapshot=null,preview=null,measurer=null;
var finish,stopped=new Promise(function(resolve){finish=resolve;}),owner={close:function(){clear();finish({op:'stop'});}};
if(window.__kaviTextInspection)window.__kaviTextInspection.close();
window.__kaviTextInspection=owner;
function shape(src){var style=getComputedStyle(src);return JSON.stringify([style.fontFamily,style.fontSize,style.lineHeight,getComputedStyle(document.documentElement).fontSize,
  ...['--font-heading','--font-note','--font-verse','--scale-heading','--scale-note','--scale-verse','--note-line-height'].map(function(key){return style.getPropertyValue(key);})]);}
function current(){
  var p=window.__kaviPag,src=document.getElementById('kavi-pages'),pages=document.getElementById('kavi-pages');
  return window.__kaviTextInspection===owner && snapshot && p===snapshot.p && !p.fixed &&
    p.rustEpoch===snapshot.epoch && p.cur===snapshot.page && src===snapshot.src && pages===snapshot.pages &&
    src.getAttribute('data-kavi-source')===sourceId &&
    pages.clientWidth===snapshot.width && pages.clientHeight===snapshot.height &&
    p.size().w===snapshot.col && p.size().h===snapshot.high && shape(src)===snapshot.shape;
}
function clear(){if(measurer)measurer.close();measurer=null;if(preview)preview.remove();preview=null;}
function inspect(start,count){
  if(!Number.isSafeInteger(start) || start<0 || !Number.isSafeInteger(count) || count<1 || count>64)throw new Error('Invalid text inspection range');
  if(busy)throw new Error('Text inspection is already running');
  clear();var p=window.__kaviPag,src=document.getElementById('kavi-pages'),pages=document.getElementById('kavi-pages');
  if(!p || p.fixed || !p.done || !src || !pages)throw new Error('Reader is not ready');
  snapshot={p:p,src:src,pages:pages,page:p.cur,epoch:p.rustEpoch,width:pages.clientWidth,height:pages.clientHeight,col:p.size().w,high:p.size().h,shape:shape(src)};
  if(!current())throw new Error('Text inspection source changed');
  busy=true;measurer=__FACTORY__(current,p.size().w);
  channel.send({source:sourceId,start:start,count:count,width:p.size().w,root:parseFloat(getComputedStyle(document.documentElement).fontSize),lines:__LINES__});
}
function invalidated(){if(snapshot && !current())owner.close();}
var observer=new MutationObserver(invalidated);
observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['style','class']});
window.addEventListener('resize',invalidated);window.addEventListener('kavi:layout',invalidated);
function positions(p){
  var walk=document.createTreeWalker(p,NodeFilter.SHOW_TEXT),out=[],base=p.getBoundingClientRect();
  for(var n;n=walk.nextNode();)for(var i=0;i<n.length;i++){
    if(/\s/.test(n.data[i]))continue;
    var range=document.createRange();range.setStart(n,i);range.setEnd(n,i+1);
    out.push({char:n.data[i],rects:Array.from(range.getClientRects()).filter(function(r){return r.width>0;}).map(function(r){return [r.x-base.x,r.y-base.y,r.width,r.height];})});
  }
  return out;
}
function compare(rows){
  if(!current())return {stale:true};
  preview=document.createElement('div');
  preview.style.cssText='position:absolute;left:28px;top:45px;z-index:100;visibility:hidden;pointer-events:none;background:white;color:black;font-size:'+getComputedStyle(snapshot.src).fontSize+';';
  snapshot.pages.parentNode.appendChild(preview);
  var result=rows.map(function(row){
    function wrap(){var w=document.createElement('div');w.className=row.note?'kavi-foot':'kavi-content page';w.style.width=snapshot.p.size().w+'px';preview.appendChild(w);return w;}
    var naturalWrap=wrap(),outputWrap=wrap();naturalWrap.innerHTML=row.natural;var natural=naturalWrap.querySelector('[data-kavi-node="'+row.element+'"]');
    if(!natural)throw new Error('Missing addressed inspection element');
    outputWrap.innerHTML=row.ancestors.join('')+row.units.map(function(unit){return unit.html;}).join('')+row.closing;
    var output=outputWrap;row.ancestors.forEach(function(){output=output.firstElementChild;});
    [natural,output].forEach(function(p){p.style.setProperty('white-space','nowrap','important');p.style.setProperty('text-align','start','important');p.style.setProperty('text-indent','0','important');p.style.setProperty('margin','0','important');});
    var props=['fontFamily','fontSize','fontStyle','fontWeight','lineHeight','letterSpacing','wordSpacing','verticalAlign'];
    var a=getComputedStyle(natural),b=getComputedStyle(output),style=props.map(function(key){return [key,a[key],b[key]];});
    var range=document.createRange();range.selectNodeContents(natural);var width=range.getBoundingClientRect().width;
    var measured=row.units.reduce(function(sum,u){return sum+u.extent.advance;},0);
    var originalPositions=positions(natural),outputPositions=positions(output);
    var equal=JSON.stringify(originalPositions)===JSON.stringify(outputPositions);
    var baseline=document.createElement('span');
    baseline.style.cssText='display:inline-block;width:0;height:0;padding:0;margin:0;border:0;vertical-align:baseline;';
    output.appendChild(baseline);
    return {element:row.element,text:natural.textContent,originalWidth:width,measuredWidth:measured,positionsEqual:equal,style:style,
      units:Array.from(output.querySelectorAll('.kavi-u')).map(function(u,i){return {text:u.textContent,measured:row.units[i].extent,displayed:measurer.extent(u,baseline)};}),original:originalPositions,output:outputPositions};
  });
  preview.style.visibility='visible';return {rows:result};
}
__LINE_SCRIPT__
try{
  inspect(__START__,__COUNT__);
  while(true){
    var command=await Promise.race([channel.recv(),stopped]);
    if(command.op==='stop')return;
    if(command.op==='clear'){clear();busy=false;continue;}
    if(!current()){clear();busy=false;channel.send({stale:true});continue;}
    if(command.op==='units')channel.send(await measurer.measure(command.batch));
    else if(command.op==='struts')channel.send(struts(command.rows));
    else if(command.op==='lines'){
      try{channel.send(compareLines(command.rows));}catch(error){channel.send({error:String(error)});}
      if(measurer)measurer.close();measurer=null;busy=false;
    }
    else if(command.op==='inspect'){
      try{channel.send(compare(command.rows));}catch(error){channel.send({error:String(error)});}
      if(measurer)measurer.close();measurer=null;busy=false;
    }
  }
}catch(error){try{channel.send({error:String(error)});}catch(ignored){}}
finally{
  clear();observer.disconnect();window.removeEventListener('resize',invalidated);window.removeEventListener('kavi:layout',invalidated);
  if(window.__kaviTextInspection===owner)delete window.__kaviTextInspection;
  try{channel.send({closed:true});}catch(ignored){}
}
"#;
