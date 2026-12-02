//! DOM range application for native-supplied semantic text-node locations.
pub(super) const SCRIPT: &str = r#"
function domRange(point){
  if(!point)return null;
  const parent=document.querySelector('.reader.scroll .viewport .page [data-kavi-node="'+point[0]+'"]');
  const node=parent?.childNodes[point[1]];
  if(!node||node.nodeType!==3)return null;
  const range=document.createRange();range.setStart(node,Math.min(point[2],node.data.length));range.setEnd(node,Math.min(point[3],node.data.length));return range;
}
"#;
