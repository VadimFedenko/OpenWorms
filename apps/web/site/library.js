const {text:t, detail} = globalThis.openWormsLocale;

// Read only the blocks needed for visible rows. Header offsets stay file-relative.
const MAX_HEADER = 512 * 1024;
async function metadata(file, decode) {
  async function block(at, size) {
    if (size <= 0 || !Number.isSafeInteger(at+size) || at+size > file.size)
      throw Error(t('web.library_block',{offset:at}));
    return new Uint8Array(await file.slice(at, at+size).arrayBuffer());
  }
  const prefix = new DataView((await block(0,8)).buffer);
  const version = prefix.getUint16(2,true);
  const map = prefix.getUint32(4,true);
  if (prefix.getUint16(0,true)!==0x5741 || version<2 || version>20 || !map)
    throw Error(t('web.library_prefix'));
  const at = 8+map;
  const length = new DataView((await block(at,4)).buffer).getUint32(0,true);
  if (!length || at+4+length>file.size || at+4>0xffffffff) throw Error(t('web.library_header_size'));
  if (length>MAX_HEADER) return t('web.library_large_header',{version});
  return decode(await block(at+4,length), version, at+4);
}

async function saved(value,key='replays') {
  const db = await new Promise((ok,fail)=>{
    const req=indexedDB.open('openworms',1);
    req.onupgradeneeded=()=>req.result.createObjectStore('folders');
    req.onsuccess=()=>ok(req.result);
    req.onerror=()=>fail(req.error);
  });
  return new Promise((ok,fail)=>{
    const store=db.transaction('folders',value?'readwrite':'readonly').objectStore('folders');
    const req=value?store.put(value,key):store.get(key);
    req.onsuccess=()=>ok(req.result);
    req.onerror=()=>fail(req.error);
    db.close();
  });
}

async function* walk(dir, prefix='') {
  for await (const entry of dir.values()) {
    const path=prefix+entry.name;
    if (entry.kind==='directory') yield* walk(entry,path+'/');
    else yield {path, file:()=>entry.getFile()};
  }
}

