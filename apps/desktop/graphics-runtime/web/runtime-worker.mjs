// SPDX-License-Identifier: 0BSD
import {makeRuntime} from './policy.mjs';
let invoke;
let admission;
self.onmessage = async ({data:{id,program,poses,key}}) => {
  try {
    if (program) {
      admission ??= import('./admission/openworms_graphics_admission.js').then(async module => {
        await module.default();
        return module.graphics_preflight;
      });
      invoke = await makeRuntime(new Uint8Array(program), await admission);
      self.postMessage({id});
    } else {
      const result = invoke(new Int32Array(poses));
      self.postMessage({id,key,result:result.buffer}, [result.buffer]);
    }
  } catch (error) {
    self.postMessage({id,error: error instanceof Error ? error.message : String(error)});
  }
};
