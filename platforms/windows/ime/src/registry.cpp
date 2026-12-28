#include "registry.h"

#include <aclapi.h>
#include <msctf.h>
#include <strsafe.h>
#include <winver.h>

#include <cstdint>
#include <cstring>
#include <string>
#include <string_view>
#include <vector>

#include "guids.h"
#include "ime_registration_core.h"

namespace {

using openless::ime_reg::ComState;
using openless::ime_reg::FileIdentity;
using openless::ime_reg::FileIdStatus;
using openless::ime_reg::ReadComResult;
using openless::ime_reg::ReadTipResult;
using openless::ime_reg::RollbackSpec;
using openless::ime_reg::ValidDllStatus;
using openless::ime_reg::View;

constexpr wchar_t kClsidKey[] = L"Software\\Classes\\CLSID\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}";
constexpr wchar_t kInprocServer32Key[] =
    L"Software\\Classes\\CLSID\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}\\InprocServer32";
constexpr wchar_t kTipRootKey[] =
    L"Software\\Microsoft\\CTF\\TIP\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}";
constexpr wchar_t kTipProfileKey[] =
    L"Software\\Microsoft\\CTF\\TIP\\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}\\LanguageProfile\\"
    L"0x0000ffff\\{9B5F5E04-23F6-47DA-9A26-D221F6C3F02E}";
constexpr wchar_t kExpectedVersionIdentity[] = L"OpenLessIme.dll";
constexpr uint16_t kPeMachineAmd64 = 0x8664;
constexpr uint16_t kPeMachineI386 = 0x014c;

HRESULT HrFromStatus(LSTATUS s) { return s == ERROR_SUCCESS ? S_OK : HRESULT_FROM_WIN32(s); }
bool IsNotFound(DWORD e) { return e == ERROR_FILE_NOT_FOUND || e == ERROR_PATH_NOT_FOUND; }

class ScopedRegKey {
public:
  ~ScopedRegKey() { reset(); }
  ScopedRegKey() = default;
  ScopedRegKey(const ScopedRegKey &) = delete;
  ScopedRegKey &operator=(const ScopedRegKey &) = delete;
  HKEY *put() { reset(); return &key_; }
  HKEY get() const { return key_; }
  void reset() { if (key_) { RegCloseKey(key_); key_ = nullptr; } }
private:
  HKEY key_ = nullptr;
};

class ScopedFile {
public:
  explicit ScopedFile(HANDLE h) : h_(h) {}
  ~ScopedFile() { if (valid()) CloseHandle(h_); }
  ScopedFile(const ScopedFile &) = delete;
  ScopedFile &operator=(const ScopedFile &) = delete;
  HANDLE get() const { return h_; }
  bool valid() const { return h_ != INVALID_HANDLE_VALUE && h_ != nullptr; }
private:
  HANDLE h_;
};

class ScopedComInit {
public:
  ScopedComInit() : hr_(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)) {}
  ~ScopedComInit() { if (hr_ == S_OK || hr_ == S_FALSE) CoUninitialize(); }
  ScopedComInit(const ScopedComInit &) = delete;
  ScopedComInit &operator=(const ScopedComInit &) = delete;
  HRESULT hr() const { return hr_; }
private:
  HRESULT hr_;
};

bool PathsEqualOrdinal(std::wstring_view a, std::wstring_view b) {
  return CompareStringOrdinal(std::wstring(a).c_str(), -1, std::wstring(b).c_str(), -1, TRUE) ==
         CSTR_EQUAL;
}

bool GetRegistryViewFlag(View view, REGSAM &flag) {
  if (view == View::X64) {
#ifdef _WIN64
    flag = KEY_WOW64_64KEY;
    return true;
#else
    BOOL wow64 = FALSE;
    if (!IsWow64Process(GetCurrentProcess(), &wow64) || !wow64) return false;
    flag = KEY_WOW64_64KEY;
    return true;
#endif
  }
  flag = KEY_WOW64_32KEY;
  return true;
}

bool IsUnsupported32BitX64View(View view) {
#ifdef _WIN64
  (void)view;
  return false;
#else
  BOOL wow64 = FALSE;
  return view == View::X64 && IsWow64Process(GetCurrentProcess(), &wow64) && !wow64;
#endif
}

HRESULT SetStringValue(HKEY key, const wchar_t *name, const std::wstring &value, bool expand_sz) {
  const auto bytes = static_cast<DWORD>((value.size() + 1) * sizeof(wchar_t));
  return HrFromStatus(RegSetValueExW(key, name, 0, expand_sz ? REG_EXPAND_SZ : REG_SZ,
                                     reinterpret_cast<const BYTE *>(value.c_str()), bytes));
}

