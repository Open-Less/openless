#ifdef NDEBUG
#undef NDEBUG
#endif
#include <cassert>
#include <cstdint>
#include <functional>
#include <iostream>
#include <map>
#include <set>
#include <string>
#include <string_view>

#include "../src/ime_registration_core.h"

namespace {

using namespace openless::ime_reg;

struct FakeFile {
  uint64_t id = 0;
  View arch = View::X64;
  bool valid_openless = true;
  bool regular_non_reparse = true;
  bool locked = false;
  bool access_error = false;
};

enum class WriteFault { None, BeforeOwner, AfterOwnerBeforeMetadata, AfterMetadata };
enum class DeleteFault { None, BeforeDelete, AfterMetadata, AfterDelete };

struct FakePorts final : Ports {
  std::map<View, ComState> com;
  std::map<View, bool> com_read_fail;
  std::map<View, WriteFault> write_fault;
  std::map<View, DeleteFault> delete_fault;
  int32_t write_fault_hr = kErrAccessDenied;
  int32_t delete_fault_hr = kErrGenFailure;
  bool tip_root_present = false;
  bool tip_profile_present = false;
  bool tip_read_fail = false;
  int32_t tip_register_fail = kOk;
  bool tip_register_mutates_on_fail = true;
  int32_t tip_unregister_fail = kOk;
  bool tip_unregister_strips_on_fail = false;
  int tip_register_calls = 0;
  int tip_unregister_calls = 0;
  int tip_strip_count = 0;
  std::map<std::wstring, FakeFile> files;
  std::map<std::wstring, std::wstring> env_vars;
  std::set<std::wstring> deleted_files;
  std::set<std::wstring> deferred_files;
  std::function<void(View)> on_after_owner_write;
  std::function<void(View)> on_after_delete;
  std::function<void()> on_register_tip;
  bool delete_file_hard_fail = false;
  bool wrote_anything = false;

  static std::wstring Key(std::wstring_view raw) {
    std::wstring norm;
    return NormalizeWindowsPath(raw, norm) ? ToAsciiLower(norm) : ToAsciiLower(raw);
  }

  void AddFile(std::wstring_view path, uint64_t id, View arch, bool valid = true,
               bool regular = true, bool locked = false) {
    files[Key(path)] = FakeFile{id, arch, valid, regular, locked, false};
  }

  bool paths_equal(std::wstring_view a, std::wstring_view b) const override {
    return ToAsciiLower(a) == ToAsciiLower(b);
  }

  bool expand_path(std::wstring_view raw, bool expand_sz, std::wstring &out) const override {
    out.assign(raw.data(), raw.size());
    if (!expand_sz) return true;
    for (const auto &[k, v] : env_vars) {
      for (size_t pos = 0; (pos = out.find(k, pos)) != std::wstring::npos; pos += v.size()) {
        out.replace(pos, k.size(), v);
      }
    }
    return out.find(L'%') == std::wstring::npos;
  }

  ReadComResult read_com(View view) const override {
    if (com_read_fail.count(view) && com_read_fail.at(view)) return {};
    ReadComResult r;
    r.ok = true;
    if (auto it = com.find(view); it != com.end()) r.state = it->second;
    return r;
  }

  int32_t write_com(View view, const ComState &state) override {
    const WriteFault fault = write_fault.count(view) ? write_fault[view] : WriteFault::None;
    write_fault[view] = WriteFault::None; // Fault once so rollback writes can succeed.
    if (fault == WriteFault::BeforeOwner) return write_fault_hr;

    // Mirror Win32 write order: owner path first, then metadata (ThreadingModel / CLSID name).
    wrote_anything = true;
    com[view].exists = true;
    com[view].server_path = state.server_path;
    com[view].server_expand_sz = state.server_expand_sz;
    if (fault == WriteFault::AfterOwnerBeforeMetadata && on_after_owner_write) {
      on_after_owner_write(view);
    }
    if (fault == WriteFault::AfterOwnerBeforeMetadata) return write_fault_hr;

    com[view].threading_model = state.threading_model;
    com[view].threading_model_expand_sz = state.threading_model_expand_sz;
    return fault == WriteFault::AfterMetadata ? write_fault_hr : kOk;
  }