export function library(load,decode,report,onFolderChange) {
  const el=id=>document.getElementById(id);
  const list=el('library'), rows=el('rows');
  let loaded=false, generation=0, items=[], files=new Map(), first=-1, pending=[], busy=0;
  const height=44;
  function pump() {
    while (busy<4 && pending.length) {
      const {item,row}=pending.shift();
      if (!row.isConnected) continue;
      busy++;
      (async()=>{
        const file=await item.file();
        if (!row.isConnected) return;
        row.children[1].textContent=new Date(file.lastModified).toLocaleDateString(document.documentElement.lang === 'und' ? undefined : document.documentElement.lang);
        item.info ??= await metadata(file,decode);
        row.children[2].textContent=item.info;
      })().catch(e=>row.children[2].textContent=detail(e)).finally(()=>{busy--;pump();});
    }
  }
  function display() {
    const start=Math.floor(list.scrollTop/height);
    if (start===first) return;
    first=start;
    rows.replaceChildren();
    pending=[];
    const visible=Math.ceil(list.clientHeight/height)+1;
    items.slice(start,start+visible).forEach((item,i)=>{
      const row=document.createElement('button');
      row.style.top=(i+start)*height+'px';
      for(const text of [item.path,'','']){
        const span=document.createElement('span');
        span.textContent=text;
        row.append(span);
      }
      row.onclick=()=>load(item.file());
      rows.append(row);
      pending.push({item,row});
    });
    pump();
  }
  async function use(source,game=false) {
    const id=++generation;
    const next=new Map(),replays=[];
    for await(const entry of source){
      if(id!==generation)return false;
      const key=entry.path.toLowerCase();
      if(key.endsWith('.wagame'))replays.push(entry);
      if(key.startsWith('data/')||key.startsWith('user/')){
        if(!next.has(key)||entry.path<next.get(key).path)next.set(key,entry);
      }
    }
    if(id!==generation)return false;
    const current=()=>id===generation;
    const hasArtwork=['gfx0.dir', 'gfx1.dir', 'gfx.dir'].some(name=>next.has('data/gfx/'+name));
    if(game && !hasArtwork) throw Error(t('web.game_missing'));
    if(!await onFolderChange(path=>read(next,path),hasArtwork,current,game) || !current()) return false;
    files=next;
    items=replays.sort((a,b)=>a.path.localeCompare(b.path));
    loaded=true; updateCount();
    list.hidden=!items.length;
    rows.style.height=height*items.length+'px';
    list.scrollTop=0;first=-1;display();
    return true;
  }
  const setup=el('gameSetup'), status=el('gameStatus'), choose=el('gameChoose');
  const reopen=el('gameReopen'), skip=el('gameSkip'), picker=el('gameFiles');
  let previous;
  if(window.showDirectoryPicker) saved(undefined,'game').then(handle=>{
    previous=handle;
    reopen.hidden=!handle;
  }).catch(()=>{});
  async function* gameEntries(handle) {
    if(handle.name.toLowerCase()==='data'){
      yield* walk(handle,'Data/');
      return;
    }
    // The installation may also contain large unrelated projects and build trees.
    for await(const entry of handle.values()){
      if(entry.kind==='directory' && /^(data|user)$/i.test(entry.name))
        yield* walk(entry,entry.name+'/');
    }
  }
  async function connectGame(handle,entries,restore=false){
    choose.disabled=reopen.disabled=skip.disabled=true;
    status.textContent=t('web.game_reading');
    try{
      if(restore && await handle.requestPermission({mode:'read'})!=='granted')
        throw Error(t('web.folder_permission'));
      if(!await use(handle ? gameEntries(handle) : entries,true)) return;
      if(handle){
        previous=handle;
        reopen.hidden=false;
        saved(handle,'game').catch(()=>{});
      }
      setup.close();
    }catch(error){status.textContent=detail(error);}
    finally{
      choose.disabled=reopen.disabled=skip.disabled=false;
      if(status.textContent===t('web.game_reading')) status.textContent='';
    }
  }
  choose.onclick=async()=>{
    if(!window.showDirectoryPicker){picker.click();return;}
    try{await connectGame(await showDirectoryPicker({mode:'read'}));}
    catch(error){if(error.name!=='AbortError')status.textContent=detail(error);}
  };
  picker.onchange=()=>{
    const entries=Array.from(picker.files,file=>({
      path:/^data\//i.test(file.webkitRelativePath) ? file.webkitRelativePath :
        file.webkitRelativePath.split('/').slice(1).join('/'),
      file:async()=>file
    }));
    picker.value='';
    if(entries.length)connectGame(null,entries);
  };
  reopen.onclick=()=>connectGame(previous,null,true);
  skip.onclick=()=>setup.close();
  setup.oncancel=event=>{if(skip.disabled)event.preventDefault();};
  list.onscroll=display;
  el('directory').onchange=e=>{
    const entries=Array.from(e.target.files,f=>({path:f.webkitRelativePath.split('/').slice(1).join('/'),file:async()=>f}));
    if(entries.length) use(entries).catch(report);
    e.target.value='';
  };
  el('folder').onclick=async()=>{
    if(!window.showDirectoryPicker){el('directory').click();return;}
    try{
      const handle=await showDirectoryPicker({mode:'read'});
      if(await use(walk(handle))){
        saved(handle).catch(()=>{});
        el('reopen').hidden=false;
      }
    }catch(e){if(e.name!=='AbortError')report(e);}
  };
  el('fallback').onclick=()=>el('directory').click();
  el('reopen').onclick=async()=>{
    try{
      const handle=await saved();
      if(!handle || await handle.requestPermission({mode:'read'})!=='granted') throw Error(t('web.folder_permission'));
      await use(walk(handle));
    }catch(e){report(e);}
  };
  if(window.showDirectoryPicker)saved().then(h=>el('reopen').hidden=!h).catch(()=>{});
  async function read(entries,path){
    const key=path.replaceAll('\\','/').toLowerCase();
    if(!(key.startsWith('data/') || key.startsWith('user/speech/')) || key.split('/').some(s=>!s||s==='.'||s==='..'||s.includes(':')))return null;
    const entry=entries.get(key);
    if(!entry)return null;
    const file=await entry.file();
    if(file.size>32*1024*1024)throw Error(t('web.resource_size',{path}));
    return new Uint8Array(await file.arrayBuffer());
  }
  function updateCount(){
    if (loaded) el('folderCount').textContent = t('web.folder_count',{replays:items.length,files:files.size});
  }
  return {
    promptGame(minimal){
      status.textContent='';
      skip.textContent=t(minimal?'web.game_skip':'web.game_cancel');
      setup.showModal();
    },
    resource: path=>read(files,path),
    relabel() {
      updateCount();
      for (const item of items) item.info = undefined;
      first=-1;
      display();
    },
  };
}