void DeleteKeyIfEmpty(const wchar_t *subkey, REGSAM view_flag) {
  ScopedRegKey key;
  if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey, 0, KEY_QUERY_VALUE | view_flag, key.put()) !=
      ERROR_SUCCESS) {
    return;
  }
  DWORD subkeys = 0, values = 0;
  if (RegQueryInfoKeyW(key.get(), nullptr, nullptr, nullptr, &subkeys, nullptr, nullptr, &values,
                       nullptr, nullptr, nullptr, nullptr) != ERROR_SUCCESS ||
      subkeys != 0 || values != 0) {
    return;
  }
  key.reset();
  RegDeleteKeyExW(HKEY_LOCAL_MACHINE, subkey, view_flag, 0);
}

enum class RegStrStatus { Ok, NotFound, Error };

RegStrStatus ReadRegString(HKEY key, const wchar_t *name, std::wstring &out, bool &expand_sz) {
  out.clear();
  expand_sz = false;
  DWORD type = 0, bytes = 0;
  LSTATUS status = RegQueryValueExW(key, name, nullptr, &type, nullptr, &bytes);
  if (IsNotFound(static_cast<DWORD>(status))) return RegStrStatus::NotFound;
  if (status != ERROR_SUCCESS && status != ERROR_MORE_DATA) return RegStrStatus::Error;
  for (int i = 0; i < 4; ++i) {
    if ((type != REG_SZ && type != REG_EXPAND_SZ) || (bytes % sizeof(wchar_t)) != 0) {
      return RegStrStatus::Error;
    }
    std::vector<wchar_t> buf(bytes / sizeof(wchar_t) + 1, L'\0');
    DWORD read_bytes = bytes;
    status = RegQueryValueExW(key, name, nullptr, &type, reinterpret_cast<BYTE *>(buf.data()),
                              &read_bytes);
    if (status == ERROR_MORE_DATA) { bytes = read_bytes; continue; }
    if (IsNotFound(static_cast<DWORD>(status))) return RegStrStatus::NotFound;
    if (status != ERROR_SUCCESS || (type != REG_SZ && type != REG_EXPAND_SZ)) {
      return RegStrStatus::Error;
    }
    buf.back() = L'\0';
    out.assign(buf.data());
    expand_sz = (type == REG_EXPAND_SZ);
    return RegStrStatus::Ok;
  }
  return RegStrStatus::Error;
}

bool ExpandEnvString(std::wstring_view raw, bool expand_sz, std::wstring &out) {
  out.assign(raw.data(), raw.size());
  if (!expand_sz) return true;
  const std::wstring input(raw);
  const DWORD needed = ExpandEnvironmentStringsW(input.c_str(), nullptr, 0);
  if (needed == 0 || needed > 32768) return false;
  std::vector<wchar_t> buf(needed + 1, L'\0');
  const DWORD written = ExpandEnvironmentStringsW(input.c_str(), buf.data(), needed + 1);
  if (written == 0 || written > needed + 1) return false;
  out.assign(buf.data());
  return out.find(L'%') == std::wstring::npos;
}

HRESULT GetModulePathDynamic(HINSTANCE module, std::wstring &path) {
  std::vector<wchar_t> buf(MAX_PATH, L'\0');
  for (;;) {
    const DWORD len = GetModuleFileNameW(module, buf.data(), static_cast<DWORD>(buf.size()));
    if (len == 0) return HRESULT_FROM_WIN32(GetLastError());
    if (len < buf.size()) { path.assign(buf.data(), len); return S_OK; }
    if (buf.size() >= 32768) return HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER);
    buf.resize(buf.size() * 2, L'\0');
  }
}