  int32_t delete_com(View view) override {
    const DeleteFault fault = delete_fault.count(view) ? delete_fault[view] : DeleteFault::None;
    delete_fault[view] = DeleteFault::None;
    if (fault == DeleteFault::BeforeDelete) return delete_fault_hr;
    if (fault == DeleteFault::AfterMetadata) {
      com.at(view).threading_model.clear();
      return delete_fault_hr;
    }
    com.erase(view);
    if (on_after_delete) on_after_delete(view);
    return fault == DeleteFault::AfterDelete ? delete_fault_hr : kOk;
  }

  ReadTipResult read_tip_state() const override {
    if (tip_read_fail) return {};
    return {true, tip_root_present, tip_profile_present};
  }

  int32_t register_shared_tip() override {
    ++tip_register_calls;
    const int32_t hr = tip_register_fail;
    if (on_register_tip) {
      auto hook = std::move(on_register_tip);
      on_register_tip = nullptr;
      hook();
    }
    if (hr != kOk) {
      if (tip_register_mutates_on_fail) {
        tip_root_present = true;
        tip_profile_present = true;
      }
      return hr;
    }
    tip_root_present = true;
    tip_profile_present = true;
    return kOk;
  }

  int32_t unregister_shared_tip() override {
    ++tip_unregister_calls;
    if (tip_unregister_fail != kOk) {
      if (tip_unregister_strips_on_fail) ++tip_strip_count;
      return tip_unregister_fail;
    }
    tip_root_present = false;
    tip_profile_present = false;
    return kOk;
  }

  FileIdStatus file_id(std::wstring_view path, FileIdentity &id) const override {
    const auto it = files.find(Key(path));
    if (it == files.end()) return FileIdStatus::NotFound;
    if (it->second.access_error) return FileIdStatus::Error;
    if (!it->second.regular_non_reparse) return FileIdStatus::ReparseOrDir;
    id = {1, static_cast<uint32_t>(it->second.id >> 32), static_cast<uint32_t>(it->second.id)};
    return FileIdStatus::Ok;
  }

  ValidDllStatus check_valid_openless_dll(View view, std::wstring_view path) const override {
    const auto it = files.find(Key(path));
    if (it == files.end()) return ValidDllStatus::Invalid;
    if (it->second.access_error) return ValidDllStatus::Uncertain;
    return (it->second.regular_non_reparse && it->second.valid_openless && it->second.arch == view)
               ? ValidDllStatus::Valid
               : ValidDllStatus::Invalid;
  }

