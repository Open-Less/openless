#include "registry.h"

#include <msctf.h>
#include <strsafe.h>

#include "guids.h"

namespace {

constexpr wchar_t kClsidKey[] = L"Software\\Classes\\CLSID\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}";
constexpr wchar_t kInprocServer32Key[] =
    L"Software\\Classes\\CLSID\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}\\InprocServer32";
constexpr REGSAM kRegistryWriteAccess = KEY_WRITE;

HRESULT HResultFromWin32Error(LSTATUS status) {
  return status == ERROR_SUCCESS ? S_OK : HRESULT_FROM_WIN32(status);
}

HRESULT SetStringValue(HKEY key, const wchar_t *name, const wchar_t *value) {
  const auto byte_count = static_cast<DWORD>((wcslen(value) + 1) * sizeof(wchar_t));
  return HResultFromWin32Error(
      RegSetValueExW(key, name, 0, REG_SZ, reinterpret_cast<const BYTE *>(value), byte_count));
}

using ModulePath = wchar_t[MAX_PATH];

HRESULT GetModulePath(HINSTANCE module, ModulePath &path) {
  const DWORD length = GetModuleFileNameW(module, path, ARRAYSIZE(path));
  if (!length) {
    return HRESULT_FROM_WIN32(GetLastError());
  }
  return length == ARRAYSIZE(path) ? HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER) : S_OK;
}

// The two COM views point at different DLLs. They share one TSF profile.
// An older installer can be removed after a new one has already registered.
HRESULT OwnsRegistration(HINSTANCE module) {
  ModulePath path{};
  const HRESULT hr = GetModulePath(module, path);
  if (FAILED(hr)) {
    return hr;
  }
  ModulePath current{};
  DWORD bytes = sizeof(current);
  const LSTATUS status = RegGetValueW(HKEY_LOCAL_MACHINE, kInprocServer32Key, nullptr,
                                      RRF_RT_REG_SZ | RRF_NOEXPAND, nullptr, current, &bytes);
  if (status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND) {
    return S_FALSE;
  }
  if (status != ERROR_SUCCESS) {
    return HResultFromWin32Error(status);
  }
  return CompareStringOrdinal(path, -1, current, -1, TRUE) == CSTR_EQUAL ? S_OK : S_FALSE;
}

HRESULT OtherViewRegistered() {
#ifdef _WIN64
  constexpr DWORD other_view = RRF_SUBKEY_WOW6432KEY;
#else
  BOOL wow64 = FALSE;
  if (!IsWow64Process(GetCurrentProcess(), &wow64)) {
    return HRESULT_FROM_WIN32(GetLastError());
  }
  if (!wow64) {
    return S_FALSE;
  }
  constexpr DWORD other_view = RRF_SUBKEY_WOW6464KEY;
#endif
  DWORD bytes = 0;
  const LSTATUS status = RegGetValueW(HKEY_LOCAL_MACHINE, kInprocServer32Key, nullptr,
                                      RRF_RT_ANY | other_view, nullptr, nullptr, &bytes);
  if (status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND) {
    return S_FALSE;
  }
  return HResultFromWin32Error(status);
}

HRESULT RegisterComServer(HINSTANCE module) {
  ModulePath module_path{};
  const HRESULT path_hr = GetModulePath(module, module_path);
  if (FAILED(path_hr)) {
    return path_hr;
  }

  HKEY clsid_key = nullptr;
  LSTATUS status =
      RegCreateKeyExW(HKEY_LOCAL_MACHINE, kClsidKey, 0, nullptr, REG_OPTION_NON_VOLATILE,
                      kRegistryWriteAccess, nullptr, &clsid_key, nullptr);
  HRESULT hr = HResultFromWin32Error(status);
  if (FAILED(hr)) {
    return hr;
  }

  hr = SetStringValue(clsid_key, nullptr, kOpenLessImeName);
  RegCloseKey(clsid_key);
  if (FAILED(hr)) {
    return hr;
  }

  HKEY inproc_key = nullptr;
  status =
      RegCreateKeyExW(HKEY_LOCAL_MACHINE, kInprocServer32Key, 0, nullptr, REG_OPTION_NON_VOLATILE,
                      kRegistryWriteAccess, nullptr, &inproc_key, nullptr);
  hr = HResultFromWin32Error(status);
  if (FAILED(hr)) {
    return hr;
  }

  hr = SetStringValue(inproc_key, nullptr, module_path);
  if (SUCCEEDED(hr)) {
    hr = SetStringValue(inproc_key, L"ThreadingModel", L"Apartment");
  }
  RegCloseKey(inproc_key);
  return hr;
}