FileIdStatus QueryFileIdentity(std::wstring_view path, FileIdentity &id) {
  ScopedFile file(CreateFileW(std::wstring(path).c_str(), 0,
                              FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                              OPEN_EXISTING,
                              FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
  if (!file.valid()) {
    return IsNotFound(GetLastError()) ? FileIdStatus::NotFound : FileIdStatus::Error;
  }
  BY_HANDLE_FILE_INFORMATION info{};
  if (!GetFileInformationByHandle(file.get(), &info)) return FileIdStatus::Error;
  if ((info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) != 0) {
    return FileIdStatus::ReparseOrDir;
  }
  id = {info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow};
  return FileIdStatus::Ok;
}

bool ReadExact(HANDLE file, void *dst, DWORD bytes) {
  auto *p = static_cast<uint8_t *>(dst);
  while (bytes > 0) {
    DWORD got = 0;
    if (!ReadFile(file, p, bytes, &got, nullptr) || got == 0) return false;
    p += got;
    bytes -= got;
  }
  return true;
}

ValidDllStatus CheckPeArchitecture(View view, std::wstring_view path) {
  ScopedFile file(CreateFileW(std::wstring(path).c_str(), GENERIC_READ,
                              FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                              OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
  if (!file.valid()) {
    return IsNotFound(GetLastError()) ? ValidDllStatus::Invalid : ValidDllStatus::Uncertain;
  }
  BY_HANDLE_FILE_INFORMATION info{};
  if (!GetFileInformationByHandle(file.get(), &info)) return ValidDllStatus::Uncertain;
  if ((info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) != 0) {
    return ValidDllStatus::Invalid;
  }
  LARGE_INTEGER size{};
  if (!GetFileSizeEx(file.get(), &size) || size.QuadPart < 64) return ValidDllStatus::Invalid;
  uint8_t dos[64]{};
  if (!ReadExact(file.get(), dos, sizeof(dos))) return ValidDllStatus::Uncertain;
  int32_t pe_off = 0;
  std::memcpy(&pe_off, dos + 60, sizeof(pe_off));
  if (dos[0] != 'M' || dos[1] != 'Z' || pe_off <= 0 ||
      static_cast<LONGLONG>(pe_off) + 6 > size.QuadPart) {
    return ValidDllStatus::Invalid;
  }
  LARGE_INTEGER seek{};
  seek.QuadPart = pe_off;
  if (!SetFilePointerEx(file.get(), seek, nullptr, FILE_BEGIN)) return ValidDllStatus::Invalid;
  uint8_t pe[6]{};
  if (!ReadExact(file.get(), pe, sizeof(pe))) return ValidDllStatus::Uncertain;
  uint32_t sig = 0;
  uint16_t machine = 0;
  std::memcpy(&sig, pe, sizeof(sig));
  std::memcpy(&machine, pe + 4, sizeof(machine));
  if (sig != 0x00004550u) return ValidDllStatus::Invalid;
  return machine == (view == View::X64 ? kPeMachineAmd64 : kPeMachineI386)
             ? ValidDllStatus::Valid
             : ValidDllStatus::Invalid;
}

bool VersionFieldMatches(void *data, WORD lang, WORD cp, const wchar_t *field) {
  wchar_t sub[128]{};
  if (FAILED(StringCchPrintfW(sub, ARRAYSIZE(sub), L"\\StringFileInfo\\%04x%04x\\%s", lang, cp,
                              field))) {
    return false;
  }
  wchar_t *val = nullptr;
  UINT chars = 0;
  return VerQueryValueW(data, sub, reinterpret_cast<LPVOID *>(&val), &chars) && val && chars &&
         CompareStringOrdinal(val, -1, kExpectedVersionIdentity, -1, TRUE) == CSTR_EQUAL;
}

ValidDllStatus CheckVersionIdentity(std::wstring_view path) {
  const std::wstring wide(path);
  DWORD handle = 0;
  const DWORD size = GetFileVersionInfoSizeW(wide.c_str(), &handle);
  if (size == 0) {
    const DWORD err = GetLastError();
    return (IsNotFound(err) || err == ERROR_RESOURCE_DATA_NOT_FOUND ||
            err == ERROR_RESOURCE_TYPE_NOT_FOUND || err == ERROR_RESOURCE_LANG_NOT_FOUND ||
            err == ERROR_BAD_EXE_FORMAT || err == ERROR_EXE_MARKED_INVALID)
               ? ValidDllStatus::Invalid
               : ValidDllStatus::Uncertain;
  }
  std::vector<uint8_t> data(size);
  if (!GetFileVersionInfoW(wide.c_str(), 0, size, data.data())) {
    const DWORD err = GetLastError();
    return (IsNotFound(err) || err == ERROR_BAD_EXE_FORMAT) ? ValidDllStatus::Invalid
                                                            : ValidDllStatus::Uncertain;
  }
  struct LangCp { WORD lang, cp; };
  LangCp *tr = nullptr;
  UINT tr_bytes = 0;
  if (VerQueryValueW(data.data(), L"\\VarFileInfo\\Translation", reinterpret_cast<LPVOID *>(&tr),
                     &tr_bytes) &&
      tr && tr_bytes >= sizeof(LangCp)) {
    for (size_t i = 0; i < tr_bytes / sizeof(LangCp); ++i) {
      if (VersionFieldMatches(data.data(), tr[i].lang, tr[i].cp, L"InternalName") &&
          VersionFieldMatches(data.data(), tr[i].lang, tr[i].cp, L"OriginalFilename")) {
        return ValidDllStatus::Valid;
      }
    }
    return ValidDllStatus::Invalid;
  }
  return (VersionFieldMatches(data.data(), 0x0409, 0x04b0, L"InternalName") &&
          VersionFieldMatches(data.data(), 0x0409, 0x04b0, L"OriginalFilename"))
             ? ValidDllStatus::Valid
             : ValidDllStatus::Invalid;
}

HRESULT VerifyRetiredKeyboardRemoved() {
  wchar_t service[40]{}, profile[40]{}, keyboard[40]{};
  if (!StringFromGUID2(CLSID_OpenLessTextService, service, ARRAYSIZE(service)) ||
      !StringFromGUID2(GUID_OpenLessProfile, profile, ARRAYSIZE(profile)) ||
      !StringFromGUID2(GUID_TFCAT_TIP_KEYBOARD, keyboard, ARRAYSIZE(keyboard))) {
    return E_UNEXPECTED;
  }
  wchar_t lang_key[256]{}, cat_key[256]{};
  HRESULT hr = StringCchPrintfW(lang_key, ARRAYSIZE(lang_key),
                                L"Software\\Microsoft\\CTF\\TIP\\%s\\LanguageProfile\\0x%08x\\%s",
                                service, static_cast<unsigned>(kOpenLessLegacyKeyboardLangId),
                                profile);
  if (FAILED(hr)) return hr;
  hr = StringCchPrintfW(cat_key, ARRAYSIZE(cat_key),
                        L"Software\\Microsoft\\CTF\\TIP\\%s\\Category\\Category\\%s\\%s", service,
                        keyboard, service);
  if (FAILED(hr)) return hr;
  for (const wchar_t *k : {lang_key, cat_key}) {
    ScopedRegKey remaining;
    const LSTATUS s = RegOpenKeyExW(HKEY_LOCAL_MACHINE, k, 0, KEY_READ | KEY_WOW64_64KEY,
                                    remaining.put());
    if (s == ERROR_SUCCESS) return HRESULT_FROM_WIN32(ERROR_INVALID_DATA);
    if (!IsNotFound(static_cast<DWORD>(s))) return HrFromStatus(s);
  }
  return S_OK;
}

const GUID *const kSpeechCategories[] = {
    &GUID_TFCAT_TIP_SPEECH,
    &GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    &GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    &GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
};

HRESULT RegisterLanguageProfile() {
  ScopedComInit com;
  if (FAILED(com.hr())) return com.hr();
  ITfInputProcessorProfileMgr *mgr = nullptr;
  HRESULT hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                                IID_ITfInputProcessorProfileMgr, reinterpret_cast<void **>(&mgr));
  if (FAILED(hr)) return hr;
  mgr->UnregisterProfile(CLSID_OpenLessTextService, kOpenLessLegacyKeyboardLangId,
                         GUID_OpenLessProfile, 0);
  hr = mgr->RegisterProfile(CLSID_OpenLessTextService, kOpenLessLangId, GUID_OpenLessProfile,
                            kOpenLessImeName, static_cast<ULONG>(ARRAYSIZE(kOpenLessImeName) - 1),
                            nullptr, 0, 0, nullptr, 0, TRUE, 0);
  mgr->Release();
  return hr;
}

HRESULT ConfigureSpeechCategories(bool install) {
  ScopedComInit com;
  if (FAILED(com.hr())) return com.hr();
  ITfCategoryMgr *mgr = nullptr;
  HRESULT hr = CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER,
                                IID_ITfCategoryMgr, reinterpret_cast<void **>(&mgr));
  if (FAILED(hr)) return hr;
  mgr->UnregisterCategory(CLSID_OpenLessTextService, GUID_TFCAT_TIP_KEYBOARD,
                          CLSID_OpenLessTextService);
  for (const GUID *cat : kSpeechCategories) {
    const HRESULT r = install
                          ? mgr->RegisterCategory(CLSID_OpenLessTextService, *cat,
                                                  CLSID_OpenLessTextService)
                          : mgr->UnregisterCategory(CLSID_OpenLessTextService, *cat,
                                                    CLSID_OpenLessTextService);
    if (FAILED(r) && SUCCEEDED(hr)) hr = r;
  }
  mgr->Release();
  return hr;
}

HRESULT UnregisterLanguageProfile() {
  ScopedComInit com;
  if (FAILED(com.hr())) return com.hr();
  ITfInputProcessorProfiles *profiles = nullptr;
  HRESULT hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                                IID_ITfInputProcessorProfiles,
                                reinterpret_cast<void **>(&profiles));
  if (FAILED(hr)) return hr;
  ITfInputProcessorProfileMgr *mgr = nullptr;
  if (SUCCEEDED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                                 IID_ITfInputProcessorProfileMgr,
                                 reinterpret_cast<void **>(&mgr)))) {
    mgr->UnregisterProfile(CLSID_OpenLessTextService, kOpenLessLegacyKeyboardLangId,
                           GUID_OpenLessProfile, 0);
    mgr->UnregisterProfile(CLSID_OpenLessTextService, kOpenLessLangId, GUID_OpenLessProfile, 0);
    mgr->Release();
  }
  hr = profiles->Unregister(CLSID_OpenLessTextService);
  profiles->Release();
  return hr;
}

