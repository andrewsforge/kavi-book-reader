//! Owned image probes in the same ancestor and typography context as visible pages.

macro_rules! script {
    () => {
        concat!(r#"  async function measureImages(owner,current){
    var root=owner.scrollRoot;if(!root||!current())return null;
    owner.sourceId=imageSourceId(root);owner.imageSources=imageSources(root);
    var fits=new WeakMap(),rows=[],cursor=0;
    do{
      var reply=await imageExchange(owner,current,{kind:'scroll_hosts',cursor:cursor});
      if(!reply||!current())return null;
      if(reply.kind!=='scroll_hosts')throw new Error('Native scroll host reply mismatch');
      var result=await measureHosts(owner,current,{source:owner.sourceId,width:owner.scrollSize.w,height:owner.scrollSize.h,hosts:reply.result.hosts},root);
      if(!result||!current())return null;
      result.fits.forEach(function(fit){
        var node=root.querySelector('[data-kavi-node="'+fit.element+'"]');
        if(!node||node.tagName!=='IMG')throw new Error('Missing visible scroll image');
        fits.set(node,{width:fit.width,height:fit.height});
      });
      rows.push.apply(rows,result.images);cursor=reply.result.next;
    }while(cursor!==null&&current());
    if(!current())return null;
    owner.imageMetrics=rows;owner.imageFits=fits;owner.images=imageSnapshot(root);return rows;
  }
  // Rust-supplied hosts: image contexts and whole encountered tables of named
  // blocks/notes, measured without the hidden source, its blocks or atomization.
  // Returns image rows and fits by source element, and table primitives whose
  // cells stay in the owner's table state for later unit metrics.
  async function measureHosts(owner,current,request,surface){
    if(!current())return null;
    var sz={w:request.width,h:request.height},host=null,retained=false,fits=new Map(),wraps=[];
    owner.sourceId=request.source;
"#, image_trace!(image_begin), r#"
    try{
      host=document.createElement('div');
      var anchor=surface||pagesEl;
      host.style.cssText='position:absolute;left:-20000px;top:0;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none;font-size:'+getComputedStyle(anchor).fontSize+';';
      if(surface){
        var inherited=getComputedStyle(surface);host.style.fontFamily=inherited.fontFamily;host.style.lineHeight=inherited.lineHeight;
        ['--font-body','--font-heading','--font-note','--font-verse','--scale-heading','--scale-note','--scale-verse','--line-height','--note-line-height'].forEach(function(name){host.style.setProperty(name,inherited.getPropertyValue(name));});
      }
      anchor.closest('.reader').appendChild(host);
      function mount(item,html){
        var wrap=document.createElement('div');wrap.className=(surface||item.note==null)?'kavi-content page':'kavi-foot';
        wrap.style.width=sz.w+'px';host.appendChild(wrap);wraps.push(wrap);
        var root=wrap;
        if(item.scope){root=document.createElement('div');root.className=item.scope;root.style.display='contents';wrap.appendChild(root);}
        root.innerHTML=html;return {wrap:wrap,root:root};
      }
      function element(root,id){
        var node=root.querySelector('[data-kavi-node="'+id+'"]');
        if(!node)throw new Error('Missing measurement host element');
        return node;
      }
      var pending=[],groups=[],tables=[],tableProbes=[];
      request.hosts.forEach(function(item){
        var group=[],note=(surface||item.note==null)?null:item.note;
        item.images.forEach(function(image){
          var ctx=mount(item,image.html),unit=element(ctx.root,image.element);
          var probe={kind:image.kind,note:note,sourceNote:item.note,block:item.block,atom:image.atom,element:image.element,unit:unit,wrap:ctx.wrap};
          if(image.kind==='inline'){
            var line=unit.closest('p,h1,h2,h3,h4,h5,h6,li,dd,dt,pre')||ctx.root.firstElementChild;
            line.style.setProperty('white-space','nowrap','important');
            line.style.setProperty('text-align-last','auto','important');
            var baseline=document.createElement('span');
            baseline.style.cssText='display:inline-block;width:0;height:0;padding:0;margin:0;border:0;vertical-align:baseline;';
            line.appendChild(baseline);probe.line=line;probe.baseline=baseline;
            if(note===null)group.push(probe);
          }
          pending.push(probe);
        });
        if(group.length)groups.push(group);
        item.tables.forEach(function(table){
          var ctx=mount(item,table.html),node=element(ctx.root,table.element);
          tableProbes.push({spec:table,node:node,wrap:ctx.wrap,root:ctx.root});
          if(table.images.length)tables.push({unit:node,original:null,wrap:ctx.wrap});
        });
      });
      var resourceNodes=layoutImages(host);
      if(!await imageMetadata(owner,current,request.source,resourceNodes)||!current())return null;
      if(!await waitImages(resourceNodes,current,owner)||!current())return null;
      if(!await fitImageBatch(owner,current,pending,groups,tables,sz,fits))return null;
      var rows=pending.map(function(probe){
        (probe.images||[]).forEach(function(image){fits.set(Number(image.node.getAttribute('data-kavi-node')),{width:image.width,height:image.height});});
        var ext=probe.kind==='inline' ? inlineExtents(probe) : {
          above:probe.unit.getBoundingClientRect().height+imagePixels(getComputedStyle(probe.unit),['marginTop','marginBottom']),below:0};
        return {kind:probe.kind,note:probe.sourceNote,block:probe.block,atom:probe.atom,element:probe.element,
          width:imageAdvance(probe),above:ext.above,below:ext.below};
      });
      var tableRequest=null;
      if(tableProbes.length&&!surface){
        tableProbes.forEach(function(p){p.node.getBoundingClientRect();});
        if(!await waitImages(layoutImages(host),current,owner,document.fonts&&document.fonts.ready)||!current())return null;
        tableRequest={phase:'prepare',theme:tableTheme(wraps[0]),width:sz.w,tables:tableProbes.map(function(p){return tableHostPrimitives(p,sz);})};
      }
      if(!current())return null;
      // Only a completed request keeps its table host; the owner's closeTables releases it.
      if(tableRequest){
        var state=tableMeasurement(owner);state.hosts.add(host);retained=true;
        tableProbes.forEach(function(p){
          p.node.querySelectorAll('td,th').forEach(function(cell){state.cells.set(Number(cell.getAttribute('data-kavi-node')),cell);});
        });
      }
      // Broken images still have their ordinary fallback geometry, but that transient
      // result cannot bless all earlier page boundaries for a different process.
      var imagesReady=!!surface||resourceNodes.every(function(node){
        var intrinsic=imageIntrinsic(node);
        return node.complete && node.naturalWidth>0 && node.naturalHeight>0 &&
          intrinsic[0]===node.naturalWidth && intrinsic[1]===node.naturalHeight;
      });
      return {images_ready:imagesReady,images:rows,fits:Array.from(fits,function(entry){return {element:entry[0],width:entry[1].width,height:entry[1].height};}),tables:tableRequest};
    }finally{if(host&&!retained)host.remove();}
  }
  P.measureHosts=measureHosts;
"#)
    };
}

pub(in crate::paginator) use script;
