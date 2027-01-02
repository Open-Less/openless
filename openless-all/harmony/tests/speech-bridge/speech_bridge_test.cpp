// speech-bridge portable test for REAL ime_actor_napi.cpp (old original vs patched copy).
// Links the actual adapter + stub napi + synthetic Rust C-ABI returning a 36B UUID handle,
// matching runtime: app/crates/openless-core/src/ime_sixteen/runtime.rs speech_create
// (uuid::Uuid::new_v4().to_string(), 36B). Whitelist under test = the 16 full names in
// runtime::call (speech_create..speech_poll incl. speech_stop/speech_event).
// Live args[0] must be read once: this stub counts napi_get_value_string_utf8 calls on
// each string value and asserts the live op value is read exactly twice by ReadBounded
// internals of a single read (size probe + copy = 2 calls), never re-read for call->first.
#include <napi/native_api.h>
#include <cstring>
#include <iostream>
#include <map>
#include <memory>
#include <string>
#include <vector>
#include <algorithm>

struct Value { std::string text; bool is_string = true, resolved = false, rejected = false; int reads = 0; };
struct Info { std::vector<napi_value> args; };
struct Work { void(*execute)(napi_env,void*); void(*complete)(napi_env,napi_status,void*); void* data; };
struct Env {
 std::vector<std::unique_ptr<Value>> values; std::vector<Work*> queued;
 std::map<std::string,Callback> exports; bool thrown = false;
 napi_value value(std::string t){ values.emplace_back(new Value{std::move(t)}); return values.back().get(); }
 void pump(napi_status s=napi_ok){ auto w=queued; queued.clear(); for(auto*x:w){x->execute(this,x->data); x->complete(this,s,x->data);} }
};
// stub napi (byte-length semantics like real napi); counts reads per Value
napi_status napi_get_value_string_utf8(napi_env,napi_value v,char* out,size_t n,size_t* len){
 if(!v||!v->is_string) return napi_generic_failure; ++v->reads; *len=v->text.size();
 if(out){ if(n<=*len) return napi_generic_failure; std::memcpy(out,v->text.c_str(),*len+1);} return napi_ok; }
napi_status napi_get_cb_info(napi_env,napi_callback_info info,size_t* argc,napi_value* args,napi_value*,void**){
 size_t n=std::min(*argc,info->args.size()); for(size_t i=0;i<n;i++)args[i]=info->args[i]; *argc=info->args.size(); return napi_ok; }
napi_status napi_throw_type_error(napi_env e,const char*,const char*){ e->thrown=true; return napi_ok; }
napi_status napi_create_string_utf8(napi_env e,const char* p,size_t n,napi_value* out){ *out=e->value(std::string(p,n==NAPI_AUTO_LENGTH?std::strlen(p):n)); return napi_ok; }
napi_status napi_create_promise(napi_env e,napi_deferred* d,napi_value* p){ *d=*p=e->value(""); return napi_ok; }
napi_status napi_resolve_deferred(napi_env,napi_deferred d,napi_value v){ d->resolved=true; d->text=v->text; return napi_ok; }
napi_status napi_reject_deferred(napi_env,napi_deferred d,napi_value v){ d->rejected=true; d->text=v->text; return napi_ok; }
napi_status napi_create_async_work(napi_env,napi_value,napi_value,void(*run)(napi_env,void*),void(*done)(napi_env,napi_status,void*),void* data,napi_async_work* w){ *w=new Work{run,done,data}; return napi_ok; }
napi_status napi_queue_async_work(napi_env e,napi_async_work w){ e->queued.push_back(w); return napi_ok; }
napi_status napi_delete_async_work(napi_env,napi_async_work w){ delete w; return napi_ok; }
napi_status napi_define_properties(napi_env e,napi_value,size_t n,const napi_property_descriptor* p){ for(size_t i=0;i<n;i++)e->exports[p[i].utf8name]=p[i].method; return napi_ok; }

