// SPDX-License-Identifier: 0BSD
export class RuntimeHost {
  #worker=new Worker(new URL('./runtime-worker.mjs',import.meta.url),{type:'module'});
  #pending;
  #counter=0;
  #closed=false;

  constructor() {
    this.#worker.onmessage=({data})=>{
      const lookup=this.#pending;
      if (!lookup || lookup.id!==data.id) return;
      clearTimeout(lookup.timeout);
      this.#pending=undefined;
      if (data.error) lookup.reject(Error(data.error));
      else lookup.resolve(data);
    };
    this.#worker.onerror=()=>this.close(Error('graphics worker failed'));
  }

  #call(payload, transfer, deadline) {
    if (this.#closed) return Promise.reject(Error('graphics worker closed'));
    if (this.#pending) return Promise.reject(Error('one graphics batch at a time'));
    const id=++this.#counter;
    return new Promise((resolve,reject)=>{
      const timeout=setTimeout(()=>this.close(Error('graphics wall-time budget')),deadline);
      this.#pending={id,resolve,reject,timeout};
      this.#worker.postMessage({id,...payload},transfer);
    });
  }

  load(program, deadline=4000) {
    const data=program.slice();
    return this.#call({program:data.buffer},[data.buffer],deadline);
  }

  draw(poses,key,deadline=60) {
    const data=poses.slice();
    return this.#call({poses:data.buffer,key},[data.buffer],deadline);
  }

  close(reason=Error('graphics worker closed')) {
    if(this.#closed)return;
    this.#closed=true;
    this.#worker.terminate();
    const pending=this.#pending;
    this.#pending=undefined;
    if(pending){
      clearTimeout(pending.timeout);
      pending.reject(reason);
    }
  }
}

export function accepts(expected, received) {
  return ['session','generation','request'].every(field=>expected[field]===received[field]);
}
