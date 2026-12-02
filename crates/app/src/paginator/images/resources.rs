//! Source-scoped intrinsic metadata and correlated batch exchanges.

macro_rules! script {
    () => {
        concat!(r#"  if(P.imageRevision==null)P.imageRevision=0;
  function imageSourceId(root){
    var value=root&&root.id==='kavi-pages'?'kavi-source:'+root.getAttribute('data-kavi-source'):root&&root.firstChild&&root.firstChild.nodeValue;
    var match=/^kavi-source:([1-9][0-9]*)$/.exec(value||'');
    if(!match)throw new Error('Missing image source identity');
    return match[1];
  }
  async function imageExchange(owner,current,input){
    if(!current())return null;
    var sourceId=owner.sourceId||(owner.token&&owner.token.source)||imageSourceId(owner.scrollRoot||readerHost());
    var revision=owner.token ? owner.token.request+':'+owner.token.epoch :
      (owner.imageRevision||(owner.imageRevision='compat-'+String(++P.imageRevision)));
    owner.imageSequence=(owner.imageSequence||0)+1;
    var packet={source:sourceId,revision:revision,sequence:String(owner.imageSequence),input:input};
    if(input.kind==='table')owner.tablePacket=packet;
"#, image_trace!(exchange_begin), r#"    var reply=await (owner.imageExchange ? owner.imageExchange(packet) : window.kaviImageExchange(packet,current));
"#, image_trace!(exchange_end), r#"    if(!current())return null;
    if(!reply||reply.source!==packet.source||reply.revision!==revision||reply.sequence!==packet.sequence)throw new Error('Image reply owner mismatch');
    if(reply.kind==='error')throw new Error(reply.error);
    return reply;
  }
  function seedImageHeaders(root,headers){
    var sourceId=imageSourceId(root);
    if(!P.imageResources||P.imageResources.source!==sourceId)P.imageResources={source:sourceId,items:new Map()};
    headers.forEach(function(header){
      var url='/kavi-image/'+sourceId+'/'+header.id;
      if(!P.imageResources.items.has(url))P.imageResources.items.set(url,{header:header.dimensions,ready:false});
    });
  }
  async function imageMetadata(owner,current,sourceId,nodes){
    if(!P.imageResources||P.imageResources.source!==sourceId)P.imageResources={source:sourceId,items:new Map()};
    var store=P.imageResources,missing=new Map();
    nodes.forEach(function(node){
      var url=node.getAttribute('src');if(!url)return;
      var match=/^\/kavi-image\/([1-9][0-9]*)\/(0|[1-9][0-9]*)$/.exec(url);
      if(!match||match[1]!==sourceId)throw new Error('Foreign image resource');
      if(!store.items.has(url))missing.set(url,{id:Number(match[2]),node:node});
    });
    var entries=Array.from(missing.entries());
    for(var start=0;start<entries.length;start+=128){
      var batch=entries.slice(start,start+128),reply=await imageExchange(owner,current,{kind:'headers',ids:batch.map(function(entry){return entry[1].id})});
      if(!reply)return false;
      if(reply.kind!=='headers'||reply.dimensions.length!==batch.length)throw new Error('Image header batch mismatch');
      batch.forEach(function(entry,index){store.items.set(entry[0],{header:reply.dimensions[index],ready:false})});
    }
    if(!await waitImages(nodes,current,owner)||!current())return false;
"#, image_trace!(intrinsic_begin), r#"
    nodes.forEach(function(node){
      var record=store.items.get(node.getAttribute('src'));if(!record||record.ready)return;
      var actual=[node.naturalWidth,node.naturalHeight];
      record.dimensions=record.header&&record.header[0]===actual[0]&&record.header[1]===actual[1] ? record.header : actual;
"#, image_trace!(intrinsic_item), r#"
      record.ready=true;
    });
"#, image_trace!(intrinsic_end), r#"
    return true;
  }
  function imageIntrinsic(node){
    var record=P.imageResources&&P.imageResources.items.get(node.getAttribute('src'));
    return record&&record.ready ? record.dimensions : [node.naturalWidth,node.naturalHeight];
  }
"#)
    };
}

pub(in crate::paginator) use script;
