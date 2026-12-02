//! Book-styled preview backgrounds and bounded transparency-aware contrast selection.

macro_rules! script {
    () => {
        concat!(r#"  var matteColors={light:'#fdfdfb',dark:'#16181c',book:'transparent'};
  function bookBackdrop(s){
    var reader=s.node.closest('.reader');
    if(!reader) return;
    var content=getComputedStyle(reader),paper=getComputedStyle(reader,'::before');
    var props=['backgroundImage','backgroundSize','backgroundPosition','backgroundRepeat'];
    var colors=[content.backgroundColor,content.color,content.getPropertyValue('--sheet-bg'),
      content.getPropertyValue('--ui-fg'),content.getPropertyValue('--ui-bg')];
    var key=JSON.stringify(colors.concat(props.map(function(p){return paper[p]})));
    if(s.bookBackdrop===key) return;
    s.bookBackdrop=key;
    s.panel.style.backgroundColor=colors[0];s.panel.style.color=colors[1];
    props.forEach(function(p){s.panel.style[p]=paper[p]});
    s.panel.style.setProperty('--preview-panel',colors[2]);
    s.panel.style.setProperty('--preview-fg',colors[3]);
    s.panel.style.setProperty('--preview-bg',colors[4]);
  }
  function backdropLabels(s){
    s.backdrops.setAttribute('aria-label',labels.backdrop);
    s.backdropButtons.forEach(function(button){ button.textContent=labels[button.dataset.backdrop]; });
  }
  function applyBackdrop(s){
    var resolved=s.backdropMode==='auto' ? s.autoBackdrop : s.backdropMode;
    s.picture.style.backgroundColor=matteColors[resolved];
    s.picture.dataset.backdrop=resolved;
    s.backdropButtons.forEach(function(button){
      button.setAttribute('aria-pressed',String(button.dataset.backdrop===s.backdropMode));
    });
  }
  function createBackdrops(s){
    s.backdropMode='auto';s.autoBackdrop='book';s.sample=null;
    s.backdrops=document.createElement('div');s.backdrops.className='image-preview-backdrops';
    s.backdrops.setAttribute('role','group');s.backdropButtons=[];
    ['auto','book','light','dark'].forEach(function(mode){
      var button=document.createElement('button');button.type='button';button.dataset.backdrop=mode;
      button.onclick=function(event){
        event.stopPropagation();
        if(active!==s) return;
        s.backdropMode=mode;applyBackdrop(s);
"#, trace!("backdrop-selected"), r#"      };
      s.backdrops.appendChild(button);s.backdropButtons.push(button);
    });
    backdropLabels(s);s.toolbar.insertBefore(s.backdrops,s.button);applyBackdrop(s);
  }
  function colorLuminance(r,g,b){
    function linear(value){value/=255;return value<=.04045?value/12.92:Math.pow((value+.055)/1.055,2.4)}
    return .2126*linear(r)+.7152*linear(g)+.0722*linear(b);
  }
  function contrast(a,b){return (Math.max(a,b)+.05)/(Math.min(a,b)+.05)}
  function analyzeBackdrop(s){
    var canvas=document.createElement('canvas');
    try{
      var ratio=Math.min(1,128/s.picture.naturalWidth,128/s.picture.naturalHeight);
      canvas.width=Math.max(1,Math.ceil(s.picture.naturalWidth*ratio));
      canvas.height=Math.max(1,Math.ceil(s.picture.naturalHeight*ratio));
      var context=canvas.getContext('2d',{willReadFrequently:true});
      if(!context) throw new Error('Image sampling is unavailable');
      context.drawImage(s.picture,0,0,canvas.width,canvas.height);
      var pixels=context.getImageData(0,0,canvas.width,canvas.height).data;
      var alphaSum=0,luminance=0,transparent=0,visible=0;
      for(var i=0;i<pixels.length;i+=4){
        var alpha=pixels[i+3]/255;
        if(alpha<1) transparent++;
        if(!alpha) continue;
        visible++;alphaSum+=alpha;
        luminance+=alpha*colorLuminance(pixels[i],pixels[i+1],pixels[i+2]);
      }
      s.sample={width:canvas.width,height:canvas.height,transparent:transparent,visible:visible};
      if(transparent && alphaSum){
        var mean=luminance/alphaSum;
        s.autoBackdrop=contrast(mean,colorLuminance(253,253,251))>=contrast(mean,colorLuminance(22,24,28))?'light':'dark';
      } else {s.autoBackdrop='book';}
"#, trace!("backdrop-analyzed"), r#"    }catch(_){
      s.autoBackdrop='light';s.sample={unavailable:true};
"#, trace!("backdrop-unavailable"), r#"    }finally{
      canvas.width=0;canvas.height=0;
    }
    applyBackdrop(s);
  }
"#)
    };
}

pub(super) use script;
