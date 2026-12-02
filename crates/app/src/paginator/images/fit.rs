//! Container constraints and immutable image sizes shared by page copies.

macro_rules! script {
    () => {
        r#"  function imageNodes(root){
    var nodes=Array.from(root.querySelectorAll('img'));
    if(root.matches && root.matches('img')) nodes.unshift(root);
    return nodes;
  }
  function imageSize(node,width,height){
    node.style.setProperty('width',width+'px','important');
    node.style.setProperty('height',height+'px','important');
    node.style.setProperty('min-width','0','important');
    node.style.setProperty('min-height','0','important');
    node.style.setProperty('max-width','none','important');
    node.style.setProperty('max-height','none','important');
    node.style.setProperty('object-fit','contain','important');
    node.style.setProperty('box-sizing','content-box','important');
  }
  function cloneFittedImages(node){
    var clone=node.cloneNode(true), fits=P.imageFits;
    if(!fits) return clone;
    var originals=imageNodes(node), copies=imageNodes(clone);
    originals.forEach(function(original,i){
      var fit=fits.get(original);
      if(fit) imageSize(copies[i],fit.width,fit.height);
    });
    return clone;
  }
  function imagePixels(style,names){
    return names.reduce(function(sum,name){ return sum+(parseFloat(style[name])||0); },0);
  }
  function contentWidth(node){
    var cs=getComputedStyle(node);
    return node.getBoundingClientRect().width-imagePixels(cs,['paddingLeft','paddingRight','borderLeftWidth','borderRightWidth']);
  }
  function imageFrame(node,wrap){
    var height=0;
    for(var n=node;n && n!==wrap;n=n.parentElement){
      var cs=getComputedStyle(n);
      if(cs.display==='inline' || cs.display==='contents') continue;
      height+=imagePixels(cs,['marginTop','marginBottom','paddingTop','paddingBottom','borderTopWidth','borderBottomWidth']);
    }
    return height;
  }
  function imageHeightCapacity(probe,pageHeight){
    var cap=pageHeight-imageFrame(probe.line || probe.unit,probe.wrap);
    var image=probe.unit.getBoundingClientRect();
    for(var n=probe.unit.parentElement;n && n!==probe.wrap;n=n.parentElement){
      var cs=getComputedStyle(n);
      if(cs.display==='inline' || cs.display==='contents') continue;
      var rect=n.getBoundingClientRect();
      // Unclipped glyph overflow can exceed the integer client height of an auto-sized line.
      if((cs.overflowY!=='visible' && n.scrollHeight>n.clientHeight) || image.height>rect.height){
        cap=Math.min(cap,rect.height-imagePixels(cs,['paddingTop','paddingBottom','borderTopWidth','borderBottomWidth']));
      }
    }
    return cap;
  }
  function imageContainer(node,wrap){
    for(var n=node.parentElement;n && n!==wrap;n=n.parentElement){
      var display=getComputedStyle(n).display;
      if(display!=='inline' && display!=='contents') return n;
    }
    return wrap;
  }
  function preferredImages(unit){
    return imageNodes(unit).map(function(node){
      var r=node.getBoundingClientRect(), cs=getComputedStyle(node);
      var width=r.width-imagePixels(cs,['paddingLeft','paddingRight','borderLeftWidth','borderRightWidth']);
      var height=r.height-imagePixels(cs,['paddingTop','paddingBottom','borderTopWidth','borderBottomWidth']);
      var natural=imageIntrinsic(node);
      if(!(natural[0]>0 && natural[1]>0)){
        return {node:node,width:Math.max(0,width),height:Math.max(0,height)};
      }
      var scale=Math.max(0,Math.min(width/natural[0],height/natural[1]));
      return {node:node,width:natural[0]*scale,height:natural[1]*scale};
    });
  }
  function imageAdvance(probe){
    return probe.unit.getBoundingClientRect().width+
      imagePixels(getComputedStyle(probe.unit),['marginLeft','marginRight']);
  }
  function inlineExtents(probe){
    var line=probe.line.getBoundingClientRect(), base=probe.baseline.getBoundingClientRect().top;
    var cs=getComputedStyle(probe.line);
    return {above:Math.max(0,base-line.top-imagePixels(cs,['paddingTop','borderTopWidth'])),
      below:Math.max(0,line.bottom-base-imagePixels(cs,['paddingBottom','borderBottomWidth']))};
  }
"#
    };
}

pub(in crate::paginator) use script;
