#include <windows.h>

#include <new>

#include "class_factory.h"
#include "guids.h"
#include "registry.h"

HINSTANCE g_module = nullptr;
LONG g_lock_count = 0;
LONG g_object_count = 0;

BOOL APIENTRY DllMain(HINSTANCE instance, DWORD reason, LPVOID reserved) {
  if (reason == DLL_PROCESS_ATTACH) {
    g_module = instance;
    DisableThreadLibraryCalls(instance);
  } else if (reason == DLL_PROCESS_DETACH && reserved == nullptr && g_module != nullptr) {
    // Only unregister on dynamic DLL unload (process exit reclaims classes automatically).
    UnregisterClassW(L"OpenLessImeMessageWindow", g_module);
  }

  return TRUE;
}

__control_entrypoint(DllExport) STDAPI DllCanUnloadNow(void) {
  return (g_lock_count == 0 && g_object_count == 0) ? S_OK : S_FALSE;
}

_Check_return_ STDAPI DllGetClassObject(_In_ REFCLSID clsid, _In_ REFIID iid,
                                        _Outptr_ LPVOID FAR *object) {
  if (object == nullptr) {
    return E_POINTER;
  }
  *object = nullptr;

  if (clsid != CLSID_OpenLessTextService) {
    return CLASS_E_CLASSNOTAVAILABLE;
  }

  auto *factory = new (std::nothrow) OpenLessClassFactory();
  if (factory == nullptr) {
    return E_OUTOFMEMORY;
  }

  const HRESULT hr = factory->QueryInterface(iid, object);
  factory->Release();
  return hr;
}

STDAPI DllRegisterServer() { return RegisterOpenLessTextService(g_module); }

STDAPI DllUnregisterServer() { return UnregisterOpenLessTextService(); }
