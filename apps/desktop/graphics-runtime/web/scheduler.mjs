// SPDX-License-Identifier: 0BSD
import {RuntimeHost, accepts} from './runtime-host.mjs';

// Each runner owns one in-flight job and a replaceable latest scene.
export class Program {
  constructor(handlers) {
    this.host = new RuntimeHost();
    this.handlers = handlers;
    this.serial = 0;
    this.ready = false;
  }
  async load(bytes) {
    await this.host.load(bytes, 4000);
    this.ready = true;
  }
  frame(frame) {
    if (!this.ready || this.closed) return;
    if (this.busy) { this.latest = frame; return; }
    this.busy = true;
    const key = {...frame.key, request: ++this.serial};
    const draw = frame.poses.length
      ? this.host.draw(frame.poses, key, 1000)
      : Promise.resolve({key,result:new ArrayBuffer(0)});
    draw.then(reply => {
      if (!this.closed && accepts(key, reply.key))
        this.handlers.result(this,frame,new Int32Array(reply.result));
    }).catch(error => {
      if (!this.closed) this.handlers.failure(this,error);
      this.close();
    }).finally(() => {
      this.busy = false;
      const next = this.latest;
      this.latest = null;
      if (next) this.frame(next);
    });
  }
  close() {
    this.closed = true;
    this.latest = null;
    this.host.close();
  }
}
