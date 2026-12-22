const {text:t,detail} = globalThis.openWormsLocale;

// SPDX-License-Identifier: 0BSD
// The byte layout and shader are shared with ow-render. A frame never retains
// a view of Wasm memory after the next call into the player.
const align = size => Math.ceil(size / 4) * 4;
const black = {r:0,g:0,b:0,a:1};

async function shader(device,code,format) {
  device.pushErrorScope('validation');
  let module;
  let validation;
  try {
    module=device.createShaderModule({code});
  } finally {
    validation=device.popErrorScope();
  }
  const error=await validation;
  if(error)throw Error(t('web.gpu_shader',{error:detail(error)}));
  const blend={
    color:{operation:'add',srcFactor:'src-alpha',dstFactor:'one-minus-src-alpha'},
    alpha:{operation:'add',srcFactor:'one',dstFactor:'one-minus-src-alpha'}
  };
  return device.createRenderPipelineAsync({
    layout:'auto',vertex:{module,entryPoint:'vertex'},
    fragment:{module,entryPoint:'pixel',targets:[{format,blend}]}
  });
}

export async function connect(canvas,code,lost) {
  const adapter=await navigator.gpu?.requestAdapter();
  if(!adapter || adapter.limits.maxStorageBuffersPerShaderStage<4)
    throw Error(t('web.gpu_fallback'));
  const device=await adapter.requestDevice();
  try {
    const format=navigator.gpu.getPreferredCanvasFormat();
    const context=canvas.getContext('webgpu');
    if(!context)throw Error(t('web.gpu_canvas_unavailable'));
    const pipeline=await shader(device,code,format);
    const gpu=new Renderer(canvas,context,format,device,pipeline);
    device.lost.then(info=>lost(gpu,info.message||'Device lost'));
    device.onuncapturederror=e=>lost(gpu,e.error.message);
    return gpu;
  } catch(e) {device.destroy();throw e;}
}

class Renderer {
  constructor(canvas,context,format,device,pipeline) {
    Object.assign(this,{canvas,context,format,device,pipeline});
    this.buffers=[];
    this.size='';
  }
  close() {
    this.device.destroy();
  }
  resize() {
    const {width,height}=this.canvas;
    const size=width+'x'+height;
    if(this.size===size)return;
    const {device,format}=this;
    if(Math.max(width,height)>device.limits.maxTextureDimension2D)throw Error(t('web.gpu_canvas_size'));
    this.context.configure({device,format,alphaMode:'opaque',usage:GPUTextureUsage.RENDER_ATTACHMENT|GPUTextureUsage.COPY_SRC});
    this.previous?.destroy();
    this.previous=device.createTexture({size:[width,height],format,usage:GPUTextureUsage.TEXTURE_BINDING|GPUTextureUsage.COPY_DST});
    this.size=size;
  }
  buffer(i,size) {
    const uniform=i===0;
    const max=Math.min(this.device.limits.maxBufferSize,uniform?this.device.limits.maxUniformBufferBindingSize:this.device.limits.maxStorageBufferBindingSize);
    const bytes=Math.max(i===1?48:4,align(size));
    if(bytes>max)throw Error(t('web.gpu_storage'));
    if(!this.buffers[i]||this.buffers[i].size<bytes){
      this.buffers[i]?.destroy();
      this.buffers[i]=this.device.createBuffer({size:Math.min(max,2**Math.ceil(Math.log2(bytes))),
        usage:GPUBufferUsage.COPY_DST|(uniform?GPUBufferUsage.UNIFORM:GPUBufferUsage.STORAGE)});
    }
    return this.buffers[i];
  }
  draw(viewer,memory,now) {
    this.resize();
    const {width,height}=this.canvas;
    const data=viewer.record_gpu(width,height,now);
    const sampleEnd=data.at(-1);
    const [terrainId,baseId,atlasId]=data.subarray(sampleEnd,sampleEnd+3);
    const count=data[8];
    const {device,pipeline,previous}=this;
    const queue=device.queue;
    const upload=(buffer,offset,bytes)=>{
      if(!bytes.length)return;
      if(bytes.length%4){
        const tmp=new Uint8Array(align(bytes.length));
        tmp.set(bytes);bytes=tmp;
      }
      queue.writeBuffer(buffer,offset,bytes);
    };
    const part=i=>new Uint8Array(memory.buffer,data[21+i*2]>>>0,data[22+i*2]>>>0);
    const globals=data.subarray(0,20);
    const commands=part(0),terrain=part(1),masks=part(2),images=part(3),atlas=part(4);
    if(commands.length!==count*48)throw Error(t('web.gpu_command_size'));
    const buffers=[80,commands.length,align(terrain.length)+masks.length,images.length,atlas.length].map((n,i)=>this.buffer(i,n));
    queue.writeBuffer(buffers[0],0,globals);
    upload(buffers[1],0,commands);
    // IDs are local to the viewer. Reallocation also discards the old contents.
    const sameViewer=this.viewer===viewer;
    const retained=sameViewer&&this.terrainBuffer===buffers[2];
    if(!retained || (this.terrainId!==terrainId && this.terrainId!==baseId)){
      upload(buffers[2],0,terrain);
    }else if(this.terrainId!==terrainId){
      for(let i=sampleEnd+3;i<data.length-1;i+=2){
        upload(buffers[2],data[i],terrain.subarray(data[i],data[i+1]));
      }
    }
    upload(buffers[2],align(terrain.length),masks);
    upload(buffers[3],0,images);
    // The atlas only grows within a generation.
    const prefix=sameViewer&&this.atlasBuffer===buffers[4]&&this.atlasId===atlasId
      ? this.atlasBytes : 0;
    upload(buffers[4],prefix,atlas.subarray(prefix));
    this.viewer=viewer;
    this.terrainBuffer=buffers[2];
    this.terrainId=terrainId;
    this.atlasBuffer=buffers[4];
    this.atlasId=atlasId;
    this.atlasBytes=atlas.length;
    const entries=buffers.map((buffer,i)=>({binding:i===4?5:i,resource:{buffer}}));
    entries.push({binding:4,resource:previous.createView()});
    const group=device.createBindGroup({layout:pipeline.getBindGroupLayout(0),entries});
    const target=this.context.getCurrentTexture();
    const view=target.createView(), encoder=device.createCommandEncoder();
    let start=0,clear=true;
    const pass=(instances,first)=>{
      const draw=encoder.beginRenderPass({colorAttachments:[{view,loadOp:clear?'clear':'load',storeOp:'store',clearValue:black}]});
      draw.setPipeline(pipeline);
      draw.setBindGroup(0,group);
      draw.draw(6,instances,0,first);
      draw.end();
      clear=false;
    };
    const flush=stop=>{
      if(stop<start||stop>count)throw Error(t('web.gpu_sample'));
      if(stop>start || clear)pass(stop-start,start);
      start=stop;
    };
    for(let i=31;i<sampleEnd;i+=5){
      const [stop,x,y,w,h]=data.subarray(i,i+5);
      flush(stop);
      const left=Math.ceil(x*width/data[0]),top=Math.ceil(y*height/data[1]);
      const size=[Math.ceil((x+w)*width/data[0])-left,Math.ceil((y+h)*height/data[1])-top];
      const origin=[left,top];
      encoder.copyTextureToTexture({texture:target,origin},{texture:previous,origin},size);
    }
    flush(count);
    queue.submit([encoder.finish()]);
  }
}