HRESULT DeleteOwnedComServer(HINSTANCE module) {
  const HRESULT owner = OwnsRegistration(module);
  if (owner != S_OK) {
    return owner;
  }
  const LSTATUS machine_status = RegDeleteTreeW(HKEY_LOCAL_MACHINE, kClsidKey);
  if (machine_status == ERROR_FILE_NOT_FOUND) {
    return S_OK;
  }
  return HResultFromWin32Error(machine_status);
}

class ScopedComInit {
public:
  ScopedComInit() : hr_(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)) {}
  ScopedComInit(const ScopedComInit &) = delete;
  ScopedComInit &operator=(const ScopedComInit &) = delete;
  ~ScopedComInit() {
    if (hr_ == S_OK || hr_ == S_FALSE) {
      CoUninitialize();
    }
  }

  HRESULT hr() const { return hr_; }

private:
  HRESULT hr_;
};

HRESULT CreateProfiles(ITfInputProcessorProfiles **profiles) {
  return CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                          IID_ITfInputProcessorProfiles, reinterpret_cast<void **>(profiles));
}

HRESULT CreateProfileManager(ITfInputProcessorProfileMgr **manager) {
  return CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                          IID_ITfInputProcessorProfileMgr, reinterpret_cast<void **>(manager));
}

HRESULT CreateCategoryManager(ITfCategoryMgr **category_mgr) {
  return CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_ITfCategoryMgr,
                          reinterpret_cast<void **>(category_mgr));
}

// The x64 and x86 registration entrypoints may run back to back. The
// old keyboard may already be absent. Verify the postcondition in the
// same machine registry view that the application and installer inspect.
HRESULT VerifyRetiredKeyboardRemoved() {
  wchar_t service[40]{}, profile[40]{}, keyboard[40]{};
  if (!StringFromGUID2(CLSID_OpenLessTextService, service, ARRAYSIZE(service)) ||
      !StringFromGUID2(GUID_OpenLessProfile, profile, ARRAYSIZE(profile)) ||
      !StringFromGUID2(GUID_TFCAT_TIP_KEYBOARD, keyboard, ARRAYSIZE(keyboard))) {
    return E_UNEXPECTED;
  }
  wchar_t language_key[256]{}, category_key[256]{};
  HRESULT hr = StringCchPrintfW(
      language_key, ARRAYSIZE(language_key),
      L"Software\\Microsoft\\CTF\\TIP\\%s\\LanguageProfile\\0x%08x\\%s", service,
      static_cast<unsigned>(kOpenLessLegacyKeyboardLangId), profile);
  if (FAILED(hr)) {
    return hr;
  }
  hr = StringCchPrintfW(
      category_key, ARRAYSIZE(category_key),
      L"Software\\Microsoft\\CTF\\TIP\\%s\\Category\\Category\\%s\\%s", service, keyboard, service);
  if (FAILED(hr)) {
    return hr;
  }
  const wchar_t *keys[] = {language_key, category_key};
  for (const auto *key : keys) {
    HKEY remaining = nullptr;
    const LSTATUS status =
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, key, 0, KEY_READ | KEY_WOW64_64KEY, &remaining);
    if (status == ERROR_SUCCESS) {
      RegCloseKey(remaining);
      return HRESULT_FROM_WIN32(ERROR_INVALID_DATA);
    }
    if (status != ERROR_FILE_NOT_FOUND && status != ERROR_PATH_NOT_FOUND) {
      return HResultFromWin32Error(status);
    }
  }
  return S_OK;
}

HRESULT RegisterLanguageProfile() {
  ScopedComInit com;
  HRESULT hr = com.hr();
  if (FAILED(hr)) {
    return hr;
  }

  // RegisterProfile owns both the text service and the speech profile.
  // Current-user enablement belongs to the app, not the elevated installer.
  ITfInputProcessorProfileMgr *manager = nullptr;
  hr = CreateProfileManager(&manager);
  if (FAILED(hr)) {
    return hr;
  }

  manager->UnregisterProfile(CLSID_OpenLessTextService, kOpenLessLegacyKeyboardLangId,
                             GUID_OpenLessProfile, 0);
  // No TF_RP_* restrictions. Capabilities use ITfCategoryMgr below.
  hr = manager->RegisterProfile(
      CLSID_OpenLessTextService, kOpenLessLangId, GUID_OpenLessProfile, kOpenLessImeName,
      static_cast<ULONG>(ARRAYSIZE(kOpenLessImeName) - 1), nullptr, 0, 0, nullptr, 0, TRUE, 0);
  manager->Release();
  return hr;
}

