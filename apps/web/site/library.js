const {text:t, detail} = globalThis.openWormsLocale;

// Read only the blocks needed for visible rows. Header offsets stay file-relative.
const MAX_HEADER = 512 * 1024;
export async function metadata(file, decode) {
  async function block(at, size) {
    if (size <= 0 || !Number.isSafeInteger(at+size) || at+size > file.size)
      throw Error(t('web.library_block',{offset:at}));
    return new Uint8Array(await file.slice(at, at+size).arrayBuffer());
  }
  const prefix = new DataView((await block(0,8)).buffer);
  const version = prefix.getUint16(2,true);
  const map = prefix.getUint32(4,true);
  if (prefix.getUint16(0,false)!==0x5741 || version<2 || version>20 || !map)
    throw Error(t('web.library_prefix'));
  const at = 8+map;
  const length = new DataView((await block(at,4)).buffer).getUint32(0,true);
  if (!length || at+4+length>file.size || at+4>0xffffffff) throw Error(t('web.library_header_size'));
  if (length>MAX_HEADER) return t('web.library_large_header',{version});
  return decode(await block(at+4,length), version, at+4);
}

let database;
function openDatabase() {
  return database ??= new Promise((ok,fail)=>{
    const req=indexedDB.open('openworms',2);
    req.onupgradeneeded=()=>{
      if(!req.result.objectStoreNames.contains('folders'))req.result.createObjectStore('folders');
      req.result.createObjectStore('resources');
    };
    req.onsuccess=()=>{
      req.result.onversionchange=()=>{req.result.close(); database=undefined;};
      ok(req.result);
    };
    req.onerror=()=>fail(req.error);
  });
}

async function transaction(stores,mode,run) {
  const db=await openDatabase();
  return new Promise((ok,fail)=>{
    const tx=db.transaction(stores,mode);
    tx.onabort=()=>fail(tx.error);
    try {
      const request=run(tx);
      tx.oncomplete=()=>ok(request?.result);
    } catch(error) { tx.abort(); fail(error); }
  });
}

export const localData = {
  get: key=>transaction('folders','readonly',tx=>tx.objectStore('folders').get(key)),
  put: (key,value)=>transaction('folders','readwrite',tx=>tx.objectStore('folders').put(value,key)),
  read: path=>transaction('resources','readonly',tx=>tx.objectStore('resources').get(path)),
  replace(handle,id,files) {
    return transaction(['folders','resources'],'readwrite',tx=>{
      const settings=tx.objectStore('folders'), resources=tx.objectStore('resources');
      resources.clear();
      for(const [path,bytes] of files)resources.put(bytes,path);
      settings.put(id,'source');
      settings.delete('game');
      if(handle.getDirectoryHandle) {
        try { settings.put(handle,'game'); }
        catch(error) { if(error.name!=='DataCloneError')throw error; }
      }
    });
  },
  cache(id,path,bytes) {
    return transaction(['folders','resources'],'readwrite',tx=>{
      const source=tx.objectStore('folders').get('source');
      source.onsuccess=()=>{
        if(source.result===id)tx.objectStore('resources').put(bytes,path);
      };
    });
  },
};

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

export function library(onFolderChange, onFolderReady, onMinimal, storage=localData) {
  const el=id=>document.getElementById(id);
  let readGame, audioOnly=false, offerMinimal=false;
  const setup=el('gameSetup'), status=el('gameStatus'), choose=el('gameChoose');
  const reopen=el('gameReopen'), skip=el('gameSkip');
  const nativePicker=typeof window.showDirectoryPicker==='function';
  choose.hidden=!nativePicker;
  let previous, source;
  const restored=Promise.all([storage.get('game'),storage.get('source')]).then(([handle,id])=>{
    previous=handle;
    source=id;
    reopen.hidden=!handle;
  }).catch(()=>{});
  function liveReader(handle,id,pending) {
    const read=gameReader(handle);
    return async path=>{
      let bytes;
      try { bytes=await read(path); }
      catch(error) {
        if(!pending?.active && error.name==='NotAllowedError')return storage.read(path).catch(()=>null);
        throw error;
      }
      if(bytes) {
        if(pending?.active)pending.files.set(path,bytes.slice());
        else storage.cache(id,path,bytes).catch(()=>{});
      }
      return bytes;
    };
  }
  async function restoreReader(){
    await restored;
    if(readGame)return readGame;
    try {
      if(await previous?.queryPermission({mode:'read'})==='granted'){
        // Also upgrade folders saved before resource caching was introduced.
        if(!source){
          source=crypto.randomUUID?.() ?? String(Date.now());
          await storage.put('source',source).catch(()=>{});
        }
        return readGame=liveReader(previous,source);
      }
    }catch{}
    if(source)return readGame=path=>storage.read(path).catch(()=>null);
  }
  async function connectGame(handle,restore=false){
    if(skip.disabled)return;
    choose.disabled=reopen.disabled=skip.disabled=true;
    status.textContent=t('web.game_reading');
    try{
      if(restore && await handle.requestPermission({mode:'read'})!=='granted')
        throw Error(t('web.folder_permission'));
      await restored;
      const id=crypto.randomUUID?.() ?? String(Date.now());
      const pending={active:true,files:new Map()};
      const read=liveReader(handle,id,pending);
      if(!audioOnly && !await onFolderChange(read))return;
      readGame=read;
      previous=handle.getDirectoryHandle?handle:undefined;
      reopen.hidden=!previous;
      source=id;
      pending.active=false;
      await storage.replace(handle,id,pending.files).catch(error=>{
        globalThis.openWormsLocale.preferenceStatus?.(t('notice.preference_not_saved',{error:detail(error)}));
      });
      pending.files.clear();
      if(!audioOnly)onFolderReady();
      if(setup.open)setup.close();
      return true;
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
      const handle=await item?.getAsFileSystemHandle?.().catch(()=>null) ?? entry;
      if(!handle || !(handle.isDirectory || handle.kind==='directory'))throw Error(t('web.game_missing'));
      await connectGame(handle);
    }catch(error){status.textContent=detail(error);}
  };
  reopen.onclick=()=>connectGame(previous,true);
  skip.onclick=()=>{
    if(!audioOnly && offerMinimal)onMinimal();
    setup.close();
  };
  setup.oncancel=event=>{if(skip.disabled)event.preventDefault();};
  return {
    async audioReader(valid){
      if(await restoreReader())return readGame;
      if(!valid() || setup.open)return null;
      audioOnly=true;
      el('gameTitle').textContent=t('web.sound_enable');
      status.textContent='';
      skip.textContent=t('web.game_cancel');
      setup.showModal();
      await new Promise(resolve=>setup.addEventListener('close',resolve,{once:true}));
      audioOnly=false;
      return readGame;
    },
    restoreReader,
    async restoreGame(){
      const read=await restoreReader();
      if(!read)return false;
      try {
        if(await onFolderChange(read)){
          onFolderReady();
          return true;
        }
      }catch{}
      return false;
    },
    promptGame(minimal){
      offerMinimal=minimal;
      el('gameTitle').textContent=t('web.game_title');
      status.textContent='';
      skip.textContent=t(minimal?'web.game_skip':'web.game_cancel');
      setup.showModal();
    },
    resource: async path=>readGame?.(path) ?? null,
  };
}