// synthetic Rust C-ABI: records forwarding, returns 36B UUID like real runtime
static std::vector<std::string> live_ops, live_handles; static int allocated=0, freed=0;
static char* result(const std::string& t){ ++allocated; auto*p=new char[t.size()+1]; std::memcpy(p,t.c_str(),t.size()+1); return p; }
static const char* kUuid="123e4567-e89b-42d3-a456-426614174000"; // 36B
extern "C" char* openless_ime_actor_create(const char*){ return result("{\"ok\":true,\"handle\":\"18446744073709551615\"}"); }
extern "C" char* openless_ime_actor_dispatch_json(const char*,const char*){ return result("{\"ok\":true,\"response\":\"opaque\"}"); }
extern "C" char* openless_ime_actor_destroy(const char*){ return result("{\"ok\":true}"); }
extern "C" char* openless_ime_candidate_create(const char*){ return result("{\"ok\":true,\"handle\":\"18446744073709551615\"}"); }
extern "C" char* openless_ime_candidate_dispatch_json(const char*,const char*){ return result("{\"ok\":true,\"response\":\"opaque\"}"); }
extern "C" char* openless_ime_candidate_destroy(const char*){ return result("{\"ok\":true}"); }
extern "C" char* openless_ime_actor_live_call(const char* op,const char* h,const char*){
 live_ops.emplace_back(op); live_handles.emplace_back(h);
 if(std::string(op)=="speech_create") return result(std::string("{\"ok\":true,\"handle\":\"")+kUuid+"\"}");
 return result("{\"ok\":true}"); }
extern "C" void openless_free(char* p){ if(p){++freed; delete[] p;} }
void RegisterImeActors(napi_env,napi_value);
static napi_value invoke(Env& e,const char* n,std::vector<napi_value> a){ Info i{std::move(a)}; return e.exports.at(n)(&e,&i); }
static int failures=0; static void check(bool c,const char* m){ std::cout<<(c?"PASS: ":"FAIL: ")<<m<<"\n"; if(!c)++failures; }

