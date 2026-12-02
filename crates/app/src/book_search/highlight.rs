//! Layout-neutral browser highlights over the current visible text ranges.

pub(super) const SCRIPT: &str = r"
function clippedRects(range,clip){
  if(!range)return [];
  const box=clip.getBoundingClientRect(),out=[];
  for(const r of range.getClientRects()){
    const left=Math.max(0,box.left,r.left),right=Math.min(innerWidth,box.right,r.right);
    const top=Math.max(0,box.top,r.top),bottom=Math.min(innerHeight,box.bottom,r.bottom);
    if(right>left&&bottom>top)out.push({left,right,top,bottom,width:right-left,height:bottom-top});
  }
  return out;
}
function columnTexts(col){
  const texts=[],walker=document.createTreeWalker(col,NodeFilter.SHOW_TEXT);let at=0;
  for(let node=walker.nextNode();node;node=walker.nextNode()){texts.push({node,from:at});at+=node.data.length;}
  return texts;
}
function columnRange(texts,from,to){
  const find=(offset,end)=>{let lo=0,hi=texts.length-1;while(lo<hi){const mid=(lo+hi+1)>>1;if(texts[mid].from<offset||(!end&&texts[mid].from===offset))lo=mid;else hi=mid-1;}return texts[lo];};
  if(!texts.length||to<=from)return null;
  const start=find(from,false),end=find(to,true),r=document.createRange();
  r.setStart(start.node,Math.min(start.node.data.length,from-start.from));r.setEnd(end.node,Math.min(end.node.data.length,to-end.from));
  return r;
}
async function paint(s){
  if(!current(s)||s.phase!=='results')return;
  const signature=s.model.signature,lookup=s.model.lookup,revision=lookup.revision,columns=s.model.paged?s.model.columns():[],visible=[];
  if(!s.model.paged){
    let lo=0,hi=s.blockNodes.length;
    while(lo<hi){const mid=(lo+hi)>>1;if(s.blockNodes[mid].node.getBoundingClientRect().bottom<=0)lo=mid+1;else hi=mid;}
    for(let i=lo;i<s.blockNodes.length;i++){const item=s.blockNodes[i];if(item.node.getBoundingClientRect().top>=innerHeight)break;visible.push(item.block);}
  }
  const reply=await s.model.lookup({kind:'paint_search',session:s.searchSession,columns:columns.map(c=>({page:c.page,map:c.ready.map.map(m=>m.slice(0,10))})),visible});
  if(!current(s))return;
  const changed=()=>{const now=modelNow(s);return !now?.lookup||now.signature!==signature||now.lookup!==lookup||now.lookup.revision!==revision;};
  if(!reply&&!changed()){if(!await waitFor(s,changed))return;}
  if(changed()){s.pendingRefresh=true;return;}
  if(s.model.paged&&columns.some(c=>!c.col.isConnected||c.col.kaviPage!==c.ready)){s.pendingRefresh=true;return;}
  if(reply.error)throw new Error('Native highlighting failed');
  const ranges=[],selected=[];
  if(s.model.paged){
    for(const page of reply.pages){
      const column=columns.find(c=>c.page===page.page);if(!column)continue;
      const texts=columnTexts(column.col);
      for(const [id,from,to] of page.ranges){const range=columnRange(texts,from,to),rects=clippedRects(range,column.col);if(rects.length){ranges.push(range);if(s.selected?.id===id)selected.push(...rects);}}
    }
  }else{
    for(const hit of reply.scroll)for(const point of hit.parts){const range=domRange(point),rects=clippedRects(range,s.root);if(rects.length){ranges.push(range);if(s.selected?.id===hit.id)selected.push(...rects);}}
  }
  CSS.highlights.set('kavi-book-search',new Highlight(...ranges));s.rects=selected;positionPanel(s);
}
function headerBottom(){return Math.max(0,document.querySelector('.reader-header')?.getBoundingClientRect().bottom||0);}
function positionPanel(s){
  const ui=s.ui;if(!ui?.root.isConnected)return;
  const top=headerBottom()+6,viewport=window.visualViewport;
  ui.root.style.maxWidth=Math.max(0,(viewport?.width||innerWidth)-16)+'px';
  if(s.phase==='entry'){
    ui.root.style.left='50%';ui.root.style.top=top+'px';ui.root.style.transform='translateX(-50%)';return;
  }
  ui.root.style.transform='none';
  const box=ui.root.getBoundingClientRect(),w=box.width,h=box.height;
  const points=[[innerWidth-w-12,top],[12,top],[innerWidth-w-12,innerHeight-h-12],[12,innerHeight-h-12]];
  for(const r of s.rects||[]){points.push([r.right+6,r.top],[r.left-w-6,r.top],[r.left,r.bottom+6],[r.left,r.top-h-6]);}
  let best=points[0],cost=Infinity;
  for(const [x,y] of points){
    if(x<8||y<top||x+w>innerWidth-8||y+h>innerHeight-8)continue;
    let overlap=0;for(const r of s.rects||[])overlap+=Math.max(0,Math.min(x+w,r.right)-Math.max(x,r.left))*Math.max(0,Math.min(y+h,r.bottom)-Math.max(y,r.top));
    if(overlap<cost){cost=overlap;best=[x,y];if(!overlap)break;}
  }
  ui.root.style.left=best[0]+'px';ui.root.style.top=best[1]+'px';
}
";