  int32_t delete_or_defer_file(std::wstring_view path) override {
    if (delete_file_hard_fail) return kErrAccessDenied;
    const std::wstring key = Key(path);
    const auto it = files.find(key);
    if (it == files.end()) return kOk;
    if (it->second.locked) {
      deferred_files.insert(key);
      return kOk;
    }
    files.erase(it);
    deleted_files.insert(key);
    return kOk;
  }
};

constexpr wchar_t kRoot[] = L"C:\\Program Files\\OpenLess";
constexpr wchar_t kOldX64[] = L"C:\\Program Files\\OpenLess\\windows-ime\\x64\\OpenLessIme-1.0.dll";
constexpr wchar_t kOldX86[] = L"C:\\Program Files\\OpenLess\\windows-ime\\x86\\OpenLessIme-1.0.dll";
constexpr wchar_t kNewX64[] = L"C:\\Program Files\\OpenLess\\windows-ime\\x64\\OpenLessIme-2.0.dll";
constexpr wchar_t kNewX86[] = L"C:\\Program Files\\OpenLess\\windows-ime\\x86\\OpenLessIme-2.0.dll";
constexpr wchar_t kOtherX64[] = L"C:\\Other\\OpenLess\\windows-ime\\x64\\OpenLessIme-3.0.dll";
constexpr wchar_t kOtherX86[] = L"C:\\Other\\OpenLess\\windows-ime\\x86\\OpenLessIme-3.0.dll";
constexpr wchar_t kUnknownX64[] = L"C:\\Program Files\\OpenLess\\windows-ime\\x64\\OpenLessIme-0.5.dll";

void TestPathValidation() {
  assert(IsOpenLessDllBasename(L"OpenLessIme.dll"));
  assert(IsOpenLessDllBasename(L"OpenLessIme-2.0.5.dll"));
  assert(!IsOpenLessDllBasename(L"OpenLessIme-.dll"));
  assert(!IsOpenLessDllBasename(L"OpenLessImeSetup.exe"));
  assert(!IsOpenLessDllBasename(L"OpenLessIme-2.0.dll."));
  std::wstring norm;
  assert(NormalizeWindowsPath(L"C:\\Program Files\\OpenLess\\.", norm));
  assert(norm == L"c:\\Program Files\\OpenLess");
  assert(NormalizeWindowsPath(L"\\\\?\\C:\\Program Files/OpenLess\\\\", norm));
  assert(norm == L"c:\\Program Files\\OpenLess");
  assert(!NormalizeWindowsPath(L"\\\\?\\UNC\\server\\share\\OpenLess", norm));
  assert(!NormalizeWindowsPath(L"C:\\Open?Less", norm));
  assert(!NormalizeWindowsPath(L"C:\\Program Files\\..\\OpenLess", norm));
  assert(!NormalizeWindowsPath(L"C:\\OpenLess\\foo.dll:ads", norm));
}

void TestPartialWriteRollback() {
  // 1) Partial x64 write (owner written, metadata fails) restores prior x64 owner & threading model.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = {true, kOldX64, false, L"Both", false};
    p.com[View::X86] = MakeComState(kOldX86);
    p.write_fault[View::X64] = WriteFault::AfterOwnerBeforeMetadata;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk && r.status() == kErrAccessDenied);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.com[View::X64].threading_model == L"Both");
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
    assert(p.tip_register_calls == 0);
  }

  // 2) Partial x64 write on fresh install deletes the newly written x64 key.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.write_fault[View::X64] = WriteFault::AfterMetadata;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.com.empty());
  }

  // 3) Partial x86 write rolls back BOTH x86 AND x64, leaving TIP untouched.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOldX86);
    p.write_fault[View::X86] = WriteFault::AfterOwnerBeforeMetadata;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
    assert(p.tip_register_calls == 0);
  }

  // 3b) BeforeOwner failure on x64 leaves existing x64 and x86 owners completely untouched.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOldX86);
    p.write_fault[View::X64] = WriteFault::BeforeOwner;
    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
    assert(!p.wrote_anything);
  }

  // 3c) Partial x86 write when x86 was absent deletes x86 and restores prior x64.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.write_fault[View::X86] = WriteFault::AfterOwnerBeforeMetadata;
    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.com.count(View::X86) == 0);
  }

  // 4) Concurrent foreign owner winning after partial x86 owner write is NOT overwritten.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.AddFile(kOtherX86, 5, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOldX86);
    p.write_fault[View::X86] = WriteFault::AfterOwnerBeforeMetadata;
    p.on_after_owner_write = [&](View v) {
      if (v == View::X86) p.com[View::X86] = MakeComState(kOtherX86);
    };

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.paths_equal(p.com[View::X86].server_path, kOtherX86));
  }

  // 5) InstallSingleView partial write restores prior owner; fresh TIP failure cleans up.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kNewX64, 2, View::X64);
    p.com[View::X64] = MakeComState(kOldX64);
    p.write_fault[View::X64] = WriteFault::AfterOwnerBeforeMetadata;

    const auto r = InstallSingleView(View::X64, kNewX64, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.tip_register_calls == 0);
  }
  {
    FakePorts p;
    p.AddFile(kNewX64, 2, View::X64);
    p.tip_register_fail = kErrInvalidData;

    const auto r = InstallSingleView(View::X64, kNewX64, p);
    assert(r.primary_hr == kErrInvalidData && r.rollback_hr == kOk);
    assert(p.com.empty());
    assert(!p.tip_profile_present);
    assert(p.tip_unregister_calls == 1);
  }

  // 6) Snapshot read failure fails closed before any write; REG_EXPAND_SZ restored verbatim.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com_read_fail[View::X86] = true;
    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(!p.wrote_anything);
  }
  {
    FakePorts p;
    p.env_vars[L"%OpenLessRoot%"] = kRoot;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = {true, L"%OpenLessRoot%\\windows-ime\\x64\\OpenLessIme-1.0.dll", true,
                        L"Apartment", false};
    p.com[View::X86] = MakeComState(kOldX86);
    p.write_fault[View::X86] = WriteFault::AfterOwnerBeforeMetadata;
    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.com[View::X64].server_expand_sz);
    assert(p.com[View::X64].server_path == L"%OpenLessRoot%\\windows-ime\\x64\\OpenLessIme-1.0.dll");
  }
}

