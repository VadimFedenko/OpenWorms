// SPDX-License-Identifier: 0BSD
#include <wasmtime.h>
#include <windows.h>
#include <fcntl.h>
#include <io.h>
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <vector>
#include <algorithm>
extern "C" __declspec(dllimport) int ow_admit(const uint8_t*,size_t);
static constexpr size_t bodies=64, words=26;
static void check(bool valid) {if(!valid)ExitProcess(33);}
static void readBytes(void*dst,size_t bytes){check(fread(dst,1,bytes,stdin)==bytes);}
static void writeBytes(const void*src,size_t bytes){check(fwrite(src,1,bytes,stdout)==bytes);fflush(stdout);}
int main() {
  _setmode(_fileno(stdin),_O_BINARY);_setmode(_fileno(stdout),_O_BINARY);
  uint32_t size=0;readBytes(&size,4);check(size>=8 && size<=65536);
  std::vector<uint8_t> moduleBytes(size);readBytes(moduleBytes.data(),size);
  check(ow_admit(moduleBytes.data(),size)==1);
  auto*config=wasm_config_new();wasmtime_config_consume_fuel_set(config,true);
#ifdef WASMTIME_FEATURE_PARALLEL_COMPILATION
  wasmtime_config_parallel_compilation_set(config,false);
#endif
  wasmtime_config_memory_reservation_set(config,8ull<<20);
  auto*engine=wasm_engine_new_with_config(config);check(engine!=nullptr);
  wasmtime_module_t*module=nullptr;
  check(!wasmtime_module_new(engine,moduleBytes.data(),size,&module));
  auto*store=wasmtime_store_new(engine,nullptr,nullptr);check(store!=nullptr);
  wasmtime_store_limiter(store,8ull<<20,0,1,0,1);
  auto*ctx=wasmtime_store_context(store);
  check(!wasmtime_context_set_fuel(ctx,100000));
  wasmtime_instance_t instance{};wasm_trap_t*trap=nullptr;
  check(!wasmtime_instance_new(ctx,module,nullptr,0,&instance,&trap)&&!trap);
  auto get=[&](const char*name,int kind){
    wasmtime_extern_t item{};
    check(wasmtime_instance_export_get(ctx,&instance,name,strlen(name),&item)&&item.kind==kind);return item;
  };
  auto memory=get("memory",WASMTIME_EXTERN_MEMORY).of.memory;
  auto call=[&](const wasmtime_func_t&fn,const wasmtime_val_t*arg){
    wasmtime_val_t out{};wasm_trap_t*err=nullptr;
    check(!wasmtime_func_call(ctx,&fn,arg,arg?1:0,&out,1,&err)&&!err&&out.kind==WASMTIME_I32);return out.of.i32;
  };
  const auto draw=get("draw",WASMTIME_EXTERN_FUNC).of.func;
  int32_t in=call(get("input_ptr",WASMTIME_EXTERN_FUNC).of.func,nullptr),out=call(get("output_ptr",WASMTIME_EXTERN_FUNC).of.func,nullptr);
  const size_t span=wasmtime_memory_data_size(ctx,&memory);
  check(in>=0&&out>=0&&!(in%4)&&!(out%4)&&size_t(in)+12*bodies<=span&&size_t(out)+4*words*bodies<=span);
  check(size_t(in)+12*bodies<=size_t(out)||size_t(out)+4*words*bodies<=size_t(in));
  writeBytes("R",1);
  for(;;){
    int n=fgetc(stdin);if(n==EOF||n==0)break;check(n>0&&n<=int(bodies));
    readBytes(wasmtime_memory_data(ctx,&memory)+in,size_t(n)*12);
    check(!wasmtime_context_set_fuel(ctx,100000));
    wasmtime_val_t arg{};arg.kind=WASMTIME_I32;arg.of.i32=n;check(call(draw,&arg)==n);
    auto*buffer=wasmtime_memory_data(ctx,&memory)+out;
    for(int r=0;r<n;r++){
      int32_t coords[words];memcpy(coords,buffer+r*words*4,sizeof(coords));
      check(coords[0]==coords[24]&&coords[1]==coords[25]&&std::all_of(coords,coords+words,[](int32_t x){return x>=-72&&x<=72;}));
    }
    writeBytes(buffer,n*words*4);
  }
  wasmtime_store_delete(store);wasmtime_module_delete(module);wasm_engine_delete(engine);return 0;
}
