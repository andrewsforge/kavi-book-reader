//! One owned, reusable text-unit measurement host outside the visible spread.

macro_rules! extent_script {
    () => { r#"function extent(unit,baseline){
    var box=unit.getBoundingClientRect(),base=baseline.getBoundingClientRect().top;
    var range=document.createRange();range.selectNodeContents(unit);
    var top=box.top,bottom=box.bottom;
    Array.from(range.getClientRects()).forEach(function(rect){top=Math.min(top,rect.top);bottom=Math.max(bottom,rect.bottom);});
    var value={advance:box.width,ascent:Math.max(0,base-top),descent:Math.max(0,bottom-base)};
    if(![value.advance,value.ascent,value.descent].every(Number.isFinite))throw new Error('Non-finite text measurement');
    return value;
  }"# };
}
pub(crate) use extent_script;

/// Check the actual CSS face objects in the same document as the measurer.
pub const RESIDUAL_FACES: &str = include_str!("residual.js");

/// Factory `(current, width) -> { measure, close }` for an existing Eval owner.
/// Rows use the same native unit HTML as output; only the containing row is isolated.
/// A batch carries unit content without the shared ordinary-span wrapper
/// (`ebook_engine::html::units::UNIT_OPEN`), which the measurer restores.
pub const FACTORY: &str = concat!(
    r#"function(current,width){
  var host=null,closed=false,loaded=new Map(),observer=null;
  var UNIT_OPEN='<span class="kavi-u">';
  var events=['resize','kavi:layout','kavi:rust-request'];
  function close(){
    closed=true;if(observer)observer.disconnect();observer=null;
    events.forEach(function(name){window.removeEventListener(name,changed);});
    if(host)host.remove();host=null;
  }
  function active(){return !closed && current();}
  function changed(){if(!active())close();}
  var MARK='<span data-kavi-mark="" style="display:inline-block;width:0;height:0;padding:0;margin:0;border:0;vertical-align:baseline;"></span>';
  // One wrapper per paragraph context: each unit on its own line, ended by an
  // explicit break, so no unit is shaped with its neighbours.
  function contextRows(batch){
    var groups=new Map(),rows=new Array(batch.inputs.length),wraps=[];
    batch.inputs.forEach(function(input,index){
      var group=groups.get(input.context);
      if(!group){group={context:batch.contexts[input.context],key:input.context,items:[]};groups.set(input.context,group);}
      group.items.push(index);
    });
    groups.forEach(function(group){
      var context=group.context;
      if(!context)throw new Error('Unknown text unit context');
      var wrap=document.createElement('div');
      wrap.className=context.note?'kavi-foot':'kavi-content page';wrap.style.width=width+'px';
      wrap.innerHTML=context.ancestors.join('')+group.items.map(function(index){return UNIT_OPEN+batch.inputs[index].html+'</span>'+MARK+'<br>';}).join('')+context.closing;
      var units=wrap.querySelectorAll('.kavi-u'),marks=wrap.querySelectorAll('[data-kavi-mark]');
      if(units.length!==group.items.length||marks.length!==group.items.length)throw new Error('Missing text measurement unit');
      var line=units[0].parentNode;
      line.style.setProperty('white-space','nowrap','important');
      line.style.setProperty('text-align','start','important');
      line.style.setProperty('text-indent','0','important');
      host.appendChild(wrap);wraps.push(wrap);
      group.items.forEach(function(index,k){rows[index]={unit:units[k],baseline:marks[k],key:group.key};});
    });
    return {rows:rows,wraps:wraps};
  }
  var extent="#,
    extent_script!(),
    r#";
  function strutRow(context){
    var wrap=document.createElement('div');
    wrap.className=context.note?'kavi-foot':'kavi-content page';wrap.style.width=width+'px';
    wrap.innerHTML=context.ancestors.join('')+'M<span data-kavi-baseline="" style="display:inline-block;width:0;height:0;vertical-align:baseline"></span><br>M<br>M<br>M'+context.closing;
    var p=wrap;context.ancestors.forEach(function(){p=p.firstElementChild;});
    if(!p)throw new Error('Missing strut paragraph');
    ['margin','padding','border','text-indent'].forEach(function(key){p.style.setProperty(key,'0','important');});
    p.style.setProperty('height','auto','important');p.style.setProperty('min-height','0','important');p.style.setProperty('white-space','nowrap','important');
    host.appendChild(wrap);
    return {wrap:wrap,unit:p,baseline:p.querySelector('[data-kavi-baseline]')};
  }
  function strutExtent(r){
    var rect=r.unit.getBoundingClientRect(),height=rect.height/4,above=r.baseline.getBoundingClientRect().top-rect.top;
    if(![height,above].every(Number.isFinite)||height<=0)throw new Error('Invalid paragraph strut');
    return {advance:0,ascent:Math.max(0,above),descent:Math.max(0,height-above)};
  }
  // Complete units in isolated rows; with `struts`, also one primitive strut
  // per paragraph context and the footer overhead, in the same font-loaded host.
  async function measure(batch,struts,residual){
    await new Promise(function(resolve){setTimeout(resolve,0);});
    if(!active())return {stale:true};
    var rows=[],wraps=[],strutRows=[],foot=null;
    try{
      // The page host carries the reader size; the hidden full source is not read.
      var pages=document.getElementById('kavi-pages');
      if(!pages || !(width>0))throw new Error('Text measurement owner is not mounted');
      if(!host){
        host=document.createElement('div');
        host.style.cssText='position:absolute;visibility:hidden;left:-20000px;top:0;width:'+width+'px;pointer-events:none;font-size:'+getComputedStyle(pages).fontSize+';';
        pages.parentNode.appendChild(host);
        observer=new MutationObserver(changed);observer.observe(document.documentElement,{childList:true,subtree:true});
        events.forEach(function(name){window.addEventListener(name,changed);});
      }
      var grouped=batch ? contextRows(batch) : {rows:[],wraps:[]};
      rows=grouped.rows;wraps=grouped.wraps;
      if(struts){
        strutRows=struts.map(strutRow);
        foot=document.createElement('div');foot.className='kavi-foot';foot.textContent='M';host.appendChild(foot);
      }
      // Fonts by paragraph context and inline style chain: one computed style each.
      var demands=new Map(),fonts=new Map();
      function demand(root,key){
        var walk=document.createTreeWalker(root,NodeFilter.SHOW_TEXT);
        for(var node;node=walk.nextNode();){
          var chain=key;
          for(var el=node.parentElement;el && el!==root;el=el.parentElement)chain+='|'+el.tagName+(el.getAttribute('style')||'');
          var font=fonts.get(chain);
          if(!font){var style=getComputedStyle(node.parentElement);font=style.fontStyle+' '+style.fontWeight+' '+style.fontSize+' '+style.fontFamily;fonts.set(chain,font);}
          var known=loaded.get(font)||new Set(),missing=demands.get(font)||new Set();
          Array.from(node.data).forEach(function(ch){if(!known.has(ch))missing.add(ch);});
          if(missing.size)demands.set(font,missing);
        }
      }
      rows.forEach(function(r){demand(r.unit,'u'+r.key);});
      strutRows.forEach(function(r,index){demand(r.unit,'s'+index);});
      // Layout also requests faces selected by text-transform and font-variant.
      host.getBoundingClientRect();
      if(!document.fonts || !document.fonts.load)throw new Error('Font loading API is unavailable');
      {
        // A rejected catalog face must not cache fallback measurements under its identity.
        await Promise.all(Array.from(demands,function(entry){return document.fonts.load(entry[0],Array.from(entry[1]).join('')).catch(function(error){if(entry[0].includes('kavi-font-'))throw new Error('Selected font unavailable; restart to refresh fonts');return [];});}));
        await document.fonts.ready;
      }
      if(!active())return {stale:true};
      demands.forEach(function(chars,font){var known=loaded.get(font)||new Set();chars.forEach(function(ch){known.add(ch);});loaded.set(font,known);});
      var extents=rows.map(function(r){return extent(r.unit,r.baseline);});
      if(struts===undefined)return {sequence:batch.sequence,extents:extents};
      var style=foot?getComputedStyle(foot):null,faces=null;
      if(residual && batch){try{faces=residual.classify(rows);}catch(_){}}
      return {struts:strutRows.map(strutExtent),footer:style?(parseFloat(style.paddingTop)||0)+(parseFloat(style.borderTopWidth)||0):0,
        units:batch?{sequence:batch.sequence,extents:extents}:null,faces:faces};
    }catch(error){return {error:String(error)};}
    finally{wraps.forEach(function(wrap){wrap.remove();});strutRows.forEach(function(r){r.wrap.remove();});if(foot)foot.remove();if(!active())close();}
  }
  return {measure:measure,close:close,extent:extent};
}"#
);
