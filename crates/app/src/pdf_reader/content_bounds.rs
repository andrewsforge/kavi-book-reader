//! Conservative bounded raster analysis and open-document-only content bounds.

/// Analyze small unblended source canvases; retain only page-coordinate rectangles.
pub const BOUNDS_JS: &str = concat!(
    r"
(function(){
  if (window.__kaviPdfBounds) { return; }
  var cache = new Map(), sequence = 0;
  var version = 1, maxEntries = 128;
  function cancelPending() {
    cache.forEach(function(entry, key) {
      if (!entry.rect) {
        if (entry.task) { entry.task.cancel(); }
        cache.delete(key);
      }
    });
  }
  function reset(seq) { cancelPending(); cache.clear(); sequence = seq; }
  function detect(ctx, w, h) {
    var pixels = ctx.getImageData(0,0,w,h).data;
    var hist = [new Uint32Array(256),new Uint32Array(256),new Uint32Array(256)];
    var samples = [];
    function sample(x,y) {
      var i = (y*w+x)*4;
      samples.push(i);
      for (var c=0;c<3;c++) { hist[c][pixels[i+c]]++; }
    }
    var step = Math.max(1,Math.floor(Math.min(w,h)/64));
    for (var x=0;x<w;x+=step) { sample(x,0); sample(x,h-1); }
    for (var y=0;y<h;y+=step) { sample(0,y); sample(w-1,y); }
    var bg = hist.map(function(counts) {
      var total=0;
      for (var c=0;c<256;c++) { total+=counts[c]; if(total>=samples.length/2) { return c; } }
      return 255;
    });
    function difference(i) {
      return Math.max(Math.abs(pixels[i]-bg[0]),Math.abs(pixels[i+1]-bg[1]),Math.abs(pixels[i+2]-bg[2]));
    }
    // Non-uniform borders are not trustworthy paper. Keep the complete page.
    if (samples.filter(function(i){return difference(i)>12;}).length > samples.length*0.03) {
      return null;
    }
    var left=w, top=h, right=-1, bottom=-1, count=0;
    for(var y=0;y<h;y++) {
      for(var x=0;x<w;x++) {
        // Include faint ink and isolated marks; noise may reduce cropping, never trim content.
        if(difference((y*w+x)*4)<=6) { continue; }
        left=Math.min(left,x); right=Math.max(right,x);
        top=Math.min(top,y); bottom=Math.max(bottom,y); count++;
      }
    }
    if(count<4 || count>w*h*0.8) { return null; }
    var pad=Math.max(3,Math.ceil(Math.max(w,h)*0.008));
    left=Math.max(0,left-pad); top=Math.max(0,top-pad);
    right=Math.min(w,right+1+pad); bottom=Math.min(h,bottom+1+pad);
    if(right-left<8 || bottom-top<8) { return null; }
    return [left,top,right,bottom];
  }
  async function analyze(page, entry) {
    var base=page.getViewport({scale:1});
    var scale=Math.min(1,1024/Math.max(base.width,base.height),Math.sqrt(750000/(base.width*base.height)));
    var v=page.getViewport({scale:scale});
    var canvas=document.createElement('canvas');
    canvas.width=Math.max(1,Math.ceil(v.width)); canvas.height=Math.max(1,Math.ceil(v.height));
    try {
      var ctx=canvas.getContext('2d',{alpha:false,willReadFrequently:true});
      entry.task=page.render({canvasContext:ctx,viewport:v,background:'#ffffff'});
      await entry.task.promise;
      if(entry.sequence!==sequence) { return null; }
      var box=detect(ctx,canvas.width,canvas.height);
      if(!box) { return page.view.slice(); }
      var a=v.convertToPdfPoint(box[0],box[1]), b=v.convertToPdfPoint(box[2],box[3]);
      var rect=[Math.max(page.view[0],Math.min(a[0],b[0])),Math.max(page.view[1],Math.min(a[1],b[1])),
        Math.min(page.view[2],Math.max(a[0],b[0])),Math.min(page.view[3],Math.max(a[1],b[1]))];
      return rect.every(Number.isFinite) && rect[2]>rect[0] && rect[3]>rect[1] ? rect : page.view.slice();
    } finally { canvas.width=0; canvas.height=0; entry.task=null; }
  }
  async function bounds(page, guard) {
",
    pdf_cache_hit!("null"),
    r"
    if ((window.__kaviPdfBridge || {}).viewMode!=='content') { return page.view.slice(); }
    var key=page.pageNumber+':'+version;
    var entry=cache.get(key);
",
    pdf_cache_hit!("!!(entry && entry.rect)"),
    r"
    if(!entry) {
      if(cache.size>=maxEntries) {
        for(var pair of cache) { if(pair[1].rect) { cache.delete(pair[0]); break; } }
      }
      entry={sequence:sequence,rect:null,task:null,promise:null};
      cache.set(key,entry);
      entry.promise=analyze(page,entry).then(function(rect) {
        if(cache.get(key)===entry && entry.sequence===sequence) { entry.rect=rect; }
        return rect;
      }).catch(function(error) {
        if(cache.get(key)===entry) { cache.delete(key); }
        if(error.name==='RenderingCancelledException') { return null; }
        throw error;
      });
    }
    var rect=entry.rect || await entry.promise;
    return guard.isCurrent() ? rect : null;
  }
  window.__kaviPdfBounds={get:bounds,reset:reset,cancelPending:cancelPending,version:version};
})();
"
);