class Win32RegistrationPorts final : public openless::ime_reg::Ports {
public:
  bool paths_equal(std::wstring_view a, std::wstring_view b) const override {
    return PathsEqualOrdinal(a, b);
  }
  bool expand_path(std::wstring_view raw, bool expand_sz, std::wstring &out) const override {
    return ExpandEnvString(raw, expand_sz, out);
  }

  ReadComResult read_com(View view) const override {
    ReadComResult res;
    if (IsUnsupported32BitX64View(view)) { res.ok = true; return res; }
    REGSAM flag = 0;
    if (!GetRegistryViewFlag(view, flag)) return res;
    ScopedRegKey key;
    const LSTATUS s = RegOpenKeyExW(HKEY_LOCAL_MACHINE, kInprocServer32Key, 0, KEY_READ | flag,
                                    key.put());
    if (IsNotFound(static_cast<DWORD>(s))) { res.ok = true; return res; }
    if (s != ERROR_SUCCESS) return res;
    const RegStrStatus srv = ReadRegString(key.get(), nullptr, res.state.server_path,
                                           res.state.server_expand_sz);
    if (srv == RegStrStatus::NotFound) { res.ok = true; return res; }
    if (srv != RegStrStatus::Ok) return ReadComResult{};
    if (ReadRegString(key.get(), L"ThreadingModel", res.state.threading_model,
                      res.state.threading_model_expand_sz) == RegStrStatus::Error) {
      return ReadComResult{};
    }
    res.state.exists = true;
    res.ok = true;
    return res;
  }

