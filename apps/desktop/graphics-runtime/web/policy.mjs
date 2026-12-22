// SPDX-License-Identifier: 0BSD
// Narrow portable drawing profile: one bounded, private linear memory and no imports.
export const MAX_BODIES = 64;
export const WORDS = 26;
export async function makeRuntime(bytes, check) {
  check(bytes);
  const compiled=await WebAssembly.compile(bytes);
  if (WebAssembly.Module.imports(compiled).length) throw Error('imports are not allowed');
  const {exports:e}=await WebAssembly.instantiate(compiled,{});
  if (!(e.memory instanceof WebAssembly.Memory) ||
      !['draw','input_ptr','output_ptr'].every(name=>typeof e[name]==='function'))
    throw Error('invalid drawing interface');
  const input=e.input_ptr(), output=e.output_ptr();
  const maxInput=12*MAX_BODIES,maxOutput=4*WORDS*MAX_BODIES;
  const bound=e.memory.buffer.byteLength;
  if (!Number.isInteger(input) || !Number.isInteger(output) || input%4 || output%4 ||
      input<0 || output<0 || input+maxInput>bound || output+maxOutput>bound ||
      Math.max(input,output)<Math.min(input+maxInput,output+maxOutput))
    throw Error('invalid drawing buffers');

  return poses=>{
    const n=poses.length/3;
    if (!Number.isInteger(n) || n<1 || n>MAX_BODIES) throw Error('pose count');
    new Int32Array(e.memory.buffer,input,poses.length).set(poses);
    if (e.draw(n)!==n) throw Error('draw command count');
    const words=new Int32Array(e.memory.buffer,output,n*WORDS).slice();
    for(let i=0;i<words.length;i+=WORDS) {
      if (words[i]!==words[i+24] || words[i+1]!==words[i+25]) throw Error('invalid contour');
      for(let j=0;j<WORDS;j++) {
        const value=words[i+j];
        if (value<-72 || value>72) throw Error('invalid contour');
      }
    }
    return words;
  };
}
