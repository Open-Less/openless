#include "napi/native_api.h"
#include <cassert>
#include <cstdint>
#include <cstring>
#include <map>
#include <memory>
#include <string>
#include <vector>
#include <iostream>
struct Value { std::string text; bool is_string = true, resolved = false, rejected = false; };
struct Info { std::vector<napi_value> args; };
struct Work { void(*execute)(napi_env,void*); void(*complete)(napi_env,napi_status,void*); void* data; };
struct Env {
 std::vector<std::unique_ptr<Value>> values;
 std::vector<Work*> queued;
 std::map<std::string,Callback> exports;
 bool thrown = false, fail_queue = false, fail_create = false, fail_string = false, fail_promise = false;
 int works = 0;
 napi_value value(std::string text) { values.emplace_back(new Value{std::move(text)}); return values.back().get(); }
 void pump(napi_status status = napi_ok) {
  auto work = queued; queued.clear();
  for (auto* w : work) { w->execute(this,w->data); w->complete(this,status,w->data); }
 }
};
napi_status napi_get_value_string_utf8(napi_env,napi_value v,char* out,size_t n,size_t* len) {
 if (!v || !v->is_string) return napi_generic_failure;
 *len = v->text.size(); if (out) { if (n <= *len) return napi_generic_failure; std::memcpy(out,v->text.c_str(),*len+1); } return napi_ok;
}
napi_status napi_get_cb_info(napi_env,napi_callback_info info,size_t* argc,napi_value* args,napi_value*,void**) {
 size_t n = std::min(*argc,info->args.size()); for(size_t i=0;i<n;i++) args[i]=info->args[i]; *argc=info->args.size(); return napi_ok;
}
napi_status napi_throw_type_error(napi_env e,const char*,const char*) { e->thrown=true; return napi_ok; }
napi_status napi_create_string_utf8(napi_env e,const char* p,size_t n,napi_value* out) { if(e->fail_string) return napi_generic_failure; *out=e->value(std::string(p,n==NAPI_AUTO_LENGTH?std::strlen(p):n)); return napi_ok; }
napi_status napi_create_promise(napi_env e,napi_deferred* d,napi_value* p) { if(e->fail_promise) return napi_generic_failure; *d=*p=e->value(""); return napi_ok; }
napi_status napi_resolve_deferred(napi_env,napi_deferred d,napi_value v) { d->resolved=true; d->text=v->text; return napi_ok; }
napi_status napi_reject_deferred(napi_env,napi_deferred d,napi_value v) { d->rejected=true; d->text=v->text; return napi_ok; }
napi_status napi_create_async_work(napi_env e,napi_value,napi_value,void(*run)(napi_env,void*),void(*done)(napi_env,napi_status,void*),void* data,napi_async_work* w) {
 if(e->fail_create) { return napi_generic_failure; }
 ++e->works; *w=new Work{run,done,data}; return napi_ok;
}
napi_status napi_queue_async_work(napi_env e,napi_async_work w) { if(e->fail_queue) return napi_generic_failure; e->queued.push_back(w); return napi_ok; }
napi_status napi_delete_async_work(napi_env e,napi_async_work w) { --e->works; delete w; return napi_ok; }
napi_status napi_define_properties(napi_env e,napi_value,size_t n,const napi_property_descriptor* p) { for(size_t i=0;i<n;i++) e->exports[p[i].utf8name]=p[i].method; return napi_ok; }
static int created=0, dispatched=0, destroyed=0, freed=0, allocated=0;
static std::string last_frame;
static char* result(const char* text) { ++allocated; size_t n=std::strlen(text)+1; auto* p=new char[n]; std::memcpy(p,text,n); return p; }
extern "C" char* openless_ime_actor_create(const char*) { ++created; return result("{\"ok\":true,\"handle\":\"18446744073709551615\"}"); }
extern "C" char* openless_ime_actor_dispatch_json(const char* h,const char* frame) { assert(std::string(h)=="18446744073709551615"); ++dispatched; last_frame=frame; return result("{\"ok\":true,\"response\":\"opaque\"}"); }
extern "C" char* openless_ime_actor_destroy(const char*) { ++destroyed; return result("{\"ok\":true}"); }
extern "C" char* openless_ime_actor_live_call(const char* op,const char* h,const char* payload) { assert(std::string(op)=="state"); assert(std::string(h)=="1"); last_frame=payload; return result("{\"ok\":true}"); }
extern "C" void openless_free(char* p) { if(p) { ++freed; delete[] p; } }
void RegisterImeActors(napi_env,napi_value);
static napi_value invoke(Env& env,const char* name,std::vector<napi_value> args) { Info info{std::move(args)}; return env.exports.at(name)(&env,&info); }
#ifdef TEST_GENERIC_BRIDGE
static napi_module* registered;
void napi_module_register(napi_module* m) { registered = m; }
napi_status napi_throw_error(napi_env e,const char*,const char*) { e->thrown=true; return napi_ok; }
napi_status napi_create_error(napi_env,napi_value,napi_value msg,napi_value* out) { *out=msg; return napi_ok; }
napi_status napi_get_undefined(napi_env e,napi_value* out) { *out=e->value(""); return napi_ok; }
napi_status napi_is_exception_pending(napi_env,bool* out) { *out=false; return napi_ok; }
napi_status napi_get_and_clear_last_exception(napi_env,napi_value*) { return napi_generic_failure; }
napi_status napi_get_arraybuffer_info(napi_env,napi_value v,void** out,size_t* n) {
 *out=v->text.data(); *n=v->text.size(); return napi_ok;
}
extern "C" char* openless_init(const char*,const char*) { return result("ok"); }
extern "C" char* openless_invoke(const char*,const char*) { return result("ok"); }
extern "C" char* openless_rime_request(const char*,const char*,const char*) { return result("ok"); }
extern "C" void openless_rime_free(char* p) { openless_free(p); }
extern "C" char* openless_feed_pcm(const char*,const uint8_t*,size_t) { return result("ok"); }
static void testBridge() {
 for (auto name : {"invokeAsync", "rimeAsync", "feedPcm"}) {
  Env e; registered->init(&e,nullptr);
  std::vector<napi_value> args{e.value("session"),e.value("ab")};
  if (std::string(name)=="rimeAsync") args.push_back(e.value("arg"));
  e.fail_promise=true; assert(!invoke(e,name,args) && e.thrown); e.fail_promise=false;
  for (bool* failure : {&e.fail_create,&e.fail_queue,&e.fail_string}) {
   *failure=true; assert(invoke(e,name,args)->rejected); *failure=false;
   assert(e.queued.empty() && e.works==0);
  }
  auto p=invoke(e,name,args); e.fail_string=true; e.pump(); e.fail_string=false;
  assert(p->rejected && e.works==0 && allocated==freed);
  p=invoke(e,name,args); e.pump(napi_generic_failure); assert(p->rejected && e.works==0);
  p=invoke(e,name,args); e.pump(); assert(p->resolved && e.works==0 && allocated==freed);
 }
 std::cout << "Generic N-API: promise, string, work creation, queue and completion faults PASS\n";
}
#endif
int main() {
#ifdef TEST_GENERIC_BRIDGE
 testBridge();
#endif
 Env env; RegisterImeActors(&env,nullptr); assert(env.exports.size()==4);
 auto promise=invoke(env,"imeActorCreate",{env.value("{}")});
 assert(created==0 && !promise->resolved); env.pump(); assert(created==1 && promise->resolved && allocated==freed);
 promise=invoke(env,"imeActorLiveCall",{env.value("state"),env.value("1"),env.value("{}")}); assert(!promise->resolved); env.pump(); assert(promise->resolved && allocated==freed);
 auto h=env.value("18446744073709551615"); std::string frame="{\"version\":1,\"request\":\"1\"}";
 promise=invoke(env,"imeActorDispatchJson",{h,env.value(frame)}); assert(dispatched==0); env.pump(); assert(last_frame==frame && promise->resolved && allocated==freed);
 promise=invoke(env,"imeActorDestroy",{h}); env.pump(); assert(destroyed==1 && promise->resolved && allocated==freed);
 env.thrown=false; assert(!invoke(env,"imeActorCreate",{env.value(std::string(257,'x'))})); assert(env.thrown);
 env.thrown=false; assert(!invoke(env,"imeActorDispatchJson",{h,env.value(std::string("a\0b",3))})); assert(env.thrown);
 env.thrown=false; assert(!invoke(env,"imeActorCreate",{})); assert(env.thrown);
 env.fail_create=true; promise=invoke(env,"imeActorCreate",{env.value("{}")}); assert(promise->rejected); env.fail_create=false;
 env.fail_queue=true; promise=invoke(env,"imeActorCreate",{env.value("{}")}); assert(promise->rejected); env.fail_queue=false;
 promise=invoke(env,"imeActorCreate",{env.value("{}")}); env.pump(napi_generic_failure); assert(promise->rejected && allocated==freed);
 for(int i=0;i<64;i++) assert(invoke(env,"imeActorCreate",{env.value("{}")}));
 env.thrown=false; assert(!invoke(env,"imeActorCreate",{env.value("{}")})); assert(env.thrown);
 // Saturating ordinary work cannot starve terminal cleanup.
 promise=invoke(env,"imeActorDestroy",{h}); assert(promise);
 env.pump(); assert(promise->resolved && allocated==freed);
 promise=invoke(env,"imeActorDestroy",{h}); env.pump(); assert(promise->resolved && allocated==freed);
 std::cout << "IME N-API C++ contracts: PASS (async, routing, byte/NUL bounds, error cleanup, 64-job budget, Rust free)\n";
}