  int32_t write_com(View view, const ComState &state) override {
    REGSAM flag = 0;
    if (!GetRegistryViewFlag(view, flag)) return HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED);
    ScopedRegKey clsid_key;
    DWORD clsid_disp = 0;
    LSTATUS s = RegCreateKeyExW(HKEY_LOCAL_MACHINE, kClsidKey, 0, nullptr, REG_OPTION_NON_VOLATILE,
                                KEY_SET_VALUE | KEY_CREATE_SUB_KEY | flag, nullptr,
                                clsid_key.put(), &clsid_disp);
    if (s != ERROR_SUCCESS) return HrFromStatus(s);

    ScopedRegKey inproc_key;
    DWORD inproc_disp = 0;
    s = RegCreateKeyExW(clsid_key.get(), L"InprocServer32", 0, nullptr, REG_OPTION_NON_VOLATILE,
                        KEY_SET_VALUE | flag, nullptr, inproc_key.put(), &inproc_disp);
    if (s != ERROR_SUCCESS) {
      clsid_key.reset();
      if (clsid_disp == REG_CREATED_NEW_KEY) DeleteKeyIfEmpty(kClsidKey, flag);
      return HrFromStatus(s);
    }

    // Write the owner path before metadata so partial writes remain attributable for rollback.
    HRESULT hr = SetStringValue(inproc_key.get(), nullptr, state.server_path,
                                state.server_expand_sz);
    if (FAILED(hr)) {
      inproc_key.reset();
      clsid_key.reset();
      if (inproc_disp == REG_CREATED_NEW_KEY) DeleteKeyIfEmpty(kInprocServer32Key, flag);
      if (clsid_disp == REG_CREATED_NEW_KEY) DeleteKeyIfEmpty(kClsidKey, flag);
      return hr;
    }

