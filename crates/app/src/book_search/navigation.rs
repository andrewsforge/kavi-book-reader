//! Browser geometry/origin capture and presentation of native destinations.
pub(super) const SCRIPT: &str = r"
function modalEpoch(){return window.__kaviActiveModal?.epoch||0;}
function navigationAllowed(epoch){return !window.__kaviActiveModal?.blocked&&epoch===modalEpoch();}
function captureOrigin(s){
  if(s.model.paged){
    const selection=document.getSelection(),node=selection?.anchorNode;
    const selected=node?.parentElement?.closest('#kavi-pages > .kavi-col');
    if(selected&&node.nodeType===3){
      const column=s.model.columns().find(item=>item.col===selected),texts=columnTexts(selected),part=texts.find(item=>item.node===node);
      let unit=selection.anchorOffset;if(unit>0&&/[\uDC00-\uDFFF]/.test(node.data[unit]))unit--;
      const local=part?part.from+unit:null;
      let anchor=local,map=column?.ready.map.find(m=>(m[9]===0||m[9]===1)&&local!==null&&m[7]<=local&&local<m[8]);
      if(!map&&local!==null){
        map=column?.ready.map.filter(m=>(m[9]===0||m[9]===1)&&m[8]===local&&m[7]<m[8]).at(-1);
        if(map){anchor=local-1;if(selection.anchorOffset>0&&/[\uDC00-\uDFFF]/.test(node.data[selection.anchorOffset-1]))anchor--;}
      }
      if(map)return {point:map.slice(0,4),delta:map[9]===0?anchor-map[7]:0,occurrence:map[11]??null};
    }
    const column=s.model.columns()[0],map=column?.ready.map||[];
    const item=map.find(m=>m[0]===0&&(m[9]===0||m[9]===1||m[9]===4))||map.find(m=>m[9]===0||m[9]===1);
    if(item)return {point:item.slice(0,4),occurrence:item[11]??null};
  }else{
    const clip=headerBottom(),walker=document.createTreeWalker(s.root,NodeFilter.SHOW_TEXT);
    for(let node=walker.nextNode();node;node=walker.nextNode()){
      const parent=node.parentElement,id=parent?.getAttribute('data-kavi-node');if(id===null||id===undefined||!node.data.length)continue;
      const range=document.createRange();range.selectNodeContents(node);
      if(!Array.from(range.getClientRects()).some(r=>r.width>0&&r.bottom>clip&&r.top<innerHeight))continue;
      let lo=0,hi=node.data.length-1;
      while(lo<hi){const mid=(lo+hi)>>1;range.setStart(node,mid);range.setEnd(node,mid+1);if(range.getBoundingClientRect().bottom>clip)hi=mid;else lo=mid+1;}
      if(lo>0&&/[\uDC00-\uDFFF]/.test(node.data[lo]))lo--;
      const box=parent.getBoundingClientRect();s.originView={node:parent,offset:clip-box.top,height:box.height};
      return {node:Number(id),child:Array.prototype.indexOf.call(parent.childNodes,node),unit:lo};
    }
    for(const node of s.root.querySelectorAll('[data-kavi-node]')){
      const box=node.getBoundingClientRect();if(box.height&&box.bottom>clip&&box.top<innerHeight){
        s.originView={node,offset:clip-box.top,height:box.height};return {node:Number(node.dataset.kaviNode)};
      }
    }
  }
  throw new Error('No visible search origin');
}
function originHit(s){if(!s.placedOrigin)throw new Error('Native search origin missing');return s.placedOrigin;}
async function placeMatches(s){
  while(current(s)){
    if(!await waitFor(s,()=>modelNow(s)?.mapped))return false;
    s.model=modelNow(s);const signature=s.model.signature,lookup=s.model.lookup;
    if(s.orderSignature===signature&&s.orderLookup===lookup&&s.orderLookupRevision===lookup.revision&&(s.model.paged||!s.domChanged))return true;
    const reply=await lookup({kind:'place_search',session:s.searchSession,origin:s.origin});
    if(!current(s))return false;
    const now=modelNow(s);if(!now?.mapped||now.signature!==signature||now.lookup!==lookup)continue;
    if(!reply||reply.pending){if(!await waitFor(s,()=>true,false))return false;continue;}
    if(reply.error)throw new Error('Native result placement failed');
    const prior=new Map(s.hits.map(hit=>[hit.id,hit]));
    s.hits=reply.hits.map(hit=>Object.assign(prior.get(hit.id)||{},hit));s.hits.sort((a,b)=>compareKey(a.key,b.key));
    s.placedOrigin=reply.origin;s.originKey=reply.origin.key;
    if(!s.model.paged){
      const nodes=new Map(Array.from(s.root.querySelectorAll('[data-kavi-node]'),node=>[Number(node.dataset.kaviNode),node]));
      s.blockNodes=reply.blocks.map((element,block)=>({block,node:nodes.get(element)})).filter(item=>item.node);
      s.domChanged=false;
    }
    s.orderSignature=signature;s.orderLookup=lookup;s.orderLookupRevision=lookup.revision;return true;
  }
  return false;
}
async function reveal(s,hit,epoch){
  if(!navigationAllowed(epoch)||!await placeMatches(s)||!navigationAllowed(epoch))return false;
  if(s.model.paged){
    const page=hit.key[0];
    if(Math.floor(page/(s.model.two?2:1))*(s.model.two?2:1)!==s.model.cur){s.moving=true;try{if(!await s.model.go(page,epoch))return false;}finally{s.moving=false;}}
  }else if(hit.id==='origin'&&s.originView?.node.isConnected){
    const view=s.originView,box=view.node.getBoundingClientRect(),offset=view.offset<0?view.offset:(view.height?view.offset/view.height*box.height:0);
    window.scrollTo(0,Math.max(0,scrollY+box.top+offset-headerBottom()));
  }else{
    const range=domRange(hit.point);if(!range)throw new Error('Native scroll destination missing');
    const box=range.getBoundingClientRect();window.scrollTo(0,Math.max(0,scrollY+box.top-Math.max(12,headerBottom())));
  }
  return current(s);
}
";
