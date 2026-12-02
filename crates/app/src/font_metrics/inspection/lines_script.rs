//! Primitive strut measurement and mounted comparison; no browser line selection.

pub(super) const SCRIPT: &str = r#"
function lineWrap(row,host){
  var w=document.createElement('div');w.className=row.context.note?'kavi-foot':'kavi-content page';
  w.style.width=snapshot.col+'px';host.appendChild(w);return w;
}
function lineContext(row,host,html){
  var w=lineWrap(row,host);w.innerHTML=row.context.ancestors.join('')+html+row.context.closing;
  var p=w;row.context.ancestors.forEach(function(){p=p.firstElementChild;});return p;
}
function struts(rows){
  if(!current())throw new Error('Line strut owner superseded');
  var host=document.createElement('div');host.style.cssText='position:absolute;visibility:hidden;left:-20000px;top:0;';
  host.style.fontSize=getComputedStyle(snapshot.src).fontSize;snapshot.pages.parentNode.appendChild(host);
  try{return rows.map(function(row){
    var p=lineContext(row,host,'M<span data-baseline="" style="display:inline-block;width:0;height:0;vertical-align:baseline"></span><br>M<br>M<br>M');
    ['margin','padding','border','text-indent'].forEach(function(key){p.style.setProperty(key,'0','important');});
    p.style.setProperty('height','auto','important');p.style.setProperty('min-height','0','important');p.style.setProperty('white-space','nowrap','important');
    var rect=p.getBoundingClientRect(),height=rect.height/4,above=p.querySelector('[data-baseline]').getBoundingClientRect().top-rect.top;
    return {advance:0,ascent:above,descent:height-above};
  });}finally{host.remove();}
}
function compareLines(rows){
  if(!current())return {stale:true};
  if(preview)preview.remove();preview=document.createElement('div');
  preview.style.cssText='position:absolute;left:28px;top:45px;z-index:100;visibility:hidden;pointer-events:none;background:white;color:black;max-height:80vh;overflow:auto;';
  preview.style.fontSize=getComputedStyle(snapshot.src).fontSize;snapshot.pages.parentNode.appendChild(preview);
  var result=rows.map(function(row){
    var naturalWrap=lineWrap(row,preview);naturalWrap.innerHTML=row.natural;
    var natural=naturalWrap.querySelector('[data-kavi-node="'+row.element+'"]');
    if(!natural)throw new Error('Missing addressed line inspection element');
    var output=lineContext(row,preview,row.html);
    output.style.setProperty('text-indent','0','important');output.style.setProperty('text-align','left','important');
    var a=positions(natural),b=positions(output),sameText=a.map(function(v){return v.char;}).join('')===b.map(function(v){return v.char;}).join('');
    var delta=0;
    if(sameText)a.forEach(function(v,i){if(v.rects.length!==b[i].rects.length){delta=Infinity;return;}v.rects.forEach(function(rect,j){rect.forEach(function(x,k){delta=Math.max(delta,Math.abs(x-b[i].rects[j][k]));});});});
    return {element:row.element,text:natural.textContent,sourceTextEqual:sameText,positionsEqual:JSON.stringify(a)===JSON.stringify(b),maxDelta:delta,
      naturalHeight:natural.getBoundingClientRect().height,outputHeight:output.getBoundingClientRect().height,lines:row.lines,
      displayed:Array.from(output.querySelectorAll('.kavi-l')).map(function(line){return {text:line.textContent,height:line.getBoundingClientRect().height,scrollWidth:line.scrollWidth};}),original:a,output:b};
  });preview.style.visibility='visible';return {rows:result};
}
"#;
