//! Uniform preview transforms and finger-relative image coordinates.

macro_rules! script {
    () => {
        r#"  function viewTransform(s){
    var v=s.view,b=s.base,a=Math.cos(v.angle)*v.zoom,d=Math.sin(v.angle)*v.zoom;
    return 'matrix('+[a,d,-d,a,b.width/2+v.x-a*b.width/2+d*b.height/2,
      b.height/2+v.y-d*b.width/2-a*b.height/2].join(',')+')';
  }
  function paintView(s){ s.picture.style.transform=viewTransform(s); }
  function imagePoint(s,x,y){
    var b=s.base,v=s.view,dx=x-b.left-b.width/2-v.x,dy=y-b.top-b.height/2-v.y;
    var c=Math.cos(v.angle),n=Math.sin(v.angle);
    return {x:(c*dx+n*dy)/(v.zoom*b.width),y:(-n*dx+c*dy)/(v.zoom*b.height)};
  }
  function anchorView(s,x,y,point){
    var b=s.base,v=s.view,c=Math.cos(v.angle),n=Math.sin(v.angle);
    var px=point.x*b.width*v.zoom,py=point.y*b.height*v.zoom;
    v.x=x-b.left-b.width/2-(c*px-n*py);
    v.y=y-b.top-b.height/2-(n*px+c*py);
  }
  function setViewBase(s,rect,oldViewport,newViewport){
    var v=s.view,changed=v.zoom!==1 || v.angle!==0 || v.x!==0 || v.y!==0;
    var point=s.base && changed ? imagePoint(s,oldViewport.left+oldViewport.width/2,oldViewport.top+oldViewport.height/2) : null;
    s.base=rect;place(s.picture,rect);
    if(point) anchorView(s,newViewport.left+newViewport.width/2,newViewport.top+newViewport.height/2,point);
    paintView(s);
  }
  function rectTransform(rect,base){
    var scale=Math.min(rect.width/base.width,rect.height/base.height);
    return 'matrix('+[scale,0,0,scale,rect.left-base.left,rect.top-base.top].join(',')+')';
  }
  function visualInBase(s,base){
    var value=getComputedStyle(s.picture).transform,m=value==='none' ? new DOMMatrix() : new DOMMatrix(value);
    var scale=Math.min(s.base.width/base.width,s.base.height/base.height);
    return 'matrix('+[m.a*scale,m.b*scale,m.c*scale,m.d*scale,
      s.base.left-base.left+m.e,s.base.top-base.top+m.f].join(',')+')';
  }
  function rebasePointers(s){
    var points=Array.from(s.pointers.values());s.gesture=null;
    if(s.phase!=='open' || !points.length || points.length>2) return;
    if(points.length===1){
      s.gesture={count:1,point:imagePoint(s,points[0].x,points[0].y)};
      return;
    }
    var a=points[0],b=points[1],distance=Math.hypot(b.x-a.x,b.y-a.y);
    if(!(distance>0)) return;
    s.gesture={count:2,distance:distance,zoom:s.view.zoom,lastAngle:Math.atan2(b.y-a.y,b.x-a.x),
      angle:s.view.angle,point:imagePoint(s,(a.x+b.x)/2,(a.y+b.y)/2)};
  }
  function moveView(s){
    if(s.phase!=='open') return;
    var points=Array.from(s.pointers.values()),g=s.gesture;
    if(!g || g.count!==points.length){rebasePointers(s);return;}
    if(points.length===1){
      if(!s.sequence.moved || (s.view.zoom===1 && s.view.angle===0 && s.view.x===0 && s.view.y===0)) return;
      anchorView(s,points[0].x,points[0].y,g.point);
    } else if(points.length===2){
      var a=points[0],b=points[1],distance=Math.hypot(b.x-a.x,b.y-a.y);
      if(!(distance>0)){s.gesture=null;return;}
      var angle=Math.atan2(b.y-a.y,b.x-a.x),delta=angle-g.lastAngle;
      g.angle+=Math.atan2(Math.sin(delta),Math.cos(delta));g.lastAngle=angle;
      s.view.zoom=Math.max(1,Math.min(4,g.zoom*distance/g.distance));s.view.angle=g.angle;
      anchorView(s,(a.x+b.x)/2,(a.y+b.y)/2,g.point);
    } else return;
    paintView(s);
  }
  function clearPointers(s){
    var ids=Array.from(s.pointers.keys());s.pointers.clear();s.gesture=null;s.sequence=null;
    ids.forEach(function(id){try{if(s.stage.hasPointerCapture(id))s.stage.releasePointerCapture(id)}catch(_){}});
  }
"#
    };
}

pub(super) use script;
