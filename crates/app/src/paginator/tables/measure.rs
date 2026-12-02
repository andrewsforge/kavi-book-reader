//! Browser table primitives and complete-unit metrics; cuts are owned by Rust.

macro_rules! script {
    () => {
        concat!(r#"  function tableStrut(cell,owner){
    var style=getComputedStyle(cell),key=JSON.stringify([style.fontFamily,style.fontSize,style.fontWeight,style.fontStyle,style.lineHeight,style.fontVariant,style.fontFeatureSettings,style.fontVariationSettings]);
    if(!owner.tableStruts)owner.tableStruts=new Map();
    var known=owner.tableStruts.get(key);if(known)return known;
    var probe=document.createElement('div');
    probe.style.cssText='position:absolute!important;display:block!important;width:0!important;height:auto!important;margin:0!important;padding:0!important;border:0!important;white-space:nowrap!important;text-indent:0!important;';
    probe.innerHTML='M<span style="display:inline-block;width:0;height:0;vertical-align:baseline"></span><br>M<br>M<br>M';
    cell.appendChild(probe);
    try{var r=probe.getBoundingClientRect(),base=probe.querySelector('span').getBoundingClientRect().top;
      var value={advance:0,ascent:base-r.top,descent:r.height/4-(base-r.top)};owner.tableStruts.set(key,value);return value;
    }finally{probe.remove();}
  }
  function tableUnitProbe(cell,html){
    var row=document.createElement('div');
    row.style.cssText='position:absolute!important;display:block!important;width:max-content!important;height:auto!important;margin:0!important;padding:0!important;border:0!important;white-space:nowrap!important;text-indent:0!important;text-align:start!important;';
    row.innerHTML=html;
    var marker=document.createElement('span');
    marker.style.cssText='display:inline-block!important;width:0!important;height:0!important;margin:0!important;padding:0!important;border:0!important;vertical-align:baseline!important;';
    row.appendChild(marker);cell.appendChild(row);
    return {row:row,unit:row.firstElementChild,marker:marker};
  }
  var unitExtent="#, $crate::font_metrics::units::extent_script!(), r#";
  function tableUnitExtent(probe){return unitExtent(probe.unit,probe.marker);}
  function tableHostPrimitives(p,sz){
    var table=p.node,rect=table.getBoundingClientRect(),cs=getComputedStyle(table);
    var rows=Array.from(table.rows),bands=rows.map(function(row){var r=row.getBoundingClientRect();return [r.top-rect.top,r.height];});
    var ancestors=[];
    p.spec.ancestors.forEach(function(item){
      var node=p.root.querySelector('[data-kavi-node="'+item.element+'"]');
      if(!node)throw new Error('Missing table host ancestor');
      var style=getComputedStyle(node);
      if(style.display==='contents'||style.display==='inline')return;
      ancestors.push({first:item.first,end:item.end,split:item.split,top:parseFloat(style.marginTop)||0,bottom:parseFloat(style.marginBottom)||0,
        frame:imagePixels(style,['paddingTop','paddingBottom','borderTopWidth','borderBottomWidth'])});
    });
    var cells=[];
    rows.forEach(function(row){Array.from(row.cells).forEach(function(cell){
      var r=cell.getBoundingClientRect(),style=getComputedStyle(cell);
      cells.push({element:Number(cell.getAttribute('data-kavi-node')),left:r.left-rect.left,right:r.right-rect.left,
        width:contentWidth(cell),indent:parseFloat(style.textIndent)||0,align:style.textAlign,
        frame:imagePixels(style,['paddingTop','paddingBottom','borderTopWidth','borderBottomWidth'])});
    });});
    var empty=table.cloneNode(false),minimum;
    empty.style.setProperty('width',rect.width+'px','important');
    table.replaceWith(empty);
    try{minimum=empty.getBoundingClientRect().height;}finally{empty.replaceWith(table);}
    return {element:p.spec.element,width:rect.width,height:rect.height,rows:bands,cells:cells,
      boxes:{available:sz.h,table_minimum:minimum,frame:Math.max(0,rect.height-bands.reduce(function(sum,row){return sum+row[1];},0)),
        margin_top:parseFloat(cs.marginTop)||0,margin_bottom:parseFloat(cs.marginBottom)||0,ancestors:ancestors}};
  }
  function tableTheme(node){
    var cs=getComputedStyle(node),fontSize=parseFloat(cs.fontSize);
    return {font_size:fontSize,line_height:parseFloat(cs.lineHeight)/fontSize,
      note_line_height:parseFloat(cs.getPropertyValue('--note-line-height'))||parseFloat(cs.lineHeight)/fontSize,
      heading_scale:(parseFloat(cs.getPropertyValue('--scale-heading'))||140)/100,note_scale:(parseFloat(cs.getPropertyValue('--scale-note'))||82)/100,
      verse_scale:(parseFloat(cs.getPropertyValue('--scale-verse'))||100)/100,root_size:parseFloat(getComputedStyle(document.documentElement).fontSize),
      body:cs.fontFamily,heading:cs.getPropertyValue('--font-heading')||cs.fontFamily,note:cs.getPropertyValue('--font-note')||cs.fontFamily,verse:cs.getPropertyValue('--font-verse')||cs.fontFamily};
  }
  async function tableFonts(roots){
    if(!document.fonts || !document.fonts.load)throw new Error('Font loading API is unavailable');
    var demands=new Map();
    function add(node,text){
      var style=getComputedStyle(node),font=style.fontStyle+' '+style.fontWeight+' '+style.fontSize+' '+style.fontFamily;
      var chars=demands.get(font)||new Set();Array.from(text).forEach(function(ch){chars.add(ch);});demands.set(font,chars);
    }
    roots.forEach(function(root){
      add(root,'M');
      var walk=document.createTreeWalker(root,NodeFilter.SHOW_TEXT);
      for(var node;node=walk.nextNode();)add(node.parentElement,node.nodeValue||'');
    });
    await Promise.all(Array.from(demands,function(entry){
      return document.fonts.load(entry[0],Array.from(entry[1]).join('')).catch(function(error){
        if(entry[0].includes('kavi-font-'))throw new Error('Selected font unavailable; restart to refresh fonts');
        return [];
      });
    }));
  }
  async function tableUnitMetrics(owner,current,batch){
    var state=owner.tableMeasurement,probes=[];
"#, $crate::paginator::tables::trace!(units_begin), r#"
    if(!state||!current())return {stale:true};
    try{
      batch.inputs.forEach(function(input){var cell=state.cells.get(input.cell);if(!cell)throw new Error('Unknown table unit cell');probes.push(tableUnitProbe(cell,input.html));});
      probes.forEach(function(probe){probe.row.getBoundingClientRect();});
      var roots=probes.map(function(probe){return probe.row;});
      batch.cells.forEach(function(element){var cell=state.cells.get(element);if(cell)roots.push(cell);});
      await tableFonts(roots);if(!current())return {stale:true};
      if(!await waitImages([],current,owner,document.fonts&&document.fonts.ready)||!current())return {stale:true};
      var extents=probes.map(tableUnitExtent);
      var cells=batch.cells.map(function(element){
        var cell=state.cells.get(element);if(!cell)throw new Error('Unknown table primitive cell');
        var objects=[];
      Array.from(cell.querySelectorAll('img,a.note-ref')).forEach(function(node){
        if(node.tagName==='IMG'&&node.closest('a.note-ref'))return;
        if(node.tagName==='A'&&!node.querySelector('img'))return;
        var shell=node.cloneNode(true),current=shell;
        for(var parent=node.parentElement;parent&&parent!==cell;parent=parent.parentElement){var outer=parent.cloneNode(false);outer.appendChild(current);current=outer;}
        var holder=document.createElement('span');holder.className='kavi-u';holder.appendChild(current);
        var probe=tableUnitProbe(cell,holder.outerHTML);
        try{objects.push({element:Number(node.getAttribute('data-kavi-node')),extent:tableUnitExtent(probe)});}finally{probe.row.remove();}
      });

        return {element:element,strut:tableStrut(cell,owner),objects:objects};
      });
"#, $crate::paginator::tables::trace!(units_end), r#"
      return {table_metrics:{sequence:batch.sequence,extents:extents,cells:cells}};
    }catch(error){return {error:String(error)};}
    finally{probes.forEach(function(probe){probe.row.remove();});}
  }
"#)
    };
}

pub(in crate::paginator) use script;
