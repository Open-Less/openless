// Test-only N-API shim; not on production include paths.
#pragma once
#include <cstddef>
struct Value; struct Env; struct Info; struct Work;
using napi_env = Env*; using napi_value = Value*; using napi_callback_info = Info*;
using napi_deferred = Value*; using napi_async_work = Work*;
enum napi_status { napi_ok, napi_generic_failure };
constexpr size_t NAPI_AUTO_LENGTH = static_cast<size_t>(-1);
constexpr int napi_default = 0;
struct napi_module {
 int version, flags; const char* filename; napi_value (*init)(napi_env,napi_value);
 const char* name; void* data; void* reserved[4];
};
void napi_module_register(napi_module*);
napi_status napi_get_arraybuffer_info(napi_env,napi_value,void**,size_t*);
napi_status napi_throw_error(napi_env,const char*,const char*);
napi_status napi_create_error(napi_env,napi_value,napi_value,napi_value*);
napi_status napi_is_exception_pending(napi_env,bool*);
napi_status napi_get_and_clear_last_exception(napi_env,napi_value*);
napi_status napi_get_undefined(napi_env,napi_value*);
using Callback = napi_value (*)(napi_env, napi_callback_info);
struct napi_property_descriptor {
 const char* utf8name; napi_value name; Callback method; void* getter; void* setter;
 napi_value value; int attributes; void* data;
};
napi_status napi_get_value_string_utf8(napi_env,napi_value,char*,size_t,size_t*);
napi_status napi_get_cb_info(napi_env,napi_callback_info,size_t*,napi_value*,napi_value*,void**);
napi_status napi_throw_type_error(napi_env,const char*,const char*);
napi_status napi_create_string_utf8(napi_env,const char*,size_t,napi_value*);
napi_status napi_create_promise(napi_env,napi_deferred*,napi_value*);
napi_status napi_resolve_deferred(napi_env,napi_deferred,napi_value);
napi_status napi_reject_deferred(napi_env,napi_deferred,napi_value);
napi_status napi_create_async_work(napi_env,napi_value,napi_value,void(*)(napi_env,void*),void(*)(napi_env,napi_status,void*),void*,napi_async_work*);
napi_status napi_queue_async_work(napi_env,napi_async_work);
napi_status napi_delete_async_work(napi_env,napi_async_work);
napi_status napi_define_properties(napi_env,napi_value,size_t,const napi_property_descriptor*);