    const std::wstring tm =
        state.threading_model.empty() ? std::wstring(L"Apartment") : state.threading_model;
    hr = SetStringValue(inproc_key.get(), L"ThreadingModel", tm,
                        state.threading_model.empty() ? false : state.threading_model_expand_sz);
    if (SUCCEEDED(hr)) {
      hr = SetStringValue(clsid_key.get(), nullptr, kOpenLessImeName, false);
    }
    return hr;
  }

  int32_t delete_com(View view) override {
    REGSAM flag = 0;
    if (!GetRegistryViewFlag(view, flag)) return HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED);
    {
      ScopedRegKey clsid_key;
      const LSTATUS s = RegOpenKeyExW(
          HKEY_LOCAL_MACHINE, kClsidKey, 0,
          DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | KEY_SET_VALUE | flag,
          clsid_key.put());
      if (IsNotFound(static_cast<DWORD>(s))) return S_OK;
      if (s != ERROR_SUCCESS) return HrFromStatus(s);
      // RegDeleteTreeW honors the WOW64 view of the opened key handle.
      const LSTATUS tree = RegDeleteTreeW(clsid_key.get(), nullptr);
      if (tree != ERROR_SUCCESS && !IsNotFound(static_cast<DWORD>(tree))) return HrFromStatus(tree);
    }
    const LSTATUS del = RegDeleteKeyExW(HKEY_LOCAL_MACHINE, kClsidKey, flag, 0);
    return IsNotFound(static_cast<DWORD>(del)) ? S_OK : HrFromStatus(del);
  }

  ReadTipResult read_tip_state() const override {
    ReadTipResult res;
    ScopedRegKey root, profile;
    const LSTATUS rs = RegOpenKeyExW(HKEY_LOCAL_MACHINE, kTipRootKey, 0, KEY_READ | KEY_WOW64_64KEY,
                                     root.put());
    if (rs == ERROR_SUCCESS) res.root_present = true;
    else if (!IsNotFound(static_cast<DWORD>(rs))) return res;
    const LSTATUS ps = RegOpenKeyExW(HKEY_LOCAL_MACHINE, kTipProfileKey, 0,
                                     KEY_READ | KEY_WOW64_64KEY, profile.put());
    if (ps == ERROR_SUCCESS) res.profile_present = true;
    else if (!IsNotFound(static_cast<DWORD>(ps))) return res;
    res.ok = true;
    return res;
  }

  int32_t register_shared_tip() override {
    HRESULT hr = RegisterLanguageProfile();
    if (SUCCEEDED(hr)) hr = ConfigureSpeechCategories(true);
    if (SUCCEEDED(hr)) hr = VerifyRetiredKeyboardRemoved();
    return hr;
  }

  int32_t unregister_shared_tip() override {
    const HRESULT categories = ConfigureSpeechCategories(false);
    const HRESULT profile = UnregisterLanguageProfile();
    if (FAILED(profile)) return profile;
    if (FAILED(categories)) {
      const ReadTipResult tip = read_tip_state();
      if (!tip.ok || tip.root_present) return categories;
    }
    return S_OK;
  }

  FileIdStatus file_id(std::wstring_view path, FileIdentity &id) const override {
    return QueryFileIdentity(path, id);
  }

  ValidDllStatus check_valid_openless_dll(View view, std::wstring_view path) const override {
    std::wstring norm;
    if (!openless::ime_reg::NormalizeWindowsPath(path, norm)) return ValidDllStatus::Invalid;
    const ValidDllStatus pe = CheckPeArchitecture(view, norm);
    return pe == ValidDllStatus::Valid ? CheckVersionIdentity(norm) : pe;
  }

  int32_t delete_or_defer_file(std::wstring_view path) override {
    const std::wstring wide(path);
    if (DeleteFileW(wide.c_str())) return S_OK;
    const DWORD err = GetLastError();
    if (IsNotFound(err)) return S_OK;
    if (err == ERROR_ACCESS_DENIED || err == ERROR_SHARING_VIOLATION ||
        err == ERROR_LOCK_VIOLATION) {
      return MoveFileExW(wide.c_str(), nullptr, MOVEFILE_DELAY_UNTIL_REBOOT)
                 ? S_OK
                 : HRESULT_FROM_WIN32(GetLastError());
    }
    return HRESULT_FROM_WIN32(err);
  }
};

View CurrentModuleView() {
#ifdef _WIN64
  return View::X64;
#else
  return View::X86;
#endif
}

HRESULT SurfaceOutcome(const char *op, const openless::ime_reg::TxOutcome &outcome) {
  if (outcome.rollback_failed()) {
    char msg[192]{};
    if (SUCCEEDED(StringCchPrintfA(
            msg, ARRAYSIZE(msg),
            "OpenLessIme: %s rollback failed (primary=0x%08lx rollback=0x%08lx)\r\n", op,
            static_cast<unsigned long>(outcome.primary_hr),
            static_cast<unsigned long>(outcome.rollback_hr)))) {
      OutputDebugStringA(msg);
      HANDLE err = GetStdHandle(STD_ERROR_HANDLE);
      if (err != nullptr && err != INVALID_HANDLE_VALUE) {
        DWORD written = 0;
        WriteFile(err, msg, static_cast<DWORD>(std::strlen(msg)), &written, nullptr);
      }
    }
  }
  return static_cast<HRESULT>(outcome.status());
}

} // namespace

HRESULT RegisterOpenLessTextService(HINSTANCE module) {
  if (!module) return E_INVALIDARG;
  std::wstring path;
  const HRESULT hr = GetModulePathDynamic(module, path);
  if (FAILED(hr)) return hr;
  Win32RegistrationPorts ports;
  return SurfaceOutcome("register-single",
                        openless::ime_reg::InstallSingleView(CurrentModuleView(), path, ports));
}

HRESULT UnregisterOpenLessTextService(HINSTANCE module) {
  if (!module) return E_INVALIDARG;
  std::wstring path;
  const HRESULT hr = GetModulePathDynamic(module, path);
  if (FAILED(hr)) return hr;
  Win32RegistrationPorts ports;
  return SurfaceOutcome(
      "unregister-single",
      openless::ime_reg::UnregisterSingleView(CurrentModuleView(), path, ports));
}

#ifdef OPENLESS_IME_SETUP
namespace {

// A machine COM registration stays active after the installer exits. A valid
// DLL in a user-replaceable directory is therefore not a safe installation.
class MachinePrincipals {
public:
  MachinePrincipals() {
    DWORD size = sizeof(trusted_installer_);
    wchar_t domain[128]{};
    DWORD count = ARRAYSIZE(domain);
    SID_NAME_USE use{};
    resolved_ = LookupAccountNameW(nullptr, L"NT SERVICE\\TrustedInstaller",
                                    trusted_installer_, &size, domain, &count, &use) != FALSE;
  }

