  function fixedMode(){ return !!pag().fixed; }
  function zoom(){ return window.__kaviPdfZoom || {}; }
  function zoomIsFit(){ var z=zoom();return !z.isFit || z.isFit(); }
  function firstFixedPointer(){
    var out=null;
    fixedPointers.forEach(function(value,key){if(!out)out={id:key,p:value};});
    return out;
  }
  function fixedPointerPair(){
    var pair=[];
    fixedPointers.forEach(function(value){if(pair.length<2)pair.push(value);});
    return pair.length===2?pair:null;
  }
  function cancelSelectingNow(){
    selectionEpoch+=1;
    if(!selecting)return;
    selecting=false;
    if(window.__kaviPdfText?.disable)window.__kaviPdfText.disable();
    if(window.__kaviPdfCache?.endSelecting)window.__kaviPdfCache.endSelecting();
  }
  function beginPanningAt(x,y){
    var cache=window.__kaviPdfCache,z=zoom();
    if(!cache?.beginPanning||!z.panStart||zoomIsFit())return false;
    if(!cache.beginPanning())return false;
    z.panStart(x,y);panning=true;return true;
  }
  function endPanning(){
    if(!panning)return;
    panning=false;
    if(zoom().panEnd)zoom().panEnd();
    if(window.__kaviPdfCache?.endPanning)window.__kaviPdfCache.endPanning();
  }
  function endPinching(){
    if(!pinching)return;
    pinching=false;
    if(zoom().pinchEnd)zoom().pinchEnd();
    if(window.__kaviPdfCache?.endPinching)window.__kaviPdfCache.endPinching();
  }
  // Dropped secondary pointer-up events must not retain a phantom pinch or pan.
  function resetFixedInteraction(){
    fixedPointers.clear();
    if(pinching&&zoom().pinchCancel)zoom().pinchCancel();
    if(panning&&zoom().panEnd)zoom().panEnd();
    pinching=false;panning=false;pinchGesture=false;pointerId=null;
    var cache=window.__kaviPdfCache;
    if(cache){if(cache.endPinching)cache.endPinching();if(cache.endPanning)cache.endPanning();}
  }
  function beginSelecting(){
    var cache=window.__kaviPdfCache,text=window.__kaviPdfText;
    if(window.__kaviActiveModal?.blocked||!cache?.beginSelecting||!text?.enable||!text.anchorAt)return false;
    if(!cache.beginSelecting())return false;
    if(!text.enable()||!text.anchorAt(tapX,tapY)){
      if(text.disable)text.disable();if(cache.endSelecting)cache.endSelecting();return false;
    }
    selectionEpoch+=1;selecting=true;return true;
  }
  function endSelectingSoon(){
    if(!selecting)return false;
    selecting=false;
    var expected=++selectionEpoch,cache=window.__kaviPdfCache,text=window.__kaviPdfText;
    setTimeout(function(){
      if(expected!==selectionEpoch)return;
      if(cache?.endSelecting)cache.endSelecting();
      if(text?.disable)text.disable();
    },0);
    return true;
  }
  function startSelectTimer(){
    clearSelectTimer();
    if(!fixedMode())return;
    var expected=window.__kaviActiveModal?.epoch||0;
    selectTimer=setTimeout(function(){
      selectTimer=null;
      if(window.__kaviActiveModal?.blocked||(window.__kaviActiveModal?.epoch||0)!==expected)return;
      if(tapOn&&!captured&&fixedMode())beginSelecting();
    },selectDelay);
  }
