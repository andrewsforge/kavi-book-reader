//! Browser primitive collection and application for the shared native image fitter.

macro_rules! script {
    () => {
        r#"  function applyProbeImages(probe,scale){
    probe.images.forEach(function(image){imageSize(image.node,image.width*scale,image.height*scale)});
  }
  function imageLineSample(probe){
    var ext=inlineExtents(probe),base=probe.baseline.getBoundingClientRect().top;
    return {line:[ext.above,ext.below],images:probe.images.map(function(image){
      var rect=image.node.getBoundingClientRect(),cs=getComputedStyle(image.node);
      return [base-rect.top+imagePixels(cs,['marginTop']),rect.bottom-base+imagePixels(cs,['marginBottom'])];
    }),struts:probe.struts.map(function(node){
      var rect=node.getBoundingClientRect();return [base-rect.top,rect.bottom-base];
    })};
  }
  async function fitImageBatch(owner,current,pending,groups,tables,sz,fits){
    var boxes=[],targets=[],widths=[],inline=[];
    groups.forEach(function(group){group.forEach(function(probe){
      probe.images=preferredImages(probe.unit);applyProbeImages(probe,1);
      var full=imageAdvance(probe),container=imageContainer(probe.unit,probe.wrap),cs=getComputedStyle(container);
      var available=contentWidth(container)-Math.max(0,parseFloat(cs.textIndent)||0);
      applyProbeImages(probe,0);
      var ext=inlineExtents(probe);probe.zero=[ext.above,ext.below];
      widths.push({fixed:imageAdvance(probe),full:full,available:available});inline.push(probe);
      applyProbeImages(probe,1);
    })});
    pending.forEach(function(probe){
      if(probe.note!==null||probe.kind!=='block')return;
      var node=probe.unit,container=imageContainer(node,probe.wrap),cover=node.classList.contains('book-cover');
      var natural=imageIntrinsic(node),image=cover?{node:node,width:natural[0],height:natural[1]}:preferredImages(node)[0];
      var cs=getComputedStyle(node),width=contentWidth(container);
      if(!cover)width-=imagePixels(cs,['marginLeft','marginRight','paddingLeft','paddingRight','borderLeftWidth','borderRightWidth']);
      boxes.push({preferred:[image.width,image.height],available:[width,cover?sz.h:imageHeightCapacity(probe,sz.h)],
        mode:cover?(owner.scrollRoot?'scroll_cover':'cover'):'contain'});
      probe.images=[image];targets.push({image:image});
    });
    tables.forEach(function(table){
      // Supplied hosts have no original DOM: their fits are keyed by source element.
      var images=preferredImages(table.unit),originals=table.original?imageNodes(table.original):null;
      images.forEach(function(image){imageSize(image.node,0,0)});
      images.forEach(function(image,i){
        var container=imageContainer(image.node,table.wrap),cs=getComputedStyle(image.node),strut=document.createElement('span');
        strut.style.display='inline-block';strut.textContent=String.fromCharCode(160);container.appendChild(strut);
        var lineHeight=strut.getBoundingClientRect().height;strut.remove();
        var width=contentWidth(container)-imagePixels(cs,['marginLeft','marginRight','paddingLeft','paddingRight','borderLeftWidth','borderRightWidth']);
        var height=sz.h-imageFrame(container,table.wrap)-lineHeight-imagePixels(cs,['marginTop','marginBottom','paddingTop','paddingBottom','borderTopWidth','borderBottomWidth']);
        boxes.push({preferred:[image.width,image.height],available:[width,height],mode:'contain'});
        targets.push({image:image,original:originals?originals[i]:Number(image.node.getAttribute('data-kavi-node'))});
      });
    });
    if(!boxes.length&&!widths.length)return current();
    var reply=await imageExchange(owner,current,{kind:'fit',request:{phase:'boxes',boxes:boxes,widths:widths}});
    if(!reply)return false;
    var result=reply.result;
    if(reply.kind!=='fit'||result.phase!=='boxes'||result.boxes.length!==targets.length||result.widths.length!==inline.length)throw new Error('Image box reply mismatch');
    targets.forEach(function(target,i){
      var size=result.boxes[i],image=target.image;
      image.width=size[0];image.height=size[1];imageSize(image.node,image.width,image.height);
      if(target.original!=null)fits.set(target.original,{width:image.width,height:image.height});
    });
    inline.forEach(function(probe,i){
      var scale=result.widths[i];
      probe.images.forEach(function(image){image.width*=scale;image.height*=scale});applyProbeImages(probe,1);
      if(imageAdvance(probe)>widths[i].available)throw new Error('Native image width exceeds its available box');
    });
    if(!groups.length)return current();
    var inputs=groups.map(function(group){
      var capacity=sz.h;
      var probes=group.map(function(probe){
        capacity=Math.min(capacity,imageHeightCapacity(probe,sz.h));
        var parents=new Set();probe.struts=[];
        probe.images.forEach(function(image){
          for(var parent=image.node.parentElement;parent&&parent!==probe.line;parent=parent.parentElement){
            if(parents.has(parent)||getComputedStyle(parent).display!=='inline')continue;
            parents.add(parent);
            var strut=document.createElement('span');
            strut.style.cssText='display:inline-block!important;position:static!important;float:none!important;width:0!important;min-width:0!important;max-width:none!important;height:auto!important;min-height:0!important;max-height:none!important;margin:0!important;padding:0!important;border:0!important;font:inherit!important;white-space:pre!important;vertical-align:baseline!important;transform:none!important;';
            strut.textContent=' ';parent.appendChild(strut);probe.struts.push(strut);
          }
        });
        var full=imageLineSample(probe);applyProbeImages(probe,.5);
        var half=imageLineSample(probe);applyProbeImages(probe,1);
        probe.struts.forEach(function(node){node.remove();});probe.struts=[];
        return {zero:probe.zero,full:full,half:half};
      });
      return {capacity:capacity,probes:probes};
    });
    reply=await imageExchange(owner,current,{kind:'fit',request:{phase:'inline',groups:inputs}});
    if(!reply)return false;
    result=reply.result;
    if(reply.kind!=='fit'||result.phase!=='inline'||result.scales.length!==groups.length)throw new Error('Image inline reply mismatch');
    var scales=result.scales,bad=[],observed=[];
    function applyGroup(group,ratio){
      return group.map(function(probe){
        probe.images.forEach(function(image){image.width*=ratio;image.height*=ratio});applyProbeImages(probe,1);
        var ext=inlineExtents(probe);return [ext.above,ext.below];
      });
    }
    function groupHeight(extents){
      var above=0,below=0;
      extents.forEach(function(ext){above=Math.max(above,ext[0]);below=Math.max(below,ext[1])});
      return above+below;
    }
    groups.forEach(function(group,index){
      var actual=applyGroup(group,scales[index]);observed.push(actual);
      if(groupHeight(actual)>inputs[index].capacity)bad.push(index);
    });
    if(bad.length){
      var corrections=bad.map(function(index){
        return Object.assign({},inputs[index],{verification:{scale:scales[index],extents:observed[index]}});
      });
      reply=await imageExchange(owner,current,{kind:'fit',request:{phase:'inline',groups:corrections}});
      if(!reply)return false;
      if(reply.kind!=='fit'||reply.result.phase!=='inline'||reply.result.scales.length!==bad.length)throw new Error('Image correction reply mismatch');
      bad.forEach(function(index,position){
        var previous=scales[index],next=reply.result.scales[position];
        if(!(previous>0&&next>=0&&next<=previous))throw new Error('Invalid image correction scale');
        var actual=applyGroup(groups[index],next/previous);
        if(groupHeight(actual)>inputs[index].capacity)throw new Error('Native image correction exceeds its available box');
      });
    }
    return current();
  }
"#
    };
}

pub(in crate::paginator) use script;