// Only the retired OpenLess keyboard category is cleaned up. Never
// activate a layout or change the user's default keyboard profile.
const GUID *const kSpeechCategories[] = {
    &GUID_TFCAT_TIP_SPEECH,
    &GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    &GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    &GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
};

HRESULT ConfigureSpeechCategories(bool install) {
  ScopedComInit com;
  if (FAILED(com.hr())) {
    return com.hr();
  }
  ITfCategoryMgr *manager = nullptr;
  HRESULT hr = CreateCategoryManager(&manager);
  if (FAILED(hr)) {
    return hr;
  }

  manager->UnregisterCategory(CLSID_OpenLessTextService, GUID_TFCAT_TIP_KEYBOARD,
                              CLSID_OpenLessTextService);
  for (const auto *category : kSpeechCategories) {
    const HRESULT result = install
        ? manager->RegisterCategory(CLSID_OpenLessTextService, *category, CLSID_OpenLessTextService)
        : manager->UnregisterCategory(CLSID_OpenLessTextService, *category, CLSID_OpenLessTextService);
    if (FAILED(result) && SUCCEEDED(hr)) {
      hr = result;
    }
  }
  manager->Release();
  return hr;
}

HRESULT UnregisterLanguageProfile() {
  ScopedComInit com;
  HRESULT hr = com.hr();
  if (FAILED(hr)) {
    return hr;
  }

  ITfInputProcessorProfiles *profiles = nullptr;
  hr = CreateProfiles(&profiles);
  if (FAILED(hr)) {
    return hr;
  }

  ITfInputProcessorProfileMgr *manager = nullptr;
  hr = CreateProfileManager(&manager);
  if (SUCCEEDED(hr)) {
    manager->UnregisterProfile(CLSID_OpenLessTextService, kOpenLessLegacyKeyboardLangId,
                               GUID_OpenLessProfile, 0);
    manager->UnregisterProfile(CLSID_OpenLessTextService, kOpenLessLangId, GUID_OpenLessProfile, 0);
    manager->Release();
  }

  hr = profiles->Unregister(CLSID_OpenLessTextService);
  profiles->Release();
  return hr;
}

} // namespace

HRESULT RegisterOpenLessTextService(HINSTANCE module) {
  if (module == nullptr) {
    return E_INVALIDARG;
  }

  HRESULT hr = RegisterComServer(module);
  if (FAILED(hr)) {
    return hr;
  }

  hr = RegisterLanguageProfile();
  if (FAILED(hr)) {
    DeleteOwnedComServer(module);
    return hr;
  }

  hr = ConfigureSpeechCategories(true);
  if (SUCCEEDED(hr)) {
    hr = VerifyRetiredKeyboardRemoved();
  }
  if (FAILED(hr)) {
    UnregisterOpenLessTextService(module);
  }
  return hr;
}

HRESULT UnregisterOpenLessTextService(HINSTANCE module) {
  if (!module) {
    return E_INVALIDARG;
  }
  const HRESULT owner = OwnsRegistration(module);
  if (owner != S_OK) {
    return FAILED(owner) ? owner : S_OK;
  }
  const HRESULT other = OtherViewRegistered();
  if (FAILED(other)) {
    return other;
  }
  if (other == S_FALSE) {
    const HRESULT categories = ConfigureSpeechCategories(false);
    const HRESULT profile = UnregisterLanguageProfile();
    if (FAILED(profile)) {
      // Keep the registration available for a retry.
      return profile;
    }
    if (FAILED(categories)) {
      // Unregister may already have removed those categories with the profile.
      HKEY tip = nullptr;
      const LSTATUS status = RegOpenKeyExW(HKEY_LOCAL_MACHINE,
          L"Software\\Microsoft\\CTF\\TIP\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}", 0, KEY_READ, &tip);
      if (status == ERROR_SUCCESS) {
        RegCloseKey(tip);
      }
      if (status != ERROR_FILE_NOT_FOUND && status != ERROR_PATH_NOT_FOUND) {
        return categories;
      }
    }
  }
  return DeleteOwnedComServer(module);
}
