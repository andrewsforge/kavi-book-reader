//! Source-owned paint for the existing scroll-position channel.

/// Native timelines own extent/position changes; other engines reuse browser
/// geometry in one event-coalesced frame, without text traversal or native reports.
pub(super) const SCRIPT: &str = r"
var kaviScrNative=CSS.supports('animation-timeline','scroll(root block)'),kaviScrFrame=0;
function kaviScrProgressHost(){
  var header=document.querySelector('.reader.scroll .reader-header'),root=document.querySelector('.reader.scroll .viewport .page');
  return header?.dataset.kaviSource===kaviScrId && root?.firstChild?.nodeValue==='kavi-source:'+kaviScrId ? header.querySelector('.rh-progress') : null;
}
function kaviScrPaint(){
  var bar=kaviScrProgressHost();
  if(!bar)return;
  if(kaviScrNative){if(bar.dataset.kaviScrollReady!=='true')bar.dataset.kaviScrollReady='true';return;}
  if(kaviScrFrame)return;
  kaviScrFrame=requestAnimationFrame(function(){
    kaviScrFrame=0;
    var bar=kaviScrProgressHost(),scroller=document.scrollingElement;
    if(!bar || !scroller || !(scroller.clientHeight>0))return;
    var extent=scroller.scrollHeight-scroller.clientHeight;
    var fraction=extent>0 ? Math.max(0,Math.min(1,window.scrollY/extent)) : 1;
    var transform='scaleX('+fraction+')';
    if(bar.style.transform!==transform)bar.style.transform=transform;
  });
}
function kaviScrPaintStop(){
  if(kaviScrFrame)cancelAnimationFrame(kaviScrFrame);
  var bar=kaviScrProgressHost();
  if(bar){delete bar.dataset.kaviScrollReady;bar.style.removeProperty('transform');}
  if(window.__kaviScrollProgress===kaviScrPaint)delete window.__kaviScrollProgress;
}
window.__kaviScrollProgress=kaviScrPaint;
";