void TestTargetedRetirementOnly() {
  // Default retire_previous=false keeps previous owner intact (required for MSI rollback).
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.AddFile(kUnknownX64, 9, View::X64);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOldX86);

    assert(InstallPair(kRoot, kNewX64, kNewX86, p).ok());
    assert(p.deleted_files.empty());
    assert(p.deferred_files.empty());
    assert(p.files.count(FakePorts::Key(kOldX64)) == 1);
    assert(p.files.count(FakePorts::Key(kUnknownX64)) == 1);
  }

  // When retire_previous=true, only exact superseded owners under this install root are retired.
  // Locked owner defers; foreign-root owner, unknown DLL, and active owner are never touched.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64, true, true, /*locked=*/true);
    p.AddFile(kOtherX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.AddFile(kUnknownX64, 9, View::X64);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOtherX86);

    assert(InstallPair(kRoot, kNewX64, kNewX86, p, /*retire_previous=*/true).ok());
    assert(p.deferred_files.count(FakePorts::Key(kOldX64)) == 1);
    assert(p.files.count(FakePorts::Key(kOtherX86)) == 1);
    assert(p.files.count(FakePorts::Key(kUnknownX64)) == 1);
    assert(p.files.count(FakePorts::Key(kNewX64)) == 1);
  }

  // Hard ACL failure on retiring an already-superseded DLL never fails a committed install.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.delete_file_hard_fail = true;
    assert(InstallPair(kRoot, kNewX64, kNewX86, p, /*retire_previous=*/true).ok());
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
  }
}

