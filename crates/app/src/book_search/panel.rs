//! Search-entry and directional controls owned by the active reader session.

pub(super) const SCRIPT: &str = r"
function panel(s){
  const root=document.createElement('div');root.className='book-search-ui book-search-entry';root.setAttribute('role','search');root.setAttribute('aria-label',s.labels.title);
  const form=document.createElement('form'),input=document.createElement('input');
  input.type='search';input.placeholder=s.labels.placeholder;input.setAttribute('aria-label',s.labels.placeholder);input.autocomplete='off';
  const toggle=document.createElement('div');toggle.className='book-search-toggle';
  const substring=document.createElement('button'),phrase=document.createElement('button');
  substring.type=phrase.type='button';substring.textContent=s.labels.substring;phrase.textContent=s.labels.phrase;
  function mode(whole){s.whole=whole;substring.setAttribute('aria-pressed',String(!whole));phrase.setAttribute('aria-pressed',String(whole));}
  substring.onclick=()=>mode(false);phrase.onclick=()=>mode(true);mode(false);toggle.append(substring,phrase);
  const run=document.createElement('button');run.type='submit';run.textContent=s.labels.run;run.disabled=true;
  input.oninput=()=>{run.disabled=!input.value.trim();};form.onsubmit=e=>{e.preventDefault();submit(s);};form.append(input,toggle,run);
  const nav=document.createElement('div');nav.className='book-search-directions';nav.hidden=true;
  function arrow(direction,label){
    const button=document.createElement('button');button.type='button';button.title=label;button.setAttribute('aria-label',label);
    const svg=document.createElementNS('http://www.w3.org/2000/svg','svg'),path=document.createElementNS('http://www.w3.org/2000/svg','path');
    svg.setAttribute('viewBox','0 0 32 32');svg.setAttribute('aria-hidden','true');
    path.setAttribute('d',direction<0?'M22 5L7 16l15 11Z':'M10 5l15 11-15 11Z');svg.append(path);button.append(svg);
    button.onclick=()=>step(s,direction);return button;
  }
  const previous=arrow(-1,s.labels.previous),next=arrow(1,s.labels.next);nav.append(previous,next);
  const status=document.createElement('div');status.className='book-search-status';status.setAttribute('role','status');status.setAttribute('aria-live','polite');
  root.append(form,nav,status);s.reader.append(root);s.ui={root,form,input,nav,previous,next,status};positionPanel(s);
}
function hideKeyboard(s){
  if(!s.ui?.input.isConnected)return;
  s.ui.input.blur();
  if(s.channel)s.channel.send('hide-keyboard');
}
function status(s,key){
  if(!s.ui)return;s.status=key;s.ui.status.textContent=key?s.labels[key]:'';
  s.ui.form.hidden=s.phase!=='entry';s.ui.nav.hidden=s.phase==='entry';
  s.ui.root.classList.toggle('book-search-entry',s.phase==='entry');
  const busy=s.phase!=='results'||s.busy||!s.hits.length;
  s.ui.previous.disabled=busy;s.ui.next.disabled=busy;positionPanel(s);
}
";