  bool trusted(PSID sid) const {
    return sid && IsValidSid(sid) &&
           (IsWellKnownSid(sid, WinBuiltinAdministratorsSid) ||
            IsWellKnownSid(sid, WinLocalSystemSid) ||
            (resolved_ && EqualSid(sid, const_cast<BYTE *>(trusted_installer_))));
  }

private:
  alignas(DWORD) BYTE trusted_installer_[SECURITY_MAX_SID_SIZE]{};
  bool resolved_ = false;
};

bool HasMachineControl(HANDLE handle, DWORD changes, const MachinePrincipals &principals) {
  PSECURITY_DESCRIPTOR descriptor = nullptr;
  PSID owner = nullptr;
  PACL dacl = nullptr;
  const DWORD status = GetSecurityInfo(handle, SE_FILE_OBJECT,
      OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &owner, nullptr, &dacl, nullptr,
      &descriptor);
  if (status != ERROR_SUCCESS) return false;
  bool secure = principals.trusted(owner) && dacl && IsValidAcl(dacl);
  for (DWORD i = 0; secure && i < dacl->AceCount; ++i) {
    void *raw = nullptr;
    if (!GetAce(dacl, i, &raw)) { secure = false; break; }
    const auto *header = static_cast<ACE_HEADER *>(raw);
    if ((header->AceFlags & INHERIT_ONLY_ACE) || header->AceType == ACCESS_DENIED_ACE_TYPE) continue;
    // Unknown allow forms cannot establish machine-only ownership.
    if (header->AceType != ACCESS_ALLOWED_ACE_TYPE) { secure = false; break; }
    auto *ace = static_cast<ACCESS_ALLOWED_ACE *>(raw);
    if (ace->Mask & changes) secure = principals.trusted(&ace->SidStart);
  }
  LocalFree(descriptor);
  return secure;
}

HRESULT CheckMachinePath(const std::wstring &dll, bool preflight,
                         const MachinePrincipals &principals) {
  const std::wstring drive = dll.substr(0, 3);
  if (GetDriveTypeW(drive.c_str()) != DRIVE_FIXED) return E_ACCESSDENIED;
  // Check from the drive down so an existing junction is never traversed.
  for (size_t end = 3;; end = dll.find(L'\\', end + 1)) {
    const bool leaf = end == std::wstring::npos;
    const std::wstring part = dll.substr(0, end);
    ScopedFile file(CreateFileW(part.c_str(), READ_CONTROL | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
    if (!file.valid()) {
      const DWORD error = GetLastError();
      if (preflight && IsNotFound(error)) return S_OK;
      return HRESULT_FROM_WIN32(error);
    }
    BY_HANDLE_FILE_INFORMATION info{};
    if (!GetFileInformationByHandle(file.get(), &info)) return HRESULT_FROM_WIN32(GetLastError());
    const bool directory = (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
    if (directory == leaf || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
      return E_ACCESSDENIED;
    }
    DWORD changes = GENERIC_WRITE | GENERIC_ALL | WRITE_DAC | WRITE_OWNER | DELETE |
                    FILE_WRITE_ATTRIBUTES | FILE_WRITE_EA;
    // Shared volume roots normally permit users to create their own folders.
    // Within a package tree only machine principals may add files or children.
    if (directory) changes |= FILE_DELETE_CHILD;
    if (part != drive) changes |= FILE_WRITE_DATA | FILE_APPEND_DATA;
    if (!HasMachineControl(file.get(), changes, principals)) return E_ACCESSDENIED;
    if (leaf) return S_OK;
  }
}

// Only Windows Installer needs to carry an undo record across processes.
// Keep it in the machine view, scoped to this ProductCode and this boot.
// AppSearch properties and the install directory are not trusted storage.
HRESULT JournalPath(const wchar_t *product, std::wstring &path) {
  GUID id{};
  wchar_t canonical[40]{};
  if (wcslen(product) != 38 || product[0] != L'{' || FAILED(CLSIDFromString(product, &id)) ||
      !StringFromGUID2(id, canonical, ARRAYSIZE(canonical))) {
    return E_INVALIDARG;
  }
  path = L"Software\\OpenLess.ImeRollback.";
  path += canonical;
  return S_OK;
}

HRESULT DropJournal(const std::wstring &path) {
  const LSTATUS status = RegDeleteKeyExW(HKEY_LOCAL_MACHINE, path.c_str(), KEY_WOW64_64KEY, 0);
  return IsNotFound(status) ? S_OK : HrFromStatus(status);
}

HRESULT SnapshotRegistration(const std::wstring &path, Win32RegistrationPorts &ports) {
  const auto x64 = ports.read_com(View::X64);
  const auto x86 = ports.read_com(View::X86);
  const auto tip = ports.read_tip_state();
  if (!x64.ok || !x86.ok || !tip.ok) return E_ACCESSDENIED;

  ScopedRegKey key;
  DWORD created = 0;
  LSTATUS status = RegCreateKeyExW(HKEY_LOCAL_MACHINE, path.c_str(), 0, nullptr, REG_OPTION_VOLATILE,
                                    KEY_SET_VALUE | KEY_WOW64_64KEY, nullptr, key.put(), &created);
  if (status != ERROR_SUCCESS) return HrFromStatus(status);
  if (created != REG_CREATED_NEW_KEY) return HRESULT_FROM_WIN32(ERROR_BUSY);
  auto save = [&](const wchar_t *server, const wchar_t *model, const ComState &state) {
    HRESULT result = SetStringValue(key.get(), server, state.server_path, state.server_expand_sz);
    if (FAILED(result)) return result;
    return SetStringValue(key.get(), model, state.threading_model, state.threading_model_expand_sz);
  };
  HRESULT hr = save(L"Server64", L"Model64", x64.state);
  if (SUCCEEDED(hr)) hr = save(L"Server32", L"Model32", x86.state);
  if (SUCCEEDED(hr)) {
    const wchar_t *state = tip.profile_present ? L"profile" : tip.root_present ? L"root" : L"absent";
    hr = SetStringValue(key.get(), L"Profile", state, false);
  }
  if (FAILED(hr)) {
    key.reset();
    DropJournal(path);
  }
  return hr;
}

HRESULT UndoRegistration(const std::wstring &path, RollbackSpec &spec, Win32RegistrationPorts &ports) {
  ScopedRegKey key;
  const LSTATUS status = RegOpenKeyExW(HKEY_LOCAL_MACHINE, path.c_str(), 0,
                                      KEY_QUERY_VALUE | KEY_WOW64_64KEY, key.put());
  // MSI can roll back before the paired deferred action has executed.
  if (IsNotFound(status)) return S_OK;
  if (status != ERROR_SUCCESS) return HrFromStatus(status);
  auto read = [&](const wchar_t *server, const wchar_t *model, ComState &state) {
    if (ReadRegString(key.get(), server, state.server_path, state.server_expand_sz) != RegStrStatus::Ok ||
        ReadRegString(key.get(), model, state.threading_model, state.threading_model_expand_sz) != RegStrStatus::Ok) {
      return false;
    }
    state.exists = !state.server_path.empty();
    return true;
  };
  std::wstring tip;
  bool expand = false;
  if (!read(L"Server64", L"Model64", spec.prev_x64) ||
      !read(L"Server32", L"Model32", spec.prev_x86) ||
      ReadRegString(key.get(), L"Profile", tip, expand) != RegStrStatus::Ok ||
      (tip != L"absent" && tip != L"root" && tip != L"profile")) {
    return HRESULT_FROM_WIN32(ERROR_INVALID_DATA);
  }
  spec.prev_tip_present = tip == L"profile";
  spec.prev_tip_root = tip != L"absent";
  key.reset();
  const HRESULT hr = openless::ime_reg::RollbackPair(spec, ports);
  return FAILED(hr) ? hr : DropJournal(path);
}

} // namespace

HRESULT ApplyOpenLessSetup(const wchar_t *action, const wchar_t *root, const wchar_t *x64,
                            const wchar_t *x86, const wchar_t *msi_product) {
  const std::wstring_view command(action);
  Win32RegistrationPorts ports;
  const bool install = command == L"install";
  const bool uninstall = command == L"uninstall";
  const bool preflight = command == L"preflight";
  if (install || preflight) {
    std::wstring norm_root, norm_x64, norm_x86;
    if (!openless::ime_reg::ValidateInstallPaths(root, x64, x86, ports, norm_root, norm_x64,
                                                 norm_x86)) {
      return E_INVALIDARG;
    }
    const MachinePrincipals principals;
    HRESULT hr = CheckMachinePath(norm_x64, preflight, principals);
    if (SUCCEEDED(hr)) hr = CheckMachinePath(norm_x86, preflight, principals);
    if (FAILED(hr) || preflight) return hr;
  }
  if (msi_product) {
    std::wstring path;
    HRESULT hr = JournalPath(msi_product, path);
    if (FAILED(hr)) return hr;
    if (command == L"commit") return DropJournal(path);
    if (command == L"rollback") {
      RollbackSpec spec{root, x64, x86, {}, {}, false};
      return UndoRegistration(path, spec, ports);
    }
    if (!install && !uninstall) return E_INVALIDARG;
    hr = SnapshotRegistration(path, ports);
    if (FAILED(hr)) return hr;
  }
  if (install) {
    return SurfaceOutcome(
        "install-pair", openless::ime_reg::InstallPair(root, x64, x86, ports, !msi_product));
  }
  if (uninstall) {
    return SurfaceOutcome("uninstall-pair",
                          openless::ime_reg::UninstallPair(root, x64, x86, ports));
  }
  return E_INVALIDARG;
}
#endif