void TestUninstallAndRollbackPair() {
  // Missing DLLs clean matching dangling COM + shared TIP without touching files.
  {
    FakePorts p;
    p.AddFile(kUnknownX64, 9, View::X64);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_file_hard_fail = true; // Must not matter: uninstall never deletes files.
    assert(UninstallPair(kRoot, kNewX64, kNewX86, p).ok());
    assert(p.com.empty());
    assert(!p.tip_profile_present);
    assert(p.files.count(FakePorts::Key(kUnknownX64)) == 1);
  }

  // Valid foreign opposite owner preserves shared TIP & foreign COM; invalid allows TIP cleanup.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kOtherX86, 2, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kOtherX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    assert(UninstallPair(kRoot, kNewX64, kNewX86, p).ok());
    assert(p.com.count(View::X64) == 0 && p.com.count(View::X86) == 1);
    assert(p.tip_profile_present);
  }
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kOtherX86, 2, View::X86, /*valid=*/false);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kOtherX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    assert(UninstallPair(kRoot, kNewX64, kNewX86, p).ok());
    assert(p.com.count(View::X64) == 0 && p.com.count(View::X86) == 1);
    assert(!p.tip_profile_present);
  }

  // Access uncertainty fails closed; TIP unregister failure keeps owned COM keys.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kOtherX86, 2, View::X86);
    p.files[FakePorts::Key(kOtherX86)].access_error = true;
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kOtherX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.com.size() == 2 && p.tip_profile_present);
  }
  {
    FakePorts p;
    p.com[View::X64] = MakeComState(kNewX64);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.tip_unregister_fail = kErrAccessDenied;
    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.com.count(View::X64) == 1 && p.tip_profile_present && p.tip_register_calls == 1);
  }

  // The older installer cannot remove a newer registration sharing a file ID.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.AddFile(kOtherX64, 1, View::X64);
    p.AddFile(kOtherX86, 2, View::X86);
    p.com[View::X64] = MakeComState(kOtherX64);
    p.com[View::X86] = MakeComState(kOtherX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    assert(UninstallPair(kRoot, kNewX64, kNewX86, p).ok());
    assert(p.com.size() == 2 && p.tip_profile_present);
  }
  {
    FakePorts p;
    p.AddFile(kNewX64, 42, View::X64);
    p.AddFile(L"C:\\PROGRA~1\\OpenLess\\windows-ime\\x64\\OpenLessIme-2.0.dll", 42, View::X64);
    p.com[View::X64] = MakeComState(L"C:\\PROGRA~1\\OpenLess\\windows-ime\\x64\\OpenLessIme-2.0.dll");
    p.tip_root_present = true;
    p.tip_profile_present = true;
    assert(UnregisterSingleView(View::X64, kNewX64, p).ok());
    assert(p.com.empty() && !p.tip_profile_present);
  }

  // MSI RollbackPair: restores absent/owned views, preserves concurrent owner, rejects tampered prev.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    RollbackSpec spec{L"C:\\Program Files\\OpenLess\\.", kNewX64, kNewX86,
                      MakeComState(kOldX64), MakeComState(kOldX86), true};
    assert(RollbackPair(spec, p) == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
    assert(p.tip_register_calls == 1);
  }
  {
    FakePorts p;
    p.AddFile(kOtherX64, 5, View::X64);
    p.com[View::X64] = MakeComState(kOtherX64);
    RollbackSpec spec{kRoot, kNewX64, kNewX86, MakeComState(kOldX64), MakeComState(kOldX86), true};
    assert(RollbackPair(spec, p) == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOtherX64));
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
  }
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(L"C:\\Windows\\System32\\notepad.dll", 99, View::X64, false);
    p.com[View::X64] = MakeComState(kNewX64);
    RollbackSpec spec{kRoot, kNewX64, kNewX86,
                      MakeComState(L"C:\\Windows\\System32\\notepad.dll"), {}, true};
    assert(RollbackPair(spec, p) == kErrInvalidData);
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
    assert(p.tip_register_calls == 0);
  }
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_profile_present = true;
    RollbackSpec spec{kRoot, kNewX64, kNewX86, {}, {}, false};
    assert(RollbackPair(spec, p) == kOk);
    assert(p.com.empty() && !p.tip_profile_present);
  }
  {
    FakePorts p;
    p.tip_root_present = true;
    RollbackSpec spec{kRoot, kNewX64, kNewX86, {}, {}, false, true};
    assert(RollbackPair(spec, p) == kOk);
    assert(p.tip_root_present && !p.tip_profile_present && p.tip_unregister_calls == 0);
  }
}

