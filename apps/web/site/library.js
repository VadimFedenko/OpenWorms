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

// Resolve only paths requested by the replay, graphics or sound module.
// Dropped folders expose FileSystemDirectoryEntry even without showDirectoryPicker.
export function gameReader(root) {
  const dataOnly=root.name.toLowerCase()==='data';
  let tail=Promise.resolve();
  async function read(path) {
    const parts=path.replaceAll('\\','/').split('/');
    if(parts.some(part=>!part || part==='.' || part==='..' || /[:\0]/.test(part)))return null;
    const base=parts[0].toLowerCase();
    if(base==='data'){
      if(dataOnly)parts.shift();
    }else if(dataOnly || base!=='user' || parts[1]?.toLowerCase()!=='speech')return null;
    const name=parts.pop();
    if(!name)return null;
    let file;
    try{
      if(root.getDirectoryHandle){
        let dir=root;
        for(const part of parts)dir=await dir.getDirectoryHandle(part);
        file=await (await dir.getFileHandle(name)).getFile();
      }else{
        const relative=[...parts,name].join('/');
        const entry=await new Promise((ok,fail)=>root.getFile(relative,{create:false},ok,fail));
        file=await new Promise((ok,fail)=>entry.file(ok,fail));
      }
    }catch(error){
      if(error.name==='NotFoundError' || error.name==='TypeMismatchError')return null;
      throw error;
    }
    if(file.size>32*1024*1024)throw Error(t('web.resource_size',{path}));
    return new Uint8Array(await file.arrayBuffer());
  }
  return path=>{
    const result=tail.then(()=>read(path));
    tail=result.catch(()=>{});
    return result;
  };
}

export function library(load,decode,report,onFolderChange) {
  const el=id=>document.getElementById(id);
  const list=el('library'), rows=el('rows');
  let readGame=async()=>null, loaded=false, items=[], first=-1, pending=[], busy=0;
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
  function showReplays(replays) {
    items=replays.sort((a,b)=>a.path.localeCompare(b.path));
    loaded=true; updateCount();
    list.hidden=!items.length;
    rows.style.height=height*items.length+'px';
    list.scrollTop=0;first=-1;display();
    return true;
  }
  const setup=el('gameSetup'), status=el('gameStatus'), choose=el('gameChoose');
  const reopen=el('gameReopen'), skip=el('gameSkip');
  const nativePicker=typeof window.showDirectoryPicker==='function';
  choose.hidden=!nativePicker;
  let previous;
  if(window.showDirectoryPicker) saved(undefined,'game').then(handle=>{
    previous=handle;
    reopen.hidden=!handle;
  }).catch(()=>{});
  async function connectGame(handle,restore=false){
    if(skip.disabled)return;
    choose.disabled=reopen.disabled=skip.disabled=true;
    status.textContent=t('web.game_reading');
    try{
      if(restore && await handle.requestPermission({mode:'read'})!=='granted')
        throw Error(t('web.folder_permission'));
      const read=gameReader(handle);
      if(!await onFolderChange(read))return;
      readGame=read;
      if(handle.getDirectoryHandle){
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
    try{await connectGame(await showDirectoryPicker({mode:'read'}));}
    catch(error){if(error.name!=='AbortError')status.textContent=detail(error);}
  };
  setup.ondragover=event=>{event.preventDefault();event.dataTransfer.dropEffect='copy';};
  setup.ondrop=async event=>{
    event.preventDefault();
    event.stopPropagation();
    if(skip.disabled)return;
    try{
      const item=event.dataTransfer.items[0];
      const entry=item?.webkitGetAsEntry?.();
      const handle=entry?.isDirectory ? entry : await item?.getAsFileSystemHandle?.();
      if(!handle || !(handle.isDirectory || handle.kind==='directory'))throw Error(t('web.game_missing'));
      await connectGame(handle);
    }catch(error){status.textContent=detail(error);}
  };
  reopen.onclick=()=>connectGame(previous,true);
  skip.onclick=()=>setup.close();
  setup.oncancel=event=>{if(skip.disabled)event.preventDefault();};
  list.onscroll=display;
  // Listing recordings is a separate, explicit action. Never descend into subfolders.
  async function listReplays(handle){
    const replays=[];
    for await(const entry of handle.values()){
      if(entry.kind==='file' && /\.wagame$/i.test(entry.name))
        replays.push({path:entry.name,file:()=>entry.getFile()});
    }
    showReplays(replays);
  }
  el('folder').hidden=!nativePicker;
  el('folder').onclick=async()=>{
    try{
      const handle=await showDirectoryPicker({mode:'read'});
      await listReplays(handle);
      saved(handle).catch(()=>{});
      el('reopen').hidden=false;
    }catch(e){if(e.name!=='AbortError')report(e);}
  };
  el('reopen').onclick=async()=>{
    try{
      const handle=await saved();
      if(!handle || await handle.requestPermission({mode:'read'})!=='granted') throw Error(t('web.folder_permission'));
      await listReplays(handle);
    }catch(e){report(e);}
  };
  if(nativePicker)saved().then(h=>el('reopen').hidden=!h).catch(()=>{});
  function updateCount(){
    if (loaded) el('folderCount').textContent = t('web.folder_count',{replays:items.length});
  }
  return {
    promptGame(minimal){
      status.textContent='';
      skip.textContent=t(minimal?'web.game_skip':'web.game_cancel');
      setup.showModal();
    },
    resource: path=>readGame(path),
    relabel() {
      updateCount();
      for (const item of items) item.info = undefined;
      first=-1;
      display();
    },
  };
}