int main(){
#ifdef EXPECT_NEW
 const bool is_new=true;
#else
 const bool is_new=false;
#endif
 std::cout<<(is_new?"MODE=new":"MODE=old")<<" uuid_len="<<strlen(kUuid)<<"\n";
 Env env; RegisterImeActors(&env,nullptr);
 check(env.exports.size()==7,"7 exports registered");
 auto call3=[&](const std::string& op,const std::string& h,const std::string& p){
   env.thrown=false; size_t before=live_ops.size();
   auto opv=env.value(op); auto r=invoke(env,"imeActorLiveCall",{opv,env.value(h),env.value(p)});
   bool thrown=env.thrown; if(r) env.pump();
   bool fwd=live_ops.size()>before;
   // Single-read contract: one ReadBounded(op) = size probe + copy = 2 reads.
   // Old code re-reads args[0] into call->first (4 reads for accepted ops).
   bool single_read = (opv->reads == 2);
   return std::tuple<bool,bool,std::string,std::string,bool,bool>(thrown,fwd,fwd?live_ops.back():"",fwd?live_handles.back():"",r&&r->resolved,single_read); };
 const std::string uuid=kUuid;

 // Unified desired-spec assertions: old(original) FAILS speech cases (red), patched PASSES (green).
  const char* ops[]={"speech_create","speech_destroy","speech_stop","speech_event","speech_bind","speech_final","speech_claim","speech_result","speech_partial","speech_nbest_choose","speech_nbest_finish","speech_revoke","speech_lease_acquire","speech_lease_plan","speech_lease_ack","speech_poll"};
  for(auto* op: ops){
    auto [t,f,o,h,r,sr]=call3(op,uuid,"{}");
    char buf[200]; std::snprintf(buf,sizeof buf,"speech op %s (%zuB) + 36B uuid accepted, forwarded verbatim, single-read",op,std::strlen(op));
    check(!t&&f&&o==op&&h==uuid&&r&&sr,buf);
  }
  { auto [t,f,o,h,r,sr]=call3("speech_create","","{}"); check(!t&&f&&o=="speech_create"&&h.empty()&&sr,"speech_create empty handle accepted, single-read"); }
  { auto [t,f,o,h,r,sr]=call3("speech_stop",uuid,"{}"); check(!t&&f&&o=="speech_stop"&&sr,"speech_stop (new) single-read"); }
  { auto [t,f,o,h,r,sr]=call3("speech_event",uuid,"{\"stamp\":{},\"event\":{}}"); check(!t&&f&&o=="speech_event"&&sr,"speech_event (new) single-read"); }
  { auto [t,f,o,h,r,sr]=call3(std::string(17,'a'),uuid,"{}"); check(t&&!f,"unknown 17B op rejected"); }
  { auto [t,f,o,h,r,sr]=call3("speech_unknown_long",uuid,"{}"); check(t&&!f,"non-whitelisted 19B speech_unknown_long rejected"); }
  { auto [t,f,o,h,r,sr]=call3("speech_lease_acquirex",uuid,"{}"); check(t&&!f,"21B near-miss rejected"); }
  { auto [t,f,o,h,r,sr]=call3("speech_poll",std::string(37,'x'),"{}"); check(t&&!f,"speech 37B handle rejected"); }
  { auto [t,f,o,h,r,sr]=call3("speech_poll",std::string(36,'x'),"{}"); check(!t&&f&&h==std::string(36,'x'),"speech 36B handle boundary accepted"); }
  { auto [t,f,o,h,r,sr]=call3("dispatch_revoked",std::string(20,'9'),"{}"); check(!t&&f&&o=="dispatch_revoked","non-speech 16B op+20B handle unchanged"); }
  { auto [t,f,o,h,r,sr]=call3("dispatch_revoked",std::string(21,'9'),"{}"); check(t&&!f,"non-speech 21B handle rejected"); }
  { auto [t,f,o,h,r,sr]=call3(std::string(17,'z'),"","{}"); check(t&&!f,"non-speech 17B op rejected"); }
  { auto [t,f,o,h,r,sr]=call3("capabilities","",""); check(!t&&f&&o=="capabilities","capabilities unchanged"); }
  { auto [t,f,o,h,r,sr]=call3("ink_candidates","","{}"); check(!t&&f&&o=="ink_candidates","ink_candidates unchanged"); }
  { auto [t,f,o,h,r,sr]=call3("t9_queries","","123"); check(!t&&f&&o=="t9_queries","t9_queries unchanged"); }
  { auto [t,f,o,h,r,sr]=call3("state",std::string(20,'9'),"{}"); check(!t&&f,"state 20B handle unchanged"); }
  { auto [t,f,o,h,r,sr]=call3("state",std::string(21,'9'),"{}"); check(t&&!f,"state 21B handle rejected"); }
  { auto [t,f,o,h,r,sr]=call3("nbest_choose",std::string(20,'x'),"{}"); check(!t&&f&&o=="nbest_choose","nbest_choose (non-speech) forwarded verbatim, no mapping"); }
  { auto [t,f,o,h,r,sr]=call3("nbest_choose",uuid,"{}"); check(t&&!f,"nbest_choose +36B uuid rejected (non-speech keeps 20B)"); }
 // non-live budgets unchanged both modes
 { env.thrown=false; auto r1=invoke(env,"imeActorCreate",{env.value(std::string(256,'x'))}); check(!env.thrown&&r1,"imeActorCreate 256B boundary kept"); env.pump();
   env.thrown=false; auto r2=invoke(env,"imeActorCreate",{env.value(std::string(257,'x'))}); check(env.thrown&&!r2,"imeActorCreate 257B rejected");
   env.thrown=false; auto r3=invoke(env,"imeActorDispatchJson",{env.value(std::string(20,'x')),env.value("{}")}); check(!env.thrown&&r3,"dispatch 20B handle kept"); env.pump();
   env.thrown=false; auto r4=invoke(env,"imeActorDispatchJson",{env.value(std::string(21,'x')),env.value("{}")}); check(env.thrown&&!r4,"dispatch 21B handle rejected"); }
 check(allocated==freed,"no leak allocated==freed");
 std::cout<<(failures==0?"RESULT: PASS":"RESULT: FAIL")<<" failures="<<failures<<"\n";
 return failures==0?0:1;
}