void TestRepairFailuresAndUninstallRollback() {
  // 1) Upgrade TIP failure where x64 restore fails still restores x86, repairs TIP, and surfaces rollback_hr.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOldX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.tip_register_fail = kErrInvalidData;
    p.on_register_tip = [&]() {
      p.tip_register_fail = kOk;
      p.write_fault[View::X64] = WriteFault::BeforeOwner;
      p.write_fault_hr = kErrGenFailure;
    };

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrInvalidData);
    assert(r.rollback_hr == kErrGenFailure && r.status() == kErrRollbackFailed);
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
    assert(p.tip_register_calls == 2);
  }

  // A failed COM rollback cannot leave a fresh, partially registered TIP behind.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.tip_register_fail = kErrInvalidData;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;
    p.delete_fault_hr = kErrAccessDenied;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrInvalidData);
    assert(r.rollback_failed() && r.rollback_hr == kErrAccessDenied);
    assert(r.status() == kErrRollbackFailed);
    assert(p.com.count(View::X86) == 0 && p.com.count(View::X64) == 1);
    assert(p.tip_unregister_calls == 1 && !p.tip_root_present);
  }

  // 1b) Fresh install TIP failure where unregister_shared_tip fails surfaces rollback_hr.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.tip_register_fail = kErrInvalidData;
    p.tip_unregister_fail = kErrGenFailure;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrInvalidData);
    assert(r.rollback_hr == kErrGenFailure && r.status() == kErrRollbackFailed);
    assert(p.com.empty() && p.tip_unregister_calls == 1);
  }

  // 1c) Fresh install TIP failure with pre-existing TIP root (no profile) must NOT delete root,
  // and surfaces rollback failure if profile_present appeared.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.tip_root_present = true;
    p.tip_profile_present = false;
    p.tip_register_fail = kErrInvalidData;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrInvalidData);
    assert(r.rollback_hr == kErrGenFailure && r.status() == kErrRollbackFailed);
    assert(p.com.empty() && p.tip_root_present && p.tip_unregister_calls == 0);
  }

  // 1d) Fresh install TIP failure with pre-existing TIP root and no profile drift succeeds cleanly.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.tip_root_present = true;
    p.tip_profile_present = false;
    p.tip_register_fail = kErrInvalidData;
    p.tip_register_mutates_on_fail = false;

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrInvalidData && r.rollback_hr == kOk);
    assert(p.com.empty() && p.tip_root_present && p.tip_unregister_calls == 0);
  }

  // 1e) Fresh install TIP failure where concurrent foreign OpenLess winner takes x64 preserves winner & TIP.
  {
    FakePorts p;
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.AddFile(kOtherX64, 5, View::X64);
    p.tip_register_fail = kErrInvalidData;
    p.on_register_tip = [&]() {
      p.com[View::X64] = MakeComState(kOtherX64);
    };
    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrInvalidData && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOtherX64));
    assert(p.com.count(View::X86) == 0 && p.tip_profile_present);
    assert(p.tip_unregister_calls == 0);
  }

  // 1f) Upgrade rollback where previous x64 was deleted externally before repair restores it.
  {
    FakePorts p;
    p.AddFile(kOldX64, 1, View::X64);
    p.AddFile(kOldX86, 2, View::X86);
    p.AddFile(kNewX64, 3, View::X64);
    p.AddFile(kNewX86, 4, View::X86);
    p.com[View::X64] = MakeComState(kOldX64);
    p.com[View::X86] = MakeComState(kOldX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.write_fault[View::X86] = WriteFault::AfterOwnerBeforeMetadata;
    p.on_after_owner_write = [&](View v) {
      if (v == View::X86) p.com.erase(View::X64);
    };

    const auto r = InstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X64].server_path, kOldX64));
    assert(p.paths_equal(p.com[View::X86].server_path, kOldX86));
  }

  // 2) UninstallPair: x86 deleted, x64 delete fails -> restores x86 AND re-registers shared TIP.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;
    p.delete_fault_hr = kErrAccessDenied;

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X86].server_path, kNewX86));
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
    assert(p.tip_profile_present && p.tip_register_calls == 1);
  }

  // 2b) UninstallPair: partial delete (erased before error) on x64 restores x64 + x86 + TIP.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_fault[View::X64] = DeleteFault::AfterDelete;
    p.delete_fault_hr = kErrGenFailure;

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrGenFailure && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X86].server_path, kNewX86));
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
    assert(p.tip_profile_present && p.tip_register_calls == 1);
  }

  // A failed subtree removal can leave the owner path but lose ThreadingModel.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X64].threading_model = L"Both";
    p.delete_fault[View::X64] = DeleteFault::AfterMetadata;
    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrGenFailure && !r.rollback_failed());
    assert(p.com.at(View::X64).threading_model == L"Both");
  }

  // 2c) UninstallPair: concurrent foreign winner on x86 after delete is preserved while x64 + TIP recover.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.AddFile(kOtherX86, 9, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;
    p.on_after_delete = [&](View v) {
      if (v == View::X86) p.com[View::X86] = MakeComState(kOtherX86);
    };

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrGenFailure && r.rollback_hr == kOk);
    assert(p.paths_equal(p.com[View::X86].server_path, kOtherX86));
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
    assert(p.tip_profile_present && p.tip_register_calls == 1);
  }

  // A different installer can take the second view between the two deletes.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.AddFile(kOtherX64, 3, View::X64);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = p.tip_profile_present = true;
    p.on_after_delete = [&](View view) {
      if (view == View::X86) p.com[View::X64] = MakeComState(kOtherX64);
    };
    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(!r.ok() && !r.rollback_failed());
    assert(p.paths_equal(p.com.at(View::X64).server_path, kOtherX64));
    assert(p.paths_equal(p.com.at(View::X86).server_path, kNewX86));
    assert(p.tip_profile_present);
  }

  // 2d) UninstallPair: TIP restore failure during rollback is surfaced explicitly.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;
    p.tip_register_fail = kErrInvalidData;

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrGenFailure);
    assert(r.rollback_hr == kErrInvalidData && r.status() == kErrRollbackFailed);
    assert(p.paths_equal(p.com[View::X86].server_path, kNewX86));
    assert(p.paths_equal(p.com[View::X64].server_path, kNewX64));
  }

  // 2e) UninstallPair: unregister_shared_tip partial failure restores TIP instead of leaving stripped state.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.com[View::X64] = MakeComState(kNewX64);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.tip_unregister_fail = kErrAccessDenied;
    p.tip_unregister_strips_on_fail = true;

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.tip_strip_count == 1 && p.tip_register_calls == 1);
    assert(p.com.count(View::X64) == 1 && p.tip_profile_present);
  }

  // 2f) UninstallPair: pre-existing TIP root without profile records drift if root vanished before delete failure.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.com[View::X64] = MakeComState(kNewX64);
    p.tip_root_present = true;
    p.tip_profile_present = false;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrGenFailure);
    assert(r.rollback_hr == kErrGenFailure && r.status() == kErrRollbackFailed);
    assert(p.tip_register_calls == 0);
  }

  // 2g) UninstallPair: x86 restore failure still repairs TIP for x64 and surfaces rollback_hr.
  {
    FakePorts p;
    p.AddFile(kNewX64, 1, View::X64);
    p.AddFile(kNewX86, 2, View::X86);
    p.com[View::X64] = MakeComState(kNewX64);
    p.com[View::X86] = MakeComState(kNewX86);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;
    p.write_fault[View::X86] = WriteFault::BeforeOwner;
    p.write_fault_hr = kErrAccessDenied;

    const auto r = UninstallPair(kRoot, kNewX64, kNewX86, p);
    assert(r.primary_hr == kErrGenFailure);
    assert(r.rollback_hr == kErrAccessDenied && r.status() == kErrRollbackFailed);
    assert(p.com.count(View::X86) == 0 && p.com.count(View::X64) == 1);
    assert(p.tip_profile_present && p.tip_register_calls == 1);
  }

  // 3) UnregisterSingleView: delete_com failure restores shared TIP.
  {
    FakePorts p;
    p.AddFile(kNewX64, 42, View::X64);
    p.com[View::X64] = MakeComState(kNewX64);
    p.tip_root_present = true;
    p.tip_profile_present = true;
    p.delete_fault[View::X64] = DeleteFault::BeforeDelete;
    p.delete_fault_hr = kErrAccessDenied;

    const auto r = UnregisterSingleView(View::X64, kNewX64, p);
    assert(r.primary_hr == kErrAccessDenied && r.rollback_hr == kOk);
    assert(p.com.count(View::X64) == 1 && p.tip_profile_present && p.tip_register_calls == 1);
  }
}

} // namespace

int main() {
  TestPathValidation();
  TestPartialWriteRollback();
  TestTargetedRetirementOnly();
  TestUninstallAndRollbackPair();
  TestRepairFailuresAndUninstallRollback();
  std::cout << "ime_registration_core_test passed" << std::endl;
  return 0;
}
