//! Native work requests and directional selection; no browser text matching.
pub(super) const SCRIPT: &str = r"
async function findMatches(s){
  while(current(s)){
    const lookup=window.kaviSourceLookup;if(!lookup||lookup.source!==s.nativeSource)throw new Error('Native search source unavailable');
    const reply=await lookup({kind:'search',session:s.searchSession,query:s.query,whole:s.whole});
    if(!current(s))return false;
    if(reply?.cancelled){s.phase='entry';s.busy=false;status(s,'');return false;}
    if(!reply||reply.error)throw new Error('Native matching failed');
    if(reply.empty){s.phase='entry';s.busy=false;status(s,'');s.ui.input.focus({preventScroll:true});return false;}
    if(reply.scanned)return true;
    // Each reply completes native work; this is not a poll of unchanged state.
  }
  return false;
}
function compareKey(a,b){for(let i=0;i<Math.max(a.length,b.length);i++){const d=(a[i]||0)-(b[i]||0);if(d)return d;}return 0;}
function hitKey(s,hit){return hit.key;}
function choose(s,forward,initial){
  if(!s.hits.length)return null;
  const key=s.selected?s.selected.key:s.originKey;
  if(forward){for(const hit of s.hits){const d=compareKey(hit.key,key);if(d>0||(initial&&d===0))return hit;}}
  else{for(let i=s.hits.length-1;i>=0;i--)if(compareKey(s.hits[i].key,key)<0)return s.hits[i];}
  return null;
}
";
